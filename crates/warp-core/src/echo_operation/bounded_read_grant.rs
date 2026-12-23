// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the bounded-read grant document `EchoBoundedReadGrantV1`
//! of ruling C009 (`docs/architecture/one-admission-path.md`, "The grant
//! document", Tables 57 to 59): its public constructor, its strict decoder,
//! its canonical encoding and its identity.
//!
//! The decoder reads the canonical CBOR bytes directly rather than through
//! the generic canonical value decoder, so that it refuses every cardinality
//! the ruling limits from its array header, before allocating for the
//! elements (C009, "Decoding"). It then requires the input to equal the
//! grant's canonical encoding, which refuses non-minimal heads, other key
//! orders and trailing bytes.
//!
//! Nothing here authorizes an aperture or checks a capability: for a bounded
//! read the aperture check is admission's (echo#1078) and the capability
//! check is evaluation's (echo#1082). `TrustedRuntimeHost::read_atom_under_grant`
//! and `TrustedRuntimeHost::discover_node_under_grant` make both themselves,
//! before they look at any state (echo#1752, echo#1794).
#![deny(clippy::arithmetic_side_effects)]

use echo_runtime_schema::WorldlineId;

use super::{domain_hash, Hash};
use crate::{NodeId, NodeKey, WarpId};

/// The `schema` value of the grant document (C009, Table 57).
const GRANT_SCHEMA: &str = "echo.bounded-read-grant/v1";

/// The identity domain of the grant document (C009, Table 57).
const GRANT_IDENTITY_DOMAIN: &[u8] = b"echo:bounded-read-grant:v1\0";

/// The most capability labels a grant may hold: Table 59 has two labels since
/// the owner's amendment of 2026-12-23, and a header announcing more is
/// refused.
pub const MAX_BOUNDED_READ_GRANT_CAPABILITIES: usize = 2;

/// The most authorization entries a grant may hold (C009, Table 57).
pub const MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS: usize = 64;

/// The most node keys all explicit entries of a grant may hold together
/// (C009, Table 57; equal to the aperture limit).
pub const MAX_BOUNDED_READ_GRANT_NODE_KEYS: usize = 65_536;

/// A capability label of the current grant format (C009, Table 59).
///
/// The variants are in the order of their labels' bytes, which is the order a
/// grant lists them in. Neither implies the other, and a grant without labels
/// confers neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EchoBoundedReadCapabilityV1 {
    /// `Discover`: whether a node the grant covers is present or absent, and
    /// the type of one that is present. It gives no content, and no authored
    /// read needs it or is satisfied by it.
    Discover,
    /// `ReadAtoms`: the content of a node the grant covers, and nothing of a
    /// node that is absent. It is needed by a plan with a typed atom read; the
    /// oracle's `Capability::ReadAtoms`.
    ReadAtoms,
}

impl EchoBoundedReadCapabilityV1 {
    /// Returns the label written in the grant document.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Discover => "Discover",
            Self::ReadAtoms => "ReadAtoms",
        }
    }

    fn from_label(label: &[u8]) -> Option<Self> {
        match label {
            b"Discover" => Some(Self::Discover),
            b"ReadAtoms" => Some(Self::ReadAtoms),
            _ => None,
        }
    }
}

/// One authorization map of the grant document (C009, Table 58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoBoundedReadAuthorizationV1 {
    /// Exactly the listed node keys on the worldline, in strictly ascending
    /// (warp, node) order. An empty list authorizes only the empty aperture.
    Nodes {
        /// The worldline the entry authorizes.
        worldline_id: WorldlineId,
        /// The authorized node keys.
        nodes: Vec<NodeKey>,
    },
    /// Every node key on the worldline, including nodes created later.
    WholeWorldline {
        /// The worldline the entry authorizes.
        worldline_id: WorldlineId,
    },
}

impl EchoBoundedReadAuthorizationV1 {
    /// Returns the worldline the entry authorizes.
    #[must_use]
    pub const fn worldline_id(&self) -> &WorldlineId {
        match self {
            Self::Nodes { worldline_id, .. } | Self::WholeWorldline { worldline_id } => {
                worldline_id
            }
        }
    }
}

