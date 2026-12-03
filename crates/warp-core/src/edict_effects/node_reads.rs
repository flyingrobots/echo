// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Recording adapter for the existing compiler-produced bounded-read interpreter.
use super::{
    EffectFrameError, EffectRangeReadError, EffectRangeReadSession, OBSERVATION_STORAGE_BYTES,
};
use crate::edict_pure::evaluate::Meter;
use crate::edict_read::{Material, NodeAtomAccess, Outgoing, ReadBasis, ReadObstruction};
use crate::{AttachmentKey, AttachmentValue, NodeKey, SlotId, SlotReading, TypeId};

pub(crate) struct RecordedNodeAccess<'r, 'f> {
    pub(crate) reads: &'r mut EffectRangeReadSession<'f>,
    pub(crate) aperture: NodeAperture<'r>,
}

impl RecordedNodeAccess<'_, '_> {
    /// The absent-node type of `node` under a typed aperture; `None` under
    /// an untyped one or outside the aperture.
    pub(crate) fn typed_absent(&self, node: NodeKey) -> Option<TypeId> {
        match self.aperture {
            NodeAperture::Typed(_) => self.aperture.absent_type(node),
            NodeAperture::Untyped(_) => None,
        }
    }
}

impl NodeAtomAccess for RecordedNodeAccess<'_, '_> {
    type Error = EffectFrameError;
    fn basis(&self) -> ReadBasis {
        self.reads.basis()
    }
    fn contains(&self, node: NodeKey) -> bool {
        self.aperture.absent_type(node).is_some()
    }
    fn atom(
        &mut self,
        node: NodeKey,
        expected: TypeId,
        max_bytes: u64,
        meter: &mut Meter,
    ) -> Result<Result<&[u8], ReadObstruction>, Self::Error> {
        match self.aperture {
            NodeAperture::Untyped(_) => self.reads.record_atom(node, expected, max_bytes, meter),
            NodeAperture::Typed(_) => {
                let absent_type = self
                    .aperture
                    .absent_type(node)
                    .ok_or(EffectRangeReadError::FootprintLawViolation)?;
                self.reads
                    .record_typed_atom(node, absent_type, expected, max_bytes, meter)
            }
        }
    }
    // Graph reads are recorded only under a typed footprint law, whose
    // permissions act as the graph aperture and whose read image witnesses
    // them. An untyped recording frame grants no graph read.
    fn scan_ceiling(&self) -> u64 {
        match self.aperture {
            NodeAperture::Typed(_) => self.reads.graph_scan_ceiling(),
            NodeAperture::Untyped(_) => 0,
        }
    }
    fn outgoing(
        &mut self,
        range: crate::OutgoingEdgeRange,
        source_type: Option<TypeId>,
        allowance: u64,
        meter: &mut Meter,
    ) -> Result<Outgoing, Self::Error> {
        let absent = self.graph_absence(range.source, source_type)?;
        self.reads
            .record_graph_range(range, absent, allowance, meter)
    }
    fn material(
        &mut self,
        node: NodeKey,
        referrer: Option<TypeId>,
        max_bytes: u64,
        meter: &mut Meter,
    ) -> Result<Material<'_>, Self::Error> {
        let absent = self.graph_absence(node, referrer)?;
        self.reads.record_material(node, absent, max_bytes, meter)
    }
}

impl<'f> RecordedNodeAccess<'_, 'f> {
    /// The same access without recording, for the charge-only continuation
    /// after a failed read (echo#1263).
    pub(crate) fn peek(&self) -> PeekedNodeAccess<'_, 'f> {
        PeekedNodeAccess {
            reads: self.reads,
            aperture: &self.aperture,
        }
    }

    /// The type that authorizes a graph-read node's absence: the observed
    /// type that named it, or the host-declared type of a selected node.
    fn graph_absence(
        &self,
        node: NodeKey,
        known: Option<TypeId>,
    ) -> Result<TypeId, EffectFrameError> {
        graph_absence(&self.aperture, node, known)
    }
}

