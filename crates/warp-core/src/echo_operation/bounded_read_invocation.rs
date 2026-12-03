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

/// The invocation fields of the bounded-read kind beyond the seven common
/// fields and `application_input_bytes`.
pub(super) const BOUNDED_READ_INVOCATION_FIELDS: [&str; 2] = ["semantic_budget", "read_aperture"];

/// The largest read aperture C006 allows (`edict_read/view.rs`,
/// `MAX_APERTURE_NODES`).
pub const MAX_READ_APERTURE_ENTRIES: usize = 65_536;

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

    pub(super) fn to_value(&self) -> CanonicalValueV1 {
        map_value([
            ("tariff", text_value(&self.tariff)),
            ("units", uint_value(self.units)),
        ])
    }

    pub(super) fn from_value(
        value: CanonicalValueV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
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
