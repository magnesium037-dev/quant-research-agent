//! Model configuration resolution: direct port of `agent.model_config` and the validation
//! half of `agent.client_from_env`.
//!
//! Environment variables `LLM_BASE_URL`, `LLM_MODEL`, `LLM_API_KEY` take priority field by
//! field. Unless all three are present and non-empty, the JSON file named by
//! `QAGENT_CONFIG` (or `~/.reasonix/config.json`) fills the missing fields from `apiKey`,
//! `model`, and `baseUrl`/`base_url`; `source` records `"environment"` or the config path.
//! Defaults are `https://api.deepseek.com` and `deepseek-flash`; the two Reasonix model
//! aliases map to `deepseek-flash`.
//!
//! Python truthiness/value rules are preserved: an empty `baseUrl` falls back to `base_url`;
//! non-string values are kept raw (`baseUrl: 123` stays an int and `client_from_env` raises
//! `AttributeError`; `apiKey: 123`/`true`/`["k"]` are stringified for the HTTP header with
//! `str()`; `model: 7` stays 7; unhashable `model` lists/dicts raise `TypeError` from the
//! alias lookup). Nothing is mutated in `std::env`; `ModelConfig::redactor` emulates the
//! original `os.environ.setdefault("LLM_API_KEY", ...)` for redaction decisions.
//!
//! Home resolution mirrors `Path.home()`/`ntpath.expanduser`: on Windows `USERPROFILE` if the
//! variable exists (even when empty → relative `.reasonix/config.json`), otherwise
//! `HOMEDRIVE` + `HOMEPATH`; on Unix `HOME`. Forward slashes are normalized the way
//! `WindowsPath` does for the default config path.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::endpoint::chat_completions_endpoint;
use crate::error::ModelError;
use crate::pyjson;

pub const DEFAULT_BASE_URL: &str = "https://api.deepseek.com";
pub const DEFAULT_MODEL: &str = "deepseek-flash";
/// `MODEL_ALIASES` from `agent.py`.
pub const MODEL_ALIASES: [(&str, &str); 2] = [
    ("deepseek-v4-flash", "deepseek-flash"),
    ("deepseek-v4-flash-vision-exp", "deepseek-flash"),
];

/// Inputs `model_config` reads: environment variables, the home directory, and file text.
pub trait ConfigSource {
    fn env(&self, name: &str) -> Option<String>;
    fn home_dir(&self) -> Option<PathBuf>;
    fn read_text(&self, path: &Path) -> Result<String, std::io::Error>;
}

/// Real process environment, home directory, and filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemConfigSource;

impl ConfigSource for SystemConfigSource {
    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        system_home_dir()
    }

    fn read_text(&self, path: &Path) -> Result<String, std::io::Error> {
        std::fs::read_to_string(path)
    }
}

/// `WindowsPath` normalization for a home prefix, matching `pathlib.Path(str)` on Windows:
/// forward slashes become backslashes, repeated separators and `.` components are dropped,
/// trailing separators are removed (drive/share roots keep theirs), and `..` components are
/// kept verbatim (pathlib does not resolve them). `""`/`.` as a home prefix normalize to an
/// empty relative prefix so `home / ".reasonix" / "config.json"` renders like pathlib.
pub fn normalize_home_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy().replace('/', "\\");
        let (unc, rest) = match text.strip_prefix("\\\\") {
            Some(rest) => (true, rest),
            None => (false, text.as_str()),
        };
        let (drive, rest) = if rest.len() >= 2
            && rest.as_bytes()[0].is_ascii_alphabetic()
            && rest.as_bytes()[1] == b':'
        {
            (&rest[..2], &rest[2..])
        } else {
            ("", rest)
        };
        let rooted = rest.starts_with('\\');
        let parts: Vec<&str> = rest
            .split('\\')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let joined = parts.join("\\");
        let mut out = String::new();
        if unc {
            out.push_str("\\\\");
            out.push_str(&joined);
        } else if !drive.is_empty() {
            out.push_str(drive);
            if rooted {
                out.push('\\');
            }
            out.push_str(&joined);
        } else if rooted {
            out.push('\\');
            out.push_str(&joined);
        } else {
            out.push_str(&joined);
        }
        PathBuf::from(out)
    }
    #[cfg(not(windows))]
    {
        path
    }
}

/// `Path.home()` / `os.path.expanduser("~")` on Windows and Unix.
pub fn system_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        // ntpath.expanduser: USERPROFILE wins when the variable is present, even if empty.
        if let Some(value) = std::env::var_os("USERPROFILE") {
            return Some(normalize_home_path(PathBuf::from(value)));
        }
        if let Some(home_path) = std::env::var_os("HOMEPATH") {
            let drive = std::env::var_os("HOMEDRIVE").unwrap_or_default();
            let mut full = PathBuf::from(drive);
            full.push(home_path);
            return Some(normalize_home_path(full));
        }
        None
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }
}