/// The type that authorizes a graph-read node's absence under `aperture`.
fn graph_absence(
    aperture: &NodeAperture<'_>,
    node: NodeKey,
    known: Option<TypeId>,
) -> Result<TypeId, EffectFrameError> {
    {
        match (aperture, known) {
            (NodeAperture::Typed(_), Some(known)) => Ok(known),
            (NodeAperture::Typed(_), None) => aperture
                .absent_type(node)
                .ok_or_else(|| EffectRangeReadError::FootprintLawViolation.into()),
            (NodeAperture::Untyped(_), _) => {
                Err(EffectRangeReadError::FootprintLawViolation.into())
            }
        }
    }
}

/// [`RecordedNodeAccess`] without recording: it resolves what the recording
/// access would deliver, and refuses what it would refuse under the frame's
/// footprint law, but records no reading, footprint entry, authorization or
/// charge. Steps and allocations it charges go to the continuation's meter,
/// which is discarded.
pub(crate) struct PeekedNodeAccess<'r, 'f> {
    reads: &'r EffectRangeReadSession<'f>,
    aperture: &'r NodeAperture<'r>,
}

impl NodeAtomAccess for PeekedNodeAccess<'_, '_> {
    type Error = EffectFrameError;
    fn basis(&self) -> ReadBasis {
        self.reads.basis()
    }
    fn contains(&self, node: NodeKey) -> bool {
        self.aperture.absent_type(node).is_some()
    }
    fn atom(
        &mut self,
        node: NodeKey,
        expected: TypeId,
        max_bytes: u64,
        _meter: &mut Meter,
    ) -> Result<Result<&[u8], ReadObstruction>, Self::Error> {
        if matches!(self.aperture, NodeAperture::Typed(_))
            && self.aperture.absent_type(node).is_none()
        {
            return Err(EffectRangeReadError::FootprintLawViolation.into());
        }
        let absent = match self.aperture {
            NodeAperture::Typed(_) => self.aperture.absent_type(node),
            NodeAperture::Untyped(_) => None,
        };
        // Any obstruction stands for all: the continuation needs only
        // whether a value is delivered.
        Ok(self
            .reads
            .peek_typed_atom(node, absent, expected, max_bytes)?
            .ok_or(ReadObstruction::Missing))
    }
    fn scan_ceiling(&self) -> u64 {
        match self.aperture {
            NodeAperture::Typed(_) => self.reads.graph_scan_ceiling(),
            NodeAperture::Untyped(_) => 0,
        }
    }
    fn outgoing(
        &mut self,
        range: crate::OutgoingEdgeRange,
        source_type: Option<TypeId>,
        allowance: u64,
        _meter: &mut Meter,
    ) -> Result<Outgoing, Self::Error> {
        let absent = graph_absence(self.aperture, range.source, source_type)?;
        self.reads.peek_graph_range(range, absent, allowance)
    }
    fn material(
        &mut self,
        node: NodeKey,
        referrer: Option<TypeId>,
        max_bytes: u64,
        _meter: &mut Meter,
    ) -> Result<Material<'_>, Self::Error> {
        let absent = graph_absence(self.aperture, node, referrer)?;
        self.reads.peek_material(node, absent, max_bytes)
    }
}

