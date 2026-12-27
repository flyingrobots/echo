// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

use super::*;
use crate::FileImportAdapter;
use echo_file_aperture::{HostFileIdentity, HostFileSnapshot};

fn snapshot(bytes: Vec<u8>) -> HostFileSnapshot {
    let identity = HostFileIdentity::new(b"notes".to_vec(), None).unwrap();
    HostFileSnapshot::new(identity, bytes).unwrap()
}

#[test]
fn file_import_retransmits_one_observation_before_and_after_admission() {
    let (mut kernel, receiver, request) = receiving_fixture();
    let before = kernel.provenance.tip_ref(receiver).unwrap();
    let mut adapter = FileImportAdapter::new([1; 32]);
    let mut read = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut read, b"hello").unwrap();
    let observe = || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut read.reopen().unwrap(), &mut bytes).unwrap();
        assert_eq!(bytes, b"hello");
        snapshot(bytes)
    };
    let proposal = adapter.propose(observe(), &request).unwrap();
    let fresh = adapter.propose(observe(), &request).unwrap();
    assert_ne!(proposal.occurrence_key(), fresh.occurrence_key());
    let count = kernel.runtime.witnessed_submission_count();
    let first = kernel.dispatch_file_import(&proposal).unwrap();
    assert!(first.accepted);
    let retry = kernel.dispatch_file_import(&proposal).unwrap();
    assert!(!retry.accepted);
    assert_eq!(retry.intent_id, first.intent_id);
    assert_eq!(retry.submission_id, first.submission_id);
    assert_eq!(kernel.provenance.tip_ref(receiver).unwrap(), before);
    start_until_idle(&mut kernel, Some(1));
    let committed = kernel.provenance.tip_ref(receiver).unwrap();
    assert_ne!(committed, before);
    let retained = kernel.dispatch_file_import(&proposal).unwrap();
    assert!(!retained.accepted);
    assert_eq!(retained.submission_id, first.submission_id);
    assert_eq!(retained.intent_id, first.intent_id);
    assert_eq!(
        kernel.dispatch_file_import(&fresh).unwrap_err().code,
        error_codes::INVALID_INTENT
    );
    start_until_idle(&mut kernel, Some(1));
    assert_eq!(kernel.provenance.tip_ref(receiver).unwrap(), committed);
    assert_eq!(kernel.runtime.witnessed_submission_count(), count + 1);
}

#[test]
fn file_import_equal_snapshots_have_distinct_ingress() {
    let (mut kernel, _, request) = receiving_fixture();
    let mut ids = std::collections::BTreeSet::new();
    for epoch in 1..=2 {
        let mut adapter = FileImportAdapter::new([epoch; 32]);
        for _ in 0..4 {
            let proposal = adapter.propose(snapshot(Vec::new()), &request).unwrap();
            let result = kernel.dispatch_file_import(&proposal).unwrap();
            assert!(result.accepted);
            assert!(ids.insert(result.intent_id));
        }
    }
}

#[test]
fn file_import_refuses_inconsistent_evidence() {
    let (mut kernel, receiver, mut request) = receiving_fixture();
    let before = kernel.provenance.tip_ref(receiver).unwrap();
    let count = kernel.runtime.witnessed_submission_count();
    let mut adapter = FileImportAdapter::new([3; 32]);
    let original = snapshot(vec![1]);
    let mut changed = original.clone();
    changed.bytes[0] ^= 1;
    let mut truncated = original.clone();
    truncated.metadata.byte_len = 0;
    let mut unnamed = original.clone();
    unnamed.identity.path_evidence.clear();
    for invalid in [changed, truncated, unnamed] {
        assert!(adapter.propose(invalid, &request).is_err());
    }
    request.bundle.bundle_digest[0] ^= 1;
    let proposal = adapter.propose(original, &request).unwrap();
    assert_eq!(
        kernel.dispatch_file_import(&proposal).unwrap_err().code,
        error_codes::INVALID_INTENT
    );
    start_until_idle(&mut kernel, Some(1));
    assert_eq!(kernel.provenance.tip_ref(receiver).unwrap(), before);
    assert_eq!(kernel.runtime.witnessed_submission_count(), count);
}

#[test]
fn file_import_does_not_treat_a_reused_key_with_changed_bytes_as_a_retry() {
    let (mut kernel, _, request) = receiving_fixture();
    let propose = |bytes| {
        FileImportAdapter::new([4; 32])
            .propose(snapshot(bytes), &request)
            .unwrap()
    };
    let first = propose(vec![1]);
    let different = propose(vec![2]);
    assert_eq!(first.occurrence_key(), different.occurrence_key());
    let original = kernel.dispatch_file_import(&first).unwrap();
    assert!(original.accepted);
    assert_eq!(
        kernel.dispatch_file_import(&different).unwrap_err().code,
        error_codes::ENGINE_ERROR
    );
    let retry = kernel.dispatch_file_import(&first).unwrap();
    assert_eq!(retry.submission_id, original.submission_id);
    assert!(!retry.accepted);
}
