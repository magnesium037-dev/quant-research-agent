//! Model configuration resolution: direct port of `agent.model_config` and the validation
//! half of `agent.client_from_env`.
//!
//! Environment variables `LLM_BASE_URL`, `LLM_MODEL`, `LLM_API_KEY` take priority field by
//! field. Unless all three are present and non-empty, the JSON file named by
//! `QAGENT_CONFIG` (or `~/.reasonix/config.json`) fills the missing fields from `apiKey`,
//! `model`, and `baseUrl`/`base_url`; `source` records `"environment"` or the config path.
//! Defaults are `https://api.deepseek.com` and `deepseek-flash`; the two Reasonix model
//! aliases map to `deepseek-flash`.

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
/// Tests and the differential driver inject [`MemoryConfigSource`]; production uses
/// [`SystemConfigSource`].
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

/// `Path.home()` / `os.path.expanduser("~")` on Windows and Unix.
pub fn system_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(value) = std::env::var_os("USERPROFILE") {
            if !value.is_empty() {
                return Some(PathBuf::from(value));
            }
        }
        if let Some(home_path) = std::env::var_os("HOMEPATH") {
            let drive = std::env::var_os("HOMEDRIVE").unwrap_or_default();
            let mut full = PathBuf::from(drive);
            full.push(home_path);
            return Some(full);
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
        self.home = Some(home.into());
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

/// Resolved model settings (`model_config()` return value). Debug never prints the key.
#[derive(Clone, PartialEq, Eq)]
pub struct ModelConfig {
    pub base_url: String,
    pub model: String,
    /// `None` when neither env nor config provided one; `Some("")` when explicitly empty.
    pub api_key: Option<String>,
    /// `"environment"` or the config file path.
    pub source: String,
}

impl ModelConfig {
    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref().filter(|value| !value.is_empty())
    }

    /// Mirrors `os.environ.setdefault("LLM_API_KEY", str(values["api_key"]))` without
    /// mutating process globals: redactors should include this key when it came from a file.
    pub fn redactor(&self) -> crate::redact::Redactor {
        let mut redactor = crate::redact::Redactor::from_env();
        if let Some(key) = self.api_key() {
            redactor = redactor.with_api_key(key);
        }
        redactor
    }
}

impl fmt::Debug for ModelConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "[REDACTED]".to_string()),
            )
            .field("source", &self.source)
            .finish()
    }
}

fn config_string(map: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    match map.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn or_value(current: Option<String>, fallback: Option<String>) -> Option<String> {
    if current.as_deref().is_some_and(|value| !value.is_empty()) {
        current
    } else {
        fallback
    }
}

/// Direct port of `model_config()`.
pub fn model_config(source: &dyn ConfigSource) -> Result<ModelConfig, ModelError> {
    let mut base_url = source.env("LLM_BASE_URL");
    let mut model = source.env("LLM_MODEL");
    let mut api_key = source.env("LLM_API_KEY");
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
        .all(|value| value.as_deref().is_some_and(|text| !text.is_empty()));
    if !all_set {
        // OSError / ValueError(json) / TypeError are swallowed by the original; a non-object
        // config root raises AttributeError from `.get` and is not caught.
        if let Ok(text) = source.read_text(&config_path) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                match value.as_object() {
                    Some(config) => {
                        api_key = or_value(api_key, config_string(config, "apiKey"));
                        model = or_value(model, config_string(config, "model"));
                        base_url = or_value(
                            base_url,
                            config_string(config, "baseUrl")
                                .or_else(|| config_string(config, "base_url")),
                        );
                        let any_value = [&base_url, &model, &api_key]
                            .iter()
                            .any(|value| value.as_deref().is_some_and(|text| !text.is_empty()));
                        if any_value {
                            origin = config_path_text.clone();
                        }
                    }
                    None => {
                        return Err(ModelError::exception(
                            "AttributeError",
                            format!(
                                "'{}' object has no attribute 'get'",
                                pyjson::py_type_name(&value)
                            ),
                        ));
                    }
                }
            }
        }
    }

    let base_url = base_url
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
    let model = model
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_string());
    let model = MODEL_ALIASES
        .iter()
        .find(|(alias, _)| *alias == model)
        .map(|(_, target)| (*target).to_string())
        .unwrap_or(model);
    Ok(ModelConfig {
        base_url,
        model,
        api_key,
        source: origin,
    })
}

/// Validated configuration for [`crate::client::OpenAiClient`].
#[derive(Clone, PartialEq, Eq)]
pub struct ClientConfig {
    /// Raw `LLM_BASE_URL` as given (the SDK stores it after trailing-slash normalization).
    pub base_url: String,
    /// Full `chat/completions` endpoint.
    pub endpoint: String,
    pub model: String,
    pub api_key: String,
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
        Ok(Self {
            base_url,
            endpoint,
            model: model.into(),
            api_key: api_key.into(),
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

/// Port of `client_from_env` up to (and including) URL validation: resolves config, checks
/// for missing values, and builds the endpoint. No network or client object is created.
pub fn resolve_client_config(source: &dyn ConfigSource) -> Result<ClientConfig, ModelError> {
    let config = model_config(source)?;
    let mut missing: Vec<&str> = Vec::new();
    if config.base_url.is_empty() {
        missing.push("LLM_BASE_URL");
    }
    if config.model.is_empty() {
        missing.push("LLM_MODEL");
    }
    if config.api_key().is_none() {
        missing.push("LLM_API_KEY");
    }
    if !missing.is_empty() {
        return Err(ModelError::value_error(format!(
            "缺少模型配置: {}",
            missing.join(", ")
        )));
    }
    let endpoint = chat_completions_endpoint(&config.base_url)?;
    Ok(ClientConfig {
        base_url: config.base_url,
        endpoint,
        model: config.model,
        api_key: config.api_key.unwrap_or_default(),
        source: config.source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_wins_and_defaults_apply() {
        let source = MemoryConfigSource::new()
            .with_home("/home/tester")
            .with_env("LLM_API_KEY", "sk-env")
            .with_env("LLM_MODEL", "deepseek-v4-flash");
        let config = model_config(&source).unwrap();
        assert_eq!(config.base_url, DEFAULT_BASE_URL);
        assert_eq!(config.model, "deepseek-flash");
        assert_eq!(config.api_key.as_deref(), Some("sk-env"));
        assert_eq!(config.source, "environment");
        assert_eq!(config.redactor().llm_api_key, "sk-env");
    }

    #[test]
    fn reasonix_config_fills_missing_fields_and_records_source() {
        let path = PathBuf::from("/home/tester")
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
        assert_eq!(config.base_url, "https://file.example/v1");
        assert_eq!(config.model, "deepseek-flash");
        assert_eq!(config.api_key.as_deref(), Some("sk-file"));
        assert_eq!(config.source, path_text);
        assert_eq!(config.redactor().llm_api_key, "sk-file");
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
        assert_eq!(config.base_url, "http://127.0.0.1:18789/v1");
        assert_eq!(config.model, "custom");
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
    fn invalid_config_json_is_ignored_but_non_object_root_raises_attribute_error() {
        let path = PathBuf::from("/home/tester")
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
}
