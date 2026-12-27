// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Declared-key selection for effect programs (O12, G4; ruling C017 condition 2).
//!
//! A key declaration is a list of key templates. Selection fills each
//! template's components from the invocation's canonical input bytes or from
//! constants, and never reads the graph. Keys are prefixes of canonical slot
//! paths `warp / class / local / sub`: a shorter key covers every slot under
//! it. Two key sets interfere when a key of one is a prefix of a key of the
//! other and at least one of the two is a write. Coverage checks a derived
//! footprint (recorded reads, validation reads and proposal targets) against
//! the declared keys. The contract is `one-admission-path.md`, "Declared-key
//! selection (ruling C019)".
#![deny(clippy::arithmetic_side_effects)]
use crate::edict_pure::values::{array, bytes, map, number, text};
use crate::{AttachmentKey, AttachmentOwner, AttachmentPlane, Footprint, Hash, SlotId, WarpId};
use echo_edict_canonical::{decode_canonical_cbor_v1, CanonicalValueV1 as Value};
use std::collections::BTreeMap;

/// Most templates one declaration may carry, and so most selected keys.
pub const EFFECT_KEY_TEMPLATE_LIMIT_V1: usize = 256;
/// Most map segments one input path may name.
pub const EFFECT_KEY_INPUT_PATH_LIMIT_V1: usize = 8;
/// Largest declaration or input accepted by selection, in bytes.
pub const EFFECT_KEY_BYTES_LIMIT_V1: usize = 65_536;
const DOMAIN: &[u8] = b"echo:effect-key-declaration:v1\0";

/// Refusal of a declaration, of a selection, or of a footprint's coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EffectKeyError {
    /// The declaration is not an exact canonical key declaration.
    #[error("invalid effect key declaration")]
    InvalidDeclaration,
    /// The declaration has more than [`EFFECT_KEY_TEMPLATE_LIMIT_V1`] templates.
    #[error("effect key declaration has too many templates")]
    TooManyTemplates,
    /// The invocation input is not bounded canonical CBOR.
    #[error("invocation input is not bounded canonical CBOR")]
    InvalidInput,
    /// An input path names no 32-byte value in the invocation input.
    #[error("invocation input lacks a declared key component")]
    MissingInputComponent,
}

/// A recorded dependency or proposal target that no declared key covers.
///
/// This is the `RefusedOutsideKeys` condition of the key-selection contract;
/// it never becomes a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EffectKeyCoverageError {
    /// A slot outside every declared key of sufficient mode.
    #[error("{slot:?} ({mode:?}) is outside the declared keys")]
    Uncovered {
        /// The first uncovered slot, in canonical path order.
        slot: EffectKeyPath,
        /// Whether the slot was read or written.
        mode: EffectKeyMode,
    },
    /// A boundary port, which has no key path.
    #[error("a boundary port is outside every declared key")]
    BoundaryPort,
}

/// Access a key reserves. A write key also covers reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectKeyMode {
    /// Read only.
    Read,
    /// Read and write.
    Write,
}

/// Slot class of a key path, in canonical order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectKeyClass {
    /// A node record; `local` is the node.
    Node,
    /// An edge record; `local` is the edge.
    Edge,
    /// A node-owned attachment; `local` is the node, `sub` the plane.
    NodeAttachment,
    /// An edge-owned attachment; `local` is the edge, `sub` the plane.
    EdgeAttachment,
    /// An outgoing-edge range; `local` is the source node, `sub` the edge type.
    OutgoingRange,
}

impl EffectKeyClass {
    fn from_code(code: u64) -> Option<Self> {
        Some(match code {
            0 => Self::Node,
            1 => Self::Edge,
            2 => Self::NodeAttachment,
            3 => Self::EdgeAttachment,
            4 => Self::OutgoingRange,
            _ => return None,
        })
    }
    const fn has_sub(self) -> bool {
        matches!(
            self,
            Self::NodeAttachment | Self::EdgeAttachment | Self::OutgoingRange
        )
    }
}

