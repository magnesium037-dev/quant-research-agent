//! Typed model-layer errors and their projection into report-visible text.
//!
//! `run_research` in the Python original projects every non-cancellation exception as
//! `str(exc)` when it is a `ValueError` (including `JSONDecodeError`/`UnicodeDecodeError`,
//! which are `ValueError` subclasses) and as `type(exc).__name__` otherwise, then runs the
//! result through `clean()`. [`ModelError`] keeps the Python class name and `str(exc)`
//! separately so callers can reproduce exactly that projection while provider bodies stay
//! internal and never reach reports, logs, or `Debug` output.

use serde_json::Value;
use std::fmt;

pub const MAX_TOOL_CALLS: usize = 24;
pub const MAX_CONTEXT: usize = 160_000;
pub const MAX_TOOL_ARGUMENTS: usize = 16_000;
/// Exact `probe_tools` failure text.
pub const PROBE_FAILED_MESSAGE: &str = "模型未通过工具调用能力检查";

/// Allowed `error.code` / `error.type` values for the pilot's safe diagnostic projection.
const SAFE_ERROR_CODES: [&str; 6] = [
    "rate_limit_exceeded",
    "insufficient_quota",
    "tokens",
    "requests",
    "rate_limit_error",
    "upstream_error",
];

/// Python-facing error with exact class and visible-text projection.
#[derive(Clone)]
pub struct ModelError {
    class: String,
    /// `str(exc)`. Visible only when `value_error` is true.
    message: String,
    value_error: bool,
    cancelled: bool,
    status: Option<u16>,
    retry_after: Option<String>,
    error_code: Option<String>,
    error_type: Option<String>,
    /// Provider-supplied message, kept only for keyword diagnostics; never printed.
    provider_message: Option<String>,
}

impl ModelError {
    /// A business `ValueError` whose message is shown verbatim in report failures.
    pub fn value_error(message: impl Into<String>) -> Self {
        Self {
            class: "ValueError".to_string(),
            message: message.into(),
            value_error: true,
            cancelled: false,
            status: None,
            retry_after: None,
            error_code: None,
            error_type: None,
            provider_message: None,
        }
    }

    /// `json.JSONDecodeError` (a `ValueError` subclass): message is shown verbatim.
    pub fn json_decode_error(message: impl Into<String>) -> Self {
        Self {
            class: "JSONDecodeError".to_string(),
            message: message.into(),
            value_error: true,
            cancelled: false,
            status: None,
            retry_after: None,
            error_code: None,
            error_type: None,
            provider_message: None,
        }
    }

    /// `UnicodeDecodeError` (a `ValueError` subclass): message is shown verbatim.
    pub fn unicode_decode_error(message: impl Into<String>) -> Self {
        Self {
            class: "UnicodeDecodeError".to_string(),
            message: message.into(),
            value_error: true,
            cancelled: false,
            status: None,
            retry_after: None,
            error_code: None,
            error_type: None,
            provider_message: None,
        }
    }

