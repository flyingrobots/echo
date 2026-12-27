// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Project the trusted operation and the actual graph facts in compiler order.
use super::{
    encode, record, resource, text, typed, Failure, Reading, SlotClaim, Source, SupportKey,
    MANIFEST, V,
};
use echo_collections_slot::{Collection, Place, ResourceRef, RootOccurrence, TypedValue};
use echo_edict_canonical::decode_canonical_cbor_v1 as decode;

fn reference(r: &ResourceRef) -> V {
    resource(&r.id, &r.digest)
}
fn value(t: &TypedValue) -> V {
    record(vec![("type", reference(&t.ty)), ("value", t.value.clone())])
}
fn root(r: &RootOccurrence) -> V {
    record(vec![
        ("targetProfile", reference(&r.target_profile)),
        ("world", V::Bytes(r.world.clone())),
        ("root", V::Bytes(r.root.clone())),
    ])
}
fn focus(c: &Collection) -> V {
    let owner = c
        .owner
        .iter()
        .map(|part| {
            record(vec![
                ("field", text(&part.field)),
                ("key", value(&part.key)),
            ])
        })
        .collect();
    record(vec![
        ("namespace", reference(&c.namespace)),
        ("root", root(&c.root)),
        ("owner", V::Array(owner)),
        ("field", text(&c.field)),
    ])
}
fn place(c: &Collection, key: V) -> V {
    record(vec![("collection", focus(c)), ("key", key)])
}
fn owner(p: &Place) -> V {
    place(&p.collection, value(&p.key))
}
fn number(n: u64) -> V {
    V::Integer(n.into())
}

fn fact(c: &Collection, key: &SupportKey, claim: &SlotClaim) -> Result<V, Failure> {
    let (kind, subject) = match key {
        SupportKey::Range(_) => ("range", focus(c)),
        SupportKey::Owner(_) => ("owner", owner(&c.owner_place().ok_or(Failure::Mismatch)?)),
        SupportKey::Slot(p) => (
            "slot",
            place(c, decode(&p.key).map_err(|_| Failure::Incomplete)?),
        ),
        SupportKey::Children(p) => (
            "children",
            place(c, decode(&p.key).map_err(|_| Failure::Incomplete)?),
        ),
    };
    let evidence = match claim {
        SlotClaim::Present(bytes) => record(vec![
            ("kind", text("present")),
            ("value", decode(bytes).map_err(|_| Failure::Incomplete)?),
        ]),
        SlotClaim::Members(n) => record(vec![("kind", text("members")), ("count", number(*n))]),
        _ => return Err(Failure::Incomplete),
    };
    Ok(record(vec![
        ("kind", text(kind)),
        ("subject", subject),
        (
            "evidence",
            value(&TypedValue {
                ty: super::super::binding::slot_claim_type(),
                value: evidence,
            }),
        ),
    ]))
}

fn envelope(kind: &str, body: V) -> Result<Vec<u8>, Failure> {
    encode(&record(vec![
        ("apiVersion", text("ambyte.collections.artifact/v1")),
        ("semantics", resource("ambyte.collections/v1", &MANIFEST)),
        ("features", V::Array(vec![text("slot"), text("traversal")])),
        ("kind", text(kind)),
        ("body", body),
    ]))
}

pub(super) fn project(s: &Source<'_>, r: &Reading) -> Result<(Vec<u8>, Vec<u8>), Failure> {
    let op = record(vec![
        ("sourceCore", reference(&s.operation.source_core)),
        ("intent", text(&s.operation.intent)),
    ]);
    let basis = record(vec![
        ("root", root(&s.basis.root)),
        ("snapshot", V::Bytes(s.basis.snapshot.clone())),
        ("evidence", value(&s.basis.evidence)),
    ]);
    let l = s.limits;
    let limits = record(vec![
        ("work", number(l.work)),
        ("scan", number(l.scan)),
        ("results", number(l.results)),
        ("requests", number(l.requests)),
        ("ownerDepth", number(l.owner_depth)),
        ("groupDepth", number(l.group_depth)),
        ("contentNodes", number(l.content_nodes)),
        ("contentLinks", number(l.content_links)),
    ]);
    let facts = r
        .support
        .iter()
        .map(|(k, v)| fact(s.collection, k, v))
        .collect::<Result<Vec<_>, _>>()?;
    let read_count = facts
        .len()
        .checked_sub(r.removals.len())
        .ok_or(Failure::Incomplete)?;
    let entries = r
        .entries
        .iter()
        .map(|(k, v)| {
            record(vec![
                ("key", typed("Key", k)),
                ("value", typed("Payload", v)),
            ])
        })
        .collect();
    let description = record(vec![
        (
            "focus",
            record(vec![
                ("kind", text("entries")),
                ("collection", focus(s.collection)),
            ]),
        ),
        ("permits", V::Array(vec![text("iter")])),
        ("limits", limits.clone()),
    ]);
    let status = record(vec![
        ("kind", text("entries")),
        ("entries", V::Array(entries)),
    ]);
    let reading = envelope(
        "reading",
        record(vec![
            ("operation", op.clone()),
            ("basis", basis.clone()),
            ("description", description),
            ("status", status),
            ("support", V::Array(facts[..read_count].to_vec())),
            ("workUsed", number(r.selection_work)),
        ]),
    )?;
    let predicate = match &s.mode {
        super::Mode::All => record(vec![("kind", text("all"))]),
        super::Mode::Equal(v) | super::Mode::RemoveEqual(v) => record(vec![
            ("kind", text("equal")),
            ("value", typed("Payload", v)),
        ]),
    };
    let mut requests = vec![record(vec![
        ("kind", text("iter")),
        ("collection", focus(s.collection)),
        ("predicate", predicate),
    ])];
    for p in &r.removals {
        requests.push(record(vec![
            ("kind", text("remove")),
            (
                "place",
                place(
                    s.collection,
                    decode(&p.key).map_err(|_| Failure::Incomplete)?,
                ),
            ),
        ]));
    }
    let mutations = V::Array(requests[1..].to_vec());
    let candidate = envelope(
        "candidate",
        record(vec![
            ("operation", op),
            ("basis", basis),
            ("limits", limits),
            ("requests", V::Array(requests)),
            ("mutations", mutations),
            ("ensures", V::Array(vec![])),
            ("support", V::Array(facts)),
            ("workUsed", number(r.work)),
        ]),
    )?;
    Ok((reading, candidate))
}
