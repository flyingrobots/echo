// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use echo_collections_slot::traversal::*;
use echo_collections_slot::{judgment::*, *};
use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as V};

#[test]
fn incomplete_is_distinct_from_unavailable() {
    let source = source();
    for (observation, expected) in [
        (Observation::Incomplete, Refusal::Incomplete),
        (Observation::Unavailable, Refusal::Unavailable),
        (Observation::OwnerMissing, Refusal::OwnerMissing),
    ] {
        assert_eq!(
            judge(&source, &snapshot(&source, observation), &[], &[]),
            Err(expected)
        );
    }
}

fn resource(id: &str, digest: [u8; 32]) -> ResourceRef {
    ResourceRef {
        id: id.into(),
        digest,
    }
}
fn evidence() -> TypedValue {
    TypedValue {
        ty: resource("proof", [1; 32]),
        value: V::Bytes(vec![2; 32]),
    }
}
fn source() -> Source {
    let root = RootOccurrence {
        target_profile: resource(ECHO_DPO_2_PROFILE_ID, ECHO_DPO_2_PROFILE_DIGEST),
        world: vec![3],
        root: vec![4],
    };
    Source {
        operation: Operation {
            source_core: resource("inventory", [5; 32]),
            intent: "delete".into(),
        },
        basis: Basis {
            root: root.clone(),
            snapshot: vec![6],
            evidence: evidence(),
        },
        collection: Collection {
            namespace: resource("ambyte.collections@1", MANIFEST),
            root,
            owner: vec![],
            field: "items".into(),
        },
        limits: ECHO_SLOT_CEILINGS,
        mode: Mode::RemoveEqual(vec![8]),
    }
}
fn snapshot(s: &Source, observation: Observation) -> Snapshot {
    Snapshot {
        basis: s.basis.clone(),
        collection: s.collection.clone(),
        observation,
    }
}
fn complete(s: &Source) -> Snapshot {
    snapshot(
        s,
        Observation::Complete {
            membership: vec![vec![7], vec![8]],
            inspected: vec![(vec![7], vec![8]), (vec![8], vec![9])],
            evidence: vec![evidence(); 4],
        },
    )
}
fn t(s: &str) -> V {
    V::Text(s.into())
}
fn map(fields: Vec<(&str, V)>) -> V {
    V::Map(fields.into_iter().map(|(k, v)| (t(k), v)).collect())
}
fn digest(d: [u8; 32]) -> V {
    V::Array(vec![t("sha256"), V::Bytes(d.to_vec())])
}
fn reference(r: &ResourceRef) -> V {
    map(vec![("id", t(&r.id)), ("digest", digest(r.digest))])
}
fn typed_value(r: &ResourceRef, b: Vec<u8>) -> V {
    map(vec![("type", reference(r)), ("value", V::Bytes(b))])
}