    /// A non-`ValueError` Python exception: only the class name is visible.
    pub fn exception(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            message: message.into(),
            value_error: false,
            cancelled: false,
            status: None,
            retry_after: None,
            error_code: None,
            error_type: None,
            provider_message: None,
        }
    }

    /// `KeyboardInterrupt`/cancellation.
    pub fn cancelled() -> Self {
        Self {
            class: "KeyboardInterrupt".to_string(),
            message: String::new(),
            value_error: false,
            cancelled: true,
            status: None,
            retry_after: None,
            error_code: None,
            error_type: None,
            provider_message: None,
        }
    }

    pub fn api_timeout() -> Self {
        Self::exception("APITimeoutError", "Request timed out.")
    }

    pub fn api_connection() -> Self {
        Self::exception("APIConnectionError", "Connection error.")
    }

    /// Provider error event inside an SSE stream (`openai.APIError`).
    pub fn stream_api_error(error: &Value) -> Self {
        let message = if let Some(object) = error.as_object() {
            match object.get("message").and_then(Value::as_str) {
                Some(text) if !text.is_empty() => text.to_string(),
                _ => "An error occurred during streaming".to_string(),
            }
        } else {
            "An error occurred during streaming".to_string()
        };
        let mut err = Self::exception("APIError", message.clone());
        err.provider_message = Some(message);
        // `safe_model_error` receives `exc.body` = `data["error"]` and drills one more
        // `body.get("error", body)` level (nested `{"error":{"error":{...}}}` provider
        // envelopes). Non-dict bodies become `{}` in the pilot projection.
        let safe = match error.as_object() {
            Some(object) => object.get("error").unwrap_or(error),
            None => &Value::Null,
        };
        if let Some(object) = safe.as_object() {
            err.error_code = object
                .get("code")
                .and_then(Value::as_str)
                .map(str::to_string);
            err.error_type = object
                .get("type")
                .and_then(Value::as_str)
                .map(str::to_string);
            // `safe_model_error` reads the message from the drilled-down `error` object.
            if let Some(message) = object.get("message") {
                err.provider_message = Some(crate::pyjson::py_str(message));
            }
        }
        err
    }

    /// Map an HTTP status + body to the same exceptions the Python SDK raises.
    pub fn http_status(status: u16, body_text: &str, retry_after: Option<&str>) -> Self {
        let class = match status {
            400 => "BadRequestError",
            401 => "AuthenticationError",
            403 => "PermissionDeniedError",
            404 => "NotFoundError",
            409 => "ConflictError",
            422 => "UnprocessableEntityError",
            429 => "RateLimitError",
            value if value >= 500 => "InternalServerError",
            _ => "APIStatusError",
        };
        let trimmed = body_text.trim();
        // `_make_status_error_from_response` calls `json.loads(err_text)` on the stripped
        // `response.text`; use the CPython-compatible decoder so NaN/Infinity etc. match.
        let body: Option<Value> = crate::pyjson::loads(trimmed).ok();
        if let Some(value) = &body {
            // Python builds `f"Error code: {status} - {body}"` (dict repr); deeply nested
            // error bodies raise `RecursionError` there instead of overflowing a stack.
            if !crate::pyjson::depth_within(value, 256) {
                return Self::exception(
                    "RecursionError",
                    "maximum recursion depth exceeded while formatting an error body",
                );
            }
        }
        let err_msg = match &body {
            Some(value) => format!("Error code: {status} - {value}"),
            None if trimmed.is_empty() => format!("Error code: {status}"),
            None => trimmed.to_string(),
        };
        let mut err = Self::exception(class, err_msg);
        err.status = Some(status);
        // Python: data = body.get("error", body) if is_mapping(body) else body.
        let data = match &body {
            Some(Value::Object(map)) => map
                .get("error")
                .cloned()
                .unwrap_or_else(|| body.clone().unwrap()),
            Some(other) => other.clone(),
            None => Value::String(trimmed.to_string()),
        };
        // `safe_model_error`: `body` is the SDK's `exc.body` (= `data`), then
        // `error = body.get("error", body)` drills into a nested error envelope.
        let safe = match data.as_object() {
            Some(object) => object.get("error").unwrap_or(&data),
            None => &Value::Null,
        };
        if let Some(object) = safe.as_object() {
            err.error_code = object
                .get("code")
                .and_then(Value::as_str)
                .map(str::to_string);
            err.error_type = object
                .get("type")
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(message) = object.get("message") {
                // pilot: str(error.get("message", "")).lower()
                err.provider_message = Some(crate::pyjson::py_str(message));
            }
        }
        err.retry_after = retry_after.and_then(|value| {
            // pilot: str(retry_after).replace(".", "", 1).isdigit()
            let numeric = value.replacen('.', "", 1);
            if crate::pyjson::python_isdigit(&numeric) {
                Some(value.to_string())
            } else {
                None
            }
        });
        crate::pyjson::drop_deep(data);
        if let Some(body) = body {
            crate::pyjson::drop_deep(body);
        }
        err
    }

    /// Python exception class name.
    pub fn class(&self) -> &str {
        &self.class
    }

    /// `str(exc)` as Python would render it.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Whether Python `isinstance(exc, ValueError)` is true (message is report-visible).
    pub fn is_value_error(&self) -> bool {
        self.value_error
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    /// Text appended to `failures` by `run_research` before `clean()`: `str(exc)` for
    /// `ValueError`, otherwise the exception class name. Callers still redact it.
    pub fn visible_text(&self) -> String {
        if self.value_error {
            self.message.clone()
        } else {
            self.class.clone()
        }
    }

    /// Pilot-safe diagnosis (`safe_model_error`): no provider body, only whitelisted
    /// status/code/type, numeric `Retry-After`, and keyword mentions.
    pub fn safe_diagnostic(&self) -> SafeDiagnostic {
        let message = self
            .provider_message
            .as_deref()
            .unwrap_or("")
            .to_lowercase();
        let mut mentions = Vec::new();
        for word in [
            "timeout",
            "context",
            "token",
            "tool",
            "rate",
            "quota",
            "upstream",
            "rpm",
            "tpm",
            "daily",
            "per minute",
            "per day",
        ] {
            if message.contains(word) {
                mentions.push(word.to_string());
            }
        }
        for (text, label) in [
            ("超时", "timeout_zh"),
            ("中断", "interrupted_zh"),
            ("额度", "quota_zh"),
        ] {
            if message.contains(text) {
                mentions.push(label.to_string());
            }
        }
        let allowed = |value: &Option<String>| -> Option<String> {
            value
                .as_ref()
                .filter(|item| SAFE_ERROR_CODES.contains(&item.as_str()))
                .cloned()
        };
        SafeDiagnostic {
            exception: self.class.clone(),
            http_status: self.status,
            error_code: allowed(&self.error_code),
            error_type: allowed(&self.error_type),
            retry_after_seconds: self.retry_after.clone(),
            mentions,
        }
    }
}

