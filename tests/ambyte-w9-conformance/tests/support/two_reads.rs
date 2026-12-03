// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! W9 beyond one read: the compiler's two-read program (flyingrobots/amblicit#411,
//! merged; lawpack ceilings from #415, `34d56fcb`) through the reference oracle and through Echo's
//! production `tick_once`.
//!
//! The package is Echo's lowerer's output for the compiler's two-read
//! lowering request (`fixtures/lowering/bounded-two-reads/` at `34d56fcb`,
//! `cargo xtask lowering-capture-goldens --check`); the lowerer crate's test
//! `the_retained_two_read_package_is_the_lowerers_output` ties the bytes to
//! it. The program reads two distinct atoms, compares each with a plan
//! argument and guards each: `U = 2 * (5 + M) + 2 * (2 + 1)`.
//!
//! Expected charges are summed by hand from `ambyte-tariff/2` (read `5 + n`
//! or 5 on failure, comparison 2, guard 1, inactive events free) and equal
//! the oracle's own vectors (`ambyte-oracle` `atoms/two_reads.rs`).

use super::*;

/// The package: `warp-core`'s retained fixture, the lowerer's output.
const TWO_PACKAGE_HEX: &str = include_str!(
    "../../../../crates/warp-core/tests/fixtures/ambyte-two-reads/executable-operation-package.hex"
);
/// The package's Core coordinate and `operation_coordinate`.
/// SHA-256 of the 14,132 package bytes.
const TWO_PACKAGE_SHA256: &str = "5410fed35c2c47c68151001db17ec8d1357edf5c8d2f63be0533dcf345882469";
const TWO_MODULE: &str = "jedit.text.replace_two_ranges@1";
const TWO_COORDINATE: &str = "jedit.text.replace_two_ranges@1.replaceRange";
/// `U = 2 * (5 + 1,048,576) + 2 * (2 + 1)`.
const U2: u64 = 2 * (READ_LOOKUP + READ_PER_BYTE * M) + 2 * (COMPARISON + GUARD);
const _: () = assert!(U2 == 2_097_168);
/// Both succeed: `(5 + 5) + 3` and `(5 + 3) + 3`.
const C_BOTH: u64 = (READ_LOOKUP + 5 + COMPARISON + GUARD) + (READ_LOOKUP + 3 + COMPARISON + GUARD);
const _: () = assert!(C_BOTH == 24);
/// Both empty: `(5 + 3) * 2`.
const C_BOTH_EMPTY: u64 = 2 * (READ_LOOKUP + COMPARISON + GUARD);
const _: () = assert!(C_BOTH_EMPTY == 16);
/// The first succeeds (13); the second read fails (5), its comparison and
/// guard inactive.
const C_SECOND_FAILS: u64 = C_FIVE + READ_LOOKUP;
const _: () = assert!(C_SECOND_FAILS == 18);
/// The first guard fails (13): the evaluation ends and the second read never runs.
const C_FIRST_GUARD: u64 = C_FIVE;
/// Both atoms of `M` bytes: the charge is `U`.
const C_BOTH_AT_M: u64 = 2 * (READ_LOOKUP + READ_PER_BYTE * M + COMPARISON + GUARD);

fn two_package() -> Vec<u8> {
    let bytes = unhex(TWO_PACKAGE_HEX);
    assert_eq!(
        hex(&Sha256::digest(&bytes)),
        TWO_PACKAGE_SHA256,
        "the pinned two-read package"
    );
    bytes
}

fn second_id() -> [u8; 32] {
    make_node_id("w9-second").0
}

fn second_address() -> TypedAddress {
    TypedAddress {
        node: ONode(second_id()),
        ..address()
    }
}

/// What the two read nodes hold.
#[derive(Clone, Debug)]
struct Pair {
    first: Stored,
    second: Stored,
}

fn pair(first: &[u8], second: &[u8]) -> Pair {
    Pair {
        first: Stored::Document(first.to_vec()),
        second: Stored::Document(second.to_vec()),
    }
}

/// The plan arguments and `B`.
#[derive(Clone, Debug)]
struct TwoInput {
    first_expected: Vec<u8>,
    second_expected: Vec<u8>,
    budget: u64,
}

impl TwoInput {
    fn new(first: &[u8], second: &[u8]) -> Self {
        Self {
            first_expected: first.to_vec(),
            second_expected: second.to_vec(),
            budget: U2,
        }
    }
}