/// Why a grant document was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EchoBoundedReadGrantErrorV1 {
    /// The bytes end early, use an unsupported CBOR form, or hold a value of
    /// the wrong type for its field.
    #[error("grant is malformed: {detail}")]
    Malformed {
        /// The stable fact that failed.
        detail: &'static str,
    },
    /// The bytes decode but differ from the grant's canonical encoding.
    #[error("grant bytes are not its canonical encoding")]
    NotCanonical,
    /// The `schema` value is not `echo.bounded-read-grant/v1`.
    #[error("grant schema is unsupported")]
    UnsupportedSchema,
    /// A map holds a field its exact field set does not name.
    #[error("grant holds an unexpected field")]
    UnexpectedField,
    /// A required field is absent.
    #[error("grant lacks the field {field}")]
    MissingField {
        /// The absent field.
        field: &'static str,
    },
    /// A capability label is not in Table 59.
    #[error("grant names an unknown capability")]
    UnknownCapability,
    /// The capability array announces more labels than the limit.
    #[error("grant announces {announced} capability labels")]
    TooManyCapabilities {
        /// The announced count.
        announced: u64,
    },
    /// Capability labels are not strictly ascending.
    #[error("grant capabilities are not strictly ascending")]
    CapabilitiesNotAscending,
    /// The authorization array announces more entries than the limit.
    #[error("grant announces {announced} authorizations")]
    TooManyAuthorizations {
        /// The announced count.
        announced: u64,
    },
    /// The node keys of all entries together exceed the limit.
    #[error("grant reaches {total} node keys")]
    TooManyNodeKeys {
        /// The running total when the limit was passed.
        total: u64,
    },
    /// Authorizations are not strictly ascending by worldline bytes.
    #[error("grant authorizations are not strictly ascending by worldline")]
    AuthorizationsNotAscending,
    /// Node keys of an entry are not strictly ascending (warp, node).
    #[error("grant nodes are not strictly ascending by warp, then node")]
    NodesNotAscending,
    /// `whole_worldline` is `false`.
    #[error("grant writes whole_worldline as false")]
    WholeWorldlineFalse,
    /// An authorization map has both `nodes` and `whole_worldline`.
    #[error("grant authorization has both nodes and whole_worldline")]
    BothAuthorizationShapes,
    /// An authorization map has neither `nodes` nor `whole_worldline`.
    #[error("grant authorization has neither nodes nor whole_worldline")]
    NoAuthorizationShape,
}

type GrantError = EchoBoundedReadGrantErrorV1;

/// The bounded-read grant document of ruling C009: the read capabilities and
/// the authorized read apertures an invocation's `authority_grant_identity`
/// names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoBoundedReadGrantV1 {
    capabilities: Vec<EchoBoundedReadCapabilityV1>,
    read_authorizations: Vec<EchoBoundedReadAuthorizationV1>,
}

impl EchoBoundedReadGrantV1 {
    /// Builds a grant (C009, "Constructing a grant without the read
    /// capability", step 1).
    ///
    /// # Errors
    /// Refuses the limits, orders and shapes of Tables 57 and 58.
    pub fn new(
        capabilities: Vec<EchoBoundedReadCapabilityV1>,
        read_authorizations: Vec<EchoBoundedReadAuthorizationV1>,
    ) -> Result<Self, GrantError> {
        if capabilities.len() > MAX_BOUNDED_READ_GRANT_CAPABILITIES {
            return Err(GrantError::TooManyCapabilities {
                announced: count(capabilities.len()),
            });
        }
        if !capabilities.windows(2).all(|pair| match pair {
            [earlier, later] => earlier < later,
            _ => true,
        }) {
            return Err(GrantError::CapabilitiesNotAscending);
        }
        if read_authorizations.len() > MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS {
            return Err(GrantError::TooManyAuthorizations {
                announced: count(read_authorizations.len()),
            });
        }
        let mut total: usize = 0;
        for authorization in &read_authorizations {
            if let EchoBoundedReadAuthorizationV1::Nodes { nodes, .. } = authorization {
                total = add_node_keys(total, nodes.len())?;
                if !nodes_ascending(nodes) {
                    return Err(GrantError::NodesNotAscending);
                }
            }
        }
        let worldlines_ascending = read_authorizations.windows(2).all(|pair| match pair {
            [earlier, later] => earlier.worldline_id().as_bytes() < later.worldline_id().as_bytes(),
            _ => true,
        });
        if !worldlines_ascending {
            return Err(GrantError::AuthorizationsNotAscending);
        }
        Ok(Self {
            capabilities,
            read_authorizations,
        })
    }

    /// Decodes a grant from its canonical bytes.
    ///
    /// # Errors
    /// Refuses everything Tables 57 to 59 and C009 "Decoding" refuse; each
    /// limited count is refused from its header, before any element is read.
    pub fn from_canonical_bytes(bytes: &[u8]) -> Result<Self, GrantError> {
        let mut reader = Reader { bytes, position: 0 };
        let grant = reader.grant()?;
        if grant.to_canonical_bytes() != bytes {
            return Err(GrantError::NotCanonical);
        }
        Ok(grant)
    }

