//! `QAGENT_HOME` resolution matching the original's
//! `Path(os.environ.get("QAGENT_HOME", str(Path.home() / ".qagent"))).expanduser().resolve()`.
//!
//! The Windows rules mirror `ntpath.expanduser` (including `~user` and the
//! `USERPROFILE` / `HOMEDRIVE` + `HOMEPATH` order) and `Path.resolve()` (lexical
//! normalization plus canonicalizing the longest existing prefix). Paths the Rust
//! side cannot represent as UTF-8 return `Ok(None)` so the front door falls back to
//! the original instead of guessing.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use store::StoreError;

/// The environment variables the home rules read. Injected in tests instead of mutating
/// the process environment.
#[derive(Debug, Clone, Default)]
pub struct UserEnv {
    pub qagent_home: Option<OsString>,
    pub userprofile: Option<OsString>,
    pub homedrive: Option<OsString>,
    pub homepath: Option<OsString>,
    pub username: Option<OsString>,
    #[cfg(not(windows))]
    pub home: Option<OsString>,
}

impl UserEnv {
    pub fn from_process() -> Self {
        Self {
            qagent_home: std::env::var_os("QAGENT_HOME"),
            userprofile: std::env::var_os("USERPROFILE"),
            homedrive: std::env::var_os("HOMEDRIVE"),
            homepath: std::env::var_os("HOMEPATH"),
            username: std::env::var_os("USERNAME"),
            #[cfg(not(windows))]
            home: std::env::var_os("HOME"),
        }
    }
}

/// `pathlib.Path.expanduser` raises `RuntimeError("Could not determine home directory.")`.
#[derive(Debug)]
struct ExpandError;

/// `home = Path(raw).expanduser().resolve()`; `Ok(None)` means "not handled, fall back".
pub fn home_from(env: &UserEnv, cwd: &Path) -> Result<Option<PathBuf>, StoreError> {
    let raw: OsString = match &env.qagent_home {
        Some(value) => value.clone(),
        None => {
            let Some(home) = expand_user(OsStr::new("~"), env).map_err(expand_error)? else {
                return Ok(None);
            };
            home.join(".qagent").into_os_string()
        }
    };
    let Some(expanded) = expand_user(&raw, env).map_err(expand_error)? else {
        return Ok(None);
    };
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    };
    Ok(Some(resolve_existing_prefix(&normalize_lexical(&absolute))))
}

/// `str(Path(raw).expanduser().resolve(strict=True))` for `ask`/`chat --file`: `None` when the
/// original would raise (missing path, unresolvable `~user`, non-UTF-8) so the caller can fall
/// back to the original and keep its exact error text.
pub fn resolve_strict(raw: &OsStr, env: &UserEnv, cwd: &Path) -> Option<PathBuf> {
    let expanded = expand_user(raw, env).ok()??;
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    };
    std::fs::canonicalize(&absolute).ok().map(strip_verbatim)
}

fn expand_error(_error: ExpandError) -> StoreError {
    StoreError::new("RuntimeError", "Could not determine home directory.")
}

/// `Path.expanduser()`; `Ok(None)` on a non-UTF-8 path.
fn expand_user(raw: &OsStr, env: &UserEnv) -> Result<Option<PathBuf>, ExpandError> {
    let Some(text) = raw.to_str() else {
        return Ok(None);
    };
    if !text.starts_with('~') {
        return Ok(Some(PathBuf::from(text)));
    }
    let bytes = text.as_bytes();
    let mut index = 1;
    while index < bytes.len() && !is_separator(bytes[index]) {
        index += 1;
    }
    let Some(mut userhome) = user_home(env) else {
        return Err(ExpandError);
    };
    if index != 1 {
        let target_user = &text[1..index];
        let current_user = env.username.as_deref().and_then(OsStr::to_str);
        if current_user != Some(target_user) {
            // `ntpath.expanduser`: only guess `~user` when the profile directory is named
            // after the current user.
            let basename = userhome.file_name().and_then(OsStr::to_str);
            if current_user != basename {
                return Err(ExpandError);
            }
            let Some(parent) = userhome.parent() else {
                return Err(ExpandError);
            };
            userhome = parent.join(target_user);
        }
    }
    let mut joined = userhome.into_os_string();
    joined.push(&text[index..]);
    let result = PathBuf::from(joined);
    if result.to_str().is_some_and(|value| value.starts_with('~')) {
        return Err(ExpandError);
    }
    Ok(Some(result))
}

fn is_separator(byte: u8) -> bool {
    byte == b'/' || (cfg!(windows) && byte == b'\\')
}

#[cfg(windows)]
fn user_home(env: &UserEnv) -> Option<PathBuf> {
    if let Some(profile) = &env.userprofile {
        return Some(PathBuf::from(profile));
    }
    let homepath = env.homepath.as_ref()?;
    let mut home = env
        .homedrive
        .as_ref()
        .map_or_else(PathBuf::new, PathBuf::from);
    home.push(homepath);
    Some(home)
}

#[cfg(not(windows))]
fn user_home(env: &UserEnv) -> Option<PathBuf> {
    env.home.as_ref().map(PathBuf::from)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(Component::CurDir.as_os_str());
    }
    out
}

