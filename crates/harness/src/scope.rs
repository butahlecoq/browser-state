//! Tab ownership and the observation ledger.
//!
//! `TabLease` answers "which page target do we own?" and `ObservationLedger`
//! answers "which state, projection, and delivery view do we hold for it?".
//! `BrowserSession` composes them instead of resetting nine fields by hand.

use adapter_api::BrowserAdapter;
use adapter_cdp::cdp::TARGET_URL_ENV;
use state_core::api::{ReadBinding, ReadContext, ReadRegistry};
use state_core::ids::{ObservationId, TargetId};
use state_core::projection::Projection;
use state_core::state::CanonicalState;

use crate::session::{SessionError, select_page_target};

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

/// One page's observation, projection, and delivery view.
pub struct ObservationLedger {
    state: Option<CanonicalState>,
    projection: Option<Projection>,
    next_observation: u64,
    context: Option<ReadContext>,
    binding: Option<ReadBinding>,
    dirty: Vec<String>,
    registry: ReadRegistry,
}

impl ObservationLedger {
    /// An empty ledger with a fresh read registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: None,
            projection: None,
            next_observation: 1,
            context: None,
            binding: None,
            dirty: Vec::new(),
            registry: ReadRegistry::new(64),
        }
    }

    /// Drops the page-scoped view. Observation ids stay monotonic across tabs.
    pub fn reset(&mut self) {
        self.state = None;
        self.projection = None;
        self.context = None;
        self.binding = None;
        self.dirty.clear();
        self.registry = ReadRegistry::new(64);
    }

    /// Allocates the next observation id.
    pub fn begin_observation(&mut self) -> ObservationId {
        let id = ObservationId::new(self.next_observation);
        self.next_observation = self.next_observation.saturating_add(1);
        id
    }

    /// Stores one observed page and its delivery view.
    pub fn record(
        &mut self,
        state: CanonicalState,
        projection: Projection,
        context: ReadContext,
        binding: ReadBinding,
        dirty: Vec<String>,
    ) {
        self.state = Some(state);
        self.projection = Some(projection);
        self.context = Some(context);
        self.binding = Some(binding);
        self.dirty = dirty;
    }

    /// Current canonical state.
    #[must_use]
    pub fn state(&self) -> Option<&CanonicalState> {
        self.state.as_ref()
    }

    /// Current projection.
    #[must_use]
    pub fn projection(&self) -> Option<&Projection> {
        self.projection.as_ref()
    }

    /// Current delivery context.
    #[must_use]
    pub fn context(&self) -> Option<&ReadContext> {
        self.context.as_ref()
    }

    /// Current read binding.
    #[must_use]
    pub fn binding(&self) -> Option<&ReadBinding> {
        self.binding.as_ref()
    }

    /// Dirty scopes from the last observation.
    #[must_use]
    pub fn dirty(&self) -> &[String] {
        &self.dirty
    }

    /// Borrows the projection, context, binding, and registry together.
    ///
    /// The split is field-level, so a formatter can read the view and use the
    /// registry in one call without cloning the projection.
    pub fn parts_mut(
        &mut self,
    ) -> Option<(&Projection, &ReadContext, &ReadBinding, &mut ReadRegistry)> {
        let Self {
            projection,
            context,
            binding,
            registry,
            ..
        } = self;
        Some((
            projection.as_ref()?,
            context.as_ref()?,
            binding.as_ref()?,
            registry,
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
