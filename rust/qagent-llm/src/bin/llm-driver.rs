//! Offline differential driver: reads JSONL cases from stdin, writes Python-compatible
//! canonical JSON result lines to stdout. Used by `tests/differential.py` and
//! `tests/golden.rs`; the transport is always the scripted offline double, so no network is
//! used. Inputs are parsed with the crate's CPython-compatible JSON decoder (so NaN etc. can
//! be passed); outputs are canonical JSON with `allow_nan=True`.

use std::sync::{Arc, Mutex};

use qagent_llm::{
    canonical, chat_completions_endpoint, client_with_transport, loads, model_config,
    normalize_home_path, probe_tools, py_str, py_truthy, resolve_client_config, CancelToken,
    ChatRequest, ClientConfig, ClientOptions, Clock, DumpOptions, MemoryConfigSource, ModelError,
    ModelEvent, NoopSleeper, Redactor, SafeDiagnostic, ScriptedReply, ScriptedTransport,
    SequenceClock, StreamRequest, SystemClock,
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

fn safe_value(diagnostic: SafeDiagnostic) -> Value {
    let mut map = Map::new();
    map.insert("exception".to_string(), Value::String(diagnostic.exception));
    map.insert(
        "http_status".to_string(),
        diagnostic
            .http_status
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    map.insert(
        "error_code".to_string(),
        diagnostic
            .error_code
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    map.insert(
        "error_type".to_string(),
        diagnostic
            .error_type
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    map.insert(
        "retry_after_seconds".to_string(),
        diagnostic
            .retry_after_seconds
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    map.insert(
        "mentions".to_string(),
        Value::Array(diagnostic.mentions.into_iter().map(Value::String).collect()),
    );
    Value::Object(map)
}

fn project_error(error: &ModelError) -> Value {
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
    map.insert("safe".to_string(), safe_value(error.safe_diagnostic()));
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
    if input
        .get("use_env_home")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        // Reproduce ntpath.expanduser on the scripted environment: USERPROFILE when present
        // (even empty), else HOMEDRIVE + HOMEPATH, else no home (RuntimeError).
        if let Some(profile) = source.env.get("USERPROFILE").cloned() {
            source = source.with_home(profile);
        } else if let Some(home_path) = source.env.get("HOMEPATH").cloned() {
            let drive = source.env.get("HOMEDRIVE").cloned().unwrap_or_default();
            source = source.with_home(format!("{drive}{home_path}"));
        }
    } else if let Some(home) = input.get("home").and_then(Value::as_str) {
        source = source.with_home(normalize_home_path(home.into()));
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
    let mut source = source_from_input(input);
    let first = model_config(&source);
    let mut out = Map::new();
    match &first {
        Ok(config) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(true));
            map.insert("base_url".to_string(), config.base_url.clone());
            map.insert("model".to_string(), config.model.clone());
            map.insert(
                "api_key".to_string(),
                config.api_key.clone().unwrap_or(Value::Null),
            );
            map.insert("source".to_string(), Value::String(config.source.clone()));
            out.insert("config".to_string(), Value::Object(map));
        }
        Err(error) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(false));
            map.insert("error".to_string(), project_error(error));
            out.insert("config".to_string(), Value::Object(map));
        }
    }
    // Emulate Python's `os.environ.setdefault("LLM_API_KEY", str(values["api_key"]))` before
    // `client_from_env` calls `model_config()` a second time.
    if let Ok(config) = &first {
        if let Some(key) = &config.api_key {
            if py_truthy(key) && !source.env.contains_key("LLM_API_KEY") {
                source.env.insert("LLM_API_KEY".to_string(), py_str(key));
            }
        }
    }
    match resolve_client_config(&source) {
        Ok(config) => {
            let mut map = Map::new();
            map.insert("ok".to_string(), Value::Bool(true));
            map.insert("base_url".to_string(), Value::String(config.base_url));
            map.insert("endpoint".to_string(), Value::String(config.endpoint));
            // Python's client output reports the first model_config() call's model/source.
            let (model, origin) = match &first {
                Ok(first_config) => (first_config.model.clone(), first_config.source.clone()),
                Err(_) => (config.model.clone(), config.source.clone()),
            };
            map.insert("model".to_string(), model);
            map.insert("api_key".to_string(), Value::String(config.api_key));
            map.insert("source".to_string(), Value::String(origin));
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
            match redactor.encoded(&value) {
                Ok(encoded) => {
                    out.insert("encoded".to_string(), Value::String(encoded));
                }
                Err(error) => {
                    out.insert("error".to_string(), project_error(&error));
                    return Value::Object(out);
                }
            }
        }
        Err(error) => {
            out.insert("error".to_string(), project_error(&error));
            return Value::Object(out);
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
    let mut failure: Option<ModelError> = None;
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
                            event.retry.clone().unwrap_or(Value::Null),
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

fn client_for(
    input: &Value,
    transport: Arc<dyn qagent_llm::HttpTransport>,
    clock: Arc<dyn Clock>,
    model: &str,
) -> qagent_llm::OpenAiClient {
    let env = env_map(input);
    let api_key = env.get("LLM_API_KEY").cloned().unwrap_or_default();
    let feishu = env.get("FEISHU_APP_SECRET").cloned().unwrap_or_default();
    let config = ClientConfig::new("http://127.0.0.1:18789/v1", model, api_key.clone(), "test")
        .expect("scripted client config");
    let options = ClientOptions {
        clock,
        sleeper: Arc::new(NoopSleeper),
        use_proxy: false,
        tls_trust_env: false,
        redactor: Some(Redactor::new(api_key, feishu)),
        ..ClientOptions::default()
    };
    client_with_transport(config, transport, options)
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
    let model_value = input
        .get("model")
        .cloned()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::String("fake".to_string()));
    let model = model_value.as_str().unwrap_or("fake").to_string();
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
    let client = client_for(input, transport.clone(), clock, &model);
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
        let payload = match sink_redactor.clean(&value) {
            Ok(cleaned) => qagent_llm::dumps(&cleaned, &DumpOptions::compact_python())
                .unwrap_or_else(|_| "null".to_string()),
            Err(_error) => qagent_llm::dumps(
                &Value::String("clean-error".to_string()),
                &DumpOptions::compact_python(),
            )
            .unwrap_or_else(|_| "null".to_string()),
        };
        events_sink
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push((kind.clone(), payload));
        if cancel_on_first && kind == "stream" && !sink_cancel.is_cancelled() {
            sink_cancel.cancel();
        }
    };
    let request = StreamRequest::new("fake", messages, Some(tools)).with_model_value(model_value);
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
            result.insert("content".to_string(), message.content);
            result.insert(
                "reasoning_content".to_string(),
                message.reasoning_content.unwrap_or(Value::Null),
            );
            result.insert(
                "tool_calls".to_string(),
                Value::Array(
                    message
                        .tool_calls
                        .iter()
                        .map(|call| {
                            let mut map = Map::new();
                            map.insert("id".to_string(), call.id.clone().unwrap_or(Value::Null));
                            map.insert(
                                "name".to_string(),
                                call.name.clone().unwrap_or(Value::Null),
                            );
                            map.insert(
                                "arguments".to_string(),
                                call.arguments.clone().unwrap_or(Value::Null),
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

fn body_bytes(input: &Value) -> Vec<u8> {
    if let Some(hex) = input.get("body_hex").and_then(Value::as_str) {
        return hex_decode(hex);
    }
    input
        .get("body_text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .as_bytes()
        .to_vec()
}

fn body_headers(input: &Value) -> Vec<(String, String)> {
    input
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
        .unwrap_or_default()
}

async fn op_nonstream(input: &Value) -> Value {
    let model_value = input
        .get("model")
        .cloned()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::String("fake".to_string()));
    let model = model_value.as_str().unwrap_or("fake").to_string();
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let status = input.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
    let reply = ScriptedReply::status(status, body_headers(input), body_bytes(input));
    let transport = Arc::new(ScriptedTransport::new([reply]));
    let clock = clock_from(input);
    let client = client_for(input, transport.clone(), clock, &model);
    let mut request = ChatRequest::new("fake", messages).with_model_value(model_value);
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
        Ok(response) => {
            let usage = match response.usage_dump() {
                Ok(usage) => usage,
                Err(error) => {
                    out.insert("result".to_string(), Value::Null);
                    out.insert("error".to_string(), project_error(&error));
                    return Value::Object(out);
                }
            };
            let choice = match response.first_choice() {
                Ok(choice) => choice,
                Err(error) => {
                    out.insert("result".to_string(), Value::Null);
                    out.insert("error".to_string(), project_error(&error));
                    return Value::Object(out);
                }
            };
            let message = &choice.message;
            let content = message.content.clone().unwrap_or(Value::Null);
            let reasoning = message.reasoning_content.clone().unwrap_or(Value::Null);
            let calls = match message.loop_tool_calls() {
                Ok(calls) => calls,
                Err(error) => {
                    out.insert("result".to_string(), Value::Null);
                    out.insert("error".to_string(), project_error(&error));
                    return Value::Object(out);
                }
            };
            let usage_json = usage
                .as_ref()
                .map(|value| {
                    qagent_llm::dumps(value, &DumpOptions::compact_python())
                        .unwrap_or_else(|_| "null".to_string())
                })
                .map(Value::String)
                .unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert("content".to_string(), content);
            result.insert("reasoning_content".to_string(), reasoning);
            result.insert(
                "tool_calls".to_string(),
                Value::Array(
                    calls
                        .iter()
                        .map(|call| {
                            let mut map = Map::new();
                            map.insert("id".to_string(), call.id.clone().unwrap_or(Value::Null));
                            map.insert(
                                "name".to_string(),
                                call.name.clone().unwrap_or(Value::Null),
                            );
                            map.insert(
                                "arguments".to_string(),
                                call.arguments.clone().unwrap_or(Value::Null),
                            );
                            Value::Object(map)
                        })
                        .collect(),
                ),
            );
            result.insert("usage_json".to_string(), usage_json);
            result.insert("model".to_string(), response.model().unwrap_or(Value::Null));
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

async fn op_probe(input: &Value) -> Value {
    let model_value = input
        .get("model")
        .cloned()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::String("fake".to_string()));
    let model = model_value.as_str().unwrap_or("fake").to_string();
    let status = input.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
    let reply = ScriptedReply::status(status, body_headers(input), body_bytes(input));
    let transport = Arc::new(ScriptedTransport::new([reply]));
    let clock = clock_from(input);
    let client = client_for(input, transport.clone(), clock, &model);
    let outcome = probe_tools(&client, model_value).await;
    drop(client);
    let mut out = Map::new();
    out.insert("request".to_string(), request_view(&transport));
    match outcome {
        Ok(()) => {
            out.insert("ok".to_string(), Value::Bool(true));
            out.insert("error".to_string(), Value::Null);
        }
        Err(error) => {
            out.insert("ok".to_string(), Value::Bool(false));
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
        "probe" => op_probe(&input).await,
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
    use std::io::Read as _;
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .expect("read stdin");
    for line in text.split('\n').filter(|line| !line.trim().is_empty()) {
        let case: Value = loads(line).expect("case json");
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