/// `os.path.realpath(path, strict=False)`: canonicalize the longest existing prefix and
/// reattach the missing tail without creating anything.
fn resolve_existing_prefix(path: &Path) -> PathBuf {
    let mut tail: Vec<OsString> = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(canonical) = std::fs::canonicalize(&current) {
            let mut result = strip_verbatim(canonical);
            for part in tail.iter().rev() {
                result.push(part);
            }
            return result;
        }
        match (current.file_name(), current.parent()) {
            (Some(name), Some(parent)) if parent != current => {
                tail.push(name.to_os_string());
                current = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// `GetFinalPathNameByHandle`-style canonical paths carry `\\?\`; Python's `Path.resolve()`
/// returns the ordinary drive/UNC form. Match that.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest.to_string());
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "qagent-app-home-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn env(
        userprofile: Option<&str>,
        homedrive: Option<&str>,
        homepath: Option<&str>,
        username: Option<&str>,
        qagent_home: Option<&str>,
    ) -> UserEnv {
        UserEnv {
            qagent_home: qagent_home.map(OsString::from),
            userprofile: userprofile.map(OsString::from),
            homedrive: homedrive.map(OsString::from),
            homepath: homepath.map(OsString::from),
            username: username.map(OsString::from),
            #[cfg(not(windows))]
            home: None,
        }
    }

    fn parts(path: &Path) -> Vec<String> {
        path.components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn expand_user_matches_ntpath() {
        let base = env(Some(r"C:\Users\demo"), None, None, Some("demo"), None);
        for raw in ["~", "~/x", r"~\x"] {
            let expanded = expand_user(OsStr::new(raw), &base).unwrap().unwrap();
            let expected = if raw == "~" {
                r"C:\Users\demo"
            } else {
                r"C:\Users\demo\x"
            };
            assert_eq!(parts(&expanded), parts(Path::new(expected)), "{raw}");
        }
        let other = expand_user(OsStr::new("~foo/x"), &base).unwrap().unwrap();
        assert_eq!(parts(&other), parts(Path::new(r"C:\Users\foo\x")));
        let same = expand_user(OsStr::new("~demo/x"), &base).unwrap().unwrap();
        assert_eq!(parts(&same), parts(Path::new(r"C:\Users\demo\x")));
        let unknown = env(Some(r"C:\Users\demo"), None, None, Some("someone"), None);
        assert!(expand_user(OsStr::new("~foo/x"), &unknown).is_err());

        let fallback = env(None, Some("D:"), Some(r"\Data\demo"), Some("demo"), None);
        let expanded = expand_user(OsStr::new("~/notes"), &fallback)
            .unwrap()
            .unwrap();
        assert_eq!(parts(&expanded), parts(Path::new(r"D:\Data\demo\notes")));

        let none = env(None, None, None, None, None);
        assert!(expand_user(OsStr::new("~"), &none).is_err());
        assert_eq!(
            expand_user(OsStr::new("relative"), &none).unwrap().unwrap(),
            PathBuf::from("relative")
        );
    }

    #[test]
    fn home_from_resolves_relative_expands_tilde_and_keeps_missing_tail() {
        let temp = TempDir::new("resolve");
        let root = temp.0.clone();
        let work = root.join("work");
        let home = root.join("home");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(&home).unwrap();
        let canonical_home = strip_verbatim(fs::canonicalize(&home).unwrap());

        let relative = UserEnv {
            qagent_home: Some(OsString::from("relative/../target")),
            ..env(home.to_str(), None, None, None, None)
        };
        assert_eq!(
            home_from(&relative, &work).unwrap().unwrap(),
            strip_verbatim(fs::canonicalize(&work).unwrap()).join("target")
        );

        let default = env(home.to_str(), None, None, None, None);
        assert_eq!(
            home_from(&default, &work).unwrap().unwrap(),
            canonical_home.join(".qagent")
        );

        let tilde = env(home.to_str(), None, None, None, Some("~/nested/.qagent"));
        assert_eq!(
            home_from(&tilde, &work).unwrap().unwrap(),
            canonical_home.join("nested").join(".qagent")
        );

        let empty = env(home.to_str(), None, None, None, Some(""));
        assert_eq!(
            home_from(&empty, &work).unwrap().unwrap(),
            strip_verbatim(fs::canonicalize(&work).unwrap())
        );

        let parent = env(home.to_str(), None, None, None, Some("a/../b"));
        assert_eq!(
            home_from(&parent, &work).unwrap().unwrap(),
            strip_verbatim(fs::canonicalize(&work).unwrap()).join("b")
        );
    }

    #[test]
    fn unresolvable_home_is_a_runtime_error_like_pathlib() {
        let none = env(None, None, None, None, Some("~"));
        let error = home_from(&none, Path::new(".")).unwrap_err();
        assert_eq!(error.class, "RuntimeError");
        let default = env(None, None, None, None, None);
        let error = home_from(&default, Path::new(".")).unwrap_err();
        assert_eq!(error.class, "RuntimeError");
    }
}
