//! Injectable clock, sleeper, and cancellation primitives.
//!
//! `streamed_message` uses `time.monotonic()` for its 50 ms preview throttle; the pilot uses
//! `time.sleep` for request pacing. Both are injected so tests are deterministic and never
//! wait on wall-clock time. Cancellation mirrors `threading.Event` (`cancel_event`): the
//! token can be set from any thread and observed synchronously or awaited.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Boxed future returned by injectable asynchronous hooks.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Monotonic clock (`time.monotonic()`).
pub trait Clock: Send + Sync {
    fn monotonic(&self) -> Duration;
}

/// Production clock. Like Python's `time.monotonic()`, the value starts far above the 50 ms
/// preview interval so the first chunk always emits a preview, regardless of how recently
/// the process started.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn monotonic(&self) -> Duration {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        Duration::from_secs(1_000_000) + START.get_or_init(Instant::now).elapsed()
    }
}

/// A clock frozen at a fixed monotonic value.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub Duration);

impl Clock for FixedClock {
    fn monotonic(&self) -> Duration {
        self.0
    }
}

/// A clock advanced explicitly by tests.
#[derive(Debug, Clone)]
pub struct ManualClock {
    value: Arc<Mutex<Duration>>,
}

impl ManualClock {
    pub fn new(start: Duration) -> Self {
        Self {
            value: Arc::new(Mutex::new(start)),
        }
    }

    pub fn advance(&self, delta: Duration) {
        let mut value = self
            .value
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *value += delta;
    }

    pub fn set(&self, value: Duration) {
        *self
            .value
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = value;
    }
}

impl Clock for ManualClock {
    fn monotonic(&self) -> Duration {
        *self
            .value
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// A clock that yields a fixed script and repeats the last value once exhausted. Used by
/// the Python differential to reproduce `agent.time.monotonic` call-by-call.
#[derive(Debug, Clone)]
pub struct SequenceClock {
    values: Arc<Mutex<VecDeque<Duration>>>,
    last: Arc<Mutex<Duration>>,
}

impl SequenceClock {
    pub fn new(values: impl IntoIterator<Item = Duration>) -> Self {
        let mut queue: VecDeque<Duration> = values.into_iter().collect();
        let initial = queue.pop_front().unwrap_or(Duration::ZERO);
        Self {
            values: Arc::new(Mutex::new(queue)),
            last: Arc::new(Mutex::new(initial)),
        }
    }
}

impl Clock for SequenceClock {
    fn monotonic(&self) -> Duration {
        let mut queue = self
            .values
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(next) = queue.pop_front() {
            *self
                .last
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = next;
            next
        } else {
            *self
                .last
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
        }
    }
}

/// Asynchronous sleeper (`time.sleep`); only used for optional pilot request pacing.
pub trait Sleeper: Send + Sync {
    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()>;
}

/// Production sleeper backed by Tokio timers.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioSleeper;

impl Sleeper for TokioSleeper {
    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            tokio::time::sleep(duration).await;
        })
    }
}

/// Sleeper that returns immediately (offline defaults).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopSleeper;

impl Sleeper for NoopSleeper {
    fn sleep(&self, _duration: Duration) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// Sleeper that records every requested delay and then delegates (or returns immediately).
#[derive(Clone)]
pub struct RecordingSleeper {
    sleeps: Arc<Mutex<Vec<Duration>>>,
    inner: Option<Arc<dyn Sleeper>>,
}

impl std::fmt::Debug for RecordingSleeper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingSleeper")
            .field("sleeps", &self.sleeps())
            .finish()
    }
}

impl RecordingSleeper {
    pub fn new(inner: Option<Arc<dyn Sleeper>>) -> Self {
        Self {
            sleeps: Arc::new(Mutex::new(Vec::new())),
            inner,
        }
    }

    pub fn sleeps(&self) -> Vec<Duration> {
        self.sleeps
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

impl Sleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        self.sleeps
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(duration);
        match &self.inner {
            Some(inner) => inner.sleep(duration),
            None => Box::pin(async {}),
        }
    }
}

/// `threading.Event` analogue for cancellation (`cancel_event`).
#[derive(Clone)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
    sender: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        let (sender, _receiver) = tokio::sync::watch::channel(false);
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            sender: Arc::new(sender),
        }
    }

    /// Set the cancellation flag; safe from any thread and idempotent.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        let _ = self.sender.send(true);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// Resolves once cancellation has been requested (immediately if already set).
    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let mut receiver = self.sender.subscribe();
        if self.is_cancelled() {
            return;
        }
        while receiver.changed().await.is_ok() {
            if *receiver.borrow() {
                return;
            }
        }
    }
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}
