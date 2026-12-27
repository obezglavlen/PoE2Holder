//! Build helper run by `tauri.conf.json` `beforeBuildCommand` (same command on macOS and Windows):
//! builds the Dioxus web frontend with `dx` and copies it into `crates/ui/dist`,
//! which is what Tauri bundles as `frontendDist`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives directly under the workspace root")
        .to_path_buf();

    let status = Command::new("dx")
        .args(["build", "--release", "--platform", "web"])
        .current_dir(root.join("crates/ui"))
        .status()
        .expect("failed to run `dx`; install it with `cargo install dioxus-cli --locked`");
    assert!(status.success(), "dx build failed");

    // `dx build` writes to target/dx/<package>/release/web/public; Tauri serves crates/ui/dist.
    let built = root.join("target/dx/poe2holder-ui/release/web/public");
    let dist = root.join("crates/ui/dist");
    if dist.exists() {
        fs::remove_dir_all(&dist).expect("failed to clear crates/ui/dist");
    }
    copy_dir(&built, &dist).expect("failed to copy frontend build into crates/ui/dist");
}
