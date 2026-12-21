//! `tests/test_paper_runner.py` scenarios at the typed Rust API (scripted backend, temp home).

mod common;

use qagent_paper::{
    run_session, validate_steps, validate_steps_json, Json, PaperError, ResearchReply,
    ScriptedBackend, RESEARCH_PROMPT,
};
use std::path::Path;

fn status(value: &str) -> Result<Json, PaperError> {
    Ok(Json::parse(value).unwrap())
}

fn reply(run_id: &str, status: &str) -> Result<ResearchReply, PaperError> {
    Ok(ResearchReply {
        run_id: run_id.to_string(),
        status: status.to_string(),
    })
}

#[test]
fn stops_when_model_does_not_advance_and_never_fabricates_steps() {
    let home = common::temp_home("runner-stop");
    let mut backend = ScriptedBackend::new(
        vec![status(
            r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#,
        )],
        true,
        vec![reply("r1", "completed")],
    );
    let result = run_session(&mut backend, &home, "s1", 150).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(0));
    assert_eq!(result.get("status").unwrap().as_str(), Some("partial"));
    assert_eq!(result.get("requested_steps").unwrap().as_i64(), Some(150));
    assert_eq!(backend.calls.len(), 1);
    assert_eq!(backend.calls[0].session_id, "s1");
    assert_eq!(backend.calls[0].question, RESEARCH_PROMPT);
    assert_eq!(
        result.get("errors").unwrap().as_array().unwrap()[0].as_str(),
        Some("Agent did not advance the paper account; stopped without inventing a decision.")
    );
    assert_eq!(
        result.get("runs").unwrap().as_array().unwrap()[0]
            .get("run_id")
            .unwrap()
            .as_str(),
        Some("r1")
    );
    assert_eq!(
        result
            .get("account")
            .unwrap()
            .get("status")
            .unwrap()
            .as_str(),
        Some("active")
    );
}

#[test]
fn saved_step_is_counted_but_incomplete_report_stops_without_retry() {
    let home = common::temp_home("runner-partial");
    let before = r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#;
    let after = r#"{"status":"active","observation":{"as_of":"2024-01-02"}}"#;
    let mut backend = ScriptedBackend::new(
        vec![status(before), status(after), status(after)],
        false,
        vec![reply("r1", "partial")],
    );
    let result = run_session(&mut backend, &home, "s1", 150).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(1));
    assert_eq!(result.get("status").unwrap().as_str(), Some("partial"));
    assert_eq!(backend.calls.len(), 1);
    assert_eq!(backend.status_calls, 3);
    assert_eq!(
        result.get("errors").unwrap().as_array().unwrap()[0].as_str(),
        Some("The paper step was saved but the research run was incomplete; stopped for review.")
    );
}

#[test]
fn completed_account_never_calls_model() {
    let home = common::temp_home("runner-done");
    let mut backend = ScriptedBackend::new(
        vec![status(
            r#"{"status":"completed","observation":{"as_of":"2024-01-01"}}"#,
        )],
        true,
        vec![],
    );
    let result = run_session(&mut backend, &home, "s1", 2).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(0));
    assert_eq!(result.get("status").unwrap().as_str(), Some("completed"));
    assert!(backend.calls.is_empty());
    assert!(result.get("errors").unwrap().as_array().unwrap().is_empty());
    assert_eq!(backend.status_calls, 2);
}

#[test]
fn another_runs_advance_is_not_counted_as_this_models_decision() {
    let home = common::temp_home("runner-other");
    let before = r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#;
    let after = r#"{"status":"active","observation":{"as_of":"2024-01-02"},"last_step":{"advanced":true,"generation":{"entrypoint":"agent","run_id":"other"}}}"#;
    let mut backend = ScriptedBackend::new(
        vec![status(before), status(after), status(after)],
        false,
        vec![reply("this", "partial")],
    );
    let result = run_session(&mut backend, &home, "s1", 1).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(0));
    assert_eq!(result.get("status").unwrap().as_str(), Some("partial"));
    assert_eq!(backend.calls.len(), 1);
}

