//! Storage helpers for `paper.py`: resolved home/folder/session paths, the bounded OS lock,
//! atomic JSON replacement and the export writer.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::error::{PaperError, PaperResult};

/// `MAX_ATTEMPTS` etc. live in the crate root; storage bounds mirror `_load`.
pub const MAX_STATE_BYTES: u64 = 50_000_000;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_POLL: Duration = Duration::from_millis(20);

/// Python `repr(str)` for a filesystem path (what `OSError.__str__` prints for `filename`).
fn py_str_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch == quote => {
                out.push('\\');
                out.push(ch);
            }
            ch if ch.is_control() => {
                let code = ch as u32;
                if code <= 0xff {
                    out.push_str(&format!("\\x{code:02x}"));
                } else if code <= 0xffff {
                    out.push_str(&format!("\\u{code:04x}"));
                } else {
                    out.push_str(&format!("\\U{code:08x}"));
                }
            }
            ch => out.push(ch),
        }
    }
    out.push(quote);
    out
}

pub fn io_error(error: io::Error, path: Option<&Path>) -> PaperError {
    let class = match error.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::AlreadyExists => "FileExistsError",
        _ => "OSError",
    };
    // Python renders these as `[Errno N] strerror: '<path repr>'` (Windows winerror 2/3 both
    // map to errno 2), independent of the host's localized OS message.
    let message = match (error.kind(), path) {
        (io::ErrorKind::NotFound, Some(path)) => {
            format!(
                "[Errno 2] No such file or directory: {}",
                py_str_repr(&path.to_string_lossy())
            )
        }
        (io::ErrorKind::PermissionDenied, Some(path)) => {
            format!(
                "[Errno 13] Permission denied: {}",
                py_str_repr(&path.to_string_lossy())
            )
        }
        (io::ErrorKind::AlreadyExists, Some(path)) => {
            format!(
                "[Errno 17] File exists: {}",
                py_str_repr(&path.to_string_lossy())
            )
        }
        (_, Some(path)) => format!("{}: '{}'", error, path.display()),
        (_, None) => error.to_string(),
    };
    PaperError::new(class, message)
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy().to_string();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{}", rest));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `Path.resolve(strict=False)` equivalent: absolute, existing prefix canonicalized (symlinks
/// followed), `..`/`.` normalized. Windows canonicalize prefixes are stripped to match
/// `Path.resolve()`'s normal display form.
pub fn resolve_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    };
    if let Ok(canonical) = fs::canonicalize(&absolute) {
        return strip_verbatim(canonical);
    }
    let mut current: &Path = &absolute;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(canonical) = fs::canonicalize(current) {
            let mut out = strip_verbatim(canonical);
            for part in tail.iter().rev() {
                out.push(part);
            }
            return lexical_normalize(&out);
        }
        let Some(parent) = current.parent() else {
            break;
        };
        if let Some(name) = current.file_name() {
            tail.push(name.to_os_string());
        }
        current = parent;
    }
    lexical_normalize(&absolute)
}

/// `_folder(home, create)`: resolved `home/paper`, rejecting a `paper` entry that resolves
/// outside the resolved home.
pub fn paper_folder(home: &Path, create: bool) -> PaperResult<PathBuf> {
    let base = resolve_path(home);
    let folder = base.join("paper");
    let resolved = resolve_path(&folder);
    if resolved.parent() != Some(base.as_path()) {
        return Err(PaperError::value("Invalid paper storage path"));
    }
    if create {
        fs::create_dir_all(&folder).map_err(|error| io_error(error, Some(&folder)))?;
    }
    Ok(folder)
}

/// `_path(home, session_id)`.
pub fn session_path(home: &Path, session_id: &str) -> PaperResult<PathBuf> {
    if !valid_session_id(session_id) {
        return Err(PaperError::value("Invalid paper session ID"));
    }
    let folder = paper_folder(home, false)?;
    let path = folder.join(format!("{session_id}.json"));
    if resolve_path(&path).parent() != Some(folder.as_path()) {
        return Err(PaperError::value("Invalid paper storage path"));
    }
    Ok(path)
}

pub fn valid_session_id(session_id: &str) -> bool {
    session_id.len() == 32
        && session_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// File stem of a state file (Python `Path.stem` / `PureWindowsPath.stem`). On Windows the
/// last extension is stripped regardless of case (`<id>.JSON` -> `<id>`), matching `pathlib`.
pub fn file_stem(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    #[cfg(windows)]
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => name.to_string(),
    };
    #[cfg(not(windows))]
    let stem = {
        if name.starts_with('.') && name[1..].find('.').is_none() {
            name.to_string()
        } else {
            match name.rsplit_once('.') {
                Some((stem, _)) => stem.to_string(),
                None => name.to_string(),
            }
        }
    };
    Some(stem)
}

