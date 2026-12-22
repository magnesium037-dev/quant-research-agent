//! G5 packaging validation: the compiled driver copied to an install directory must load
//! `ExpertPaths` assets from exe-side resources (`resources/qagent/...` or the checkout
//! `docs/` + `src/qagent/knowledge` layout), never from the build checkout's compile-time
//! path. Missing assets must surface as FileNotFoundError instead of silently reading the
//! repository.
//!
//! Asset manifest for an installed build (either layout, beside the executable):
//! - `resources/qagent/OPPORTUNITY_FRAMEWORK.md` (or `docs/OPPORTUNITY_FRAMEWORK.md`)
//! - `resources/qagent/knowledge/expert_protocol.json` (or `src/qagent/knowledge/...`)
//! - `resources/qagent/knowledge/historical_cases.json`
//!
//! (`knowledge/episode_pilot_sources.json` is used by the episode tools, not ExpertPaths.)
//! Environment overrides `QAGENT_FRAMEWORK_PATH` / `QAGENT_KNOWLEDGE_DIR` still win.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "qagent-agent-pkg-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn copy_exe(install_dir: &Path, name: &str) -> PathBuf {
    let source = PathBuf::from(env!("CARGO_BIN_EXE_agent-driver"));
    let target = install_dir.join(name);
    std::fs::copy(&source, &target).expect("copy agent-driver binary");
    target
}

fn scenarios_json() -> Value {
    json!([
        {
            "name": "install_framework",
            "question": "我想做个副业",
            "responses": [
                {"message": {"choices": [{"message": {
                    "content": null,
                    "tool_calls": [{"id": "call-0", "type": "function",
                        "function": {"name": "get_opportunity_framework",
                                     "arguments": "{\"section\":\"需求\"}"}}]
                }}]}},
                {"message": {"choices": [{"message": {"content": "{\"reply\": \"框架已读\"}"}}]}}
            ]
        },
        {
            "name": "install_protocol",
            "question": "研究流程",
            "responses": [
                {"message": {"choices": [{"message": {
                    "content": null,
                    "tool_calls": [{"id": "call-0", "type": "function",
                        "function": {"name": "get_trading_framework", "arguments": "{}"}}]
                }}]}},
                {"message": {"choices": [{"message": {"content": "{\"reply\": \"协议已读\"}"}}]}}
            ]
        },
        {
            "name": "install_cases",
            "question": "研究案例",
            "responses": [
                {"message": {"choices": [{"message": {
                    "content": null,
                    "tool_calls": [{"id": "call-0", "type": "function",
                        "function": {"name": "get_historical_cases",
                                     "arguments": "{\"as_of\":\"2026-10-01T00:00:00+00:00\",\"limit\":1}"}}]
                }}]}},
                {"message": {"choices": [{"message": {"content": "{\"reply\": \"案例已读\"}"}}]}}
            ]
        }
    ])
}

fn install_resources(root: &Path) {
    let qagent = root.join("resources").join("qagent");
    let knowledge = qagent.join("knowledge");
    std::fs::create_dir_all(&knowledge).unwrap();
    std::fs::write(
        qagent.join("OPPORTUNITY_FRAMEWORK.md"),
        "# 安装态方法库\n\n<!-- qagent-core:start -->\nINSTALL-CORE-MARKER\n<!-- qagent-core:end -->\n\n## 1. 需求\n\n安装态框架需求标记：INSTALL-FRAMEWORK-MARKER\n",
    )
    .unwrap();
    std::fs::write(
        knowledge.join("expert_protocol.json"),
        json!({
            "schema_version": 1,
            "title": "INSTALL-PROTOCOL-MARKER",
            "reference_url": "https://install.example/protocol",
            "research_date": "2026-10-23"
        })
        .to_string(),
    )
    .unwrap();
    let cases = json!({
        "schema_version": 1,
        "source_records": [{
            "id": "S1",
            "url": "https://install.example/a",
            "title": "INSTALL-SOURCE-MARKER",
            "published_at": "2026-09-01T00:00:00+00:00",
            "published_at_precision": "second"
        }],
        "cases": [{
            "id": "INSTALL-CASE-MARKER",
            "title": "安装态案例",
            "decision_at": "2026-09-02T00:00:00+00:00",
            "split": "train",
            "historical_reconstruction": true,
            "provenance": {"split": "train", "pit_archive_verified": true},
            "evidence": [{
                "source_id": "S1",
                "url": "https://install.example/a",
                "published_at": "2026-09-01T00:00:00+00:00",
                "published_at_precision": "second",
                "summary": "合成证据"
            }],
            "decision_summary": "安装态决策摘要 INSTALL-DECISION-MARKER",
            "symbols": []
        }]
    });
    std::fs::write(knowledge.join("historical_cases.json"), cases.to_string()).unwrap();
}

