// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What the host keeps of each committed bounded read's Ambyte observation
//! (flyingrobots/echo#1047).
//!
//! Every committed read keeps its fixed-size facts: the observation digest,
//! the semantic charge and the outcome kind (41 bytes of payload, against
//! the dozens of 32-byte identities each retained receipt already holds).
//! The full observation bytes are kept only in a cache bounded by a byte
//! ceiling, evicting the least recently used entry. A miss is reported as
//! such, never filled by recomputation.

use std::collections::BTreeMap;

use crate::{AmbyteObservationV1, AmbyteOutcome, Hash};

/// The default byte ceiling of the observation cache: 16 MiB.
pub const DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1: u64 = 16 * 1024 * 1024;

/// The outcome kind of a committed bounded read's Ambyte observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoBoundedReadObservationOutcomeKindV1 {
    /// `value(v)`.
    Value,
    /// `failures(Φ)`.
    Failure,
}

/// The fixed-size facts the host keeps for every committed bounded read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoBoundedReadObservationFactsV1 {
    digest: [u8; 32],
    charge: u64,
    outcome_kind: EchoBoundedReadObservationOutcomeKindV1,
}

impl EchoBoundedReadObservationFactsV1 {
    fn of(observation: &AmbyteObservationV1) -> Self {
        Self {
            digest: observation.digest(),
            charge: observation.charge(),
            outcome_kind: match observation.outcome() {
                AmbyteOutcome::Value(_) => EchoBoundedReadObservationOutcomeKindV1::Value,
                AmbyteOutcome::Failure(_) => EchoBoundedReadObservationOutcomeKindV1::Failure,
            },
        }
    }

    /// SHA-256 of the canonical observation bytes.
    #[must_use]
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// The semantic charge `C`.
    #[must_use]
    pub const fn charge(&self) -> u64 {
        self.charge
    }

    /// The outcome kind.
    #[must_use]
    pub const fn outcome_kind(&self) -> EchoBoundedReadObservationOutcomeKindV1 {
        self.outcome_kind
    }
}

/// A committed bounded read's observation as the host holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoBoundedReadObservationLookupV1 {
    /// The full observation, from the run that committed.
    Retained(AmbyteObservationV1),
    /// The full bytes were evicted from, or never fitted in, the bounded
    /// cache; the digest and charge stand. They are never recomputed here.
    ObservationBytesNotRetained(EchoBoundedReadObservationFactsV1),
}

/// Recency rank: higher is more recent. The submission identity makes it
/// unique, so reads that share a global tick and a member position (two
/// heads in one SuperTick) never share a rank.
type Rank = (u64, u64, Hash);

#[derive(Clone, Debug)]
pub(super) struct ObservationStore {
    ceiling: u64,
    retained_bytes: u64,
    /// The most bytes retained at once, after each insertion's eviction.
    peak_retained_bytes: u64,
    facts: BTreeMap<Hash, EchoBoundedReadObservationFactsV1>,
    /// Rank, canonical length (computed once, at insertion) and observation.
    cached: BTreeMap<Hash, (Rank, u64, AmbyteObservationV1)>,
    by_rank: BTreeMap<Rank, Hash>,
    next_use: u64,
}

impl Default for ObservationStore {
    fn default() -> Self {
        Self::with_ceiling(DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1)
    }
}

impl ObservationStore {
    pub(super) fn with_ceiling(ceiling: u64) -> Self {
        Self {
            ceiling,
            retained_bytes: 0,
            peak_retained_bytes: 0,
            facts: BTreeMap::new(),
            cached: BTreeMap::new(),
            by_rank: BTreeMap::new(),
            next_use: 0,
        }
    }

    pub(super) const fn ceiling(&self) -> u64 {
        self.ceiling
    }

    pub(super) const fn retained_bytes(&self) -> u64 {
        self.retained_bytes
    }

    /// The most bytes retained at once since this store was built.
    #[cfg(any(test, feature = "host_test"))]
    pub(super) const fn peak_retained_bytes(&self) -> u64 {
        self.peak_retained_bytes
    }

    pub(super) fn set_ceiling(&mut self, ceiling: u64) {
        self.ceiling = ceiling;
        self.evict();
    }

