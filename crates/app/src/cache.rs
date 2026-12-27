//! File-based JSON cache with TTL and size limits (port of `Services/CacheStore.swift`).
//! Files live under `<app_support>/Poe2Holder/cache/`.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::paths::app_support_dir;

const MAX_CACHE_SIZE_BYTES: u64 = 50 * 1_024 * 1_024;

/// Default TTLs (seconds), matching Swift.
pub mod ttl {
    use std::time::Duration;

    pub const TRADE_DATA: Duration = Duration::from_secs(86_400); // 24h
    pub const PRICE_CHECK: Duration = Duration::from_secs(300); // 5 min
    pub const CURRENCY_RATES: Duration = Duration::from_secs(900); // 15 min
    pub const EMPTY_RESULT: Duration = Duration::from_secs(120); // 2 min
    pub const STATS: Duration = Duration::from_secs(3_600); // 1h
    pub const SEARCH_RESULT: Duration = Duration::from_secs(300); // 5 min
    pub const POE2SCOUT_LIST: Duration = Duration::from_secs(86_400); // 24h
    pub const HISTORY: Duration = Duration::from_secs(900); // 15 min
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    expires_at: u64,
    payload: serde_json::Value,
}

pub struct CacheStore {
    dir: PathBuf,
}

impl CacheStore {
    pub fn new() -> Self {
        Self::at(app_support_dir().join("cache"))
    }

    pub fn at(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self { dir }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let path = self.entry_path(key);
        let raw = fs::read(&path).ok()?;
        let entry: CacheEntry = match serde_json::from_slice(&raw) {
            Ok(entry) => entry,
            Err(_) => {
                let _ = fs::remove_file(&path);
                return None;
            }
        };
        if entry.expires_at <= now_secs() {
            let _ = fs::remove_file(&path);
            return None;
        }
        serde_json::from_value(entry.payload).ok()
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T, ttl: Duration) {
        let Ok(payload) = serde_json::to_value(value) else {
            return;
        };
        let entry = CacheEntry {
            expires_at: now_secs().saturating_add(ttl.as_secs()),
            payload,
        };
        let Ok(bytes) = serde_json::to_vec(&entry) else {
            return;
        };
        let _ = fs::create_dir_all(&self.dir);
        let _ = fs::write(self.entry_path(key), bytes);
        self.prune_disk_if_needed();
    }

    pub fn remove(&self, key: &str) {
        let _ = fs::remove_file(self.entry_path(key));
    }

    pub fn clear_all(&self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::create_dir_all(&self.dir);
    }

    /// Total size in bytes of all cache files on disk.
    pub fn estimated_size(&self) -> u64 {
        fs::read_dir(&self.dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.metadata().ok())
                    .filter(|meta| meta.is_file())
                    .map(|meta| meta.len())
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Sanitized cache file names currently on disk.
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.metadata().map(|m| m.is_file()).unwrap_or(false))
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn entry_path(&self, key: &str) -> PathBuf {
        self.dir.join(sanitized_key(key))
    }

    fn prune_disk_if_needed(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, u64, SystemTime)> = entries
            .flatten()
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                Some((
                    entry.path(),
                    meta.len(),
                    meta.modified().unwrap_or(UNIX_EPOCH),
                ))
            })
            .collect();
        let mut remaining: u64 = files.iter().map(|(_, size, _)| *size).sum();
        if remaining <= MAX_CACHE_SIZE_BYTES {
            return;
        }
        files.sort_by_key(|(_, _, modified)| *modified);
        for (path, size, _) in files {
            if remaining <= MAX_CACHE_SIZE_BYTES {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                remaining = remaining.saturating_sub(size);
            }
        }
    }
}

impl Default for CacheStore {
    fn default() -> Self {
        Self::new()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Same rule as Swift `sanitizedKey`: alphanumerics plus `_-.` are kept, everything else becomes `_`.
fn sanitized_key(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::sanitized_key;

    #[test]
    fn sanitized_key_replaces_each_disallowed_char() {
        assert_eq!(sanitized_key("poe2scout:history:Std:1"), "poe2scout_history_Std_1");
        assert_eq!(sanitized_key("a::b"), "a__b");
        assert_eq!(sanitized_key("ok_name-1.2"), "ok_name-1.2");
    }
}