fn gate_for(key: &Path) -> Arc<Mutex<()>> {
    static GATES: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let table = GATES.get_or_init(|| Mutex::new(HashMap::new()));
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

    /// Non-blocking exclusive lock on byte 0 (Python `msvcrt.locking(fd, LK_NBLCK, 1)`).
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

/// Hold the in-process gate and the OS byte lock for the session; calls `body` with the state
/// path. Mirrors `_locked`: non-blocking lock retried every 20 ms for 5 s, then
/// `TimeoutError("Paper session is busy")`.
pub fn with_session_lock<T>(
    home: &Path,
    session_id: &str,
    body: impl FnOnce(&Path) -> PaperResult<T>,
) -> PaperResult<T> {
    let path = session_path(home, session_id)?;
    let lock_path = path.with_extension("lock");
    if resolve_path(&lock_path).parent() != path.parent() {
        return Err(PaperError::value("Invalid paper storage path"));
    }
    let deadline = Instant::now() + LOCK_TIMEOUT;
    let gate = gate_for(&lock_path);
    let gate_guard = loop {
        match gate.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(poison)) => break poison.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(PaperError::timeout("Paper session is busy"));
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
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(PaperError::timeout("Paper session is busy"));
                }
                let _ = error;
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

/// Unique temporary name in `dir`: `prefix<pid>-<counter>.tmp` (Python `NamedTemporaryFile`
/// names are random; only the cleanup guarantee is observable).
fn temporary_path(dir: &Path, prefix: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    dir.join(format!("{prefix}{pid}-{serial}.tmp"))
}

/// `_save`: write the bytes to a temporary file in the same directory, fsync, then replace the
/// destination atomically; the temporary file is removed on any failure.
pub fn atomic_replace(path: &Path, bytes: &[u8], prefix: &str) -> PaperResult<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("state");
    let temp_prefix = format!("{prefix}{stem}-");
    let mut attempt = 0u32;
    let (temp, mut handle) = loop {
        let candidate = temporary_path(dir, &temp_prefix);
        let candidate = if attempt == 0 {
            candidate
        } else {
            candidate.with_extension(format!("{attempt}.tmp"))
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {
                attempt += 1;
            }
            Err(error) => return Err(io_error(error, Some(&candidate))),
        }
    };
    let write_result = (|| -> io::Result<()> {
        handle.write_all(bytes)?;
        handle.flush()?;
        handle.sync_all()?;
        drop(handle);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp);
        return Err(io_error(error, Some(path)));
    }
    if temp.exists() {
        let _ = fs::remove_file(&temp);
    }
    Ok(())
}

/// `_save(path, state)` for state JSON bytes.
pub fn save_state(path: &Path, bytes: &[u8]) -> PaperResult<()> {
    atomic_replace(path, bytes, ".")
}

/// `_load`'s file read: size bound, strict UTF-8 and JSON parse, all reduced to
/// `ValueError("Paper session unavailable or invalid")`.
pub fn read_state(path: &Path) -> PaperResult<String> {
    let unavailable = || PaperError::value("Paper session unavailable or invalid");
    let metadata = fs::metadata(path).map_err(|_| unavailable())?;
    if metadata.len() > MAX_STATE_BYTES {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .map_err(|_| unavailable())?;
    String::from_utf8(bytes).map_err(|_| unavailable())
}

/// Enumerate `home/paper/*.json` candidates for `list_sessions`: sorted by path text, regular
/// files that are not symlinks and whose stem matches `[0-9a-f]{32}`.
pub fn list_state_files(home: &Path) -> PaperResult<Vec<PathBuf>> {
    let folder = paper_folder(home, false)?;
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    let entries = fs::read_dir(&folder).map_err(|error| io_error(error, Some(&folder)))?;
    for entry in entries {
        let entry = entry.map_err(|error| io_error(error, Some(&folder)))?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        // Python `folder.glob("*.json")` is case-insensitive on Windows (`<id>.JSON`
        // matches) and case-sensitive on POSIX.
        #[cfg(windows)]
        let json_extension = name
            .rsplit_once('.')
            .map(|(_, extension)| extension.eq_ignore_ascii_case("json"))
            .unwrap_or(false);
        #[cfg(not(windows))]
        let json_extension = name.ends_with(".json");
        if !json_extension {
            continue;
        }
        let Some(stem) = file_stem(&path) else {
            continue;
        };
        if !valid_session_id(&stem) {
            continue;
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.is_file() {
                    continue;
                }
            }
            Err(_) => continue,
        }
        paths.push(path);
    }
    paths.sort();
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_use_python_oserror_text() {
        let path = Path::new("missing.lock");
        let cases = [
            (
                io::ErrorKind::NotFound,
                "FileNotFoundError",
                "[Errno 2] No such file or directory: 'missing.lock'",
            ),
            (
                io::ErrorKind::PermissionDenied,
                "PermissionError",
                "[Errno 13] Permission denied: 'missing.lock'",
            ),
            (
                io::ErrorKind::AlreadyExists,
                "FileExistsError",
                "[Errno 17] File exists: 'missing.lock'",
            ),
        ];
        for (kind, class, message) in cases {
            let error = io_error(io::Error::from(kind), Some(path));
            assert_eq!(error.class_name(), class);
            assert_eq!(error.message(), message);
        }
        // Windows paths are printed with Python's backslash escaping; a path holding a
        // single quote switches the repr to double quotes.
        let quoted = io_error(
            io::Error::from(io::ErrorKind::NotFound),
            Some(Path::new(r"C:\tmp\a'b.lock")),
        );
        assert_eq!(
            quoted.message(),
            r#"[Errno 2] No such file or directory: "C:\\tmp\\a'b.lock""#
        );
    }
}