fn two_translation() -> Result<Translation, Stop> {
    let bytes = two_package();
    let pin = package_digest(&bytes);
    at(Step::OraclePackage, translate(&bytes, pin))
}

fn two_oracle_invocation(t: &Translation, input: &TwoInput) -> Invocation {
    let args = t
        .parameters
        .iter()
        .map(|p| {
            let value = match p.path.last().map(String::as_str) {
                Some("first") => OValue::Address(address()),
                Some("second") => OValue::Address(second_address()),
                Some("firstExpected") => OValue::Bytes(input.first_expected.clone()),
                Some("secondExpected") => OValue::Bytes(input.second_expected.clone()),
                other => panic!("the package projects an unknown input field {other:?}"),
            };
            (p.name.clone(), value)
        })
        .collect();
    Invocation {
        args,
        basis: BasisId(0),
    }
}

fn two_oracle_basis(stored: &Pair) -> MemoryBasis {
    let ids = ids();
    let mut atoms = Vec::new();
    let mut non_atoms = Vec::new();
    for (node, held) in [
        (ONode(ids.node), &stored.first),
        (ONode(second_id()), &stored.second),
    ] {
        let at = |ty| TypedAddress {
            node,
            ty: AtomTypeId(ty),
            ..address()
        };
        match held {
            Stored::Document(bytes) => atoms.push((at(ids.document), bytes.clone())),
            Stored::OtherAtom(bytes) => atoms.push((at(ids.other), bytes.clone())),
            Stored::NonAtom => non_atoms.push((OWarp(ids.warp), node)),
            Stored::Absent => {}
        }
    }
    MemoryBasis::new(BasisId(0), BTreeMap::new())
        .with_atoms(atoms)
        .with_non_atom_attachments(non_atoms)
}

fn two_oracle_observe(
    t: &Translation,
    ctx: &AdmittedContext,
    stored: &Pair,
    inv: &Invocation,
) -> Observation {
    let basis = two_oracle_basis(stored);
    let mut runs = Standard::eight().into_iter().map(|(name, mut schedule)| {
        let obs =
            ambyte_oracle::evaluate(&t.plan, inv, ctx, &basis, &MemoryIntrinsics, &mut schedule);
        (name, obs)
    });
    let (_, first) = runs.next().unwrap_or_else(|| panic!("no schedules"));
    for (name, obs) in runs {
        assert_eq!(obs, first, "schedule {name} disagrees");
    }
    first
}

/// One oracle tick, capacity `U2`, both addresses declared (rule P7).
fn two_oracle_tick(
    t: &Translation,
    ctx: &AdmittedContext,
    inv: &Invocation,
    stored: &Pair,
) -> Result<TickReport, Stop> {
    let op = Operation {
        plan: t.plan.clone(),
        context: ctx.clone(),
        keys: |_| BTreeSet::new(),
        atom_reads: declared_atom_reads,
    };
    let ingress = [Intent {
        seq: 0,
        op: &op,
        invocation: inv.clone(),
    }];
    let mut store = MemoryStore::new(BTreeMap::new());
    let mut status: BTreeMap<u64, Status> = BTreeMap::new();
    let mut evaluator = |intent: &Intent<'_>, _: &MemoryBasis| {
        Ok(ambyte_oracle::evaluate(
            &intent.op.plan,
            &intent.invocation,
            &intent.op.context,
            &two_oracle_basis(stored),
            &MemoryIntrinsics,
            &mut Standard::Source,
        ))
    };
    let report = at(
        Step::OracleTick,
        run_tick(
            &mut store,
            &ingress,
            &mut status,
            U2,
            CompletionOrder::Ingress,
            &mut evaluator,
        ),
    )?;
    assert_eq!(
        report.uncovered,
        BTreeMap::new(),
        "uncovered atom dependencies"
    );
    Ok(report)
}