/// Offline config source for tests and the differential driver.
#[derive(Debug, Clone, Default)]
pub struct MemoryConfigSource {
    pub env: BTreeMap<String, String>,
    pub home: Option<PathBuf>,
    /// Map from exact path string to file contents; anything else is a missing file (OSError).
    pub files: BTreeMap<String, String>,
}

impl MemoryConfigSource {
    pub fn new() -> Self {
        Self {
            env: BTreeMap::new(),
            home: None,
            files: BTreeMap::new(),
        }
    }

    pub fn with_env(mut self, name: &str, value: &str) -> Self {
        self.env.insert(name.to_string(), value.to_string());
        self
    }

    pub fn with_env_map(mut self, env: BTreeMap<String, String>) -> Self {
        self.env = env;
        self
    }

    pub fn with_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.home = Some(normalize_home_path(home.into()));
        self
    }

    pub fn with_file(mut self, path: &str, text: &str) -> Self {
        self.files.insert(path.to_string(), text.to_string());
        self
    }
}

impl ConfigSource for MemoryConfigSource {
    fn env(&self, name: &str) -> Option<String> {
        self.env.get(name).cloned()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        self.home.clone()
    }

    fn read_text(&self, path: &Path) -> Result<String, std::io::Error> {
        self.files
            .get(&path.to_string_lossy().into_owned())
            .cloned()
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "missing scripted file")
            })
    }
}

/// Resolved model settings (`model_config()` return value). Values keep their JSON types;
/// Debug never prints the key.
#[derive(Clone, PartialEq)]
pub struct ModelConfig {
    pub base_url: Value,
    pub model: Value,
    /// `None` when neither env nor config provided one; raw JSON value otherwise (a config
    /// int/list is kept as-is and stringified with Python `str()` for the HTTP header).
    pub api_key: Option<Value>,
    /// `"environment"` or the config file path.
    pub source: String,
}

fn env_value(source: &dyn ConfigSource, name: &str) -> Option<Value> {
    source.env(name).map(Value::String)
}

impl ModelConfig {
    /// The API key as Python's f-string `Bearer {key}` would render it (truthy string).
    pub fn api_key_string(&self) -> Option<String> {
        let value = self.api_key.as_ref()?;
        if pyjson::py_truthy(value) {
            Some(pyjson::py_str(value))
        } else {
            None
        }
    }

    /// API key for redaction: emulates the process env after `model_config`'s
    /// `os.environ.setdefault("LLM_API_KEY", str(key))`: an existing (even empty) env value
    /// wins; otherwise a truthy config key is stringified; `FEISHU_APP_SECRET` comes from env.
    pub fn redactor(&self) -> crate::redact::Redactor {
        self.redactor_with(&|name| std::env::var(name).ok())
    }

    /// Redactor using an explicit environment lookup (tests / differential driver).
    pub fn redactor_with(
        &self,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> crate::redact::Redactor {
        let feishu = lookup("FEISHU_APP_SECRET").unwrap_or_default();
        let llm_key = match lookup("LLM_API_KEY") {
            Some(existing) => existing,
            None => self.api_key_string().unwrap_or_default(),
        };
        crate::redact::Redactor::new(llm_key, feishu)
    }
}

impl fmt::Debug for ModelConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field(
                "api_key",
                &self
                    .api_key
                    .as_ref()
                    .map(|_| "[REDACTED]".to_string())
                    .unwrap_or_else(|| "None".to_string()),
            )
            .field("source", &self.source)
            .finish()
    }
}

fn or_truthy(current: Option<Value>, fallback: Option<Value>) -> Option<Value> {
    if current.as_ref().is_some_and(pyjson::py_truthy) {
        current
    } else {
        fallback
    }
}

fn alias_model(model: Value) -> Result<Value, ModelError> {
    match &model {
        Value::String(text) => {
            let mapped = MODEL_ALIASES
                .iter()
                .find(|(alias, _)| *alias == text.as_str())
                .map(|(_, target)| (*target).to_string())
                .unwrap_or_else(|| text.clone());
            Ok(Value::String(mapped))
        }
        // `MODEL_ALIASES.get(model, model)`: unhashable list/dict -> TypeError.
        Value::Array(_) | Value::Object(_) => Err(ModelError::exception(
            "TypeError",
            "unhashable type: 'list'/'dict'",
        )),
        other => Ok(other.clone()),
    }
}

