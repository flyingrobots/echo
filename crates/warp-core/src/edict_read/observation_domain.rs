// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Whether a bounded-read program's requirements are inside ruling C015's
//! domain, rule D4: each requirement is one `==` comparison.
//!
//! C015 refuses a program outside the domain at installation. Installation
//! does not check D4 yet (flyingrobots/echo#1052 brings the domain check), so
//! the admitted evaluator applies this one rule before it reads anything: a
//! requirement outside D4 has no Ambyte translation and no price.

use super::model::{Instruction, Program};
use crate::edict_pure::model::{Comparison, Predicate};

/// Whether `predicate` is one `compare` with `op` `==` (C015 D4).
pub(super) fn one_equality(predicate: &Predicate) -> bool {
    matches!(
        predicate,
        Predicate::Compare {
            op: Comparison::Equal,
            ..
        }
    )
}

/// Whether every requirement of `program` is inside D4.
pub(super) fn requirements_inside_d4(program: &Program) -> bool {
    program
        .instructions
        .iter()
        .all(|instruction| match instruction {
            Instruction::Require { predicate, .. } => one_equality(predicate),
            Instruction::Read(_) | Instruction::Let { .. } => true,
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic, reason = "test fixtures fail loudly")]
    use super::*;
    use crate::edict_pure::model::{Comparison, Expr, Predicate};

    fn compare(op: Comparison) -> Predicate {
        Predicate::Compare {
            op,
            left: Expr::Local("read".to_owned()),
            right: Expr::Local("expected".to_owned()),
        }
    }

    /// C015 D4: a requirement is inside the domain only as one `compare`
    /// with `op` `==`. `not`, `all` and `any`, which the requirement parser
    /// accepts, and any other comparison operator are outside it. No
    /// compiler-produced package with such a requirement exists in Echo's
    /// fixtures, so this is pinned on the decoded predicate.
    #[test]
    fn only_one_equality_comparison_is_inside_d4() {
        assert!(one_equality(&compare(Comparison::Equal)));
        for (label, predicate) in [
            ("!=", compare(Comparison::NotEqual)),
            ("<=", compare(Comparison::LessOrEqual)),
            ("not", Predicate::Not(Box::new(compare(Comparison::Equal)))),
            ("all", Predicate::All(vec![compare(Comparison::Equal)])),
            ("any", Predicate::Any(vec![compare(Comparison::Equal)])),
        ] {
            assert!(!one_equality(&predicate), "{label}");
        }
    }
}