fn run_install_case(tag: &str, with_resources: bool) -> (String, String) {
    let root = temp_dir(tag);
    let install = root.join("install");
    let work = root.join("work");
    std::fs::create_dir_all(&install).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let exe = copy_exe(&install, "qagent-agent.exe");
    if with_resources {
        install_resources(&install);
    }
    let scenarios = work.join("scenarios.json");
    std::fs::write(&scenarios, scenarios_json().to_string()).unwrap();
    let output = Command::new(&exe)
        .current_dir(&work)
        .arg(&scenarios)
        .env_remove("QAGENT_FRAMEWORK_PATH")
        .env_remove("QAGENT_KNOWLEDGE_DIR")
        .env_remove("QAGENT_CONFIG")
        .env_remove("LLM_API_KEY")
        .env_remove("LLM_BASE_URL")
        .env_remove("LLM_MODEL")
        .output()
        .expect("run installed driver");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "installed driver failed: {stderr}\n{stdout}"
    );
    assert!(stderr.is_empty(), "driver stderr: {stderr}");
    let _ = std::fs::remove_dir_all(&root);
    (stdout, stderr)
}

#[test]
fn installed_binary_loads_exe_side_resources_without_source_tree() {
    let (stdout, _) = run_install_case("resources", true);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "expected 3 observations: {stdout}");
    assert!(
        lines[0].contains("INSTALL-FRAMEWORK-MARKER"),
        "framework not loaded from exe-side resources: {:.500}",
        lines[0]
    );
    assert!(
        lines[1].contains("INSTALL-PROTOCOL-MARKER"),
        "protocol not loaded from exe-side resources: {:.500}",
        lines[1]
    );
    assert!(
        lines[2].contains("INSTALL-CASE-MARKER") || lines[2].contains("INSTALL-DECISION-MARKER"),
        "knowledge cases not loaded from exe-side resources: {:.500}",
        lines[2]
    );
    // The checkout assets (still present on this machine) must not have been consulted.
    for line in &lines {
        assert!(
            !line.contains("项目与商业机会判断架构"),
            "source framework used: {line:.300}"
        );
        assert!(
            !line.contains("交易研究案例辅助流程"),
            "source protocol used: {line:.300}"
        );
        assert!(
            !line.contains("hist_001_fed_20180321"),
            "source cases used: {line:.300}"
        );
    }
}

#[test]
fn missing_exe_side_assets_report_file_not_found_without_checkout_fallback() {
    let (stdout, _) = run_install_case("missing", false);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "expected 3 observations: {stdout}");
    // Framework read, protocol read and cases read all fail on the missing exe-side assets.
    assert!(
        lines[0].contains("FileNotFoundError"),
        "framework missing error: {:.500}",
        lines[0]
    );
    assert!(
        lines[1].contains("FileNotFoundError"),
        "protocol missing error: {:.500}",
        lines[1]
    );
    assert!(
        lines[2].contains("FileNotFoundError"),
        "cases missing error: {:.500}",
        lines[2]
    );
    for line in &lines {
        assert!(
            !line.contains("项目与商业机会判断架构"),
            "source framework used: {line:.300}"
        );
        assert!(
            !line.contains("交易研究案例辅助流程"),
            "source protocol used: {line:.300}"
        );
        assert!(
            !line.contains("INSTALL-FRAMEWORK-MARKER"),
            "unexpected install marker"
        );
    }
}