/// Direct port of `model_config()`.
pub fn model_config(source: &dyn ConfigSource) -> Result<ModelConfig, ModelError> {
    let mut base_url = env_value(source, "LLM_BASE_URL");
    let mut model = env_value(source, "LLM_MODEL");
    let mut api_key = env_value(source, "LLM_API_KEY");
    let mut origin = "environment".to_string();

    // Python computes the default path unconditionally (Path.home() is called even when the
    // environment is complete).
    let config_path = match source.env("QAGENT_CONFIG") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            let home = source.home_dir().ok_or_else(|| {
                ModelError::exception("RuntimeError", "Could not determine home directory.")
            })?;
            home.join(".reasonix").join("config.json")
        }
    };
    let config_path_text = config_path.display().to_string();

    let all_set = [&base_url, &model, &api_key]
        .iter()
        .all(|value| value.as_ref().is_some_and(pyjson::py_truthy));
    if !all_set {
        // OSError / ValueError(json, including BOM) / TypeError are swallowed by the
        // original; a non-object config root raises AttributeError from `.get`.
        if let Ok(text) = source.read_text(&config_path) {
            match pyjson::loads(&text) {
                Ok(value) => {
                    match value.as_object() {
                        Some(config) => {
                            api_key =
                                or_truthy(api_key, config.get("apiKey").map(pyjson::clone_deep));
                            model = or_truthy(model, config.get("model").map(pyjson::clone_deep));
                            // `values["base_url"] or config.get("baseUrl") or config.get("base_url")`
                            let file_base = config
                                .get("baseUrl")
                                .filter(|value| pyjson::py_truthy(value))
                                .or_else(|| {
                                    config
                                        .get("base_url")
                                        .filter(|value| pyjson::py_truthy(value))
                                })
                                .map(pyjson::clone_deep);
                            base_url = or_truthy(base_url, file_base);
                            let any_value = [&base_url, &model, &api_key]
                                .iter()
                                .any(|value| value.as_ref().is_some_and(pyjson::py_truthy));
                            if any_value {
                                origin = config_path_text.clone();
                            }
                            // Deep configs are parsed by CPython (up to the recursion limit)
                            // and ignored when they contribute nothing; drop iteratively so
                            // the caller's stack cannot overflow.
                            pyjson::drop_deep(value);
                        }
                        None => {
                            let type_name = pyjson::py_type_name(&value);
                            pyjson::drop_deep(value);
                            return Err(ModelError::exception(
                                "AttributeError",
                                format!("'{type_name}' object has no attribute 'get'"),
                            ));
                        }
                    }
                }
                // `except (OSError, ValueError, TypeError)` does not catch RecursionError.
                Err(error) if error.class() == "RecursionError" => return Err(error),
                Err(_) => {}
            }
        }
    }

    let base_url = base_url
        .filter(pyjson::py_truthy)
        .unwrap_or_else(|| Value::String(DEFAULT_BASE_URL.to_string()));
    let model = model
        .filter(pyjson::py_truthy)
        .unwrap_or_else(|| Value::String(DEFAULT_MODEL.to_string()));
    let model = alias_model(model)?;
    Ok(ModelConfig {
        base_url,
        model,
        api_key,
        source: origin,
    })
}

/// Validated configuration for [`crate::client::OpenAiClient`].
#[derive(Clone, PartialEq)]
pub struct ClientConfig {
    /// Raw `LLM_BASE_URL` string as given.
    pub base_url: String,
    /// Full `chat/completions` endpoint after httpx URL normalization.
    pub endpoint: String,
    /// Raw configured model value (usually a string; non-strings preserved).
    pub model: Value,
    /// API key string as sent in `Authorization` (`str()` of the configured value).
    pub api_key: String,
    /// Key used for `stream_preview` redaction (env `LLM_API_KEY` wins over a config key, as
    /// in Python after `os.environ.setdefault`).
    pub redact_api_key: String,
    pub source: String,
}

impl ClientConfig {
    pub fn new(
        base_url: impl Into<String>,
        model: impl Into<String>,
        api_key: impl Into<String>,
        source: impl Into<String>,
    ) -> Result<Self, ModelError> {
        let base_url = base_url.into();
        let endpoint = chat_completions_endpoint(&base_url)?;
        let api_key = api_key.into();
        Ok(Self {
            base_url,
            endpoint,
            model: Value::String(model.into()),
            redact_api_key: api_key.clone(),
            api_key,
            source: source.into(),
        })
    }
}

