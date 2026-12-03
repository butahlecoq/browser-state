//! Reproducible task bundles and the scripted baseline runner.
//!
//! A bundle keeps the agent-facing task and the operator-only oracle in
//! separate files. The runner never places the oracle expression in the agent
//! context or in the agent view of a trace.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use state_engine::task::{OracleKind, TaskSpec, TaskSpecError};
use thiserror::Error;

/// One scripted action in the baseline policy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StepAction {
    /// Click the matching action.
    Click,
    /// Fill the matching field.
    Fill {
        /// Text to enter.
        text: String,
    },
    /// Press a key in the matching field.
    Press {
        /// Key value.
        key: String,
        /// Physical code.
        code: String,
    },
    /// Select an option.
    Select {
        /// Option value.
        value: String,
    },
}

/// One step of the deterministic baseline policy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Step {
    /// Accessible role of the target action.
    pub role: String,
    /// Accessible name of the target action.
    pub name: String,
    /// Action to perform.
    #[serde(flatten)]
    pub action: StepAction,
}

/// The shallow task family a live bundle measures.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskFamily {
    /// Search and report three visible hotels with prices.
    Search,
    /// Search with a free-cancellation constraint.
    FreeCancellation,
    /// Search sorted by lowest total price.
    PriceSort,
    /// Open a named section and report visible items with prices.
    CategoryList,
    /// Report the lowest-priced item in a section.
    PriceMin,
    /// Report up to three items at or below a named price.
    PriceFilter,
    /// Answer a benchmark information-synthesis question.
    BenchmarkAnswer,
}

/// Whether a live family can be measured with the current page coverage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveStatus {
    /// The facts the oracle needs are rendered on the reachable page.
    Measurable,
    /// A required fact is not rendered; the bundle must not be run as a
    /// success/failure comparison.
    Blocked,
    /// The page renders the facts but the flow is not stable enough to pair.
    Unstable,
}

impl LiveStatus {
    /// Whether a measured series may include this bundle.
    #[must_use]
    pub const fn runnable(self) -> bool {
        matches!(self, Self::Measurable)
    }
}

/// Operator-only metadata for a live task.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LiveMetadata {
    /// Site name, for reporting only. Engine code never branches on it.
    pub site: String,
    /// Shallow task family.
    pub family: TaskFamily,
    /// Locale pinned for the attempt.
    pub locale: String,
    /// Timezone used to resolve relative dates.
    pub timezone: String,
    /// Currency expectation, usually `site-default`.
    pub currency: String,
    /// Coverage status.
    pub status: LiveStatus,
    /// Why the status is not measurable, when it is not.
    pub status_reason: Option<String>,
}

impl LiveMetadata {
    /// Whether this family may enter a measured series.
    #[must_use]
    pub fn runnable(&self) -> bool {
        self.status.runnable()
    }
}

/// A task plus its resolved file references.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Scenario {
    /// The agent-facing task specification.
    pub spec: TaskSpec,
    /// Initial page, as a navigable URL.
    pub initial_url: String,
    /// Deterministic baseline policy.
    pub steps: Vec<Step>,
    /// Operator-only oracle expression.
    pub oracle: String,
    /// Operator-only reset check expression.
    pub reset_check: String,
    /// Directory the bundle was loaded from.
    pub directory: PathBuf,
    /// Operator-only live metadata, when this is a live bundle.
    pub live: Option<LiveMetadata>,
}

