// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "slot fixtures fail loudly on invalid test data"
)]
use super::*;
use crate::collections_slot::{required_support, SlotCandidate, SlotOutcome, SlotRequest};
fn store() -> SlotStore<GraphState> {
    SlotStore::with_state(GraphState::new(crate::make_warp_id("scan")))
}
fn write(store: &mut SlotStore<GraphState>, key: &[u8], value: &[u8], replace: bool) {
    let place = SlotPlace::new(collection(), component("Key", key).unwrap());
    let bytes = component("Payload", value).unwrap();
    let requests = vec![if replace {
        SlotRequest::Replace(place, bytes)
    } else {
        SlotRequest::Add(place, bytes)
    }];
    let claims = required_support(&requests)
        .into_iter()
        .map(|k| {
            let v = store.observe(&k);
            (k, v)
        })
        .collect();
    let candidate = SlotCandidate {
        id: [1; 32],
        basis: store.snapshot(),
        authority: [collection()].into(),
        requests,
        claims,
    };
    assert!(matches!(store.admit(&candidate), SlotOutcome::Admitted(_)));
}
fn collection() -> SlotCollection {
    SlotCollection::root(encode(&text("items")).unwrap())
}
fn budget() -> Budget {
    Budget {
        scan: 8,
        work: 128,
        results: 8,
        depth: 4,
        requests: 9,
        physical: 64,
    }
}
#[test]
fn empty_and_filtered_races_conflict() {
    let mut graph = store();
    let empty = graph.scan(&collection(), &Mode::All, budget()).unwrap();
    assert_eq!(empty.support.len(), 1);
    write(&mut graph, b"z", b"skip", false);
    assert_eq!(empty.validate(&graph), Err(Failure::Conflict));
    write(&mut graph, b"aa", b"yes", false);
    let filtered = graph
        .scan(&collection(), &Mode::Equal(b"yes".to_vec()), budget())
        .unwrap();
    assert_eq!(filtered.support.len(), 3);
    assert_eq!(filtered.entries.len(), 1);
    assert_eq!(filtered.work, 7);
    write(&mut graph, b"z", b"still excluded", true);
    assert_eq!(filtered.validate(&graph), Err(Failure::Conflict));
}
#[test]
fn metering_precedes_filter_and_order_is_canonical() {
    let mut graph = store();
    write(&mut graph, b"aa", b"x", false);
    write(&mut graph, b"z", b"y", false);
    let scan = graph.scan(&collection(), &Mode::All, budget()).unwrap();
    assert_eq!(scan.entries[0].0, b"z");
    for (limits, error) in [
        (
            Budget {
                work: 5,
                ..budget()
            },
            Failure::Work,
        ),
        (
            Budget {
                scan: 1,
                ..budget()
            },
            Failure::Scan,
        ),
        (
            Budget {
                physical: 1,
                ..budget()
            },
            Failure::LocalFence,
        ),
    ] {
        assert_eq!(
            graph
                .scan(&collection(), &Mode::Equal(b"never".to_vec()), limits)
                .unwrap_err(),
            error
        );
    }
}

fn compiler_fixture() -> (
    SlotStore<GraphState>,
    SlotBinding,
    Operation,
    Basis,
    Collection,
    SlotPlace,
    SlotPlace,
) {
    use echo_collections_slot::{
        judgment::{ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID},
        OwnerComponent, ResourceRef, RootOccurrence, TypedValue,
    };
    let root = RootOccurrence {
        target_profile: ResourceRef {
            id: ECHO_DPO_2_PROFILE_ID.into(),
            digest: ECHO_DPO_2_PROFILE_DIGEST,
        },
        world: b"world".to_vec(),
        root: b"root".to_vec(),
    };
    let basis = Basis {
        root: root.clone(),
        snapshot: b"snapshot-1".to_vec(),
        evidence: TypedValue {
            ty: ResourceRef {
                id: "echo.collections.support-evidence/v1".into(),
                digest: [3; 32],
            },
            value: V::Bytes(vec![7; 32]),
        },
    };
    let operation = Operation {
        source_core: ResourceRef {
            id: "consumer.inventory@1".into(),
            digest: [
                61, 137, 135, 118, 233, 166, 110, 129, 212, 89, 90, 19, 175, 216, 100, 37, 169,
                166, 172, 68, 122, 34, 199, 206, 111, 231, 59, 122, 171, 60, 198, 80,
            ],
        },
        intent: "scan".into(),
    };
    let focus = Collection {
        root: root.clone(),
        namespace: ResourceRef {
            id: "ambyte.collections@1".into(),
            digest: MANIFEST,
        },
        owner: vec![OwnerComponent {
            field: "shelves".into(),
            key: TypedValue {
                ty: ResourceRef {
                    id: "ambyte.collections@1.Key".into(),
                    digest: MANIFEST,
                },
                value: V::Bytes(b"s1".to_vec()),
            },
        }],
        field: "items".into(),
    };
    let mut grant = SlotBinding::new(focus.namespace.clone(), root);
    let c = grant.collection(&focus).unwrap();
    let parent = c.owner().unwrap().clone();
    grant.grant(parent.collection().clone());
    grant.grant(c.clone());
    let mut graph = store();
    let a = SlotPlace::new(c.clone(), component("Key", b"a").unwrap());
    let b = SlotPlace::new(c, component("Key", b"b").unwrap());
    for (index, (p, v)) in [(parent, b"s"), (a.clone(), b"b"), (b.clone(), b"c")]
        .into_iter()
        .enumerate()
    {
        let requests = vec![SlotRequest::Add(p, component("Payload", v).unwrap())];
        let claims = required_support(&requests)
            .into_iter()
            .map(|k| {
                let v = graph.observe(&k);
                (k, v)
            })
            .collect();
        assert!(matches!(
            graph.admit(&SlotCandidate {
                id: [u8::try_from(index).unwrap(); 32],
                basis: graph.snapshot(),
                authority: grant.authority.clone(),
                requests,
                claims
            }),
            SlotOutcome::Admitted(_)
        ));
    }
    (graph, grant, operation, basis, focus, a, b)
}

