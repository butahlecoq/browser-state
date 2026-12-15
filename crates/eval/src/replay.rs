//! Recorded-state replay across Flat, Flat+bitmap, and BP+bitmap.
//!
//! Replay changes only the topology/index backend. Payloads, refs, predicates,
//! and the semantic projection stay identical. The report keeps raw per-state
//! measurements; backends are never summed into one production footprint.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use state_core::builder::{CaptureEnvelope, StateBuilder};
use state_core::capture::PageCapture;
use state_core::coverage::{Coverage, ScopeId};
use state_core::ids::ConnectionEpoch;
use state_core::index::{IndexMemory, QueryCost, QueryIndex, query_scanned};
use state_core::projection::{Projection, SemanticProjector, TopologyBackend};
use state_core::query::{Predicate, QueryResult};
use state_core::state::CanonicalState;
use state_core::tree::TopologyMemory;

/// One replay backend.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayBackend {
    /// Flat topology with scan queries.
    Flat,
    /// Flat topology with bitmap indexes.
    FlatBitmap,
    /// BP topology with bitmap indexes.
    BpBitmap,
}

impl ReplayBackend {
    /// All three backends in report order.
    pub const ALL: [Self; 3] = [Self::Flat, Self::FlatBitmap, Self::BpBitmap];

    /// Whether the backend uses bitmaps.
    #[must_use]
    pub const fn uses_bitmap(self) -> bool {
        !matches!(self, Self::Flat)
    }

    /// Whether the backend uses BP.
    #[must_use]
    pub const fn uses_bp(self) -> bool {
        matches!(self, Self::BpBitmap)
    }
}

/// One recorded state and the predicates replayed against it.
#[derive(Clone, PartialEq, Debug)]
pub struct ReplayCase {
    /// Generation used by the original builder.
    pub generation: u64,
    /// Recorded capture.
    pub capture: PageCapture,
    /// Recorded predicates.
    pub queries: Vec<Predicate>,
}

/// Turns the captures recorded by one run into replay cases.
#[must_use]
pub fn cases_from_trace(
    trace: &state_engine::trace::Trace,
    queries: &[Predicate],
) -> Vec<ReplayCase> {
    trace
        .captures
        .iter()
        .map(|recorded| ReplayCase {
            generation: recorded.generation,
            capture: recorded.capture.clone(),
            queries: queries.to_vec(),
        })
        .collect()
}

/// Per-stage latency for one state on one backend.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct ReplayTiming {
    /// JSON decode of the capture.
    pub decode_us: u64,
    /// Canonical state build.
    pub build_us: u64,
    /// Semantic projection.
    pub projection_us: u64,
    /// Index build, zero for scan.
    pub index_us: u64,
    /// All predicates.
    pub query_us: u64,
    /// Projection serialization.
    pub serialize_us: u64,
}

/// Size accounting for one state on one backend.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct ReplaySize {
    /// Captured CDP JSON bytes.
    pub cdp_bytes: usize,
    /// DOM node count.
    pub nodes: usize,
    /// Node values and attribute text bytes.
    pub text_bytes: usize,
    /// Serialized projection bytes.
    pub payload_bytes: usize,
    /// Node refs in the projection.
    pub refs: usize,
    /// Topology memory.
    pub topology: TopologyMemory,
    /// Bitmap index memory, zero for scan.
    pub bitmaps: IndexMemory,
    /// Resident set size was not measured.
    pub rss_bytes: Option<usize>,
}

/// One state/backend result.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ReplayRun {
    /// Backend.
    pub backend: ReplayBackend,
    /// Rebuilt state.
    pub state_id: state_core::ids::StateId,
    /// Latency.
    pub timing: ReplayTiming,
    /// Sizes.
    pub size: ReplaySize,
    /// Query results in workload order.
    pub queries: Vec<QueryResult>,
    /// Query costs in workload order.
    pub costs: Vec<QueryCost>,
}

/// Aggregate for one backend across all replayed states.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct BackendTotals {
    /// Backend.
    pub backend: Option<ReplayBackend>,
    /// Number of states.
    pub states: usize,
    /// Total latency.
    pub timing: ReplayTiming,
    /// Total serialized payload bytes.
    pub payload_bytes: usize,
    /// Maximum topology retained bytes.
    pub topology_retained_bytes: usize,
    /// Maximum bitmap retained bytes.
    pub bitmap_retained_bytes: usize,
}

