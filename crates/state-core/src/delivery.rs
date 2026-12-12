//! One fact-delivery policy for every observation surface.
//!
//! A [`Projection`] stays lossless. This module decides which of its facts one
//! delivery carries, clips values, and records a reason for every fact it hid
//! or shortened. The compact MCP surface, `state_read`, and the H4 reduction
//! check all render [`DeliveredEntity`] instead of repeating the policy.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::coverage::Count;
use crate::projection::{Entity, EntityId, FactSet, FactValue, Projection, RegionId};

/// Facts whose `false` value is decision-relevant and is printed.
///
/// Hiding a false checkbox or option makes a known state look unknown. Pure
/// provenance booleans (`click_listener`, `detached`) stay omitted.
const EXPLICIT_FALSE_FACTS: [&str; 4] = ["checked", "selected", "expanded", "pressed"];

/// Per-field character limits for a delivered fact.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct FactLimits {
    /// Limit for the entity `label` fact; the entity's top-level label stays
    /// whole because it is an identifier.
    pub label: usize,
    /// Limit for the normalized `text` fact.
    pub text: usize,
    /// Limit for structured table `cells`.
    pub cells: usize,
    /// Limit for header-keyed table `fields`.
    pub fields: usize,
    /// Limit for a generic value such as `value` or `href`.
    pub value: usize,
    /// Limit for the joined `labels` fact.
    pub labels: usize,
}

impl Default for FactLimits {
    fn default() -> Self {
        Self {
            label: 200,
            text: 120,
            cells: 600,
            fields: 800,
            value: 200,
            labels: 80,
        }
    }
}

impl FactLimits {
    /// The limit for one fact name.
    #[must_use]
    pub fn for_name(self, name: &str) -> usize {
        match name {
            "label" => self.label,
            "text" => self.text,
            "cells" => self.cells,
            "fields" => self.fields,
            "labels" => self.labels,
            _ => self.value,
        }
    }
}

/// How one surface delivers facts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct FactPolicy {
    /// Which captured facts are eligible.
    pub set: FactSet,
    /// Keep header-keyed table `fields` even under the decision fact set.
    pub include_fields: bool,
    /// Per-field character limits.
    pub limits: FactLimits,
}

/// A fact that was not delivered, and why.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct FactOmission {
    /// Fact name.
    pub name: String,
    /// Why the fact was not delivered.
    pub reason: String,
}

/// A kept fact whose text was shortened, and why.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct FactTruncation {
    /// Fact name.
    pub name: String,
    /// Why the text was shortened.
    pub reason: String,
}

/// One entity as an observation actually delivered it.
///
/// Previews, `state_read`, and the omission ledger render this record. None of
/// them scans the raw projection facts, so the fact policy is applied once.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeliveredEntity {
    /// Entity identity.
    pub entity: EntityId,
    /// Owning region.
    pub region: RegionId,
    /// Accessible role.
    pub role: String,
    /// Entity label, when known.
    pub label: Option<String>,
    /// Kept facts keyed by stable name; text is already clipped.
    pub facts: BTreeMap<String, FactValue>,
    /// Facts hidden by the policy.
    pub omissions: Vec<FactOmission>,
    /// Kept facts whose text was clipped, with the truncation reason.
    pub truncated: Vec<FactTruncation>,
}

impl DeliveredEntity {
    /// A delivered fact's value.
    #[must_use]
    pub fn fact(&self, name: &str) -> Option<&FactValue> {
        self.facts.get(name)
    }

