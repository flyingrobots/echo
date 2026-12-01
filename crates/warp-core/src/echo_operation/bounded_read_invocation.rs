// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the two invocation fields that only the bounded-read kind
//! `compiler-produced-bounded-read/v1` carries: the scalar semantic budget
//! `semantic_budget` (ruling C005, "Field, width and encoding") and the read
//! aperture `read_aperture` (ruling C006, "Invocation addressing, authority
//! and receipt scope"), with their decoding and encoding.
//!
//! Decoding is structural only. Neither field is admitted here: the tariff,
//! `U <= B`, and the aperture's authorization belong to invocation admission.
#![deny(clippy::arithmetic_side_effects)]

use super::*;
use echo_edict_canonical::MAX_CANONICAL_NESTING_DEPTH_V1;

/// The invocation fields of the bounded-read kind beyond the seven common
/// fields and `application_input_bytes`.
pub(super) const BOUNDED_READ_INVOCATION_FIELDS: [&str; 2] = ["semantic_budget", "read_aperture"];

/// The largest read aperture C006 allows (`edict_read/view.rs`,
/// `MAX_APERTURE_NODES`).
pub const MAX_READ_APERTURE_ENTRIES: usize = 65_536;

/// The longest tariff identifier the decoder accepts, in bytes. C005 gives
/// the identifier as text (for example `ambyte-tariff/2`, 15 bytes) and sets
/// no length; this bound is Echo's, so that the identifier is refused from
/// its header before it is copied.
pub const MAX_TARIFF_IDENTIFIER_BYTES: usize = 64;

/// The scalar semantic budget `B` of a bounded-read invocation (ruling C005):
/// a nonempty tariff identifier and a count of that tariff's units.
///
/// The tariff names the unit `B` is counted in; it never selects a pricing
/// implementation. `units = 0` is well formed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationSemanticBudgetV1 {
    tariff: String,
    units: u64,
}

impl EchoOperationSemanticBudgetV1 {
    /// Creates a semantic budget.
    ///
    /// # Errors
    /// Refuses an empty tariff identifier as `InvalidStructure`.
    pub fn new(
        tariff: impl Into<String>,
        units: u64,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let tariff = tariff.into();
        if tariff.is_empty() {
            return Err(invalid_structure(
                "semantic budget tariff must not be empty",
            ));
        }
        if tariff.len() > MAX_TARIFF_IDENTIFIER_BYTES {
            return Err(invalid_structure(format!(
                "semantic budget tariff exceeds {MAX_TARIFF_IDENTIFIER_BYTES} bytes"
            )));
        }
        Ok(Self { tariff, units })
    }

    /// Returns the tariff identifier, for example `ambyte-tariff/2`.
    #[must_use]
    pub fn tariff(&self) -> &str {
        &self.tariff
    }

    /// Returns `B` in tariff units.
    #[must_use]
    pub const fn units(&self) -> u64 {
        self.units
    }

    fn to_value(&self) -> CanonicalValueV1 {
        map_value([
            ("tariff", text_value(&self.tariff)),
            ("units", uint_value(self.units)),
        ])
    }

    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields = exact_text_map(value, &["tariff", "units"])?;
        let tariff = take_text(&mut fields, "tariff")?;
        let units = take_u64(&mut fields, "units")?;
        Self::new(tariff, units)
    }
}

/// The nodes a bounded-read invocation declares it may read (ruling C006):
/// at most [`MAX_READ_APERTURE_ENTRIES`] node keys in strictly ascending
/// order, warp first and then node. It may be empty.
///
/// It is the declared set only; admission decides whether it is authorized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationReadApertureV1 {
    entries: Vec<NodeKey>,
}

impl EchoOperationReadApertureV1 {
    /// Creates an aperture from node keys already in canonical order.
    ///
    /// # Errors
    /// Refuses, as `InvalidStructure`, more than
    /// [`MAX_READ_APERTURE_ENTRIES`] entries, and entries that are not in
    /// strictly ascending (warp, node) order, which includes duplicates.
    pub fn new(entries: Vec<NodeKey>) -> Result<Self, EchoOperationArtifactErrorV1> {
        if entries.len() > MAX_READ_APERTURE_ENTRIES {
            return Err(invalid_structure("read aperture exceeds 65,536 entries"));
        }
        let ascending = entries.windows(2).all(|pair| match pair {
            [earlier, later] => {
                (earlier.warp_id, earlier.local_id) < (later.warp_id, later.local_id)
            }
            _ => true,
        });
        if !ascending {
            return Err(invalid_structure(
                "read aperture entries must be strictly ascending by warp, then node",
            ));
        }
        Ok(Self { entries })
    }

