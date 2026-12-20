//! `probe_tools`: one non-streaming tool call to verify the configured model can invoke a
//! tool. Direct port of `agent.probe_tools`.

use serde_json::Value;

use crate::client::ModelClient;
use crate::error::ModelError;
use crate::pyjson;
use crate::wire::{capability_probe_tool, user_message, ChatRequest};

fn probe_failed() -> ModelError {
    ModelError::value_error("模型未通过工具调用能力检查")
}

/// Send one `capability_probe` request with `tool_choice="auto"`, `max_tokens=4096`, and
/// require exactly one `capability_probe` call whose arguments parse to `{"token": "ok"}`.
pub async fn probe_tools<C: ModelClient + ?Sized>(
    client: &C,
    model: &str,
) -> Result<(), ModelError> {
    let request = ChatRequest::new(
        model,
        vec![user_message("Call capability_probe with token ok.")],
    )
    .with_tools(vec![capability_probe_tool()])
    .with_tool_choice(Value::String("auto".to_string()))
    .with_max_tokens(4096);
    let response = client.create(&request).await?;
    let choice = response.first_choice()?;
    let calls = &choice.message.tool_calls;
    if calls.len() != 1 {
        return Err(probe_failed());
    }
    let call = &calls[0];
    if !call.function_present {
        return Err(ModelError::exception(
            "AttributeError",
            "'NoneType' object has no attribute 'name'",
        ));
    }
    if call.name.as_deref() != Some("capability_probe") {
        return Err(probe_failed());
    }
    let Some(arguments) = call.arguments.as_deref() else {
        return Err(ModelError::exception(
            "TypeError",
            "the JSON object must be str, bytes or bytearray, not NoneType",
        ));
    };
    let parsed = pyjson::loads(arguments)?;
    let matches = parsed
        .as_object()
        .map(|map| {
            map.len() == 1 && matches!(map.get("token"), Some(Value::String(text)) if text == "ok")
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

    #[tokio::test]
    async fn probe_accepts_only_one_valid_capability_call() {
        let client = FakeClient::new(vec![Ok(response(
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": "call-1", "type": "function", "function": {"name": "capability_probe", "arguments": "{\"token\":\"ok\"}"}}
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
                    {"id": "t", "type": "function", "function": {"name": "capability_probe", "arguments": "{\"token\":\"no\"}"}}
                ]}),
                "tool_calls",
            ),
            response(
                json!({"role": "assistant", "content": null, "tool_calls": [
                    {"id": "t", "type": "function", "function": {"name": "other", "arguments": "{\"token\":\"ok\"}"}}
                ]}),
                "tool_calls",
            ),
        ] {
            let client = FakeClient::new(vec![Ok(response)]);
            let error = probe_tools(&client, "m").await.unwrap_err();
            assert_eq!(error.visible_text(), "模型未通过工具调用能力检查");
        }
    }

    #[tokio::test]
    async fn probe_exposes_python_failure_classes_for_malformed_responses() {
        let missing_choices = FakeClient::new(vec![Ok(ChatResponse::new(json!({"id": "x"})))]);
        assert_eq!(
            probe_tools(&missing_choices, "m")
                .await
                .unwrap_err()
                .class(),
            "TypeError"
        );
        let invalid_json = FakeClient::new(vec![Ok(response(
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": "t", "type": "function", "function": {"name": "capability_probe", "arguments": "{"}}
            ]}),
            "tool_calls",
        ))]);
        let error = probe_tools(&invalid_json, "m").await.unwrap_err();
        assert_eq!(error.class(), "JSONDecodeError");
        assert!(error.is_value_error());
        let _ = ClientConfig::new("http://127.0.0.1:1/v1", "m", "k", "test").unwrap();
    }
}
