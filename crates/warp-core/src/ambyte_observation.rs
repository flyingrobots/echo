// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The Ambyte observation of a bounded read, its canonical encoding and its
//! SHA-256 digest (flyingrobots/echo#1054).
//!
//! The observation is `(outcome, proposal, reads, C)` of the Ambyte
//! specification, Section 4.1, under the typed-atom profile (rule TA-Obs,
//! Section 1.5). Its encoding is `enc_1` of Appendix A.1: `FF`, `u64(1)`, then
//! Table 12's layout with Table 14's additions. Its digest is SHA-256 of those
//! bytes (Section 4.2). This encoder is written from the specification, not
//! from the reference oracle, and is checked against the specification's
//! typed-atom vectors (Table 15).
//!
//! Only what the bounded-read kind can produce is representable:
//! - a value is a `Bytes` value;
//! - a language failure is one occurrence, at a top-level site, because the
//!   kind's program is straight-line and stops at its first failure (no
//!   calls, loops or `fail`);
//! - reads are `atom` and `atom_absent` dependencies;
//! - the proposal is always empty: a bounded read proposes nothing (C006), so
//!   no effect type exists here and the encoding writes the empty sequence.
//!
//! Host evidence is outside the observation and its digest (C007, "Coverage
//! on failed observations"): the authored coordinate, Echo's runtime failure
//! tag and the coverage fact have no field here. A violation has no
//! observation and no encoding (Section 4.3); it is a diagnostic.

use std::collections::BTreeSet;

use sha2::{Digest as _, Sha256};

/// The observation encoding version of the typed-atom profile (A.1).
const ENCODING_VERSION: u64 = 1;
/// The first byte of every version-1 encoding (A.1).
const VERSION_MARK: u8 = 0xff;

/// A typed address `(w, n, t)`: the 32-byte identities of a warp, a node and
/// an atom type (Section 1.5, TA-Values). The derived order is Table 14's:
/// warp, then node, then type, as unsigned bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AmbyteTypedAddress {
    warp: [u8; 32],
    node: [u8; 32],
    atom_type: [u8; 32],
}

impl AmbyteTypedAddress {
    /// The address of the atom of type `atom_type` at node `node` of warp
    /// `warp`.
    #[must_use]
    pub const fn new(warp: [u8; 32], node: [u8; 32], atom_type: [u8; 32]) -> Self {
        Self {
            warp,
            node,
            atom_type,
        }
    }

    /// The warp identity.
    #[must_use]
    pub const fn warp(&self) -> [u8; 32] {
        self.warp
    }

    /// The node identity.
    #[must_use]
    pub const fn node(&self) -> [u8; 32] {
        self.node
    }

    /// The atom type identity.
    #[must_use]
    pub const fn atom_type(&self) -> [u8; 32] {
        self.atom_type
    }

    /// Table 14: 96 bytes, warp, node, then type.
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.warp);
        out.extend_from_slice(&self.node);
        out.extend_from_slice(&self.atom_type);
    }
}

/// A read dependency of a typed atom read (TA-Obs). The variant order is the
/// kind order of Table 14 (`atom` before `atom_absent`); `slot` and `absent`
/// dependencies come from slot reads, which a bounded read does not make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AmbyteReadDependency {
    /// `atom(a)`: something was stored at the address (E-ReadAtom results 2
    /// to 5).
    Atom(AmbyteTypedAddress),
    /// `atom_absent(a)`: nothing was stored there (E-ReadAtom result 1).
    AtomAbsent(AmbyteTypedAddress),
}

impl AmbyteReadDependency {
    /// Table 14: `02` or `03`, then the typed address.
    fn encode(&self, out: &mut Vec<u8>) {
        let (tag, address) = match self {
            Self::Atom(address) => (0x02, address),
            Self::AtomAbsent(address) => (0x03, address),
        };
        out.push(tag);
        address.encode(out);
    }
}

/// A language failure code (Table 12, with Table 14's `too_large`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AmbyteFailureCode {
    /// `require`: a guard did not hold (`01`).
    Require,
    /// `missing`: no attachment at the address (`03`).
    Missing,
    /// `wrong_type`: not an atom, or an atom of another type (`04`).
    WrongType,
    /// `too_large`: an atom of the right type longer than `M` (`06`).
    TooLarge,
}

impl AmbyteFailureCode {
    const fn tag(self) -> u8 {
        match self {
            Self::Require => 0x01,
            Self::Missing => 0x03,
            Self::WrongType => 0x04,
            Self::TooLarge => 0x06,
        }
    }
}

