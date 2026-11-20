//! The suites of the core, the import and the host's read model against the in-memory store.
//! The same files run against SQLite in `store_sqlite.rs`.

use p_lace::MemStore;

type TestStore = MemStore;

fn new_store() -> TestStore {
    MemStore::new()
}

mod core {
    include!("suites/core.rs");
}
mod import {
    include!("suites/import.rs");
}
mod host {
    include!("suites/host.rs");
}
mod tokens {
    include!("suites/tokens.rs");
}
