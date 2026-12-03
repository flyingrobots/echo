// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use super::*;
use crate::{EdgeId, EdgeKey, NodeId, NodeKey, OutgoingEdgeRange, TypeId};
use echo_edict_canonical::encode_canonical_cbor_v1 as encode;
use proptest::prelude::*;

const WARP: [u8; 32] = [0x61; 32];

fn text(value: &str) -> Value {
    Value::Text(value.into())
}
fn obj(fields: Vec<(&str, Value)>) -> Value {
    let mut fields = fields
        .into_iter()
        .map(|(key, value)| (text(key), value))
        .collect::<Vec<_>>();
    // Canonical CBOR orders map keys by encoded length, then bytes.
    fields.sort_by_key(|(key, _)| encode(key).unwrap());
    Value::Map(fields)
}
fn input(path: &[&str]) -> Value {
    obj(vec![(
        "input",
        Value::Array(path.iter().map(|s| text(s)).collect()),
    )])
}
fn constant(value: [u8; 32]) -> Value {
    obj(vec![("const", Value::Bytes(value.to_vec()))])
}
fn key(mode: u8, class: Option<u8>, local: Option<Value>, sub: Option<Value>) -> Value {
    let mut fields = vec![
        ("mode", Value::Integer(mode.into())),
        ("warp", input(&["read", "warpId"])),
    ];
    if let Some(class) = class {
        fields.push(("class", Value::Integer(class.into())));
    }
    if let Some(local) = local {
        fields.push(("local", local));
    }
    if let Some(sub) = sub {
        fields.push(("sub", sub));
    }
    obj(fields)
}
fn declaration(keys: Vec<Value>) -> Vec<u8> {
    encode(&obj(vec![("keys", Value::Array(keys))])).unwrap()
}

/// The `link` program's declaration: it reads the source node and its
/// outgoing range of the read edge type, reads every node of the WARP (the
/// link target comes from graph data, so it is declared conservatively),
/// and writes the link edge and the `fromId` range it lands in.
pub(super) fn link_declaration() -> Vec<u8> {
    declaration(vec![
        key(0, Some(0), Some(input(&["read", "nodeId"])), None),
        key(0, Some(0), None, None),
        key(
            0,
            Some(4),
            Some(input(&["read", "nodeId"])),
            Some(input(&["read", "edgeType"])),
        ),
        key(1, Some(1), Some(input(&["edgeId"])), None),
        key(
            1,
            Some(4),
            Some(input(&["fromId"])),
            Some(input(&["read", "edgeType"])),
        ),
    ])
}

fn link_input(source: u8, from: u8, edge: u8) -> Vec<u8> {
    encode(&obj(vec![
        ("anchor", Value::Bytes(vec![0x5a; 32])),
        (
            "read",
            obj(vec![
                ("edgeType", Value::Bytes(vec![0x6d; 32])),
                ("nodeId", Value::Bytes(vec![source; 32])),
                ("warpId", Value::Bytes(WARP.to_vec())),
            ]),
        ),
        ("edgeId", Value::Bytes(vec![edge; 32])),
        ("fromId", Value::Bytes(vec![from; 32])),
    ]))
    .unwrap()
}

fn path(class: EffectKeyClass, local: Option<[u8; 32]>, sub: Option<[u8; 32]>) -> EffectKeyPath {
    EffectKeyPath {
        warp: WarpId(WARP),
        class: Some(class),
        local,
        sub,
    }
}

// Ruling C023: the aperture and range types come from the selected keys.
#[test]
fn link_keys_give_the_tick_its_aperture_and_range_types() {
    let declared = EffectKeyDeclaration::from_canonical_bytes(&link_declaration()).unwrap();
    let keys = declared.select(&link_input(0x63, 0x65, 0x66)).unwrap();
    let absent = TypeId([0x44; 32]);
    assert_eq!(
        keys.node_aperture(absent),
        vec![crate::edict_effects::TypedNodeRead {
            node: NodeKey {
                warp_id: WarpId(WARP),
                local_id: NodeId([0x63; 32]),
            },
            absent_node_type: absent,
        }],
        "the node prefix adds no aperture entry"
    );
    assert_eq!(keys.range_edge_types(), vec![TypeId([0x6d; 32])]);
}