fn removal<'a>(operation: &'a Operation, basis: &'a Basis, focus: &'a Collection) -> Source<'a> {
    Source {
        operation,
        basis,
        collection: focus,
        snapshot: 3,
        mode: Mode::RemoveEqual(b"b".to_vec()),
        limits: Limits {
            work: 128,
            scan: 8,
            results: 8,
            requests: 16,
            owner_depth: 4,
            group_depth: 4,
            content_nodes: 0,
            content_links: 0,
        },
    }
}

#[test]
fn compiler_pair_removes_selected_only_after_full_verification() {
    let (mut graph, grant, operation, basis, focus, a, b) = compiler_fixture();
    let source = removal(&operation, &basis, &focus);
    let c = grant.collection(&focus).unwrap();
    let reading = hex::decode(include_str!("reading.hex").trim()).unwrap();
    let candidate = hex::decode(include_str!("candidate.hex").trim()).unwrap();
    let mut nested = decode_canonical_cbor_v1(&candidate).unwrap();
    let V::Map(top) = &mut nested else {
        panic!("expected envelope")
    };
    let body = top.iter_mut().find(|(k, _)| k == &text("body")).unwrap();
    if let V::Map(body) = &mut body.1 {
        let requests = body
            .iter_mut()
            .find(|(k, _)| k == &text("requests"))
            .unwrap();
        requests.1 = V::Array(vec![requests.1.clone()]);
    }
    assert_eq!(
        graph.admit_traversal(
            &grant,
            &source,
            budget(),
            &reading,
            &encode(&nested).unwrap()
        ),
        Err(Failure::Mismatch)
    );
    let mut changed = candidate.clone();
    changed.push(0);
    assert_eq!(
        graph.admit_traversal(&grant, &source, budget(), &reading, &changed),
        Err(Failure::Mismatch)
    );
    for (limit, failure) in [
        (
            Budget {
                work: 13,
                ..budget()
            },
            Failure::Work,
        ),
        (
            Budget {
                depth: 0,
                ..budget()
            },
            Failure::Depth,
        ),
        (
            Budget {
                results: 0,
                ..budget()
            },
            Failure::Results,
        ),
        (
            Budget {
                requests: 1,
                ..budget()
            },
            Failure::Requests,
        ),
    ] {
        assert_eq!(
            graph.admit_traversal(&grant, &source, limit, &reading, &candidate),
            Err(failure)
        );
    }
    assert_eq!(graph.snapshot(), 3);
    let projected =
        wire::project(&source, &graph.scan(&c, &source.mode, budget()).unwrap()).unwrap();
    for (want, actual) in [(&reading, &projected.0), (&candidate, &projected.1)] {
        assert_eq!(want.iter().zip(actual).position(|(x, y)| x != y), None);
        assert_eq!(want.len(), actual.len());
    }
    let receipt = graph
        .admit_traversal(&grant, &source, budget(), &reading, &candidate)
        .unwrap();
    assert_eq!(receipt.reading.work, 14);
    assert_eq!(receipt.reading.selection_work, 8);
    assert_eq!(receipt.reading.support.len(), 5);
    assert_eq!(receipt.reading.basis, 3);
    assert_eq!(receipt.snapshot, 4);
    assert_eq!(graph.observe(&SupportKey::Slot(a)), SlotClaim::Absent);
    assert_eq!(
        graph.observe(&SupportKey::Slot(b)),
        SlotClaim::Present(component("Payload", b"c").unwrap())
    );
    assert_eq!(
        graph.admit_traversal(&grant, &source, budget(), &reading, &candidate),
        Err(Failure::Conflict)
    );
}

