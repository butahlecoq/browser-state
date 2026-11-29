//! Core contracts for the browser-state engine.
//!
//! `state-core` is transport-agnostic. It knows nothing about WebSocket,
//! `chrome.debugger`, MCP, or a particular CLI. A browser adapter feeds
//! observations in; the core turns them into immutable canonical states,
//! answers read-only queries, and validates actions before dispatch.
//!
//! The types in this crate implement the contracts from
//! `docs/spec-v0.1.ru.md`:
//!
//! - [`ids`] — opaque identity and generation types.
//! - [`coverage`] — coverage, freshness, consistency, and unknown counts.
//! - [`logic`] — three-valued predicate logic.
//! - [`tree`] — the topology seam shared by the Flat and BP backends.

pub mod coverage;
pub mod ids;
pub mod logic;
pub mod tree;