impl EffectRangeReadSession<'_> {
    /// The bytes [`Self::record_atom`] would deliver for `key`, recording
    /// nothing: no reading, footprint, authorization or charge. It is the
    /// read of the charge-only continuation after a failed read (echo#1263),
    /// which charges what a later independent read delivers without making
    /// it part of the evaluation. It decides presence, kind, type and length
    /// as the recording read does.
    pub(super) fn peek_atom(
        &self,
        key: NodeKey,
        expected: TypeId,
        max_bytes: u64,
    ) -> Option<&[u8]> {
        let store = self.frontier.state().store(&key.warp_id)?;
        store.node(&key.local_id)?;
        match store.node_attachment(&key.local_id)? {
            AttachmentValue::Atom(atom)
                if atom.type_id == expected
                    && u64::try_from(atom.bytes.len()).is_ok_and(|length| length <= max_bytes) =>
            {
                Some(&atom.bytes)
            }
            _ => None,
        }
    }

    /// What the recording atom read for `key` would deliver, recording
    /// nothing, for the charge-only continuation (echo#1263, F5 of #1268).
    /// Under a typed aperture (`absent` is the key's absent-node type) it
    /// refuses what [`Self::record_typed_atom`] refuses: a warp no permitted
    /// portal reaches, and a node, portal or atom type the footprint law
    /// does not grant. `Ok(None)` is an authored obstruction.
    pub(super) fn peek_typed_atom(
        &self,
        key: NodeKey,
        absent: Option<TypeId>,
        expected: TypeId,
        max_bytes: u64,
    ) -> Result<Option<&[u8]>, EffectFrameError> {
        use super::typed_reads::ReadPermission;
        let Some(absent_type) = absent else {
            return Ok(self.peek_atom(key, expected, max_bytes));
        };
        self.peek_reachable(key.warp_id)?;
        let store = self.frontier.state().store(&key.warp_id);
        let Some(node) = store.and_then(|store| store.node(&key.local_id)) else {
            self.peek_authorize(SlotId::Node(key), absent_type, ReadPermission::Node)?;
            return Ok(None);
        };
        let value = store.and_then(|store| store.node_attachment(&key.local_id));
        let portal = matches!(value, Some(AttachmentValue::Descend(_)));
        self.peek_authorize(
            SlotId::Node(key),
            node.ty,
            if portal {
                ReadPermission::Portal
            } else {
                ReadPermission::Node
            },
        )?;
        let (ty, permission) = match value {
            Some(AttachmentValue::Descend(_)) => (node.ty, ReadPermission::Portal),
            Some(AttachmentValue::Atom(atom)) => (atom.type_id, ReadPermission::Atom),
            None => (expected, ReadPermission::Atom),
        };
        self.peek_authorize(
            SlotId::Attachment(AttachmentKey::node_alpha(key)),
            ty,
            permission,
        )?;
        Ok(self.peek_atom(key, expected, max_bytes))
    }

    fn record_atom(
        &mut self,
        key: NodeKey,
        expected: TypeId,
        max_bytes: u64,
        meter: &mut Meter,
    ) -> Result<Result<&[u8], ReadObstruction>, EffectFrameError> {
        let frontier = self.frontier;
        if !self.charge(1, 64, OBSERVATION_STORAGE_BYTES, Some(&mut *meter)) {
            return Err(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded));
        }
        let store = frontier.state().store(&key.warp_id);
        let node = store.and_then(|store| store.node(&key.local_id));
        self.readings
            .insert(SlotId::Node(key), SlotReading::Node(node.cloned()));
        self.footprint.n_read.insert(key);
        if node.is_none() {
            return Ok(Err(ReadObstruction::Missing));
        }
        let value = store.and_then(|store| store.node_attachment(&key.local_id));
        // Reading a length is bounded metadata access. Reserve the full value
        // before retaining it or inspecting its payload/type for the program.
        let payload = match value {
            Some(AttachmentValue::Atom(atom)) => u64::try_from(atom.bytes.len())
                .map_err(|_| EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))?,
            _ => 0,
        };
        let read_bytes = 64_u64
            .checked_add(payload)
            .ok_or(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))?;
        let storage = OBSERVATION_STORAGE_BYTES
            .checked_add(payload)
            .ok_or(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))?;
        if !self.charge(1, read_bytes, storage, Some(meter)) {
            return Err(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded));
        }
        let attachment = AttachmentKey::node_alpha(key);
        self.readings.insert(
            SlotId::Attachment(attachment),
            SlotReading::Attachment(value.cloned()),
        );
        self.footprint.a_read.insert(attachment);
        Ok(match value {
            None => Err(ReadObstruction::Missing),
            Some(AttachmentValue::Descend(_)) => Err(ReadObstruction::AtomRequired),
            Some(AttachmentValue::Atom(atom)) if atom.type_id != expected => {
                Err(ReadObstruction::TypeMismatch)
            }
            Some(AttachmentValue::Atom(atom)) if payload > max_bytes => {
                Err(ReadObstruction::AtomTooLarge)
            }
            Some(AttachmentValue::Atom(atom)) => Ok(&atom.bytes),
        })
    }
}

