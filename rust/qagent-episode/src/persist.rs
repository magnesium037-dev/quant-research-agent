//! Episode storage: resolved `home/episodes/<id>.json` paths with symlink guards, the bounded
//! OS byte lock (`msvcrt.locking` / `fcntl.flock`), atomic state replacement and `_load`
//! validation.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use qagent_paper::persist::{atomic_replace, io_error, resolve_path};
use qagent_paper::Json;
use sha2::{Digest, Sha256};

use crate::error::{EpisodeError, EpisodeResult};
use crate::json_ext::{dumps_default, get, obj_owned, py_eq, py_str};

/// State file size bound (`_load`).
pub const MAX_STATE_BYTES: u64 = 50_000_000;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_POLL: Duration = Duration::from_millis(20);

fn invalid_storage() -> EpisodeError {
    EpisodeError::value("Invalid episode storage path")
}

fn unavailable() -> EpisodeError {
    EpisodeError::value("Episode unavailable or invalid")
}

/// `sha256` of the canonical compact sorted-key JSON text (`_digest`).
pub fn digest(value: &Json) -> EpisodeResult<String> {
    let text = canonical_text(value)?;
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    Ok(hex(&hasher.finalize()))
}

fn canonical_text(value: &Json) -> EpisodeResult<String> {
    if !finite(value) {
        return Err(EpisodeError::value(
            "Out of range float values are not JSON compliant",
        ));
    }
    Ok(value.canonical())
}