    /// Returns the declared node keys in canonical order.
    #[must_use]
    pub fn entries(&self) -> &[NodeKey] {
        &self.entries
    }

    fn to_value(&self) -> CanonicalValueV1 {
        CanonicalValueV1::Array(
            self.entries
                .iter()
                .map(|key| {
                    map_value([
                        ("node_id", hash_value(key.local_id.0)),
                        ("warp_id", hash_value(key.warp_id.0)),
                    ])
                })
                .collect(),
        )
    }

    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let CanonicalValueV1::Array(items) = value else {
            return Err(invalid_structure("read aperture must be an array"));
        };
        if items.len() > MAX_READ_APERTURE_ENTRIES {
            return Err(invalid_structure("read aperture exceeds 65,536 entries"));
        }
        let entries = items
            .into_iter()
            .map(|item| {
                let mut fields = exact_text_map(item, &["node_id", "warp_id"])?;
                Ok(NodeKey {
                    warp_id: crate::WarpId(take_hash(&mut fields, "warp_id")?),
                    local_id: crate::NodeId(take_hash(&mut fields, "node_id")?),
                })
            })
            .collect::<Result<Vec<_>, EchoOperationArtifactErrorV1>>()?;
        Self::new(entries)
    }
}

/// The decoded bounded-read fields of one invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BoundedReadInvocationFieldsV1 {
    pub(super) semantic_budget: EchoOperationSemanticBudgetV1,
    pub(super) read_aperture: EchoOperationReadApertureV1,
}

impl BoundedReadInvocationFieldsV1 {
    pub(super) fn take(
        fields: &mut BTreeMap<String, CanonicalValueV1>,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        Ok(Self {
            semantic_budget: EchoOperationSemanticBudgetV1::from_value(take_field(
                fields,
                "semantic_budget",
            )?)?,
            read_aperture: EchoOperationReadApertureV1::from_value(take_field(
                fields,
                "read_aperture",
            )?)?,
        })
    }

    pub(super) fn append(&self, fields: &mut Vec<(&str, CanonicalValueV1)>) {
        fields.push(("semantic_budget", self.semantic_budget.to_value()));
        fields.push(("read_aperture", self.read_aperture.to_value()));
    }
}

/// The canonical encoding of the `kind` entry of a bounded-read invocation.
/// `kind` is the shortest key of every invocation map, so in canonical bytes
/// this entry comes first, right after the map head.
const BOUNDED_READ_KIND_ENTRY: &[u8] = b"\x64kind\x78\x21compiler-produced-bounded-read/v1";

/// Refuses oversized bounded-read fields from their CBOR heads, before the
/// canonical decoder copies any value: an aperture declaring more than
/// [`MAX_READ_APERTURE_ENTRIES`] entries, an aperture `node_id` or
/// `warp_id` byte string whose length is not 32, and a tariff identifier
/// longer than [`MAX_TARIFF_IDENTIFIER_BYTES`].
///
/// Only bytes whose first entry is the bounded-read `kind` are scanned, so
/// other kinds' decoding is unchanged. The scan reads heads and borrows
/// keys; it copies nothing. Wherever the bytes are not in the shape it
/// expects, it stops and leaves the verdict to the canonical decoder, so it
/// never changes the error of an input it does not refuse.
///
/// # Errors
/// `InvalidStructure` for each refusal above.
pub(super) fn refuse_oversized_fields(bytes: &[u8]) -> Result<(), EchoOperationArtifactErrorV1> {
    let mut scan = HeadScan { bytes, at: 0 };
    let Some((5, entries)) = scan.head() else {
        return Ok(());
    };
    if bytes
        .get(scan.at..)
        .is_none_or(|rest| !rest.starts_with(BOUNDED_READ_KIND_ENTRY))
    {
        return Ok(());
    }
    for _ in 0..entries {
        let Some(key) = scan.text() else {
            return Ok(());
        };
        let judged = match key {
            b"read_aperture" => scan.aperture()?,
            b"semantic_budget" => scan.semantic_budget()?,
            _ => scan.skip(MAX_CANONICAL_NESTING_DEPTH_V1),
        };
        if judged.is_none() {
            return Ok(());
        }
    }
    Ok(())
}