/// A task bundle could not be loaded or is inconsistent.
#[derive(Debug, Error)]
pub enum BundleError {
    /// A referenced file could not be read.
    #[error("could not read {path}: {source}")]
    Read {
        /// File path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A JSON file was malformed.
    #[error("could not parse {path}: {source}")]
    Json {
        /// File path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: serde_json::Error,
    },
    /// The task spec itself is invalid.
    #[error(transparent)]
    Spec(#[from] TaskSpecError),
    /// The bundle directory does not exist.
    #[error("task bundle directory {0} does not exist")]
    MissingDirectory(PathBuf),
    /// The baseline policy is empty.
    #[error("task {0} has no steps")]
    EmptyPolicy(String),
    /// A referenced expression file is empty.
    #[error("expression file {0} is empty")]
    EmptyExpression(PathBuf),
    /// The agent-facing goal contains the operator-only oracle.
    #[error("task goal contains the oracle expression")]
    OracleInGoal,
    /// Live metadata is incomplete.
    #[error("live bundle metadata is invalid: {0}")]
    LiveMetadata(String),
}

impl Scenario {
    /// Loads a bundle directory.
    ///
    /// `task.json` holds the [`TaskSpec`]; every reference is a path relative
    /// to the bundle. `setup.initial_state_ref` is an HTML file that becomes a
    /// `file:` URL. Oracle and reset-check files contain JavaScript expressions
    /// and are never given to an agent.
    pub fn load(directory: impl AsRef<Path>) -> Result<Self, BundleError> {
        let directory = directory.as_ref().to_path_buf();
        if !directory.is_dir() {
            return Err(BundleError::MissingDirectory(directory));
        }

        let spec: TaskSpec = read_json(&directory.join("task.json"))?;
        spec.validate()?;
        if spec.success_oracle.kind != OracleKind::Assertion {
            return Err(BundleError::Spec(TaskSpecError::UnsupportedOracle {
                kind: spec.success_oracle.kind,
            }));
        }

        let live_path = directory.join("live.json");
        let live = if live_path.is_file() {
            let live: LiveMetadata = read_json(&live_path)?;
            validate_live(&live)?;
            Some(live)
        } else {
            None
        };

        let initial_ref = &spec.setup.initial_state_ref;
        let initial_url =
            if initial_ref.starts_with("http://") || initial_ref.starts_with("https://") {
                initial_ref.clone()
            } else {
                let initial_path = directory.join(initial_ref);
                let initial_html =
                    fs::read_to_string(&initial_path).map_err(|source| BundleError::Read {
                        path: initial_path,
                        source,
                    })?;
                html_data_url(&initial_html)
            };

        let steps = if spec.constraints.allowed_actions_ref == "agent" {
            Vec::new()
        } else {
            let steps: Vec<Step> =
                read_json(&directory.join(&spec.constraints.allowed_actions_ref))?;
            if steps.is_empty() {
                return Err(BundleError::EmptyPolicy(spec.id));
            }
            steps
        };

        let oracle = read_expression(&directory.join(&spec.success_oracle.checks_ref))?;
        let reset_check = read_expression(&directory.join(&spec.reset.verification_ref))?;
        if spec.goal.contains(&oracle) {
            return Err(BundleError::OracleInGoal);
        }

        Ok(Self {
            spec,
            initial_url,
            steps,
            oracle,
            reset_check,
            directory,
            live,
        })
    }

    /// Whether this bundle is driven by an agent rather than a scripted policy.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Whether a measured series may include this bundle.
    #[must_use]
    pub fn runnable(&self) -> bool {
        self.live.as_ref().is_none_or(LiveMetadata::runnable)
    }
}

fn validate_live(live: &LiveMetadata) -> Result<(), BundleError> {
    let fields = [
        ("site", live.site.as_str()),
        ("locale", live.locale.as_str()),
        ("timezone", live.timezone.as_str()),
        ("currency", live.currency.as_str()),
    ];
    for (name, value) in fields {
        if value.trim().is_empty() {
            return Err(BundleError::LiveMetadata(format!("{name} is empty")));
        }
    }
    if !live.status.runnable()
        && live
            .status_reason
            .as_deref()
            .is_none_or(|reason| reason.trim().is_empty())
    {
        return Err(BundleError::LiveMetadata(
            "a non-measurable status needs a reason".to_owned(),
        ));
    }
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, BundleError> {
    let text = fs::read_to_string(path).map_err(|source| BundleError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| BundleError::Json {
        path: path.to_path_buf(),
        source,
    })
}

fn read_expression(path: &Path) -> Result<String, BundleError> {
    let text = fs::read_to_string(path).map_err(|source| BundleError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let expression = text.trim();
    if expression.is_empty() {
        return Err(BundleError::EmptyExpression(path.to_path_buf()));
    }
    Ok(expression.to_owned())
}

/// Encodes a local HTML fixture as a `data:` URL so a headless browser can open
/// it without a web server. Percent-encoding keeps it valid for `Page.navigate`.
fn html_data_url(html: &str) -> String {
    let mut encoded = String::with_capacity(html.len() * 3);
    for byte in html.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    format!("data:text/html;charset=utf-8,{encoded}")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write_bundle(directory: &Path) {
        fs::create_dir_all(directory).expect("bundle dir");
        fs::write(
            directory.join("task.json"),
            r#"{
                "id": "stage1-orders",
                "goal": "Approve order 1042",
                "setup": { "initial_state_ref": "initial.html" },
                "reset": {
                    "procedure_ref": "navigate-to-initial",
                    "verification_ref": "reset.js"
                },
                "success_oracle": {
                    "kind": "assertion",
                    "checks_ref": "oracle.js"
                },
                "constraints": {
                    "allowed_actions_ref": "steps.json",
                    "time_limit_s": 120,
                    "token_budget": 20000
                },
                "evaluation": {
                    "required_facts_ref": null,
                    "external_failure_rules_ref": null
                }
            }"#,
        )
        .expect("task");
        fs::write(directory.join("initial.html"), "<button>Approve</button>").expect("html");
        fs::write(
            directory.join("steps.json"),
            r#"[{"role":"button","name":"Approve","action":"click"}]"#,
        )
        .expect("steps");
        fs::write(
            directory.join("oracle.js"),
            "document.body.dataset.done === '1'",
        )
        .expect("oracle");
        fs::write(
            directory.join("reset.js"),
            "document.body.dataset.done !== '1'",
        )
        .expect("reset");
    }

    fn temp_bundle(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "browser-state-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ))
    }

    fn write_live_bundle(directory: &Path) {
        fs::create_dir_all(directory).expect("bundle dir");
        fs::write(
            directory.join("task.json"),
            r#"{
                "id": "T1",
                "goal": "On the example site, find a hotel in Ginza for 14 nights and report three with prices.",
                "setup": { "initial_state_ref": "https://example.test/" },
                "reset": {
                    "procedure_ref": "fresh-context",
                    "verification_ref": "reset.js"
                },
                "success_oracle": {
                    "kind": "assertion",
                    "checks_ref": "oracle.js"
                },
                "constraints": {
                    "allowed_actions_ref": "agent",
                    "time_limit_s": 300,
                    "token_budget": 20000
                },
                "evaluation": {
                    "required_facts_ref": null,
                    "external_failure_rules_ref": null
                }
            }"#,
        )
        .expect("task");
        fs::write(
            directory.join("live.json"),
            r#"{
                "site": "example",
                "family": "search",
                "locale": "en-US",
                "timezone": "Asia/Tokyo",
                "currency": "site-default",
                "status": "measurable",
                "status_reason": null
            }"#,
        )
        .expect("live");
        fs::write(directory.join("oracle.js"), "answer.properties.length >= 3").expect("oracle");
        fs::write(
            directory.join("reset.js"),
            "location.origin === 'https://example.test'",
        )
        .expect("reset");
    }

    #[test]
    fn loads_an_agent_driven_live_bundle_without_steps() {
        let directory = temp_bundle("live");
        write_live_bundle(&directory);

        let scenario = Scenario::load(&directory).expect("scenario");
        assert!(scenario.is_live());
        assert!(scenario.runnable());
        assert_eq!(scenario.initial_url, "https://example.test/");
        assert_eq!(scenario.steps, Vec::<Step>::new());
        assert_eq!(scenario.spec.constraints.time_limit_s, 300);
        let live = scenario.live.as_ref().expect("live metadata");
        assert_eq!(live.family, TaskFamily::Search);
        assert_eq!(live.timezone, "Asia/Tokyo");
        assert!(
            !serde_json::to_string(&scenario.spec)
                .unwrap()
                .contains("answer.properties")
        );

        fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn rejects_live_bundles_with_missing_or_leaked_operator_checks() {
        let directory = temp_bundle("live-missing");
        write_live_bundle(&directory);
        fs::write(directory.join("oracle.js"), "").expect("empty oracle");
        assert!(matches!(
            Scenario::load(&directory),
            Err(BundleError::EmptyExpression(_))
        ));
        fs::remove_dir_all(&directory).expect("cleanup");

        let directory = temp_bundle("live-reset");
        write_live_bundle(&directory);
        fs::write(directory.join("reset.js"), " ").expect("empty reset");
        assert!(matches!(
            Scenario::load(&directory),
            Err(BundleError::EmptyExpression(_))
        ));
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[test]
    fn rejects_an_oracle_that_appears_in_the_goal() {
        let directory = temp_bundle("live-leak");
        write_live_bundle(&directory);
        let goal = "answer.properties.length >= 3";
        let task = fs::read_to_string(directory.join("task.json"))
            .unwrap()
            .replace(
                "report three with prices.",
                &format!("report three with prices. {goal}"),
            );
        fs::write(directory.join("task.json"), task).unwrap();
        assert!(matches!(
            Scenario::load(&directory),
            Err(BundleError::OracleInGoal)
        ));
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[test]
    fn a_blocked_family_is_loaded_but_not_runnable() {
        let directory = temp_bundle("live-blocked");
        write_live_bundle(&directory);
        let live = fs::read_to_string(directory.join("live.json"))
            .unwrap()
            .replace(r#""status": "measurable""#, r#""status": "blocked""#)
            .replace(
                r#""status_reason": null"#,
                r#""status_reason": "the page does not render the badge""#,
            );
        fs::write(directory.join("live.json"), live).unwrap();

        let scenario = Scenario::load(&directory).expect("scenario");
        assert!(!scenario.runnable());
        assert_eq!(
            scenario.live.as_ref().expect("live").status,
            LiveStatus::Blocked
        );
        fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn loads_a_bundle_and_hides_operator_expressions() {
        let directory = std::env::temp_dir().join(format!(
            "browser-state-bundle-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        write_bundle(&directory);

        let scenario = Scenario::load(&directory).expect("scenario");
        assert!(scenario.initial_url.starts_with("data:text/html"));
        assert_eq!(scenario.steps.len(), 1);
        assert_eq!(scenario.oracle, "document.body.dataset.done === '1'");
        assert!(!scenario.initial_url.contains("dataset.done"));

        let agent = serde_json::to_string(&scenario.spec).expect("serialize spec");
        assert!(!agent.contains("dataset.done"));

        fs::remove_dir_all(directory).expect("cleanup");
    }
}