    /// Returns the grant's canonical bytes: definite lengths, minimal heads
    /// and map keys in length-first order.
    #[must_use]
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        head(&mut out, MAP, 3);
        text(&mut out, "schema");
        text(&mut out, GRANT_SCHEMA);
        text(&mut out, "capabilities");
        head(&mut out, ARRAY, count(self.capabilities.len()));
        for capability in &self.capabilities {
            text(&mut out, capability.label());
        }
        text(&mut out, "read_authorizations");
        head(&mut out, ARRAY, count(self.read_authorizations.len()));
        for authorization in &self.read_authorizations {
            head(&mut out, MAP, 2);
            match authorization {
                EchoBoundedReadAuthorizationV1::Nodes {
                    worldline_id,
                    nodes,
                } => {
                    text(&mut out, "nodes");
                    head(&mut out, ARRAY, count(nodes.len()));
                    for key in nodes {
                        head(&mut out, MAP, 2);
                        text(&mut out, "node_id");
                        byte_string(&mut out, &key.local_id.0);
                        text(&mut out, "warp_id");
                        byte_string(&mut out, &key.warp_id.0);
                    }
                    text(&mut out, "worldline_id");
                    byte_string(&mut out, worldline_id.as_bytes());
                }
                EchoBoundedReadAuthorizationV1::WholeWorldline { worldline_id } => {
                    text(&mut out, "worldline_id");
                    byte_string(&mut out, worldline_id.as_bytes());
                    text(&mut out, "whole_worldline");
                    out.push(TRUE);
                }
            }
        }
        out
    }

    /// Returns the grant's identity: BLAKE3 over the domain
    /// `echo:bounded-read-grant:v1\0`, the canonical byte length as eight
    /// little-endian bytes, and the canonical bytes (C009, Table 57).
    #[must_use]
    pub fn identity(&self) -> Hash {
        domain_hash(GRANT_IDENTITY_DOMAIN, &self.to_canonical_bytes())
    }

    /// Returns the capability labels, in ascending order.
    #[must_use]
    pub fn capabilities(&self) -> &[EchoBoundedReadCapabilityV1] {
        &self.capabilities
    }

    /// Returns whether the grant holds `capability`.
    #[must_use]
    pub fn holds(&self, capability: EchoBoundedReadCapabilityV1) -> bool {
        self.capabilities.contains(&capability)
    }

    /// The grant's capabilities as the evaluator checks them (C009,
    /// "Evaluation"): `ReadAtoms` maps to the plan's `ReadAtoms`. `Discover`
    /// maps to nothing, because no plan can need it.
    pub(crate) fn read_capabilities(&self) -> super::bounded_read::ReadCapabilities {
        self.capabilities.iter().fold(
            super::bounded_read::ReadCapabilities::none(),
            |held, capability| match capability {
                EchoBoundedReadCapabilityV1::Discover => held,
                EchoBoundedReadCapabilityV1::ReadAtoms => {
                    held.with(super::bounded_read::ReadCapability::ReadAtoms)
                }
            },
        )
    }

    /// Returns the authorizations, strictly ascending by worldline bytes.
    #[must_use]
    pub fn read_authorizations(&self) -> &[EchoBoundedReadAuthorizationV1] {
        &self.read_authorizations
    }

    /// The aperture check of C009 ("Admission", step 4): no entry for
    /// `worldline` refuses; a whole-worldline entry accepts; otherwise every
    /// declared key must be in the entry's `nodes`. Both lists are strictly
    /// ascending, so one merge pass decides set inclusion. The declared set
    /// is never intersected, and the capabilities are not consulted.
    pub(crate) fn authorizes_aperture(
        &self,
        worldline: &WorldlineId,
        declared: &[NodeKey],
    ) -> bool {
        let Some(entry) = self
            .read_authorizations
            .iter()
            .find(|entry| entry.worldline_id() == worldline)
        else {
            return false;
        };
        let EchoBoundedReadAuthorizationV1::Nodes { nodes, .. } = entry else {
            return true;
        };
        let mut authorized = nodes
            .iter()
            .map(|key| (key.warp_id, key.local_id))
            .peekable();
        declared.iter().all(|key| {
            let wanted = (key.warp_id, key.local_id);
            while authorized
                .next_if(|candidate| *candidate < wanted)
                .is_some()
            {}
            authorized
                .next_if(|candidate| *candidate == wanted)
                .is_some()
        })
    }
}

fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

fn add_node_keys(total: usize, more: usize) -> Result<usize, GrantError> {
    match total.checked_add(more) {
        Some(sum) if sum <= MAX_BOUNDED_READ_GRANT_NODE_KEYS => Ok(sum),
        sum => Err(GrantError::TooManyNodeKeys {
            total: sum.map_or(u64::MAX, count),
        }),
    }
}

fn nodes_ascending(nodes: &[NodeKey]) -> bool {
    nodes.windows(2).all(|pair| match pair {
        [earlier, later] => (earlier.warp_id, earlier.local_id) < (later.warp_id, later.local_id),
        _ => true,
    })
}

const ARRAY: u8 = 4;
const MAP: u8 = 5;
const BYTES: u8 = 2;
const TEXT: u8 = 3;
const FALSE: u8 = 0xf4;
const TRUE: u8 = 0xf5;

fn head(out: &mut Vec<u8>, major: u8, argument: u64) {
    let tag = major << 5;
    if let Some(small) = u8::try_from(argument).ok().filter(|value| *value < 24) {
        out.push(tag | small);
    } else if let Ok(byte) = u8::try_from(argument) {
        out.extend_from_slice(&[tag | 0x18, byte]);
    } else if let Ok(half) = u16::try_from(argument) {
        out.push(tag | 0x19);
        out.extend_from_slice(&half.to_be_bytes());
    } else if let Ok(word) = u32::try_from(argument) {
        out.push(tag | 0x1a);
        out.extend_from_slice(&word.to_be_bytes());
    } else {
        out.push(tag | 0x1b);
        out.extend_from_slice(&argument.to_be_bytes());
    }
}

fn text(out: &mut Vec<u8>, value: &str) {
    head(out, TEXT, count(value.len()));
    out.extend_from_slice(value.as_bytes());
}

fn byte_string(out: &mut Vec<u8>, value: &[u8; 32]) {
    head(out, BYTES, 32);
    out.extend_from_slice(value);
}

const fn malformed(detail: &'static str) -> GrantError {
    GrantError::Malformed { detail }
}

