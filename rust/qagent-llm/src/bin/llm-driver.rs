//! Offline differential driver: reads JSONL cases from stdin, writes Python-compatible
//! canonical JSON result lines to stdout. Used by `tests/differential.py` and
//! `tests/golden.rs`; the transport is always the scripted offline double, so no network
//! (beyond loopback on the Python side) is used.

use std::sync::{Arc, Mutex};

use qagent_llm::{
    canonical, chat_completions_endpoint, client_with_transport, model_config,
    resolve_client_config, CancelToken, ChatRequest, ClientConfig, ClientOptions, Clock,
    DumpOptions, HttpTransport, MemoryConfigSource, ModelEvent, NoopSleeper, Redactor,
    ScriptedReply, ScriptedTransport, SequenceClock, StreamRequest, SystemClock,
};
use serde_json::{Map, Value};

fn hex_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index + 1 < bytes.len() {
        let high = (bytes[index] as char).to_digit(16).expect("hex") as u8;
        let low = (bytes[index + 1] as char).to_digit(16).expect("hex") as u8;
        out.push((high << 4) | low);
        index += 2;
    }
    out
}

fn project_error(error: &qagent_llm::ModelError) -> Value {
    let mut map = Map::new();
    map.insert(
        "class".to_string(),
        Value::String(error.class().to_string()),
    );
    map.insert("visible".to_string(), Value::String(error.visible_text()));
    map.insert(
        "is_value_error".to_string(),
        Value::Bool(error.is_value_error()),
    );
    Value::Object(map)
}

fn env_map(input: &Value) -> std::collections::BTreeMap<String, String> {
    input
        .get("env")
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn source_from_input(input: &Value) -> MemoryConfigSource {
    let mut source = MemoryConfigSource::new().with_env_map(env_map(input));
    if let Some(home) = input.get("home").and_then(Value::as_str) {
        source = source.with_home(home);
    }
    if let Some(files) = input.get("files").and_then(Value::as_object) {
        for (path, text) in files {
            if let Some(text) = text.as_str() {
                source = source.with_file(path, text);
            }
        }
    }
    source
}

fn op_config(input: &Value) -> Value {
    let source = source_from_input(input);
    let mut out = Map::new();
    match model_config(&source) {
        Ok(config) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(true));
            map.insert(
                "base_url".to_string(),
                Value::String(config.base_url.clone()),
            );
            map.insert("model".to_string(), Value::String(config.model.clone()));
            map.insert(
                "api_key".to_string(),
                config
                    .api_key
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            map.insert("source".to_string(), Value::String(config.source.clone()));
            out.insert("config".to_string(), Value::Object(map));
        }
        Err(error) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(false));
            map.insert("error".to_string(), project_error(&error));
            out.insert("config".to_string(), Value::Object(map));
        }
    }
    match resolve_client_config(&source) {
        Ok(config) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(true));
            map.insert("base_url".to_string(), Value::String(config.base_url));
            map.insert("endpoint".to_string(), Value::String(config.endpoint));
            map.insert("model".to_string(), Value::String(config.model));
            map.insert("api_key".to_string(), Value::String(config.api_key));
            map.insert("source".to_string(), Value::String(config.source));
            map.insert(
                "max_retries".to_string(),
                Value::from(qagent_llm::MAX_RETRIES),
            );
            map.insert(
                "timeout".to_string(),
                Value::from(qagent_llm::DEFAULT_TIMEOUT_SECS as f64),
            );
            out.insert("client".to_string(), Value::Object(map));
        }
        Err(error) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(false));
            map.insert("error".to_string(), project_error(&error));
            out.insert("client".to_string(), Value::Object(map));
        }
    }
    Value::Object(out)
}

fn op_url(input: &Value) -> Value {
    let base_url = input.get("base_url").and_then(Value::as_str).unwrap_or("");
    match chat_completions_endpoint(base_url) {
        Ok(endpoint) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(true));
            map.insert("base_url".to_string(), Value::String(base_url.to_string()));
            map.insert("endpoint".to_string(), Value::String(endpoint));
            map.insert(
                "max_retries".to_string(),
                Value::from(qagent_llm::MAX_RETRIES),
            );
            map.insert(
                "timeout".to_string(),
                Value::from(qagent_llm::DEFAULT_TIMEOUT_SECS as f64),
            );
            Value::Object(map)
        }
        Err(error) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(false));
            map.insert("error".to_string(), project_error(&error));
            Value::Object(map)
        }
    }
}

