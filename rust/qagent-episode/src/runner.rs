//! Direct port of `src/qagent/episode_runner.py`: the bounded research batch, review
//! trigger, export and assessment wiring.
//!
//! `agent.run_research` is outside this crate: implement [`RunnerBackend`] against the
//! ported agent loop (question, bound episode id and the stream flag are the observable
//! request; the reply carries the run id, status and executed episode steps).

use std::any::Any;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qagent_paper::persist::resolve_path;
use qagent_paper::Json;

use crate::episode::episode_trajectory;
use crate::error::{EpisodeError, EpisodeResult};
use crate::json_ext::{dumps_pretty, obj_owned, object, py_eq, truthy};
use crate::runtime::{QUESTION, REVIEW_QUESTION};
use crate::trajectory::{assess_episode, clean, render_episode};

/// Opaque client slot passed through to the agent adapter.
///
/// `qagent-episode` does not depend on the LLM crate. Construct a slot from an
/// `Arc<dyn ModelClient>` (or any other `Arc<T>`) with [`client_slot`], pass it in
/// [`RunOptions::client`], and recover it in the backend with [`downcast_client`]:
///
/// ```ignore
/// let slot = client_slot::<dyn ModelClient>(model_client.clone());
/// let client = downcast_client::<dyn ModelClient>(slot.as_ref().unwrap()).unwrap();
/// ```
pub type ClientSlot = Arc<dyn Any + Send + Sync>;

/// Sized holder enabling `Arc<dyn Trait>` values inside a [`ClientSlot`] (a bare
/// `Arc<dyn Any>` cannot be built from an unsized trait object).
pub struct ClientHolder<T: ?Sized>(pub Arc<T>);

/// Wrap an `Arc<T>` (including `Arc<dyn Trait>`) into a [`ClientSlot`].
pub fn client_slot<T: ?Sized + Send + Sync + 'static>(client: Arc<T>) -> ClientSlot {
    Arc::new(ClientHolder::<T>(client))
}

/// Recover the `Arc<T>` stored by [`client_slot`]; `None` when the slot holds another type
/// (or was built by hand from a different concrete `ClientHolder`).
pub fn downcast_client<T: ?Sized + Send + Sync + 'static>(slot: &ClientSlot) -> Option<Arc<T>> {
    slot.downcast_ref::<ClientHolder<T>>()
        .map(|holder| holder.0.clone())
}

/// The observable `run_research` request for an episode run. `model`, `client` and
/// `on_progress` are the Python keyword passthroughs; `home` is the resolved store home
/// (`run_episode` normalises it with the same `resolve_path` used by episode storage).
pub struct RunRequest<'a> {
    pub home: PathBuf,
    pub episode_id: String,
    pub question: String,
    pub stream: bool,
    pub model: Option<String>,
    pub client: Option<ClientSlot>,
    /// Same type as `qagent-agent`'s `ProgressCallback`: the backend may invoke it for its
    /// own streaming events; the runner also invokes it for `episode_decision`.
    pub on_progress: Option<ProgressCallback<'a>>,
}

impl fmt::Debug for RunRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunRequest")
            .field("home", &self.home)
            .field("episode_id", &self.episode_id)
            .field("question", &self.question)
            .field("stream", &self.stream)
            .field("model", &self.model)
            .field("client", &self.client.as_ref().map(|_| "<client>"))
            .field(
                "on_progress",
                &self.on_progress.as_ref().map(|_| "<callback>"),
            )
            .finish()
    }
}

/// The part of `agent.run_research`'s result the batch consumes.
#[derive(Clone, Debug)]
pub struct RunReply {
    pub run_id: String,
    pub status: String,
    pub episode_steps: Vec<Json>,
}

