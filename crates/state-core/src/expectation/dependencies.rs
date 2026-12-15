//! Sampled equality, not provenance or permission to write.
use super::{Context, Entity, EntityId, Expectation, Expr, FactValue, Tri, Verdict};
use serde::{Serialize, Serializer};

fn restricted(entity: &Entity) -> bool {
    matches!(entity.facts.get("type").map(|fact| &fact.value),
        Some(FactValue::Text(kind)) if ["password", "file", "hidden"].iter()
            .any(|ty| kind.eq_ignore_ascii_case(ty)))
}

impl Context<'_> {
    pub(super) fn same_value(&self, entity: u32, other: u32) -> Result<bool, &'static str> {
        let read = |id| {
            let (original, current) = self.resolve(EntityId::new(id))?;
            if restricted(original) || restricted(current) {
                return Err("value_unavailable");
            }
            let (value, _) = current.current_value().ok_or("value_unavailable")?;
            Ok((current.node_ref, value))
        };
        let (left, a) = read(entity)?;
        let (right, b) = read(other)?;
        if left == right {
            return Err("same_control");
        }
        Ok(a == b)
    }
}

/// Two sticky bits per monitored leaf; the leaf mask belongs to the expression.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DependencyHistory {
    #[serde(serialize_with = "indices")]
    leaves: u16,
    #[serde(serialize_with = "indices")]
    conflicts: u16,
    #[serde(serialize_with = "indices")]
    gaps: u16,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde serialize_with borrows the field"
)]
fn indices<S: Serializer>(bits: &u16, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq((0..16).filter(|i| bits & (1 << i) != 0))
}

impl Expectation {
    /// Track raw equality leaves, including under negation and disjunction.
    #[must_use]
    pub fn dependencies(&self) -> Option<DependencyHistory> {
        fn visit(expr: &Expr, index: &mut usize, mask: &mut u16) {
            match expr {
                Expr::And { args } | Expr::Or { args } => {
                    for child in args {
                        visit(child, index, mask);
                    }
                }
                Expr::Not { arg } => visit(arg, index, mask),
                _ => {
                    if matches!(expr, Expr::SameValue { .. }) {
                        *mask |= 1 << *index;
                    }
                    *index += 1;
                }
            }
        }
        let mut history = DependencyHistory::default();
        visit(&self.0, &mut 0, &mut history.leaves);
        (history.leaves != 0).then_some(history)
    }
}

impl DependencyHistory {
    /// Add one verdict for this expression. Missing evidence is never skipped.
    pub fn sample(&mut self, verdict: Option<&Verdict>) {
        let mut remaining = self.leaves;
        while remaining != 0 {
            let i = remaining.trailing_zeros();
            let bit = 1 << i;
            match verdict
                .and_then(|v| v.leaves.get(i as usize))
                .map(|leaf| leaf.result)
            {
                Some(Tri::True) => {}
                Some(Tri::False) => self.conflicts |= bit,
                Some(Tri::Unknown) | None => self.gaps |= bit,
            }
            remaining &= !bit;
        }
    }
}