fn op_redact(input: &Value) -> Value {
    let env = env_map(input);
    let redactor = Redactor::from_lookup(|name| env.get(name).cloned());
    let value = input.get("value").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    match redactor.clean(&value) {
        Ok(cleaned) => {
            out.insert("clean".to_string(), cleaned);
            out.insert(
                "encoded".to_string(),
                Value::String(redactor.encoded(&value).expect("encoded")),
            );
        }
        Err(error) => {
            out.insert("error".to_string(), project_error(&error));
        }
    }
    let previews = input
        .get("previews")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let text = item.get("text").and_then(Value::as_str).unwrap_or("");
                    let is_final = item.get("final").and_then(Value::as_bool).unwrap_or(false);
                    let mut map = Map::new();
                    map.insert("text".to_string(), Value::String(text.to_string()));
                    map.insert("final".to_string(), Value::Bool(is_final));
                    map.insert(
                        "result".to_string(),
                        Value::String(redactor.stream_preview(text, is_final)),
                    );
                    Value::Object(map)
                })
                .collect()
        })
        .unwrap_or_default();
    out.insert("previews".to_string(), Value::Array(previews));
    Value::Object(out)
}

fn op_sse(input: &Value) -> Value {
    use qagent_llm::SseDecoder;
    let chunks: Vec<Vec<u8>> = input
        .get("chunks_hex")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| hex_decode(item.as_str().unwrap_or("")))
                .collect()
        })
        .unwrap_or_default();
    let mut decoder = SseDecoder::new();
    let mut events = Vec::new();
    let mut failure: Option<qagent_llm::ModelError> = None;
    'outer: for chunk in &chunks {
        match decoder.feed(chunk) {
            Ok(mut produced) => events.append(&mut produced),
            Err(error) => {
                failure = Some(error);
                break 'outer;
            }
        }
    }
    if failure.is_none() {
        match decoder.finish() {
            Ok(mut produced) => events.append(&mut produced),
            Err(error) => failure = Some(error),
        }
    }
    let mut out = Map::new();
    if let Some(error) = failure {
        out.insert("ok".to_string(), Value::Bool(false));
        out.insert("error".to_string(), project_error(&error));
    } else {
        out.insert("ok".to_string(), Value::Bool(true));
        out.insert(
            "events".to_string(),
            Value::Array(
                events
                    .iter()
                    .map(|event| {
                        let mut map = Map::new();
                        map.insert(
                            "event".to_string(),
                            event
                                .event
                                .clone()
                                .map(Value::String)
                                .unwrap_or(Value::Null),
                        );
                        map.insert("data".to_string(), Value::String(event.data.clone()));
                        map.insert(
                            "id".to_string(),
                            event.id.clone().map(Value::String).unwrap_or(Value::Null),
                        );
                        map.insert(
                            "retry".to_string(),
                            event.retry.map(Value::from).unwrap_or(Value::Null),
                        );
                        Value::Object(map)
                    })
                    .collect(),
            ),
        );
    }
    Value::Object(out)
}

fn request_view(transport: &ScriptedTransport) -> Value {
    let requests = transport.requests();
    let Some(request) = requests.first() else {
        return Value::Null;
    };
    let path = url::Url::parse(&request.url)
        .map(|url| url.path().to_string())
        .unwrap_or_default();
    let header = |name: &str| -> Value {
        request
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| Value::String(value.clone()))
            .unwrap_or(Value::Null)
    };
    let mut map = Map::new();
    map.insert("path".to_string(), Value::String(path));
    map.insert("authorization".to_string(), header("authorization"));
    map.insert("content_type".to_string(), header("content-type"));
    map.insert("accept".to_string(), header("accept"));
    map.insert(
        "body".to_string(),
        Value::String(String::from_utf8_lossy(&request.body).into_owned()),
    );
    Value::Object(map)
}

fn build_options(_input: &Value, clock: Arc<dyn Clock>, redactor: Redactor) -> ClientOptions {
    ClientOptions {
        clock,
        sleeper: Arc::new(NoopSleeper),
        use_proxy: false,
        redactor: Some(redactor),
        ..ClientOptions::default()
    }
}

fn client_for(
    input: &Value,
    transport: Arc<dyn HttpTransport>,
    clock: Arc<dyn Clock>,
) -> Option<qagent_llm::OpenAiClient> {
    let env = env_map(input);
    let api_key = env.get("LLM_API_KEY").cloned().unwrap_or_default();
    let feishu = env.get("FEISHU_APP_SECRET").cloned().unwrap_or_default();
    let model = input.get("model").and_then(Value::as_str).unwrap_or("fake");
    let config = ClientConfig::new("http://127.0.0.1:18789/v1", model, api_key, "test").ok()?;
    let options = build_options(
        input,
        clock,
        Redactor::new(env.get("LLM_API_KEY").cloned().unwrap_or_default(), feishu),
    );
    Some(client_with_transport(config, transport, options))
}