pub(crate) enum NodeAperture<'a> {
    Untyped(&'a [NodeKey]),
    Typed(&'a [super::TypedNodeRead]),
}
impl NodeAperture<'_> {
    pub(crate) fn validate(&self) -> Result<(), crate::edict_read::ReadError> {
        match self {
            Self::Untyped(nodes) => crate::edict_read::ReadView::validate_aperture(nodes),
            Self::Typed(nodes)
                if nodes.len() <= 65536
                    && nodes.windows(2).all(|pair| pair[0].node < pair[1].node) =>
            {
                Ok(())
            }
            Self::Typed(_) => Err(crate::edict_read::ReadError::InvalidAperture),
        }
    }
    fn absent_type(&self, key: NodeKey) -> Option<TypeId> {
        match self {
            Self::Untyped(nodes) => nodes.binary_search(&key).ok().map(|_| TypeId([0; 32])),
            Self::Typed(nodes) => nodes
                .binary_search_by_key(&key, |node| node.node)
                .ok()
                .map(|index| nodes[index].absent_node_type),
        }
    }
}

impl EffectRangeReadSession<'_> {
    pub(super) fn record_typed_atom(
        &mut self,
        key: NodeKey,
        absent_type: TypeId,
        expected: TypeId,
        max_bytes: u64,
        meter: &mut Meter,
    ) -> Result<Result<&[u8], ReadObstruction>, EffectFrameError> {
        use super::typed_reads::ReadPermission;
        self.reachable(key.warp_id, meter)?;
        let frontier = self.frontier;
        if !self.charge(1, 64, OBSERVATION_STORAGE_BYTES, Some(&mut *meter)) {
            return Err(EffectRangeReadError::BudgetExceeded.into());
        }
        let store = frontier.state().store(&key.warp_id);
        let node = store.and_then(|store| store.node(&key.local_id));
        let Some(node) = node else {
            self.authorize(SlotId::Node(key), absent_type, ReadPermission::Node, meter)?;
            self.readings
                .insert(SlotId::Node(key), SlotReading::Node(None));
            self.footprint.n_read.insert(key);
            return Ok(Err(ReadObstruction::Missing));
        };
        // Attachment kind/type/length are bounded metadata, never payload data.
        if !self.charge(1, 64, OBSERVATION_STORAGE_BYTES, Some(&mut *meter)) {
            return Err(EffectRangeReadError::BudgetExceeded.into());
        }
        let value = store.and_then(|store| store.node_attachment(&key.local_id));
        let portal = matches!(value, Some(AttachmentValue::Descend(_)));
        let permission = if portal {
            ReadPermission::Portal
        } else {
            ReadPermission::Node
        };
        self.authorize(SlotId::Node(key), node.ty, permission, meter)?;
        self.readings
            .insert(SlotId::Node(key), SlotReading::Node(Some(node.clone())));
        self.footprint.n_read.insert(key);
        let attachment = AttachmentKey::node_alpha(key);
        let (ty, permission) = match value {
            Some(AttachmentValue::Descend(_)) => (node.ty, ReadPermission::Portal),
            Some(AttachmentValue::Atom(atom)) => (atom.type_id, ReadPermission::Atom),
            None => (expected, ReadPermission::Atom),
        };
        self.authorize(SlotId::Attachment(attachment), ty, permission, meter)?;
        let payload = match value {
            Some(AttachmentValue::Atom(atom)) => {
                u64::try_from(atom.bytes.len()).map_err(|_| EffectRangeReadError::BudgetExceeded)?
            }
            _ => 0,
        };
        if !self.charge(0, payload, payload, Some(meter)) {
            return Err(EffectRangeReadError::BudgetExceeded.into());
        }
        self.readings.insert(
            SlotId::Attachment(attachment),
            SlotReading::Attachment(value.cloned()),
        );
        self.footprint.a_read.insert(attachment);
        Ok(match value {
            None => Err(ReadObstruction::Missing),
            Some(AttachmentValue::Descend(_)) => Err(ReadObstruction::AtomRequired),
            Some(AttachmentValue::Atom(atom)) if atom.type_id != expected => {
                Err(ReadObstruction::TypeMismatch)
            }
            Some(AttachmentValue::Atom(_)) if payload > max_bytes => {
                Err(ReadObstruction::AtomTooLarge)
            }
            Some(AttachmentValue::Atom(atom)) => Ok(&atom.bytes),
        })
    }
}