fn finite(value: &Json) -> bool {
    match value {
        Json::Float(number) => number.is_finite(),
        Json::Array(items) => items.iter().all(finite),
        Json::Object(entries) => entries.iter().all(|(_, item)| finite(item)),
        _ => true,
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Format a Rust `std::io::Error` like the native Python exception `OSError` subclass would
/// render (`[WinError N] message: 'path'` / `[Errno N] message: 'path'`), with the Python
/// class name (`FileExistsError`, `PermissionError`, `FileNotFoundError`, else `OSError`).
pub fn python_os_error(
    error: &std::io::Error,
    path: Option<&Path>,
    target: Option<&Path>,
) -> EpisodeError {
    let class = match error.kind() {
        std::io::ErrorKind::AlreadyExists => "FileExistsError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        _ => "OSError",
    };
    let message = match error.raw_os_error() {
        Some(code) if class == "FileNotFoundError" => {
            format!("[Errno {code}] No such file or directory")
        }
        Some(code) => {
            let text = error.to_string();
            let suffix = format!(" (os error {code})");
            let text = text.strip_suffix(&suffix).unwrap_or(&text);
            if cfg!(windows) {
                format!("[WinError {code}] {text}")
            } else {
                format!("[Errno {code}] {text}")
            }
        }
        None => error.to_string(),
    };
    // Python OSError renders `filename` with `repr()` (backslashes/control chars escaped;
    // double quotes are chosen when the path contains a single quote).
    let quote = |value: &Path| crate::json_ext::py_repr(&Json::Str(value.display().to_string()));
    let message = match (path, target) {
        (Some(path), Some(target)) => {
            format!("{message}: {} -> {}", quote(path), quote(target))
        }
        (Some(path), None) => format!("{message}: {}", quote(path)),
        _ => message,
    };
    EpisodeError::new(class, message)
}

fn quote_path(value: &Path) -> String {
    crate::json_ext::py_repr(&Json::Str(value.display().to_string()))
}

/// `open()`/file-I/O failures use Python's errno-based OSError text even on Windows
/// (`[Errno 13] Permission denied: 'path'`, `[Errno 2] No such file or directory: 'path'`),
/// unlike `mkdir`/`os.replace` which report `[WinError N]`. Rust's Windows error codes are
/// mapped to the Python errno where they differ (`ERROR_ACCESS_DENIED` 5 → 13, etc.).
pub fn python_errno_error(error: &std::io::Error, path: Option<&Path>) -> EpisodeError {
    let (class, errno, text): (&str, i32, String) = match error.kind() {
        std::io::ErrorKind::NotFound => (
            "FileNotFoundError",
            2,
            "No such file or directory".to_string(),
        ),
        std::io::ErrorKind::PermissionDenied => {
            ("PermissionError", 13, "Permission denied".to_string())
        }
        std::io::ErrorKind::AlreadyExists => ("FileExistsError", 17, "File exists".to_string()),
        _ => {
            let code = error.raw_os_error().unwrap_or(0);
            let (errno, text) = match code {
                5 => (13, "Permission denied".to_string()),
                32 | 33 => (13, "Permission denied".to_string()),
                2 | 3 => (2, "No such file or directory".to_string()),
                267 => (2, "No such file or directory".to_string()),
                183 => (17, "File exists".to_string()),
                other => {
                    let text = error.to_string();
                    let suffix = format!(" (os error {other})");
                    (
                        other,
                        text.strip_suffix(&suffix).unwrap_or(&text).to_string(),
                    )
                }
            };
            ("OSError", errno, text)
        }
    };
    let message = match path {
        Some(path) => format!("[Errno {errno}] {text}: {}", quote_path(path)),
        None => format!("[Errno {errno}] {text}"),
    };
    EpisodeError::new(class, message)
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}

/// `_folder(home, create)`: resolved `home/episodes`, rejecting a symlinked entry or one that
/// resolves outside the resolved home.
pub fn episode_folder(home: &Path, create: bool) -> EpisodeResult<PathBuf> {
    let base = resolve_path(home);
    let folder = base.join("episodes");
    if is_symlink(&folder) {
        return Err(invalid_storage());
    }
    let resolved = resolve_path(&folder);
    if resolved.parent() != Some(base.as_path()) {
        return Err(invalid_storage());
    }
    if create {
        fs::create_dir_all(&folder).map_err(|error| io_error(error, Some(&folder)))?;
    }
    Ok(folder)
}

pub fn valid_episode_id(episode_id: &str) -> bool {
    episode_id.len() == 32
        && episode_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// `_path(home, episode_id)`.
pub fn episode_path(home: &Path, episode_id: &str) -> EpisodeResult<PathBuf> {
    if !valid_episode_id(episode_id) {
        return Err(EpisodeError::value("Invalid episode ID"));
    }
    let folder = episode_folder(home, false)?;
    let path = folder.join(format!("{episode_id}.json"));
    if is_symlink(&path) || resolve_path(&path).parent() != Some(folder.as_path()) {
        return Err(invalid_storage());
    }
    Ok(path)
}

fn gate_for(key: &Path) -> Arc<Mutex<()>> {
    static GATES: OnceLock<Mutex<std::collections::HashMap<PathBuf, Arc<Mutex<()>>>>> =
        OnceLock::new();
    let table = GATES.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    let mut guard = table.lock().unwrap_or_else(|poison| poison.into_inner());
    guard
        .entry(key.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

#[cfg(windows)]
mod os_lock {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::ptr;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn LockFileEx(
            file: Handle,
            flags: u32,
            reserved: u32,
            bytes_low: u32,
            bytes_high: u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn UnlockFileEx(
            file: Handle,
            reserved: u32,
            bytes_low: u32,
            bytes_high: u32,
            overlapped: *mut Overlapped,
        ) -> i32;
    }

    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

    /// Non-blocking exclusive lock on byte 0 (`msvcrt.locking(fd, LK_NBLCK, 1)`).
    pub fn try_lock(file: &File) -> io::Result<()> {
        let mut overlapped = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            h_event: ptr::null_mut(),
        };
        // SAFETY: `file` owns a valid handle for the duration of the call; `overlapped` is a
        // properly laid-out OVERLAPPED struct with a null event handle (synchronous use).
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut overlapped,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// `msvcrt.locking(fd, LK_UNLCK, 1)`.
    pub fn unlock(file: &File) -> io::Result<()> {
        let mut overlapped = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            h_event: ptr::null_mut(),
        };
        // SAFETY: same handle/overlapped validity as `try_lock`; unlocks the byte locked by
        // this handle.
        let ok = unsafe { UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut overlapped) };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(unix)]
mod os_lock {
    use std::fs::File;
    use std::io;
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    const LOCK_UN: i32 = 8;

    pub fn try_lock(file: &File) -> io::Result<()> {
        // SAFETY: `file` holds a valid descriptor for the duration of the call.
        let result = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn unlock(file: &File) -> io::Result<()> {
        // SAFETY: same descriptor validity as `try_lock`.
        let result = unsafe { flock(file.as_raw_fd(), LOCK_UN) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

/// Hold the in-process gate and the OS byte lock for the episode; calls `body` with the state
/// path. Mirrors `_locked`: non-blocking lock retried every 20 ms for 5 s, then
/// `TimeoutError("Episode is busy")`.
pub fn with_episode_lock<T>(
    home: &Path,
    episode_id: &str,
    body: impl FnOnce(&Path) -> EpisodeResult<T>,
) -> EpisodeResult<T> {
    let path = episode_path(home, episode_id)?;
    let lock_path = path.with_extension("lock");
    if is_symlink(&lock_path) {
        return Err(invalid_storage());
    }
    if resolve_path(&lock_path).parent() != path.parent() {
        return Err(invalid_storage());
    }
    let deadline = Instant::now() + LOCK_TIMEOUT;
    let gate = gate_for(&lock_path);
    let gate_guard = loop {
        match gate.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(poison)) => break poison.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(EpisodeError::timeout("Episode is busy"));
                }
                std::thread::sleep(LOCK_POLL);
            }
        }
    };
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(&lock_path)
        .map_err(|error| io_error(error, Some(&lock_path)))?;
    let len = file
        .metadata()
        .map_err(|error| io_error(error, Some(&lock_path)))?
        .len();
    if len == 0 {
        file.write_all(b"0")
            .map_err(|error| io_error(error, Some(&lock_path)))?;
        file.flush()
            .map_err(|error| io_error(error, Some(&lock_path)))?;
    }
    loop {
        let _ = file.seek(SeekFrom::Start(0));
        match os_lock::try_lock(&file) {
            Ok(()) => break,
            Err(_) => {
                if Instant::now() >= deadline {
                    return Err(EpisodeError::timeout("Episode is busy"));
                }
                std::thread::sleep(LOCK_POLL);
            }
        }
    }
    let result = body(&path);
    let _ = file.seek(SeekFrom::Start(0));
    let _ = os_lock::unlock(&file);
    drop(file);
    drop(gate_guard);
    result
}

/// Persist `state` as canonical sorted-key compact JSON; refuse an oversized update before
/// replacing the recoverable prior state (`_persist`).
pub fn persist_state(path: &Path, state: &Json) -> EpisodeResult<()> {
    let text = dumps_default(state).map_err(|_| {
        EpisodeError::value("Episode storage limit reached; state was not advanced")
    })?;
    if text.len() > MAX_STATE_BYTES as usize {
        return Err(EpisodeError::value(
            "Episode storage limit reached; state was not advanced",
        ));
    }
    let canonical = canonical_text(state)?;
    atomic_replace(path, canonical.as_bytes(), ".")?;
    Ok(())
}

/// Load and validate an episode state file (`_load`). Every read/parse/shape failure maps to
/// `ValueError("Episode unavailable or invalid")` without echoing data.
pub fn load_state(path: &Path) -> EpisodeResult<Json> {
    let metadata = fs::metadata(path).map_err(|_| unavailable())?;
    if metadata.len() > MAX_STATE_BYTES {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .map_err(|_| unavailable())?;
    let text = String::from_utf8(bytes).map_err(|_| unavailable())?;
    let state = Json::parse(&text).map_err(|_| unavailable())?;
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(unavailable)?;
    validate_state(&state, stem).map_err(|_| unavailable())?;
    Ok(state)
}

fn validate_state(state: &Json, stem: &str) -> Result<(), ()> {
    let entries = match state {
        Json::Object(entries) => entries,
        _ => return Err(()),
    };
    let field = |key: &str| -> Result<&Json, ()> {
        entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
            .ok_or(())
    };
    if !py_eq(field("version")?, &Json::int(1)) {
        return Err(());
    }
    if field("episode_id")?.as_str() != Some(stem) {
        return Err(());
    }
    let snapshot = field("snapshot")?;
    let snapshot_id = field("snapshot_id")?.as_str().ok_or(())?;
    let digest = digest(snapshot).map_err(|_| ())?;
    if digest != snapshot_id {
        return Err(());
    }
    let execution_dates = match field("execution_dates")? {
        Json::Array(items) => items,
        _ => return Err(()),
    };
    let steps = match field("steps")? {
        Json::Array(items) => items,
        _ => return Err(()),
    };
    let attempts = match field("attempts")? {
        Json::Array(items) => items,
        _ => return Err(()),
    };
    let cursor = match field("cursor")? {
        Json::Int(digits) => digits.parse::<i64>().map_err(|_| ())?,
        _ => return Err(()),
    };
    if cursor < 0 || cursor as usize > execution_dates.len() {
        return Err(());
    }
    if steps.len() != cursor as usize {
        return Err(());
    }
    if attempts.len() > 2500 {
        return Err(());
    }
    Ok(())
}

/// Build a state object with the original key order (helper for tests/driver).
pub fn state_object(entries: Vec<(&str, Json)>) -> Json {
    obj_owned(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

pub fn state_field<'a>(state: &'a Json, key: &str) -> Option<&'a Json> {
    get(state, key)
}

pub fn state_field_text(state: &Json, key: &str) -> Option<String> {
    get(state, key).map(py_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_state_is_refused_before_write() {
        let home = std::env::temp_dir().join(format!(
            "qagent-episode-persist-limit-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let path = home.join("state.json");
        fs::write(&path, b"prior-state").unwrap();
        let oversized = Json::object(vec![(
            "x",
            Json::Str("a".repeat(MAX_STATE_BYTES as usize + 1)),
        )]);
        let error = persist_state(&path, &oversized).unwrap_err();
        assert!(
            error
                .message()
                .contains("Episode storage limit reached; state was not advanced"),
            "{}",
            error.message()
        );
        assert_eq!(fs::read(&path).unwrap(), b"prior-state");
        let _ = fs::remove_dir_all(&home);
    }
}