/// Adapter for the bounded agent loop (`agent.run_research`). The request is mutable so the
/// backend can invoke `request.on_progress` with `serde_json::Value` payloads.
///
/// Contract for `on_progress`: `run_episode` passes the callback into `RunRequest` via
/// `Option::take` and takes it back after `run_research` returns, so a backend must either
/// leave `request.on_progress` as it found it (reborrow it, as `qagent-integration` does) or
/// put the same callback back before returning; taking it without restoring would drop the
/// runner's `episode_decision` events for later rounds and the review run.
pub trait RunnerBackend {
    fn run_research(&self, request: &mut RunRequest<'_>) -> EpisodeResult<RunReply>;
}

/// Progress callback: `(kind, payload)`, matching `qagent-agent`'s
/// `&mut (dyn FnMut(&str, serde_json::Value) + Send)`.
pub type ProgressCallback<'a> = &'a mut (dyn FnMut(&str, serde_json::Value) + Send);

/// `run_episode(store, episode_id, steps=60, *, ...)` options.
#[derive(Clone, Debug)]
pub struct RunOptions {
    pub steps: i64,
    pub include_review: bool,
    pub continue_after_partial: bool,
    pub stream: bool,
    /// Passed through as `run_research(..., model=...)`.
    pub model: Option<String>,
    /// Opaque client passed through as `run_research(..., client=...)`; build with
    /// [`client_slot`] and recover with [`downcast_client`] (or let the backend own its
    /// client and ignore this slot).
    pub client: Option<ClientSlot>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            steps: 60,
            include_review: true,
            continue_after_partial: false,
            stream: false,
            model: None,
            client: None,
        }
    }
}

fn validate_steps(steps: i64) -> EpisodeResult<()> {
    if !(1..=150).contains(&steps) {
        return Err(EpisodeError::value("steps must be an integer in 1..150"));
    }
    Ok(())
}

fn own_last_steps(reply: &RunReply) -> Vec<Json> {
    let expected = Json::Str(reply.run_id.clone());
    let mut rows = Vec::new();
    for item in &reply.episode_steps {
        let Some(last_step) = item.get("last_step") else {
            continue;
        };
        let matches = matches!(last_step, Json::Object(_))
            && last_step
                .get("generation")
                .and_then(|generation| generation.get("run_id"))
                .map(|value| py_eq(value, &expected))
                .unwrap_or(false);
        if matches {
            rows.push(last_step.clone());
        }
    }
    rows
}

/// `run_episode(store, episode_id, steps=60, ...)` over a supplied agent backend.
pub fn run_episode(
    home: &Path,
    episode_id: &str,
    options: &RunOptions,
    backend: &dyn RunnerBackend,
    on_progress: Option<ProgressCallback<'_>>,
) -> EpisodeResult<Json> {
    // Fixture uuid sequence is thread-local and scoped to this runner call (cleared on
    // return, error or panic); the app fixture seam still sets it before calling us.
    let _uuid_guard = crate::episode::clear_uuid_sequence_on_exit();
    // Budget validation happens before any I/O (and before constructing a backend call).
    validate_steps(options.steps)?;
    // `home` is resolved once; episode storage and `RunRequest.home` use the same absolute
    // path (matching the CLI/Store-resolved `store.home` in Python).
    let home = resolve_path(home);
    let home = home.as_path();
    let mut on_progress = on_progress;
    let mut runs: Vec<Json> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut generated: i64 = 0;
    for _ in 0..options.steps {
        let before = crate::episode::observe_episode(home, episode_id)?;
        if before.get("status").and_then(Json::as_str) == Some("completed") {
            break;
        }
        let mut request = RunRequest {
            home: home.to_path_buf(),
            episode_id: episode_id.to_string(),
            question: QUESTION.to_string(),
            stream: options.stream,
            model: options.model.clone(),
            client: options.client.clone(),
            on_progress: on_progress.take(),
        };
        let result = backend.run_research(&mut request)?;
        on_progress = request.on_progress.take();
        drop(request);
        let own_rows = own_last_steps(&result);
        runs.push(object(vec![
            ("run_id", Json::Str(result.run_id.clone())),
            ("status", Json::Str(result.status.clone())),
            ("phase", Json::Str("decision".to_string())),
        ]));
        if own_rows.is_empty() {
            errors.push("本轮未执行新决策，保留调查和失败，停止自动推进。".to_string());
            break;
        }
        generated += own_rows.len() as i64;
        if let Some(callback) = on_progress.as_deref_mut() {
            let first = &own_rows[0];
            let payload = object(vec![
                ("episode_id", Json::Str(episode_id.to_string())),
                ("run_id", Json::Str(result.run_id.clone())),
                ("as_of", first.get("as_of").cloned().unwrap_or(Json::Null)),
                (
                    "action",
                    first
                        .get("decision")
                        .and_then(|decision| decision.get("action"))
                        .cloned()
                        .unwrap_or(Json::Null),
                ),
                ("status", Json::Str(result.status.clone())),
            ]);
            let payload = payload.to_serde().unwrap_or(serde_json::Value::Null);
            callback("episode_decision", payload);
        }
        if result.status != "completed" {
            errors.push("决策已执行并保存，但运行含缺口；已推进日不会重做。".to_string());
            if !options.continue_after_partial {
                break;
            }
        }
    }
    let current = crate::episode::observe_episode(home, episode_id)?;
    let trajectory = episode_trajectory(home, episode_id)?;
    let current_completed = current.get("status").and_then(Json::as_str) == Some("completed");
    let has_review = trajectory.get("review").map(truthy).unwrap_or(false);
    if options.include_review && current_completed && !has_review {
        let mut request = RunRequest {
            home: home.to_path_buf(),
            episode_id: episode_id.to_string(),
            question: REVIEW_QUESTION.to_string(),
            stream: options.stream,
            model: options.model.clone(),
            client: options.client.clone(),
            on_progress: on_progress.take(),
        };
        let result = backend.run_research(&mut request)?;
        let _ = &on_progress;
        drop(request);
        runs.push(object(vec![
            ("run_id", Json::Str(result.run_id.clone())),
            ("status", Json::Str(result.status.clone())),
            ("phase", Json::Str("review".to_string())),
        ]));
        if result.status != "completed" {
            errors.push("结果与反事实复盘尚未完整保存。".to_string());
        }
    }
    let trajectory = episode_trajectory(home, episode_id)?;
    let assessment = assess_episode(&trajectory, None)?;
    let episode_status = current.get("status").cloned().unwrap_or(Json::Null);
    Ok(object(vec![
        (
            "status",
            Json::Str(
                if errors.is_empty() {
                    "completed"
                } else {
                    "partial"
                }
                .to_string(),
            ),
        ),
        ("episode_id", Json::Str(episode_id.to_string())),
        ("generated_steps", Json::int(generated)),
        ("episode_status", episode_status),
        ("runs", Json::Array(runs)),
        (
            "errors",
            Json::Array(errors.into_iter().map(Json::Str).collect()),
        ),
        ("assessment", assessment),
    ]))
}

