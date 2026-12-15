//! Patch contract tests: apply(previous) equals a full materialization,
//! removals leave no dangling records, and checkpoint selection follows cost.

use std::collections::BTreeMap;

use state_core::api::{BudgetEstimate, Envelope, ReadPage, RecordView, full_view_records};
use state_core::builder::{CaptureEnvelope, StateBuilder};
use state_core::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
use state_core::coverage::{Consistency, Coverage, Freshness, ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, ObservationId, StateId, TargetId};
use state_core::observation::{LeaseConfig, ObservationStore};
use state_core::patch::{Delivery, DeliveryConfig, PatchOp, choose_delivery, diff};
use state_core::projection::{Projection, SemanticProjector};

fn node(
    backend: u64,
    parent: Option<u32>,
    name: &str,
    attrs: &[(&str, &str)],
    y: f64,
) -> DomNodeCapture {
    DomNodeCapture {
        backend_node_id: backend,
        parent,
        node_type: if name == "#document" {
            NodeType::Document
        } else if name.starts_with('#') {
            NodeType::Text
        } else {
            NodeType::Element
        },
        node_name: name.to_owned(),
        current_value: None,
        selected_option: None,
        node_value: name
            .starts_with('#')
            .then(|| name.trim_start_matches('#').to_owned()),
        attributes: attrs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        ax_node_id: None,
        layout: Some(Rect {
            x: 0.0,
            y,
            width: 20.0,
            height: 10.0,
        }),
        computed_style: BTreeMap::new(),
        click_listener: None,
    }
}

fn state(label: &str, with_second: bool, y: f64) -> state_core::state::CanonicalState {
    let mut nodes = vec![
        node(1, None, "#document", &[], 0.0),
        node(2, Some(0), "MAIN", &[("aria-label", "Orders")], 0.0),
        node(3, Some(1), "LABEL", &[("for", "name")], 0.0),
        node(4, Some(2), &format!("#{label}"), &[], 0.0),
        node(
            5,
            Some(1),
            "INPUT",
            &[("id", "name"), ("name", "name"), ("value", "x")],
            10.0,
        ),
        node(
            6,
            Some(1),
            "BUTTON",
            &[("aria-label", "Approve"), ("data-status", "pending")],
            y,
        ),
    ];
    if with_second {
        nodes.push(node(
            7,
            Some(1),
            "BUTTON",
            &[("aria-label", "Delete")],
            40.0,
        ));
    }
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
            nodes,
        }],
        ax_nodes: Vec::new(),
        scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
            .into_iter()
            .collect(),
        evidence: BTreeMap::default(),
        issues: Vec::new(),
    };
    StateBuilder::new(ConnectionEpoch::new(1))
        .accept(&CaptureEnvelope {
            generation: 1,
            capture,
        })
        .expect("state")
        .state
}

fn table_state(wins: &str) -> state_core::state::CanonicalState {
    let nodes = vec![
        node(1, None, "#document", &[], 0.0),
        node(2, Some(0), "MAIN", &[("aria-label", "Scores")], 0.0),
        node(3, Some(1), "TABLE", &[], 0.0),
        node(4, Some(2), "TBODY", &[], 0.0),
        node(5, Some(3), "TR", &[], 0.0),
        node(6, Some(4), "TD", &[], 0.0),
        node(7, Some(5), "#Rangers", &[], 0.0),
        node(8, Some(4), "TD", &[], 0.0),
        node(9, Some(7), &format!("#{wins}"), &[], 0.0),
        node(10, Some(3), "TR", &[], 0.0),
        node(11, Some(9), "TD", &[], 0.0),
        node(12, Some(10), "#Celtic", &[], 0.0),
        node(13, Some(9), "TD", &[], 0.0),
        node(14, Some(12), "#35", &[], 0.0),
    ];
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
            url: "https://example.test/scores".to_owned(),
            title: "Scores".to_owned(),
            nodes,
        }],
        ax_nodes: Vec::new(),
        scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
            .into_iter()
            .collect(),
        evidence: BTreeMap::default(),
        issues: Vec::new(),
    };
    StateBuilder::new(ConnectionEpoch::new(1))
        .accept(&CaptureEnvelope {
            generation: 1,
            capture,
        })
        .expect("state")
        .state
}

