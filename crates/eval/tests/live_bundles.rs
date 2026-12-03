//! The live task bundles load and keep operator checks out of the goal.

use std::path::PathBuf;

use state_eval::bundle::{LiveStatus, Scenario, TaskFamily};

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("docs")
        .join("live")
        .join("tasks")
}

fn load(id: &str) -> Scenario {
    Scenario::load(directory().join(id)).unwrap_or_else(|error| panic!("{id}: {error}"))
}

#[test]
fn six_live_bundles_load_with_agent_driven_limits() {
    for id in ["B1", "B2", "B3", "T1", "T2", "T3"] {
        let scenario = load(id);
        assert!(scenario.is_live(), "{id}");
        assert!(scenario.initial_url.starts_with("https://"), "{id}");
        assert!(scenario.steps.is_empty(), "{id} should be agent-driven");
        assert_eq!(scenario.spec.constraints.action_limit, 12, "{id}");
        assert_eq!(scenario.spec.constraints.time_limit_s, 300, "{id}");
        assert_eq!(scenario.spec.constraints.token_budget, 20_000, "{id}");
        let live = scenario.live.as_ref().expect("live metadata");
        assert_eq!(live.locale, "en-US", "{id}");
        assert_eq!(live.timezone, "Asia/Tokyo", "{id}");
        assert_eq!(live.currency, "site-default", "{id}");
        assert!(scenario.spec.goal.contains("hotel"), "{id}");
        assert!(
            !serde_json::to_string(&scenario.spec)
                .expect("spec")
                .contains(&scenario.oracle),
            "{id} exposes its oracle"
        );
    }
}

#[test]
fn menu_bundles_load_with_their_own_families_and_are_blocked() {
    let expectations = [
        ("S1", TaskFamily::CategoryList),
        ("S2", TaskFamily::PriceMin),
        ("S3", TaskFamily::PriceFilter),
    ];
    for (id, family) in expectations {
        let scenario = load(id);
        assert!(scenario.is_live(), "{id}");
        assert!(scenario.initial_url.starts_with("https://"), "{id}");
        assert!(scenario.steps.is_empty(), "{id} should be agent-driven");
        assert_eq!(scenario.spec.constraints.action_limit, 12, "{id}");
        assert_eq!(scenario.spec.constraints.time_limit_s, 300, "{id}");
        assert_eq!(scenario.spec.constraints.token_budget, 20_000, "{id}");
        let live = scenario.live.as_ref().expect("live metadata");
        assert_eq!(live.family, family, "{id}");
        assert_eq!(live.locale, "ru-RU", "{id}");
        assert_eq!(live.timezone, "Europe/Moscow", "{id}");
        assert_eq!(live.status, LiveStatus::Blocked, "{id}");
        assert!(live.status_reason.is_some(), "{id}");
        assert!(!scenario.runnable(), "{id}");
        assert!(
            !serde_json::to_string(&scenario.spec)
                .expect("spec")
                .contains(&scenario.oracle),
            "{id} exposes its oracle"
        );
    }
}

#[test]
fn goals_are_identical_except_for_the_site_name() {
    for (booking, trip) in [("B1", "T1"), ("B2", "T2"), ("B3", "T3")] {
        let booking = load(booking);
        let trip = load(trip);
        let booking_goal = booking.spec.goal.replacen("booking.com", "trip.com", 1);
        assert_eq!(booking_goal, trip.spec.goal);
    }
}

#[test]
fn families_are_mapped_and_blocked_coverage_is_not_runnable() {
    let expectations = [
        ("B1", TaskFamily::Search, true),
        ("T1", TaskFamily::Search, true),
        ("B2", TaskFamily::FreeCancellation, false),
        ("T2", TaskFamily::FreeCancellation, false),
        ("B3", TaskFamily::PriceSort, true),
        ("T3", TaskFamily::PriceSort, true),
    ];
    for (id, family, runnable) in expectations {
        let scenario = load(id);
        let live = scenario.live.as_ref().expect("live metadata");
        assert_eq!(live.family, family, "{id}");
        assert_eq!(scenario.runnable(), runnable, "{id}");
        if !runnable {
            assert_eq!(live.status, LiveStatus::Blocked, "{id}");
            assert!(live.status_reason.is_some(), "{id}");
        }
    }
}

#[test]
fn benchmark_bundles_load_with_answer_only_oracles() {
    for id in ["AB1", "AB2", "AB3", "AB4"] {
        let scenario = load(id);
        assert!(scenario.is_live(), "{id}");
        assert!(scenario.initial_url.starts_with("https://"), "{id}");
        assert!(scenario.steps.is_empty(), "{id} should be agent-driven");
        assert_eq!(scenario.spec.constraints.action_limit, 1000, "{id}");
        assert_eq!(scenario.spec.constraints.time_limit_s, 1800, "{id}");
        assert_eq!(scenario.spec.constraints.token_budget, 10_000_000, "{id}");
        let live = scenario.live.as_ref().expect("live metadata");
        assert_eq!(live.family, TaskFamily::BenchmarkAnswer, "{id}");
        assert_eq!(live.status, LiveStatus::Measurable, "{id}");
        assert!(live.status_reason.is_none(), "{id}");
        assert!(scenario.runnable(), "{id}");
        assert!(scenario.oracle.contains("answer"), "{id}");
        assert!(
            !serde_json::to_string(&scenario.spec)
                .expect("spec")
                .contains(&scenario.oracle),
            "{id} exposes its oracle"
        );
    }
}

#[test]
fn oracle_contracts_cover_the_declared_checks_without_naming_a_property() {
    let search = load("B1");
    assert!(search.oracle.contains("properties.length < 3"));
    assert!(search.oracle.contains("page?.location"));
    assert!(search.oracle.contains("page?.dates"));
    assert!(search.oracle.contains("page?.guests !== 2"));

    let cancellation = load("B2");
    assert!(cancellation.oracle.contains("free cancellation"));
    assert!(!cancellation.oracle.contains("Hilton"));

    let sorted = load("B3");
    assert!(sorted.oracle.contains("price_asc"));
    assert!(sorted.oracle.contains("sorted"));
}
