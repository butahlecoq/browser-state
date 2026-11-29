//! Three-valued logic for predicates.
//!
//! Predicates are evaluated under Kleene logic. In particular:
//!
//! - `NOT unknown` is `unknown`;
//! - `false AND unknown` is `false`;
//! - `true OR unknown` is `true`;
//! - every other combination involving `unknown` is `unknown`.
//!
//! A conclusive negative answer therefore requires complete coverage *and*
//! no unresolved candidates.

use core::fmt;
use serde::{Deserialize, Serialize};

/// A predicate result that can be true, false, or not determined.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Tri {
    /// The predicate holds.
    True,
    /// The predicate does not hold.
    False,
    /// The available facts do not determine the predicate.
    #[default]
    Unknown,
}

impl Tri {
    /// Kleene negation.
    #[must_use]
    pub const fn not(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }

    /// Kleene conjunction.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::False, _) | (_, Self::False) => Self::False,
            (Self::True, Self::True) => Self::True,
            _ => Self::Unknown,
        }
    }

    /// Kleene disjunction.
    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::True, _) | (_, Self::True) => Self::True,
            (Self::False, Self::False) => Self::False,
            _ => Self::Unknown,
        }
    }

    /// Whether the result is definitely true.
    #[must_use]
    pub const fn is_true(self) -> bool {
        matches!(self, Self::True)
    }

    /// Whether the result is definitely false.
    #[must_use]
    pub const fn is_false(self) -> bool {
        matches!(self, Self::False)
    }

    /// Whether the result is undetermined.
    #[must_use]
    pub const fn is_unknown(self) -> bool {
        matches!(self, Self::Unknown)
    }
}

impl From<bool> for Tri {
    fn from(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }
}

impl fmt::Display for Tri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::True => "true",
            Self::False => "false",
            Self::Unknown => "unknown",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Tri::{False, True, Unknown};
    use super::*;

    const VALUES: [Tri; 3] = [True, False, Unknown];

    #[test]
    fn negation_keeps_unknown() {
        assert_eq!(True.not(), False);
        assert_eq!(False.not(), True);
        assert_eq!(Unknown.not(), Unknown);
    }

    #[test]
    fn conjunction_matches_kleene() {
        let expected = [
            [True, False, Unknown],
            [False, False, False],
            [Unknown, False, Unknown],
        ];
        for (left_index, left) in VALUES.into_iter().enumerate() {
            for (right_index, right) in VALUES.into_iter().enumerate() {
                assert_eq!(
                    left.and(right),
                    expected[left_index][right_index],
                    "{left} AND {right}"
                );
            }
        }
    }

    #[test]
    fn disjunction_matches_kleene() {
        let expected = [
            [True, True, True],
            [True, False, Unknown],
            [True, Unknown, Unknown],
        ];
        for (left_index, left) in VALUES.into_iter().enumerate() {
            for (right_index, right) in VALUES.into_iter().enumerate() {
                assert_eq!(
                    left.or(right),
                    expected[left_index][right_index],
                    "{left} OR {right}"
                );
            }
        }
    }

    #[test]
    fn de_morgan_holds_for_defined_values() {
        for left in VALUES {
            for right in VALUES {
                assert_eq!(left.not().and(right.not()), left.or(right).not());
                assert_eq!(left.not().or(right.not()), left.and(right).not());
            }
        }
    }
}