/// A canonical slot path or one of its prefixes.
///
/// A full path names one slot; a prefix names every slot below it. The
/// fields are filled left to right: `class` needs `warp`, `local` needs
/// `class`, `sub` needs `local` and a class that has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EffectKeyPath {
    /// WARP instance.
    pub warp: WarpId,
    /// Slot class, or every class.
    pub class: Option<EffectKeyClass>,
    /// Node, edge or range-source local identifier, or every one.
    pub local: Option<Hash>,
    /// Attachment plane (`[plane, 0, ..]`) or range edge type, or every one.
    pub sub: Option<Hash>,
}

impl EffectKeyPath {
    /// The full path of one slot. Boundary ports have no path.
    #[must_use]
    pub fn of_slot(slot: SlotId) -> Option<Self> {
        let full = |warp, class, local, sub| Self {
            warp,
            class: Some(class),
            local: Some(local),
            sub,
        };
        Some(match slot {
            SlotId::Node(key) => full(key.warp_id, EffectKeyClass::Node, key.local_id.0, None),
            SlotId::Edge(key) => full(key.warp_id, EffectKeyClass::Edge, key.local_id.0, None),
            SlotId::Attachment(AttachmentKey { owner, plane }) => {
                let plane = Some(plane_sub(plane));
                match owner {
                    AttachmentOwner::Node(node) => full(
                        node.warp_id,
                        EffectKeyClass::NodeAttachment,
                        node.local_id.0,
                        plane,
                    ),
                    AttachmentOwner::Edge(edge) => full(
                        edge.warp_id,
                        EffectKeyClass::EdgeAttachment,
                        edge.local_id.0,
                        plane,
                    ),
                }
            }
            SlotId::OutgoingEdges(range) => full(
                range.source.warp_id,
                EffectKeyClass::OutgoingRange,
                range.source.local_id.0,
                Some(range.edge_type.0),
            ),
            SlotId::Port(_) => return None,
        })
    }

    /// Whether `self` is `other` or one of its prefixes.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        fn part<T: PartialEq>(mine: Option<T>, theirs: Option<T>) -> bool {
            mine.is_none() || mine == theirs
        }
        self.warp == other.warp
            && part(self.class, other.class)
            && part(self.local, other.local)
            && part(self.sub, other.sub)
    }

    /// Whether the two paths name a common slot.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.covers(other) || other.covers(self)
    }

    /// `self` and each of its proper prefixes, longest first.
    fn prefixes(self) -> impl Iterator<Item = Self> {
        let mut next = Some(self);
        std::iter::from_fn(move || {
            let current = next?;
            next = if current.sub.is_some() {
                Some(Self {
                    sub: None,
                    ..current
                })
            } else if current.local.is_some() {
                Some(Self {
                    local: None,
                    ..current
                })
            } else if current.class.is_some() {
                Some(Self {
                    class: None,
                    ..current
                })
            } else {
                None
            };
            Some(current)
        })
    }
}

