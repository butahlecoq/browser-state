//! Task definitions and isolated oracle references.
//!
//! A `TaskSpec` contains references, not oracle values. The oracle lives in a
//! separate store and is never placed in the agent context.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A reproducible evaluation task.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TaskSpec {
    /// Caller-provided task id.
    pub id: String,
    /// User-supplied goal.
    pub goal: String,
    /// How to reach the initial state.
    pub setup: SetupSpec,
    /// How to restore and verify that state.
    pub reset: ResetSpec,
    /// How success is judged.
    pub success_oracle: OracleSpec,
    /// Time and action boundaries.
    pub constraints: Constraints,
    /// Optional evaluation annotations.
    pub evaluation: EvaluationSpec,
}

/// Initial-state acquisition.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SetupSpec {
    /// Reference to a stored initial state.
    pub initial_state_ref: String,
}

/// Reset procedure and its verification.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ResetSpec {
    /// Reference to the restore procedure.
    pub procedure_ref: String,
    /// Reference to the initial-state checks.
    pub verification_ref: String,
}

/// Success judgement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OracleSpec {
    /// Assertion or manual review.
    pub kind: OracleKind,
    /// Reference to observable checks or the review form.
    pub checks_ref: String,
}

/// How success is judged.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OracleKind {
    /// Automated assertion over observable state.
    Assertion,
    /// Manual review by the operator.
    ManualReview,
}

/// Task boundaries.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Constraints {
    /// Reference to allowed actions, or `agent` for an agent-driven task.
    pub allowed_actions_ref: String,
    /// Wall-clock limit.
    pub time_limit_s: u64,
    /// Token budget for the run.
    pub token_budget: u64,
    /// Maximum dispatched actions.
    #[serde(default = "default_action_limit")]
    pub action_limit: u64,
}

/// Default action limit for tasks whose bundle predates the field.
fn default_action_limit() -> u64 {
    12
}

/// Optional hidden annotations and external-failure rules.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct EvaluationSpec {
    /// Required facts, when annotated.
    pub required_facts_ref: Option<String>,
    /// External-failure rules declared before the run.
    pub external_failure_rules_ref: Option<String>,
}

/// A task definition that cannot be run.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TaskSpecError {
    /// A required field is empty.
    #[error("task field {field} is empty")]
    EmptyField {
        /// Field name.
        field: &'static str,
    },
    /// A budget is zero.
    #[error("task budget {field} must be positive")]
    ZeroBudget {
        /// Field name.
        field: &'static str,
    },
    /// The runner does not implement this oracle kind.
    #[error("oracle kind {kind:?} is not supported by this runner")]
    UnsupportedOracle {
        /// Requested kind.
        kind: OracleKind,
    },
}

impl TaskSpec {
    /// Validates references and budgets. It never reads oracle values.
    pub fn validate(&self) -> Result<(), TaskSpecError> {
        let fields = [
            ("id", self.id.as_str()),
            ("goal", self.goal.as_str()),
            (
                "setup.initial_state_ref",
                self.setup.initial_state_ref.as_str(),
            ),
            ("reset.procedure_ref", self.reset.procedure_ref.as_str()),
            (
                "reset.verification_ref",
                self.reset.verification_ref.as_str(),
            ),
            (
                "success_oracle.checks_ref",
                self.success_oracle.checks_ref.as_str(),
            ),
            (
                "constraints.allowed_actions_ref",
                self.constraints.allowed_actions_ref.as_str(),
            ),
        ];
        for (field, value) in fields {
            if value.trim().is_empty() {
                return Err(TaskSpecError::EmptyField { field });
            }
        }
        if self.constraints.time_limit_s == 0 {
            return Err(TaskSpecError::ZeroBudget {
                field: "constraints.time_limit_s",
            });
        }
        if self.constraints.token_budget == 0 {
            return Err(TaskSpecError::ZeroBudget {
                field: "constraints.token_budget",
            });
        }
        if self.constraints.action_limit == 0 {
            return Err(TaskSpecError::ZeroBudget {
                field: "constraints.action_limit",
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> TaskSpec {
        TaskSpec {
            id: "orders-status".to_owned(),
            goal: "Find order 1042 and report its status".to_owned(),
            setup: SetupSpec {
                initial_state_ref: "fixtures/orders-initial".to_owned(),
            },
            reset: ResetSpec {
                procedure_ref: "fixtures/orders-reset".to_owned(),
                verification_ref: "fixtures/orders-checks".to_owned(),
            },
            success_oracle: OracleSpec {
                kind: OracleKind::Assertion,
                checks_ref: "oracle/orders-status".to_owned(),
            },
            constraints: Constraints {
                allowed_actions_ref: "tasks/orders-allowed".to_owned(),
                time_limit_s: 120,
                token_budget: 20_000,
                action_limit: 12,
            },
            evaluation: EvaluationSpec {
                required_facts_ref: None,
                external_failure_rules_ref: Some("tasks/external-rules".to_owned()),
            },
        }
    }

    #[test]
    fn valid_task_references_only() {
        assert_eq!(spec().validate(), Ok(()));
    }

    #[test]
    fn rejects_empty_references_and_zero_budgets() {
        let mut task = spec();
        task.id.clear();
        assert_eq!(
            task.validate(),
            Err(TaskSpecError::EmptyField { field: "id" })
        );

        let mut task = spec();
        task.constraints.time_limit_s = 0;
        assert_eq!(
            task.validate(),
            Err(TaskSpecError::ZeroBudget {
                field: "constraints.time_limit_s"
            })
        );
    }
}