fn clock_from(input: &Value) -> Arc<dyn Clock> {
    match input.get("clock_ms").and_then(Value::as_array) {
        Some(values) if !values.is_empty() => {
            Arc::new(SequenceClock::new(values.iter().map(|value| {
                std::time::Duration::from_millis(value.as_u64().unwrap_or(0))
            })))
        }
        _ => Arc::new(SystemClock),
    }
}

async fn op_stream(input: &Value) -> Value {
    let model = input
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("fake")
        .to_string();
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tools = input
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let chunks: Vec<Vec<u8>> = input
        .get("sse_hex_chunks")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| hex_decode(item.as_str().unwrap_or("")))
                .collect()
        })
        .unwrap_or_default();
    let transport = Arc::new(ScriptedTransport::new([ScriptedReply::sse(200, chunks)]));
    let env = env_map(input);
    let redactor = Redactor::new(
        env.get("LLM_API_KEY").cloned().unwrap_or_default(),
        env.get("FEISHU_APP_SECRET").cloned().unwrap_or_default(),
    );
    let clock = clock_from(input);
    let Some(client) = client_for(input, transport.clone(), clock) else {
        let mut out = Map::new();
        out.insert(
            "setup_error".to_string(),
            Value::String("bad client config".to_string()),
        );
        return Value::Object(out);
    };
    let cancel = CancelToken::new();
    let cancel_on_first = input
        .get("cancel_on_first_stream_event")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let events: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();
    let sink_redactor = redactor.clone();
    let sink_cancel = cancel.clone();
    let sink = move |event: ModelEvent| {
        let kind = event.kind().to_string();
        let value = event.value();
        let cleaned = sink_redactor.clean(&value).expect("clean event");
        let payload = qagent_llm::dumps(&cleaned, &DumpOptions::compact()).expect("dumps event");
        events_sink
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push((kind.clone(), payload));
        if cancel_on_first && kind == "stream" && !sink_cancel.is_cancelled() {
            sink_cancel.cancel();
        }
    };
    let request = StreamRequest::new(model, messages, Some(tools));
    let outcome = client.streamed_message(&request, &sink, &cancel).await;
    drop(client);
    let mut out = Map::new();
    out.insert("request".to_string(), request_view(&transport));
    out.insert(
        "events".to_string(),
        Value::Array(
            events
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .iter()
                .map(|(kind, payload)| {
                    Value::Array(vec![
                        Value::String(kind.clone()),
                        Value::String(payload.clone()),
                    ])
                })
                .collect(),
        ),
    );
    match outcome {
        Ok(message) => {
            let mut result = Map::new();
            result.insert("content".to_string(), Value::String(message.content));
            result.insert(
                "reasoning_content".to_string(),
                message
                    .reasoning_content
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            result.insert(
                "tool_calls".to_string(),
                Value::Array(
                    message
                        .tool_calls
                        .iter()
                        .map(|call| {
                            let mut map = Map::new();
                            map.insert(
                                "id".to_string(),
                                call.id.clone().map(Value::String).unwrap_or(Value::Null),
                            );
                            map.insert(
                                "name".to_string(),
                                call.name.clone().map(Value::String).unwrap_or(Value::Null),
                            );
                            map.insert(
                                "arguments".to_string(),
                                call.arguments
                                    .clone()
                                    .map(Value::String)
                                    .unwrap_or(Value::Null),
                            );
                            Value::Object(map)
                        })
                        .collect(),
                ),
            );
            out.insert("result".to_string(), Value::Object(result));
            out.insert("error".to_string(), Value::Null);
        }
        Err(error) => {
            out.insert("result".to_string(), Value::Null);
            out.insert("error".to_string(), project_error(&error));
        }
    }
    Value::Object(out)
}

