// Where: crates/ic_hybrid_sqlite/src/sqlite_runtime.rs
// What: Runtime SQLite wrapper for wasm canisters and host-side tests.
// Why: Keep `ic-rusqlite` and host `rusqlite` switching inside the runtime crate.
use std::path::{Path, PathBuf};

#[cfg(target_arch = "wasm32")]
pub use ic_rusqlite::rusqlite;
#[cfg(target_arch = "wasm32")]
pub use ic_rusqlite::{Connection, close_connection, with_connection};

#[cfg(not(target_arch = "wasm32"))]
use std::{cell::RefCell, cell::RefMut};

#[cfg(not(target_arch = "wasm32"))]
pub use rusqlite::{self, Connection};

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static CONNECTION: RefCell<Option<Connection>> = const { RefCell::new(None) };
}

#[cfg(not(target_arch = "wasm32"))]
pub fn close_connection() {
    CONNECTION.with(|conn| {
        conn.borrow_mut().take();
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub fn with_connection<F, R>(path: &Path, f: F) -> R
where
    F: FnOnce(RefMut<'_, Connection>) -> R,
{
    CONNECTION.with(|conn| {
        let conn_mut = conn.borrow_mut();
        let conn_mut = RefMut::filter_map(conn_mut, |maybe_conn| {
            if maybe_conn.is_none() {
                *maybe_conn =
                    Some(Connection::open(path).expect("host sqlite connection must open"));
            }
            maybe_conn.as_mut()
        })
        .expect("connection must exist");
        f(conn_mut)
    })
}

#[cfg(target_arch = "wasm32")]
pub fn prepare_database() {
    with_connection(|_| ());
    close_connection();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn prepare_database() {}

pub fn default_database_path() -> PathBuf {
    #[cfg(target_arch = "wasm32")]
    {
        PathBuf::from("./DB/main.db")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::temp_dir().join("ic-hybrid-sqlite-runtime.sqlite3")
    }
}

pub fn open_database_connection(path: &Path) -> rusqlite::Result<Connection> {
    prepare_database();
    Connection::open(path)
}
