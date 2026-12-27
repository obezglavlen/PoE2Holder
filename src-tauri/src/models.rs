//! Wire DTOs for the Tauri IPC surface live in `poe2holder-api` (single source of truth,
//! shared with `crates/ui`). This module re-exports them for the shell; the `app`/`core`
//! conversions live in [`crate::convert`].

pub use poe2holder_api::*;
