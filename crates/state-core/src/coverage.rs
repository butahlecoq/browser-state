//! Coverage, freshness, consistency, and counts.
//!
//! No status in this module means "the whole browser was observed
//! atomically". Coverage is always relative to a scope and a set of fields.

use core::fmt;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A named observation scope, such as a document, region, or field set.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ScopeId(String);

impl ScopeId {
    /// Creates a scope identifier.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The scope name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ScopeId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for ScopeId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for ScopeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for ScopeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScopeId({:?})", self.0)
    }
}

/// Monotonic milliseconds since the engine started.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct Timestamp(u64);

impl Timestamp {
    /// Creates a timestamp from monotonic milliseconds.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// Returns monotonic milliseconds.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }
}

/// How much of a declared scope and field set was captured.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Coverage {
    /// The scope has not been observed.
    Unobserved,
    /// Some fields in the scope were captured, but not all declared fields.
    Partial,
    /// Every declared field in the captured scope was captured.
    ///
    /// This is not completeness of the application, the server state, or an
    /// entire virtualized list.
    CompleteInScope,
    /// The adapter cannot observe this kind of data at all.
    Unsupported,
}

impl Coverage {
    /// Whether the declared field set was fully captured.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::CompleteInScope)
    }
}

/// Whether the current value is believed to match the browser.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Freshness {
    /// The scope was observed and is not known to be stale.
    Observed {
        /// When the scope was last checked.
        checked_at: Timestamp,
    },
    /// A change was signalled and the scope awaits re-capture.
    Dirty {
        /// When the invalidation was recorded.
        checked_at: Timestamp,
    },
    /// The engine cannot say whether the value is current.
    Unknown,
}

impl Freshness {
    /// Whether the value was observed and is not dirty.
    #[must_use]
    pub const fn is_observed(self) -> bool {
        matches!(self, Self::Observed { .. })
    }

    /// When the scope was last checked, if known.
    #[must_use]
    pub const fn last_checked(self) -> Option<Timestamp> {
        match self {
            Self::Observed { checked_at } | Self::Dirty { checked_at } => Some(checked_at),
            Self::Unknown => None,
        }
    }
}

/// The strongest consistency guarantee promised for a captured scope.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Consistency {
    /// Parts may come from different moments; races are reported as dirty.
    BestEffort,
    /// Values were cross-checked against drift within the declared tolerance.
    DriftChecked,
}

/// The kind of a count.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum CountKind {
    /// The exact value is known.
    Exact,
    /// The real value is at least the reported one.
    LowerBound,
    /// The value is derived from a sample or an estimate.
    Estimated,
}

/// A count whose precision is part of the contract.
///
/// Unknown is never rendered as zero.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Count {
    /// The exact count.
    Exact(u64),
    /// A proven lower bound.
    LowerBound(u64),
    /// An estimate, not a lower bound.
    Estimated(u64),
    /// The count was not observed.
    Unknown,
}

impl Count {
    /// The numeric value, or `None` when unknown.
    #[must_use]
    pub const fn value(self) -> Option<u64> {
        match self {
            Self::Exact(value) | Self::LowerBound(value) | Self::Estimated(value) => Some(value),
            Self::Unknown => None,
        }
    }

