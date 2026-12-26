// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

use super::*;
use std::cell::Cell;
use warp_core::scoped_history::{
    Aperture, Classification, Coverage, Decision, Disclosure, Grant, Head, HistoryError,
    HistoryLaw, Limits, Observer, ScopedHistory, View, ROW_BYTES,
};
use warp_core::{CausalReceiptHistoryDirection as Direction, InstalledInvocationEvidence};

const ALPHA: Aperture = Aperture([1; 32]);
const BETA: Aperture = Aperture([2; 32]);
const ALICE: Observer = Observer([3; 32]);
const BOB: Observer = Observer([4; 32]);
const BETA_VARS: &[u8] = b"doc=beta;range=0..5;text=secret";

struct Law(Cell<Option<Grant>>);

impl HistoryLaw for Law {
    fn authorize(&self, observer: Observer, view: &View) -> Option<Grant> {
        match (observer, view.aperture) {
            (ALICE, ALPHA) | (BOB, BETA) => self.0.get(),
            _ => None,
        }
    }

    fn classify(
        &self,
        contract: Option<&InstalledInvocationEvidence>,
        intent: &[u8],
    ) -> Classification {
        let Ok((op, vars)) = echo_wasm_abi::unpack_intent_v1(intent) else {
            return Classification::Unknown;
        };
        if contract
            .and_then(InstalledInvocationEvidence::legacy_contract)
            .filter(|c| {
                c.schema_sha256_hex == SCHEMA_SHA256_HEX && c.artifact_hash_hex == ARTIFACT_HASH_HEX
            })
            .map(|c| c.op_id)
            != Some(op)
        {
            return Classification::Unknown;
        }
        match vars {
            REPLACE_VARS_A | REPLACE_VARS_B => Classification::Member(ALPHA, op),
            BETA_VARS => Classification::Member(BETA, op),
            _ => Classification::Unknown,
        }
    }
}

fn open(root: &Path) -> (TrustedRuntimeHost, View) {
    let (runtime, worldline_id) = runtime();
    let mut host = TrustedRuntimeHost::new(runtime, empty_engine()).expect("host");
    host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(root))
        .expect("recover");
    host.register_contract_package(package()).expect("install");
    (
        host,
        View {
            worldline_id,
            frontier: WorldlineTick::from_raw(2),
            direction: Direction::OldestFirst,
            aperture: ALPHA,
            head: Head([5; 32]),
            disclosure: Disclosure([6; 32]),
        },
    )
}

fn submit(host: &mut TrustedRuntimeHost, view: View, vars: &[u8], ticket: u8) -> warp_core::Hash {
    let ack = host
        .app()
        .submit_intent_with_runtime_wal_ack(replace_envelope(view.worldline_id, vars))
        .expect("witness");
    host.stage_installed_contract_submission(ack.submission_id, &admission_ticket(ticket))
        .expect("stage");
    ack.submission_id
}

const ONE: Limits = Limits {
    candidates: 1,
    row_bytes: ROW_BYTES,
};
const ALL: Limits = Limits {
    candidates: 16,
    row_bytes: 16 * ROW_BYTES,
};

