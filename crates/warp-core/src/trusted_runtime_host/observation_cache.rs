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

/// Recency rank: higher is more recent.
type Rank = (u64, u64);

#[derive(Clone, Debug)]
pub(super) struct ObservationStore {
    ceiling: u64,
    retained_bytes: u64,
    /// The most bytes retained at once, after each insertion's eviction.
    peak_retained_bytes: u64,
    facts: BTreeMap<Hash, EchoBoundedReadObservationFactsV1>,
    cached: BTreeMap<Hash, (Rank, AmbyteObservationV1)>,
    by_rank: BTreeMap<Rank, Hash>,
    next_use: u64,
}

impl Default for ObservationStore {
    fn default() -> Self {
        Self::with_ceiling(DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1)
    }
}

fn size(observation: &AmbyteObservationV1) -> u64 {
    u64::try_from(observation.encode().len()).unwrap_or(u64::MAX)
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
    pub(super) const fn peak_retained_bytes(&self) -> u64 {
        self.peak_retained_bytes
    }

    pub(super) fn set_ceiling(&mut self, ceiling: u64) {
        self.ceiling = ceiling;
        self.evict();
    }

    /// Records a live commit: the most recent use.
    pub(super) fn insert_live(&mut self, submission_id: Hash, observation: AmbyteObservationV1) {
        let rank = (u64::MAX, self.next_use);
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
        let rank = (global_tick.min(u64::MAX - 1), member);
        self.insert_ranked(submission_id, observation, rank);
    }

    fn insert_ranked(&mut self, submission_id: Hash, observation: AmbyteObservationV1, rank: Rank) {
        self.facts.insert(
            submission_id,
            EchoBoundedReadObservationFactsV1::of(&observation),
        );
        if let Some((old_rank, old)) = self.cached.remove(&submission_id) {
            self.by_rank.remove(&old_rank);
            self.retained_bytes -= size(&old);
        }
        self.retained_bytes += size(&observation);
        self.by_rank.insert(rank, submission_id);
        self.cached.insert(submission_id, (rank, observation));
        self.evict();
        self.peak_retained_bytes = self.peak_retained_bytes.max(self.retained_bytes);
    }

    fn evict(&mut self) {
        while self.retained_bytes > self.ceiling {
            let Some((_, oldest)) = self.by_rank.pop_first() else {
                break;
            };
            if let Some((_, observation)) = self.cached.remove(&oldest) {
                self.retained_bytes -= size(&observation);
            }
        }
    }

    /// The observation of `submission_id`; a hit becomes the most recent use.
    pub(super) fn lookup(
        &mut self,
        submission_id: &Hash,
    ) -> Option<EchoBoundedReadObservationLookupV1> {
        let facts = *self.facts.get(submission_id)?;
        let Some((rank, _)) = self.cached.get(submission_id) else {
            return Some(EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(facts));
        };
        let rank = *rank;
        self.by_rank.remove(&rank);
        let used = (u64::MAX, self.next_use);
        self.next_use += 1;
        self.by_rank.insert(used, *submission_id);
        let entry = self.cached.get_mut(submission_id)?;
        entry.0 = used;
        Some(EchoBoundedReadObservationLookupV1::Retained(
            entry.1.clone(),
        ))
    }
}
