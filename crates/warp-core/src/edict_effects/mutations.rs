// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Runtime-owned mutation emitter ABI. Emission is not validation or a write.
use crate::edict_pure::{model::RuntimeType, EvaluationError as Error};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MutationKind {
    EnsureNode,
    CreateNode,
    ReplaceAtom,
    EnsureEdge,
    ReplaceEdge,
}
impl MutationKind {
    pub(super) fn from_intrinsic(name: &str) -> Option<Self> {
        match super::intrinsic_names::operation(name)? {
            "ensure-node" => Some(Self::EnsureNode),
            "create-node" => Some(Self::CreateNode),
            "replace-atom" => Some(Self::ReplaceAtom),
            "ensure-edge" => Some(Self::EnsureEdge),
            "replace-edge" => Some(Self::ReplaceEdge),
            _ => None,
        }
    }
    /// The provider effect kind the catalog must declare for this mutation.
    pub(super) const fn effect_kind(self) -> &'static str {
        match self {
            Self::CreateNode => "create",
            Self::EnsureNode | Self::EnsureEdge => "ensure",
            Self::ReplaceAtom | Self::ReplaceEdge => "replace",
        }
    }
    pub(super) fn fields(self) -> &'static [&'static str] {
        match self {
            Self::EnsureNode | Self::CreateNode => {
                &["warpId", "nodeId", "nodeType", "atomType", "atomBytes"]
            }
            Self::ReplaceAtom => &[
                "warpId",
                "nodeId",
                "expectedAtomDigest",
                "atomType",
                "atomBytes",
            ],
            Self::EnsureEdge => &["warpId", "edgeId", "fromId", "toId", "edgeType"],
            Self::ReplaceEdge => &["warpId", "edgeId", "expectedToId", "toId"],
        }
    }
    pub(super) fn validate_type(
        self,
        input: &RuntimeType,
        output: &RuntimeType,
    ) -> Result<(), Error> {
        let RuntimeType::Record(fields) = input.representation() else {
            return Err(Error::InvalidArtifact);
        };
        if fields.len()!=self.fields().len() || !self.fields().iter().all(|name|fields.iter().any(|(key,ty)| key==name && if *name=="atomBytes" {
            matches!(ty.representation(), RuntimeType::Bytes {min:0,max} if *max>0 && *max<=super::EFFECT_READ_STORAGE_CEILING_V1)
        } else {ty.representation()==&RuntimeType::Bytes {min:32,max:32}})) {
            return Err(Error::InvalidArtifact);
        }
        if !matches!(output,RuntimeType::Record(fields) if fields.is_empty()) {
            return Err(Error::UnsupportedProgram);
        }
        Ok(())
    }
}

