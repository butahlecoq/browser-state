//! Structured three-valued queries over a deterministic projection.
//!
//! A query never captures, clicks, scrolls, or changes focus. It searches the
//! entities already present in the projection and separates definite matches
//! from candidates whose facts are unknown. A negative answer is conclusive
//! only with complete scope coverage and no unresolved candidates.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::coverage::Coverage;
use crate::coverage::ScopeId;
use crate::logic::Tri;
use crate::projection::{
    Entity, EntityId, FactValue, Projection, ProjectionActionKind, RegionKind,
};

/// A structured predicate.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Predicate {
    /// Accessible role equals the value, case-insensitively.
    Role {
        /// Expected role.
        value: String,
    },
    /// Computed label contains the value, case-insensitively.
    NameContains {
        /// Substring.
        value: String,
    },
    /// Captured text contains the value, case-insensitively.
    TextContains {
        /// Substring.
        value: String,
    },
    /// A named fact equals a value.
    FactEquals {
        /// Fact name.
        field: String,
        /// Expected value.
        value: FactValue,
    },
    /// The entity belongs to a region of this kind.
    Region {
        /// Region kind.
        kind: RegionKind,
    },
    /// The entity offers an action of this kind.
    HasAction {
        /// Action kind.
        kind: ProjectionActionKind,
    },
    /// Every child must be true.
    And {
        /// Children.
        predicates: Vec<Predicate>,
    },
    /// At least one child may be true.
    Or {
        /// Children.
        predicates: Vec<Predicate>,
    },
    /// Kleene negation.
    Not {
        /// Child.
        predicate: Box<Predicate>,
    },
}

impl Predicate {
    /// A compact, deterministic explanation of the query.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Role { value } => format!("role={value}"),
            Self::NameContains { value } => format!("name~{value}"),
            Self::TextContains { value } => format!("text~{value}"),
            Self::FactEquals { field, value } => format!("{field}={value:?}"),
            Self::Region { kind } => format!("region={kind:?}"),
            Self::HasAction { kind } => format!("action={kind:?}"),
            Self::And { predicates } => {
                format!("and({})", describe_all(predicates))
            }
            Self::Or { predicates } => {
                format!("or({})", describe_all(predicates))
            }
            Self::Not { predicate } => format!("not({})", predicate.describe()),
        }
    }
}

fn describe_all(predicates: &[Predicate]) -> String {
    predicates
        .iter()
        .map(Predicate::describe)
        .collect::<Vec<_>>()
        .join(",")
}

/// The result of one query.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QueryResult {
    /// State the query ran against.
    pub state_id: crate::ids::StateId,
    /// Projection algorithm version.
    pub projection: String,
    /// Scope the query declares.
    pub scope: ScopeId,
    /// Coverage of that scope.
    pub coverage: Coverage,
    /// Deterministic criteria description.
    pub criteria: String,
    /// Entities that definitely satisfy the predicate.
    pub definite_matches: Vec<EntityId>,
    /// Entities whose facts leave the predicate unknown.
    pub unresolved_candidates: Vec<EntityId>,
    /// Whether a negative answer is exhaustive.
    pub conclusive: bool,
    /// Number of entities examined.
    pub scanned: usize,
}

impl QueryResult {
    /// True when the predicate has at least one definite match.
    #[must_use]
    pub fn has_matches(&self) -> bool {
        !self.definite_matches.is_empty()
    }

    /// Whether a negative answer is supported by complete coverage and no
    /// unresolved candidates.
    #[must_use]
    pub fn negative_is_conclusive(&self) -> bool {
        self.conclusive && self.definite_matches.is_empty()
    }
}

