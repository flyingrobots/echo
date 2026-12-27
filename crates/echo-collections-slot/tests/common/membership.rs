// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use echo_collections_slot::membership::{
    Action, Aggregate, Extent, Plan, Reading, Refusal, Snapshot, Source, MANIFEST,
};
use echo_collections_slot::{
    judgment::*, Basis, Collection, Operation, OwnerComponent, Place, Request, ResourceRef,
    RootOccurrence, SupportFact, SupportKind as K, SupportSubject as T, TypedValue,
};
use echo_edict_canonical::CanonicalValueV1 as V;

fn resource(id: &str) -> ResourceRef {
    ResourceRef {
        id: id.into(),
        digest: MANIFEST,
    }
}
fn typed(name: &str, bytes: &[u8]) -> TypedValue {
    TypedValue {
        ty: resource(&format!("ambyte.collections@1.{name}")),
        value: V::Bytes(bytes.to_vec()),
    }
}
fn point(r: Request) -> Action {
    Action::Point(Box::new(r))
}
fn fact(kind: K, subject: T) -> SupportFact {
    SupportFact {
        kind,
        subject,
        evidence: typed("Evidence", b"observed"),
    }
}

// Independent transcription of Restock and its expected 37 work units from
// ambyte-lang/ambyte@f2b1b930 tests/collections_slot_lowering/membership.rs.
fn restock() -> (Source, Snapshot, Plan) {
    let root = RootOccurrence {
        target_profile: ResourceRef {
            id: ECHO_DPO_2_PROFILE_ID.into(),
            digest: ECHO_DPO_2_PROFILE_DIGEST,
        },
        world: vec![1],
        root: vec![2],
    };
    let basis = Basis {
        root: root.clone(),
        snapshot: vec![3],
        evidence: typed("Anchor", &[7; 32]),
    };
    let shelves = Collection {
        namespace: resource("ambyte.collections@1"),
        root,
        owner: vec![],
        field: "shelves".into(),
    };
    let kept = Place {
        collection: shelves.clone(),
        key: typed("Key", b"s1"),
    };
    let items = Collection {
        owner: vec![OwnerComponent {
            field: "shelves".into(),
            key: kept.key.clone(),
        }],
        field: "items".into(),
        ..shelves.clone()
    };
    let fresh = Place {
        collection: items.clone(),
        key: typed("Key", b"fresh"),
    };
    let gone = Place {
        collection: items.clone(),
        key: typed("Key", b"gone"),
    };
    let add = Request::Add(fresh.clone(), typed("Payload", b"west"));
    let replace = Request::Replace(kept.clone(), typed("Payload", b"west"));
    let remove = Request::Remove(gone.clone());
    let source = Source {
        operation: Operation {
            source_core: resource("consumer.inventory@1"),
            intent: "restock".into(),
        },
        requirement: ContractHeader {
            api_version: "ambyte.collections.artifact/v1".into(),
            semantics_id: "ambyte.collections/v1".into(),
            semantics_digest: MANIFEST.to_vec(),
            features: vec!["membership".into(), "slot".into(), "traversal".into()],
        },
        basis: basis.clone(),
        limits: ECHO_SLOT_CEILINGS,
        requests: vec![
            point(Request::Get(fresh.clone())),
            point(Request::Get(kept.clone())),
            point(Request::Get(gone.clone())),
            point(add.clone()),
            point(replace.clone()),
            point(remove.clone()),
            point(Request::Get(fresh.clone())),
            point(Request::Get(gone.clone())),
            Action::Iter(Box::new(items.clone())),
        ],
        commit_failures_digest: [4; 32],
    };
    let evidence = vec![
        fact(K::Slot, T::Place(kept.clone())),
        fact(K::Slot, T::Place(gone.clone())),
        fact(K::Slot, T::Place(fresh)),
        fact(K::Range, T::Collection(items.clone())),
        fact(K::Owner, T::Place(kept)),
        fact(K::Children, T::Place(gone)),
    ];
    let entries = vec![(b"gone".to_vec(), b"apples".to_vec())];
    let snapshot = Snapshot {
        basis,
        evidence: evidence.clone(),
        extents: vec![
            Extent {
                collection: shelves,
                capacity: 1,
                entries: vec![(b"s1".to_vec(), b"east".to_vec())],
            },
            Extent {
                collection: items.clone(),
                capacity: 1,
                entries: entries.clone(),
            },
        ],
    };
    let old = Reading::Get(Some(b"apples".to_vec()));
    let plan = Plan {
        source: source.clone(),
        readings: vec![
            Reading::Get(None),
            Reading::Get(Some(b"east".to_vec())),
            old.clone(),
            Reading::Get(None),
            old,
            Reading::Iter(entries),
        ],
        support: evidence,
        mutations: vec![replace, remove, add],
        aggregates: vec![Aggregate {
            collection: items,
            before: 1,
            added: 1,
            removed: 1,
            after: 1,
            capacity: 1,
        }],
        work_used: 37,
    };
    (source, snapshot, plan)
}

