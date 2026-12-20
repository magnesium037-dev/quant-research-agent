//! Offline differential driver: reads one JSON request from stdin and writes one JSON
//! result to stdout, exposing the crate's `_parse`, `_fetch` and `read_material` paths
//! with injectable limits/policy/resolver/TLS roots for the Python↔Rust comparison.

use qagent_materials::{
    IpPolicy, Limits, MaterialError, Materials, Options, Resolver, StaticResolver, SystemResolver,
    TlsMode,
};
use serde_json::{json, Value};
use std::io::Read;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn parse_limits(request: &Value) -> Limits {
    let mut limits = Limits::default();
    if let Some(v) = request.get("max_bytes").and_then(Value::as_u64) {
        limits.max_bytes = v as usize;
    }
    if let Some(v) = request.get("max_text").and_then(Value::as_u64) {
        limits.max_text = v as usize;
    }
    if let Some(v) = request.get("timeout_ms").and_then(Value::as_u64) {
        limits.timeout = Duration::from_millis(v);
    }
    if let Some(v) = request.get("max_redirects").and_then(Value::as_u64) {
        limits.max_redirects = v as usize;
    }
    limits
}

fn error_json(err: &MaterialError) -> Value {
    let kind = match err.kind() {
        qagent_materials::ErrorKind::Value => "value",
        qagent_materials::ErrorKind::Timeout => "timeout",
        qagent_materials::ErrorKind::Other => "other",
    };
    json!({
        "error": {
            "kind": kind,
            "type_name": err.type_name(),
            "message": err.message(),
            "agent": err.agent_message(),
        }
    })
}

#[tokio::main]
async fn main() {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .expect("read stdin");
    let request: Value = serde_json::from_str(&input).expect("valid JSON request");
    let op = request.get("op").and_then(Value::as_str).unwrap_or("parse");

    let policy = match request.get("policy").and_then(Value::as_str) {
        Some("loopback") => IpPolicy::allow_loopback_for_tests(),
        _ => IpPolicy::public_only(),
    };
    let resolver: Arc<dyn Resolver> = match request.get("resolves").and_then(Value::as_object) {
        Some(map) => {
            let entries = map.iter().map(|(host, addrs)| {
                let ips = addrs
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(|ip| ip.parse::<IpAddr>().expect("valid test IP"))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                (host.clone(), ips)
            });
            Arc::new(StaticResolver::new(entries))
        }
        None => Arc::new(SystemResolver),
    };
    let tls = match request.get("tls_roots_pem").and_then(Value::as_array) {
        Some(pems) => TlsMode::CustomRoots(
            pems.iter()
                .filter_map(Value::as_str)
                .map(|pem| pem.as_bytes().to_vec())
                .collect(),
        ),
        None => TlsMode::Platform,
    };
    let materials = Materials::with_options(Options {
        limits: parse_limits(&request),
        policy,
        resolver,
        tls,
    });

    let output = match op {
        "parse" => {
            let body: Vec<u8> = request
                .get("body")
                .and_then(Value::as_array)
                .map(|bytes| {
                    bytes
                        .iter()
                        .filter_map(Value::as_u64)
                        .map(|b| b as u8)
                        .collect()
                })
                .unwrap_or_default();
            let content_type = request
                .get("content_type")
                .and_then(Value::as_str)
                .unwrap_or("");
            let location = request
                .get("location")
                .and_then(Value::as_str)
                .unwrap_or("");
            match materials.parse(&body, content_type, location) {
                Ok(document) => json!({ "ok": document }),
                Err(err) => error_json(&err),
            }
        }
        "read" => {
            let location = request
                .get("location")
                .and_then(Value::as_str)
                .unwrap_or("");
            let allowed: Vec<PathBuf> = request
                .get("allowed_files")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default();
            match materials.read_material(location, &allowed).await {
                Ok(document) => json!({ "ok": document }),
                Err(err) => error_json(&err),
            }
        }
        "fetch" => {
            let url = request.get("url").and_then(Value::as_str).unwrap_or("");
            match materials.fetch(url).await {
                Ok(fetched) => json!({
                    "ok": {
                        "body_len": fetched.body.len(),
                        "content_type": fetched.content_type,
                        "final_url": fetched.final_url,
                    }
                }),
                Err(err) => error_json(&err),
            }
        }
        other => json!({
            "error": {
                "kind": "other",
                "type_name": "ValueError",
                "message": format!("unknown driver op: {other}"),
                "agent": format!("unknown driver op: {other}"),
            }
        }),
    };
    println!("{output}");
}