/// Evaluates a predicate over every entity in the projection.
#[must_use]
pub fn query(
    projection: &Projection,
    scope: ScopeId,
    coverage: Coverage,
    predicate: &Predicate,
) -> QueryResult {
    let mut definite_matches = Vec::new();
    let mut unresolved_candidates = Vec::new();
    for entity in &projection.entities {
        match evaluate(projection, entity, predicate) {
            Tri::True => definite_matches.push(entity.id),
            Tri::Unknown => unresolved_candidates.push(entity.id),
            Tri::False => {}
        }
    }
    let conclusive = coverage.is_complete() && unresolved_candidates.is_empty();
    QueryResult {
        state_id: projection.state_id,
        projection: projection.algorithm.clone(),
        scope,
        coverage,
        criteria: predicate.describe(),
        definite_matches,
        unresolved_candidates,
        conclusive,
        scanned: projection.entities.len(),
    }
}

/// Evaluates one predicate for one entity.
#[must_use]
pub fn evaluate(projection: &Projection, entity: &Entity, predicate: &Predicate) -> Tri {
    match predicate {
        Predicate::Role { value } => Tri::from(entity.role.eq_ignore_ascii_case(value)),
        Predicate::NameContains { value } => match &entity.label {
            Some(label) => Tri::from(contains(label, value)),
            None => Tri::Unknown,
        },
        Predicate::TextContains { value } => match entity.facts.get("text") {
            Some(fact) => match &fact.value {
                FactValue::Text(text) => Tri::from(contains(text, value)),
                FactValue::Options(options) => Tri::from(options.iter().any(|option| {
                    contains(&option.label, value) || contains(&option.value, value)
                })),
                FactValue::Unknown => Tri::Unknown,
                _ => Tri::False,
            },
            None => Tri::Unknown,
        },
        Predicate::FactEquals { field, value } => match entity.facts.get(field) {
            Some(fact) if &fact.value == value => Tri::True,
            Some(fact) if fact.value == FactValue::Unknown => Tri::Unknown,
            Some(_) => Tri::False,
            None => Tri::Unknown,
        },
        Predicate::Region { kind } => Tri::from(
            projection
                .region(entity.region)
                .is_some_and(|region| region.kind == *kind),
        ),
        Predicate::HasAction { kind } => Tri::from(entity.actions.iter().any(|id| {
            projection
                .action(*id)
                .is_some_and(|action| action.kind == *kind)
        })),
        Predicate::And { predicates } => predicates.iter().fold(Tri::True, |result, predicate| {
            result.and(evaluate(projection, entity, predicate))
        }),
        Predicate::Or { predicates } => predicates.iter().fold(Tri::False, |result, predicate| {
            result.or(evaluate(projection, entity, predicate))
        }),
        Predicate::Not { predicate } => evaluate(projection, entity, predicate).not(),
    }
}

