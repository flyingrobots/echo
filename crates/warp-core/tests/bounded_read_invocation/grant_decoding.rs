// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Public decoding of the bounded-read grant document `EchoBoundedReadGrantV1`
//! (echo#1135; ruling C009 of `docs/architecture/one-admission-path.md`,
//! "The grant document", Tables 57 to 59, and boundary vectors 1 and 3).
//!
//! Every input is built by `echo_edict_canonical`'s encoder or written byte by
//! byte here, never by the type under test. Every expected refusal and limit
//! comes from ruling C009 and is cited beside the case.

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};
use proptest::prelude::*;
use warp_core::{
    make_node_id, make_warp_id, EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1,
    EchoBoundedReadGrantErrorV1 as GrantError, EchoBoundedReadGrantV1, NodeId, NodeKey, WarpId,
    WorldlineId, MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS, MAX_BOUNDED_READ_GRANT_NODE_KEYS,
};

/// C009 Table 57: the `schema` value.
const SCHEMA: &str = "echo.bounded-read-grant/v1";

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn map(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(fields.into_iter().map(|(k, v)| (text(k), v)).collect())
}

fn worldline(index: u16) -> [u8; 32] {
    let mut bytes = [0_u8; 32];
    bytes[..2].copy_from_slice(&index.to_be_bytes());
    bytes
}

/// The node key with index `index`; ascending `index` is ascending
/// (warp, node) order because the warp is shared and the node bytes are
/// big-endian.
fn key_bytes(index: u32) -> ([u8; 32], [u8; 32]) {
    let mut node = [0_u8; 32];
    node[..4].copy_from_slice(&index.to_be_bytes());
    ([7_u8; 32], node)
}

fn node_value(index: u32) -> Value {
    let (warp, node) = key_bytes(index);
    map(vec![
        ("node_id", Value::Bytes(node.to_vec())),
        ("warp_id", Value::Bytes(warp.to_vec())),
    ])
}

fn explicit(worldline_index: u16, nodes: impl IntoIterator<Item = u32>) -> Value {
    map(vec![
        (
            "worldline_id",
            Value::Bytes(worldline(worldline_index).to_vec()),
        ),
        (
            "nodes",
            Value::Array(nodes.into_iter().map(node_value).collect()),
        ),
    ])
}

fn whole(worldline_index: u16) -> Value {
    map(vec![
        (
            "worldline_id",
            Value::Bytes(worldline(worldline_index).to_vec()),
        ),
        ("whole_worldline", Value::Bool(true)),
    ])
}

fn grant(capabilities: &[&str], authorizations: Vec<Value>) -> Vec<u8> {
    encode_canonical_cbor_v1(&map(vec![
        ("schema", text(SCHEMA)),
        (
            "capabilities",
            Value::Array(capabilities.iter().map(|label| text(label)).collect()),
        ),
        ("read_authorizations", Value::Array(authorizations)),
    ]))
    .unwrap()
}

fn decode(bytes: &[u8]) -> Result<EchoBoundedReadGrantV1, GrantError> {
    EchoBoundedReadGrantV1::from_canonical_bytes(bytes)
}

/// The outer map up to the `read_authorizations` key, written by hand:
/// a three-entry map header, `schema` and its value, `capabilities` with
/// `[]`, then the key `read_authorizations` (Table 57; keys in length-first
/// order).
fn prefix_before_authorizations() -> Vec<u8> {
    let mut bytes = vec![0xa3, 0x66];
    bytes.extend_from_slice(b"schema");
    bytes.push(0x78);
    bytes.push(26);
    bytes.extend_from_slice(SCHEMA.as_bytes());
    bytes.push(0x6c);
    bytes.extend_from_slice(b"capabilities");
    bytes.push(0x80);
    bytes.push(0x73);
    bytes.extend_from_slice(b"read_authorizations");
    bytes
}

// --- Boundary vector 1 (C009): capabilities ---

#[test]
fn read_atoms_label_holds_the_capability() {
    let decoded = decode(&grant(&["ReadAtoms"], vec![explicit(1, [1])])).unwrap();
    assert_eq!(
        decoded.capabilities(),
        &[EchoBoundedReadCapabilityV1::ReadAtoms]
    );
    assert!(decoded.holds(EchoBoundedReadCapabilityV1::ReadAtoms));
    assert!(!decoded.holds(EchoBoundedReadCapabilityV1::Discover));
}

