//! Operator benchmark for capture, projection, and compact delivery.
//!
//! Run with a real Chromium profile:
//! `BROWSER_STATE_PROFILE=... cargo run --release -p state-harness --example state_bench`

use std::time::Instant;

use adapter_api::{BrowserAdapter, TargetKind, WaitPredicate};
use adapter_cdp::CdpAdapter;
use state_core::api::{ReadBinding, ReadContext, ReadRegistry};
use state_core::bounded::{self, Selection};
use state_core::coverage::{Coverage, Freshness, ScopeId, Timestamp};
use state_core::delivery::FactPolicy;
use state_core::ids::{ConnectionEpoch, ObservationId};
use state_core::projection::{FactSet, SemanticProjector, TopologyBackend};
use state_engine::session::CaptureSession;

#[allow(clippy::too_many_lines)] // operator benchmark keeps setup, measurement, and output together
fn main() {
    let urls = std::env::args().skip(1).collect::<Vec<_>>();
    let urls = if urls.is_empty() {
        vec![
            "https://www.booking.com/".to_owned(),
            "https://www.booking.com/district/jp/tokyo/ginza.html".to_owned(),
        ]
    } else {
        urls
    };

    let mut adapter = CdpAdapter::launch().expect("launch Chromium");
    let target = adapter
        .targets()
        .expect("targets")
        .into_iter()
        .find(|target| target.kind == TargetKind::Page)
        .expect("page target")
        .target;

    println!(
        "url,navigate_ms,capture_ms,flat_ms,bp_ms,equal,capture_attempts,nodes,regions,entities,actions,set,cap,deliver_ms,tokens,json_bytes,shown"
    );
    for url in urls {
        let started = Instant::now();
        adapter.navigate(target, &url).expect("navigate");
        let waited = adapter
            .wait(&WaitPredicate::NavigationComplete { target })
            .expect("wait");
        let navigate_ms = started.elapsed().as_millis();
        if !waited.satisfied {
            eprintln!("navigation did not complete for {url}");
        }

        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        session.set_target(Some(target));
        let started = Instant::now();
        let observed = session.observe_best_effort(&mut adapter).expect("capture");
        let capture_ms = started.elapsed().as_millis();
        let capture_attempts = observed.attempts;

        let started = Instant::now();
        let projection = SemanticProjector::project(&observed.state, TopologyBackend::Flat);
        let flat_ms = started.elapsed().as_millis();
        let started = Instant::now();
        let bp = SemanticProjector::project(&observed.state, TopologyBackend::Bp);
        let bp_ms = started.elapsed().as_millis();
        let equal = projection == bp;

        let nodes = projection.node_count();
        let regions = projection.regions.len();
        let entities = projection.entities.len();
        let actions = projection.actions.len();
        let facts = projection
            .entities
            .iter()
            .map(|entity| entity.facts.len())
            .sum::<usize>();

        eprintln!(
            "{url}: navigate={navigate_ms}ms capture={capture_ms}ms attempts={capture_attempts} flat={flat_ms}ms bp={bp_ms}ms equal={equal} nodes={nodes} regions={regions} entities={entities} actions={actions} facts={facts} issues={}",
            observed.outcome.state.issues().len()
        );

        let selected = bounded::select(&projection, &Selection::All).expect("select");
        let scope = ScopeId::from("page");
        let context = ReadContext {
            state_id: projection.state_id,
            observation_id: ObservationId::new(1),
            scope: scope.clone(),
            coverage: Coverage::CompleteInScope,
            freshness: Freshness::Observed {
                checked_at: Timestamp::from_millis(1),
            },
            projection: projection.algorithm.clone(),
        };
        let binding = ReadBinding {
            state_id: projection.state_id,
            scope,
            projection: projection.algorithm.clone(),
            query: "none".to_owned(),
            order: "page".to_owned(),
        };

        for cap in [16, 32, 64, 128] {
            for set in [FactSet::Full, FactSet::Decision] {
                let mut registry = ReadRegistry::new(64);
                let started = Instant::now();
                let delivered = bounded::deliver(
                    &projection,
                    &context,
                    &binding,
                    &selected,
                    FactPolicy {
                        set,
                        ..FactPolicy::default()
                    },
                    cap,
                    &mut registry,
                )
                .expect("deliver");
                let deliver_ms = started.elapsed().as_millis();
                let json_bytes = serde_json::to_vec(&delivered).map_or(0, |bytes| bytes.len());
                println!(
                    "{url},{navigate_ms},{capture_ms},{flat_ms},{bp_ms},{equal},{capture_attempts},{nodes},{regions},{entities},{actions},{set:?},{cap},{deliver_ms},{},{json_bytes},{}",
                    delivered.envelope.budget.tokens, delivered.shown
                );
                if set == FactSet::Decision && cap == 64 {
                    eprintln!("  decision cap 64: {:?}", delivered.envelope.omitted_reason);
                }
            }
        }
    }
}
