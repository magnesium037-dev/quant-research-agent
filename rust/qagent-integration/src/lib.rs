//! End-to-end adapters joining the real `qagent-agent` bounded loop with the pure-Rust
//! `qagent-episode` runtime (no PyO3, no network, no live model).
//!
//! * [`EpisodeAgentBridge`] implements `qagent_agent::EpisodeBridge` on top of
//!   `qagent_episode::bridge::*` (`serde_json::Value` boundary over the episode runtime).
//! * [`AgentRunnerBackend`] implements `qagent_episode::runner::RunnerBackend` by calling
//!   the **real** `qagent_agent::run_research` with a `ScriptedModelClient`-style
//!   `ModelClient` passed through `RunnerBackend` (`model`/`client`/`on_progress`/`stream`).
//!
//! It exists as a separate crate to avoid a dependency cycle: `qagent-agent` only knows its
//! `EpisodeBridge` trait, and `qagent-episode` only knows `RunnerBackend`.

use std::path::{Path, PathBuf};
use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use qagent_agent::testing::MemoryStore;
use qagent_agent::{AgentError, AgentStore, EpisodeBridge, RunOptions};
use qagent_episode::bridge as ep_bridge;
use qagent_episode::error::{EpisodeError, EpisodeResult};
use qagent_episode::runner::{
    downcast_client, RunOptions as EpisodeRunOptions, RunReply, RunRequest, RunnerBackend,
};
use qagent_episode::Json;
use qagent_llm::ModelClient;
use serde_json::Value;

fn to_agent(error: EpisodeError) -> AgentError {
    AgentError::new(error.class_name(), error.message())
}

/// `qagent_agent::EpisodeBridge` implementation backed by `qagent-episode`.
pub struct EpisodeAgentBridge {
    home: PathBuf,
    protocol: Json,
    errors: Mutex<Vec<String>>,
}

impl EpisodeAgentBridge {
    /// `home` is the fallback store home when the `AgentStore` does not expose one;
    /// `protocol` is the versioned study protocol (`qagent_episode::load_default_protocol()`
    /// or `load_protocol(path)`).
    pub fn new(home: impl Into<PathBuf>, protocol: Json) -> Self {
        Self {
            home: home.into(),
            protocol,
            errors: Mutex::new(Vec::new()),
        }
    }

    /// Non-fatal bridge errors (e.g. a `record_tool` call whose JSON could not be converted).
    pub fn errors(&self) -> Vec<String> {
        self.errors
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn store_home(&self, store: &dyn AgentStore) -> PathBuf {
        store
            .home()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.home.clone())
    }
}

impl EpisodeBridge for EpisodeAgentBridge {
    fn episode_tools(&self) -> Vec<Value> {
        ep_bridge::episode_tools_value()
    }

    fn make_context(
        &self,
        store: &mut dyn AgentStore,
        session_id: &str,
        run_id: &str,
        model: &str,
        model_run: bool,
    ) -> Result<Value, AgentError> {
        let home = self.store_home(store);
        ep_bridge::make_context_value(&home, session_id, &self.protocol, run_id, model, model_run)
            .map_err(to_agent)
    }

    fn review_mode(&self, context: &Value) -> bool {
        ep_bridge::review_mode(context)
    }

    fn initial_messages(&self, context: &Value, question: &str) -> Result<Vec<Value>, AgentError> {
        ep_bridge::initial_messages_value(context, question).map_err(to_agent)
    }

    fn dispatch_episode(
        &self,
        context: &mut Value,
        name: &str,
        arguments: &Value,
    ) -> Result<Value, AgentError> {
        ep_bridge::dispatch_episode_value(context, name, arguments).map_err(to_agent)
    }

    fn record_tool(
        &self,
        context: &mut Value,
        call_id: &Value,
        name: &str,
        arguments: &Value,
        result: &Value,
        cached: bool,
    ) {
        if let Err(error) =
            ep_bridge::record_tool_value(context, call_id, name, arguments, result, cached)
        {
            self.errors
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(error.text());
        }
    }

    fn finalize_context(&self, context: &mut Value) -> Result<(), AgentError> {
        ep_bridge::finalize_context_value(context).map_err(to_agent)
    }

    fn render_run(
        &self,
        context: &Value,
        answer: &str,
        failures: &mut Vec<String>,
    ) -> Result<String, AgentError> {
        // The agent passes `Value::Null` when initialization failed (Python render_run(None)).
        // `failures` is mutable and shared with the agent: episode gaps appended by
        // `render_run` ("未形成已执行决策" / "未保存完整的结果与反事实复盘") must reach the
        // agent so `status` becomes `partial` exactly like Python's shared list.
        let result = if context.is_null() {
            qagent_episode::runtime::render_run(None, answer, failures)
        } else {
            ep_bridge::render_run_value(Some(context), answer, failures)
        };
        result.map_err(to_agent)
    }