    /// Records a live commit: the most recent use.
    pub(super) fn insert_live(&mut self, submission_id: Hash, observation: AmbyteObservationV1) {
        let rank = (u64::MAX, self.next_use, submission_id);
        self.next_use += 1;
        self.insert_ranked(submission_id, observation, rank);
    }

    /// Records a recovered commit, ranked by its commit's global tick and
    /// member position, so the most recent commits stay within the ceiling
    /// whatever order recovery replays them in.
    pub(super) fn insert_recovered(
        &mut self,
        submission_id: Hash,
        observation: AmbyteObservationV1,
        global_tick: u64,
        member: u64,
    ) {
        // Recovered ranks sort below every live use (first component).
        let rank = (global_tick.min(u64::MAX - 1), member, submission_id);
        self.insert_ranked(submission_id, observation, rank);
    }

    fn insert_ranked(&mut self, submission_id: Hash, observation: AmbyteObservationV1, rank: Rank) {
        self.facts.insert(
            submission_id,
            EchoBoundedReadObservationFactsV1::of(&observation),
        );
        if let Some((old_rank, old_length, _)) = self.cached.remove(&submission_id) {
            self.by_rank.remove(&old_rank);
            self.retained_bytes -= old_length;
        }
        // Encoded once here; accounting and eviction reuse the length.
        let length = u64::try_from(observation.encode().len()).unwrap_or(u64::MAX);
        self.retained_bytes += length;
        self.by_rank.insert(rank, submission_id);
        self.cached
            .insert(submission_id, (rank, length, observation));
        self.evict();
        self.peak_retained_bytes = self.peak_retained_bytes.max(self.retained_bytes);
    }

    fn evict(&mut self) {
        while self.retained_bytes > self.ceiling {
            let Some((_, oldest)) = self.by_rank.pop_first() else {
                break;
            };
            if let Some((_, length, _)) = self.cached.remove(&oldest) {
                self.retained_bytes -= length;
            }
        }
    }

    /// The observation of `submission_id`; a hit becomes the most recent use.
    pub(super) fn lookup(
        &mut self,
        submission_id: &Hash,
    ) -> Option<EchoBoundedReadObservationLookupV1> {
        let facts = *self.facts.get(submission_id)?;
        let Some((rank, _, _)) = self.cached.get(submission_id) else {
            return Some(EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(facts));
        };
        let rank = *rank;
        self.by_rank.remove(&rank);
        let used = (u64::MAX, self.next_use, *submission_id);
        self.next_use += 1;
        self.by_rank.insert(used, *submission_id);
        let entry = self.cached.get_mut(submission_id)?;
        entry.0 = used;
        Some(EchoBoundedReadObservationLookupV1::Retained(
            entry.2.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AmbyteReadDependency, AmbyteTypedAddress, AmbyteValue};

    /// Table 15's T1 observation: 145 canonical bytes.
    fn t1() -> AmbyteObservationV1 {
        AmbyteObservationV1::new(
            AmbyteOutcome::Value(AmbyteValue::Bytes(b"alpha".to_vec())),
            [AmbyteReadDependency::Atom(AmbyteTypedAddress::new(
                [0x01; 32], [0x02; 32], [0x03; 32],
            ))],
            13,
        )
    }

    /// Two heads committing in one SuperTick share its global tick and both
    /// sit at member position 0. Recovering both under a ceiling of one
    /// observation, then committing one more live read, must keep only that
    /// read and stay within the ceiling: no recovered entry may lose its
    /// rank and escape eviction.
    #[test]
    fn recovered_reads_sharing_tick_and_member_rank_distinctly() {
        let ceiling = 145;
        let mut store = ObservationStore::with_ceiling(ceiling);
        store.insert_recovered([0xA1; 32], t1(), 7, 0);
        store.insert_recovered([0xB2; 32], t1(), 7, 0);
        store.insert_live([0xC3; 32], t1());
        assert!(store.retained_bytes() <= ceiling);
        assert!(matches!(
            store.lookup(&[0xC3; 32]),
            Some(EchoBoundedReadObservationLookupV1::Retained(_))
        ));
        for evicted in [[0xA1; 32], [0xB2; 32]] {
            assert!(matches!(
                store.lookup(&evicted),
                Some(EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(_))
            ));
        }
    }
}