    /// The reported precision, or `None` when unknown.
    #[must_use]
    pub const fn kind(self) -> Option<CountKind> {
        match self {
            Self::Exact(_) => Some(CountKind::Exact),
            Self::LowerBound(_) => Some(CountKind::LowerBound),
            Self::Estimated(_) => Some(CountKind::Estimated),
            Self::Unknown => None,
        }
    }
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact(value) => write!(f, "{value}"),
            Self::LowerBound(value) => write!(f, "at least {value}"),
            Self::Estimated(value) => write!(f, "~{value}"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Which observation path produced a value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Source {
    /// `DOMSnapshot.captureSnapshot`.
    DomSnapshot,
    /// The accessibility tree.
    Accessibility,
    /// Layout or geometry queries.
    Layout,
    /// A deterministic rule over other facts.
    Derived,
    /// Data supplied by the client, not observed from the browser.
    Client,
}

/// A kind of data observed for one scope.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataKind {
    /// The canonical DOM forest and its attributes.
    Dom,
    /// The accessibility forest and its links.
    Accessibility,
    /// Layout geometry and computed boxes.
    Layout,
    /// Facts derived deterministically from other kinds.
    Derived,
}

impl DataKind {
    /// The source that normally produces this kind.
    #[must_use]
    pub const fn source(self) -> Source {
        match self {
            Self::Dom => Source::DomSnapshot,
            Self::Accessibility => Source::Accessibility,
            Self::Layout => Source::Layout,
            Self::Derived => Source::Derived,
        }
    }
}

/// Status of one data kind inside a scope.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct DataStatus {
    /// Coverage of the declared fields for this kind.
    pub coverage: Coverage,
    /// Whether this kind is believed current.
    pub freshness: Freshness,
    /// The promised consistency guarantee.
    pub consistency: Consistency,
    /// The observation path for this kind.
    pub source: Source,
    /// Start of the interval that produced this kind.
    pub captured_from: Timestamp,
    /// End of the interval that produced this kind.
    pub captured_to: Timestamp,
}

impl DataStatus {
    /// Creates a status for one kind.
    #[must_use]
    pub const fn new(
        coverage: Coverage,
        freshness: Freshness,
        consistency: Consistency,
        source: Source,
        captured_from: Timestamp,
        captured_to: Timestamp,
    ) -> Self {
        Self {
            coverage,
            freshness,
            consistency,
            source,
            captured_from,
            captured_to,
        }
    }

    /// Whether this kind was observed and is not dirty.
    #[must_use]
    pub const fn is_fresh(self) -> bool {
        self.freshness.is_observed()
    }
}

/// Per-scope status attached to every published fact set.
///
/// Every requested data kind has its own source, interval, coverage, and
/// freshness. An unrequested kind is absent rather than reported as
/// unsupported. A known scope that a capture omitted is present with
/// `Unobserved`/`Unknown`; it never disappears from the map.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ScopeStatus {
    kinds: BTreeMap<DataKind, DataStatus>,
}

impl ScopeStatus {
    /// Creates a scope from per-kind statuses.
    #[must_use]
    pub fn new(kinds: BTreeMap<DataKind, DataStatus>) -> Self {
        Self { kinds }
    }

    /// Creates a scope with one DOM status. Used only where no richer evidence
    /// exists.
    #[must_use]
    pub fn from_dom(status: DataStatus) -> Self {
        Self {
            kinds: [(DataKind::Dom, status)].into_iter().collect(),
        }
    }

    /// Status for one kind, when that kind was requested.
    #[must_use]
    pub fn kind(&self, kind: DataKind) -> Option<&DataStatus> {
        self.kinds.get(&kind)
    }

    /// All per-kind statuses.
    #[must_use]
    pub fn kinds(&self) -> &BTreeMap<DataKind, DataStatus> {
        &self.kinds
    }

    /// Whether the scope has no kinds at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// Aggregate coverage: complete only when every requested kind is
    /// complete; unobserved or unsupported if any kind is.
    #[must_use]
    pub fn coverage(&self) -> Coverage {
        let mut result = Coverage::CompleteInScope;
        for status in self.kinds.values() {
            result = match (result, status.coverage) {
                (Coverage::Unsupported, _) | (_, Coverage::Unsupported) => Coverage::Unsupported,
                (Coverage::Unobserved, _) | (_, Coverage::Unobserved) => Coverage::Unobserved,
                (Coverage::Partial, _) | (_, Coverage::Partial) => Coverage::Partial,
                _ => Coverage::CompleteInScope,
            };
        }
        result
    }