/// A hypothesis verdict with its raw basis.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct HypothesisReport {
    /// H1, H2, or H3.
    pub id: String,
    /// Verdict.
    pub outcome: HypothesisOutcome,
    /// Raw comparison used.
    pub detail: String,
    /// Number of replayed states.
    pub n: usize,
}

/// The allowed hypothesis outcomes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisOutcome {
    /// Measured advantage.
    Supported,
    /// No measured advantage.
    NoAdvantage,
    /// Measured regression.
    Regression,
    /// Not enough data.
    InsufficientData,
}

/// Replay comparison for one or more recorded states.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ReplayReport {
    /// Runs grouped by backend.
    pub runs: Vec<ReplayRun>,
    /// Totals per backend.
    pub totals: Vec<BackendTotals>,
    /// Projection, refs, and query results agree across backends.
    pub equivalent: bool,
    /// H1–H3.
    pub hypotheses: Vec<HypothesisReport>,
    /// Hardware counters were not measured.
    pub hardware_counters: Option<String>,
    /// Number of replayed states.
    pub n: usize,
}

/// Replays `cases` through all three backends.
#[must_use]
pub fn replay(cases: &[ReplayCase], connection_epoch: ConnectionEpoch) -> ReplayReport {
    let n = cases.len();
    if n == 0 {
        return ReplayReport {
            runs: Vec::new(),
            totals: Vec::new(),
            equivalent: false,
            hypotheses: [
                ("H1", "no recorded states"),
                ("H2", "no recorded states"),
                ("H3", "no recorded states"),
            ]
            .into_iter()
            .map(|(id, detail)| HypothesisReport {
                id: id.to_owned(),
                outcome: HypothesisOutcome::InsufficientData,
                detail: detail.to_owned(),
                n: 0,
            })
            .collect(),
            hardware_counters: None,
            n: 0,
        };
    }

    let mut builder = StateBuilder::new(connection_epoch);
    let mut runs = Vec::new();
    for case in cases {
        let decode_start = Instant::now();
        let bytes = serde_json::to_vec(&case.capture).unwrap_or_default();
        let decoded: PageCapture = serde_json::from_slice(&bytes).expect("capture round trip");
        let decode = elapsed(decode_start);

        let build_start = Instant::now();
        let outcome = builder
            .accept(&CaptureEnvelope {
                generation: case.generation,
                capture: decoded.clone(),
            })
            .expect("recorded capture builds");
        let build = elapsed(build_start);
        let state = outcome.state;

        for backend in ReplayBackend::ALL {
            runs.push(replay_one(
                backend,
                &state,
                &bytes,
                &case.queries,
                decode,
                build,
            ));
        }
    }

    let equivalent = equivalence(&runs, n);
    let totals = totals(&runs);
    let hypotheses = hypotheses(&totals, n);
    ReplayReport {
        runs,
        totals,
        equivalent,
        hypotheses,
        hardware_counters: None,
        n,
    }
}