/// The identity `(κ, ℓ, ρ)` of an instance at a top-level site: empty call
/// path, site `ℓ`, no rounds (Table 12). The bounded-read kind has no calls
/// or loops, so no other identity occurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AmbyteInstanceIdentity {
    site: u64,
}

impl AmbyteInstanceIdentity {
    /// The instance at plan site `site`, outside any call or loop.
    #[must_use]
    pub const fn top_level(site: u64) -> Self {
        Self { site }
    }

    /// The plan site.
    #[must_use]
    pub const fn site(&self) -> u64 {
        self.site
    }

    /// Table 12: `seq` of call sites, `u64(site)`, `seq` of rounds.
    fn encode(self, out: &mut Vec<u8>) {
        push_u64(out, 0);
        push_u64(out, self.site);
        push_u64(out, 0);
    }
}

/// A failure occurrence `(ι, code)` (Section 2.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AmbyteFailureOccurrence {
    identity: AmbyteInstanceIdentity,
    code: AmbyteFailureCode,
}

impl AmbyteFailureOccurrence {
    /// The failure `code` of the instance `identity`.
    #[must_use]
    pub const fn new(identity: AmbyteInstanceIdentity, code: AmbyteFailureCode) -> Self {
        Self { identity, code }
    }

    /// The failing instance.
    #[must_use]
    pub const fn identity(&self) -> AmbyteInstanceIdentity {
        self.identity
    }

    /// The failure code.
    #[must_use]
    pub const fn code(&self) -> AmbyteFailureCode {
        self.code
    }
}

/// A value of the observation's outcome.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AmbyteValue {
    /// A `Bytes` value (Table 14: `06`, `u64` length, the bytes).
    Bytes(Vec<u8>),
}

/// The outcome of a complete run (F1, F2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AmbyteOutcome {
    /// `value(v)`: the run had no failure.
    Value(AmbyteValue),
    /// `failures(Φ)` with the one failure of a straight-line run.
    Failure(AmbyteFailureOccurrence),
}

/// The Ambyte observation of one complete bounded-read run, without its
/// digest, which [`Self::digest`] computes. Reads are kept as a sorted set.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AmbyteObservationV1 {
    outcome: AmbyteOutcome,
    reads: Vec<AmbyteReadDependency>,
    charge: u64,
}

impl AmbyteObservationV1 {
    /// The observation with `outcome`, the set of `reads` and semantic charge
    /// `charge`. Reads are deduplicated and sorted (Section 4.1, Table 14);
    /// the proposal is empty.
    #[must_use]
    pub fn new(
        outcome: AmbyteOutcome,
        reads: impl IntoIterator<Item = AmbyteReadDependency>,
        charge: u64,
    ) -> Self {
        let reads: BTreeSet<_> = reads.into_iter().collect();
        Self {
            outcome,
            reads: reads.into_iter().collect(),
            charge,
        }
    }

    /// The outcome.
    #[must_use]
    pub const fn outcome(&self) -> &AmbyteOutcome {
        &self.outcome
    }

    /// The reads, sorted and without duplicates.
    #[must_use]
    pub fn reads(&self) -> &[AmbyteReadDependency] {
        &self.reads
    }

    /// The semantic charge `C`.
    #[must_use]
    pub const fn charge(&self) -> u64 {
        self.charge
    }

    /// `enc_1` of Appendix A.1.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![VERSION_MARK];
        push_u64(&mut out, ENCODING_VERSION);
        match &self.outcome {
            AmbyteOutcome::Value(AmbyteValue::Bytes(bytes)) => {
                out.extend_from_slice(&[0x00, 0x06]);
                push_len(&mut out, bytes.len());
                out.extend_from_slice(bytes);
            }
            AmbyteOutcome::Failure(failure) => {
                out.push(0x01);
                push_u64(&mut out, 1);
                failure.identity.encode(&mut out);
                out.push(failure.code.tag());
            }
        }
        // The proposal: a bounded read proposes nothing.
        push_u64(&mut out, 0);
        push_len(&mut out, self.reads.len());
        for read in &self.reads {
            read.encode(&mut out);
        }
        push_u64(&mut out, self.charge);
        out
    }

    /// SHA-256 of [`Self::encode`] (Section 4.2).
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        sha256(&self.encode())
    }
}

fn push_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// A length as Table 12's `u64`. A `usize` wider than 64 bits does not
/// occur on a supported target, so the conversion saturates rather than
/// panicking; no in-memory length reaches it.
fn push_len(out: &mut Vec<u8>, len: usize) {
    push_u64(out, u64::try_from(len).unwrap_or(u64::MAX));
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests;
