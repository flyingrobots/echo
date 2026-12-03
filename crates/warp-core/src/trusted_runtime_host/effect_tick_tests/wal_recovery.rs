// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1227: an effect Action on a host with a runtime WAL is
//! recorded, and a fresh host reopening the WAL recovers exactly its
//! committed state and outcome, without applying it twice. The kill points
//! match the fixed-operation atom-write proof (jedit#420): after durable
//! acceptance and before the Tick, and after the Tick.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static WAL_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh filesystem WAL directory under the system temporary directory.
fn wal_dir(label: &str) -> std::path::PathBuf {
    let ordinal = WAL_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "echo-effect-wal-{}-{ordinal}-{label}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("the WAL directory is creatable");
    path
}

/// The writer before the kill: the profiled link package installed on a
/// filesystem WAL, and one effect Action durably accepted.
fn accepted(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey, Hash) {
    let (mut host, head, installed) = host_on(Some(TrustedRuntimeWalConfig::filesystem(dir)));
    let bytes = invocation(&host, head, &installed);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted")
        .submission_id;
    (host, head, submission)
}

/// A fresh host on the same initial state, with nothing installed, that
/// reopens the WAL at `dir`.
fn reopen(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey) {
    bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir)))
}

fn link_count(host: &TrustedRuntimeHost, head: WriterHeadKey) -> usize {
    root_store(host, head)
        .edges_from(&FROM)
        .filter(|edge| edge.id == new_edge())
        .count()
}

/// Kill after the Tick: the fresh host recovers the committed outcome, its
/// charge and observation, the same commit, and the graph with one link.
/// Another Tick applies nothing.
#[test]
fn a_committed_effect_recovers_in_a_fresh_host() {
    let dir = wal_dir("committed");
    let (outcome, after, submission, head) = {
        let (mut host, head, submission) = accepted(&dir);
        host.tick_once().expect("the Tick runs");
        let outcome = effect_outcome(&host, &submission);
        assert!(
            matches!(outcome.arm(), EchoOperationEffectArmV1::Committed { .. }),
            "the effect commits on a WAL host: {outcome:?}"
        );
        let after = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis");
        (outcome, after, submission, head)
    };

    let (mut fresh, fresh_head) = reopen(&dir);
    assert_eq!(fresh_head, head);
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    let basis = fresh
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(basis.state_root(), after.state_root());
    assert_eq!(basis.commit_id(), after.commit_id());
    assert_eq!(basis.worldline_tick(), after.worldline_tick());
    assert_eq!(link_count(&fresh, head), 1);

    fresh.tick_once().expect("an idle Tick runs");
    assert_eq!(link_count(&fresh, head), 1, "never applied twice");
    assert_eq!(
        fresh
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis")
            .worldline_tick(),
        after.worldline_tick()
    );
}

/// Kill after durable acceptance, before the Tick: the fresh host holds the
/// Action pending, re-admits it, and its Tick commits it exactly once, to
/// the same outcome the uninterrupted writer reaches.
#[test]
fn an_accepted_effect_commits_once_after_a_restart() {
    let dir = wal_dir("accepted");
    let (submission, head) = {
        let (_host, head, submission) = accepted(&dir);
        (submission, head)
    };
    let reference = {
        let (mut host, _, submission) = accepted(&wal_dir("reference"));
        host.tick_once().expect("the Tick runs");
        effect_outcome(&host, &submission)
    };

    let (mut fresh, _) = reopen(&dir);
    assert!(fresh.echo_operation_action_outcome_v1(&submission).is_none());
    fresh.tick_once().expect("the Tick runs");
    let outcome = effect_outcome(&fresh, &submission);
    assert_eq!(outcome.arm(), reference.arm());
    assert_eq!(outcome.charge(), reference.charge());
    assert_eq!(link_count(&fresh, head), 1);
    drop(fresh);

    // And that commit itself survives a second restart.
    let (again, _) = reopen(&dir);
    assert_eq!(effect_outcome(&again, &submission), outcome);
    assert_eq!(link_count(&again, head), 1);
}

/// A refused effect (an over-budget, stale or violated arm) is terminal
/// in the WAL too: the stale refusal survives a restart and is not
/// re-decided.
#[test]
fn a_refused_stale_effect_recovers_terminal() {
    let dir = wal_dir("stale");
    let (first, second, head) = {
        let (mut host, head, installed) =
            host_on(Some(TrustedRuntimeWalConfig::filesystem(&dir)));
        let one = invocation_with_steps(&host, head, &installed, 16_384);
        let two = invocation_with_steps(&host, head, &installed, 16_383);
        let mut ids = Vec::new();
        for bytes in [one, two] {
            let envelope =
                echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                    .unwrap();
            ids.push(
                host.app()
                    .submit_intent_with_runtime_wal_ack(envelope)
                    .expect("durably submitted")
                    .submission_id,
            );
        }
        host.tick_once().expect("the first Tick");
        host.tick_once().expect("the second Tick");
        let first = effect_outcome(&host, &ids[0]);
        let second = effect_outcome(&host, &ids[1]);
        assert!(matches!(
            second.arm(),
            EchoOperationEffectArmV1::RefusedStale { .. }
        ));
        ((ids[0], first), (ids[1], second), head)
    };
    let (fresh, _) = reopen(&dir);
    assert_eq!(effect_outcome(&fresh, &first.0), first.1);
    assert_eq!(effect_outcome(&fresh, &second.0), second.1);
    assert_eq!(link_count(&fresh, head), 1);
}