#[test]
fn scoped_pages_hide_foreign_records_and_bind_resume_to_the_live_grant() {
    let root = temp_runtime_wal_dir("scoped");
    let (mut host, view) = open(&root);
    let beta = submit(&mut host, view, BETA_VARS, 71);
    host.run_until_idle(4).expect("beta");
    let a = submit(&mut host, view, REPLACE_VARS_A, 72);
    let b = submit(&mut host, view, REPLACE_VARS_B, 73);
    host.run_until_idle(4).expect("same tick");
    let law = Law(Cell::new(Some(Grant([7; 32]))));
    let alice = ScopedHistory::new(&host, ALICE, &law);
    let bob = ScopedHistory::new(&host, BOB, &law);
    let own = View {
        aperture: BETA,
        ..view
    };
    assert!(matches!(
        bob.read(view, ALL, None),
        Err(HistoryError::Denied)
    ));
    assert!(matches!(
        alice.read(own, ALL, None),
        Err(HistoryError::Denied)
    ));
    let visible = bob.read(own, ALL, None).expect("beta page");
    assert_eq!(visible.rows.len(), 1);
    assert_eq!(visible.rows[0].receipt.submission_id, beta);

    let first = alice.read(view, ONE, None).expect("foreign page");
    assert!(first.rows.is_empty());
    assert_eq!(first.coverage, Coverage::Incomplete);
    let cursor = first.next.as_ref().expect("opaque continuation");
    check_scope(&alice, &bob, view, own, cursor);
    let single = Limits {
        row_bytes: ROW_BYTES,
        ..ALL
    };
    let middle = alice
        .read(view, single, Some(cursor))
        .expect("one row by byte bound");
    assert_eq!(middle.rows.len(), 1);
    let last = alice
        .read(view, ONE, middle.next.as_ref())
        .expect("finish tied tick");
    assert_eq!(last.coverage, Coverage::Complete);
    assert!(last.next.is_none());
    assert_eq!(last.rows.len(), 1);
    let full = alice.read(view, ALL, None).expect("alpha");
    assert_eq!(full.rows, [middle.rows[0], last.rows[0]]);
    assert!(full.rows.iter().all(|r| r.operation == REPLACE_RANGE_OP_ID));
    assert!(full.rows.iter().any(|r| r.decision == Decision::Applied));
    assert!(full.rows.iter().any(|r| r.decision == Decision::Rejected));
    let mut actual = full
        .rows
        .iter()
        .map(|row| row.receipt.submission_id)
        .collect::<Vec<_>>();
    actual.sort_unstable();
    let mut expected = [a, b];
    expected.sort_unstable();
    assert_eq!(actual, expected);
    assert_eq!(
        full.rows[0].receipt.worldline_tick_after,
        full.rows[1].receipt.worldline_tick_after
    );
    let empty = alice
        .read(
            View {
                frontier: WorldlineTick::from_raw(1),
                ..view
            },
            ALL,
            None,
        )
        .expect("empty");
    assert!(empty.rows.is_empty());
    assert_eq!(empty.coverage, Coverage::Complete);
    law.0.set(None);
    assert!(matches!(
        alice.read(view, ONE, Some(cursor)),
        Err(HistoryError::Denied)
    ));
    law.0.set(Some(Grant([8; 32])));
    assert!(matches!(
        alice.read(view, ONE, Some(cursor)),
        Err(HistoryError::Denied)
    ));
    drop(host);
    let (reopened, _) = open(&root);
    let replay = ScopedHistory::new(&reopened, ALICE, &law)
        .read(view, ALL, None)
        .expect("cold replay");
    assert_eq!(replay.rows, full.rows);
    assert_eq!(replay.coverage, full.coverage);
    drop(reopened);
    fs::remove_dir_all(root).expect("remove fixture");
}

fn check_scope(
    alice: &ScopedHistory<'_>,
    bob: &ScopedHistory<'_>,
    view: View,
    own: View,
    cursor: &warp_core::scoped_history::Continuation,
) {
    for changed in [
        View {
            head: Head([9; 32]),
            ..view
        },
        View {
            frontier: WorldlineTick::from_raw(1),
            ..view
        },
        View {
            disclosure: Disclosure([9; 32]),
            ..view
        },
        View {
            direction: Direction::NewestFirst,
            ..view
        },
    ] {
        assert!(matches!(
            alice.read(changed, ALL, Some(cursor)),
            Err(HistoryError::Denied)
        ));
    }
    assert!(matches!(
        bob.read(own, ALL, Some(cursor)),
        Err(HistoryError::Denied)
    ));
    let small = Limits {
        row_bytes: ROW_BYTES - 1,
        ..ALL
    };
    assert!(matches!(
        alice.read(view, small, Some(cursor)),
        Err(HistoryError::InvalidLimits)
    ));
}

#[test]
fn unclassified_witness_weakens_the_final_page() {
    let root = temp_runtime_wal_dir("unclassified");
    let (mut host, view) = open(&root);
    submit(&mut host, view, REPLACE_VARS_C, 74);
    host.run_until_idle(4).expect("unrecognized subject");
    let known = submit(&mut host, view, REPLACE_VARS_A, 75);
    host.run_until_idle(4).expect("recognized subject");
    let law = Law(Cell::new(Some(Grant([7; 32]))));
    let reader = ScopedHistory::new(&host, ALICE, &law);
    let first = reader.read(view, ONE, None).expect("unclassified page");
    assert!(first.rows.is_empty());
    let last = reader
        .read(view, ONE, first.next.as_ref())
        .expect("known page");
    assert_eq!(last.rows.len(), 1);
    assert_eq!(last.rows[0].receipt.submission_id, known);
    assert!(last.next.is_none());
    assert_eq!(last.coverage, Coverage::Incomplete);
    drop(host);
    fs::remove_dir_all(root).expect("remove fixture");
}
