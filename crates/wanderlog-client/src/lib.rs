//! Unofficial REST/ShareDB client. Callers supply sessions; no CLI or credential persistence.
//! The code license supplies no service access or trademark authorization.
//!
//! ```
//! use wanderlog_client::{edit,trip};
//! let doc = serde_json::json!({"itinerary":{"sections":[]}});
//! assert!(trip::sections(&doc).is_empty());
//! assert!(edit::check_batch(&[]).is_err());
//! ```
#[cfg(not(target_family = "wasm"))]
pub mod clock;
pub mod dates;
pub mod edit;
pub mod errors;
pub mod json0;
pub mod rate;
pub mod render;
#[cfg(not(target_family = "wasm"))]
pub mod rest;
pub mod search;
pub mod session;
#[cfg(not(target_family = "wasm"))]
pub mod sharedb;
pub mod trip;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub mod wasm;

/// User-Agent of every request this crate sends.
pub const USER_AGENT: &str = concat!("wanderlog-client/", env!("CARGO_PKG_VERSION"));