// Hand-built Ambyte #573 records. Key 7 holds 8, key 8 holds 9.
fn pair(
    s: &Source,
    removed: u8,
    exclude_support: bool,
) -> Result<(Vec<u8>, Vec<u8>), Box<dyn std::error::Error>> {
    let root = map(vec![
        ("world", V::Bytes(vec![3])),
        ("root", V::Bytes(vec![4])),
        ("targetProfile", reference(&s.basis.root.target_profile)),
    ]);
    let proof = typed_value(&evidence().ty, vec![2; 32]);
    let basis = map(vec![
        ("root", root.clone()),
        ("snapshot", V::Bytes(vec![6])),
        ("evidence", proof.clone()),
    ]);
    let op = map(vec![
        ("sourceCore", reference(&s.operation.source_core)),
        ("intent", t("delete")),
    ]);
    let c = map(vec![
        ("namespace", reference(&s.collection.namespace)),
        ("root", root),
        ("owner", V::Array(vec![])),
        ("field", t("items")),
    ]);
    let key = |k| typed_value(&resource("ambyte.collections@1.Key", MANIFEST), vec![k]);
    let payload = typed_value(&resource("ambyte.collections@1.Payload", MANIFEST), vec![8]);
    let place = |k| map(vec![("collection", c.clone()), ("key", key(k))]);
    let fact = |kind: &str, subject| {
        map(vec![
            ("kind", t(kind)),
            ("subject", subject),
            ("evidence", proof.clone()),
        ])
    };
    let mut facts = vec![fact("slot", place(7))];
    if !exclude_support {
        facts.push(fact("slot", place(8)));
    }
    facts.push(fact("range", c.clone()));
    let limits = map(vec![
        ("work", V::Integer(4096)),
        ("scan", V::Integer(64)),
        ("results", V::Integer(64)),
        ("requests", V::Integer(64)),
        ("ownerDepth", V::Integer(4)),
        ("groupDepth", V::Integer(4)),
        ("contentNodes", V::Integer(0)),
        ("contentLinks", V::Integer(0)),
    ]);
    let wire = |kind: &str, body| {
        encode_canonical_cbor_v1(&map(vec![
            ("apiVersion", t("ambyte.collections.artifact/v1")),
            (
                "semantics",
                map(vec![
                    ("id", t("ambyte.collections/v1")),
                    ("digest", digest(MANIFEST)),
                ]),
            ),
            ("features", V::Array(vec![t("slot"), t("traversal")])),
            ("kind", t(kind)),
            ("body", body),
        ]))
    };
    let focus = map(vec![("kind", t("entries")), ("collection", c.clone())]);
    let description = map(vec![
        ("focus", focus),
        ("permits", V::Array(vec![t("iter")])),
        ("limits", limits.clone()),
    ]);
    let entry = map(vec![("key", key(7)), ("value", payload.clone())]);
    let status = map(vec![
        ("kind", t("entries")),
        ("entries", V::Array(vec![entry])),
    ]);
    let reading = wire(
        "reading",
        map(vec![
            ("operation", op.clone()),
            ("basis", basis.clone()),
            ("description", description),
            ("status", status),
            ("support", V::Array(facts.clone())),
            ("workUsed", V::Integer(7)),
        ]),
    )?;
    facts.push(fact("children", place(removed)));
    let remove = map(vec![("kind", t("remove")), ("place", place(removed))]);
    let predicate = map(vec![("kind", t("equal")), ("value", payload)]);
    let iter = map(vec![
        ("kind", t("iter")),
        ("collection", c),
        ("predicate", predicate),
    ]);
    let candidate = wire(
        "candidate",
        map(vec![
            ("operation", op),
            ("basis", basis),
            ("limits", limits),
            ("requests", V::Array(vec![iter, remove.clone()])),
            ("support", V::Array(facts)),
            ("mutations", V::Array(vec![remove])),
            ("ensures", V::Array(vec![])),
            ("workUsed", V::Integer(12)),
        ]),
    )?;
    Ok((reading, candidate))
}

#[test]
fn selection_uses_original_values_and_keeps_exclusions() -> Result<(), Box<dyn std::error::Error>> {
    let s = source();
    let mut snap = complete(&s);
    let (r, c) = pair(&s, 7, false)?;
    assert_eq!(judge(&s, &snap, &r, &c), Ok(()));
    let (_, wrong) = pair(&s, 8, false)?;
    assert_eq!(judge(&s, &snap, &r, &wrong), Err(Refusal::Candidate));
    let (missing, _) = pair(&s, 7, true)?;
    assert_eq!(judge(&s, &snap, &missing, &c), Err(Refusal::Reading));
    let mut changed = s.clone();
    changed.mode = Mode::Equal(vec![8]);
    assert!(judge(&changed, &snap, &r, &c).is_err());
    changed = s.clone();
    changed.limits.scan = 1;
    assert_eq!(judge(&changed, &snap, &r, &c), Err(Refusal::Bound));
    snap.basis.snapshot.push(1);
    assert_eq!(judge(&s, &snap, &r, &c), Err(Refusal::Basis));
    Ok(())
}

#[test]
fn malformed_coverage_and_forged_evidence_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    let s = source();
    let (r, c) = pair(&s, 7, false)?;
    let mut snap = complete(&s);
    if let Observation::Complete { membership, .. } = &mut snap.observation {
        membership.swap(0, 1);
    }
    assert_eq!(judge(&s, &snap, &r, &c), Err(Refusal::Evidence));
    let mut snap = complete(&s);
    if let Observation::Complete { evidence, .. } = &mut snap.observation {
        evidence[1].value = V::Bytes(vec![42]);
    }
    assert_eq!(judge(&s, &snap, &r, &c), Err(Refusal::Reading));
    let mut snap = complete(&s);
    if let Observation::Complete { inspected, .. } = &mut snap.observation {
        inspected[0].1 = vec![9];
    }
    assert_eq!(judge(&s, &snap, &r, &c), Err(Refusal::Evidence));
    for (work, requests, results) in [(11, 2, 1), (12, 1, 1), (12, 2, 0)] {
        let mut constrained = s.clone();
        constrained.limits.work = work;
        constrained.limits.requests = requests;
        constrained.limits.results = results;
        assert_eq!(
            judge(&constrained, &complete(&s), &r, &c),
            Err(Refusal::Bound)
        );
    }
    Ok(())
}