#[test]
fn empty_capabilities_lack_the_capability() {
    let decoded = decode(&grant(&[], vec![explicit(1, [1])])).unwrap();
    assert!(decoded.capabilities().is_empty());
    assert!(!decoded.holds(EchoBoundedReadCapabilityV1::Discover));
    assert!(!decoded.holds(EchoBoundedReadCapabilityV1::ReadAtoms));
}

#[test]
fn read_slots_label_is_refused() {
    // Table 59 lists `ReadAtoms` and `Discover`; the oracle's `ReadSlots` is not represented.
    assert_eq!(
        decode(&grant(&["ReadSlots"], vec![])),
        Err(GrantError::UnknownCapability)
    );
}

#[test]
fn discover_label_decodes_and_stands_before_read_atoms() {
    // The amendment of C009: a second label, and the array ascends by bytes.
    for labels in [vec!["Discover"], vec!["Discover", "ReadAtoms"]] {
        let bytes = grant(&labels, vec![explicit(1, [1])]);
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.to_canonical_bytes(), bytes);
        let held = decoded.capabilities().iter().map(|held| held.label());
        assert_eq!(held.collect::<Vec<_>>(), labels);
    }
    assert_eq!(
        decode(&grant(&["ReadAtoms", "Discover"], vec![])),
        Err(GrantError::CapabilitiesNotAscending)
    );
}

#[test]
fn a_label_that_only_resembles_discover_is_refused() {
    for label in ["discover", "Discover ", "Discove", "DiscoverAtoms", ""] {
        assert_eq!(
            decode(&grant(&[label], vec![])),
            Err(GrantError::UnknownCapability),
            "{label:?}"
        );
    }
}

#[test]
fn duplicate_label_is_refused() {
    // Two labels are within the limit since the amendment of C009, so a
    // duplicate is refused by the order check and not from its header.
    for label in ["Discover", "ReadAtoms"] {
        assert_eq!(
            decode(&grant(&[label, label], vec![])),
            Err(GrantError::CapabilitiesNotAscending)
        );
    }
}

#[test]
fn three_labels_are_refused_from_their_header() {
    assert_eq!(
        decode(&grant(&["Discover", "ReadAtoms", "ReadAtoms"], vec![])),
        Err(GrantError::TooManyCapabilities { announced: 3 })
    );
    // The same header with no label behind it.
    let mut bytes = prefix_before_authorizations();
    let capabilities = bytes.iter().rposition(|byte| *byte == 0x80).unwrap();
    bytes.truncate(capabilities);
    bytes.push(0x83);
    assert_eq!(
        decode(&bytes),
        Err(GrantError::TooManyCapabilities { announced: 3 })
    );
}

#[test]
fn missing_capabilities_field_is_refused() {
    let bytes = encode_canonical_cbor_v1(&map(vec![
        ("schema", text(SCHEMA)),
        ("read_authorizations", Value::Array(vec![])),
    ]))
    .unwrap();
    assert_eq!(
        decode(&bytes),
        Err(GrantError::MissingField {
            field: "capabilities"
        })
    );
}

#[test]
fn other_schema_is_refused() {
    let bytes = encode_canonical_cbor_v1(&map(vec![
        ("schema", text("echo.bounded-read-grant/v2")),
        ("capabilities", Value::Array(vec![])),
        ("read_authorizations", Value::Array(vec![])),
    ]))
    .unwrap();
    assert_eq!(decode(&bytes), Err(GrantError::UnsupportedSchema));
}

#[test]
fn unknown_field_is_refused() {
    let bytes = encode_canonical_cbor_v1(&map(vec![
        ("schema", text(SCHEMA)),
        ("capabilities", Value::Array(vec![])),
        ("read_authorizations", Value::Array(vec![])),
        ("extra", Value::Null),
    ]))
    .unwrap();
    assert_eq!(decode(&bytes), Err(GrantError::UnexpectedField));
}

// --- Boundary vector 1 (C009): authorization counts and key totals ---

#[test]
fn sixty_four_authorizations_decode() {
    let entries = (0..64).map(whole).collect();
    let decoded = decode(&grant(&["ReadAtoms"], entries)).unwrap();
    assert_eq!(decoded.read_authorizations().len(), 64);
    assert_eq!(MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS, 64);
}