    /// Aggregate freshness: observed only when every requested kind is
    /// observed and none is dirty.
    #[must_use]
    pub fn freshness(&self) -> Freshness {
        let mut dirty = None;
        let mut unknown = false;
        for status in self.kinds.values() {
            match status.freshness {
                Freshness::Unknown => unknown = true,
                Freshness::Dirty { checked_at } => {
                    dirty = Some(dirty.map_or(checked_at, |at: Timestamp| at.max(checked_at)));
                }
                Freshness::Observed { .. } => {}
            }
        }
        if let Some(checked_at) = dirty {
            return Freshness::Dirty { checked_at };
        }
        if unknown {
            return Freshness::Unknown;
        }
        let checked_at = self
            .kinds
            .values()
            .filter_map(|status| status.freshness.last_checked())
            .max()
            .unwrap_or_else(|| Timestamp::from_millis(0));
        Freshness::Observed { checked_at }
    }

    /// Earliest start of the captured kinds.
    #[must_use]
    pub fn captured_from(&self) -> Timestamp {
        self.kinds
            .values()
            .map(|status| status.captured_from)
            .min()
            .unwrap_or_else(|| Timestamp::from_millis(0))
    }

    /// Latest end of the captured kinds.
    #[must_use]
    pub fn captured_to(&self) -> Timestamp {
        self.kinds
            .values()
            .map(|status| status.captured_to)
            .max()
            .unwrap_or_else(|| Timestamp::from_millis(0))
    }

    /// Primary source for the scope: DOM when present, otherwise the first
    /// requested kind.
    #[must_use]
    pub fn source(&self) -> Source {
        self.kinds.get(&DataKind::Dom).map_or_else(
            || {
                self.kinds
                    .values()
                    .next()
                    .map_or(Source::Derived, |status| status.source)
            },
            |status| status.source,
        )
    }

    /// Consistency promise for the scope.
    #[must_use]
    pub fn consistency(&self) -> Consistency {
        if self
            .kinds
            .values()
            .any(|status| status.consistency == Consistency::BestEffort)
        {
            Consistency::BestEffort
        } else {
            Consistency::DriftChecked
        }
    }
}

/// Whether a node exists in the captured topology.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Presence {
    /// The node is attached to a captured document.
    Attached,
    /// The node was captured earlier but has been detached.
    Detached,
    /// Presence has not been observed.
    Unobserved,
}

/// Whether an element is rendered.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Visibility {
    /// Rendered and not hidden by CSS or the `hidden` attribute.
    Visible,
    /// Hidden by CSS or the `hidden` attribute.
    Hidden,
    /// Visibility has not been observed.
    Unknown,
}

/// Where an element sits relative to the viewport.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum ViewportPosition {
    /// Intersects the viewport.
    InViewport,
    /// Rendered but outside the viewport.
    Offscreen,
    /// Position has not been observed or is not applicable.
    Unknown,
}

/// How the accessibility tree treats a node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum AxParticipation {
    /// Present in the accessibility tree.
    Included,
    /// Present in the DOM but ignored by the accessibility tree.
    Ignored,
    /// The link exists but its AX backend id names a different DOM node.
    Mismatched,
    /// Not observed.
    Unobserved,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_count_is_not_zero() {
        assert_eq!(Count::Unknown.value(), None);
        assert_eq!(Count::Unknown.to_string(), "unknown");
        assert_eq!(Count::LowerBound(3).to_string(), "at least 3");
    }

    #[test]
    fn freshness_keeps_the_check_time() {
        let at = Timestamp::from_millis(12);
        assert_eq!(Freshness::Dirty { checked_at: at }.last_checked(), Some(at));
        assert!(Freshness::Observed { checked_at: at }.is_observed());
        assert!(!Freshness::Dirty { checked_at: at }.is_observed());
        assert_eq!(Freshness::Unknown.last_checked(), None);
    }

    #[test]
    fn only_complete_in_scope_is_complete() {
        assert!(Coverage::CompleteInScope.is_complete());
        assert!(!Coverage::Partial.is_complete());
        assert!(!Coverage::Unobserved.is_complete());
        assert!(!Coverage::Unsupported.is_complete());
    }
}