fn two_echo_host(stored: &Pair, wal: &TrustedRuntimeWalConfig) -> Echo {
    let ids = ids();
    let warp_id = warp_core::WarpId(ids.warp);
    let root = make_node_id("w9-root");
    let mut store = GraphStore::new(warp_id);
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("w9-root"),
        },
    );
    for (node, held) in [(ids.node, &stored.first), (second_id(), &stored.second)] {
        let attachment = match held {
            Stored::Document(bytes) => Some(AttachmentValue::Atom(AtomPayload::new(
                warp_core::TypeId(ids.document),
                bytes.clone().into(),
            ))),
            Stored::OtherAtom(bytes) => Some(AttachmentValue::Atom(AtomPayload::new(
                warp_core::TypeId(ids.other),
                bytes.clone().into(),
            ))),
            Stored::NonAtom => Some(AttachmentValue::Descend(warp_id)),
            Stored::Absent => None,
        };
        if attachment.is_some() {
            let local_id = warp_core::NodeId(node);
            store.insert_node(
                local_id,
                NodeRecord {
                    ty: make_type_id("node"),
                },
            );
            store.set_node_attachment(local_id, attachment);
        }
    }
    let worldline_id = WorldlineId::from_bytes([9; 32]);
    let head = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("w9-head"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(
            worldline_id,
            WorldlineState::from_root_store(store, root).unwrap_or_else(|e| panic!("{e:?}")),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    runtime
        .register_writer_head(WriterHead::with_routing(
            head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut engine_store = GraphStore::default();
    engine_store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("w9-engine-root"),
        },
    );
    let engine = EngineBuilder::new(engine_store, root)
        .scheduler(SchedulerKind::Radix)
        .workers(1)
        .build();
    let mut host = TrustedRuntimeHost::new(runtime, engine).unwrap_or_else(|e| panic!("{e:?}"));
    host.enable_runtime_wal(wal.clone())
        .unwrap_or_else(|e| panic!("{e:?}"));
    Echo {
        host,
        head,
        target: NodeKey {
            warp_id,
            local_id: warp_core::NodeId(ids.node),
        },
    }
}

fn two_admission_policy(bytes: &[u8]) -> EchoOperationAdmissionPolicy {
    let open =
        EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    let target: [u8; 32] = unhex(FIXTURE_TARGET).try_into().unwrap_or([0; 32]);
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        TWO_COORDINATE,
        profile_digest(AUTHORITY_PROFILE),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new([target], open)
            .unwrap_or_else(|e| panic!("{e:?}")),
    )
}

/// The C006 ten-field invocation of the two-read plan; the application basis
/// is the authored selection `first.nodeId`.
fn two_invocation(
    echo: &Echo,
    installed: &InstalledEchoOperation,
    input: &TwoInput,
    grant_identity: [u8; 32],
) -> Vec<u8> {
    let basis = echo
        .host
        .echo_operation_evaluation_basis_v1(
            echo.head,
            EchoOperationApplicationBasisV1::new(
                profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
                ids().node,
            ),
        )
        .unwrap_or_else(|e| panic!("Echo resolves the current parent basis: {e:?}"));
    let carrier = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        basis,
        profile_digest("w9-grant"),
        installed.budget_ceiling(),
        echo.target,
        [0; 32],
        Vec::new(),
    )
    .to_canonical_bytes()
    .unwrap_or_else(|e| panic!("{e:?}"));
    let carrier = decode_canonical_cbor_v1(&carrier).unwrap_or_else(|e| panic!("{e:?}"));
    let ids = ids();
    let address = |node: [u8; 32]| {
        record([
            ("warpId", Cbor::Bytes(ids.warp.to_vec())),
            ("nodeId", Cbor::Bytes(node.to_vec())),
            ("typeId", Cbor::Bytes(ids.document.to_vec())),
        ])
    };
    let application_input = encode_canonical_cbor_v1(&record([
        ("first", address(ids.node)),
        ("firstExpected", Cbor::Bytes(input.first_expected.clone())),
        ("second", address(second_id())),
        ("secondExpected", Cbor::Bytes(input.second_expected.clone())),
    ]))
    .unwrap_or_else(|e| panic!("{e:?}"));
    let aperture = |node: [u8; 32]| {
        record([
            ("node_id", Cbor::Bytes(node.to_vec())),
            ("warp_id", Cbor::Bytes(ids.warp.to_vec())),
        ])
    };
    encode_canonical_cbor_v1(&record([
        ("schema", text("echo.operation-invocation/v1")),
        ("kind", text("compiler-produced-bounded-read/v1")),
        (
            "authority_grant_identity",
            Cbor::Bytes(grant_identity.to_vec()),
        ),
        (
            "delegated_budget",
            field(&carrier, "delegated_budget").unwrap_or(Cbor::Null),
        ),
        (
            "evaluation_basis",
            field(&carrier, "evaluation_basis").unwrap_or(Cbor::Null),
        ),
        ("operation_coordinate", text(TWO_COORDINATE)),
        (
            "package_id",
            Cbor::Bytes(installed.package_id().as_hash().to_vec()),
        ),
        ("application_input_bytes", Cbor::Bytes(application_input)),
        (
            "semantic_budget",
            record([
                ("tariff", text(AMBYTE_TARIFF_2)),
                ("units", Cbor::Integer(input.budget.into())),
            ]),
        ),
        (
            "read_aperture",
            Cbor::Array({
                let mut nodes = [ids.node, second_id()];
                nodes.sort_unstable();
                nodes.into_iter().map(aperture).collect()
            }),
        ),
    ]))
    .unwrap_or_else(|e| panic!("{e:?}"))
}