#[test]
fn sixty_five_authorizations_are_refused() {
    let entries = (0..65).map(whole).collect();
    assert_eq!(
        decode(&grant(&["ReadAtoms"], entries)),
        Err(GrantError::TooManyAuthorizations { announced: 65 })
    );
}

#[test]
fn sixty_five_thousand_five_hundred_thirty_six_keys_decode() {
    let decoded = decode(&grant(&["ReadAtoms"], vec![explicit(1, 0..65_536)])).unwrap();
    let EchoBoundedReadAuthorizationV1::Nodes { nodes, .. } = &decoded.read_authorizations()[0]
    else {
        panic!("expected an explicit authorization");
    };
    assert_eq!(nodes.len(), 65_536);
    assert_eq!(MAX_BOUNDED_READ_GRANT_NODE_KEYS, 65_536);
}

#[test]
fn sixty_five_thousand_five_hundred_thirty_seven_keys_are_refused() {
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![explicit(1, 0..65_537)])),
        Err(GrantError::TooManyNodeKeys { total: 65_537 })
    );
}

// --- Boundary vector 1 (C009): order and shape ---

#[test]
fn unsorted_nodes_are_refused() {
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![explicit(1, [2, 1])])),
        Err(GrantError::NodesNotAscending)
    );
}

#[test]
fn duplicate_nodes_are_refused() {
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![explicit(1, [1, 1])])),
        Err(GrantError::NodesNotAscending)
    );
}

#[test]
fn unsorted_worldlines_are_refused() {
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![whole(2), whole(1)])),
        Err(GrantError::AuthorizationsNotAscending)
    );
}

#[test]
fn duplicate_worldlines_are_refused() {
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![whole(1), explicit(1, [1])])),
        Err(GrantError::AuthorizationsNotAscending)
    );
}

#[test]
fn whole_worldline_false_is_refused() {
    let entry = map(vec![
        ("worldline_id", Value::Bytes(worldline(1).to_vec())),
        ("whole_worldline", Value::Bool(false)),
    ]);
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![entry])),
        Err(GrantError::WholeWorldlineFalse)
    );
}

#[test]
fn both_shapes_are_refused() {
    let entry = map(vec![
        ("worldline_id", Value::Bytes(worldline(1).to_vec())),
        ("nodes", Value::Array(vec![])),
        ("whole_worldline", Value::Bool(true)),
    ]);
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![entry])),
        Err(GrantError::BothAuthorizationShapes)
    );
}

#[test]
fn neither_shape_is_refused() {
    let entry = map(vec![("worldline_id", Value::Bytes(worldline(1).to_vec()))]);
    assert_eq!(
        decode(&grant(&["ReadAtoms"], vec![entry])),
        Err(GrantError::NoAuthorizationShape)
    );
}

// --- Boundary vector 3 (C009): aggregate and headers ---

#[test]
fn keys_spread_over_entries_totalling_65537_are_refused() {
    let entries = vec![explicit(1, 0..32_768), explicit(2, 0..32_769)];
    assert_eq!(
        decode(&grant(&["ReadAtoms"], entries)),
        Err(GrantError::TooManyNodeKeys { total: 65_537 })
    );
}

#[test]
fn oversized_authorization_header_without_bodies_is_refused_from_the_header() {
    let mut bytes = prefix_before_authorizations();
    bytes.extend_from_slice(&[0x98, 65]);
    assert_eq!(
        decode(&bytes),
        Err(GrantError::TooManyAuthorizations { announced: 65 })
    );
}

#[test]
fn oversized_nodes_header_without_bodies_is_refused_from_the_header() {
    let mut bytes = prefix_before_authorizations();
    // One authorization map of two entries: `nodes` (length-first order puts
    // it before `worldline_id`) announcing 65,537 keys, and nothing after.
    bytes.extend_from_slice(&[0x81, 0xa2, 0x65]);
    bytes.extend_from_slice(b"nodes");
    bytes.extend_from_slice(&[0x9a, 0x00, 0x01, 0x00, 0x01]);
    assert_eq!(
        decode(&bytes),
        Err(GrantError::TooManyNodeKeys { total: 65_537 })
    );
}

