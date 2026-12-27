//! App log writer (port of `Services/Logger.swift`): lines go to
//! `<app_support>/Poe2Holder/logs/app.log`, rotating to `app.log.1` past 1 MB.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::paths::app_support_dir;

const MAX_LOG_SIZE: u64 = 1_048_576;

pub struct Logger {
    log_path: PathBuf,
    lock: Mutex<()>,
}

impl Logger {
    pub fn new() -> Self {
        Self::at(app_support_dir().join("logs").join("app.log"))
    }

    pub fn at(log_path: PathBuf) -> Self {
        if let Some(dir) = log_path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        Self {
            log_path,
            lock: Mutex::new(()),
        }
    }

    pub fn log_file(&self) -> &Path {
        &self.log_path
    }

    pub fn clear(&self) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = fs::remove_file(&self.log_path);
        let mut backup = self.log_path.as_os_str().to_os_string();
        backup.push(".1");
        let _ = fs::remove_file(PathBuf::from(backup));
    }

    /// Appends one line. Never pass secrets here.
    pub fn log(&self, message: &str) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = self.log_path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        // shortcut: single-version rotation (app.log -> app.log.1); upgrade to dated rollover if more history is ever wanted.
        if fs::metadata(&self.log_path).map(|m| m.len()).unwrap_or(0) > MAX_LOG_SIZE {
            let mut backup = self.log_path.as_os_str().to_os_string();
            backup.push(".1");
            let backup = PathBuf::from(backup);
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&self.log_path, &backup);
        }
        // Plain lines (no timestamp), matching the check-free port scope.
        match OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
        {
            Ok(mut file) => {
                let _ = writeln!(file, "{message}");
            }
            Err(_) => {
                let _ = fs::write(&self.log_path, format!("{message}\n"));
            }
        }
    }
}

impl Default for Logger {
    fn default() -> Self {
        Self::new()
    }
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

pub fn logger() -> &'static Logger {
    LOGGER.get_or_init(Logger::new)
}

/// Global convenience: appends a line to the default log file.
pub fn log(message: &str) {
    logger().log(message);
}