// Acceptance 1: selection has no graph parameter; it runs with no store,
// state or host in scope.
#[test]
fn link_keys_are_selected_from_the_input_alone() {
    let declared = EffectKeyDeclaration::from_canonical_bytes(&link_declaration()).unwrap();
    let keys = declared.select(&link_input(0x63, 0x65, 0x66)).unwrap();
    let edge_type = Some([0x6d; 32]);
    assert_eq!(
        keys.iter().map(|(p, m)| (*p, *m)).collect::<Vec<_>>(),
        vec![
            (path(EffectKeyClass::Node, None, None), EffectKeyMode::Read),
            (
                path(EffectKeyClass::Node, Some([0x63; 32]), None),
                EffectKeyMode::Read
            ),
            (
                path(EffectKeyClass::Edge, Some([0x66; 32]), None),
                EffectKeyMode::Write
            ),
            (
                path(EffectKeyClass::OutgoingRange, Some([0x63; 32]), edge_type),
                EffectKeyMode::Read
            ),
            (
                path(EffectKeyClass::OutgoingRange, Some([0x65; 32]), edge_type),
                EffectKeyMode::Write
            ),
        ]
    );
}

#[test]
fn the_identity_binds_the_exact_declaration_bytes() {
    let one = EffectKeyDeclaration::from_canonical_bytes(&link_declaration()).unwrap();
    let other =
        EffectKeyDeclaration::from_canonical_bytes(&declaration(vec![key(0, None, None, None)]))
            .unwrap();
    assert_ne!(one.identity(), other.identity());
    assert_eq!(
        one.identity(),
        EffectKeyDeclaration::from_canonical_bytes(&link_declaration())
            .unwrap()
            .identity()
    );
}

#[test]
fn a_missing_or_short_input_component_is_refused() {
    let declared = EffectKeyDeclaration::from_canonical_bytes(&declaration(vec![key(
        0,
        Some(0),
        Some(input(&["absent"])),
        None,
    )]))
    .unwrap();
    assert_eq!(
        declared.select(&link_input(1, 2, 3)),
        Err(EffectKeyError::MissingInputComponent)
    );
    let declared = EffectKeyDeclaration::from_canonical_bytes(&declaration(vec![key(
        0,
        Some(0),
        Some(input(&["read"])),
        None,
    )]))
    .unwrap();
    assert_eq!(
        declared.select(&link_input(1, 2, 3)),
        Err(EffectKeyError::MissingInputComponent)
    );
    assert_eq!(declared.select(&[0xff]), Err(EffectKeyError::InvalidInput));
}

#[test]
fn duplicate_templates_are_refused_and_duplicate_keys_merge_to_the_stronger_mode() {
    let same = key(0, Some(0), Some(input(&["fromId"])), None);
    assert_eq!(
        EffectKeyDeclaration::from_canonical_bytes(&declaration(vec![same.clone(), same])),
        Err(EffectKeyError::InvalidDeclaration)
    );
    let declared = EffectKeyDeclaration::from_canonical_bytes(&declaration(vec![
        key(0, Some(0), Some(input(&["fromId"])), None),
        key(1, Some(0), Some(constant([0x65; 32])), None),
    ]))
    .unwrap();
    let keys = declared.select(&link_input(1, 0x65, 3)).unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(
        keys.iter().next().map(|(_, m)| *m),
        Some(EffectKeyMode::Write)
    );
}