fn contains(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

impl fmt::Display for QueryResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} definite, {} unresolved, conclusive={}",
            self.criteria,
            self.definite_matches.len(),
            self.unresolved_candidates.len(),
            self.conclusive
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::builder::{CaptureEnvelope, StateBuilder};
    use crate::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
    use crate::coverage::{Consistency, Timestamp};
    use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};
    use crate::projection::SemanticProjector;

    fn node(
        backend: u64,
        parent: Option<u32>,
        name: &str,
        attrs: &[(&str, &str)],
    ) -> DomNodeCapture {
        DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type: match name {
                "#text" => NodeType::Text,
                "#document" => NodeType::Document,
                _ => NodeType::Element,
            },
            node_name: name.to_owned(),
            node_value: (name == "#text").then(|| "Approve".to_owned()),
            current_value: None,
            selected_option: None,
            attributes: attrs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            ax_node_id: None,
            layout: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            }),
            computed_style: BTreeMap::new(),
            click_listener: None,
        }
    }

    fn projection() -> Projection {
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Orders".to_owned(),
                nodes: vec![
                    node(1, None, "#document", &[]),
                    node(2, Some(0), "FORM", &[("aria-label", "Orders")]),
                    node(3, Some(1), "BUTTON", &[("aria-label", "Approve")]),
                    node(
                        4,
                        Some(1),
                        "BUTTON",
                        &[("aria-label", "Delete"), ("disabled", "true")],
                    ),
                ],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("orders"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        SemanticProjector::flat(&state)
    }

    #[test]
    fn wait_reachability_respects_polarity_and_immutable_baselines() {
        use crate::expectation::Expectation;
        use serde_json::json;
        let p = projection();
        let possible = |expr| Expectation::parse(&expr).unwrap().can_satisfy(&p);
        let missing = json!({"op":"enabled","entity":9999});
        let live = json!({"op":"exists","role":"button"});
        let and = json!({"op":"and","args":[missing,live]});
        let or = json!({"op":"or","args":[missing,live]});
        assert!(!possible(and.clone()));
        assert!(possible(or.clone()));
        assert!(possible(json!({"op":"not","arg":and})));
        assert!(!possible(json!({"op":"not","arg":or})));
        assert!(!possible(json!({"op":"not","arg":missing})));
        let id = p.entities[0].id.get();
        assert!(!possible(
            json!({"op":"changed","entity":id,"field":"absent"})
        ));
        assert!(possible(
            json!({"op":"equals","entity":id,"field":"absent","value":"later"})
        ));
    }

    #[test]
    fn evidence_basis_masks_irrelevant_branches_and_preserves_leaf_order() {
        use crate::expectation::Expectation;
        use serde_json::json;
        let p = projection();
        let check = |expr| {
            serde_json::to_value(Expectation::parse(&expr).unwrap().check(
                None,
                &p,
                Coverage::Partial,
            ))
            .unwrap()
        };
        let observed = json!({"op":"exists","role":"button"});
        let absent = json!({"op":"exists","role":"combobox"});
        let missing = json!({"op":"enabled","entity":9999});
        let masked = json!({"op":"or","args":[missing,observed]});
        let negative = json!({"op":"not","arg":masked});
        let no = check(json!({"op":"and","args":[absent,negative,missing]}));
        assert_eq!(no["result"], "False");
        assert_eq!(no["basis"], json!({"decisive":[2]}));
        assert_eq!(no["leaves"].as_array().unwrap().len(), 4);
        let mixed = check(json!({"op":"and","args":[masked,absent,missing]}));
        assert_eq!(mixed["result"], "Unknown");
        assert_eq!(
            mixed["basis"],
            json!({"unresolved":{"observation":[2],"baseline":[3]}})
        );
        let all = check(json!({"op":"and","args":vec![observed;15]}));
        assert_eq!(all["basis"]["decisive"], json!((0..15).collect::<Vec<_>>()));
        let changed =
            check(json!({"op":"changed","entity":p.entities[0].id.get(),"field":"value"}));
        assert_eq!(changed["basis"], json!({"unresolved":{"baseline":[0]}}));
    }

    #[test]
    fn expectation_thresholds_keep_unknowns_and_kleene_logic() {
        use crate::expectation::Expectation;
        use serde_json::json;
        let p = projection();
        let check = |expr, coverage| {
            Expectation::parse(&expr)
                .unwrap()
                .check(None, &p, coverage)
                .result
        };
        let buttons = json!({"op":"count","filter":{"role":"button"},"at_least":2});
        let missing = json!({"op":"exists","role":"combobox"});
        let unknown = json!({"op":"not","arg":missing});
        assert_eq!(check(buttons.clone(), Coverage::Partial), Tri::True);
        assert_eq!(check(buttons.clone(), Coverage::Unobserved), Tri::Unknown);
        assert_eq!(check(unknown.clone(), Coverage::Partial), Tri::Unknown);
        assert_eq!(check(unknown.clone(), Coverage::CompleteInScope), Tri::True);
        assert_eq!(
            check(
                json!({"op":"or","args":[unknown,buttons]}),
                Coverage::Partial
            ),
            Tri::True
        );
        assert_eq!(
            check(
                json!({"op":"and","args":[{"op":"not","arg":buttons},unknown]}),
                Coverage::Partial
            ),
            Tri::False
        );
        assert_eq!(
            check(
                json!({"op":"exists","role":"button","text":"missing"}),
                Coverage::CompleteInScope
            ),
            Tri::Unknown
        );
        for invalid in [
            json!({"op":"and","args":[]}),
            json!({"op":"exists","name":null,"role":"button"}),
            json!({"op":"count","filter":{"role":"button"},"at_least":0}),
            json!({"op":"exists","typo":"x","role":"button"}),
            json!({"op":"or","args":vec![buttons;16]}),
        ] {
            assert!(Expectation::parse(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn definite_matches_are_separate_from_unresolved_candidates() {
        let projection = projection();
        let result = query(
            &projection,
            ScopeId::from("orders"),
            Coverage::CompleteInScope,
            &Predicate::And {
                predicates: vec![
                    Predicate::Role {
                        value: "button".to_owned(),
                    },
                    Predicate::NameContains {
                        value: "appr".to_owned(),
                    },
                ],
            },
        );
        assert!(result.has_matches());
        assert_eq!(result.unresolved_candidates, []);
        assert!(result.conclusive);
        assert_eq!(result.definite_matches.len(), 1);
    }

    #[test]
    fn unknown_field_makes_a_negative_inconclusive() {
        let projection = projection();
        let result = query(
            &projection,
            ScopeId::from("orders"),
            Coverage::CompleteInScope,
            &Predicate::FactEquals {
                field: "shipping_date".to_owned(),
                value: FactValue::Text("tomorrow".to_owned()),
            },
        );
        assert_eq!(result.definite_matches, []);
        assert_ne!(result.unresolved_candidates, []);
        assert!(!result.conclusive);
        assert!(!result.negative_is_conclusive());
    }

    #[test]
    fn kleene_negation_and_composition_hold() {
        let projection = projection();
        let entity = projection
            .entities
            .iter()
            .find(|entity| entity.label.as_deref() == Some("Approve"))
            .expect("approve entity");
        assert_eq!(
            evaluate(
                &projection,
                entity,
                &Predicate::Not {
                    predicate: Box::new(Predicate::NameContains {
                        value: "approve".to_owned(),
                    }),
                }
            ),
            Tri::False
        );

        let unknown = Predicate::FactEquals {
            field: "missing".to_owned(),
            value: FactValue::Bool(true),
        };
        let false_predicate = Predicate::Role {
            value: "heading".to_owned(),
        };
        assert_eq!(
            evaluate(
                &projection,
                entity,
                &Predicate::And {
                    predicates: vec![false_predicate.clone(), unknown.clone()],
                }
            ),
            Tri::False
        );
        assert_eq!(
            evaluate(
                &projection,
                entity,
                &Predicate::Or {
                    predicates: vec![
                        Predicate::Role {
                            value: "button".to_owned(),
                        },
                        unknown,
                    ],
                }
            ),
            Tri::True
        );
        assert_eq!(
            evaluate(
                &projection,
                entity,
                &Predicate::Not {
                    predicate: Box::new(Predicate::FactEquals {
                        field: "missing".to_owned(),
                        value: FactValue::Bool(true),
                    }),
                }
            ),
            Tri::Unknown
        );
    }

    #[test]
    fn disabled_control_has_no_click_action() {
        let projection = projection();
        let result = query(
            &projection,
            ScopeId::from("orders"),
            Coverage::CompleteInScope,
            &Predicate::And {
                predicates: vec![
                    Predicate::NameContains {
                        value: "delete".to_owned(),
                    },
                    Predicate::HasAction {
                        kind: ProjectionActionKind::Click,
                    },
                ],
            },
        );
        assert_eq!(result.definite_matches, []);
        assert_eq!(result.unresolved_candidates, []);
    }

    #[test]
    fn partial_coverage_is_not_conclusive() {
        let projection = projection();
        let result = query(
            &projection,
            ScopeId::from("orders"),
            Coverage::Partial,
            &Predicate::Role {
                value: "heading".to_owned(),
            },
        );
        assert!(!result.conclusive);
        assert!(!result.negative_is_conclusive());
    }
}