fn write_export(path: &Path, text: &str) -> EpisodeResult<()> {
    // `memory._atomic_write`: a same-directory `.memory-*.tmp` file (text mode, `\n`),
    // then `os.replace`; failures keep the native Python OSError class/message.
    use std::io::Write;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = dir.join(format!(".memory-{}-{serial}.tmp", std::process::id()));
    let result = (|| -> EpisodeResult<()> {
        let mut handle = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| crate::persist::python_errno_error(&error, Some(&temporary)))?;
        handle
            .write_all(text.as_bytes())
            .map_err(|error| crate::persist::python_errno_error(&error, Some(&temporary)))?;
        drop(handle);
        std::fs::rename(&temporary, path).map_err(|error| {
            crate::persist::python_os_error(&error, Some(&temporary), Some(path))
        })?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// `export_episode(home, episode_id)`: clean the trajectory and write the trajectory JSON,
/// Chinese report and assessment atomically under `home/episode_exports`.
pub fn export_episode(home: &Path, episode_id: &str) -> EpisodeResult<Json> {
    let trajectory = episode_trajectory(home, episode_id)?;
    let trajectory = clean(&trajectory)?;
    let folder = resolve_path(home).join("episode_exports");
    std::fs::create_dir_all(&folder)
        .map_err(|error| crate::persist::python_os_error(&error, Some(&folder), None))?;
    let trajectory_path = folder.join(format!("{episode_id}.json"));
    let report_path = folder.join(format!("{episode_id}.md"));
    let assessment_path = folder.join(format!("{episode_id}-assessment.json"));
    let assessment = assess_episode(&trajectory, None)?;
    let trajectory_text = format!(
        "{}\n",
        dumps_pretty(&trajectory).map_err(EpisodeError::value)?
    );
    let report_text = render_episode(&trajectory, None)?;
    let assessment_text = format!(
        "{}\n",
        dumps_pretty(&assessment).map_err(EpisodeError::value)?
    );
    write_export(&trajectory_path, &trajectory_text)?;
    write_export(&report_path, &report_text)?;
    write_export(&assessment_path, &assessment_text)?;
    Ok(obj_owned(vec![
        ("episode_id".to_string(), Json::Str(episode_id.to_string())),
        (
            "paths".to_string(),
            object(vec![
                (
                    "trajectory",
                    Json::Str(trajectory_path.to_string_lossy().to_string()),
                ),
                (
                    "report",
                    Json::Str(report_path.to_string_lossy().to_string()),
                ),
                (
                    "assessment",
                    Json::Str(assessment_path.to_string_lossy().to_string()),
                ),
            ]),
        ),
        ("assessment".to_string(), assessment),
    ]))
}
