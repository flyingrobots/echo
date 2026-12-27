// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! One slot judgment is a scheduler unit. Only committed units advance the graph.

use super::{
    validate_echo_operation_frontier_root, AffectedFrontier, AffectedFrontierKind, BTreeMap, Hash,
    RecoveryScanReport, TrustedRuntimeHost, TrustedRuntimeHostError, TrustedRuntimeWal,
    TrustedRuntimeWalError, WalAppendAuthority, WalRecordKind, WalTransactionId,
    WalTransactionKind,
};
use crate::collections_slot::{
    binding::SlotBinding, graph::GraphState, required_support, SlotCandidate, SlotClaim,
    SlotCommit, SlotOutcome, SlotStore, SupportKey,
};
use echo_collections_slot::{
    Body, Failure, Outcome, OutcomeStatus, ResourceRef, RootOccurrence, SlotArtifact, Subject,
    TypedValue, SLOT_FAILURE_TABLE,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueV1 as V,
};
use TrustedRuntimeWalError::InvalidSlotTransaction as Invalid;

const MAX_BYTES: usize = 1024 * 1024;
type ResultOf<T> = Result<T, TrustedRuntimeWalError>;

#[derive(Clone, Debug)]
struct Pending {
    artifact: SlotArtifact,
    candidate: SlotCandidate,
    input: V,
    scope: (ResourceRef, RootOccurrence),
}

#[derive(Clone, Debug, Default)]
pub(super) struct Slots {
    pending: Option<Pending>,
    scope: Option<(ResourceRef, RootOccurrence)>,
    graph: Option<SlotStore<GraphState>>,
    positions: BTreeMap<Hash, usize>,
    history: Vec<SlotDecision>,
    frontier: Hash,
}

#[derive(Clone, Debug)]
struct SlotDecision {
    candidate: Hash,
    transaction: Hash,
    outcome: Vec<u8>,
}

/// One committed slot decision, including refusals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotReceiptEntry<'a> {
    /// Digest of the decoded candidate.
    pub candidate: Hash,
    /// Identity of the scheduler transaction that recorded this outcome.
    pub transaction: Hash,
    /// Canonical collections outcome artifact.
    pub outcome: &'a [u8],
}

fn encode(value: &V) -> ResultOf<Vec<u8>> {
    encode_canonical_cbor_v1(value).map_err(|_| Invalid)
}

fn decode(bytes: &[u8]) -> ResultOf<SlotArtifact> {
    SlotArtifact::decode(bytes, MAX_BYTES).map_err(|_| Invalid)
}

impl Pending {
    fn bind(grant: &SlotBinding, bytes: &[u8]) -> ResultOf<Self> {
        let artifact = decode(bytes)?;
        let candidate = grant.candidate(&artifact).map_err(|_| Invalid)?;
        let mask = required_support(&candidate.requests)
            .iter()
            .map(|key| u8::from(candidate.authority.contains(key.authority_subject())))
            .collect();
        let namespace = grant.namespace();
        let input = V::Array(vec![
            V::Bytes(bytes.to_vec()),
            V::Text(namespace.id.clone()),
            V::Bytes(namespace.digest.to_vec()),
            V::Bytes(mask),
        ]);
        Ok(Self {
            artifact,
            candidate,
            input,
            scope: (namespace.clone(), grant.root().clone()),
        })
    }

    fn restore(input: &V) -> ResultOf<Self> {
        let V::Array(fields) = input else {
            return Err(Invalid);
        };
        let [V::Bytes(bytes), V::Text(id), V::Bytes(digest), V::Bytes(mask)] = fields.as_slice()
        else {
            return Err(Invalid);
        };
        let artifact = decode(bytes)?;
        let Body::Candidate(body) = artifact.body() else {
            return Err(Invalid);
        };
        let mut binding = SlotBinding::new(
            ResourceRef {
                id: id.clone(),
                digest: digest.as_slice().try_into().map_err(|_| Invalid)?,
            },
            body.basis.root.clone(),
        );
        let bound = binding.candidate(&artifact).map_err(|_| Invalid)?;
        for (key, bit) in required_support(&bound.requests).iter().zip(mask) {
            if *bit == 1 {
                binding.grant(key.authority_subject().clone());
            }
        }
        Self::bind(&binding, bytes)
    }

