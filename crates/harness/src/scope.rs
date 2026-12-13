//! Tab ownership and the observation ledger.
//!
//! `TabLease` answers "which page target do we own?" and `ObservationLedger`
//! answers "which state, projection, and delivery view do we hold for it?".
//! `BrowserSession` composes them instead of resetting nine fields by hand.

use adapter_api::BrowserAdapter;
use adapter_cdp::cdp::TARGET_URL_ENV;
use state_core::api::{ReadBinding, ReadContext, ReadRegistry};
use state_core::coverage::{Coverage, Freshness, ScopeId, ScopeStatus};
use state_core::ids::{ObservationId, TargetId};
use state_core::projection::{Projection, SemanticProjector};
use state_core::state::CanonicalState;

use crate::session::{ObservedState, SessionError, select_page_target};

/// The page target this session owns.
#[derive(Clone, Copy, Debug, Default)]
pub struct TabLease {
    target: Option<TargetId>,
}

impl TabLease {
    /// No target is bound yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { target: None }
    }

    /// Current owned target.
    #[must_use]
    pub const fn current(&self) -> Option<TargetId> {
        self.target
    }

    /// Binds a target. Returns whether the target changed.
    pub fn bind(&mut self, target: Option<TargetId>) -> bool {
        let changed = self.target != target;
        self.target = target;
        changed
    }

    /// Returns the owned target, selecting or opening one when unbound.
    ///
    /// Selection is explicit when `BROWSER_STATE_TARGET_URL` is set. A launched
    /// browser reuses its first page; an attached browser opens its own tab.
    pub fn page_target(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
    ) -> Result<TargetId, SessionError> {
        if let Some(target) = self.target {
            return Ok(target);
        }
        let selector = match std::env::var(TARGET_URL_ENV) {
            Ok(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
            Ok(_) | Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err(SessionError::TargetSelection(format!(
                    "{TARGET_URL_ENV} is not valid UTF-8"
                )));
            }
        };
        let target = match selector.as_deref() {
            Some(selector) => {
                let targets = adapter.targets()?;
                select_page_target(&targets, Some(selector))?
            }
            None if adapter.owns_browser() => {
                let targets = adapter.targets()?;
                select_page_target(&targets, None)?
            }
            None => adapter.open_target("about:blank")?,
        };
        self.bind(Some(target));
        Ok(target)
    }
}

pub(crate) struct ObservationRecord {
    pub checkpoint_required: bool,
    pub state: CanonicalState,
    pub projection: Projection,
    pub context: ReadContext,
    binding: ReadBinding,
    pub handle: ObservedState,
}

impl ObservationRecord {
    fn new(observed: state_engine::session::Observed, observation_id: ObservationId) -> Self {
        let state = observed.state;
        let projection = SemanticProjector::flat(&state);
        let scope = capture_scope(&state);
        let status = state.scopes().get(&scope);
        let context = ReadContext {
            state_id: projection.state_id,
            observation_id,
            scope: scope.clone(),
            coverage: status.map_or(Coverage::Unobserved, ScopeStatus::coverage),
            freshness: status.map_or(Freshness::Unknown, ScopeStatus::freshness),
            projection: projection.algorithm.clone(),
        };
        let binding = ReadBinding {
            state_id: projection.state_id,
            scope,
            projection: projection.algorithm.clone(),
            query: "none".to_owned(),
            order: "page".to_owned(),
        };
        let (url, title) = state.documents().first().map_or_else(
            || (String::new(), String::new()),
            |document| (document.url().to_owned(), document.title().to_owned()),
        );
        let handle = ObservedState {
            state_id: projection.state_id.get(),
            observation_id: observation_id.get(),
            url,
            title,
            issues: state
                .issues()
                .iter()
                .map(|issue| format!("{:?}: {}", issue.kind, issue.reason))
                .collect(),
            dirty_scopes: observed
                .outcome
                .dirty_scopes
                .iter()
                .map(ToString::to_string)
                .collect(),
            navigation_error: None,
        };
        Self {
            checkpoint_required: observed.checkpoint_required,
            state,
            projection,
            context,
            binding,
            handle,
        }
    }
}