#[test]
fn oversized_capability_header_without_bodies_is_refused_from_the_header() {
    let mut bytes = vec![0xa3, 0x66];
    bytes.extend_from_slice(b"schema");
    bytes.push(0x78);
    bytes.push(26);
    bytes.extend_from_slice(SCHEMA.as_bytes());
    bytes.push(0x6c);
    bytes.extend_from_slice(b"capabilities");
    bytes.extend_from_slice(&[0x9b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(
        decode(&bytes),
        Err(GrantError::TooManyCapabilities {
            announced: u64::MAX
        })
    );
}

// --- Limits and edges named by the Test Plan ---

#[test]
fn largest_grant_is_5574796_bytes_and_decodes() {
    // C009 "Limits": one explicit entry of 65,536 keys and 63 whole-worldline
    // entries encode to exactly 5,574,796 bytes.
    let mut entries = vec![explicit(0, 0..65_536)];
    entries.extend((1..64).map(whole));
    let bytes = grant(&["ReadAtoms"], entries);
    assert_eq!(bytes.len(), 5_574_796);
    assert!(decode(&bytes).is_ok());
}

#[test]
fn largest_grant_with_both_labels_is_5574805_bytes_and_decodes() {
    // The amendment of C009, "Limits": `Discover` adds 9 bytes.
    let mut entries = vec![explicit(0, 0..65_536)];
    entries.extend((1..64).map(whole));
    let bytes = grant(&["Discover", "ReadAtoms"], entries);
    assert_eq!(bytes.len(), 5_574_805);
    assert!(decode(&bytes).is_ok());
}

#[test]
fn explicit_empty_node_set_decodes() {
    let decoded = decode(&grant(&["ReadAtoms"], vec![explicit(1, [])])).unwrap();
    assert_eq!(
        decoded.read_authorizations(),
        &[EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: WorldlineId::from_bytes(worldline(1)),
            nodes: vec![],
        }]
    );
}

#[test]
fn whole_worldline_decodes() {
    let decoded = decode(&grant(&["ReadAtoms"], vec![whole(3)])).unwrap();
    assert_eq!(
        decoded.read_authorizations(),
        &[EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: WorldlineId::from_bytes(worldline(3)),
        }]
    );
}

#[test]
fn non_minimal_header_is_refused_as_not_canonical() {
    // `edict.canonical-cbor/v1` requires minimal heads: an empty
    // `read_authorizations` written as 0x98 0x00 is not canonical.
    let mut bytes = prefix_before_authorizations();
    bytes.extend_from_slice(&[0x98, 0x00]);
    assert_eq!(decode(&bytes), Err(GrantError::NotCanonical));
}

#[test]
fn trailing_bytes_are_refused() {
    let mut bytes = grant(&[], vec![]);
    bytes.push(0x00);
    assert_eq!(decode(&bytes), Err(GrantError::NotCanonical));
}

// --- Identity and the public constructor (#1135 scope) ---

#[test]
fn identity_is_the_table_57_recipe_over_the_canonical_bytes() {
    // C009 Table 57: BLAKE3 over the domain, the byte length as eight
    // little-endian bytes, then the canonical bytes.
    let bytes = grant(&["ReadAtoms"], vec![explicit(1, [1])]);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:bounded-read-grant:v1\0");
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(&bytes);
    let expected: [u8; 32] = hasher.finalize().into();
    assert_eq!(decode(&bytes).unwrap().identity(), expected);
}

#[test]
fn constructor_builds_the_grant_its_bytes_decode_to() {
    // C009 "Constructing a grant without the read capability", step 1.
    let (warp, node) = key_bytes(1);
    let built = EchoBoundedReadGrantV1::new(
        vec![],
        vec![EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: WorldlineId::from_bytes(worldline(1)),
            nodes: vec![NodeKey {
                warp_id: WarpId(warp),
                local_id: NodeId(node),
            }],
        }],
    )
    .unwrap();
    let bytes = grant(&[], vec![explicit(1, [1])]);
    assert_eq!(built.to_canonical_bytes(), bytes);
    assert_eq!(decode(&bytes).unwrap(), built);
}

