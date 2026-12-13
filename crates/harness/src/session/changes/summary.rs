//! A projection change is not a DOM mutation or an applicable patch.
use super::{NodeRef, ObservationRecord};
use serde::Serialize;
use state_core::coverage::{Coverage, Freshness};
use state_core::projection::{Entity, FactValue, Provenance};
use std::collections::BTreeMap;

const LIMIT: usize = 8;

/// Entity witnesses scoped to the enclosing delta's observation IDs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangeSummary {
    before: Endpoint,
    after: Endpoint,
    items: Vec<Change>,
    omitted: usize,
    unresolved_owners: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Endpoint {
    coverage: Coverage,
    freshness: Freshness,
}

impl From<&ObservationRecord> for Endpoint {
    fn from(record: &ObservationRecord) -> Self {
        Self {
            coverage: record.context.coverage,
            freshness: record.context.freshness,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Change {
    Added {
        after: u32,
    },
    Removed {
        before: u32,
    },
    Moved {
        before: u32,
        after: u32,
    },
    Updated {
        before: u32,
        after: u32,
        field: String,
        from: &'static str,
        to: &'static str,
    },
}

fn source(p: &Provenance) -> &'static str {
    match p {
        Provenance::Attribute(_) => "attribute",
        Provenance::Accessibility { .. } => "accessibility",
        Provenance::Text => "text",
        Provenance::Rule(_) => "rule",
    }
}

fn parent(record: &ObservationRecord, id: NodeRef) -> Option<NodeRef> {
    let doc = record.state.document(id.target(), id.frame())?;
    let index = doc.index_of(id)?;
    Some(doc.node(doc.parents()[index as usize]?)?.node_ref)
}

impl ChangeSummary {
    fn push(&mut self, change: impl FnOnce() -> Change) {
        if self.items.len() < LIMIT {
            self.items.push(change());
        } else {
            self.omitted += 1;
        }
    }

    pub(in crate::session) fn compare(old: &ObservationRecord, new: &ObservationRecord) -> Self {
        let mut result = Self {
            before: old.into(),
            after: new.into(),
            items: Vec::new(),
            omitted: 0,
            unresolved_owners: 0,
        };
        let mut previous: BTreeMap<_, _> = old
            .projection
            .entities
            .iter()
            .map(|e| (e.node_ref, e))
            .collect();
        let complete = result.before.coverage.is_complete() && result.after.coverage.is_complete();
        for b in &new.projection.entities {
            let after = b.id.get();
            let Some(a) = previous.remove(&b.node_ref) else {
                if complete {
                    result.push(|| Change::Added { after });
                } else {
                    result.unresolved_owners += 1;
                }
                continue;
            };
            if a.role != b.role {
                result.unresolved_owners += 1;
                continue;
            }
            if let Some((x, y)) = parent(old, a.node_ref).zip(parent(new, b.node_ref))
                && x != y
            {
                result.push(|| Change::Moved {
                    before: a.id.get(),
                    after,
                });
            }
            result.properties(a, b);
        }
        for a in previous.into_values() {
            if complete {
                result.push(|| Change::Removed { before: a.id.get() });
            } else {
                result.unresolved_owners += 1;
            }
        }
        result
    }

    fn properties(&mut self, a: &Entity, b: &Entity) {
        for (field, new) in &b.facts {
            let Some(old) = a.facts.get(field) else {
                continue;
            };
            if field == "value" && (a.current_value().is_none() || b.current_value().is_none()) {
                continue;
            }
            let changed = match (&old.value, &new.value) {
                (FactValue::Bool(x), FactValue::Bool(y)) => x != y,
                (FactValue::Text(x), FactValue::Text(y)) => x != y,
                (FactValue::Number(x), FactValue::Number(y)) => x != y,
                _ => false,
            };
            if changed {
                self.push(|| Change::Updated {
                    before: a.id.get(),
                    after: b.id.get(),
                    field: field.clone(),
                    from: source(&old.provenance),
                    to: source(&new.provenance),
                });
            }
        }
    }
}