#[test]
fn removal_preparation_shares_one_budget_across_members() {
    let mut graph = store();
    for key in [b"a", b"b"] {
        write(&mut graph, key, b"x", false);
    }
    let mode = Mode::RemoveEqual(b"x".to_vec());
    // Eight units to select two members, then five per child-checked removal.
    assert_eq!(
        graph.scan(
            &collection(),
            &mode,
            Budget {
                work: 17,
                ..budget()
            }
        ),
        Err(Failure::Work)
    );
    assert_eq!(
        graph
            .scan(
                &collection(),
                &mode,
                Budget {
                    work: 18,
                    ..budget()
                }
            )
            .unwrap()
            .work,
        18
    );
}

fn assert_bad_declaration(
    graph: &mut SlotStore<GraphState>,
    grant: &SlotBinding,
    source: &Source<'_>,
) {
    let c = grant.collection(source.collection).unwrap();
    let scan = graph.scan(&c, &source.mode, budget()).unwrap();
    let (reading, candidate) = wire::project(source, &scan).unwrap();
    let snapshot = graph.snapshot();
    let receipts = graph.history().len();
    for physical in [budget().physical, 0] {
        assert_eq!(
            graph.admit_traversal(
                grant,
                source,
                Budget {
                    physical,
                    ..budget()
                },
                &reading,
                &candidate
            ),
            Err(Failure::Mismatch)
        );
        assert_eq!(graph.snapshot(), snapshot);
        assert_eq!(graph.history().len(), receipts);
    }
}

#[test]
fn paired_bytes_cannot_authorize_malformed_basis_evidence() {
    let (mut graph, grant, operation, mut basis, focus, _, _) = compiler_fixture();
    for value in [
        V::Bytes(vec![7; 31]),
        V::Bytes(vec![7; 33]),
        text("not bytes"),
    ] {
        basis.evidence.value = value;
        assert_bad_declaration(&mut graph, &grant, &removal(&operation, &basis, &focus));
    }
}

#[test]
fn paired_bytes_cannot_exceed_any_declared_ceiling() {
    use echo_collections_slot::judgment::ECHO_SLOT_CEILINGS as cap;
    let (mut graph, grant, operation, basis, focus, _, _) = compiler_fixture();
    let mut source = removal(&operation, &basis, &focus);
    for declared in [
        Limits {
            content_nodes: cap.content_nodes + 1,
            ..cap
        },
        Limits {
            content_links: cap.content_links + 1,
            ..cap
        },
        Limits {
            work: cap.work + 1,
            ..cap
        },
        Limits {
            scan: cap.scan + 1,
            ..cap
        },
        Limits {
            results: cap.results + 1,
            ..cap
        },
        Limits {
            requests: cap.requests + 1,
            ..cap
        },
        Limits {
            group_depth: cap.group_depth + 1,
            ..cap
        },
        Limits {
            owner_depth: cap.owner_depth + 1,
            ..cap
        },
    ] {
        source.limits = declared;
        assert_bad_declaration(&mut graph, &grant, &source);
    }
}

#[test]
fn exact_physical_budget_includes_unrelated_edges_without_rescanning() {
    let (mut graph, grant, operation, basis, focus, a, b) = compiler_fixture();
    // An unrelated edge to a real slot consumes physical budget but cannot
    // establish a child. A second generic children walk would misclassify it.
    graph.state.link_unrelated_for_test(&a, &b);
    let source = removal(&operation, &basis, &focus);
    let reading = hex::decode(include_str!("reading.hex").trim()).unwrap();
    let candidate = hex::decode(include_str!("candidate.hex").trim()).unwrap();
    let receipts = graph.history().len();
    let attempt = |store: &mut SlotStore<GraphState>, physical| {
        store.admit_traversal(
            &grant,
            &source,
            Budget {
                physical,
                ..budget()
            },
            &reading,
            &candidate,
        )
    };
    assert_eq!(attempt(&mut graph, 2), Err(Failure::LocalFence));
    assert_eq!(graph.snapshot(), 3);
    assert_eq!(graph.history().len(), receipts);
    assert!(matches!(
        graph.observe(&SupportKey::Slot(a.clone())),
        SlotClaim::Present(_)
    ));
    let receipt = attempt(&mut graph, 3).unwrap();
    assert_eq!(receipt.snapshot, 4);
    assert_eq!(graph.history().len(), receipts + 1);
    assert_eq!(graph.observe(&SupportKey::Slot(a)), SlotClaim::Absent);
}
