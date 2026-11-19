//! p-lace: resources and who holds them. This crate so far is the core of SPEC section 3: the records, the operations
//! and who may do them, the events, behind a [`store::Store`]. No surface, no persistence yet.

pub mod error;
pub mod import;
pub mod model;
pub mod ops;
pub mod store;
pub mod validate;

pub use error::{Code, Error, Refusal, Result};
pub use ops::{Core, Policy};
pub use store::{MemStore, Store, Tx};