/// A cursor over CBOR heads. `None` means "not the expected shape": the
/// caller stops scanning.
struct HeadScan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> HeadScan<'a> {
    /// Reads one head: the major type and its argument (a length, a count
    /// or a value). Indefinite lengths and reserved forms give `None`.
    fn head(&mut self) -> Option<(u8, u64)> {
        let initial = *self.bytes.get(self.at)?;
        self.at = self.at.checked_add(1)?;
        let major = initial >> 5;
        let info = initial & 0x1f;
        let width = match info {
            0..=23 => return Some((major, u64::from(info))),
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => return None,
        };
        let argument = self.take(width)?;
        Some((
            major,
            argument
                .iter()
                .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte)),
        ))
    }

    /// Borrows the next `length` bytes; `None` when they are not there.
    fn take(&mut self, length: u64) -> Option<&'a [u8]> {
        let end = self.at.checked_add(usize::try_from(length).ok()?)?;
        let taken = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    /// Borrows a text string's bytes.
    fn text(&mut self) -> Option<&'a [u8]> {
        match self.head()? {
            (3, length) => self.take(length),
            _ => None,
        }
    }

    /// Skips one item of the definite-length subset canonical bytes use.
    fn skip(&mut self, depth: usize) -> Option<()> {
        let depth = depth.checked_sub(1)?;
        match self.head()? {
            (0 | 1, _) | (7, 20..=22) => Some(()),
            (2 | 3, length) => self.take(length).map(|_| ()),
            (4, count) => (0..count).try_for_each(|_| self.skip(depth)),
            (5, count) => (0..count).try_for_each(|_| {
                self.skip(depth)?;
                self.skip(depth)
            }),
            _ => None,
        }
    }

    /// Checks the aperture's declared count and each identifier's header.
    fn aperture(&mut self) -> Result<Option<()>, EchoOperationArtifactErrorV1> {
        let Some((4, count)) = self.head() else {
            return Ok(None);
        };
        if usize::try_from(count).map_or(true, |count| count > MAX_READ_APERTURE_ENTRIES) {
            return Err(invalid_structure(
                "read aperture header declares more than 65,536 entries",
            ));
        }
        for _ in 0..count {
            let Some((5, pairs)) = self.head() else {
                return Ok(None);
            };
            for _ in 0..pairs {
                let Some(key) = self.text() else {
                    return Ok(None);
                };
                let Some((major, length)) = self.head() else {
                    return Ok(None);
                };
                if major == 2 && (key == b"node_id" || key == b"warp_id") && length != 32 {
                    return Err(invalid_structure(
                        "read aperture identifier header is not 32 bytes",
                    ));
                }
                if major != 2 || self.take(length).is_none() {
                    return Ok(None);
                }
            }
        }
        Ok(Some(()))
    }

    /// Checks the tariff identifier's declared length.
    fn semantic_budget(&mut self) -> Result<Option<()>, EchoOperationArtifactErrorV1> {
        let Some((5, pairs)) = self.head() else {
            return Ok(None);
        };
        for _ in 0..pairs {
            let Some(key) = self.text() else {
                return Ok(None);
            };
            if key == b"tariff" {
                let Some((3, length)) = self.head() else {
                    return Ok(None);
                };
                if usize::try_from(length)
                    .map_or(true, |length| length > MAX_TARIFF_IDENTIFIER_BYTES)
                {
                    return Err(invalid_structure(format!(
                        "semantic budget tariff header exceeds {MAX_TARIFF_IDENTIFIER_BYTES} bytes"
                    )));
                }
                if self.take(length).is_none() {
                    return Ok(None);
                }
            } else if self.skip(MAX_CANONICAL_NESTING_DEPTH_V1).is_none() {
                return Ok(None);
            }
        }
        Ok(Some(()))
    }
}