    fn outcome(&self, decision: SlotOutcome, transaction: Hash) -> ResultOf<Vec<u8>> {
        let Body::Candidate(body) = self.artifact.body() else {
            return Err(Invalid);
        };
        let status = match decision {
            SlotOutcome::Admitted(receipt) => {
                let id = "echo.dpo@2.collections-slot-receipt/v1";
                let digest = digest_canonical_value_bytes_v1(
                    id,
                    &V::Text("{snapshot: bytes, candidate: bytes, transaction: bytes}".into()),
                )
                .map_err(|_| Invalid)?;
                OutcomeStatus::Admitted(TypedValue {
                    ty: ResourceRef {
                        id: id.into(),
                        digest,
                    },
                    value: V::Map(vec![
                        (
                            V::Text("snapshot".into()),
                            V::Bytes(receipt.snapshot.to_be_bytes().to_vec()),
                        ),
                        (
                            V::Text("candidate".into()),
                            V::Bytes(receipt.candidate.to_vec()),
                        ),
                        (
                            V::Text("transaction".into()),
                            V::Bytes(transaction.to_vec()),
                        ),
                    ]),
                })
            }
            SlotOutcome::Refused(refusal) => {
                let (code, category) = SLOT_FAILURE_TABLE
                    .into_iter()
                    .find(|(code, _)| *code == refusal.failure.code())
                    .ok_or(Invalid)?;
                OutcomeStatus::Refused(Box::new(Failure {
                    code,
                    category,
                    subject: Subject::Operation,
                }))
            }
        };
        SlotArtifact::encode_outcome(
            *self.artifact.semantics_digest(),
            &Outcome {
                operation: body.operation.clone(),
                basis: body.basis.clone(),
                work_used: body.work_used,
                status,
            },
        )
        .map_err(|_| Invalid)
    }
}

struct Plan {
    transaction: Hash,
    payload: Vec<u8>,
    frontier: AffectedFrontier,
    changes: Option<SlotCommit>,
    artifact: Vec<u8>,
}

pub(super) fn is_slot(tx: &crate::causal_wal::WalRecoveredTransaction) -> bool {
    tx.frames
        .first()
        .is_some_and(|frame| frame.header.record_kind == WalRecordKind::SlotOutcomeRecorded)
}

impl Slots {
    fn empty_graph() -> SlotStore<GraphState> {
        SlotStore::with_state(GraphState::new(crate::make_warp_id("collections-slot")))
    }
    pub(super) fn pending_pass(&self) -> bool {
        self.pending.is_some()
    }
    fn check(&self, p: &Pending) -> ResultOf<()> {
        if self.scope.as_ref().is_some_and(|scope| scope != &p.scope) {
            return Err(Invalid);
        }
        Ok(())
    }

    fn plan(&self, p: &Pending, previous: Hash) -> ResultOf<Plan> {
        self.check(p)?;
        if self.positions.contains_key(&p.candidate.id) {
            return Err(Invalid);
        }
        let initial;
        let graph = if let Some(graph) = self.graph.as_ref() {
            graph
        } else {
            initial = Self::empty_graph();
            &initial
        };
        let (decision, changes) = graph.prepare(&p.candidate);
        let mut hash = blake3::Hasher::new_derive_key("echo.collections-slot.transaction");
        hash.update(&previous);
        hash.update(&encode(&p.input)?);
        let transaction = hash.finalize().into();
        let artifact = p.outcome(decision, transaction)?;
        let payload = encode(&V::Array(vec![p.input.clone(), V::Bytes(artifact.clone())]))?;
        let mut hash = blake3::Hasher::new_derive_key("echo.collections-slot.frontier");
        hash.update(&self.frontier);
        hash.update(&payload);
        let frontier = AffectedFrontier {
            kind: AffectedFrontierKind::SlotOutcomes,
            before_digest: self.frontier,
            after_digest: hash.finalize().into(),
        };
        Ok(Plan {
            transaction,
            payload,
            frontier,
            changes,
            artifact,
        })
    }

    fn publish(&mut self, p: Pending, plan: Plan) {
        self.scope = Some(p.scope);
        self.frontier = plan.frontier.after_digest;
        if let Some(changes) = plan.changes {
            self.graph
                .get_or_insert_with(Self::empty_graph)
                .publish(&changes);
        }
        self.positions.insert(p.candidate.id, self.history.len());
        self.history.push(SlotDecision {
            candidate: p.candidate.id,
            transaction: plan.transaction,
            outcome: plan.artifact,
        });
    }

