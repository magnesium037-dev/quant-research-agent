//! Direct pure-Rust port of `src/qagent/materials.py` (ADR-007).
//!
//! Public entry points:
//! - [`read_material`] / [`read_material_async`]: default production configuration
//!   (public HTTP(S) only, system DNS, platform TLS roots, 10 MiB / 1M chars / 20 s / 3 redirects).
//! - [`Materials`] / [`Options`]: configurable instance for tests and the offline
//!   differential driver. `Options::default()` is the production policy; the
//!   `allow_loopback_for_tests` policy and [`StaticResolver`] are test/fixture hooks only.
//! - [`Materials::parse`]: pure offline `_parse` for already-fetched bodies (golden tests).
//! - [`Materials::fetch`]: `_fetch`-level fetch whose timeout is `"Material download timed out"`;
//!   [`Materials::read_material`] maps any timeout to the agent-visible
//!   `TimeoutError("Material fetch or parsing exceeded 20s")`.

mod fetch;
mod model;
mod parse;
mod policy;

pub use fetch::Fetched;
pub use model::{
    ErrorKind, Limits, MaterialDocument, MaterialError, MaterialItem, SourceType,
    DEFAULT_MAX_BYTES, DEFAULT_MAX_REDIRECTS, DEFAULT_MAX_TEXT, DEFAULT_TIMEOUT,
};
pub use policy::{IpPolicy, Resolver, StaticResolver, SystemResolver};

use crate::model::{ERR_INVALID_LOCATION, ERR_LOCAL_KIND, ERR_NETWORK, ERR_TOTAL_TIMEOUT};
use crate::policy::{authorize_local, path_name_and_suffix};
use chrono::Utc;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// TLS trust configuration. `Platform` uses reqwest's rustls platform verifier
/// (system root store). `CustomRoots` trusts only the supplied PEM roots and is meant
/// for offline TLS tests; production code must leave the default.
#[derive(Debug, Clone, Default)]
pub enum TlsMode {
    #[default]
    Platform,
    CustomRoots(Vec<Vec<u8>>),
}

/// Configuration for a [`Materials`] instance. `Default` is the production setup.
#[derive(Clone)]
pub struct Options {
    pub limits: Limits,
    pub policy: IpPolicy,
    pub resolver: Arc<dyn Resolver>,
    pub tls: TlsMode,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            policy: IpPolicy::public_only(),
            resolver: Arc::new(SystemResolver),
            tls: TlsMode::Platform,
        }
    }
}

/// Reusable, configurable materials reader.
#[derive(Clone)]
pub struct Materials {
    options: Options,
}

impl Default for Materials {
    fn default() -> Self {
        Self::new()
    }
}

fn is_remote(location: &str) -> bool {
    // Python: only the exact lowercase prefixes take the remote branch; `HTTP://...`
    // falls through to the local authorization path.
    location.starts_with("http://") || location.starts_with("https://")
}

fn validate_location(location: &str) -> Result<(), MaterialError> {
    // Python `len(location)` counts code points (not UTF-8 bytes).
    if location.is_empty() || location.chars().count() > 8192 {
        return Err(MaterialError::value(ERR_INVALID_LOCATION));
    }
    Ok(())
}

impl Materials {
    pub fn new() -> Self {
        Self::with_options(Options::default())
    }

