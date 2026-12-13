//! Private recording evidence derived from the same ledger as native calls.
use super::{ActionId, BrowserSession, ObservationRecord, Value};
use serde_json::json;
use state_core::coverage::{Coverage, Freshness};
use state_core::projection::live_control_value;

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

    pub(crate) fn trace_material(&self) -> Option<Value> {
        let record = self.complete_record()?;
        let projection = &record.projection;
        if projection.actions.len() > 300 {
            return None;
        }
        let mut actions = Vec::new();
        for action in &projection.actions {
            let entity = projection.entity(action.entity)?;
            let region = projection.region(entity.region)?;
            let node = record.state.node(action.node_ref)?;
            let facts = ["checked", "expanded", "selected"]
                .map(|key| entity.facts.get(key).map(|f| &f.value));
            actions.push(json!({
                "id":action.id.get(), "entity":entity.id.get(), "name":action.name,
                "role":action.role, "kind":action.kind, "heading":action.heading,
                "label":entity.label, "region":[region.kind, region.name],
                "tag":node.node_name, "type":node.attributes.get("type"),
                "href":node.attributes.get("href"), "before":facts,
            }));
        }
        Some(json!({
            "state":record.handle.state_id, "observation":record.handle.observation_id,
            "epoch":record.state.documents().first()?.document_epoch().get(),
            "url":record.handle.url, "title":record.handle.title, "actions":actions,
        }))
    }
}