use crate::edict_pure::values::{bytes, exact_fields, field};
use crate::{AtomPayload, EdgeKey, Hash, NodeId, NodeKey, TypeId, WarpId};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;
/// A compiler-emitted mutation intent, not a validated write or patch.
///
/// Values are inspectable data. No public API accepts caller-constructed values
/// as evaluation evidence or grants mutation authority from this enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectMutation {
    /// Create content, or later require the identical complete content identity.
    EnsureNode {
        /// Instance-scoped target.
        node: NodeKey,
        /// Declared node type.
        ty: TypeId,
        /// Both atom type and bytes.
        atom: AtomPayload,
    },
    /// Later require a vacant mutable node/atom target.
    CreateNode {
        /// Instance-scoped target.
        node: NodeKey,
        /// Declared node type.
        ty: TypeId,
        /// Both atom type and bytes.
        atom: AtomPayload,
    },
    /// Later compare the current typed atom digest before replacement.
    ReplaceAtom {
        /// Instance-scoped owner.
        node: NodeKey,
        /// Expected digest of both current atom type and bytes.
        expected: Hash,
        /// Replacement type and bytes.
        atom: AtomPayload,
    },
    /// Create an edge, or later require the identical edge and lawful identity.
    EnsureEdge {
        /// Instance-scoped edge target.
        edge: EdgeKey,
        /// Source local id in the edge's warp.
        from: NodeId,
        /// Target local id in the edge's warp.
        to: NodeId,
        /// Edge type, distinct from node types.
        ty: TypeId,
    },
    /// Later compare an existing edge's target before retargeting it.
    ReplaceEdge {
        /// Instance-scoped edge target.
        edge: EdgeKey,
        /// Expected current target local id.
        expected_to: NodeId,
        /// New target local id.
        to: NodeId,
    },
}
impl EffectMutation {
    pub(super) fn emission_write_bytes(&self) -> Option<u64> {
        match self {
            Self::EnsureNode { atom, .. }
            | Self::CreateNode { atom, .. }
            | Self::ReplaceAtom { atom, .. } => {
                u64::try_from(atom.bytes.len()).ok()?.checked_add(64)
            }
            Self::EnsureEdge { .. } | Self::ReplaceEdge { .. } => Some(128),
        }
    }
}
impl MutationKind {
    pub(super) fn emit(self, value: Value) -> Result<EffectMutation, Error> {
        exact_fields(&value, self.fields())?;
        for name in self.fields() {
            let value = bytes(field(&value, name)?)?;
            if *name == "atomBytes" {
                if value.len() as u64 > super::EFFECT_READ_STORAGE_CEILING_V1 {
                    return Err(Error::InvalidArtifact);
                }
            } else if value.len() != 32 {
                return Err(Error::InvalidArtifact);
            }
        }
        let Value::Map(fields) = value else {
            return Err(Error::InvalidArtifact);
        };
        let mut fields = fields
            .into_iter()
            .map(|(key, value)| match key {
                Value::Text(key) => Ok((key, value)),
                _ => Err(Error::InvalidArtifact),
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let warp_id = WarpId(id(&mut fields, "warpId")?);
        Ok(match self {
            Self::EnsureNode | Self::CreateNode => {
                let node = NodeKey {
                    warp_id,
                    local_id: NodeId(id(&mut fields, "nodeId")?),
                };
                let ty = TypeId(id(&mut fields, "nodeType")?);
                let atom = atom(&mut fields)?;
                if self == Self::EnsureNode {
                    EffectMutation::EnsureNode { node, ty, atom }
                } else {
                    EffectMutation::CreateNode { node, ty, atom }
                }
            }
            Self::ReplaceAtom => {
                let node = NodeKey {
                    warp_id,
                    local_id: NodeId(id(&mut fields, "nodeId")?),
                };
                let expected = id(&mut fields, "expectedAtomDigest")?;
                EffectMutation::ReplaceAtom {
                    node,
                    expected,
                    atom: atom(&mut fields)?,
                }
            }
            Self::EnsureEdge => {
                let edge = EdgeKey {
                    warp_id,
                    local_id: crate::EdgeId(id(&mut fields, "edgeId")?),
                };
                EffectMutation::EnsureEdge {
                    edge,
                    from: NodeId(id(&mut fields, "fromId")?),
                    to: NodeId(id(&mut fields, "toId")?),
                    ty: TypeId(id(&mut fields, "edgeType")?),
                }
            }
            Self::ReplaceEdge => {
                let edge = EdgeKey {
                    warp_id,
                    local_id: crate::EdgeId(id(&mut fields, "edgeId")?),
                };
                EffectMutation::ReplaceEdge {
                    edge,
                    expected_to: NodeId(id(&mut fields, "expectedToId")?),
                    to: NodeId(id(&mut fields, "toId")?),
                }
            }
        })
    }
}
fn take(fields: &mut BTreeMap<String, Value>, name: &str) -> Result<Vec<u8>, Error> {
    match fields.remove(name) {
        Some(Value::Bytes(value)) => Ok(value),
        _ => Err(Error::InvalidArtifact),
    }
}
fn id(fields: &mut BTreeMap<String, Value>, name: &str) -> Result<[u8; 32], Error> {
    take(fields, name)?
        .try_into()
        .map_err(|_| Error::InvalidArtifact)
}
fn atom(fields: &mut BTreeMap<String, Value>) -> Result<AtomPayload, Error> {
    Ok(AtomPayload {
        type_id: TypeId(id(fields, "atomType")?),
        bytes: take(fields, "atomBytes")?.into(),
    })
}

/// The domain of [`staged_proposal_digest`].
#[cfg(feature = "trusted_runtime")]
const STAGED_PROPOSAL_DOMAIN: &[u8] = b"echo:effect-staged-proposal:v1\0";

/// The digest of intents a failed authored run staged, in emission order
/// (flyingrobots/echo#1290): the count, then each intent's kind byte and
/// fixed-width fields, an atom as its type and length-prefixed bytes. It is
/// evidence of the failure, not a proposal.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn staged_proposal_digest(mutations: &[EffectMutation]) -> Hash {
    fn atom(hasher: &mut blake3::Hasher, atom: &AtomPayload) {
        hasher.update(&atom.type_id.0);
        hasher.update(&(atom.bytes.len() as u64).to_le_bytes());
        hasher.update(&atom.bytes);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(STAGED_PROPOSAL_DOMAIN);
    hasher.update(&(mutations.len() as u64).to_le_bytes());
    for mutation in mutations {
        match mutation {
            EffectMutation::EnsureNode {
                node,
                ty,
                atom: payload,
            }
            | EffectMutation::CreateNode {
                node,
                ty,
                atom: payload,
            } => {
                hasher.update(&[if matches!(mutation, EffectMutation::EnsureNode { .. }) {
                    1
                } else {
                    2
                }]);
                hasher.update(&node.warp_id.0);
                hasher.update(&node.local_id.0);
                hasher.update(&ty.0);
                atom(&mut hasher, payload);
            }
            EffectMutation::ReplaceAtom {
                node,
                expected,
                atom: payload,
            } => {
                hasher.update(&[3]);
                hasher.update(&node.warp_id.0);
                hasher.update(&node.local_id.0);
                hasher.update(expected);
                atom(&mut hasher, payload);
            }
            EffectMutation::EnsureEdge { edge, from, to, ty } => {
                hasher.update(&[4]);
                hasher.update(&edge.warp_id.0);
                hasher.update(&edge.local_id.0);
                hasher.update(&from.0);
                hasher.update(&to.0);
                hasher.update(&ty.0);
            }
            EffectMutation::ReplaceEdge {
                edge,
                expected_to,
                to,
            } => {
                hasher.update(&[5]);
                hasher.update(&edge.warp_id.0);
                hasher.update(&edge.local_id.0);
                hasher.update(&expected_to.0);
                hasher.update(&to.0);
            }
        }
    }
    hasher.finalize().into()
}

#[cfg(all(test, feature = "trusted_runtime"))]
mod staged_digest_tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]
    use super::*;