/// A cursor over the grant bytes that reads one CBOR head at a time.
struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], GrantError> {
        let end = self
            .position
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(malformed("bytes end early"))?;
        let taken = self
            .bytes
            .get(self.position..end)
            .ok_or(malformed("bytes end early"))?;
        self.position = end;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, GrantError> {
        self.take(1)?
            .first()
            .copied()
            .ok_or(malformed("bytes end early"))
    }

    /// Reads one head and returns its argument if its major type is `major`.
    fn head(&mut self, major: u8, detail: &'static str) -> Result<u64, GrantError> {
        let initial = self.byte()?;
        if initial >> 5 != major {
            return Err(malformed(detail));
        }
        let additional = initial & 0x1f;
        let width = match additional {
            0..=23 => return Ok(u64::from(additional)),
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => return Err(malformed("unsupported CBOR head")),
        };
        let mut argument = [0_u8; 8];
        let start = 8_usize.saturating_sub(width);
        argument
            .get_mut(start..)
            .ok_or(malformed("unsupported CBOR head"))?
            .copy_from_slice(self.take(width)?);
        Ok(u64::from_be_bytes(argument))
    }

    fn length(&mut self, major: u8, detail: &'static str) -> Result<usize, GrantError> {
        let argument = self.head(major, detail)?;
        usize::try_from(argument).map_err(|_| malformed("bytes end early"))
    }

    fn text(&mut self) -> Result<&'a [u8], GrantError> {
        let length = self.length(TEXT, "expected a text string")?;
        self.take(length)
    }

    fn hash(&mut self) -> Result<Hash, GrantError> {
        let length = self.length(BYTES, "expected a byte string")?;
        if length != 32 {
            return Err(malformed("an identifier must be 32 bytes"));
        }
        let mut hash = [0_u8; 32];
        hash.copy_from_slice(self.take(32)?);
        Ok(hash)
    }

    fn grant(&mut self) -> Result<EchoBoundedReadGrantV1, GrantError> {
        let entries = self.head(MAP, "grant must be a map")?;
        let mut schema = false;
        let mut capabilities = None;
        let mut authorizations = None;
        for _ in 0..entries {
            match self.text()? {
                b"schema" if !schema => {
                    if self.text()? != GRANT_SCHEMA.as_bytes() {
                        return Err(GrantError::UnsupportedSchema);
                    }
                    schema = true;
                }
                b"capabilities" if capabilities.is_none() => {
                    capabilities = Some(self.capabilities()?);
                }
                b"read_authorizations" if authorizations.is_none() => {
                    authorizations = Some(self.authorizations()?);
                }
                _ => return Err(GrantError::UnexpectedField),
            }
        }
        if !schema {
            return Err(GrantError::MissingField { field: "schema" });
        }
        let capabilities = capabilities.ok_or(GrantError::MissingField {
            field: "capabilities",
        })?;
        let authorizations = authorizations.ok_or(GrantError::MissingField {
            field: "read_authorizations",
        })?;
        if self.position != self.bytes.len() {
            return Err(GrantError::NotCanonical);
        }
        EchoBoundedReadGrantV1::new(capabilities, authorizations)
    }

    fn capabilities(&mut self) -> Result<Vec<EchoBoundedReadCapabilityV1>, GrantError> {
        let announced = self.head(ARRAY, "capabilities must be an array")?;
        if announced > count(MAX_BOUNDED_READ_GRANT_CAPABILITIES) {
            return Err(GrantError::TooManyCapabilities { announced });
        }
        let mut labels = Vec::new();
        for _ in 0..announced {
            let label = EchoBoundedReadCapabilityV1::from_label(self.text()?)
                .ok_or(GrantError::UnknownCapability)?;
            labels.push(label);
        }
        Ok(labels)
    }

    fn authorizations(&mut self) -> Result<Vec<EchoBoundedReadAuthorizationV1>, GrantError> {
        let announced = self.head(ARRAY, "read_authorizations must be an array")?;
        if announced > count(MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS) {
            return Err(GrantError::TooManyAuthorizations { announced });
        }
        let mut total_keys: usize = 0;
        let mut authorizations = Vec::new();
        for _ in 0..announced {
            authorizations.push(self.authorization(&mut total_keys)?);
        }
        Ok(authorizations)
    }

    fn authorization(
        &mut self,
        total_keys: &mut usize,
    ) -> Result<EchoBoundedReadAuthorizationV1, GrantError> {
        let entries = self.head(MAP, "an authorization must be a map")?;
        let mut worldline_id = None;
        let mut nodes = None;
        let mut whole = None;
        for _ in 0..entries {
            match self.text()? {
                b"worldline_id" if worldline_id.is_none() => {
                    worldline_id = Some(WorldlineId::from_bytes(self.hash()?));
                }
                b"nodes" if nodes.is_none() => nodes = Some(self.nodes(total_keys)?),
                b"whole_worldline" if whole.is_none() => {
                    whole = Some(match self.byte()? {
                        TRUE => true,
                        FALSE => false,
                        _ => return Err(malformed("whole_worldline must be a boolean")),
                    });
                }
                _ => return Err(GrantError::UnexpectedField),
            }
        }
        let worldline_id = worldline_id.ok_or(GrantError::MissingField {
            field: "worldline_id",
        })?;
        match (nodes, whole) {
            (Some(_), Some(_)) => Err(GrantError::BothAuthorizationShapes),
            (None, None) => Err(GrantError::NoAuthorizationShape),
            (None, Some(false)) => Err(GrantError::WholeWorldlineFalse),
            (None, Some(true)) => {
                Ok(EchoBoundedReadAuthorizationV1::WholeWorldline { worldline_id })
            }
            (Some(nodes), None) => Ok(EchoBoundedReadAuthorizationV1::Nodes {
                worldline_id,
                nodes,
            }),
        }
    }

    fn nodes(&mut self, total_keys: &mut usize) -> Result<Vec<NodeKey>, GrantError> {
        let announced = self.head(ARRAY, "nodes must be an array")?;
        let announced = usize::try_from(announced)
            .map_err(|_| GrantError::TooManyNodeKeys { total: announced })?;
        *total_keys = add_node_keys(*total_keys, announced)?;
        let mut nodes = Vec::with_capacity(announced);
        for _ in 0..announced {
            let fields = self.head(MAP, "a node key must be a map")?;
            if fields != 2 || self.text()? != b"node_id" {
                return Err(malformed("a node key is exactly node_id, then warp_id"));
            }
            let node = self.hash()?;
            if self.text()? != b"warp_id" {
                return Err(malformed("a node key is exactly node_id, then warp_id"));
            }
            nodes.push(NodeKey {
                warp_id: WarpId(self.hash()?),
                local_id: NodeId(node),
            });
        }
        Ok(nodes)
    }
}
