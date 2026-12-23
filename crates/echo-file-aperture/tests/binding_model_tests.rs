// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Bindings under every mix of declarations, ends, moves and saves.
//!
//! The other tests each show one rule after a few steps. This one runs many
//! sequences of steps against a model that is written from the rules and
//! shares no code with the aperture. The sequences come from a fixed seed,
//! so every run is the same.

use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileBasisToken, FileBindingFailure, FileBindingScope,
    FileBindingVersion, FileCapabilityRef, FileContentDecision, FileContentIntentReceipt,
    FileContentProposal, FileObstructionReason, FileOperationId, FileReadingCoordinate,
    FileSiteBinding, FileTransitionError, FileTransitionEvent, HostFileIdentity, HostFileSnapshot,
    InMemoryFileAperture,
};
use std::collections::BTreeSet;
use std::num::NonZeroU64;

type TestError = Box<dyn std::error::Error>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const HOSTS: usize = 3;
const CAUSALS: usize = 3;
/// A host file site whose binding never changes, to read the coordinate at.
const WITNESS: &str = "/witness";

/// Host 0 and host 1 are known by their paths. Host 2 is the object at the
/// path of host 0, so a move from 0 or 1 to it is to stronger evidence.
fn host(index: usize) -> Result<HostFileIdentity, TestError> {
    let (path, object) = [("/a", None), ("/b", None), ("/a", Some(b"1".to_vec()))][index].clone();
    Ok(HostFileIdentity::new(path, object)?)
}

fn causal(index: usize) -> Result<CausalSiteId, TestError> {
    Ok(CausalSiteId::from_bytes([0xA0 + u8::try_from(index)?; 32]))
}

fn binding(at: usize, causal_site: usize) -> Result<FileSiteBinding, TestError> {
    Ok(FileSiteBinding {
        scope: SCOPE,
        host_site: host(at)?.site_id()?,
        causal_site: causal(causal_site)?,
    })
}

/// What the rules say of one causal site.
#[derive(Clone, Default)]
struct Causal {
    /// The host file site it belongs to, once it was bound.
    owner: Option<usize>,
    held: bool,
    versions: u64,
    /// The number of writes and the bytes, once something was observed.
    content: Option<(u64, u8)>,
}

/// A basis token, and what the read it was issued for saw.
struct Basis {
    token: FileBasisToken,
    causal: usize,
    writes: u64,
    version: u64,
}

struct Run {
    aperture: InMemoryFileAperture,
    model: Vec<Causal>,
    bases: Vec<Basis>,
    decided: Vec<(FileContentProposal, FileContentIntentReceipt)>,
    moves: usize,
}

impl Run {
    fn new() -> Result<Self, TestError> {
        let incarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
        let mut aperture = InMemoryFileAperture::new(SCOPE, incarnation);
        let witness = HostFileIdentity::new(WITNESS, None)?;
        aperture.declare_binding(FileSiteBinding {
            scope: SCOPE,
            host_site: witness.site_id()?,
            causal_site: CausalSiteId::from_bytes([0xFF; 32]),
        })?;
        aperture.observe(HostFileSnapshot::new(witness, b"witness")?)?;
        Ok(Self {
            aperture,
            model: vec![Causal::default(); CAUSALS],
            bases: Vec::new(),
            decided: Vec::new(),
            moves: 0,
        })
    }

    fn coordinate(&mut self) -> Result<FileReadingCoordinate, TestError> {
        let witness = HostFileIdentity::new(WITNESS, None)?.site_id()?;
        Ok(self.aperture.projection(witness)?.reading.coordinate)
    }

    /// The causal sites bound at `host` now.
    fn candidates(&self, host: usize) -> Vec<usize> {
        (0..CAUSALS)
            .filter(|&index| self.model[index].held && self.model[index].owner == Some(host))
            .collect()
    }

    fn declare(&mut self, at: usize, index: usize) -> Result<bool, TestError> {
        let answer = self.aperture.declare_binding(binding(at, index)?);
        let site = &mut self.model[index];
        if site.owner.is_some_and(|owner| owner != at) {
            assert!(answer.is_err());
            return Ok(false);
        }
        let new = !site.held;
        site.versions += u64::from(new);
        (site.owner, site.held) = (Some(at), true);
        assert_eq!(answer?.as_u64(), site.versions);
        Ok(new)
    }

