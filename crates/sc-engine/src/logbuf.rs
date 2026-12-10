//! Bounded in-memory log shown in the UI (also mirrored to `tracing`).

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub seq: u64,
    /// Milliseconds since engine start.
    pub t_ms: f64,
    pub level: LogLevel,
    pub module: &'static str,
    pub message: String,
}

#[derive(Debug)]
pub struct LogBuffer {
    inner: Mutex<(VecDeque<LogEntry>, u64)>,
    t0: sc_types::MonoNs,
    cap: usize,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        Self {
            inner: Mutex::new((VecDeque::with_capacity(cap), 0)),
            t0: sc_time::now_ns(),
            cap,
        }
    }
    pub fn push(&self, level: LogLevel, module: &'static str, message: impl Into<String>) {
        let message = message.into();
        match level {
            LogLevel::Info => tracing::info!(target: "sync_core", "[{module}] {message}"),
            LogLevel::Warn => tracing::warn!(target: "sync_core", "[{module}] {message}"),
            LogLevel::Error => tracing::error!(target: "sync_core", "[{module}] {message}"),
        }
        let mut g = self.inner.lock();
        g.1 += 1;
        let seq = g.1;
        if g.0.len() >= self.cap {
            g.0.pop_front();
        }
        g.0.push_back(LogEntry {
            seq,
            t_ms: (sc_time::now_ns() - self.t0) as f64 / 1e6,
            level,
            module,
            message,
        });
    }
    pub fn info(&self, m: &'static str, s: impl Into<String>) {
        self.push(LogLevel::Info, m, s)
    }
    pub fn warn(&self, m: &'static str, s: impl Into<String>) {
        self.push(LogLevel::Warn, m, s)
    }
    pub fn error(&self, m: &'static str, s: impl Into<String>) {
        self.push(LogLevel::Error, m, s)
    }
    pub fn last_seq(&self) -> u64 {
        self.inner.lock().1
    }
    /// Entries with `seq > after`.
    pub fn since(&self, after: u64) -> Vec<LogEntry> {
        self.inner
            .lock()
            .0
            .iter()
            .filter(|e| e.seq > after)
            .cloned()
            .collect()
    }
}