/// Admit, install, submit durably, `tick_once`, read the outcome.
fn two_drive(stored: &Pair, input: &TwoInput) -> Result<Reached, Stop> {
    let bytes = two_package();
    let mut echo = two_echo_host(stored, &memory_wal());
    let admitted = at(
        Step::EchoPackageAdmission,
        echo.host
            .admit_echo_operation_package(&two_admission_policy(&bytes), bytes),
    )?;
    let installed = at(
        Step::EchoInstallation,
        echo.host.install_admitted_echo_operation_package(admitted),
    )?;
    let grant = EchoBoundedReadGrantV1::new(
        vec![EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: echo.head.worldline_id,
        }],
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let grant_identity = grant.identity();
    at(
        Step::EchoAdmission,
        echo.host.install_bounded_read_admission_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                profile_digest(AUTHORITY_PROFILE),
                grant_identity,
                EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
            ),
            grant,
        ),
    )?;
    let invocation = two_invocation(&echo, &installed, input, grant_identity);
    let envelope = at(
        Step::EchoEnvelope,
        echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: echo.head },
            invocation.clone(),
        ),
    )?;
    let submission = at(
        Step::EchoSubmission,
        echo.host.app().submit_intent_with_runtime_wal_ack(envelope),
    )?
    .submission_id;
    at(Step::EchoTick, echo.host.tick_once())?;
    let Some(outcome) = echo
        .host
        .echo_operation_action_outcome_v1(&submission)
        .cloned()
    else {
        if let Some(kind) = echo
            .host
            .echo_operation_action_admission_obstruction_v1(&submission)
        {
            return Err(refused(Step::EchoAdmission)(&kind));
        }
        let intent = echo.host.app().observe_intent_outcome(&submission);
        return Err(Stop {
            at: Step::EchoOutcome,
            error: format!("no Action outcome; intent outcome {intent:?}"),
        });
    };
    Ok(Reached {
        echo,
        installed,
        grant_identity,
        submission,
        outcome,
        invocation,
    })
}

/// One case: oracle observation and tick, then Echo through `tick_once`;
/// observation, digest and charge equal, the charge exact.
fn two_case(
    stored: &Pair,
    input: &TwoInput,
    want: &dyn Fn(&Outcome) -> bool,
    reads: &[ReadDep],
    specified: u64,
    decision: &Decision,
) -> Part {
    let t = two_translation()?;
    let ctx = oracle_admit(&t)?;
    assert_eq!(ctx.static_bound(), U2, "U_oracle");
    let inv = two_oracle_invocation(&t, input);
    let obs = two_oracle_observe(&t, &ctx, stored, &inv);
    assert!(want(obs.outcome()), "oracle outcome {:?}", obs.outcome());
    assert!(
        obs.proposal().is_empty(),
        "a read-only operation proposes nothing"
    );
    assert_eq!(obs.reads(), reads, "oracle reads");
    assert_eq!(obs.charge(), specified, "C_oracle = C_specified");
    require_decision(
        two_oracle_tick(&t, &ctx, &inv, stored)?.decisions.get(&0),
        decision,
    )?;
    let reached = two_drive(stored, input)?;
    let echo = echo_observation(&reached)?;
    require_settled(&reached, decision, &echo)?;
    compare(
        &obs,
        &echo,
        specified,
        t.claimed_bound.target_ir.units,
        input.budget,
    );
    Ok(())
}

fn value(bytes: &[u8]) -> impl Fn(&Outcome) -> bool {
    let bytes = bytes.to_vec();
    move |outcome| matches!(outcome, Outcome::Value(OValue::Bytes(got)) if *got == bytes)
}