    pub fn with_options(options: Options) -> Self {
        Self { options }
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Pure `_parse` for an already-fetched body (offline goldens, retries, tests).
    pub fn parse(
        &self,
        body: &[u8],
        content_type: &str,
        location: &str,
    ) -> Result<MaterialDocument, MaterialError> {
        parse::parse_document(body, content_type, location, &self.options.limits)
    }

    /// `_fetch`-level fetch. Its timeout is `TimeoutError("Material download timed out")`.
    pub async fn fetch(&self, url: &str) -> Result<Fetched, MaterialError> {
        validate_location(url)?;
        let deadline = Instant::now() + self.options.limits.timeout;
        fetch::fetch_with_deadline(url, &self.options.limits, &self.options, deadline).await
    }

    /// `read_material(location, allowed_files)` with the instance's limits/policy.
    ///
    /// Remote reads use one total deadline (default 20 s) covering DNS, connect, TLS,
    /// redirects, body read and parsing; timeouts surface as `TimeoutError`
    /// (`agent_message() == "TimeoutError"`), matching the old parent-process hard
    /// timeout. Local reads never touch the network before authorization.
    pub async fn read_material(
        &self,
        location: &str,
        allowed_files: &[PathBuf],
    ) -> Result<MaterialDocument, MaterialError> {
        validate_location(location)?;
        if !is_remote(location) {
            return self.read_local(location, allowed_files);
        }
        let deadline = Instant::now() + self.options.limits.timeout;
        let fetched = match fetch::fetch_with_deadline(
            location,
            &self.options.limits,
            &self.options,
            deadline,
        )
        .await
        {
            Ok(fetched) => fetched,
            Err(err) if err.kind() == ErrorKind::Timeout => {
                return Err(MaterialError::timeout(ERR_TOTAL_TIMEOUT));
            }
            Err(err) => return Err(err),
        };

        // Parse off the async worker and under the same total deadline. A stuck PDF/HTML
        // parse cannot be force-killed in-process; the timeout only stops waiting.
        let limits = self.options.limits.clone();
        let body = fetched.body;
        let content_type = fetched.content_type;
        let final_url = fetched.final_url;
        let parse_task = tokio::task::spawn_blocking(move || {
            parse::parse_document(&body, &content_type, &final_url, &limits)
        });
        match tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), parse_task).await {
            Err(_) => Err(MaterialError::timeout(ERR_TOTAL_TIMEOUT)),
            Ok(Err(_)) => Err(MaterialError::value(ERR_NETWORK)),
            Ok(Ok(result)) => result,
        }
    }

    /// Blocking form of [`Materials::read_material`] for synchronous callers (the app's
    /// tool dispatcher uses it for fixture-injected `Materials` instances).
    ///
    /// Runs on a fresh current-thread runtime, or on a scoped OS thread when the caller is
    /// already inside a Tokio runtime, so it is safe from both sync and async contexts.
    /// Local reads follow the same direct, no-runtime path as the free [`read_material`].
    pub fn read_material_blocking(
        &self,
        location: &str,
        allowed_files: &[PathBuf],
    ) -> Result<MaterialDocument, MaterialError> {
        validate_location(location)?;
        if !is_remote(location) {
            return self.read_local(location, allowed_files);
        }
        let materials = self.clone();
        let location = location.to_owned();
        let allowed = allowed_files.to_vec();
        let run = move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| MaterialError::value(ERR_NETWORK))?;
            runtime.block_on(materials.read_material(&location, &allowed))
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            std::thread::scope(|scope| {
                scope
                    .spawn(run)
                    .join()
                    .unwrap_or_else(|_| Err(MaterialError::value(ERR_NETWORK)))
            })
        } else {
            run()
        }
    }

    fn read_local(
        &self,
        location: &str,
        allowed_files: &[PathBuf],
    ) -> Result<MaterialDocument, MaterialError> {
        // Authorization is a pure string-key comparison: no `canonicalize`, `metadata`,
        // `open` or UNC/SMB resolution happens before this check.
        let expanded = authorize_local(location, allowed_files)?;
        let path =
            std::fs::canonicalize(&expanded).map_err(|_| MaterialError::value(ERR_LOCAL_KIND))?;
        let source = display_path(&path);
        let suffix = path_name_and_suffix(&source).1;
        if !matches!(suffix.as_str(), ".txt" | ".md" | ".pdf") {
            return Err(MaterialError::value(ERR_LOCAL_KIND));
        }
        // `is_file` follows symlinks; canonicalize already resolved them.
        let metadata =
            std::fs::metadata(&path).map_err(|_| MaterialError::value(ERR_LOCAL_KIND))?;
        if !metadata.is_file() {
            return Err(MaterialError::value(ERR_LOCAL_KIND));
        }
        let mut file = std::fs::File::open(&path).map_err(map_io_error)?;
        let mut body = Vec::new();
        let limit = self.options.limits.max_bytes.saturating_add(1);
        file.by_ref()
            .take(u64::try_from(limit).unwrap_or(u64::MAX))
            .read_to_end(&mut body)
            .map_err(map_io_error)?;
        // `_parse` performs the `len(body) > MAX_BYTES` check with the fixed message.
        self.parse(&body, "", &source)
    }
}

