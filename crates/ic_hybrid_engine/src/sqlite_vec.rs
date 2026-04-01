// Where: crates/ic_hybrid_engine/src/sqlite_vec.rs
// What: Process-wide sqlite-vec registration for every new rusqlite connection.
// Why: vec0 virtual tables only exist after the extension entrypoint is auto-registered.
use std::sync::OnceLock;

use rusqlite::ffi::{SQLITE_OK, sqlite3, sqlite3_api_routines, sqlite3_auto_extension};

use crate::types::{HybridError, Result};

type ExtensionEntryPoint = unsafe extern "C" fn(
    *mut sqlite3,
    *mut *mut std::os::raw::c_char,
    *const sqlite3_api_routines,
) -> std::os::raw::c_int;

static REGISTRATION: OnceLock<std::result::Result<(), String>> = OnceLock::new();

pub(crate) fn register_auto_extension() -> Result<()> {
    let registration = REGISTRATION.get_or_init(|| unsafe {
        let entrypoint: ExtensionEntryPoint =
            std::mem::transmute(sqlite_vec::sqlite3_vec_init as *const ());
        let rc = sqlite3_auto_extension(Some(entrypoint));
        if rc == SQLITE_OK {
            Ok(())
        } else {
            Err(format!("sqlite3_auto_extension failed with code {rc}"))
        }
    });

    registration
        .as_ref()
        .map(|_| ())
        .map_err(|reason| HybridError::SqliteVec {
            reason: reason.clone(),
        })
}
