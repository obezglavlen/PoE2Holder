//! Resolves the per-user application support directory.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use directories::BaseDirs;

/// `<app_support>/Poe2Holder`:
/// `~/Library/Application Support/Poe2Holder` on macOS,
/// `%APPDATA%\Poe2Holder` on Windows.
pub fn app_support_dir() -> PathBuf {
    if let Some(base) = BaseDirs::new() {
        return base.data_dir().join("Poe2Holder");
    }
    // shortcut: no home directory discoverable (e.g. env-stripped daemon); writes land next to cwd.
    PathBuf::from("Poe2Holder")
}

/// Write temp file in the same directory, fsync, then rename over the target.
pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing parent directory"))?;
    fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("data.json");
    let temp_path = dir.join(format!(".{file_name}.tmp-{}", Uuid::new_v4()));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&temp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    Ok(())
}