#[test]
fn malformed_declarations_are_refused() {
    let cases = [
        // `local` without `class`.
        declaration(vec![key(0, None, Some(constant([1; 32])), None)]),
        // `sub` on a node key.
        declaration(vec![key(
            0,
            Some(0),
            Some(constant([1; 32])),
            Some(constant([1; 32])),
        )]),
        // `sub` without `local`.
        declaration(vec![key(0, Some(4), None, Some(constant([1; 32])))]),
        // Unknown class and mode.
        declaration(vec![key(0, Some(5), None, None)]),
        declaration(vec![key(2, None, None, None)]),
        // A short constant and an empty input path.
        declaration(vec![key(
            0,
            Some(0),
            Some(obj(vec![("const", Value::Bytes(vec![1; 31]))])),
            None,
        )]),
        declaration(vec![key(0, Some(0), Some(input(&[])), None)]),
        encode(&obj(vec![("other", Value::Array(vec![]))])).unwrap(),
    ];
    for bytes in cases {
        assert_eq!(
            EffectKeyDeclaration::from_canonical_bytes(&bytes),
            Err(EffectKeyError::InvalidDeclaration)
        );
    }
    let many = (0..=EFFECT_KEY_TEMPLATE_LIMIT_V1)
        .map(|i| {
            key(
                0,
                Some(0),
                Some(constant([u8::try_from(i % 256).unwrap(); 32])),
                Some(constant([0; 32])),
            )
        })
        .collect();
    assert_eq!(
        EffectKeyDeclaration::from_canonical_bytes(&declaration(many)),
        Err(EffectKeyError::TooManyTemplates)
    );
}

fn node(local: u8) -> NodeKey {
    NodeKey {
        warp_id: WarpId(WARP),
        local_id: NodeId([local; 32]),
    }
}
fn range(source: u8) -> OutgoingEdgeRange {
    OutgoingEdgeRange {
        source: node(source),
        edge_type: TypeId([0x6d; 32]),
    }
}

// Acceptance 2: a read outside the declared keys is refused, as is a write
// under a read key; the range read of an absent bucket counts too.
#[test]
fn a_read_or_write_outside_the_declared_keys_is_refused() {
    let declared = EffectKeyDeclaration::from_canonical_bytes(&link_declaration()).unwrap();
    let keys = declared.select(&link_input(0x63, 0x65, 0x66)).unwrap();
    let mut footprint = Footprint::default();
    footprint.n_read.insert(node(0x64));
    footprint.r_read.insert(range(0x63));
    footprint.e_write.insert(EdgeKey {
        warp_id: WarpId(WARP),
        local_id: EdgeId([0x66; 32]),
    });
    footprint.r_write.insert(range(0x65));
    assert_eq!(keys.check_coverage(&footprint), Ok(()));

    let mut outside = footprint.clone();
    outside.r_read.insert(range(0x64));
    assert_eq!(
        keys.check_coverage(&outside),
        Err(EffectKeyCoverageError::Uncovered {
            slot: path(
                EffectKeyClass::OutgoingRange,
                Some([0x64; 32]),
                Some([0x6d; 32])
            ),
            mode: EffectKeyMode::Read,
        })
    );
    let mut write_under_read = footprint;
    write_under_read.n_write.insert(node(0x63));
    assert_eq!(
        keys.check_coverage(&write_under_read),
        Err(EffectKeyCoverageError::Uncovered {
            slot: path(EffectKeyClass::Node, Some([0x63; 32]), None),
            mode: EffectKeyMode::Write,
        })
    );
}

#[test]
fn link_invocations_with_disjoint_ranges_do_not_interfere() {
    let declared = EffectKeyDeclaration::from_canonical_bytes(&link_declaration()).unwrap();
    let a = declared.select(&link_input(0x63, 0x65, 0x66)).unwrap();
    let b = declared.select(&link_input(0x63, 0x67, 0x68)).unwrap();
    assert!(!a.interferes_with(&b));
    // Linking from the node another invocation reads the range of defers.
    let c = declared.select(&link_input(0x70, 0x63, 0x69)).unwrap();
    assert!(a.interferes_with(&c) && c.interferes_with(&a));
    // The same edge written twice defers.
    let d = declared.select(&link_input(0x71, 0x72, 0x66)).unwrap();
    assert!(a.interferes_with(&d));
    // Two links landing in the same `fromId` range write it both: defer.
    let e = declared.select(&link_input(0x73, 0x65, 0x74)).unwrap();
    assert!(a.interferes_with(&e));
    // The node prefix serializes a link against a node writer in its WARP,
    // and against nothing in another WARP.
    let writer = keys(vec![(
        path(EffectKeyClass::Node, Some([0x99; 32]), None),
        EffectKeyMode::Write,
    )]);
    assert!(a.interferes_with(&writer));
    let elsewhere = keys(vec![(
        EffectKeyPath {
            warp: WarpId([0x01; 32]),
            ..path(EffectKeyClass::Node, None, None)
        },
        EffectKeyMode::Write,
    )]);
    assert!(!a.interferes_with(&elsewhere));
}

