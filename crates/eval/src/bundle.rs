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

        let initial_path = directory.join(&spec.setup.initial_state_ref);
        let initial_html =
            fs::read_to_string(&initial_path).map_err(|source| BundleError::Read {
                path: initial_path,
                source,
            })?;
        let initial_url = html_data_url(&initial_html);

        let steps: Vec<Step> = read_json(&directory.join(&spec.constraints.allowed_actions_ref))?;
        if steps.is_empty() {
            return Err(BundleError::EmptyPolicy(spec.id));
        }

        let oracle = read_expression(&directory.join(&spec.success_oracle.checks_ref))?;
        let reset_check = read_expression(&directory.join(&spec.reset.verification_ref))?;

        Ok(Self {
            spec,
            initial_url,
            steps,
            oracle,
            reset_check,
            directory,
        })
    }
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
        return Err(BundleError::Json {
            path: path.to_path_buf(),
            source: serde_json::Error::io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "expression file is empty",
            )),
        });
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