#[test]
fn full_remove_plus_add_preserves_owner_and_snapshot() {
    let (s, w, p) = restock();
    assert_eq!(judge(&s, &w, &p), Ok(()));
}

#[test]
fn refuses_inflated_capacity() {
    let (s, w, mut p) = restock();
    p.aggregates[0].capacity = 2;
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Capacity));
}

#[test]
fn refuses_missing_owner_fact() {
    let (s, w, mut p) = restock();
    p.support.retain(|f| f.kind != K::Owner);
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Support));
}

#[test]
fn refuses_nonempty_owner_removal_even_when_child_leaves() -> Result<(), &'static str> {
    let (mut s, w, mut p) = restock();
    let owner = w.extents[1]
        .collection
        .owner_place()
        .ok_or("expected owned items")?;
    let remove = Request::Remove(owner);
    s.requests[4] = point(remove.clone());
    p.source = s.clone();
    p.mutations[0] = remove;
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Ownership));
    Ok(())
}

#[test]
fn empty_iteration_still_needs_range() {
    let (mut s, mut w, mut p) = restock();
    w.extents[1].entries.clear();
    s.requests = s.requests.split_off(8);
    w.evidence.retain(|f| matches!(f.kind, K::Owner | K::Range));
    p.source = s.clone();
    p.support = w.evidence.clone();
    p.readings = vec![Reading::Iter(vec![])];
    p.mutations.clear();
    p.aggregates.clear();
    p.work_used = 3;
    assert_eq!(judge(&s, &w, &p), Ok(()));
    p.support.retain(|f| f.kind != K::Range);
    w.evidence = p.support.clone();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Support));
}

#[test]
fn refuses_read_your_writes() {
    let (s, w, mut p) = restock();
    p.readings[3] = Reading::Get(Some(b"west".to_vec()));
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Reading));
}

#[test]
fn refuses_refunded_work() {
    let (s, w, mut p) = restock();
    p.work_used -= 1;
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Work));
}

#[test]
fn refuses_detached_payload() {
    let (s, w, mut p) = restock();
    p.mutations.pop();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Mutation));
}

#[test]
fn refuses_foreign_intent() {
    let (s, w, mut p) = restock();
    p.source.operation.intent = "other".into();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Binding));
}

#[test]
fn addition_without_removal_overflows_the_observed_capacity() {
    let (mut s, w, mut p) = restock();
    s.requests.remove(5);
    p.source = s.clone();
    p.mutations.remove(1);
    p.aggregates[0].removed = 0;
    p.aggregates[0].after = 2;
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Capacity));
}

#[test]
fn rejects_owner_removed_alongside_new_child() -> Result<(), &'static str> {
    let (mut s, mut w, mut p) = restock();
    let owner = w.extents[1]
        .collection
        .owner_place()
        .ok_or("expected owned items")?;
    w.extents[1].entries.clear();
    s.requests = vec![point(Request::Remove(owner)), s.requests[3].clone()];
    p.source = s.clone();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Ownership));
    Ok(())
}

#[test]
fn duplicate_write_is_not_coalesced() {
    let (mut s, w, mut p) = restock();
    s.requests.push(s.requests[3].clone());
    p.source = s.clone();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Mutation));
}

#[test]
fn empty_observation_must_be_explicit() {
    let (s, mut w, p) = restock();
    w.extents.pop();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Observation));
}

#[test]
fn refuses_underbudget_scan() {
    let (mut s, w, mut p) = restock();
    s.limits.scan = 0;
    p.source = s.clone();
    assert_eq!(judge(&s, &w, &p), Err(Refusal::Bound));
}