fn page(projection: &Projection, observation: u64) -> ReadPage {
    ReadPage {
        envelope: Envelope {
            state_id: projection.state_id,
            observation_id: ObservationId::new(observation),
            scope: ScopeId::from("page"),
            coverage: Coverage::CompleteInScope,
            freshness: Freshness::Observed {
                checked_at: Timestamp::from_millis(2),
            },
            truncated: false,
            omitted_reason: None,
            next_cursor: None,
            budget: BudgetEstimate {
                tokens: 1,
                approximate: true,
                limit: None,
            },
        },
        records: full_view_records(projection)
            .into_iter()
            .map(|record| RecordView {
                id: record.id,
                fields: record.fields,
                omitted_fields: Vec::new(),
                fetch: Some(record.fetch),
            })
            .collect(),
        omitted: BTreeMap::new(),
    }
}

fn materialized(projection: &Projection, state: StateId) -> ObservationStore {
    let mut store = ObservationStore::new("agent", "page", state, LeaseConfig::default());
    let observation = store.overview(Timestamp::from_millis(0));
    store
        .apply(&page(projection, observation.get()), None)
        .expect("materialize");
    store
}

#[test]
fn patch_of_previous_observation_equals_a_full_materialization() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Work email", false, 25.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);

    let mut store = materialized(&previous, previous.state_id);
    let base = store.observation_id();
    let patch = diff(&previous, &next, base, ObservationId::new(base.get() + 1));
    assert!(patch.semantic_changed);
    assert!(patch.layout_changed, "geometry changed independently");

    let outcome = store.apply_patch_unchecked(&patch).expect("apply patch");
    assert_eq!(outcome.observation, ObservationId::new(2));

    let fresh = materialized(&next, next.state_id);
    let live = |store: &ObservationStore| {
        store
            .records()
            .iter()
            .map(|(id, record)| (id.clone(), record.fields.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        live(&store),
        live(&fresh),
        "patch application equals full materialization"
    );
}

#[test]
fn a_removed_node_leaves_no_record_or_action() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Email", false, 20.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);
    let mut store = materialized(&previous, previous.state_id);
    let base = store.observation_id();
    let patch = diff(&previous, &next, base, ObservationId::new(base.get() + 1));
    assert!(
        patch.ops.iter().any(|op| matches!(
            op,
            PatchOp::Remove { id, .. } if id.starts_with("entity:")
        )),
        "the removed button is removed from the view"
    );
    store.apply_patch_unchecked(&patch).expect("apply patch");
    assert!(
        store
            .records()
            .values()
            .all(|record| !record.fields.values().any(|value| value.contains("Delete"))),
        "no action or label of the removed node remains"
    );
}

#[test]
fn an_unexpanded_region_reports_only_a_frontier_change() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Email", false, 20.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);
    let mut store = materialized(&previous, previous.state_id);
    let base = store.observation_id();
    let patch = diff(&previous, &next, base, ObservationId::new(base.get() + 1));
    assert!(
        patch
            .ops
            .iter()
            .any(|op| matches!(op, PatchOp::FrontierChanged { .. })),
        "a region whose contents changed is reported"
    );
    store.apply_patch_unchecked(&patch).expect("apply patch");
    assert!(
        store.frontier().keys().any(|id| id.starts_with("region:")),
        "the frontier change is kept without region details"
    );
    assert!(
        !store
            .frontier()
            .values()
            .any(|detail| detail.contains("Delete")),
        "the frontier does not leak the removed content"
    );
}

