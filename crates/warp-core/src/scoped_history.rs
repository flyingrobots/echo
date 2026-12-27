// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Read-only receipt projection for a host-authenticated observer.
//!
//! The trusted host selects the law and observer. Give clients only the
//! resulting reader. Neither a view nor a continuation confers authority.

use crate::{
    causal_receipt_history::causal_receipt_history, CausalReceiptHistoryCompleteness,
    CausalReceiptHistoryCursor, CausalReceiptHistoryDirection, CausalReceiptHistoryEntry,
    CausalReceiptHistoryRequest, CausalTickReceiptRef, Hash, IngressPayload,
    InstalledInvocationEvidence, ProvenanceStore, TickReceiptDisposition, TickSubmissionDecision,
    TrustedRuntimeHost, WorldlineId, WorldlineTick, CAUSAL_TICK_RECEIPT_REF_LEN,
};

/// Host-authenticated observer incarnation and posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observer(pub Hash);
/// Identity of the application subject selected for observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aperture(pub Hash);
/// Expected head of the selected application subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head(pub Hash);
/// Identity of the disclosure law, including its revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disclosure(pub Hash);
/// Live authority incarnation. Never reuse a value after grant replacement.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Grant(pub Hash);

/// Exact scope to validate at every call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    /// Worldline to inspect.
    pub worldline_id: WorldlineId,
    /// Exclusive frontier of the retained history.
    pub frontier: WorldlineTick,
    /// Order within and between ticks.
    pub direction: CausalReceiptHistoryDirection,
    /// Requested subject.
    pub aperture: Aperture,
    /// Expected subject head.
    pub head: Head,
    /// Requested disclosure policy.
    pub disclosure: Disclosure,
}

/// Evidence supplied by the host's trusted contract decoder.
pub enum Classification {
    /// Known subject and operation.
    Member(Aperture, u32),
    /// Provably outside the law's domain.
    Excluded,
    /// Attribution cannot be established. Weakens coverage permanently.
    Unknown,
}

/// Trusted adapter installed by the host. Never accept a law from the reader's client.
pub trait HistoryLaw {
    /// Check the active head, observer, policy and requested basis. Deny with
    /// `None`; change the grant on replacement, revocation or session restart.
    fn authorize(&self, observer: Observer, view: &View) -> Option<Grant>;

    /// Validate retained contract identity and decode the subject and operation.
    /// Bound allocations and work even for malformed inputs. Do not expose the
    /// witnessed bytes to the client or assume that an invocation was applied.
    fn classify(
        &self,
        contract: Option<&InstalledInvocationEvidence>,
        intent: &[u8],
    ) -> Classification;
}

/// Maximum candidates passed to the classifier per call.
pub const MAX_CANDIDATES: usize = 64;
/// Aggregate encoded witness bytes the classifier may examine per call.
pub const MAX_WITNESS_BYTES: usize = 256 * 1024;
/// Canonical receipt bytes, a four-byte operation and a one-byte decision.
pub const ROW_BYTES: usize = CAUSAL_TICK_RECEIPT_REF_LEN + 5;

/// Per-call limits. Neither changes the view to which a continuation belongs.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Maximum retained candidates, including those outside the aperture.
    pub candidates: usize,
    /// Maximum total fixed-width row payload bytes, excluding transport framing.
    pub row_bytes: usize,
}

/// The result of a single attributed submission. No other submission is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// The single deciding entry applied.
    Applied,
    /// The single deciding entry was rejected.
    Rejected,
    /// The submission matched no rule.
    NoMatchingRule,
    /// There was no unambiguous single decision.
    Unknown,
}

/// A scoped receipt without parent links, raw payloads or rejection witnesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The selected submission's exact causal coordinate.
    pub receipt: CausalTickReceiptRef,
    /// Operation authenticated by the contract decoder.
    pub operation: u32,
    /// The retained decision, if established.
    pub decision: Decision,
}

/// Cumulative enumeration coverage only. This does not establish commit binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Traversal exhausted with complete enumeration and attribution.
    Complete,
    /// More pages remain, or a gap prevents establishing absence.
    Incomplete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope {
    view: View,
    observer: Observer,
    grant: Grant,
    basis_commit: Option<Hash>,
}

/// Host-resident resume capability. No debug, equality or serialization surface
/// exposes a foreign submission or traversal position.
pub struct Continuation {
    scope: Scope,
    cursor: CausalReceiptHistoryCursor,
    gap: bool,
}

/// One bounded authorized projection. Empty rows alone never establish absence.
pub struct Page {
    /// Only entries attributed to the authorized aperture, in traversal order.
    pub rows: Vec<Row>,
    /// Carries evidence gaps across pages.
    pub coverage: Coverage,
    /// Opaque resume state when work remains.
    pub next: Option<Continuation>,
}

/// Failures deliberately omit source identifiers and inspection counts.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HistoryError {
    /// Authorization failed or the resume scope changed.
    #[error("history denied")]
    Denied,
    /// Neither a zero budget nor an oversized candidate count is valid.
    #[error("invalid history limits")]
    InvalidLimits,
    /// The requested evidence cannot be reconstructed.
    #[error("history unavailable")]
    Unavailable,
}