    /// Whether the fact was delivered, even as unknown.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.facts.contains_key(name)
    }

    /// A printable value for one delivered fact.
    #[must_use]
    pub fn display(&self, name: &str) -> Option<String> {
        self.fact(name).and_then(display_fact)
    }

    /// A delivered boolean fact.
    #[must_use]
    pub fn bool_fact(&self, name: &str) -> Option<bool> {
        match self.fact(name)? {
            FactValue::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

/// Backwards-compatible name for the delivered record.
pub type FactDelivery = DeliveredEntity;

/// Delivers one entity's facts under one policy.
///
/// A fact hidden by the selected [`FactSet`] is reported as omitted; the same
/// name absent from the projection is simply not in [`FactDelivery::facts`]
/// and has no omission, so a capture gap stays distinguishable from a delivery
/// decision. `Unknown` and an unknown count are kept as unknown, never as an
/// empty value.
#[must_use]
pub fn deliver_entity(
    projection: &Projection,
    entity: &Entity,
    policy: FactPolicy,
) -> DeliveredEntity {
    let mut delivery = DeliveredEntity {
        entity: entity.id,
        region: entity.region,
        role: entity.role.clone(),
        label: entity.label.clone(),
        facts: BTreeMap::new(),
        omissions: Vec::new(),
        truncated: Vec::new(),
    };
    let prefix = format!("entity:{}:", entity.id.get());
    for (key, reason) in &projection.fact_omissions {
        if let Some(name) = key.strip_prefix(&prefix) {
            delivery.omissions.push(FactOmission {
                name: name.to_owned(),
                reason: reason.clone(),
            });
        }
    }

    let has_label = entity.has_label();

    for (name, fact) in &entity.facts {
        if delivery
            .omissions
            .iter()
            .any(|omission| omission.name == *name)
        {
            continue;
        }
        let keep_fields = policy.include_fields && name == "fields";
        if !policy.set.keeps_entity_fact(name, has_label) && !keep_fields {
            delivery.omissions.push(FactOmission {
                name: name.clone(),
                reason: "omitted by the selected fact set".to_owned(),
            });
            continue;
        }
        if matches!(&fact.value, FactValue::Bool(false))
            && !EXPLICIT_FALSE_FACTS.contains(&name.as_str())
        {
            delivery.omissions.push(FactOmission {
                name: name.clone(),
                reason: "false value is not printed".to_owned(),
            });
            continue;
        }
        if name == "prices"
            && entity
                .facts
                .get("price")
                .and_then(|price| match &price.value {
                    FactValue::Text(price) => Some(price.trim()),
                    _ => None,
                })
                == match &fact.value {
                    FactValue::Text(prices) => Some(prices.trim()),
                    _ => None,
                }
        {
            delivery.omissions.push(FactOmission {
                name: name.clone(),
                reason: "duplicates the price fact".to_owned(),
            });
            continue;
        }
        let value = match &fact.value {
            FactValue::Text(text) if text.trim().is_empty() => {
                delivery.omissions.push(FactOmission {
                    name: name.clone(),
                    reason: "empty text is not a value".to_owned(),
                });
                continue;
            }
            FactValue::Text(text) => {
                let limit = policy.limits.for_name(name);
                if text.chars().count() > limit {
                    let clipped = text.chars().take(limit).collect::<String>();
                    delivery.truncated.push(FactTruncation {
                        name: name.clone(),
                        reason: format!("{name} clipped to {limit} characters"),
                    });
                    FactValue::Text(clipped)
                } else {
                    FactValue::Text(text.clone())
                }
            }
            other => other.clone(),
        };
        delivery.facts.insert(name.clone(), value);
    }
    delivery
}

/// Compatibility wrapper for [`deliver_entity`].
#[must_use]
pub fn deliver_entity_facts(
    projection: &Projection,
    entity: &Entity,
    policy: FactPolicy,
) -> DeliveredEntity {
    deliver_entity(projection, entity, policy)
}

/// The text a compact line prints for one delivered value.
///
/// Unknown and an unknown count render as `unknown`, never as zero or empty.
#[must_use]
pub fn display_fact(value: &FactValue) -> Option<String> {
    match value {
        FactValue::Text(text) => {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
        FactValue::Bool(true) => Some("true".to_owned()),
        FactValue::Bool(false) => Some("false".to_owned()),
        FactValue::Number(value) => Some(value.to_string()),
        FactValue::Count(count) => Some(count.to_string()),
        FactValue::Options(options) => Some(format!("{} options", options.len())),
        FactValue::Unknown => Some("unknown".to_owned()),
    }
}

/// The text a search haystack uses for one fact.
///
/// Unknown is not a searchable value; [`display_fact`] still prints it as
/// `unknown` for delivery.
#[must_use]
pub fn searchable_fact(value: &FactValue) -> Option<String> {
    match value {
        FactValue::Unknown | FactValue::Count(Count::Unknown) => None,
        _ => display_fact(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::Count;
    use crate::projection::{Fact, Projection, Provenance};

    fn fact(value: FactValue) -> Fact {
        Fact {
            value,
            provenance: Provenance::Rule("test".to_owned()),
        }
    }

    fn projection_with(facts: &[(&str, FactValue)]) -> Projection {
        let mut projection = crate::api::tests::projection();
        let entity = projection.entities.first_mut().expect("entity");
        entity.facts.clear();
        for (name, value) in facts {
            entity.facts.insert((*name).to_owned(), fact(value.clone()));
        }
        projection
    }

    fn deliver(projection: &Projection, set: FactSet) -> FactDelivery {
        deliver_entity_facts(
            projection,
            projection.entities.first().expect("entity"),
            FactPolicy {
                set,
                ..FactPolicy::default()
            },
        )
    }

    #[test]
    fn an_entity_without_a_label_keeps_text() {
        let projection = projection_with(&[("text", FactValue::Text("Delete".to_owned()))]);
        let delivery = deliver(&projection, FactSet::Decision);
        assert_eq!(
            delivery.fact("text").cloned(),
            Some(FactValue::Text("Delete".to_owned()))
        );
        assert!(delivery.omissions.is_empty(), "{:?}", delivery.omissions);
    }

    #[test]
    fn hidden_text_is_an_omission_and_not_delivered() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Card".to_owned())),
            ("text", FactValue::Text("hidden body".to_owned())),
        ]);
        let delivery = deliver(&projection, FactSet::Decision);
        let entity = projection.entities.first().expect("entity");
        assert_eq!(delivery.entity, entity.id);
        assert_eq!(delivery.region, entity.region);
        assert_eq!(delivery.role, entity.role);
        assert_eq!(delivery.label, entity.label);
        assert!(!delivery.contains("text"));
        assert!(
            delivery
                .omissions
                .iter()
                .any(|omission| omission.name == "text" && omission.reason.contains("fact set")),
            "{:?}",
            delivery.omissions
        );
    }

    #[test]
    fn equal_price_and_prices_keep_one_with_a_dedupe_reason() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Hotel".to_owned())),
            ("price", FactValue::Text("¥12,000".to_owned())),
            ("prices", FactValue::Text("¥12,000".to_owned())),
        ]);
        let delivery = deliver(&projection, FactSet::Decision);
        assert!(delivery.contains("price"));
        assert!(!delivery.contains("prices"));
        let omission = delivery
            .omissions
            .iter()
            .find(|omission| omission.name == "prices")
            .expect("prices omission");
        assert!(omission.reason.contains("duplicates the price"));
    }

    #[test]
    fn unknown_stays_unknown_and_is_not_omitted_as_empty() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Hotel".to_owned())),
            ("price", FactValue::Unknown),
            ("stock", FactValue::Count(Count::Unknown)),
        ]);
        let delivery = deliver(&projection, FactSet::Full);
        assert_eq!(delivery.fact("price").cloned(), Some(FactValue::Unknown));
        assert_eq!(
            delivery.fact("stock").cloned(),
            Some(FactValue::Count(Count::Unknown))
        );
        assert!(
            delivery
                .omissions
                .iter()
                .all(|omission| omission.name != "price" && omission.name != "stock"),
            "{:?}",
            delivery.omissions
        );
    }

    #[test]
    fn long_label_and_value_are_clipped_with_a_reason() {
        let long_label = "L".repeat(10);
        let long_value = "V".repeat(10);
        let projection = projection_with(&[
            ("label", FactValue::Text(long_label)),
            ("value", FactValue::Text(long_value)),
        ]);
        let policy = FactPolicy {
            set: FactSet::Full,
            include_fields: false,
            limits: FactLimits {
                label: 4,
                value: 3,
                ..FactLimits::default()
            },
        };
        let delivery = deliver_entity_facts(
            &projection,
            projection.entities.first().expect("entity"),
            policy,
        );
        assert_eq!(
            delivery.fact("label").cloned(),
            Some(FactValue::Text("LLLL".to_owned()))
        );
        assert_eq!(
            delivery.fact("value").cloned(),
            Some(FactValue::Text("VVV".to_owned()))
        );
        assert!(
            delivery
                .truncated
                .iter()
                .any(|reason| reason.name == "label"
                    && reason.reason.contains("clipped to 4 characters"))
        );
        assert!(
            delivery
                .truncated
                .iter()
                .any(|reason| reason.name == "value"
                    && reason.reason.contains("clipped to 3 characters"))
        );
    }

    #[test]
    fn explicit_false_state_is_delivered() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Choice".to_owned())),
            ("checked", FactValue::Bool(false)),
            ("disabled", FactValue::Bool(false)),
        ]);
        let delivery = deliver(&projection, FactSet::Decision);
        assert_eq!(delivery.fact("checked"), Some(&FactValue::Bool(false)));
        assert!(!delivery.contains("disabled"));
    }

    #[test]
    fn false_boolean_is_hidden_with_an_explicit_reason() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Hotel".to_owned())),
            ("disabled", FactValue::Bool(false)),
        ]);
        let delivery = deliver(&projection, FactSet::Decision);
        assert!(!delivery.contains("disabled"));
        assert!(
            delivery
                .omissions
                .iter()
                .any(|omission| omission.name == "disabled"
                    && omission.reason.contains("false value"))
        );
    }

    #[test]
    fn an_absent_fact_is_not_reported_as_delivery_hidden() {
        let projection = projection_with(&[("label", FactValue::Text("Hotel".to_owned()))]);
        let delivery = deliver(&projection, FactSet::Decision);
        assert!(!delivery.contains("serial"));
        assert!(
            delivery
                .omissions
                .iter()
                .all(|omission| omission.name != "serial")
        );
    }

    #[test]
    fn full_also_hides_false_and_dedupes_equal_prices() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Hotel".to_owned())),
            ("price", FactValue::Text("¥12,000".to_owned())),
            ("prices", FactValue::Text("¥12,000".to_owned())),
            ("disabled", FactValue::Bool(false)),
        ]);
        let delivery = deliver(&projection, FactSet::Full);
        assert!(delivery.contains("price"));
        assert!(!delivery.contains("prices"));
        assert!(!delivery.contains("disabled"));
        assert!(
            delivery
                .omissions
                .iter()
                .any(|omission| omission.name == "prices"
                    && omission.reason.contains("duplicates the price"))
        );
        assert!(
            delivery
                .omissions
                .iter()
                .any(|omission| omission.name == "disabled"
                    && omission.reason.contains("false value"))
        );
    }

    #[test]
    fn decision_hides_capture_health_and_text_duplicating_a_label() {
        let projection = projection_with(&[
            ("label", FactValue::Text("Hotel".to_owned())),
            ("text", FactValue::Text("Hotel".to_owned())),
            ("ax", FactValue::Text("included".to_owned())),
            ("viewport", FactValue::Unknown),
        ]);
        let delivery = deliver(&projection, FactSet::Decision);
        assert!(delivery.contains("label"));
        assert!(!delivery.contains("text"));
        assert!(!delivery.contains("ax"));
        assert!(!delivery.contains("viewport"));
        for name in ["text", "ax", "viewport"] {
            assert!(
                delivery
                    .omissions
                    .iter()
                    .any(|omission| omission.name == name && !omission.reason.is_empty()),
                "missing reason for {name}: {:?}",
                delivery.omissions
            );
        }
    }
}