fn replay_one(
    backend: ReplayBackend,
    state: &CanonicalState,
    cdp: &[u8],
    queries: &[Predicate],
    decode: Duration,
    build: Duration,
) -> ReplayRun {
    let projection_start = Instant::now();
    let projection = if backend.uses_bp() {
        SemanticProjector::project(state, TopologyBackend::Bp)
    } else {
        SemanticProjector::flat(state)
    };
    let projection_time = elapsed(projection_start);

    let index_start = Instant::now();
    let index = backend
        .uses_bitmap()
        .then(|| QueryIndex::build(&projection, &workload(queries)));
    let index_time = elapsed(index_start);

    let query_start = Instant::now();
    let (results, costs) = queries
        .iter()
        .map(|predicate| match &index {
            Some(index) => index.query(
                &projection,
                ScopeId::from("page"),
                Coverage::CompleteInScope,
                predicate,
            ),
            None => query_scanned(
                &projection,
                ScopeId::from("page"),
                Coverage::CompleteInScope,
                predicate,
            ),
        })
        .unzip();
    let query_time = elapsed(query_start);

    let serialize_start = Instant::now();
    let payload = serde_json::to_vec(&projection).unwrap_or_default();
    let serialize = elapsed(serialize_start);

    let topology = if backend.uses_bp() {
        state
            .documents()
            .first()
            .map(|document| {
                let parents = document.parents();
                state_core::tree::BpTree::from_parents_with_memory(parents)
                    .map(|(_, memory)| memory)
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    } else {
        state
            .documents()
            .first()
            .map(|document| {
                state_core::tree::FlatTree::from_parents(document.parents())
                    .map(|tree| tree.memory())
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    };
    let bitmaps = index
        .as_ref()
        .map_or(IndexMemory::default(), QueryIndex::memory);

    ReplayRun {
        backend,
        state_id: state.id(),
        timing: ReplayTiming {
            decode_us: micros(decode),
            build_us: micros(build),
            projection_us: micros(projection_time),
            index_us: micros(index_time),
            query_us: micros(query_time),
            serialize_us: micros(serialize),
        },
        size: ReplaySize {
            cdp_bytes: cdp.len(),
            nodes: state
                .documents()
                .iter()
                .map(|document| document.nodes().len())
                .sum(),
            text_bytes: text_bytes(state),
            payload_bytes: payload.len(),
            refs: projection_nodes(&projection),
            topology,
            bitmaps,
            rss_bytes: None,
        },
        queries: results,
        costs,
    }
}

fn workload(queries: &[Predicate]) -> state_core::index::IndexPlan {
    state_core::index::select_plan(queries)
}

fn projection_nodes(projection: &Projection) -> usize {
    projection.regions.len() + projection.entities.len() + projection.actions.len()
}

fn text_bytes(state: &CanonicalState) -> usize {
    state
        .documents()
        .iter()
        .flat_map(state_core::state::DocumentState::nodes)
        .map(|node| {
            node.node_value.as_ref().map_or(0, String::len)
                + node
                    .attributes
                    .iter()
                    .map(|(key, value)| key.len() + value.len())
                    .sum::<usize>()
        })
        .sum()
}

fn equivalence(runs: &[ReplayRun], n: usize) -> bool {
    if runs.len() != n * ReplayBackend::ALL.len() {
        return false;
    }
    runs.chunks_exact(ReplayBackend::ALL.len()).all(|chunk| {
        let first = &chunk[0];
        chunk.iter().all(|run| {
            run.state_id == first.state_id
                && run.queries == first.queries
                && run.size.nodes == first.size.nodes
                && run.size.refs == first.size.refs
        })
    })
}

fn totals(runs: &[ReplayRun]) -> Vec<BackendTotals> {
    ReplayBackend::ALL
        .iter()
        .map(|backend| {
            let selected = runs.iter().filter(|run| run.backend == *backend);
            let mut totals = BackendTotals {
                backend: Some(*backend),
                ..BackendTotals::default()
            };
            for run in selected {
                totals.states += 1;
                totals.timing.decode_us += run.timing.decode_us;
                totals.timing.build_us += run.timing.build_us;
                totals.timing.projection_us += run.timing.projection_us;
                totals.timing.index_us += run.timing.index_us;
                totals.timing.query_us += run.timing.query_us;
                totals.timing.serialize_us += run.timing.serialize_us;
                totals.payload_bytes += run.size.payload_bytes;
                totals.topology_retained_bytes = totals
                    .topology_retained_bytes
                    .max(run.size.topology.retained_bytes);
                totals.bitmap_retained_bytes = totals
                    .bitmap_retained_bytes
                    .max(run.size.bitmaps.retained_bytes);
            }
            totals
        })
        .collect()
}

fn hypotheses(totals: &[BackendTotals], n: usize) -> Vec<HypothesisReport> {
    let flat = &totals[0];
    let flat_bitmap = &totals[1];
    let bp = &totals[2];
    let memory = if bp.topology_retained_bytes < flat.topology_retained_bytes {
        HypothesisOutcome::Supported
    } else {
        HypothesisOutcome::NoAdvantage
    };
    let flat_work = flat.timing.build_us + flat.timing.projection_us + flat.timing.query_us;
    let bp_work = bp.timing.build_us + bp.timing.projection_us + bp.timing.query_us;
    let work = if bp_work < flat_work {
        HypothesisOutcome::Supported
    } else {
        HypothesisOutcome::NoAdvantage
    };
    let scan = flat.timing.query_us;
    let indexed = flat_bitmap.timing.index_us + flat_bitmap.timing.query_us;
    let bitmap = match indexed.cmp(&scan) {
        core::cmp::Ordering::Less => HypothesisOutcome::Supported,
        core::cmp::Ordering::Greater => HypothesisOutcome::Regression,
        core::cmp::Ordering::Equal => HypothesisOutcome::NoAdvantage,
    };
    vec![
        HypothesisReport {
            id: "H1".to_owned(),
            outcome: memory,
            detail: format!(
                "BP topology retained {} B vs Flat {} B (payload excluded)",
                bp.topology_retained_bytes, flat.topology_retained_bytes
            ),
            n,
        },
        HypothesisReport {
            id: "H2".to_owned(),
            outcome: work,
            detail: format!("BP build+projection+query {bp_work} us vs Flat {flat_work} us"),
            n,
        },
        HypothesisReport {
            id: "H3".to_owned(),
            outcome: bitmap,
            detail: format!("Flat+bitmap index+query {indexed} us vs scan {scan} us"),
            n,
        },
    ]
}

fn elapsed(start: Instant) -> Duration {
    start.elapsed()
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use state_core::capture::{DocumentCapture, DomNodeCapture, NodeType, Rect};
    use state_core::coverage::Timestamp;
    use state_core::ids::{DocumentEpoch, FrameId, TargetId};
    use state_core::index::QueryMode;
    use state_core::projection::FactValue;

    use super::*;

    fn capture(label: &str, generation: u64) -> PageCapture {
        let node = |backend, parent, name: &str, attrs: &[(&str, &str)]| DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type: if name == "#document" {
                NodeType::Document
            } else {
                NodeType::Element
            },
            node_name: name.to_owned(),
            node_value: None,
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
        };
        PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(generation * 10),
            captured_to: Timestamp::from_millis(generation * 10 + 1),
            consistency: state_core::coverage::Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: label.to_owned(),
                nodes: vec![
                    node(1, None, "#document", &[]),
                    node(2, Some(0), "MAIN", &[]),
                    node(
                        3,
                        Some(1),
                        "BUTTON",
                        &[("aria-label", label), ("disabled", "true")],
                    ),
                    node(4, Some(1), "BUTTON", &[("aria-label", "Other")]),
                ],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        }
    }

    fn query() -> Predicate {
        Predicate::And {
            predicates: vec![
                Predicate::Role {
                    value: "button".to_owned(),
                },
                Predicate::Not {
                    predicate: Box::new(Predicate::FactEquals {
                        field: "disabled".to_owned(),
                        value: FactValue::Bool(true),
                    }),
                },
            ],
        }
    }

    #[test]
    fn replay_is_equivalent_and_reports_h1_to_h3() {
        let cases = vec![
            ReplayCase {
                generation: 1,
                capture: capture("One", 1),
                queries: vec![query()],
            },
            ReplayCase {
                generation: 2,
                capture: capture("Two", 2),
                queries: vec![query()],
            },
        ];
        let report = replay(&cases, ConnectionEpoch::new(1));
        assert_eq!(report.n, 2);
        assert!(report.equivalent);
        assert_eq!(report.runs.len(), 6);
        assert_eq!(report.totals.len(), 3);
        assert!(report.hardware_counters.is_none());
        assert_eq!(report.hypotheses.len(), 3);
        assert!(report.hypotheses.iter().all(|hypothesis| hypothesis.n == 2));

        let flat = &report.runs[0];
        assert_eq!(flat.backend, ReplayBackend::Flat);
        assert_eq!(flat.costs[0].mode, QueryMode::Scanned);
        assert!(flat.size.cdp_bytes > 0);
        assert!(flat.size.payload_bytes > 0);
        let bitmap = &report.runs[1];
        assert_eq!(bitmap.backend, ReplayBackend::FlatBitmap);
        assert_eq!(bitmap.costs[0].mode, QueryMode::Indexed);
        assert!(bitmap.size.bitmaps.retained_bytes > 0);
    }

    #[test]
    fn empty_replay_is_insufficient_data() {
        let report = replay(&[], ConnectionEpoch::new(1));
        assert!(!report.equivalent);
        assert_eq!(report.n, 0);
        assert!(
            report
                .hypotheses
                .iter()
                .all(|hypothesis| hypothesis.outcome == HypothesisOutcome::InsufficientData)
        );
    }
}