#[test]
fn advance_then_stall_counts_only_the_advanced_step() {
    let home = common::temp_home("runner-advance");
    let before = r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#;
    let after = r#"{"status":"active","observation":{"as_of":"2024-01-02"},"last_step":{"advanced":true,"generation":{"entrypoint":"agent","run_id":"r1"}}}"#;
    let mut backend = ScriptedBackend::new(
        vec![
            status(before),
            status(after),
            status(after),
            status(after),
            status(after),
        ],
        false,
        vec![reply("r1", "completed"), reply("r2", "completed")],
    );
    let result = run_session(&mut backend, &home, "s1", 2).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(1));
    assert_eq!(result.get("status").unwrap().as_str(), Some("partial"));
    assert_eq!(result.get("runs").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(backend.calls.len(), 2);
    assert_eq!(backend.status_calls, 5);
}

#[test]
fn invalid_budget_rejected_before_io() {
    let home = common::temp_home("runner-invalid");
    for steps in [0, 151, -1] {
        let mut backend = ScriptedBackend::new(vec![], true, vec![]);
        let error = run_session(&mut backend, &home, "s1", steps).unwrap_err();
        assert_eq!(error.class_name(), "ValueError");
        assert_eq!(error.message(), "steps must be an integer in 1..150");
        assert!(backend.calls.is_empty() && backend.status_calls == 0);
    }
    for value in [
        Json::Bool(true),
        Json::Float(1.5),
        Json::Str("1".to_string()),
        Json::int(0),
        Json::int(151),
    ] {
        let error = validate_steps_json(&value).unwrap_err();
        assert_eq!(error.message(), "steps must be an integer in 1..150");
    }
    assert_eq!(validate_steps(1).unwrap(), 1);
    assert_eq!(validate_steps(150).unwrap(), 150);
}

#[test]
fn missing_observation_date_is_treated_as_a_change() {
    let home = common::temp_home("runner-nodate");
    let before = r#"{"status":"active"}"#;
    let after = r#"{"status":"active","observation":{"as_of":"2024-01-02"}}"#;
    let mut backend = ScriptedBackend::new(
        vec![status(before), status(after), status(after)],
        false,
        vec![reply("r1", "completed")],
    );
    let result = run_session(&mut backend, &home, "s1", 1).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(1));
    assert_eq!(result.get("status").unwrap().as_str(), Some("completed"));
    let _ = Path::new(&home);
}

