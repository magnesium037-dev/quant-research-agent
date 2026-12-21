//! `probe_tools`: one non-streaming tool call to verify the configured model can invoke a
//! tool. Direct port of `agent.probe_tools`, including Python's access-order failure classes
//! for malformed responses (`KeyError`/`AttributeError`/`TypeError`/`JSONDecodeError`).

use serde_json::Value;

use crate::client::ModelClient;
use crate::error::{ModelError, PROBE_FAILED_MESSAGE};
use crate::pyjson;
use crate::wire::{capability_probe_tool, user_message, ChatRequest};

fn probe_failed() -> ModelError {
    ModelError::value_error(PROBE_FAILED_MESSAGE)
}

fn probe_type_error(arguments: &Value) -> ModelError {
    // json.loads(non-str): TypeError("the JSON object must be str, bytes or bytearray, ...")
    ModelError::exception(
        "TypeError",
        format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            pyjson::py_type_name(arguments)
        ),
    )
}

/// Send one `capability_probe` request with `tool_choice="auto"`, `max_tokens=4096`, and
/// require exactly one `capability_probe` call whose arguments parse to `{"token": "ok"}`.
pub async fn probe_tools<C: ModelClient + ?Sized>(
    client: &C,
    model: impl Into<Value>,
) -> Result<(), ModelError> {
    let model_value: Value = model.into();
    let model_text = model_value
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| pyjson::py_str(&model_value));
    let request = ChatRequest::new(
        model_text,
        vec![user_message("Call capability_probe with token ok.")],
    )
    .with_model_value(model_value)
    .with_tools(vec![capability_probe_tool()])
    .with_tool_choice(Value::String("auto".to_string()))
    .with_max_tokens(4096);
    let response = client.create(&request).await?;
    let choice = response.first_choice()?;
    let (name, arguments) = choice.message.probe_call()?;
    let name_matches = matches!(&name, Some(Value::String(text)) if text == "capability_probe");
    if !name_matches {
        return Err(probe_failed());
    }
    let Some(arguments) = arguments else {
        return Err(probe_type_error(&Value::Null));
    };
    let Some(text) = arguments.as_str() else {
        return Err(probe_type_error(&arguments));
    };
    let parsed = pyjson::loads(text)?;
    let matches = parsed
        .as_object()
        .map(|map| {
            map.len() == 1
                && matches!(map.get("token"), Some(Value::String(token)) if token == "ok")
        })
        .unwrap_or(false);
    if !matches {
        return Err(probe_failed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ModelClient;
    use crate::config::ClientConfig;
    use crate::runtime::{BoxFuture, CancelToken};
    use crate::stream::EventSink;
    use crate::wire::{AssistantMessage, ChatResponse, StreamRequest};
    use serde_json::json;
    use std::sync::Mutex;

    struct FakeClient {
        responses: Mutex<Vec<Result<ChatResponse, ModelError>>>,
        requests: Mutex<Vec<ChatRequest>>,
    }

    impl FakeClient {
        fn new(responses: Vec<Result<ChatResponse, ModelError>>) -> Self {
            Self {
                responses: Mutex::new(responses),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl ModelClient for FakeClient {
        fn create<'a>(
            &'a self,
            request: &'a ChatRequest,
        ) -> BoxFuture<'a, Result<ChatResponse, ModelError>> {
            Box::pin(async move {
                self.requests.lock().unwrap().push(request.clone());
                self.responses.lock().unwrap().remove(0)
            })
        }

        fn streamed_message<'a>(
            &'a self,
            _request: &'a StreamRequest,
            _events: &'a dyn EventSink,
            _cancel: &'a CancelToken,
        ) -> BoxFuture<'a, Result<AssistantMessage, ModelError>> {
            Box::pin(async { Err(ModelError::cancelled()) })
        }

        fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    fn response(message: Value, finish: &str) -> ChatResponse {
        ChatResponse::new(
            json!({"choices": [{"index": 0, "message": message, "finish_reason": finish}]}),
        )
    }

    fn call(name: &str, arguments: Value) -> Value {
        json!({"id": "call-1", "type": "function", "function": {"name": name, "arguments": arguments}})
    }

    #[tokio::test]
    async fn probe_accepts_only_one_valid_capability_call() {
        let client = FakeClient::new(vec![Ok(response(
            json!({"role": "assistant", "content": null, "tool_calls": [
                call("capability_probe", Value::String("{\"token\":\"ok\"}".into()))
            ]}),
            "tool_calls",
        ))]);
        probe_tools(&client, "configured-model").await.unwrap();
        let requests = client.requests.lock().unwrap();
        let body = requests[0].to_json();
        assert_eq!(body["tool_choice"], "auto");
        assert_eq!(body["model"], "configured-model");
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["tools"][0]["function"]["name"], "capability_probe");
        let keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["messages", "model", "max_tokens", "tool_choice", "tools"]
        );
    }

    #[tokio::test]
    async fn probe_rejects_plain_text_missing_calls_and_wrong_arguments() {
        for response in [
            response(json!({"role": "assistant", "content": "ok"}), "stop"),
            response(
                json!({"role": "assistant", "content": null, "tool_calls": []}),
                "stop",
            ),
            response(
                json!({"role": "assistant", "content": null, "tool_calls": [
                    call("capability_probe", Value::String("{\"token\":\"no\"}".into()))
                ]}),
                "tool_calls",
            ),
            response(
                json!({"role": "assistant", "content": null, "tool_calls": [
                    call("other", Value::String("{\"token\":\"ok\"}".into()))
                ]}),
                "tool_calls",
            ),
            response(
                json!({"role": "assistant", "content": null, "tool_calls": [
                    call("capability_probe", Value::String("{\"token\":\"ok\",\"x\":1}".into()))
                ]}),
                "tool_calls",
            ),
            response(
                json!({"role": "assistant", "content": null, "tool_calls": [
                    call("capability_probe", Value::String("{\"token\":\"ok\"}".into())),
                    call("capability_probe", Value::String("{\"token\":\"ok\"}".into())),
                ]}),
                "tool_calls",
            ),
        ] {
            let client = FakeClient::new(vec![Ok(response)]);
            let error = probe_tools(&client, "m").await.unwrap_err();
            assert_eq!(error.visible_text(), PROBE_FAILED_MESSAGE);
        }
    }

    #[tokio::test]
    async fn probe_exposes_python_failure_classes_for_malformed_responses() {
        let cases: Vec<(Value, &str)> = vec![
            (json!({"id": "x"}), "TypeError"), // missing choices
            (json!({"choices": [{"message": null}]}), "AttributeError"),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": {"a": 1}}}]}),
                "KeyError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": "a"}}]}),
                "AttributeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": "abc"}}]}),
                "ValueError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": 5}}]}),
                "TypeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": true}}]}),
                "TypeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [5]}}]}),
                "AttributeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [{"id": "t1", "function": null}]}}]}),
                "AttributeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [{"id": "t1", "function": "x"}]}}]}),
                "AttributeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [{"id": "t1", "function": {}}]}}]}),
                "ValueError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [call("capability_probe", json!(5))]}}]}),
                "TypeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [call("capability_probe", Value::Null)]}}]}),
                "TypeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [call("capability_probe", Value::String("{".into()))]}}]}),
                "JSONDecodeError",
            ),
            (
                json!({"choices": [{"message": {"role": "assistant", "content": "ok", "tool_calls": [call("capability_probe", json!(5))]}}]}),
                "TypeError",
            ),
        ];
        for (payload, expected) in cases {
            let client = FakeClient::new(vec![Ok(ChatResponse::new(payload.clone()))]);
            let error = probe_tools(&client, "m").await.unwrap_err();
            assert_eq!(error.class(), expected, "payload {payload}");
        }
        // id missing is fine (probe never reads id).
        let id_missing = FakeClient::new(vec![Ok(response(
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"function": {"name": "capability_probe", "arguments": "{\"token\":\"ok\"}"}}
            ]}),
            "tool_calls",
        ))]);
        probe_tools(&id_missing, "m").await.unwrap();
        let _ = ClientConfig::new("http://127.0.0.1:1/v1", "m", "k", "test").unwrap();
    }
}