    /// The digest's stated layout, assembled byte by byte: the domain, the
    /// count, then an `EnsureEdge` as kind 4 and its five ids
    /// (flyingrobots/echo#1290).
    #[test]
    fn the_staged_digest_follows_its_stated_layout() {
        let edge = EffectMutation::EnsureEdge {
            edge: EdgeKey {
                warp_id: WarpId([1; 32]),
                local_id: crate::EdgeId([2; 32]),
            },
            from: NodeId([3; 32]),
            to: NodeId([4; 32]),
            ty: TypeId([5; 32]),
        };
        let mut bytes = b"echo:effect-staged-proposal:v1\0".to_vec();
        bytes.extend_from_slice(&1_u64.to_le_bytes());
        bytes.push(4);
        for fill in 1..=5_u8 {
            bytes.extend_from_slice(&[fill; 32]);
        }
        let expected: Hash = blake3::hash(&bytes).into();
        assert_eq!(staged_proposal_digest(&[edge]), expected);
        let mut empty = b"echo:effect-staged-proposal:v1\0".to_vec();
        empty.extend_from_slice(&0_u64.to_le_bytes());
        assert_eq!(
            staged_proposal_digest(&[]),
            Hash::from(blake3::hash(&empty))
        );
    }
    /// Every other kind, by its stated layout: kinds 1 and 2 (node, type,
    /// atom), 3 (node, expected digest, atom) and 5 (edge, expected and new
    /// targets); an atom is its type, its `u64` length and its bytes.
    #[test]
    fn every_staged_kind_follows_its_stated_layout() {
        let node = NodeKey {
            warp_id: WarpId([1; 32]),
            local_id: NodeId([2; 32]),
        };
        let atom = AtomPayload {
            type_id: TypeId([6; 32]),
            bytes: vec![0xab, 0xcd, 0xef].into(),
        };
        let atom_bytes = |out: &mut Vec<u8>| {
            out.extend_from_slice(&[6; 32]);
            out.extend_from_slice(&3_u64.to_le_bytes());
            out.extend_from_slice(&[0xab, 0xcd, 0xef]);
        };
        let one = |kind: u8, body: &dyn Fn(&mut Vec<u8>)| {
            let mut bytes = b"echo:effect-staged-proposal:v1\0".to_vec();
            bytes.extend_from_slice(&1_u64.to_le_bytes());
            bytes.push(kind);
            body(&mut bytes);
            Hash::from(blake3::hash(&bytes))
        };
        let node_head = |out: &mut Vec<u8>, third: u8| {
            out.extend_from_slice(&[1; 32]);
            out.extend_from_slice(&[2; 32]);
            out.extend_from_slice(&[third; 32]);
            atom_bytes(out);
        };
        let ensure = EffectMutation::EnsureNode {
            node,
            ty: TypeId([5; 32]),
            atom: atom.clone(),
        };
        assert_eq!(
            staged_proposal_digest(&[ensure]),
            one(1, &|b| node_head(b, 5))
        );
        let create = EffectMutation::CreateNode {
            node,
            ty: TypeId([5; 32]),
            atom: atom.clone(),
        };
        assert_eq!(
            staged_proposal_digest(&[create]),
            one(2, &|b| node_head(b, 5))
        );
        let replace = EffectMutation::ReplaceAtom {
            node,
            expected: [7; 32],
            atom,
        };
        assert_eq!(
            staged_proposal_digest(&[replace]),
            one(3, &|b| node_head(b, 7))
        );
        let retarget = EffectMutation::ReplaceEdge {
            edge: EdgeKey {
                warp_id: WarpId([1; 32]),
                local_id: crate::EdgeId([2; 32]),
            },
            expected_to: NodeId([3; 32]),
            to: NodeId([4; 32]),
        };
        let expected = one(5, &|b| {
            for fill in 1..=4_u8 {
                b.extend_from_slice(&[fill; 32]);
            }
        });
        assert_eq!(staged_proposal_digest(&[retarget]), expected);
    }
}