/// The dependencies of two successful reads: a set, so in address order.
fn both(a: &TypedAddress, b: &TypedAddress) -> Vec<ReadDep> {
    let mut addresses = [a.clone(), b.clone()];
    addresses.sort_by_key(|address| address.node.0);
    addresses.into_iter().map(ReadDep::Atom).collect()
}

/// One top-level failure at `site` (sites 1 to 6 are read, comparison, guard,
/// read, comparison, guard) with `code`.
fn site_failure(site: u32, code: FailureCode) -> impl Fn(&Outcome) -> bool {
    move |outcome| {
        matches!(outcome, Outcome::Failures(f)
            if f.len() == 1 && f[0].code == code && f[0].id.site.0 == site
                && f[0].id.path.is_empty() && f[0].id.iters.is_empty())
    }
}

pub fn two_both_succeed() -> Part {
    two_case(
        &pair(b"alpha", b"abc"),
        &TwoInput::new(b"alpha", b"abc"),
        &value(b"abc"),
        &both(&address(), &second_address()),
        C_BOTH,
        &Decision::Committed,
    )
}

pub fn two_both_empty() -> Part {
    two_case(
        &pair(b"", b""),
        &TwoInput::new(b"", b""),
        &value(b""),
        &both(&address(), &second_address()),
        C_BOTH_EMPTY,
        &Decision::Committed,
    )
}

pub fn two_second_missing() -> Part {
    let stored = Pair {
        first: Stored::Document(b"alpha".to_vec()),
        second: Stored::Absent,
    };
    two_case(
        &stored,
        &TwoInput::new(b"alpha", b"abc"),
        &site_failure(4, FailureCode::Missing),
        // The dependencies are a set ordered by kind, then address.
        &[
            ReadDep::Atom(address()),
            ReadDep::AtomAbsent(second_address()),
        ],
        C_SECOND_FAILS,
        &Decision::Failed,
    )
}

pub fn two_second_wrong_type() -> Part {
    let stored = Pair {
        first: Stored::Document(b"alpha".to_vec()),
        second: Stored::OtherAtom(b"abc".to_vec()),
    };
    two_case(
        &stored,
        &TwoInput::new(b"alpha", b"abc"),
        &site_failure(4, FailureCode::WrongType),
        &both(&address(), &second_address()),
        C_SECOND_FAILS,
        &Decision::Failed,
    )
}

pub fn two_first_guard_fails() -> Part {
    two_case(
        &pair(b"alpha", b"abc"),
        &TwoInput::new(b"bravo", b"abc"),
        &site_failure(3, FailureCode::Require),
        &[ReadDep::Atom(address())],
        C_FIRST_GUARD,
        &Decision::Failed,
    )
}

// The charge-`U` case (both atoms of `M` bytes, charge 2,097,168) is not run
// through `tick_once`: its guards compare 1 MiB expectations and application
// input is capped at 64 KiB (`MAX_APPLICATION_INPUT_BYTES`). The single-read
// W9 does not run it either; `U` is shown by the verifier, by installation,
// and by admission at `B = U` and refusal at `B = U - 1`, and the oracle's
// static bound 2,097,168 is asserted in `two_u_agreement`. `C_BOTH_AT_M` is
// the oracle's vector for it.
const _: () = assert!(C_BOTH_AT_M == U2);

/// Echo admits at `B = U` and commits.
pub fn two_admits_at_b_equal_u() -> Part {
    let reached = two_drive(&pair(b"alpha", b"abc"), &TwoInput::new(b"alpha", b"abc"))?;
    require_committed_read(&reached)
}

/// Echo obstructs the submission at `B = U - 1`, before evaluation.
pub fn two_refuses_at_b_below_u() -> Part {
    let mut input = TwoInput::new(b"alpha", b"abc");
    input.budget = U2 - 1;
    match two_drive(&pair(b"alpha", b"abc"), &input) {
        Err(stop) if stop.at == Step::EchoAdmission && stop.error == "SemanticBudgetExceeded" => {
            Ok(())
        }
        Err(stop) => Err(stop),
        Ok(reached) => Err(refused(Step::EchoOutcome)(&reached.outcome)),
    }
}