/// Safe, provider-body-free diagnosis for the episode pilot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeDiagnostic {
    pub exception: String,
    pub http_status: Option<u16>,
    pub error_code: Option<String>,
    pub error_type: Option<String>,
    pub retry_after_seconds: Option<String>,
    pub mentions: Vec<String>,
}

impl fmt::Debug for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print provider bodies or transport internals: only the visible projection.
        f.debug_struct("ModelError")
            .field("class", &self.class)
            .field("visible", &self.visible_text())
            .field("status", &self.status)
            .field("cancelled", &self.cancelled)
            .finish()
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.visible_text())
    }
}

impl std::error::Error for ModelError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn list_code_and_type_stay_safe_instead_of_pilot_typeerror() {
        // REVIEW-2 N-P3-1: the pilot's `error.get("code") in allowed_codes` raises
        // `TypeError: unhashable type: 'list'` for list/dict code/type values. `qagent-llm`
        // deliberately keeps the safer infallible projection (no provider body, no crash):
        // unhashable values are simply not reported.
        let body = json!({"error": {"message": "rate limit exceeded", "code": ["rate_limit_exceeded"],
                                    "type": {"x": "rate_limit_error"}}});
        let error = ModelError::http_status(429, &body.to_string(), None);
        let safe = error.safe_diagnostic();
        assert_eq!(safe.exception, "RateLimitError");
        assert_eq!(safe.http_status, Some(429));
        assert_eq!(safe.error_code, None);
        assert_eq!(safe.error_type, None);
        assert!(safe.mentions.contains(&"rate".to_string()));

        // Hashable non-string values (e.g. int) are also not in the allowed set -> None.
        let body = json!({"error": {"message": "x", "code": 5, "type": true}});
        let safe = ModelError::http_status(400, &body.to_string(), None).safe_diagnostic();
        assert_eq!(safe.error_code, None);
        assert_eq!(safe.error_type, None);
    }

    #[test]
    fn nested_error_envelope_and_retry_after_unicode_match_pilot() {
        let nested = json!({"error": {"error": {"message": "rate limit exceeded", "code": "rate_limit_exceeded"},
                                      "type": "upstream_error"}});
        let safe = ModelError::http_status(429, &nested.to_string(), Some("²")).safe_diagnostic();
        assert_eq!(safe.error_code.as_deref(), Some("rate_limit_exceeded"));
        assert_eq!(safe.error_type, None);
        assert_eq!(safe.retry_after_seconds.as_deref(), Some("²"));
        assert_eq!(safe.mentions, vec!["rate".to_string()]);

        let stream =
            ModelError::stream_api_error(&json!({"error": {"message": "rate limit exceeded",
                                                                     "code": "rate_limit_exceeded"},
                                                           "type": "upstream_error"}));
        let safe = stream.safe_diagnostic();
        assert_eq!(safe.error_code.as_deref(), Some("rate_limit_exceeded"));
        assert_eq!(safe.error_type, None);
        assert!(safe.mentions.contains(&"rate".to_string()));

        for (header, expected) in [
            ("²", Some("²")),
            ("¹", Some("¹")),
            ("１２", Some("１２")),
            ("1..2", None),
            ("1.5", Some("1.5")),
            ("½", None),
            ("nan", None),
            ("", None),
        ] {
            let safe = ModelError::http_status(429, "{}", Some(header)).safe_diagnostic();
            assert_eq!(safe.retry_after_seconds.as_deref(), expected, "{header:?}");
        }
    }
}
