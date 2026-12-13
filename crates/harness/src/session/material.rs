//! Private recording evidence derived from the same ledger as native calls.
use super::{ActionId, BrowserSession, ObservationRecord, Value};
use serde_json::json;
use state_core::coverage::{Coverage, DataKind, Freshness};
use state_core::projection::{ProjectionActionKind, live_control_value};

impl BrowserSession {
    fn complete_record(&self) -> Option<&ObservationRecord> {
        let record = self.ledger.current()?;
        (record.context.coverage == Coverage::CompleteInScope
            && matches!(record.context.freshness, Freshness::Observed { .. })
            && record.handle.navigation_error.is_none()
            && record.handle.dirty_scopes.is_empty()
            && record.state.documents().len() == 1)
            .then_some(record)
    }

    pub(crate) fn source_value(&self, id: u32) -> Result<String, String> {
        let record = self
            .complete_record()
            .ok_or("source observation incomplete")?;
        record
            .projection
            .action(ActionId::new(id))
            .and_then(|action| record.state.node(action.node_ref))
            .filter(|node| {
                !node.attributes.get("type").is_some_and(|ty| {
                    ["password", "file", "hidden"]
                        .iter()
                        .any(|deny| ty.eq_ignore_ascii_case(deny))
                })
            })
            .and_then(live_control_value)
            .map(|(value, _)| value.to_owned())
            .ok_or_else(|| "source has no observed control value".into())
    }

    pub(crate) fn trace_material(&self, stored: bool) -> Option<Value> {
        let record = self.ledger.current()?;
        if stored {
            return Some(json!({
                "reuse":true, "tab":self.lease.current()?.get(),
                "state":record.handle.state_id, "observation":record.handle.observation_id,
            }));
        }
        let unavailable = |reason: &str| Some(json!({"blocked":reason}));
        if record.handle.navigation_error.is_some() {
            return unavailable("navigation_failed");
        }
        if record.state.documents().len() != 1 {
            return unavailable("multiple_documents");
        }
        if !matches!(record.context.freshness, Freshness::Observed { .. })
            || !record.handle.dirty_scopes.is_empty()
        {
            return unavailable("observation_not_fresh");
        }
        let scope = record.state.scopes().get(&record.context.scope)?;
        let dom_only = record.context.coverage != Coverage::CompleteInScope;
        if dom_only
            && !(record.context.coverage == Coverage::Partial
                && [DataKind::Dom, DataKind::Layout]
                    .iter()
                    .all(|kind| scope.kind(*kind).is_some_and(|s| s.coverage.is_complete()))
                && !record.state.issues().is_empty()
                && record
                    .state
                    .issues()
                    .iter()
                    .all(|i| i.kind == state_core::capture::CaptureIssueKind::DuplicateAxNode))
        {
            return unavailable("incomplete_inventory");
        }
        let projection = &record.projection;
        // Private inventory, independent of the model's delivery budget.
        // Reject overflow as a whole; a clipped prefix cannot prove uniqueness.
        if projection.actions.len() > 4096 {
            return unavailable("inventory_limit");
        }
        let mut actions = Vec::new();
        for action in &projection.actions {
            let entity = projection.entity(action.entity)?;
            let region = projection.region(entity.region)?;
            let node = record.state.node(action.node_ref)?;
            let facts = ["checked", "expanded", "selected"]
                .map(|key| entity.facts.get(key).map(|f| &f.value));
            let dom_fill = action.kind == ProjectionActionKind::Fill
                && matches!(node.node_name.as_str(), "INPUT" | "TEXTAREA")
                && !node.attributes.contains_key("role")
                && !node.attributes.contains_key("aria-expanded")
                && !node.attributes.contains_key("aria-selected")
                && !node.attributes.contains_key("aria-checked");
            actions.push(json!({
                "id":action.id.get(), "entity":entity.id.get(), "name":action.name,
                "role":action.role, "kind":action.kind, "heading":action.heading,
                "label":entity.label, "region":[region.kind, region.name],
                "tag":node.node_name, "type":node.attributes.get("type"),
                "href":node.attributes.get("href"), "before":facts,"dom_fill":dom_fill,
            }));
        }
        Some(json!({
            "state":record.handle.state_id, "observation":record.handle.observation_id,
            "tab":self.lease.current()?.get(),"dom_only":dom_only,
            "epoch":record.state.documents().first()?.document_epoch().get(),
            "url":record.handle.url, "title":record.handle.title, "actions":actions,
        }))
    }
}