/// The package with both bound fields set to `units`, identities recomputed
/// by `package_with_bounds`'s construction over the two-read package.
fn two_package_with_bound(units: u64) -> Vec<u8> {
    let mut root = decode_canonical_cbor_v1(&two_package()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut program = embedded_mut(&mut root, "program");
    let core = embedded_mut(&mut program, "core_artifact");
    let mut target = embedded_mut(&mut program, "target_ir_artifact");
    let Cbor::Map(intents) = entry_mut(&mut target, "intents") else {
        panic!("intents")
    };
    for (_, intent) in intents.iter_mut() {
        *entry_mut(intent, "semanticBound") = bound_record(units);
    }
    let core_identity = digest_canonical_value_bytes_v1("edict.core.module/v1", &core)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let target_identity = digest_canonical_value_bytes_v1("edict.target-ir.artifact/v1", &target)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let encoded_target = encode_canonical_cbor_v1(&target).unwrap_or_else(|e| panic!("{e:?}"));
    *entry_mut(&mut program, "target_ir_artifact") = Cbor::Bytes(encoded_target);
    let encoded_program = encode_canonical_cbor_v1(&program).unwrap_or_else(|e| panic!("{e:?}"));
    *entry_mut(&mut root, "program") = Cbor::Bytes(encoded_program);
    let closure = entry_mut(&mut root, "semantic_closure");
    *entry_mut(closure, "target_ir_identity") = Cbor::Bytes(target_identity.to_vec());
    *entry_mut(closure, "core_identity") = Cbor::Bytes(core_identity.to_vec());
    *entry_mut(&mut root, "semantic_bound") = bound_record(units);
    encode_canonical_cbor_v1(&root).unwrap_or_else(|e| panic!("{e:?}"))
}

/// The lowerer carries `U`, the verifier recomputes and reports it and
/// refuses `U - 1`, and the oracle's `U` is the compiler's and the package's.
pub fn two_u_agreement() -> Part {
    let lowered: Cbor =
        decode_canonical_cbor_v1(&verifier_run::lower_package_in(&two_package(), TWO_MODULE))
            .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        field(&lowered, "semantic_bound"),
        Some(record([
            ("units", Cbor::Integer(U2.into())),
            ("tariff", text(AMBYTE_TARIFF_2)),
        ])),
        "U_lowerer (emitted by running the lowerer)"
    );
    assert_eq!(
        verifier_run::verify_package_in(two_package(), TWO_MODULE),
        verifier_run::Verdict::Accepted {
            recomputed: Some((AMBYTE_TARIFF_2.to_owned(), U2)),
        },
        "U_verifier: the verifier accepts the package and reports the bound it recomputed"
    );
    assert_eq!(
        verifier_run::verify_package_in(two_package_with_bound(U2 - 1), TWO_MODULE),
        verifier_run::Verdict::Refused {
            subject: Some("semanticBound".to_owned()),
            codes: vec!["echo.provider.semantic-bound-mismatch-embedded".to_owned()],
        },
        "the verifier refuses a package carrying U - 1"
    );
    let t = two_translation()?;
    assert_eq!(oracle_admit(&t)?.static_bound(), U2, "U_oracle");
    let report = t
        .bound_report(&Tariff::ambyte_v2())
        .unwrap_or_else(|e| panic!("{e:?}"));
    let tagged = CarriedBound {
        units: U2,
        tariff: AMBYTE_TARIFF_2.to_owned(),
    };
    assert_eq!(
        report.claimed.target_ir, tagged,
        "the oracle reads U_compiler"
    );
    assert_eq!(report.claimed.package, tagged, "the oracle reads U_lowerer");
    assert_eq!(report.computed, tagged, "U_oracle (computed)");
    assert!(report.differences.is_empty(), "{:?}", report.differences);
    let mut echo = two_echo_host(&pair(b"", b""), &memory_wal());
    let bytes = two_package();
    let admitted = at(
        Step::EchoPackageAdmission,
        echo.host
            .admit_echo_operation_package(&two_admission_policy(&bytes), bytes),
    )?;
    let installed = at(
        Step::EchoInstallation,
        echo.host.install_admitted_echo_operation_package(admitted),
    )?;
    match installed.program() {
        EchoOperationProgram::BoundedRead(program) => {
            assert_eq!(program.semantic_bound(), U2, "U_Echo (installed)");
            Ok(())
        }
        other => Err(refused(Step::EchoInstallation)(other)),
    }
}