    /// Ends the version before the last or the last one, at `at`.
    fn end(&mut self, at: usize, index: usize, late: bool) -> Result<bool, TestError> {
        let site = &mut self.model[index];
        let version = site.versions.saturating_sub(u64::from(late));
        let answer = self
            .aperture
            .end_binding(binding(at, index)?, FileBindingVersion::from_u64(version));
        let holds = site.held && site.owner == Some(at) && !late;
        assert_eq!(answer.is_ok(), holds);
        site.held &= !holds;
        Ok(holds)
    }

    fn move_to(
        &mut self,
        event: FileTransitionEvent,
        index: usize,
        (from, to): (usize, usize),
        late: bool,
    ) -> Result<bool, TestError> {
        let version = self.model[index].versions.saturating_sub(u64::from(late));
        let answer = self.aperture.move_binding(
            event,
            causal(index)?,
            FileBindingVersion::from_u64(version),
            &host(from)?,
            &host(to)?,
        );
        let here = self.candidates(from);
        if late || !here.contains(&index) {
            assert!(matches!(answer, Err(FileTransitionError::NotHeld(_))));
        } else if here.len() > 1 {
            assert!(matches!(
                answer,
                Err(FileTransitionError::AmbiguousHostSite { .. })
            ));
        } else if !self.candidates(to).is_empty() {
            assert!(matches!(
                answer,
                Err(FileTransitionError::HostSiteBound { .. })
            ));
        } else if event == FileTransitionEvent::IdentityUpgrade && (from == 2 || to != 2) {
            assert!(matches!(
                answer,
                Err(FileTransitionError::NotStronger { .. })
            ));
        } else {
            let moved = answer?;
            let site = &mut self.model[index];
            assert_eq!(moved.ended.as_u64(), site.versions);
            site.versions += 1;
            assert_eq!(moved.began.as_u64(), site.versions);
            site.owner = Some(to);
            self.moves += 1;
            return Ok(true);
        }
        Ok(false)
    }

    fn observe(&mut self, at: usize, byte: u8) -> Result<bool, TestError> {
        let answer = self
            .aperture
            .observe(HostFileSnapshot::new(host(at)?, [byte])?);
        let [index] = self.candidates(at)[..] else {
            assert!(answer.is_err());
            return Ok(false);
        };
        answer?;
        let before = self.model[index].content;
        let writes = match before {
            Some((writes, held)) => writes + u64::from(held != byte),
            None => 0,
        };
        self.model[index].content = Some((writes, byte));
        Ok(before != self.model[index].content)
    }

    fn propose(&mut self, at: usize, basis: usize, byte: u8) -> Result<bool, TestError> {
        let Some(&Basis {
            token,
            causal,
            writes,
            version,
        }) = self.bases.get(basis)
        else {
            return Ok(false);
        };
        let session = self.aperture.open_session()?;
        self.aperture.confirm_session(session)?;
        let proposal = FileContentProposal::new(
            FileOperationId::new(session, NonZeroU64::MIN),
            FileCapabilityRef::from_bytes([0xC4; 32]),
            host(at)?.site_id()?,
            token,
            [byte],
        )?;
        let receipt = self.aperture.propose_content(proposal.clone())?;
        let resolved = match self.candidates(at)[..] {
            [index] => self.model[index].content.map(|content| (index, content)),
            _ => None,
        };
        let mut wrote = false;
        let refusal = match resolved {
            None => Some(FileObstructionReason::UnresolvedSite),
            Some((index, _)) if index != causal => Some(FileObstructionReason::UnknownBasis),
            Some((index, (now, _))) if (now, self.model[index].versions) != (writes, version) => {
                Some(FileObstructionReason::StaleBasis)
            }
            Some((index, (now, held))) => {
                wrote = held != byte;
                self.model[index].content = Some((now + u64::from(wrote), byte));
                None
            }
        };
        assert_eq!(receipt.decision.obstruction(), refusal);
        assert_eq!(
            matches!(receipt.decision, FileContentDecision::Committed { .. }),
            wrote
        );
        self.decided.push((proposal, receipt));
        Ok(wrote)
    }

