use log::error;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct TaskManager {
    tokens: Mutex<HashMap<String, CancellationToken>>,
}

impl TaskManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, task_id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        if let Ok(mut guard) = self.tokens.lock() {
            guard.insert(task_id.to_string(), token.clone());
        }
        token
    }

    pub fn cancel(&self, task_id: &str) -> bool {
        if let Ok(guard) = self.tokens.lock() {
            if let Some(token) = guard.get(task_id) {
                token.cancel();
                return true;
            }
        }
        false
    }

    pub fn finish(&self, task_id: &str) {
        if let Ok(mut guard) = self.tokens.lock() {
            guard.remove(task_id);
        }
    }
}

#[derive(Serialize, Clone)]
pub struct RuntimeTaskStarted {
    pub task_id: String,
    pub title: String,
    pub steps: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct RuntimeTaskProgress {
    pub task_id: String,
    pub step_index: usize,
    pub step_label: String,
    pub percent: u8,
    pub detail: String,
}

#[derive(Serialize, Clone)]
pub struct RuntimeTaskLog {
    pub task_id: String,
    pub level: String,
    pub line: String,
}

#[derive(Serialize, Clone)]
pub struct RuntimeTaskFinished {
    pub task_id: String,
    pub success: bool,
    pub error: Option<String>,
}

pub struct TaskEmitter<'a> {
    app_handle: &'a AppHandle,
    task_id: String,
}

impl<'a> TaskEmitter<'a> {
    pub fn new(app_handle: &'a AppHandle, task_id: impl Into<String>) -> Self {
        Self {
            app_handle,
            task_id: task_id.into(),
        }
    }

    pub fn started(&self, title: impl Into<String>, steps: &[&str]) {
        let payload = RuntimeTaskStarted {
            task_id: self.task_id.clone(),
            title: title.into(),
            steps: steps.iter().map(|s| (*s).to_string()).collect(),
        };
        if let Err(e) = self.app_handle.emit("runtime_task_started", payload) {
            error!("Failed to emit runtime_task_started: {}", e);
        }
    }

    pub fn progress(
        &self,
        step_index: usize,
        step_label: impl Into<String>,
        percent: u8,
        detail: impl Into<String>,
    ) {
        let payload = RuntimeTaskProgress {
            task_id: self.task_id.clone(),
            step_index,
            step_label: step_label.into(),
            percent: percent.min(100),
            detail: detail.into(),
        };
        if let Err(e) = self.app_handle.emit("runtime_task_progress", payload) {
            error!("Failed to emit runtime_task_progress: {}", e);
        }
    }

    pub fn log(&self, level: impl Into<String>, line: impl Into<String>) {
        let payload = RuntimeTaskLog {
            task_id: self.task_id.clone(),
            level: level.into(),
            line: line.into(),
        };
        if let Err(e) = self.app_handle.emit("runtime_task_log", payload) {
            error!("Failed to emit runtime_task_log: {}", e);
        }
    }

    pub fn finished(&self, success: bool, error: Option<String>) {
        let payload = RuntimeTaskFinished {
            task_id: self.task_id.clone(),
            success,
            error,
        };
        if let Err(e) = self.app_handle.emit("runtime_task_finished", payload) {
            error!("Failed to emit runtime_task_finished: {}", e);
        }
    }
}