#[test]
fn non_mapping_mock_shapes_raise_python_attribute_error() {
    // R5: real `status_session` always returns an object; mock shapes with a non-mapping
    // `observation`, `last_step`, `generation` or status raise the same AttributeError as
    // Python (`value.get(...)`), instead of being treated as "no change".
    let home = common::temp_home("runner-attr");
    let run2 = r#"{"status":"active","observation":{"as_of":"2024-01-02"}}"#;
    let reply = || vec![reply("r1", "completed")];
    let cases: Vec<(Json, usize, &str)> = vec![
        (
            Json::parse(r#"{"status":"active","observation":null}"#).unwrap(),
            1,
            "'NoneType' object has no attribute 'get'",
        ),
        (Json::parse(r#"{"status":"active"}"#).unwrap(), 1, ""),
    ];
    // observation: null
    let mut backend = ScriptedBackend::new(
        vec![
            status(r#"{"status":"active","observation":null}"#),
            status(run2),
            status(run2),
        ],
        false,
        reply(),
    );
    let error = run_session(&mut backend, &home, "s1", 1).unwrap_err();
    assert_eq!(error.class_name(), "AttributeError");
    assert_eq!(error.message(), cases[0].2);
    assert_eq!(backend.calls.len(), 1);
    assert_eq!(backend.status_calls, 2);
    // observation: []
    let mut backend = ScriptedBackend::new(
        vec![
            status(r#"{"status":"active","observation":[]}"#),
            status(run2),
            status(run2),
        ],
        false,
        reply(),
    );
    let error = run_session(&mut backend, &home, "s1", 1).unwrap_err();
    assert_eq!(error.class_name(), "AttributeError");
    assert_eq!(error.message(), "'list' object has no attribute 'get'");
    // last_step: [1]
    let after_list = r#"{"status":"active","observation":{"as_of":"2024-01-02"},"last_step":[1]}"#;
    let mut backend = ScriptedBackend::new(
        vec![status(run2), status(after_list), status(run2)],
        false,
        reply(),
    );
    let error = run_session(&mut backend, &home, "s1", 1).unwrap_err();
    assert_eq!(error.message(), "'list' object has no attribute 'get'");
    // generation: [1]
    let after_gen = r#"{"status":"active","observation":{"as_of":"2024-01-02"},"last_step":{"advanced":true,"generation":[1]}}"#;
    let mut backend = ScriptedBackend::new(
        vec![
            status(r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#),
            status(after_gen),
            status(after_gen),
        ],
        false,
        reply(),
    );
    let error = run_session(&mut backend, &home, "s1", 1).unwrap_err();
    assert_eq!(error.message(), "'list' object has no attribute 'get'");
    // non-dict status object: `before.get("status")` fails before any research call.
    let mut backend =
        ScriptedBackend::new(vec![Ok(Json::Array(vec![Json::int(1)]))], false, vec![]);
    let error = run_session(&mut backend, &home, "s1", 1).unwrap_err();
    assert_eq!(error.class_name(), "AttributeError");
    assert_eq!(error.message(), "'list' object has no attribute 'get'");
    assert!(backend.calls.is_empty());
    assert_eq!(backend.status_calls, 1);
}

#[test]
fn generation_check_is_short_circuited_like_python() {
    // F4: `generation.get("run_id")` is only evaluated when as_of changed and advanced is truthy;
    // `advanced:false` / unchanged as_of short-circuit before touching the list `generation`.
    let home = common::temp_home("runner-shortcircuit");
    let run1 = r#"{"status":"active","observation":{"as_of":"2024-01-01"}}"#;
    let same_as_of = r#"{"status":"active","observation":{"as_of":"2024-01-01"},"last_step":{"advanced":true,"generation":[1]}}"#;
    let mut backend = ScriptedBackend::new(
        vec![status(run1), status(same_as_of), status(same_as_of)],
        false,
        vec![reply("r1", "completed")],
    );
    let result = run_session(&mut backend, &home, "s1", 1).unwrap();
    assert_eq!(result.get("generated_steps").unwrap().as_i64(), Some(0));
    assert_eq!(result.get("status").unwrap().as_str(), Some("partial"));
    assert_eq!(backend.calls.len(), 1);
    assert_eq!(backend.status_calls, 3);
    for advanced in ["false", "0"] {
        let after = format!(
            r#"{{"status":"active","observation":{{"as_of":"2024-01-02"}},"last_step":{{"advanced":{advanced},"generation":[1]}}}}"#
        );
        let mut backend = ScriptedBackend::new(
            vec![status(run1), status(&after), status(&after)],
            false,
            vec![reply("r1", "completed")],
        );
        let result = run_session(&mut backend, &home, "s1", 1).unwrap();
        assert_eq!(
            result.get("generated_steps").unwrap().as_i64(),
            Some(0),
            "advanced={advanced}"
        );
        assert_eq!(result.get("status").unwrap().as_str(), Some("partial"));
        assert_eq!(backend.calls.len(), 1);
        assert_eq!(backend.status_calls, 3);
    }
    // When both conditions hold, the list generation still raises AttributeError.
    let raises = r#"{"status":"active","observation":{"as_of":"2024-01-02"},"last_step":{"advanced":true,"generation":[1]}}"#;
    let mut backend = ScriptedBackend::new(
        vec![status(run1), status(raises), status(raises)],
        false,
        vec![reply("r1", "completed")],
    );
    let error = run_session(&mut backend, &home, "s1", 1).unwrap_err();
    assert_eq!(error.class_name(), "AttributeError");
    assert_eq!(error.message(), "'list' object has no attribute 'get'");
}