    /// Compares everything the aperture shows with the model, and reads each
    /// site that resolves, so that later steps have its basis.
    fn check(&mut self) -> Result<(), TestError> {
        for at in 0..HOSTS {
            let identity = host(at)?;
            let site_id = identity.site_id()?;
            let expected = match self.candidates(at)[..] {
                [] => Err(FileBindingFailure::Missing),
                [index] => match self.model[index].content {
                    Some((writes, byte)) => Ok((index, writes, byte)),
                    None => Err(FileBindingFailure::Invalid),
                },
                _ => Err(FileBindingFailure::Ambiguous),
            };
            let resolved = self.aperture.resolve(site_id);
            let Ok((index, writes, byte)) = expected else {
                assert_eq!(resolved.err(), expected.err());
                continue;
            };
            assert_eq!(resolved, Ok(causal(index)?));
            let read = self.aperture.projection(site_id)?;
            assert_eq!(read.bytes, [byte]);
            assert_eq!(
                read.site_identity_posture,
                identity.site_resolution()?.posture
            );
            self.bases.push(Basis {
                token: read.basis,
                causal: index,
                writes,
                version: self.model[index].versions,
            });
        }
        for (index, site) in self.model.iter().enumerate() {
            let id = causal(index)?;
            let records = self
                .aperture
                .binding_records()
                .filter(|record| record.binding.causal_site == id)
                .collect::<Vec<_>>();
            assert_eq!(u64::try_from(records.len())?, site.versions);
            let held = records.iter().filter(|record| record.ended_at.is_none());
            assert_eq!(held.count(), usize::from(site.held));
        }
        assert_eq!(self.aperture.binding_transitions().count(), self.moves);
        Ok(())
    }
}

/// Whatever the order of declarations, ends, moves, observations and saves,
/// the aperture answers as the rules say, each change is at a coordinate of
/// its own, a call that changes nothing moves none, and every operation
/// keeps its first receipt.
#[test]
fn every_sequence_of_changes_to_bindings_answers_as_the_rules_say() -> Result<(), TestError> {
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut below = |limit: usize| -> Result<usize, TestError> {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        Ok(usize::try_from((seed >> 11) % u64::try_from(limit)?)?)
    };
    let events = [
        FileTransitionEvent::Rename,
        FileTransitionEvent::Replacement,
        FileTransitionEvent::IdentityUpgrade,
    ];
    let (mut moves, mut saves, mut stale) = (0, 0, 0);
    for _ in 0..400 {
        let mut run = Run::new()?;
        let mut seen = BTreeSet::from([run.coordinate()?]);
        // Each proposal opens a session of its own, and there is room for 16.
        while run.decided.len() < 15 {
            let (at, index) = (below(HOSTS)?, below(CAUSALS)?);
            let late = below(8)? == 0;
            let byte = u8::try_from(below(3)?)?;
            let before = run.coordinate()?;
            let changed = match below(8)? {
                0 => run.declare(at, index)?,
                1 => run.end(at, index, late)?,
                2..=4 => run.move_to(events[below(3)?], index, (at, below(HOSTS)?), late)?,
                5 => run.observe(at, byte)?,
                _ => {
                    // A recent basis more often than an old one.
                    let back = below(12)?;
                    let basis = run.bases.len().saturating_sub(1 + back);
                    run.propose(at, basis, byte)?
                }
            };
            let now = run.coordinate()?;
            assert_eq!(now != before, changed);
            assert_eq!(seen.insert(now), changed);
            run.check()?;
        }
        for (proposal, receipt) in run.decided {
            assert_eq!(run.aperture.propose_content(proposal)?, receipt);
            let reason = receipt.decision.obstruction();
            stale += usize::from(reason == Some(FileObstructionReason::StaleBasis));
            saves += usize::from(reason.is_none());
        }
        moves += run.moves;
    }
    // The sequences reach what they are for.
    assert!(
        moves > 300 && saves > 300 && stale > 300,
        "{moves} {saves} {stale}"
    );
    Ok(())
}
