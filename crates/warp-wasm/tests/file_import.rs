// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Native import through a retained source and its fork.
#![cfg(all(feature = "engine", not(target_arch = "wasm32")))]

use echo_file_aperture::{HostFileIdentity, HostFileSnapshot};
use echo_wasm_abi::{
    kernel_port::{
        error_codes, ControlIntentV1, KernelPort, SchedulerMode, TrustedKernelControlPort,
    },
    pack_intent_v1,
};
use warp_core::{
    ActorId, AuthorityBinding, AuthorityDomainId, AuthorityDomainRef, CausalAuthority,
    CausalPosture, CausalSuffixBundle, ImportSuffixRequest, OriginId, PostureDerivation,
    RetentionContractId, RetentionPosture, SealStrength, StrandId, WitnessedSuffixShell,
    WorldlineId,
};
use warp_wasm::{FileImportAdapter, WarpKernel};

fn describe(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn tick(kernel: &mut WarpKernel) -> Result<(), String> {
    kernel
        .dispatch_control_intent_trusted(ControlIntentV1::Start {
            mode: SchedulerMode::UntilIdle {
                cycle_limit: Some(1),
            },
        })
        .map_err(describe)?;
    Ok(())
}

fn posture() -> Result<RetentionPosture, String> {
    let origin = OriginId::from_bytes([1; 32]);
    RetentionPosture::new(
        CausalPosture::AuthorOnly,
        PostureDerivation::ExplicitIntent,
        CausalAuthority::new(
            origin,
            ActorId::from_bytes([2; 32]),
            AuthorityDomainRef::new(origin, AuthorityDomainId::from_bytes([3; 32])),
            AuthorityBinding::LocalUnbound { origin },
            SealStrength::Advisory,
        )
        .map_err(describe)?,
        RetentionContractId::from_bytes([4; 32]),
        None,
    )
    .map_err(describe)
}

#[test]
fn native_read_retries_across_staging_but_a_reread_requires_a_current_basis() -> Result<(), String>
{
    let mut kernel = WarpKernel::new().map_err(describe)?;
    let source = kernel.import_source();
    let receiver = WorldlineId::from_bytes([42; 32]);
    let strand = StrandId::from_bytes([43; 32]);
    kernel
        .dispatch_intent(&pack_intent_v1(1, b"base").map_err(describe)?)
        .map_err(describe)?;
    tick(&mut kernel)?;
    let base = kernel
        .import_tip(source)
        .map_err(describe)?
        .ok_or("missing committed tip")?;
    kernel
        .fork_import_receiver(base, receiver, strand, posture()?)
        .map_err(describe)?;
    let basis = kernel
        .import_tip(receiver)
        .map_err(describe)?
        .ok_or("missing committed tip")?;
    assert_eq!(basis.worldline_id, receiver);
    assert_eq!(basis.commit_hash, base.commit_hash);

    let mut file = tempfile::NamedTempFile::new().map_err(describe)?;
    std::io::Write::write_all(&mut file, b"hello").map_err(describe)?;
    let read = || -> Result<HostFileSnapshot, String> {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file.reopen().map_err(describe)?, &mut bytes)
            .map_err(describe)?;
        assert_eq!(bytes, b"hello");
        HostFileSnapshot::new(
            HostFileIdentity::new(b"notes".to_vec(), None).map_err(describe)?,
            bytes,
        )
        .map_err(describe)
    };
    let observation = read()?;
    kernel
        .dispatch_intent(&pack_intent_v1(1, &observation.bytes).map_err(describe)?)
        .map_err(describe)?;
    tick(&mut kernel)?;
    let end = kernel
        .import_tip(source)
        .map_err(describe)?
        .ok_or("missing committed tip")?;
    assert_ne!(end, base);
    let request = ImportSuffixRequest {
        bundle: CausalSuffixBundle::new(
            base,
            end,
            WitnessedSuffixShell {
                source_worldline_id: source,
                source_suffix_start_tick: end.worldline_tick,
                source_suffix_end_tick: Some(end.worldline_tick),
                source_entries: vec![end],
                boundary_witness: Some(base),
                witness_digest: [0; 32],
                basis_report: None,
            },
        ),
        target_worldline_id: receiver,
        target_basis: basis,
        basis_report: None,
    }
    .to_abi();
    let mut adapter = FileImportAdapter::new([5; 32]);
    let proposal = adapter.propose(observation, &request).map_err(describe)?;
    let first = kernel.dispatch_file_import(&proposal).map_err(describe)?;
    assert!(first.accepted && first.submission_id.is_some());
    let retry = |kernel: &mut WarpKernel| -> Result<(), String> {
        let result = kernel.dispatch_file_import(&proposal).map_err(describe)?;
        assert!(!result.accepted);
        assert_eq!(result.intent_id, first.intent_id);
        assert_eq!(result.submission_id, first.submission_id);
        assert_eq!(result.submission_generation, first.submission_generation);
        Ok(())
    };
    retry(&mut kernel)?;
    assert_eq!(kernel.import_tip(receiver).map_err(describe)?, Some(basis));
    tick(&mut kernel)?;
    let staged = kernel
        .import_tip(receiver)
        .map_err(describe)?
        .ok_or("missing committed tip")?;
    assert_ne!(staged, basis);
    retry(&mut kernel)?;
    let fresh = adapter.propose(read()?, &request).map_err(describe)?;
    assert_ne!(fresh.occurrence_key(), proposal.occurrence_key());
    let error = kernel
        .dispatch_file_import(&fresh)
        .err()
        .ok_or("fresh read reused stale submission")?;
    assert_eq!(error.code, error_codes::INVALID_INTENT);
    assert_eq!(error.message, "invalid or stale import target basis");
    tick(&mut kernel)?;
    assert_eq!(kernel.import_tip(receiver).map_err(describe)?, Some(staged));
    assert_eq!(kernel.import_tip(source).map_err(describe)?, Some(end));
    Ok(())
}

#[test]
fn fork_requires_the_exact_default_tip_and_a_new_receiver() -> Result<(), String> {
    let mut kernel = WarpKernel::new().map_err(describe)?;
    let source = kernel.import_source();
    let receiver = WorldlineId::from_bytes([42; 32]);
    let strand = StrandId::from_bytes([43; 32]);
    kernel
        .dispatch_intent(&pack_intent_v1(1, b"base").map_err(describe)?)
        .map_err(describe)?;
    tick(&mut kernel)?;
    let base = kernel
        .import_tip(source)
        .map_err(describe)?
        .ok_or("missing committed tip")?;
    let mut forged = base;
    forged.commit_hash[0] ^= 1;
    assert!(kernel
        .fork_import_receiver(forged, receiver, strand, posture()?)
        .is_err());
    kernel
        .fork_import_receiver(base, receiver, strand, posture()?)
        .map_err(describe)?;
    let child = kernel
        .import_tip(receiver)
        .map_err(describe)?
        .ok_or("missing committed tip")?;
    assert!(kernel
        .fork_import_receiver(base, receiver, StrandId::from_bytes([44; 32]), posture()?)
        .is_err());
    assert!(kernel
        .fork_import_receiver(
            child,
            WorldlineId::from_bytes([45; 32]),
            StrandId::from_bytes([46; 32]),
            posture()?
        )
        .is_err());
    assert_eq!(kernel.import_tip(receiver).map_err(describe)?, Some(child));
    assert_eq!(kernel.import_tip(source).map_err(describe)?, Some(base));
    Ok(())
}