#[test]
fn an_attachment_sub_must_be_a_plane() {
    let attachment = |sub: [u8; 32]| {
        declaration(vec![key(
            0,
            Some(2),
            Some(constant([1; 32])),
            Some(constant(sub)),
        )])
    };
    let mut beta = [0; 32];
    beta[0] = 1;
    assert!(EffectKeyDeclaration::from_canonical_bytes(&attachment([0; 32])).is_ok());
    assert!(EffectKeyDeclaration::from_canonical_bytes(&attachment(beta)).is_ok());
    let mut other = [0; 32];
    other[0] = 2;
    assert_eq!(
        EffectKeyDeclaration::from_canonical_bytes(&attachment(other)),
        Err(EffectKeyError::InvalidDeclaration)
    );
    // A plane taken from the input could name no plane, so it is refused too.
    assert_eq!(
        EffectKeyDeclaration::from_canonical_bytes(&declaration(vec![key(
            0,
            Some(2),
            Some(constant([1; 32])),
            Some(input(&["fromId"])),
        )])),
        Err(EffectKeyError::InvalidDeclaration)
    );
}

// A small universe: two WARPs, three locals, two edge types, both planes.
fn universe() -> Vec<SlotId> {
    let mut slots = Vec::new();
    for warp in [1u8, 2] {
        for local in [1u8, 2, 3] {
            let n = NodeKey {
                warp_id: WarpId([warp; 32]),
                local_id: NodeId([local; 32]),
            };
            let e = EdgeKey {
                warp_id: WarpId([warp; 32]),
                local_id: EdgeId([local; 32]),
            };
            slots.push(SlotId::Node(n));
            slots.push(SlotId::Edge(e));
            for plane in [AttachmentPlane::Alpha, AttachmentPlane::Beta] {
                slots.push(SlotId::Attachment(AttachmentKey {
                    owner: AttachmentOwner::Node(n),
                    plane,
                }));
                slots.push(SlotId::Attachment(AttachmentKey {
                    owner: AttachmentOwner::Edge(e),
                    plane,
                }));
            }
            for ty in [1u8, 2] {
                slots.push(SlotId::OutgoingEdges(OutgoingEdgeRange {
                    source: n,
                    edge_type: TypeId([ty; 32]),
                }));
            }
        }
    }
    slots
}

fn add(footprint: &mut Footprint, slot: SlotId, write: bool) {
    match (slot, write) {
        (SlotId::Node(k), false) => footprint.n_read.insert(k),
        (SlotId::Node(k), true) => footprint.n_write.insert(k),
        (SlotId::Edge(k), false) => footprint.e_read.insert(k),
        (SlotId::Edge(k), true) => footprint.e_write.insert(k),
        (SlotId::Attachment(k), false) => footprint.a_read.insert(k),
        (SlotId::Attachment(k), true) => footprint.a_write.insert(k),
        (SlotId::OutgoingEdges(k), false) => footprint.r_read.insert(k),
        (SlotId::OutgoingEdges(k), true) => footprint.r_write.insert(k),
        (SlotId::Port(_), _) => unreachable!("the universe has no ports"),
    }
}

fn arbitrary_key(slots: &[SlotId]) -> impl Strategy<Value = (EffectKeyPath, EffectKeyMode)> {
    let slots = slots.to_vec();
    (0..slots.len(), 0usize..4, any::<bool>()).prop_map(move |(index, cut, write)| {
        let full = EffectKeyPath::of_slot(slots[index]).unwrap();
        let prefix = full.prefixes().nth(cut).unwrap_or(full);
        let mode = if write {
            EffectKeyMode::Write
        } else {
            EffectKeyMode::Read
        };
        (prefix, mode)
    })
}