    fn thread_local_snapshot(&self) -> Option<Box<dyn Any + Send>> {
        // Capture (and drain) the caller thread's episode fixture UUID sequence before
        // `run_research` moves the loop to a scoped worker thread inside a Tokio runtime.
        qagent_episode::episode::snapshot_uuid_sequence()
            .map(|snapshot| Box::new(snapshot) as Box<dyn Any + Send>)
    }

    fn install_thread_local(&self, snapshot: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        let snapshot = snapshot
            .downcast::<qagent_episode::episode::UuidSequenceSnapshot>()
            .ok()?;
        let guard = qagent_episode::episode::install_uuid_sequence(*snapshot);
        // Held by the agent's worker frame and dropped on the worker at run end.
        Some(Box::new(guard) as Box<dyn Any + Send>)
    }
}

/// `RunnerBackend` over the **real** `qagent_agent::run_research` loop. Audit results of
/// every agent run are kept in [`AgentRunnerBackend::results`] for assertions.
pub struct AgentRunnerBackend {
    home: PathBuf,
    bridge: EpisodeAgentBridge,
    default_model: String,
    default_client: Option<Arc<dyn ModelClient>>,
    counter: AtomicUsize,
    results: Mutex<Vec<Value>>,
}

impl AgentRunnerBackend {
    pub fn new(home: impl Into<PathBuf>, bridge: EpisodeAgentBridge) -> Self {
        Self {
            home: home.into(),
            bridge,
            default_model: "synthetic-model".to_string(),
            default_client: None,
            counter: AtomicUsize::new(0),
            results: Mutex::new(Vec::new()),
        }
    }

    /// Fallback client when `RunnerBackend`'s `client` slot is not supplied.
    pub fn with_default_client(mut self, client: Arc<dyn ModelClient>) -> Self {
        self.default_client = Some(client);
        self
    }

    pub fn with_default_model(mut self, model: impl Into<String>) -> Self {
        self.default_model = model.into();
        self
    }

    pub fn bridge(&self) -> &EpisodeAgentBridge {
        &self.bridge
    }

    /// Raw `run_research` results (Value) in call order.
    pub fn results(&self) -> Vec<Value> {
        self.results
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

impl RunnerBackend for AgentRunnerBackend {
    fn run_research(&self, request: &mut RunRequest<'_>) -> EpisodeResult<RunReply> {
        let sequence = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let model = request
            .model
            .clone()
            .unwrap_or_else(|| self.default_model.clone());
        let client = request
            .client
            .as_ref()
            .and_then(downcast_client::<dyn ModelClient>)
            .or_else(|| self.default_client.clone())
            .ok_or_else(|| {
                EpisodeError::value(
                    "no model client supplied to RunnerBackend (client slot or default)",
                )
            })?;
        // `request.home` is resolved by `run_episode`; fall back to the configured home only
        // if a direct caller passes an empty path.
        let home = if request.home.as_os_str().is_empty() {
            self.home.clone()
        } else {
            request.home.clone()
        };
        let mut store = MemoryStore::new()
            .with_home(home)
            .with_run_id(format!("agent-run-{sequence}"));
        let question = request.question.clone();
        let episode_id = request.episode_id.clone();
        // Forward the runner's callback through a local closure: `RunRequest`'s callback
        // borrow has a longer lifetime than the locals required by the agent's
        // `run_research<'a>` signature, and a local closure can be reborrowed for the call.
        let mut callback_slot = request.on_progress.take();
        let mut forward = |kind: &str, value: Value| {
            if let Some(callback) = callback_slot.as_deref_mut() {
                callback(kind, value);
            }
        };
        let options = RunOptions {
            model: Some(model),
            client: Some(client),
            stream: request.stream,
            episode_session_id: Some(episode_id),
            episode: Some(&self.bridge),
            on_progress: Some(&mut forward),
            ..RunOptions::default()
        };
        let outcome = qagent_agent::run_research(&question, &mut store, options);
        request.on_progress = callback_slot.take();
        let result = outcome.map_err(|error| EpisodeError::new(error.class, error.message))?;
        self.results
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(result.clone());
        let run_id = result
            .get("run_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let status = result
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("partial")
            .to_string();
        let steps_value = result
            .get("episode_steps")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let steps_json = Json::from_serde(&steps_value).map_err(EpisodeError::value)?;
        let episode_steps = steps_json
            .as_array()
            .map(|items| items.to_vec())
            .unwrap_or_default();
        Ok(RunReply {
            run_id,
            status,
            episode_steps,
        })
    }
}

/// Convenience: convert a `RunnerBackend`'s client arc into a `qagent_episode::ClientSlot`.
pub fn model_client_slot(client: Arc<dyn ModelClient>) -> qagent_episode::ClientSlot {
    qagent_episode::client_slot::<dyn ModelClient>(client)
}

/// Episode runner options using the model/client passthrough.
pub fn runner_options(
    steps: i64,
    include_review: bool,
    stream: bool,
    model: Option<String>,
    client: Option<Arc<dyn ModelClient>>,
) -> EpisodeRunOptions {
    EpisodeRunOptions {
        steps,
        include_review,
        stream,
        model,
        client: client.map(model_client_slot),
        ..Default::default()
    }
}
