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
//! - [`capture`] — transport-neutral capture records consumed by the builder.
//! - [`delivery`] — one fact-delivery policy for every observation surface.
//! - [`state`] — immutable canonical state and AX forest.
//! - [`builder`] — version assignment, epoch checks, and capture races.
//! - [`identity`] — conservative node/action continuity.

pub mod api;
pub mod bounded;
pub mod builder;
pub mod capture;
pub mod content;
pub mod coverage;
pub mod delivery;
pub mod expectation;
pub mod identity;
pub mod ids;
pub mod index;
pub mod logic;
pub mod observation;
pub mod option_scope;
pub mod patch;
pub mod projection;
pub mod query;
pub mod search;
pub mod state;
pub mod tree;
