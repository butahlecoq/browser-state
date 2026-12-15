//! Bounded assertions over projected entities. No browser access or dispatch.
use crate::coverage::Coverage;
use crate::logic::Tri;
use crate::projection::{Entity, EntityId, FactValue, Projection};
use crate::query::{Predicate, evaluate};
use serde::{Deserialize, Serialize};

mod dependencies;
pub use dependencies::DependencyHistory;

/// Checked expression, limited before evaluation or action dispatch.
#[derive(Debug)]
pub struct Expectation(Expr);

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Expr {
    And {
        args: Vec<Self>,
    },
    Or {
        args: Vec<Self>,
    },
    Not {
        arg: Box<Self>,
    },
    Exists(Filter),
    Count {
        at_least: usize,
        filter: Filter,
    },
    Enabled {
        entity: u32,
    },
    Visible {
        entity: u32,
    },
    SameValue {
        entity: u32,
        other: u32,
    },
    Equals {
        entity: u32,
        field: String,
        value: Scalar,
    },
    Contains {
        entity: u32,
        field: String,
        value: String,
    },
    Changed {
        entity: u32,
        field: String,
    },
    Unchanged {
        entity: u32,
        field: String,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    #[serde(default, deserialize_with = "filter_string")]
    role: Option<String>,
    #[serde(default, deserialize_with = "filter_string")]
    name: Option<String>,
    #[serde(default, deserialize_with = "filter_string")]
    text: Option<String>,
}

fn filter_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Scalar {
    Text(String),
    Bool(bool),
    Number(i64),
}

/// Result and depth-first leaf witnesses. Counts are observed lower bounds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Verdict {
    /// Kleene truth of the whole expression.
    pub result: Tri,
    basis: Basis,
    leaves: Vec<Witness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    obligations: Option<Obligations>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct Obligations {
    prior_true: Vec<usize>,
    conflicts: Vec<usize>,
    gaps: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Basis {
    Decisive(Vec<usize>),
    Unresolved {
        #[serde(skip_serializing_if = "Vec::is_empty")]
        baseline: Vec<usize>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        observation: Vec<usize>,
    },
    Unavailable,
}

// One bit per leaf in the bounded expression. Keep a single decisive
// branch, or every still-relevant unknown when neither side decides.
struct Evidence {
    truth: Tri,
    selected: u16,
    blocked: u16,
}

impl Evidence {
    fn combine(self, other: Self, conjunction: bool) -> Self {
        let truth = if conjunction {
            self.truth.and(other.truth)
        } else {
            self.truth.or(other.truth)
        };
        let decisive = Tri::from(!conjunction);
        if self.truth == decisive {
            return self;
        }
        if other.truth == decisive {
            return other;
        }
        let keep = |part: &Self| {
            if part.truth == truth {
                part.selected
            } else {
                0
            }
        };
        Self {
            truth,
            selected: keep(&self) | keep(&other),
            blocked: self.blocked | other.blocked,
        }
    }

    fn basis(&self) -> Basis {
        let indices = |mask: u16| (0..16).filter(|i| mask & (1 << i) != 0).collect();
        if self.truth.is_unknown() {
            Basis::Unresolved {
                baseline: indices(self.selected & self.blocked),
                observation: indices(self.selected & !self.blocked),
            }
        } else {
            Basis::Decisive(indices(self.selected))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Witness {
    result: Tri,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entity: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    matched: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unresolved: Option<usize>,
}

impl Expectation {
    /// Reject excessive or malformed expressions, including vacuous tests.
    pub fn parse(input: &serde_json::Value) -> Result<Self, String> {
        let encoded = serde_json::to_string(input).map_err(|e| e.to_string())?;
        if encoded.len() > 4096 {
            return Err("expect exceeds 4096 bytes".into());
        }
        let expr: Expr =
            serde_json::from_str(&encoded).map_err(|e| format!("invalid expect: {e}"))?;
        if !expr.valid(1, &mut 16) {
            return Err(
                "expect needs 1..16 nodes, depth <= 6, nonempty filters, fields and operands"
                    .into(),
            );
        }
        Ok(Self(expr))
    }

    /// Check a fresh observation, optionally binding entity IDs in an earlier
    /// observation. The caller must enforce connection and capture continuity.
    #[must_use]
    pub fn check(
        &self,
        before: Option<&Projection>,
        after: &Projection,
        coverage: Coverage,
    ) -> Verdict {
        if matches!(coverage, Coverage::Unsupported | Coverage::Unobserved) {
            return Verdict {
                result: Tri::Unknown,
                basis: Basis::Unavailable,
                leaves: Vec::new(),
                obligations: None,
            };
        }
        let mut leaves = Vec::new();
        let result = self.0.eval(
            &Context {
                before,
                after,
                coverage,
            },
            &mut leaves,
        );
        Verdict {
            result: result.truth,
            basis: result.basis(),
            obligations: before.and_then(|prior| self.obligations(prior, &leaves)),
            leaves,
        }
    }

    // Only independent point properties have the same question at both
    // endpoints. Never treat a disjunct or a relative change as a requirement.
    fn obligations(&self, prior: &Projection, leaves: &[Witness]) -> Option<Obligations> {
        let Expr::And { args } = &self.0 else {
            return None;
        };
        let mut report = Obligations::default();
        for (i, arg) in args.iter().enumerate() {
            let id = match arg {
                Expr::Visible { entity }
                | Expr::Enabled { entity }
                | Expr::Equals { entity, .. }
                | Expr::Contains { entity, .. } => EntityId::new(*entity),
                _ => return None,
            };
            if prior
                .entity(id)
                .is_some_and(|e| arg.point_property(e) == Ok(true))
            {
                report.prior_true.push(i);
            }
            match leaves[i].result {
                Tri::False => report.conflicts.push(i),
                Tri::Unknown => report.gaps.push(i),
                Tri::True => {}
            }
        }
        Some(report)
    }

    /// False only when no future sample can establish truth against this
    /// immutable baseline. This is a reachability bound, not a verdict.
    #[must_use]
    pub fn can_satisfy(&self, baseline: &Projection) -> bool {
        self.0.possible(baseline, true)
    }
}

struct Context<'a> {
    before: Option<&'a Projection>,
    after: &'a Projection,
    coverage: Coverage,
}

impl<'a> Context<'a> {
    fn resolve(&self, id: EntityId) -> Result<(&'a Entity, &'a Entity), &'static str> {
        let original = self
            .before
            .unwrap_or(self.after)
            .entity(id)
            .ok_or("unknown_entity")?;
        let current = if self.before.is_some() {
            self.after
                .entities
                .iter()
                .find(|e| e.node_ref == original.node_ref && e.role == original.role)
                .ok_or("target_unavailable")?
        } else {
            original
        };
        Ok((original, current))
    }
}

impl Expr {
    // Unknown can establish neither polarity. A future query or a property
    // of an existing owner may change, even if the owner is absent now.
    fn possible(&self, base: &Projection, want: bool) -> bool {
        match self {
            Self::Not { arg } => arg.possible(base, !want),
            Self::And { args } | Self::Or { args } => {
                if matches!(self, Self::And { .. }) == want {
                    args.iter().all(|arg| arg.possible(base, want))
                } else {
                    args.iter().any(|arg| arg.possible(base, want))
                }
            }
            Self::Exists(_) | Self::Count { .. } => true,
            Self::SameValue { entity, other } => [entity, other]
                .into_iter()
                .all(|id| base.entity(EntityId::new(*id)).is_some()),
            Self::Changed { entity, field } | Self::Unchanged { entity, field } => base
                .entity(EntityId::new(*entity))
                .is_some_and(|e| scalar(e, field).is_ok()),
            Self::Enabled { entity }
            | Self::Visible { entity }
            | Self::Equals { entity, .. }
            | Self::Contains { entity, .. } => base.entity(EntityId::new(*entity)).is_some(),
        }
    }

    fn valid(&self, depth: usize, remaining: &mut usize) -> bool {
        if depth > 6 || *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        match self {
            Self::And { args } | Self::Or { args } => {
                !args.is_empty() && args.iter().all(|arg| arg.valid(depth + 1, remaining))
            }
            Self::Not { arg } => arg.valid(depth + 1, remaining),
            Self::SameValue { entity, other } => entity != other,
            Self::Count { at_least: 0, .. } => false,
            Self::Exists(f) | Self::Count { filter: f, .. } => {
                let values = [&f.role, &f.name, &f.text];
                values.iter().any(|v| v.is_some())
                    && values.into_iter().flatten().all(|s| !s.trim().is_empty())
            }
            Self::Contains { field, value, .. } => !field.trim().is_empty() && !value.is_empty(),
            Self::Equals { field, .. }
            | Self::Changed { field, .. }
            | Self::Unchanged { field, .. } => !field.trim().is_empty(),
            Self::Visible { .. } | Self::Enabled { .. } => true,
        }
    }

    fn eval(&self, ctx: &Context<'_>, leaves: &mut Vec<Witness>) -> Evidence {
        let mut witness = Witness {
            result: Tri::Unknown,
            reason: None,
            entity: None,
            matched: None,
            unresolved: None,
        };
        let result = match self {
            Self::And { args } | Self::Or { args } => {
                let conjunction = matches!(self, Self::And { .. });
                return args
                    .iter()
                    .map(|arg| arg.eval(ctx, leaves))
                    .reduce(|a, b| a.combine(b, conjunction))
                    .expect("validated nonempty operands");
            }
            Self::Not { arg } => {
                let child = arg.eval(ctx, leaves);
                return Evidence {
                    truth: child.truth.not(),
                    ..child
                };
            }
            Self::Exists(filter) => filter.threshold(ctx, 1, &mut witness),
            Self::Count { at_least, filter } => filter.threshold(ctx, *at_least, &mut witness),
            Self::SameValue { entity, other } => ctx.same_value(*entity, *other),
            Self::Visible { entity }
            | Self::Enabled { entity }
            | Self::Equals { entity, .. }
            | Self::Contains { entity, .. }
            | Self::Changed { entity, .. }
            | Self::Unchanged { entity, .. } => {
                self.property(ctx, EntityId::new(*entity), &mut witness)
            }
        };
        match result {
            Ok(value) => witness.result = Tri::from(value),
            Err(reason) => witness.reason = Some(reason),
        }
        let truth = witness.result;
        let selected = 1 << leaves.len();
        let blocked = truth.is_unknown()
            && ((ctx.before.is_none()
                && matches!(self, Self::Changed { .. } | Self::Unchanged { .. }))
                || !self.possible(ctx.before.unwrap_or(ctx.after), true));
        leaves.push(witness);
        Evidence {
            truth,
            selected,
            blocked: if blocked { selected } else { 0 },
        }
    }

    fn property(
        &self,
        ctx: &Context<'_>,
        id: EntityId,
        witness: &mut Witness,
    ) -> Result<bool, &'static str> {
        let (original, entity) = ctx.resolve(id)?;
        witness.entity = Some(entity.id.get());
        if let Self::Changed { field, .. } | Self::Unchanged { field, .. } = self {
            ctx.before.ok_or("no_baseline")?;
            let a = scalar(original, field)?;
            let b = scalar(entity, field)?;
            if std::mem::discriminant(a) != std::mem::discriminant(b) {
                return Err("type_mismatch");
            }
            return Ok((a == b) == matches!(self, Self::Unchanged { .. }));
        }
        self.point_property(entity)
    }

    fn point_property(&self, entity: &Entity) -> Result<bool, &'static str> {
        match self {
            Self::Visible { .. } => match scalar(entity, "visibility")? {
                FactValue::Text(v) if matches!(v.as_str(), "visible" | "hidden") => {
                    Ok(v == "visible")
                }
                _ => Err("visibility_unknown"),
            },
            Self::Enabled { .. } => match scalar(entity, "disabled")? {
                FactValue::Bool(v) => Ok(!v),
                _ => Err("disabled_unknown"),
            },
            Self::Equals { field, value, .. } => match (scalar(entity, field)?, value) {
                (FactValue::Text(a), Scalar::Text(b)) => Ok(a == b),
                (FactValue::Bool(a), Scalar::Bool(b)) => Ok(a == b),
                (FactValue::Number(a), Scalar::Number(b)) => Ok(a == b),
                _ => Err("type_mismatch"),
            },
            Self::Contains { field, value, .. } => match scalar(entity, field)? {
                FactValue::Text(s) => Ok(s.contains(value)),
                _ => Err("type_mismatch"),
            },
            _ => unreachable!("only property tests reach this method"),
        }
    }
}

fn scalar<'a>(entity: &'a Entity, field: &str) -> Result<&'a FactValue, &'static str> {
    if field == "value" && entity.current_value().is_none() {
        return Err("value_unavailable");
    }
    match entity.facts.get(field).map(|f| &f.value) {
        Some(v @ (FactValue::Text(_) | FactValue::Bool(_) | FactValue::Number(_))) => Ok(v),
        _ => Err("fact_unavailable"),
    }
}

impl Filter {
    fn threshold(
        &self,
        ctx: &Context<'_>,
        minimum: usize,
        witness: &mut Witness,
    ) -> Result<bool, &'static str> {
        let predicates = [
            self.role.clone().map(|value| Predicate::Role { value }),
            self.name
                .clone()
                .map(|value| Predicate::NameContains { value }),
            self.text
                .clone()
                .map(|value| Predicate::TextContains { value }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let predicate = Predicate::And { predicates };
        let (mut matched, mut unresolved) = (0, 0);
        for entity in &ctx.after.entities {
            match evaluate(ctx.after, entity, &predicate) {
                Tri::True => {
                    matched += 1;
                    witness.entity.get_or_insert(entity.id.get());
                }
                Tri::Unknown => unresolved += 1,
                Tri::False => {}
            }
        }
        witness.matched = Some(matched);
        witness.unresolved = Some(unresolved);
        if matched >= minimum {
            Ok(true)
        } else if !ctx.coverage.is_complete() {
            Err("partial_scope")
        } else if unresolved > 0 {
            Err("unresolved_candidates")
        } else {
            Ok(false)
        }
    }
}