    pub(super) fn recover(report: &RecoveryScanReport) -> ResultOf<Self> {
        let mut slots = Self::default();
        for tx in &report.transactions {
            if !is_slot(tx) {
                continue;
            }
            if tx.frames.len() != 1
                || tx.commit.transaction_kind != WalTransactionKind::SchedulerTick
            {
                return Err(Invalid);
            }
            let payload = &tx.frames[0].payload.canonical_bytes;
            let V::Array(fields) = decode_canonical_cbor_v1(payload).map_err(|_| Invalid)? else {
                return Err(Invalid);
            };
            let pending = Pending::restore(fields.first().ok_or(Invalid)?)?;
            let plan = slots.plan(&pending, tx.commit.previous_committed_transaction_digest)?;
            if plan.payload != *payload || plan.transaction != tx.commit.transaction_id.as_hash() {
                return Err(Invalid);
            }
            validate_echo_operation_frontier_root(tx, std::slice::from_ref(&plan.frontier))?;
            slots.publish(pending, plan);
        }
        Ok(slots)
    }
}

impl TrustedRuntimeWal {
    pub(super) fn commit_pending_slot(&mut self) -> ResultOf<bool> {
        let Some(pending) = self.slots.pending.take() else {
            return Ok(false);
        };
        let mut plan = self
            .slots
            .plan(&pending, self.previous_committed_transaction_digest)?;
        let mut builder = self.builder(
            WalTransactionKind::SchedulerTick,
            WalAppendAuthority::TrustedScheduler,
            WalTransactionId::from_hash(plan.transaction),
        );
        builder.push_record(
            WalRecordKind::SlotOutcomeRecorded,
            std::mem::take(&mut plan.payload),
        )?;
        let tx = builder.commit(vec![plan.frontier])?;
        if let Err(error) = self.append_transaction(tx) {
            self.fail_storage();
            return Err(error);
        }
        self.slots.publish(pending, plan);
        Ok(true)
    }
}

impl TrustedRuntimeHost {
    /// Queue one candidate for the next scheduler pass. A committed retry is a no-op.
    ///
    /// # Errors
    /// Requires a WAL, a free slot and a matching host binding.
    pub fn stage_slot_candidate(
        &mut self,
        grant: &SlotBinding,
        bytes: &[u8],
    ) -> Result<(), TrustedRuntimeHostError> {
        let wal = self
            .runtime_wal
            .as_mut()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        if wal.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed.into());
        }
        let pending = Pending::bind(grant, bytes)?;
        let slots = &mut wal.slots;
        slots.check(&pending)?;
        if slots.pending.is_some() {
            return Err(Invalid.into());
        }
        if !slots.positions.contains_key(&pending.candidate.id) {
            slots.pending = Some(pending);
        }
        Ok(())
    }

    /// Latest committed slot snapshot, zero before any change.
    #[must_use]
    pub fn slot_snapshot(&self) -> u64 {
        self.runtime_wal
            .as_ref()
            .and_then(|wal| wal.slots.graph.as_ref())
            .map_or(0, SlotStore::snapshot)
    }

    /// Observe a fact in the committed slot graph, if initialized.
    #[must_use]
    pub fn slot_observe(&self, key: &SupportKey) -> Option<SlotClaim> {
        self.runtime_wal
            .as_ref()?
            .slots
            .graph
            .as_ref()
            .map(|graph| graph.observe(key))
    }

    /// Iterate committed slot decisions in WAL order, empty before WAL activation.
    pub fn slot_receipt_history(
        &self,
    ) -> impl ExactSizeIterator<Item = SlotReceiptEntry<'_>> + DoubleEndedIterator {
        let history = self
            .runtime_wal
            .as_ref()
            .map_or(&[][..], |wal| wal.slots.history.as_slice());
        history.iter().map(|entry| SlotReceiptEntry {
            candidate: entry.candidate,
            transaction: entry.transaction,
            outcome: &entry.outcome,
        })
    }

    /// Encoded decision and scheduler transaction identity for this candidate.
    #[must_use]
    pub fn slot_result(&self, id: &Hash) -> Option<(&[u8], Hash)> {
        let slots = &self.runtime_wal.as_ref()?.slots;
        let entry = slots.history.get(*slots.positions.get(id)?)?;
        Some((&entry.outcome, entry.transaction))
    }
}
