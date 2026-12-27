// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use super::*;
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Candidate {
    target: &'static str,
    base: &'static str,
    head: &'static str,
    tree: &'static str,
}

#[test]
fn both_targets_fail_closed_on_unavailable_or_malformed_evidence() {
    for target in TARGETS {
        for rules in [
            None,
            Some(""),
            Some("unknown"),
            Some("strict garbage queue"),
        ] {
            assert_eq!(inspect(target, Some("User"), rules).code(), 1);
        }
        assert_eq!(
            inspect(target, None, Some("strict true queue false")).code(),
            1
        );
    }
}

#[test]
fn strict_checks_and_queue_presence_do_not_prove_candidate_identity() {
    for target in TARGETS {
        for rules in [
            "strict false queue false",
            "strict true queue false",
            "strict true queue true",
        ] {
            let result = inspect(target, Some("User"), Some(rules));
            assert_eq!(result.code(), 2);
            assert!(result.message.contains(target));
            assert!(result.message.contains("base"));
            assert!(result.message.contains("head"));
        }
    }
}

#[test]
fn strict_plus_head_pin_does_not_detect_every_base_advance() {
    // Model the documented predicates, without attempting any merge.
    let head_ancestry = ["b", "intermediate", "h"];
    for target in TARGETS {
        let checked = Candidate {
            target,
            base: "b",
            head: "h",
            tree: "t",
        };
        let strict_and_pinned = |current: Candidate| {
            current.target == checked.target
                && current.head == checked.head
                && head_ancestry.contains(&current.base)
        };
        assert!(strict_and_pinned(checked));
        assert!(!strict_and_pinned(Candidate {
            head: "replacement",
            ..checked
        }));
        assert!(!strict_and_pinned(Candidate {
            base: "divergent",
            ..checked
        }));
        let advanced = Candidate {
            base: "intermediate",
            ..checked
        };
        assert!(strict_and_pinned(advanced));
        assert_ne!(advanced, checked);
        assert_eq!(advanced.tree, checked.tree);
    }
}