fn capture_scope(state: &CanonicalState) -> ScopeId {
    let page = ScopeId::from("page");
    if state.scopes().contains_key(&page) {
        return page;
    }
    state.scopes().keys().next().cloned().unwrap_or(page)
}

/// One page's observation, projection, and delivery view.
pub struct ObservationLedger {
    current: Option<ObservationRecord>,
    capture_pending: bool,
    next_observation: u64,
    registry: ReadRegistry,
}

impl ObservationLedger {
    /// An empty ledger with a fresh read registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            current: None,
            capture_pending: false,
            next_observation: 1,
            registry: ReadRegistry::new(64),
        }
    }

    /// Drops the page-scoped view. Observation ids stay monotonic across tabs.
    pub fn reset(&mut self) {
        self.current = None;
        self.capture_pending = false;
        self.registry.expire_all();
    }

    /// Allocates the next observation id.
    fn begin_observation(&mut self) -> ObservationId {
        let id = ObservationId::new(self.next_observation);
        self.next_observation = self.next_observation.saturating_add(1);
        id
    }

    // Keep the original pin available to the retry journal on failure, but
    // don't advertise its actions as recovery context until a capture commits.
    pub(crate) fn start_capture(&mut self) {
        self.capture_pending = true;
    }

    pub(crate) fn capture_pending(&self) -> bool {
        self.capture_pending
    }

    pub(crate) fn commit(
        &mut self,
        observed: state_engine::session::Observed,
    ) -> Option<ObservationRecord> {
        let record = ObservationRecord::new(observed, self.begin_observation());
        self.capture_pending = false;
        self.current.replace(record)
    }

    pub(crate) fn current(&self) -> Option<&ObservationRecord> {
        self.current.as_ref()
    }

    /// Current canonical state.
    #[must_use]
    pub fn state(&self) -> Option<&CanonicalState> {
        self.current().map(|record| &record.state)
    }

    /// Current projection.
    #[must_use]
    pub fn projection(&self) -> Option<&Projection> {
        self.current().map(|record| &record.projection)
    }

    /// Current delivery context.
    #[must_use]
    pub fn context(&self) -> Option<&ReadContext> {
        self.current().map(|record| &record.context)
    }

    /// Current read binding.
    #[must_use]
    pub fn binding(&self) -> Option<&ReadBinding> {
        self.current().map(|record| &record.binding)
    }

    /// Dirty scopes from the last observation.
    #[must_use]
    pub fn dirty(&self) -> &[String] {
        self.current()
            .map_or(&[], |record| &record.handle.dirty_scopes)
    }

    /// Borrows the projection, context, binding, and registry together.
    ///
    /// The split is field-level, so a formatter can read the view and use the
    /// registry in one call without cloning the projection.
    pub fn parts_mut(
        &mut self,
    ) -> Option<(&Projection, &ReadContext, &ReadBinding, &mut ReadRegistry)> {
        let record = self.current.as_ref()?;
        Some((
            &record.projection,
            &record.context,
            &record.binding,
            &mut self.registry,
        ))
    }
}

impl Default for ObservationLedger {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_reports_changes() {
        let mut lease = TabLease::new();
        assert_eq!(lease.current(), None);
        assert!(lease.bind(Some(TargetId::new(4))));
        assert_eq!(lease.current(), Some(TargetId::new(4)));
        assert!(!lease.bind(Some(TargetId::new(4))));
        assert!(lease.bind(None));
    }

    #[test]
    fn observation_ids_stay_monotonic_across_resets() {
        let mut ledger = ObservationLedger::new();
        assert_eq!(ledger.begin_observation().get(), 1);
        assert_eq!(ledger.begin_observation().get(), 2);
        ledger.reset();
        assert_eq!(ledger.begin_observation().get(), 3);
        assert!(ledger.state().is_none());
        assert!(ledger.projection().is_none());
        assert!(ledger.context().is_none());
        assert!(ledger.binding().is_none());
        assert_eq!(ledger.dirty(), &[] as &[String]);
    }
}
