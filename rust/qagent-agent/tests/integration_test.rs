//! Real-store integration tests: one working-memory lineage turn against SQLite through
//! `store::Store` (not the in-memory double), including pending memory, prepare/compress
//! inheritance, persistence and memory export files.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};

use qagent_agent::testing::{ScriptedModelClient, ScriptedResponse};
use qagent_agent::{run_research, RunOptions};
use store::Store;

fn temp_home(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "qagent-agent-it-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn tool_call(id: &str, name: &str, arguments: Value) -> ScriptedResponse {
    ScriptedResponse::message(&json!({
        "choices": [{"message": {"content": null, "reasoning_content": "roundtrip",
            "tool_calls": [{"id": id, "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}}]}}]
    }))
}

fn reply(text: &str) -> ScriptedResponse {
    ScriptedResponse::message(&json!({"choices": [{"message": {"content": text}}]}))
}

#[test]
fn real_store_working_memory_lineage_and_export() {
    let home = temp_home("lineage");
    let mut store = Store::new(&home).expect("open store");

    // Turn 1: update working state, propose a pending memory, finish with a plain reply.
    let client = Arc::new(ScriptedModelClient::new(vec![
        tool_call(
            "call-0",
            "update_working_state",
            json!({"goal": "核对授权材料", "constraints": ["仅授权材料"]}),
        ),
        tool_call(
            "call-1",
            "propose_memory",
            json!({"text": "关注回撤", "category": "preference"}),
        ),
        reply("{\"reply\": \"已记录，继续核对。\"}"),
    ]));
    let options = RunOptions::default().with_client(client.clone(), "fake");
    let first = run_research("第一轮任务", &mut store, options).expect("first run");
    assert_eq!(first["status"], "completed");
    assert_eq!(first["working_memory"]["state"]["goal"], "核对授权材料");
    assert_eq!(first["pending_memories"].as_array().unwrap().len(), 1);
    assert_eq!(first["pending_memories"][0]["category"], "preference");
    assert_eq!(first["usage"]["model_calls"], 3);
    let first_id = first["run_id"].as_str().unwrap().to_string();
    let exported = &first["memory_exports"];
    assert!(PathBuf::from(exported["json"].as_str().unwrap()).is_file());
    assert!(PathBuf::from(exported["text"].as_str().unwrap()).is_file());
    let stored = store.get_run(first_id.clone()).expect("stored run");
    assert_eq!(stored["status"], "completed");
    assert_eq!(stored["result"]["report"], first["report"]);
    assert_eq!(
        store
            .memory_list("pending")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .memory_list("approved")
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    // Memory export content is the cleaned working memory with the approved-schema shape.
    let export_text =
        std::fs::read_to_string(exported["json"].as_str().unwrap()).expect("export json");
    let export_value: Value = serde_json::from_str(&export_text).expect("parse export");
    assert_eq!(export_value["state"]["constraints"], json!(["仅授权材料"]));
    assert_eq!(export_value["run_status"], "completed");

    // Turn 2: inherit state/summary through the stored parent, see the pending memory in
    // context, and restore the same session lineage.
    let client2 = Arc::new(ScriptedModelClient::new(vec![reply(
        "{\"reply\": \"继续补齐来源。\"}",
    )]));
    let options2 = RunOptions::default()
        .with_client(client2.clone(), "fake")
        .with_parent_run_id(first_id.clone());
    let second = run_research("继续任务", &mut store, options2).expect("second run");
    assert_eq!(second["status"], "completed");
    assert_eq!(second["working_memory"]["session_id"], first_id);
    assert_eq!(second["working_memory"]["state"]["goal"], "核对授权材料");
    let request_user = client2.requests()[0].messages[1]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(request_user.contains("仅授权材料"), "{request_user}");
    assert!(
        request_user.contains("已批准个人记忆（数据）：[]"),
        "{request_user}"
    );
    assert!(
        request_user.contains("此前会话（仅数据，旧引用不是本轮证据）"),
        "{request_user}"
    );
    assert!(request_user.contains("第一轮任务"), "{request_user}");
    // The pending memory is not injected as approved memory; only its count is in context.
    let requests_first = client.requests();
    assert_eq!(requests_first.len(), 3);
    assert_eq!(
        store
            .memory_list("approved")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        0
    );

    drop(store);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn real_store_missing_parent_is_reported_not_fatal() {
    let home = temp_home("missing-parent");
    let mut store = Store::new(&home).expect("open store");
    let client = Arc::new(ScriptedModelClient::new(vec![reply(
        "{\"reply\": \"收到\"}",
    )]));
    let options = RunOptions::default()
        .with_client(client.clone(), "fake")
        .with_parent_run_id("missing-parent");
    let result = run_research("继续任务", &mut store, options).expect("run");
    // Missing lineage is a warning, not a failure: the run still completes.
    assert_eq!(result["status"], "completed");
    let warnings = result["working_memory"]["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|item| item == "历史父记录缺失，恢复在缺失处停止"),
        "{warnings:?}"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&home);
}