impl fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConfig")
            .field("base_url", &self.base_url)
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .field("api_key", &"[REDACTED]")
            .field("source", &self.source)
            .finish()
    }
}

/// Port of `client_from_env` up to (and including) URL validation and endpoint construction.
pub fn resolve_client_config(source: &dyn ConfigSource) -> Result<ClientConfig, ModelError> {
    let config = model_config(source)?;
    let mut missing: Vec<&str> = Vec::new();
    if !pyjson::py_truthy(&config.base_url) {
        missing.push("LLM_BASE_URL");
    }
    if !pyjson::py_truthy(&config.model) {
        missing.push("LLM_MODEL");
    }
    if !config.api_key.as_ref().is_some_and(pyjson::py_truthy) {
        missing.push("LLM_API_KEY");
    }
    if !missing.is_empty() {
        return Err(ModelError::value_error(format!(
            "缺少模型配置: {}",
            missing.join(", ")
        )));
    }
    // `urlsplit(config["base_url"])`: non-string base_url values fail before any URL rule is
    // checked. Lists/dicts are unhashable in `urlsplit`'s scheme/cache logic → `TypeError`;
    // other non-strings (`123`, `true`, ...) raise `AttributeError`.
    let base_url = match &config.base_url {
        Value::String(text) => text.as_str(),
        Value::Array(_) => {
            return Err(ModelError::exception(
                "TypeError",
                "unhashable type: 'list'",
            ));
        }
        Value::Object(_) => {
            return Err(ModelError::exception(
                "TypeError",
                "unhashable type: 'dict'",
            ));
        }
        other => {
            return Err(ModelError::exception(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'decode'",
                    pyjson::py_type_name(other)
                ),
            ));
        }
    };
    let endpoint = chat_completions_endpoint(base_url)?;
    let api_key = config.api_key_string().unwrap_or_default();
    // Python after model_config: env LLM_API_KEY (possibly "") if present, else the config
    // key stringified by os.environ.setdefault.
    let redact_api_key = match source.env("LLM_API_KEY") {
        Some(existing) => existing,
        None => api_key.clone(),
    };
    Ok(ClientConfig {
        base_url: base_url.to_string(),
        endpoint,
        model: config.model,
        api_key,
        redact_api_key,
        source: config.source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &Value) -> &str {
        value.as_str().expect("string value")
    }

    #[test]
    fn environment_wins_and_defaults_apply() {
        let source = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_env("LLM_API_KEY", "sk-env")
            .with_env("LLM_MODEL", "deepseek-v4-flash");
        let config = model_config(&source).unwrap();
        assert_eq!(text(&config.base_url), DEFAULT_BASE_URL);
        assert_eq!(text(&config.model), "deepseek-flash");
        assert_eq!(config.api_key_string().as_deref(), Some("sk-env"));
        assert_eq!(config.source, "environment");
        assert_eq!(config.redactor().llm_api_key, "sk-env");
    }

    #[test]
    fn reasonix_config_fills_missing_fields_and_records_source() {
        let path = normalize_home_path(PathBuf::from("/home/tester"))
            .join(".reasonix")
            .join("config.json");
        let path_text = path.to_string_lossy().into_owned();
        let source = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_file(
                &path_text,
                r#"{"apiKey":"sk-file","model":"deepseek-v4-flash-vision-exp","baseUrl":"https://file.example/v1"}"#,
            );
        let config = model_config(&source).unwrap();
        assert_eq!(text(&config.base_url), "https://file.example/v1");
        assert_eq!(text(&config.model), "deepseek-flash");
        assert_eq!(config.api_key_string().as_deref(), Some("sk-file"));
        assert_eq!(config.source, path_text);
        assert_eq!(
            config.redactor_with(&|name| source.env(name)).llm_api_key,
            "sk-file"
        );
    }

    #[test]
    fn explicit_qagent_config_and_base_url_alias() {
        let source = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_env("QAGENT_CONFIG", "/tmp/cfg.json")
            .with_env("LLM_MODEL", "custom")
            .with_file(
                "/tmp/cfg.json",
                r#"{"apiKey":"k","base_url":"http://127.0.0.1:18789/v1"}"#,
            );
        let config = model_config(&source).unwrap();
        assert_eq!(text(&config.base_url), "http://127.0.0.1:18789/v1");
        assert_eq!(text(&config.model), "custom");
        assert_eq!(config.source, "/tmp/cfg.json");
        let client = resolve_client_config(&source).unwrap();
        assert_eq!(
            client.endpoint,
            "http://127.0.0.1:18789/v1/chat/completions"
        );
    }

    #[test]
    fn missing_config_message_lists_only_missing_fields() {
        let source = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_env("LLM_MODEL", "fake");
        let error = resolve_client_config(&source).unwrap_err();
        assert_eq!(error.visible_text(), "缺少模型配置: LLM_API_KEY");
        let none = MemoryConfigSource::new().with_home("/home/tester");
        let error = resolve_client_config(&none).unwrap_err();
        assert_eq!(error.visible_text(), "缺少模型配置: LLM_API_KEY");
    }

    #[test]
    fn empty_base_url_falls_back_to_alias_and_non_strings_keep_python_semantics() {
        let source = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c1.json")
            .with_file(
                "/tmp/c1.json",
                r#"{"apiKey":"k","baseUrl":"","base_url":"https://alias.example/v1"}"#,
            );
        assert_eq!(
            text(&model_config(&source).unwrap().base_url),
            "https://alias.example/v1"
        );
        let null_alias = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c2.json")
            .with_file(
                "/tmp/c2.json",
                r#"{"apiKey":"k","baseUrl":null,"base_url":"https://alias.example/v1"}"#,
            );
        assert_eq!(
            text(&model_config(&null_alias).unwrap().base_url),
            "https://alias.example/v1"
        );
        let int_key = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c3.json")
            .with_file(
                "/tmp/c3.json",
                r#"{"apiKey":123,"baseUrl":"https://api.example/v1"}"#,
            );
        let config = model_config(&int_key).unwrap();
        assert_eq!(config.api_key, Some(Value::from(123)));
        assert_eq!(config.api_key_string().as_deref(), Some("123"));
        let client = resolve_client_config(&int_key).unwrap();
        assert_eq!(client.api_key, "123");
        let list_key = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c4.json")
            .with_file(
                "/tmp/c4.json",
                r#"{"apiKey":["k"],"baseUrl":"https://api.example/v1"}"#,
            );
        assert_eq!(resolve_client_config(&list_key).unwrap().api_key, "['k']");
        let bool_key = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c5.json")
            .with_file(
                "/tmp/c5.json",
                r#"{"apiKey":true,"baseUrl":"https://api.example/v1"}"#,
            );
        assert_eq!(resolve_client_config(&bool_key).unwrap().api_key, "True");
        let int_url = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c6.json")
            .with_file("/tmp/c6.json", r#"{"apiKey":"k","baseUrl":123}"#);
        assert_eq!(model_config(&int_url).unwrap().base_url, Value::from(123));
        assert_eq!(
            resolve_client_config(&int_url).unwrap_err().class(),
            "AttributeError"
        );
        let int_model = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c7.json")
            .with_file(
                "/tmp/c7.json",
                r#"{"apiKey":"k","model":7,"baseUrl":"https://api.example/v1"}"#,
            );
        assert_eq!(model_config(&int_model).unwrap().model, Value::from(7));
        let list_model = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c8.json")
            .with_file(
                "/tmp/c8.json",
                r#"{"apiKey":"k","model":["m"],"baseUrl":"https://api.example/v1"}"#,
            );
        assert_eq!(model_config(&list_model).unwrap_err().class(), "TypeError");
    }

    #[test]
    fn invalid_config_json_is_ignored_but_non_object_root_raises_attribute_error() {
        let path = normalize_home_path(PathBuf::from("/home/tester"))
            .join(".reasonix")
            .join("config.json");
        let path_text = path.to_string_lossy().into_owned();
        let bad = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_file(&path_text, "{not json");
        let config = model_config(&bad).unwrap();
        assert_eq!(config.source, "environment");
        let list = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_file(&path_text, "[]");
        let error = model_config(&list).unwrap_err();
        assert_eq!(error.class(), "AttributeError");
        assert_eq!(error.visible_text(), "AttributeError");
    }

    #[test]
    fn redactor_key_matches_setdefault_semantics() {
        let file_key = MemoryConfigSource::new()
            .with_env("QAGENT_CONFIG", "/tmp/c.json")
            .with_file("/tmp/c.json", r#"{"apiKey":"sk-file"}"#);
        let config = model_config(&file_key).unwrap();
        assert_eq!(config.redactor().llm_api_key, "sk-file");
        let empty_env = MemoryConfigSource::new()
            .with_env("LLM_API_KEY", "")
            .with_env("QAGENT_CONFIG", "/tmp/c.json")
            .with_file("/tmp/c.json", r#"{"apiKey":"sk-file"}"#);
        let config = model_config(&empty_env).unwrap();
        let redactor = config.redactor_with(&|name| empty_env.env(name));
        assert_eq!(redactor.llm_api_key, "");
        assert_eq!(config.api_key_string().as_deref(), Some("sk-file"));
    }
}