fn plane_sub(plane: AttachmentPlane) -> Hash {
    let mut sub = [0; 32];
    if plane == AttachmentPlane::Beta {
        sub[0] = 1;
    }
    sub
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Component {
    Constant(Hash),
    Input(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Template {
    mode: EffectKeyMode,
    warp: Component,
    class: Option<EffectKeyClass>,
    local: Option<Component>,
    sub: Option<Component>,
}

/// A decoded key declaration: the key function of one effect package.
///
/// Its identity is the declared-key reference that ruling C018 places in a
/// package's `effect_profile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectKeyDeclaration {
    templates: Vec<Template>,
    identity: Hash,
}

impl EffectKeyDeclaration {
    /// Decodes a canonical declaration `{"keys": [template, ..]}`.
    ///
    /// A template is a map with `mode` (0 read, 1 write), `warp`, and
    /// optionally `class` (0 node, 1 edge, 2 node attachment, 3 edge
    /// attachment, 4 outgoing range), `local` (needs `class`) and `sub`
    /// (needs `local` and a class with a sub-component). A component is
    /// `{"const": bytes32}` or `{"input": [text, ..]}`, a path of one to
    /// [`EFFECT_KEY_INPUT_PATH_LIMIT_V1`] map fields of the invocation input.
    ///
    /// # Errors
    /// [`EffectKeyError::InvalidDeclaration`] for noncanonical or malformed
    /// bytes, unknown fields, a component out of order or a duplicate
    /// template; [`EffectKeyError::TooManyTemplates`] above the limit.
    pub fn from_canonical_bytes(declaration: &[u8]) -> Result<Self, EffectKeyError> {
        let invalid = |_| EffectKeyError::InvalidDeclaration;
        if declaration.len() > EFFECT_KEY_BYTES_LIMIT_V1 {
            return Err(EffectKeyError::InvalidDeclaration);
        }
        let value = decode_canonical_cbor_v1(declaration)
            .map_err(|_| EffectKeyError::InvalidDeclaration)?;
        let [(Value::Text(name), keys)] = map(&value).map_err(invalid)? else {
            return Err(EffectKeyError::InvalidDeclaration);
        };
        if name != "keys" {
            return Err(EffectKeyError::InvalidDeclaration);
        }
        let keys = array(keys).map_err(invalid)?;
        if keys.len() > EFFECT_KEY_TEMPLATE_LIMIT_V1 {
            return Err(EffectKeyError::TooManyTemplates);
        }
        let mut templates = Vec::with_capacity(keys.len());
        for key in keys {
            let template = template(key).ok_or(EffectKeyError::InvalidDeclaration)?;
            if templates.contains(&template) {
                return Err(EffectKeyError::InvalidDeclaration);
            }
            templates.push(template);
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(DOMAIN);
        hasher.update(declaration);
        Ok(Self {
            templates,
            identity: hasher.finalize().into(),
        })
    }

    /// Domain-separated BLAKE3 identity of the exact declaration bytes.
    #[must_use]
    pub const fn identity(&self) -> Hash {
        self.identity
    }

    /// Selects the declared keys of one invocation from its canonical input
    /// bytes alone. There is no graph parameter: selection cannot consult
    /// state. Work is bounded by the template, path and byte limits.
    ///
    /// # Errors
    /// [`EffectKeyError::InvalidInput`] for input that is not bounded
    /// canonical CBOR; [`EffectKeyError::MissingInputComponent`] when an
    /// input path does not end at a 32-byte byte string.
    pub fn select(&self, input: &[u8]) -> Result<DeclaredEffectKeys, EffectKeyError> {
        if input.len() > EFFECT_KEY_BYTES_LIMIT_V1 {
            return Err(EffectKeyError::InvalidInput);
        }
        let input = decode_canonical_cbor_v1(input).map_err(|_| EffectKeyError::InvalidInput)?;
        let mut keys = BTreeMap::new();
        for template in &self.templates {
            let resolve = |component: &Component| resolve(component, &input);
            let path = EffectKeyPath {
                warp: WarpId(resolve(&template.warp)?),
                class: template.class,
                local: template.local.as_ref().map(resolve).transpose()?,
                sub: template.sub.as_ref().map(resolve).transpose()?,
            };
            let mode = keys.entry(path).or_insert(template.mode);
            *mode = (*mode).max(template.mode);
        }
        Ok(DeclaredEffectKeys { keys })
    }
}

fn template(value: &Value) -> Option<Template> {
    let mut mode = None;
    let mut warp = None;
    let mut class = None;
    let mut local = None;
    let mut sub = None;
    for (name, value) in map(value).ok()? {
        let slot = match text(name).ok()? {
            "mode" => {
                mode = Some(match number(value).ok()? {
                    0 => EffectKeyMode::Read,
                    1 => EffectKeyMode::Write,
                    _ => return None,
                });
                continue;
            }
            "class" => {
                class = Some(EffectKeyClass::from_code(number(value).ok()?)?);
                continue;
            }
            "warp" => &mut warp,
            "local" => &mut local,
            "sub" => &mut sub,
            _ => return None,
        };
        *slot = Some(component(value)?);
    }
    let class_has_sub = class.is_some_and(EffectKeyClass::has_sub);
    if (local.is_some() && class.is_none())
        || (sub.is_some() && (local.is_none() || !class_has_sub))
    {
        return None;
    }
    // An attachment sub is a plane: a constant naming alpha or beta.
    if matches!(
        class,
        Some(EffectKeyClass::NodeAttachment | EffectKeyClass::EdgeAttachment)
    ) && sub.as_ref().is_some_and(|sub| {
        !matches!(sub, Component::Constant(value)
            if *value == plane_sub(AttachmentPlane::Alpha)
                || *value == plane_sub(AttachmentPlane::Beta))
    }) {
        return None;
    }
    Some(Template {
        mode: mode?,
        warp: warp?,
        class,
        local,
        sub,
    })
}

fn component(value: &Value) -> Option<Component> {
    let [(Value::Text(kind), value)] = map(value).ok()? else {
        return None;
    };
    match kind.as_str() {
        "const" => bytes(value).ok()?.try_into().ok().map(Component::Constant),
        "input" => {
            let path = array(value).ok()?;
            if path.is_empty() || path.len() > EFFECT_KEY_INPUT_PATH_LIMIT_V1 {
                return None;
            }
            path.iter()
                .map(|segment| text(segment).ok().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .map(Component::Input)
        }
        _ => None,
    }
}

fn resolve(component: &Component, input: &Value) -> Result<Hash, EffectKeyError> {
    let missing = |_| EffectKeyError::MissingInputComponent;
    match component {
        Component::Constant(value) => Ok(*value),
        Component::Input(path) => {
            let mut value = input;
            for segment in path {
                value = crate::edict_pure::values::field(value, segment).map_err(missing)?;
            }
            bytes(value)
                .map_err(missing)?
                .try_into()
                .map_err(|_| EffectKeyError::MissingInputComponent)
        }
    }
}

/// The keys one invocation reserves, each with its strongest mode.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeclaredEffectKeys {
    keys: BTreeMap<EffectKeyPath, EffectKeyMode>,
}

impl DeclaredEffectKeys {
    pub(crate) fn include(&mut self, other: Self) {
        for (key, mode) in other.keys {
            self.keys
                .entry(key)
                .and_modify(|old| *old = (*old).max(mode))
                .or_insert(mode);
        }
    }
    /// Keys in canonical path order.
    pub fn iter(&self) -> impl Iterator<Item = (&EffectKeyPath, &EffectKeyMode)> {
        self.keys.iter()
    }

    /// Number of distinct keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether no key is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The typed node aperture of an evaluation in a Tick (ruling C023): one
    /// read for each full node key, in canonical path order, with the host
    /// policy's absent-node type. Node prefixes add no aperture entry.
    #[must_use]
    pub fn node_aperture(&self, absent_node_type: crate::TypeId) -> Vec<super::TypedNodeRead> {
        self.keys
            .keys()
            .filter(|path| path.class == Some(EffectKeyClass::Node))
            .filter_map(|path| {
                path.local.map(|local| super::TypedNodeRead {
                    node: crate::NodeKey {
                        warp_id: path.warp,
                        local_id: crate::NodeId(local),
                    },
                    absent_node_type,
                })
            })
            .collect()
    }

    /// The outgoing-range edge types an evaluation in a Tick may read
    /// (ruling C023): the edge type of each range key that names one,
    /// distinct and ascending. A range prefix without an edge type adds
    /// none, so it grants no range read.
    #[must_use]
    pub fn range_edge_types(&self) -> Vec<crate::TypeId> {
        let mut types = self
            .keys
            .keys()
            .filter(|path| path.class == Some(EffectKeyClass::OutgoingRange))
            .filter_map(|path| path.sub.map(crate::TypeId))
            .collect::<Vec<_>>();
        types.sort_unstable();
        types.dedup();
        types
    }

    /// Whether the two reservations overlap with a write on either side.
    ///
    /// Disjoint reservations have no write/read or write/write interference
    /// once each footprint passes [`Self::check_coverage`]. The converse does
    /// not hold: overlapping keys may serialize work that would not conflict.
    /// The comparison is at most the product of the two key counts.
    #[must_use]
    pub fn interferes_with(&self, other: &Self) -> bool {
        self.keys.iter().any(|(mine, my_mode)| {
            other.keys.iter().any(|(theirs, their_mode)| {
                (*my_mode == EffectKeyMode::Write || *their_mode == EffectKeyMode::Write)
                    && mine.overlaps(theirs)
            })
        })
    }

    /// A known footprint read as exact keys, one full slot path per slot,
    /// with its strongest mode (ruling C021 rule 1: an accepted fixed
    /// operation's holding). Boundary ports have no path and are left out;
    /// an effect never holds one (C021 rule 3).
    #[must_use]
    pub fn exact_of_footprint(footprint: &Footprint) -> Self {
        let mut keys = BTreeMap::new();
        let writes = footprint
            .n_write
            .iter()
            .map(|key| SlotId::Node(*key))
            .chain(footprint.e_write.iter().map(|key| SlotId::Edge(*key)))
            .chain(footprint.a_write.iter().map(|key| SlotId::Attachment(*key)))
            .chain(
                footprint
                    .r_write
                    .iter()
                    .map(|key| SlotId::OutgoingEdges(*key)),
            );
        let reads = footprint
            .n_read
            .iter()
            .map(|key| SlotId::Node(*key))
            .chain(footprint.e_read.iter().map(|key| SlotId::Edge(*key)))
            .chain(footprint.a_read.iter().map(|key| SlotId::Attachment(*key)))
            .chain(
                footprint
                    .r_read
                    .iter()
                    .map(|key| SlotId::OutgoingEdges(*key)),
            );
        for (slots, mode) in [
            (writes.collect::<Vec<_>>(), EffectKeyMode::Write),
            (reads.collect::<Vec<_>>(), EffectKeyMode::Read),
        ] {
            for path in slots.into_iter().filter_map(EffectKeyPath::of_slot) {
                let held = keys.entry(path).or_insert(mode);
                if mode > *held {
                    *held = mode;
                }
            }
        }
        Self { keys }
    }

    fn covers(&self, slot: EffectKeyPath, mode: EffectKeyMode) -> bool {
        slot.prefixes()
            .any(|prefix| self.keys.get(&prefix).is_some_and(|held| *held >= mode))
    }

    /// Checks that every read and write of `footprint` lies under a declared
    /// key, a write under a write key. Present and absent reads are both in a
    /// derived footprint's read sets, so both are checked. Boundary ports
    /// have no key path and are never covered.
    ///
    /// # Errors
    /// The first uncovered slot, writes before reads, each in path order.
    pub fn check_coverage(&self, footprint: &Footprint) -> Result<(), EffectKeyCoverageError> {
        let slots = |write: bool| {
            let nodes = if write {
                &footprint.n_write
            } else {
                &footprint.n_read
            };
            let edges = if write {
                &footprint.e_write
            } else {
                &footprint.e_read
            };
            let attachments = if write {
                &footprint.a_write
            } else {
                &footprint.a_read
            };
            let ranges = if write {
                &footprint.r_write
            } else {
                &footprint.r_read
            };
            let mut paths = nodes
                .iter()
                .map(|key| SlotId::Node(*key))
                .chain(edges.iter().map(|key| SlotId::Edge(*key)))
                .chain(attachments.iter().map(|key| SlotId::Attachment(*key)))
                .chain(ranges.iter().map(|key| SlotId::OutgoingEdges(*key)))
                .filter_map(EffectKeyPath::of_slot)
                .collect::<Vec<_>>();
            paths.sort_unstable();
            paths
        };
        for (write, mode) in [(true, EffectKeyMode::Write), (false, EffectKeyMode::Read)] {
            if let Some(slot) = slots(write)
                .into_iter()
                .find(|slot| !self.covers(*slot, mode))
            {
                return Err(EffectKeyCoverageError::Uncovered { slot, mode });
            }
        }
        if footprint
            .b_in
            .iter()
            .chain(footprint.b_out.iter())
            .next()
            .is_some()
        {
            return Err(EffectKeyCoverageError::BoundaryPort);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code fails loudly"
)]
#[path = "keys_tests.rs"]
mod tests;
