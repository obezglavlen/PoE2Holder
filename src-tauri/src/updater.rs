//! Signed update checks shared by startup and the Settings screen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::Backend;

const ENDPOINT: &str =
    "https://github.com/obezglavlen/PoE2Holder/releases/latest/download/latest.json";
static BUSY: AtomicBool = AtomicBool::new(false);

struct UpdateGuard;

impl UpdateGuard {
    fn acquire() -> Result<Self, String> {
        BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "An update check or installation is already in progress.".to_string())
    }
}

impl Drop for UpdateGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

pub fn available() -> bool {
    !cfg!(debug_assertions)
        && cfg!(any(target_os = "macos", target_os = "windows"))
        && option_env!("POE2HOLDER_UPDATER_PUBLIC_KEY").is_some_and(|key| !key.is_empty())
}

async fn find_update(app: &AppHandle) -> Result<Option<Update>, String> {
    if !available() {
        return Err("Updates are unavailable in this build.".to_string());
    }
    let key = option_env!("POE2HOLDER_UPDATER_PUBLIC_KEY").unwrap_or_default();
    let endpoint = ENDPOINT.parse().expect("valid updater endpoint");
    app.updater_builder()
        .pubkey(key)
        .endpoints(vec![endpoint])
        .map_err(|error| error.to_string())?
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?
        .check()
        .await
        .map_err(|error| format!("Could not check for updates: {error}"))
}

pub async fn check(app: AppHandle) -> Result<Option<String>, String> {
    let _guard = UpdateGuard::acquire()?;
    Ok(find_update(&app).await?.map(|update| update.version))
}

pub async fn install(app: AppHandle, expected_version: String) -> Result<(), String> {
    let _guard = UpdateGuard::acquire()?;
    let update = find_update(&app)
        .await?
        .ok_or_else(|| "No update is currently available.".to_string())?;
    validate_version(&update.version, &expected_version)?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|error| format!("Could not install the update: {error}"))?;
    app.restart();
}

fn validate_version(actual: &str, expected: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err("The available update changed. Check again before installing.".to_string())
    }
}

pub fn spawn_automatic_check(app: AppHandle) {
    if !available() || !app.state::<Backend>().data.auto_update_enabled() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let result = async {
            let _guard = UpdateGuard::acquire()?;
            if let Some(update) = find_update(&app).await? {
                if !app.state::<Backend>().data.auto_update_enabled() {
                    return Ok(());
                }
                poe2holder_app::logger::log(&format!("Installing update {}", update.version));
                update
                    .download_and_install(|_, _| {}, || {})
                    .await
                    .map_err(|error| error.to_string())?;
                app.restart();
            }
            Ok::<(), String>(())
        }
        .await;
        if let Err(error) = result {
            poe2holder_app::logger::log(&format!("Update check or installation failed: {error}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_guard_releases_after_use() {
        let guard = UpdateGuard::acquire().unwrap();
        assert!(UpdateGuard::acquire().is_err());
        drop(guard);
        assert!(UpdateGuard::acquire().is_ok());
    }

    #[test]
    fn install_requires_the_version_the_user_selected() {
        assert!(validate_version("1.0.1", "1.0.1").is_ok());
        assert!(validate_version("1.0.2", "1.0.1").is_err());
    }
}
