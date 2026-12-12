//! Minimal browse-like tool bridge over browser-state.
//!
//! The bridge owns one browser adapter, one capture session, and one executor.
//! It exposes the canonical state and the executor through MCP tools. It does
//! not expose raw CDP commands or site selectors.

pub mod compat;
pub mod mcp;
pub mod scope;
pub mod session;
pub mod snapshot;
pub mod surface;
pub mod tools;

pub use mcp::ToolServer;
pub use session::{
    ActRequest, ActResult, BrowserSession, EntityView, ObservedState, SessionError, SnapshotView,
};
pub use state_engine::action::ActionOperation;
pub use surface::{ExpandView, ObserveView, RegionSummary};