/// A host-provisioned read capability. Provision a new one after host mutation.
pub struct ScopedHistory<'a> {
    host: &'a TrustedRuntimeHost,
    observer: Observer,
    law: &'a dyn HistoryLaw,
}

impl<'a> ScopedHistory<'a> {
    /// Bind the authenticated observer and trusted policy before exposing the reader.
    #[must_use]
    pub fn new(host: &'a TrustedRuntimeHost, observer: Observer, law: &'a dyn HistoryLaw) -> Self {
        Self {
            host,
            observer,
            law,
        }
    }

    /// Inspect at most one underlying receipt page. A denied or failed call
    /// neither consumes the supplied continuation nor discloses any evidence.
    ///
    /// # Errors
    /// Returns a scope denial, invalid budget or opaque evidence obstruction.
    pub fn read(
        &self,
        view: View,
        limits: Limits,
        resume: Option<&Continuation>,
    ) -> Result<Page, HistoryError> {
        let grant = self
            .law
            .authorize(self.observer, &view)
            .ok_or(HistoryError::Denied)?;
        if resume.is_some_and(|prior| {
            prior.scope.observer != self.observer
                || prior.scope.grant != grant
                || prior.scope.view != view
        }) {
            return Err(HistoryError::Denied);
        }
        if !(1..=MAX_CANDIDATES).contains(&limits.candidates) || limits.row_bytes < ROW_BYTES {
            return Err(HistoryError::InvalidLimits);
        }
        let basis_commit = view
            .frontier
            .checked_sub(1)
            .map(|tick| {
                self.host
                    .provenance()
                    .commit_summary(view.worldline_id, tick)
                    .map(|summary| summary.commit.commit_hash)
                    .map_err(|_| HistoryError::Unavailable)
            })
            .transpose()?;
        let scope = Scope {
            view,
            observer: self.observer,
            grant,
            basis_commit,
        };
        if resume.is_some_and(|prior| prior.scope != scope) {
            return Err(HistoryError::Denied);
        }
        let request = CausalReceiptHistoryRequest {
            worldline_id: view.worldline_id,
            basis_frontier_tick: view.frontier,
            direction: view.direction,
            page_size: limits.candidates.min(limits.row_bytes / ROW_BYTES),
            cursor: resume.map(|prior| prior.cursor.clone()),
        };
        let source = causal_receipt_history(self.host.runtime(), self.host.provenance(), request)
            .map_err(|_| HistoryError::Unavailable)?;
        let mut gap = resume.is_some_and(|prior| prior.gap)
            || matches!(
                source.completeness,
                CausalReceiptHistoryCompleteness::UnestablishedForLegacyTicks { .. }
            );
        let mut remaining = MAX_WITNESS_BYTES;
        let mut rows = Vec::new();
        for entry in &source.entries {
            match self.classify(entry, &mut remaining) {
                Classification::Member(subject, operation) if subject == view.aperture => {
                    rows.push(Row {
                        receipt: entry.receipt_ref,
                        operation,
                        decision: self.decision(entry.receipt_ref),
                    });
                }
                Classification::Unknown => gap = true,
                Classification::Member(..) | Classification::Excluded => {}
            }
        }
        if self.law.authorize(self.observer, &view) != Some(grant) {
            return Err(HistoryError::Denied);
        }
        let next = source
            .next_cursor
            .map(|cursor| Continuation { scope, cursor, gap });
        let coverage = if gap || next.is_some() {
            Coverage::Incomplete
        } else {
            Coverage::Complete
        };
        Ok(Page {
            rows,
            coverage,
            next,
        })
    }

    fn classify(&self, entry: &CausalReceiptHistoryEntry, remaining: &mut usize) -> Classification {
        let Some(envelope) = self
            .host
            .runtime()
            .witnessed_submission_envelope(&entry.submission_id)
        else {
            return Classification::Unknown;
        };
        let IngressPayload::LocalIntent { intent_bytes, .. } = envelope.payload();
        let Some(left) = remaining.checked_sub(intent_bytes.len()) else {
            return Classification::Unknown;
        };
        *remaining = left;
        self.law.classify(entry.contract.as_ref(), intent_bytes)
    }

    fn decision(&self, receipt: CausalTickReceiptRef) -> Decision {
        let Some(tick) = receipt.worldline_tick_after.checked_sub(1) else {
            return Decision::Unknown;
        };
        let Ok(Some(retained)) = self
            .host
            .provenance()
            .retained_tick_receipt(receipt.worldline_id, tick)
        else {
            return Decision::Unknown;
        };
        let Some(records) = retained.attribution() else {
            return Decision::Unknown;
        };
        let Ok(index) =
            records.binary_search_by_key(&receipt.submission_id, |record| record.submission_id)
        else {
            return Decision::Unknown;
        };
        match &records[index].decision {
            TickSubmissionDecision::NoMatchingRule => Decision::NoMatchingRule,
            TickSubmissionDecision::ReceiptEntries(entries) => {
                let [only] = entries.as_slice() else {
                    return Decision::Unknown;
                };
                match retained
                    .entries()
                    .get(*only as usize)
                    .map(|entry| &entry.disposition)
                {
                    Some(TickReceiptDisposition::Applied) => Decision::Applied,
                    Some(TickReceiptDisposition::Rejected(_)) => Decision::Rejected,
                    None => Decision::Unknown,
                }
            }
        }
    }
}