async fn op_nonstream(input: &Value) -> Value {
    let model = input
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("fake")
        .to_string();
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let status = input.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
    let body_text = input
        .get("body_text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let headers: Vec<(String, String)> = input
        .get("headers")
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    value
                        .as_str()
                        .map(|text| (key.to_ascii_lowercase(), text.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let reply = ScriptedReply::status(status, headers, body_text.into_bytes());
    let transport = Arc::new(ScriptedTransport::new([reply]));
    let clock = clock_from(input);
    let Some(client) = client_for(input, transport.clone(), clock) else {
        let mut out = Map::new();
        out.insert(
            "setup_error".to_string(),
            Value::String("bad client config".to_string()),
        );
        return Value::Object(out);
    };
    let mut request = ChatRequest::new(model, messages);
    if let Some(tools) = input.get("tools").and_then(Value::as_array) {
        request.tools = Some(tools.clone());
    }
    if let Some(max_tokens) = input.get("max_tokens").and_then(Value::as_u64) {
        request.max_tokens = Some(max_tokens as u32);
    }
    if let Some(tool_choice) = input.get("tool_choice") {
        if !tool_choice.is_null() {
            request.tool_choice = Some(tool_choice.clone());
        }
    }
    if let Some(response_format) = input.get("response_format") {
        if !response_format.is_null() {
            request.response_format = Some(response_format.clone());
        }
    }
    let outcome = client.create(&request).await;
    drop(client);
    let mut out = Map::new();
    out.insert("request".to_string(), request_view(&transport));
    match outcome {
        Ok(response) => match response.usage_dump() {
            Err(error) => {
                out.insert("result".to_string(), Value::Null);
                out.insert("error".to_string(), project_error(&error));
            }
            Ok(usage) => match response.first_choice() {
                Err(error) => {
                    out.insert("result".to_string(), Value::Null);
                    out.insert("error".to_string(), project_error(&error));
                }
                Ok(choice) => {
                    if choice
                        .message
                        .tool_calls
                        .iter()
                        .any(|call| !call.function_present)
                    {
                        let error = qagent_llm::ModelError::exception(
                            "AttributeError",
                            "'NoneType' object has no attribute 'name'",
                        );
                        out.insert("result".to_string(), Value::Null);
                        out.insert("error".to_string(), project_error(&error));
                    } else {
                        let usage_json = usage
                            .as_ref()
                            .map(|value| {
                                qagent_llm::dumps(value, &DumpOptions::compact()).expect("usage")
                            })
                            .map(Value::String)
                            .unwrap_or(Value::Null);
                        let mut result = Map::new();
                        result.insert(
                            "content".to_string(),
                            choice
                                .message
                                .content
                                .clone()
                                .map(Value::String)
                                .unwrap_or(Value::Null),
                        );
                        result.insert(
                            "reasoning_content".to_string(),
                            choice
                                .message
                                .reasoning_content
                                .clone()
                                .map(Value::String)
                                .unwrap_or(Value::Null),
                        );
                        result.insert(
                            "tool_calls".to_string(),
                            Value::Array(
                                choice
                                    .message
                                    .tool_calls
                                    .iter()
                                    .map(|call| {
                                        let mut map = Map::new();
                                        map.insert(
                                            "id".to_string(),
                                            call.id
                                                .clone()
                                                .map(Value::String)
                                                .unwrap_or(Value::Null),
                                        );
                                        map.insert(
                                            "name".to_string(),
                                            call.name
                                                .clone()
                                                .map(Value::String)
                                                .unwrap_or(Value::Null),
                                        );
                                        map.insert(
                                            "arguments".to_string(),
                                            call.arguments
                                                .clone()
                                                .map(Value::String)
                                                .unwrap_or(Value::Null),
                                        );
                                        Value::Object(map)
                                    })
                                    .collect(),
                            ),
                        );
                        result.insert("usage_json".to_string(), usage_json);
                        result.insert(
                            "model".to_string(),
                            response.model().map(Value::String).unwrap_or(Value::Null),
                        );
                        out.insert("result".to_string(), Value::Object(result));
                        out.insert("error".to_string(), Value::Null);
                    }
                }
            },
        },
        Err(error) => {
            out.insert("result".to_string(), Value::Null);
            out.insert("error".to_string(), project_error(&error));
        }
    }
    Value::Object(out)
}

async fn run_case(case: &Value) -> Value {
    let op = case.get("op").and_then(Value::as_str).unwrap_or("");
    let input = case.get("input").cloned().unwrap_or(Value::Null);
    match op {
        "config" => op_config(&input),
        "url" => op_url(&input),
        "redact" => op_redact(&input),
        "sse" => op_sse(&input),
        "stream" => op_stream(&input).await,
        "nonstream" => op_nonstream(&input).await,
        other => {
            let mut map = Map::new();
            map.insert(
                "error".to_string(),
                Value::String(format!("unknown op {other}")),
            );
            Value::Object(map)
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut text = String::new();
    use std::io::Read as _;
    std::io::stdin()
        .read_to_string(&mut text)
        .expect("read stdin");
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).expect("case json");
        let id = case
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let output = run_case(&case).await;
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(id));
        out.insert("output".to_string(), output);
        println!("{}", canonical(&Value::Object(out)));
    }
}