#[test]
fn an_external_label_change_invalidates_the_dependent_record_first() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Work email", true, 20.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);
    let mut store = materialized(&previous, previous.state_id);
    let base = store.observation_id();
    let patch = diff(&previous, &next, base, ObservationId::new(base.get() + 1));
    let invalidated = patch
        .ops
        .iter()
        .position(|op| matches!(op, PatchOp::Invalidate { .. }));
    let upserted = patch
        .ops
        .iter()
        .position(|op| matches!(op, PatchOp::Upsert { .. }));
    assert!(
        invalidated.is_some() && upserted.is_some(),
        "derived data is invalidated and then re-delivered"
    );
    assert!(
        invalidated < upserted,
        "invalidation precedes the replacement record"
    );
    store.apply_patch_unchecked(&patch).expect("apply patch");
    let input = store
        .records()
        .values()
        .find(|record| {
            record
                .fields
                .get("label")
                .is_some_and(|label| label == "Work email")
        })
        .expect("updated label delivered directly");
    assert!(input.fields["actions"].contains("Fill"));
}

#[test]
fn a_patch_with_a_lost_base_returns_a_checkpoint_path() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Work email", true, 20.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);
    let patch = diff(
        &previous,
        &next,
        ObservationId::new(1),
        ObservationId::new(3),
    );
    let mut other = ObservationStore::new("other", "page", next.state_id, LeaseConfig::default());
    other.overview(Timestamp::from_millis(0));
    let first = other
        .apply(&page(&next, 1), None)
        .expect("first observation");
    assert!(matches!(
        first,
        state_core::observation::ApplyOutcome::Applied { sequence: 1, .. }
    ));
    // Move the store to observation 2 through a normal read, so the patch's
    // base (1) is genuinely no longer held.
    other.overview(Timestamp::from_millis(1));
    other
        .apply(&page(&next, 2), Some(ObservationId::new(1)))
        .expect("second observation");
    let lost = other
        .apply_patch_unchecked(&patch)
        .expect_err("base not held");
    assert!(matches!(
        lost,
        state_core::observation::StoreError::CheckpointRequired { .. }
    ));
    assert!(
        !other.recovery().records.is_empty(),
        "a checkpoint is available"
    );
}

#[test]
fn re_applying_the_same_patch_is_idempotent() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Work email", true, 20.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);
    let mut store = materialized(&previous, previous.state_id);
    let base = store.observation_id();
    let patch = diff(&previous, &next, base, ObservationId::new(base.get() + 1));
    store.apply_patch_unchecked(&patch).expect("first apply");
    let sequence = store.sequence();
    let repeat = store.apply_patch_unchecked(&patch).expect("repeat");
    assert_eq!(repeat.sequence, sequence);
    assert_eq!(repeat.upserted, 0);
    assert_eq!(store.sequence(), sequence);
}

#[test]
fn table_row_patch_is_smaller_than_the_full_observation() {
    let previous = SemanticProjector::flat(&table_state("36"));
    let next = SemanticProjector::flat(&table_state("37"));
    let patch = diff(
        &previous,
        &next,
        ObservationId::new(1),
        ObservationId::new(2),
    );
    let patch_bytes = patch.serialized_cost();
    let full_bytes = serde_json::to_vec(&full_view_records(&next))
        .expect("full records")
        .len();
    println!(
        "table patch: {} bytes, {} ops; full: {} bytes",
        patch_bytes,
        patch.ops.len(),
        full_bytes
    );
    assert!(patch.semantic_changed);
    assert_ne!(patch.ops.len(), 0);
    assert!(patch_bytes < full_bytes);
    assert!(
        patch
            .ops
            .iter()
            .any(|op| matches!(op, PatchOp::Upsert { .. }))
    );
}

#[test]
fn checkpoint_selection_follows_serialized_cost() {
    let previous_state = state("Email", true, 20.0);
    let next_state = state("Work email", false, 25.0);
    let previous = SemanticProjector::flat(&previous_state);
    let next = SemanticProjector::flat(&next_state);
    let store = materialized(&previous, previous.state_id);
    let patch = diff(
        &previous,
        &next,
        store.observation_id(),
        ObservationId::new(store.observation_id().get() + 1),
    );
    let expensive = choose_delivery(patch.clone(), &store, DeliveryConfig { max_patch_bytes: 0 });
    assert!(matches!(expensive, Delivery::Checkpoint(_)));

    let cheap = choose_delivery(
        patch,
        &store,
        DeliveryConfig {
            max_patch_bytes: usize::MAX,
        },
    );
    assert!(matches!(cheap, Delivery::Patch(_)));
}