fn keys(entries: Vec<(EffectKeyPath, EffectKeyMode)>) -> DeclaredEffectKeys {
    let mut keys = BTreeMap::new();
    for (path, mode) in entries {
        let held = keys.entry(path).or_insert(mode);
        *held = (*held).max(mode);
    }
    DeclaredEffectKeys { keys }
}

/// Every slot of the universe the keys cover, each read or written by `pick`.
fn covered_footprint(keys: &DeclaredEffectKeys, picks: &[u8]) -> Footprint {
    let mut footprint = Footprint::default();
    for (slot, pick) in universe().into_iter().zip(picks.iter().cycle()) {
        let path = EffectKeyPath::of_slot(slot).unwrap();
        match pick % 3 {
            1 if keys.covers(path, EffectKeyMode::Read) => add(&mut footprint, slot, false),
            2 if keys.covers(path, EffectKeyMode::Write) => add(&mut footprint, slot, true),
            _ => {}
        }
    }
    footprint
}

proptest! {
    // Acceptance 3: disjoint declared keys imply no write/read or
    // write/write interference between footprints they cover.
    #[test]
    fn disjoint_declared_keys_imply_independent_footprints(
        a in proptest::collection::vec(arbitrary_key(&universe()), 0..6),
        b in proptest::collection::vec(arbitrary_key(&universe()), 0..6),
        picks_a in proptest::collection::vec(any::<u8>(), 1..64),
        picks_b in proptest::collection::vec(any::<u8>(), 1..64),
    ) {
        let (a, b) = (keys(a), keys(b));
        let (fa, fb) = (covered_footprint(&a, &picks_a), covered_footprint(&b, &picks_b));
        prop_assert_eq!(a.check_coverage(&fa), Ok(()));
        prop_assert_eq!(b.check_coverage(&fb), Ok(()));
        if !a.interferes_with(&b) {
            prop_assert!(fa.independent(&fb));
        }
        prop_assert_eq!(a.interferes_with(&b), b.interferes_with(&a));
    }
}

// Ruling C021 rule 1: a fixed footprint read as exact keys holds every slot
// of every class with its strongest mode, and nothing else.
#[test]
fn exact_keys_of_a_footprint_cover_it_and_keep_the_strongest_mode() {
    let edge = EdgeKey {
        warp_id: WarpId(WARP),
        local_id: EdgeId([0x71; 32]),
    };
    let mut footprint = Footprint::default();
    footprint.n_read.insert(node(0x61));
    footprint.n_write.insert(node(0x61));
    footprint.e_read.insert(edge);
    footprint.a_write.insert(AttachmentKey {
        owner: AttachmentOwner::Edge(edge),
        plane: AttachmentPlane::Beta,
    });
    footprint.r_read.insert(range(0x62));
    let exact = DeclaredEffectKeys::exact_of_footprint(&footprint);
    assert_eq!(exact.check_coverage(&footprint), Ok(()));
    assert_eq!(exact.len(), 4, "one key per distinct slot");
    let mode_of = |slot| {
        exact
            .iter()
            .find(|(path, _)| **path == EffectKeyPath::of_slot(slot).unwrap())
            .map(|(_, mode)| *mode)
    };
    assert_eq!(
        mode_of(SlotId::Node(node(0x61))),
        Some(EffectKeyMode::Write)
    );
    assert_eq!(mode_of(SlotId::Edge(edge)), Some(EffectKeyMode::Read));
    assert_eq!(
        mode_of(SlotId::OutgoingEdges(range(0x62))),
        Some(EffectKeyMode::Read)
    );
    let mut other_range = Footprint::default();
    other_range.r_write.insert(range(0x63));
    assert!(!exact.interferes_with(&DeclaredEffectKeys::exact_of_footprint(&other_range)));
}