#[test]
fn constructor_refuses_unsorted_nodes() {
    let worldline_id = WorldlineId::from_bytes(worldline(1));
    let first = NodeKey {
        warp_id: make_warp_id("w"),
        local_id: make_node_id("a"),
    };
    let second = NodeKey {
        warp_id: make_warp_id("w"),
        local_id: make_node_id("b"),
    };
    let (low, high) = if (first.warp_id, first.local_id) < (second.warp_id, second.local_id) {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(
        EchoBoundedReadGrantV1::new(
            vec![],
            vec![EchoBoundedReadAuthorizationV1::Nodes {
                worldline_id,
                nodes: vec![high, low],
            }],
        ),
        Err(GrantError::NodesNotAscending)
    );
}

// --- Existing grants keep their bytes and their identity (owner's amendment
// of C009, 2026-12-23) ---

/// The canonical bytes of the grant that lists node 1 on worldline 1, with
/// `capabilities` as the encoded value of that field, in hex.
fn pinned_bytes(capabilities: &str) -> Vec<u8> {
    let pinned = [
        "a3",
        "66736368656d61",
        "781a6563686f2e626f756e6465642d726561642d6772616e742f7631",
        "6c6361706162696c6974696573",
        capabilities,
        "73726561645f617574686f72697a6174696f6e73",
        "81a2",
        "656e6f646573",
        "81a2",
        "676e6f64655f6964",
        "58200000000100000000000000000000000000000000000000000000000000000000",
        "67776172705f6964",
        "58200707070707070707070707070707070707070707070707070707070707070707",
        "6c776f726c646c696e655f6964",
        "58200001000000000000000000000000000000000000000000000000000000000000",
    ];
    super::unhex(&pinned.concat())
}

/// Grants written before a second label existed: one without capabilities
/// and one with `ReadAtoms`. The bytes and the identities were taken from the
/// code at `fbce80634`, which knew one label.
#[test]
fn grants_of_one_label_or_none_keep_their_bytes_identity_and_meaning() {
    let read_atoms = EchoBoundedReadCapabilityV1::ReadAtoms;
    for (encoded, capabilities, identity) in [
        (
            "80",
            vec![],
            "e4db02368a7a220fd74a6519a36ba64c8f70cc34104587a03024e3ac2f3bde74",
        ),
        (
            "81695265616441746f6d73",
            vec![read_atoms],
            "67a56210abc1d51611fa7de75e08134b61ac434053ef19eb5a909ae3f5de130d",
        ),
    ] {
        let bytes = pinned_bytes(encoded);
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.capabilities(), capabilities);
        assert_eq!(decoded.to_canonical_bytes(), bytes);
        assert_eq!(super::hex(&decoded.identity()), identity);

        let (warp, node) = key_bytes(1);
        let nodes = EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: WorldlineId::from_bytes(worldline(1)),
            nodes: vec![NodeKey {
                warp_id: WarpId(warp),
                local_id: NodeId(node),
            }],
        };
        let built = EchoBoundedReadGrantV1::new(capabilities, vec![nodes]).unwrap();
        assert_eq!(built.to_canonical_bytes(), bytes);
        assert_eq!(super::hex(&built.identity()), identity);
    }
}

// --- Property: random grants round-trip ---

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_grants_round_trip(
        discover in any::<bool>(),
        read_atoms in any::<bool>(),
        shapes in proptest::collection::btree_map(
            any::<u16>(),
            proptest::option::of(proptest::collection::btree_set(any::<u32>(), 0..8)),
            0..8,
        ),
    ) {
        let entries: Vec<Value> = shapes
            .iter()
            .map(|(index, nodes)| match nodes {
                None => whole(*index),
                Some(set) => explicit(*index, set.iter().copied()),
            })
            .collect();
        let mut labels = Vec::new();
        if discover {
            labels.push("Discover");
        }
        if read_atoms {
            labels.push("ReadAtoms");
        }
        let bytes = grant(&labels, entries);
        let decoded = decode(&bytes).unwrap();
        prop_assert_eq!(decoded.to_canonical_bytes(), bytes);
        prop_assert_eq!(decoded.holds(EchoBoundedReadCapabilityV1::ReadAtoms), read_atoms);
        prop_assert_eq!(decoded.holds(EchoBoundedReadCapabilityV1::Discover), discover);
        prop_assert_eq!(decoded.read_authorizations().len(), shapes.len());
    }
}