fn map_io_error(err: std::io::Error) -> MaterialError {
    use std::io::ErrorKind as IoKind;
    match err.kind() {
        IoKind::PermissionDenied => MaterialError::other("PermissionError"),
        IoKind::NotFound => MaterialError::other("FileNotFoundError"),
        _ => MaterialError::other("OSError"),
    }
}

/// Normalize a canonical Windows path for `source` (Python `Path.resolve()` has no
/// `\\?\` verbatim prefix; Rust `canonicalize` does).
fn display_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            return rest.to_owned();
        }
    }
    raw.into_owned()
}

fn run_read_blocking(
    location: &str,
    allowed_files: &[PathBuf],
) -> Result<MaterialDocument, MaterialError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| MaterialError::value(ERR_NETWORK))?;
    let materials = Materials::new();
    runtime.block_on(materials.read_material(location, allowed_files))
}

/// Synchronous convenience matching `materials.read_material(location, allowed_files)`.
///
/// Safe to call from inside an async runtime: remote work runs on a fresh OS thread with
/// its own runtime (local files are read directly without a runtime).
pub fn read_material(
    location: &str,
    allowed_files: &[PathBuf],
) -> Result<MaterialDocument, MaterialError> {
    validate_location(location)?;
    if !is_remote(location) {
        return Materials::new().read_local(location, allowed_files);
    }
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|scope| {
            scope
                .spawn(|| run_read_blocking(location, allowed_files))
                .join()
                .unwrap_or_else(|_| Err(MaterialError::value(ERR_NETWORK)))
        })
    } else {
        run_read_blocking(location, allowed_files)
    }
}

/// Async default-configuration entry point for agent tool integration.
pub async fn read_material_async(
    location: &str,
    allowed_files: &[PathBuf],
) -> Result<MaterialDocument, MaterialError> {
    Materials::new()
        .read_material(location, allowed_files)
        .await
}

/// The `fetched_at` formatter used by `_parse` (exposed for tests/integration).
pub fn format_fetched_at(now: chrono::DateTime<Utc>) -> String {
    parse::python_isoformat_utc(now)
}

/// Warning/error literals used by the parser, re-exported for downstream assertions.
pub mod texts {
    pub use crate::model::{
        COMMUNITY_WARNING, ERR_BLOCKED_DNS, ERR_ENCODING, ERR_FETCH_TIMEOUT,
        ERR_HTML_NO_PARAGRAPHS, ERR_INVALID_LOCATION, ERR_LOCAL_KIND, ERR_NETWORK,
        ERR_NOT_AUTHORIZED, ERR_ONLY_PUBLIC, ERR_PDF_ENCRYPTED, ERR_PDF_NONE, ERR_PDF_TEXT_LIMIT,
        ERR_REDIRECT, ERR_SIZE, ERR_TEXT_LIMIT, ERR_TOTAL_TIMEOUT, ERR_UNSUPPORTED, HTML_WARNING,
        UNTRUSTED_WARNING,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetched_at_matches_python_isoformat_shape() {
        use chrono::TimeZone;
        let with_micros = Utc.with_ymd_and_hms(2026, 12, 20, 2, 10, 0).unwrap()
            + chrono::Duration::microseconds(123456);
        assert_eq!(
            format_fetched_at(with_micros),
            "2026-12-20T02:10:00.123456+00:00"
        );
        let no_micros = Utc.with_ymd_and_hms(2026, 12, 20, 2, 10, 0).unwrap();
        assert_eq!(format_fetched_at(no_micros), "2026-12-20T02:10:00+00:00");
    }

    #[test]
    fn location_validation_uses_code_points() {
        assert_eq!(
            validate_location("").unwrap_err().message(),
            ERR_INVALID_LOCATION
        );
        assert!(validate_location(&"中".repeat(8192)).is_ok());
        assert_eq!(
            validate_location(&"中".repeat(8193)).unwrap_err().message(),
            ERR_INVALID_LOCATION
        );
    }

    #[test]
    fn uppercase_scheme_falls_through_to_local_branch() {
        assert!(!is_remote("HTTP://example.com/x"));
        assert!(!is_remote("Https://example.com/x"));
        assert!(is_remote("https://example.com/x"));
        assert!(is_remote("http://example.com/x"));
    }
}
