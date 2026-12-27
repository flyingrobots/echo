<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Generated Rule Authorship

Product and application rules are authored in contract languages. Hand-written
Rust rule registration is not a supported product authoring surface. The first
Edict provider-v1 compatibility closure now reaches provider-native scheduling,
receipts, and WAL recovery. Its semantic implementation remains host-bound.
Echo now also has the first generic, hook-free executable-operation runtime
slice. The standalone Hello Echo application emits its package through Ambyte;
no Jedit consumer emits one yet. Wesley packaging and the generated
bounded-read corridor remain incomplete and must not borrow evidence from
either mutation path.

## One current version and explicit migration

Each data structure, wire format, and implementation has exactly one supported
version in the main crates. A replacement updates the current definition and
its producers and consumers together. Main crates must not retain historical
definitions, decoders, execution paths, compatibility aliases or wrappers,
feature-gated old implementations, or runtime dispatch between old and new
versions. Distinct current concepts may have distinct types; historical
versions of the same concept may not coexist in the main crates.

Old versions may exist only in separate upgrade or migration tools. If future
persisted data needs conversion, those tools must explicitly convert and
validate it before the current runtime consumes it. This policy does not claim
that such tools already exist. Version labels on the one current format do
not authorize retaining another version in the runtime.

The user confirmed on 2026-10-19 that there are no existing saved histories to
preserve. This decision supersedes the V1-preservation and dual-version
installation/recovery direction in proposal #889, earlier compatibility
promises, and any historical decision that would require old and new versions
of the same structure to coexist in a main crate. The implementation sections
below describe the current consolidation. Any remaining parallel historical
implementations must be replaced while updating the compiler, runtime, tests,
and consumers together.

One owner-approved exception exists (flyingrobots/echo#985). Two Echo target
profiles are current at once: `echo.dpo@1`, which existing adapters and
lawpacks pin, and `echo.dpo@2`, which declares the runtime's effect intrinsics
for authored effect programs. Both namespaces name the same intrinsics through
one implementation of each; see
[The `echo.dpo@2` effect target profile](#the-echodpo2-effect-target-profile).
The exception covers exactly this second coordinate and authorizes no other
alias or retained version.

## Current Implementation

Wesley currently emits raw `RewriteRule` builders plus generated operation,
handler, observer, and footprint helpers. Its integration fixture enables
`native_rule_bootstrap` and calls `Engine::register_rule` directly. Wesley does
not yet package that output. It does not emit an `InstalledContractPackage` or
exercise package verification.

The Edict provider path authenticates exact authored semantic source and
generation settings, emits canonical provider artifacts, lowers the supported
mutation closure into `echo.span-ir/v1` Target IR, and checks that crossing
through a structurally separate verifier path. That separation is not, by
itself, an independently implemented verifier. The path publishes checked
lowerer and verifier components inside a digest-locked provider package with
exact provenance and non-authoritative review evidence. The lowerer also emits
a requested-only Rust helper that binds the exact Target IR, bundle
propositions, profiles, schemas, ABI versions,
footprint obligation, obstruction mapping, and semantic operation identity
through a pure descriptor preflight. The generated-artifact profile owns the
`le-binary-v1` value codec; the helper implements distinct typed `Id`, `Input`,
and `Output` encoders/decoders, rejects malformed or trailing bytes, and packs
the typed input into canonical EINT v1. The EINT `vars` payload remains opaque,
codec-owned bytes rather than a universal canonical-CBOR value.

That provider package and descriptor are compiler/publication artifacts. They
are not an Echo registry entry, installed package, submitted intent, execution
receipt, or observation. The descriptor exposes a borrowed, provider-generic
registry and can combine its generated matcher with one explicitly
identity-bound host implementation to produce an opaque, non-installing
provider package proposal. Proposal preflight fails closed across the complete
operation, Target IR, bundle, profile, schema, codec, obstruction, ABI, helper
API, and footprint claims. Matching callback claims are cross-binding evidence,
not proof that arbitrary callback code implements the claimed semantics.
The result is a non-installing provider package proposal.

`TrustedRuntimeHost` can now consume that proposal under an independently
constructed `ProviderContractAdmissionPolicyV1`. Exact agreement on the
host-owned occurrence claim and complete provider registry yields an opaque
`AdmittedProviderContractPackageV1`; semantic and release mismatches remain
distinct typed failures. This is claim admission, not package-byte admission:
the crossing performs no package loading or rehashing. It also performs no
installation, registry mutation, callback invocation, scheduling, receipt, or
observation. Echo's existing `InstalledContractPackage` verification and
`Engine::register_contract_package` remain the Wesley compatibility path.
`echo-wesley-gen` now consumes the admitted token with an independently produced
`DigestAdmittedProviderPackageV1`; exact provider-coordinate and strict
lowercase SHA-256 package-root agreement yields an opaque
`DigestCorroboratedProviderContractPackageV1`. This corroborates occurrence
only, not registry semantics or callback behavior. A proof-owning
`echo-wesley-gen` adapter now consumes that token through `warp-core`'s sealed
runtime-owner installer port. `TrustedRuntimeHost` creates a distinct owned
provider record and atomically updates provider package, root, operation, and
shared scheduler-rule indexes. Before those updates, Echo subjects the package
reference, operation coordinate, and Target IR evidence fields to the same pure
structural validation used by WAL recovery. It invokes no callback and invents
no Wesley/GraphQL metadata or legacy installed-contract evidence.
Generated code cannot install itself. The application handle exposes no
installation surface.

An installed provider mutation can now enter Echo through
`TrustedRuntimeHost::admit_provider_contract_submission_v1(...)` after ordinary
witnessed submission. The outer intent kind must be exactly canonical EINT v1,
and the encoded operation id must resolve to the installed provider mutation
before staging. Echo uses the existing scheduler and retains a distinct
`ProviderV1` invocation-evidence proposition binding the installed package id,
exact package reference, operation, Target IR, and scheduler rule. A provider
outcome is applied only when the exact bound provider rule appears in the tick
receipt; a system acknowledgement cannot satisfy that proposition. Provider
evidence survives the tagged WAL and fresh-host recovery after the same package
is reinstalled as host configuration, without fabricating legacy contract
coordinates or rerunning work.

`native_rule_bootstrap` is a Cargo feature gate and repository policy boundary.
Default builds omit raw rule constructors and public registration methods, but
a Rust dependency consumer can explicitly enable the feature.

It is not an access-control or security seal. Echo product and adapter code must
not use it as an application authoring escape hatch.

### Provider semantic type declarations

The current `echo.edict-provider-semantics/v1` type model supports bounded
Core string aliases, bounded Core byte aliases, and records with name-keyed
references to declared types. A byte alias uses `shape.kind: coreBytesAlias`
with explicit unsigned `minBytes` and `maxBytes`. Source admission requires
`minBytes <= maxBytes`; an inverted interval yields `InvalidByteBounds` before
artifact generation. Missing, mistyped or extra shape fields refuse.

Byte aliases are bounded leaves for record-graph validation. A record that
also references itself still refuses as `UnboundedTypeGraph`; an Echo-owned
alias cannot claim an Ambyte Core `Bytes` coordinate. Lawpack exports retain
exact source alias identities and emit canonical definitions: equal bounds
use `Bytes<exact=N>`, a zero lower bound uses `Bytes<max=N>`, and other intervals
use `Bytes<min=N,max=M>`. The empty exact-zero interval is valid.

These declarations provide catalog and lawpack type metadata. Byte-valued
Rust helper codecs and graph-effect lowering require their own implementation
and verification. Catalog-to-export nominal agreement remains a separate
required check.

The authored-effect configuration carries the selected target's canonical
catalog bytes in the required `intrinsicCatalog` field, bounded to 16 MiB.
The native lowerer rejects absent, empty, oversized, malformed, or digest-mismatched
catalogs before body lowering. Each catalog uses the selected profile's
catalog API and owner-framed catalog reference: `echo.dpo.intrinsics/v1`
(`edict.target-profile.intrinsics/v1`) under `echo.dpo@1` and
`echo.dpo.intrinsics/v3` (`edict.target-profile.intrinsics/v3`) under
`echo.dpo@2`.
This transport check does not validate individual native signatures, authorize
execution, or replace the effect-program judgment that follows it. Existing exact
profile admission and catalog-to-export nominal checks remain required.

The pure `effect_publication::encode_effect_publication` API constructs the
current operation-package/program wire shapes for untrusted effect proposals.
It preserves the embedded compiler bundle, derives artifact identities and
uses the current read/write/step budget fields. Native synthetic controls
round-trip through the current runtime decoder. The public lowerer component
calls this factory, after its own effect-program judgment, for an
`edict-effect-program/v1` configuration; graph-law semantics, authority
admission and execution remain separate obligations.

The provider's `echo-operation-package` owning root also admits this current
effect envelope. Anchored and effect envelopes share the current package field
group. Effects use a six-field semantic closure without an outer lawpack;
the compiled bundle retains the actual lawpack. Anchored envelopes retain their
projection and outer lawpack requirements. The program byte string is opaque to
metadata admission. A schema-admitted package with a malformed program still
refuses runtime preparation; metadata admission is not semantic verification.

## Execution Corridors

### Bounded compiler-package computation

`edict_pure::evaluate` interprets exact compiler-produced packages under an
independently selected trusted-host pin and bounded input, work, storage and
output limits. This is ordinary computation, not package admission, graph
mutation, an Action, a Tick, a receipt or recovery evidence.

The native interpreter prepares exhaustive closed-variant `match` expressions
in source helpers. It checks every case exactly once, requires payload binders
to have the declared payload type, and confines each binder to its own arm.
Evaluation runs the scrutinee once and only the selected body. Dispatch charges
each inspected arm; a payload-binding arm copies the outer lexical frame through
the ordinary meter and moves the selected payload into it. Synthetic witnesses
in `edict_pure::variant_tests` cover arm selection, malformed coverage, binder
scope, populated-frame costs and exact work/storage refusal.

Native lowerer and verifier source-function judgments independently check
coverage, payload identity, all-arm call authority and maximum path costs,
including lexical frame copies. A direct match is one in the checked expression
itself, rather than only in a called helper. Direct matches in intent bindings
or results trigger these judgments even without a function table. Unlike
source-helper preparation, the runtime parser for intent expressions does not
repeat typed coverage or binder-scope inference. It rejects duplicate case tags
and empty arm lists. Evaluation validates each binding and the result against
its declared type, and refuses if the selected case has no arm. Provider
verification remains required for the static rules.

The bounded-read relation and audit independently check direct matches. Both
preserve outer declarations on success and refusal, and carry proof-work
counters across arms rather than resetting them for each binder. A variant
helper result or local can supply the scrutinee; direct constructor expressions
and raw-byte constants remain outside the bounded-read relation profile. Author
those values in source helpers when using this profile. See the
[closed-variant architecture](../architecture/application-contract-hosting.md#closed-variants-in-provider-judgments-and-the-runtime)
for binder identity, payload omission and accounting rules.

The public source-function publication witness accepts `--match-provider-before`
to check pure constructor acceptance and pure/read match refusal with the
constructor-capable provider, then compile empty and payload matches with the
current provider. The previous-provider read refusal has no paired read
acceptance control and does not isolate match as the sole cause of refusal. The runtime
example consumes the exact emitted packages and reports: each pure alternative
passes twelve byte-output cases, and bounded reads retain their output and
resource-refusal checks. Repeated compiler builds retain identical package and
report bytes. The current publication regenerated from checked components equals
the committed package in all 25 files. Earlier candidate comparisons remain
recorded producer snapshots; see the [publication comparison](../architecture/application-contract-hosting.md#closed-variants-in-provider-judgments-and-the-runtime)
for the generation command and manifest boundary.

The interpreter supports `core.integer.add<U32/U64>`. It validates both operands
against the declared unsigned width and checks the sum before copying the
result through the ordinary resource meter. Overflow and invalid operands
refuse rather than wrap. The literal-boundary witness needs eight work units
and three 64-byte value cells; one fewer work unit or storage byte refuses.
The public compiler fixture and arithmetic meter test in
`edict_unsigned_addition_tests` and `edict_pure::evaluate` cover these boundaries.

Native lowerer and verifier source-function judgments independently require
exact same-width operands and a dominating no-overflow proof. Checked conjunctive
prefixes can bound later terms; facts cannot escape negation or flow backward.
Bounded-read relations reuse this established proof and require exactly
matching declared and operand widths. New addition calls require this judgment
even when the legacy Core function table is absent. Both implementations bound proof traversal and comparisons
using their existing work ceilings. Rebound native tests exercise these checks;
they do not establish public compiler acceptance.

An unsigned let binding carries its proven upper bound to later bindings and
the result of the same intent or helper body, in the lowerer, the verifier and
the native helper checker alike. Local identities are unique and immutable, so
the carried bound names exactly that value. Bounds do not cross helper results
or record fields. `core.bytes.count<OperandType>` contributes its operand's
structural byte maximum, which each of the three resolves through the module's
type table, so a named byte type such as `jedit.text@1.FactBytes` gives the same
bound as its literal `Bytes<...>` form. `count(text, b"\n") + 1` is therefore
proven for any operand below the width maximum, directly or through a binding.

Partial `core.bytes.slice` and `core.integer.subtract` calls accept runtime
operands under Ambyte's proven-range rules. A slice needs `start <= end` and
`end <= len(bytes)` over that same operand: its actual length, not its declared
maximum. A subtraction needs `right <= left`. Each order holds for equal terms, a
zero right side, ordered constants, an input constraint, an earlier conjunct
of the same `all`, or the predicate of an enclosing `if` inside its `then` arm.
The `else` arm, negations, disjunctions, later conjuncts and helper callers
prove nothing. Literal slice offsets within the operand's
guaranteed minimum length still need no fact. The lowerer, the verifier and the
native helper checker each implement this independently, comparing terms by
canonical encoding within their work ceilings. Every slice is typed
`Bytes<max=N>` with the operand's maximum and no minimum, as Ambyte types it. A
Core without a function table that contains either call is judged in full,
including its declared budget, as addition already was. Runtime evaluation of
`all` stops at the first false conjunct, so a guarded slice never runs out of
range: `at <= len(text) && isUtf8(slice(text, 0, at))` is false for an
out-of-range `at` and takes the authored path, while a program without the guard
is refused before installation.

Runtime helper validation also proves addition within its fresh frame using
literal, count and nested-sum bounds, carried `let` ceilings, and a dominating
fact from its own conjunct prefixes or enclosing `then` arms that compares the
term with a constant: `term <= c`, `term < c` (as `c - 1`, saturating at 0),
`term == c`, or the reversed forms `c >= term`, `c > term` and `c == term`, as
native Target reads them (#1010). Other terms
retain their full unsigned width, so zero identity is total and an unbounded
parameter plus one refuses. Caller constraints and caller branches do not cross
into a helper frame; a helper's own preconditions do (see function
preconditions below).

### Branch facts

As in Ambyte's totality rule, the predicate of an `if` expression is a fact
inside its `then` arm, in the lowerer, the verifier and warp-core alike. So
`if index <= 2 then index + 1 else index`,
`if start <= end then end - start else 0`, and
`if start <= end && end <= len(bytes) then slice(bytes, start, end) else b""`
are each accepted. Nested `then` arms accumulate their predicates, and a branch
fact joins the input constraints and conjunct prefixes in force at that point.
The `else` arm gains nothing, and the predicate is not a fact for itself or
outside its `if`. A branch fact is read with the same operators as every other
fact, so `if index < 3 then index + 1 else index` is accepted like the `<= 2`
form (#1010).

Each judgment reads the branch facts only when an addition, subtraction or
slice is refused without them, so a program that needs no branch fact is
judged at exactly its earlier cost and depth. The shared corpus
`crates/echo-edict-provider-lowerer/tests/fixtures/branch_fact_corpus.rs`
holds the cases all three judgments must decide alike.

### Function preconditions

A source function may carry Core `preconditions`, the `where` predicates of
Ambyte's function preconditions (Ambyte `1196396b`, sections "Function
Preconditions" and "Core Source Function Shape" of
`docs/SPEC_edict-language-v1.md`). warp-core, the lowerer and the verifier
each judge them without trusting the compiler:

- **Admission.** The list is present only when nonempty. The function's
  parameters are `arg.N` / `$argN` in order. A precondition uses only `true`,
  `false`, `not`, `all`, `any` and comparisons, also inside a conditional
  expression in an operand, and contains no `fold`, no `match` and no call to a
  function of the same module. A function holds at most 16 conjuncts, counted
  through nested `all`, and 256 Core nodes. Each precondition is typed by the
  judgment's ordinary predicate rule over the parameters alone, assuming the
  preconditions before it, so ordered comparisons stay between unsigned
  integers, as `echo.span-ir/v3` requires. Echo admits no `true` or `false`
  predicate anywhere, so it refuses those preconditions too.
- **Body.** The helper body is judged with its preconditions as facts, so
  `fn span(start: U64, end: U64) -> U64 where start <= end { return end - start; }`
  is accepted.
- **Calls.** Every call to a precondition-bearing function, anywhere in the
  module, must prove each precondition with `args[N]` read for `params[N]`,
  substituted simultaneously. The facts at a call are those of Ambyte's
  Core-position table: none in an intent's `basis` or in an input constraint
  (beyond its own conjunct prefixes); every input constraint in the intent
  body; a helper's own preconditions in its body; an `if` predicate in its
  `then` arm and its negation in its `else` arm; earlier items of an `all`;
  and the negations of earlier items of an `any`. Statement-level branches add
  nothing. An order `a <= b` is proven as subtraction proves an order (equal
  terms, a `0u32`/`0u64` left side, ordered `U32`/`U64` literals, or a fact
  `a <= b`, `a < b`, `b >= a`, `b > a`, `a == b` or `b == a`, also as a conjunct
  at any depth); any other precondition needs the same predicate or its
  mirrored comparison among the facts, and a negated fact proves only the
  identical negation. No obligation is built, so none is refused for its
  depth. A precondition-bearing function cannot be a fold step.

These three checks are why a helper may assume its preconditions: every call
re-proves them, independently in all three judgments. The call-site walk runs
only when some function declares preconditions, and it is bounded by its own
work ceiling of 2^22 units. Preconditions are never evaluated and add no cost.
The shared corpus
`crates/echo-edict-provider-lowerer/tests/fixtures/function_precondition_corpus.rs`
translates every Core-level case of Ambyte's `function_preconditions.rs` and
`function_precondition_forgery.rs`, with Target's verdict, and all three
judgments must reach each verdict.

Every authored effect program is judged by warp-core when its package is
prepared. Besides the helper bounds above, the
judgment may assume these facts:

- **Input constraints**, for every node of the body. Each constraint is itself
  checked with no facts. So the constraint `at <= len(text)` lets the body use
  `slice(text, 0, at)` and `len(text) - at`, and `at < len(text)` proves the
  byte lookup `text[at]`. Byte and list lookups read these facts as they read
  earlier conjuncts.
- **Earlier conjuncts of one `all`**, for the slices, subtractions and
  additions inside its later conjuncts.
- **The predicate of an enclosing `if`**, for the slices, subtractions and
  additions inside its `then` arm, as described under branch facts above.
- **Carried `let` ceilings.** An unsigned `let` proven below its width carries
  that ceiling, from counts, literals, sums or a constraint such as
  `at <= 10`. A ceiling narrows later additions only.

A slice or subtraction needs an order fact over the same term, compared by
canonical encoding. So `let at2 = at` followed by `slice(text, 0, at2)` is
refused even under `at <= len(text)`; use the constrained term itself. An
addition's constant bound is read from `term <= c`, `term < c` (as `c - 1`),
`term == c` and the reversed forms `c >= term`, `c > term`, `c == term`, so
`at < 11`, `11 > at` and `at <= 10` all bound `at` by 10 (#1010). A guard over a different term proves
nothing. Ambyte's totality rule (`crates/amblicit-syntax/src/target_ir/totality.rs`
in `ambyte-lang/ambyte`) uses no other facts here: a `require` stops
evaluation when it fails, so its predicate does hold at later nodes, but the
rule does not assume it, and Echo follows the rule. State such a bound as an
input constraint, inside the same `all`, or as the predicate of an `if` whose
`then` arm uses it. For constant bounds all three Echo judgments read the
strict and reversed comparison forms as Ambyte does (#1010). A program that needs a fact the
judgment lacks is refused when its package is prepared.

warp-core judges each node first without these facts or carried ceilings, at
the cost the judgment had before facts existed. Only when that refuses does
it carry the ceilings and judge the node again with the input constraints;
comparing facts encodes their terms, which is charged to the proof budget. A
constraint no node needs therefore costs only its own size. An addition is
likewise first judged without the facts of its enclosing conjunct prefixes, so
an unneeded earlier conjunct changes neither its proof-budget cost nor its
depth. The predicates of enclosing `then` arms are read last: only after every
earlier run of the node refuses, including the input-constraint run when there
is one, does a last run read them, so a node that needs a constraint but no branch fact costs what
it did before.

On the bounded-read route the provider lowerer
(`crates/echo-edict-provider-lowerer/src/executable_operation/source_functions.rs`)
and verifier
(`crates/echo-edict-pure/src/core_cost.rs`, the shared judgment it calls
since flyingrobots/echo#1331)
judge the same bodies independently with input-constraint facts and `let`
ceilings, and the three judgments must agree. They differ in one way today:
the providers let a constraint use the constraints before it, where Ambyte and
Echo check each alone, so a package whose later constraint needs an earlier
one passes the providers and is refused here (#960). On the graph-effects route
the providers judge each constraint alone, as the runtime does.

The provider lowerer and verifier each judge an authored effect program
themselves, sharing no code with the runtime. Each establishes the program's
binding to its own Core, Target IR and exports; the pinned lawpack, adapter,
target profile and intrinsic catalog that authorize each effect; each
effect's runtime ABI, write class and failure contract through the
intrinsic-scoped failure table, with an effect's result exactly the ABI's
type rather than a nominal wrapper; one declared obstruction per failure arm
with a matching authority class, the arm's keys exactly `binder` and `value`
plus, when the arm builds an obstruction payload, a nonempty `payload` record
whose fields are typed with the arm binder available and whose costliest
build and encoding is charged (flyingrobots/echo#1312); node-for-node Core and Target IR
correspondence; a 32-byte evaluation basis; type tables that name unsigned
widths directly, as Core has no `Int` kind, and nominal entries with exactly
their kind, contract and representation; and the body's types, proven
ranges and declared Core budget under its own static cost model. As in the
runtime, each input constraint is judged with no facts, and only then do all
of them dominate the body, so one constraint never proves another. The budget
judgment charges each emitted mutation the row the runtime reserves for it,
charges each read the records it keeps and its retained payload, bounds every
failure payload by the output ceiling, and allows at most 1,024 mutations.
The lowerer runs this judgment before it serializes an effect publication.
The verifier runs it, checks the package and program envelopes the runtime
admits, including every fixed profile and schema identity, and binds the
Core, canonical meaning, Target IR, exports, operation, output type and
footprint contract the package claims to the program it carries, before
installation. The verifier requires the source identity and the authority
profile to be 32-byte hashes but does not bind them, and it requires the graph schema and footprint law only
to be canonical values; the runtime admits their contents.

The two providers' copies of the program-level checks are near-identical, so
they are independent of the runtime, not of each other. All three judges reach
the same verdict on a retained corpus of accepted programs, forgeries and
accepted siblings that differ from a forgery by the edit it targets, which
warp-core generates and pins. For each corpus entry the runtime refuses only
when it runs, the runtime test executes it and observes the exact refusal,
beside an accepted control for every entry except the captured read's own
1 MiB step budget, which equals the frame's fixed step ceiling, so the two
refuse together.

The providers' budget judgment is a static model over declared types, not a
bound on the runtime's meter. The runtime meters every evaluation and refuses
whatever exceeds its budget. The model charges a read at its declared
maximum on a root-warp node. Graph state the providers cannot see can cost
more: an atom larger than its declared maximum is charged in full before it
is refused, a read below the root warp or through a portal costs more, and a
frame's fixed ceilings can bind first. Package-level limits and ceilings,
including the package size, and the runtime parser's work budget are also
enforced by the runtime, not judged by the providers.

The retained public compiler fixtures cover a legacy-producer execution control
and the current pinned publication containing an authored arithmetic helper.
The accepted public verifier report binds the unmodified package bytes; repeated
public compilation preserves both package and report identity.
Checked provider components are promoted from two byte-identical designated
builds, and the package manifest binds their exact digests. Component presence,
runtime support and native judgments alone do not authorize a package or grant
application mutation authority.

### Provider-v1 compatibility corridor

The currently implemented Ambyte mutation corridor is:

```text
Ambyte source
-> reviewed mutation Target IR
-> generated Rust mutation handler, codecs, footprint, registry, and package metadata
-> opaque provider package proposal with explicit host binding
-> Echo-owned exact proposal-claim admission
-> exact package corroboration
-> provider-native installation
-> existing atomic engine rule and operation indexes
-> exact EINT-kind and installed-operation admission
-> scheduler-owned execution
-> receipt / WAL evidence carrying package, operation, Target IR, and rule identity
```

This is provider-v1 callback-shaped compatibility infrastructure, not the
required authoring path for newly authored executable operations. Ambyte already
emits a digest-locked provider publication package, codec-bound mutation client,
borrowed registry, and fail-closed package proposal. Echo admits the exact
proposal claim under a separate trusted-host policy; `echo-wesley-gen`
corroborates that token with separately admitted exact package bytes and
consumes the proof into a provider-native installed record with atomic
Echo-owned indexes. Echo admits and dispatches that installed mutation through
the shared scheduler with provider-specific receipt and WAL evidence. Those
identities prove exact wiring, not that the ambient callback implements the
authored meaning.

Wesley's direct rule/bootstrap and bounded-read work remains a separate
compatibility corridor. Wesley still needs a package emitter and its own
installed generated-pack witness. The Ambyte mutation proposal intentionally
rejects `Query`; that refusal does not turn a read into a mutation or eliminate
the observer/optic crossing.

### Executable-operation corridor

[ADR 0023](../adr/0023-admitted-executable-operation-packages.md) governs the
operation-oriented corridor required for newly authored application mutations.
The currently implemented generic runtime slice is:

```text
exact canonical ExecutableOperationPackage bytes
-> Echo-owned package admission under a separate policy
-> installed data-only EchoOperationProgram
-> installed compiler-owned application-result projection
-> exact basis-bearing projected invocation with canonical application input
-> canonical Action submission retained before acknowledgement
-> Echo-owned invocation admission under authority and delegated budget
-> ordinary head-inbox staging and scheduler selection at one exact basis
-> bounded private evaluation with recorded actual footprint during Tick construction
-> exact typed application-result bytes and domain-separated identity
-> deterministic composition of independent Actions into one Tick consequence
-> typed committed, obstructed, or footprint-conflict outcome for every Action
-> decided Tick WAL retention before publication and callback-free result recovery
```

The first two programs are an anchored typed-node alpha-attachment
compare-and-set and a separate create-if-absent profile. Compare-and-set keeps
its original update-only bytes and identities. Creation has distinct
invocation, schema, footprint, application-basis, result, recovery, and target
profiles; it creates exactly one node and its alpha attachment only when both
locations are absent. These are generic vertical witnesses, not Jedit
`ReplaceRange`, a Graft multi-record mutation, a rope intrinsic, or a
general-purpose virtual machine. The package binds Ambyte source, canonical
meaning, Core, Target IR, application-schema, and lawpack identities as opaque
substitution evidence. The checked provider lowerer obtains those identities
from a real Ambyte compiler crossing, and its structurally separate verifier
reconstructs the semantic relation. Target IR carries target obstruction
coordinates; source-lawpack failure names reach Echo only through the
independently checked adapter mapping.

The first external compiler-to-runtime singleton witness is:

```text
standalone application-owned Ambyte source
-> exact Core, lawpack, exports, target adapter, target configuration, and Target IR
-> compiler-produced ExecutableOperationPackage
-> structurally separate accepted verification report
-> exact result-projection binding and generic typed-input binding
-> projected invocation retaining exact canonical application input
-> accepted-submission WAL commit before acknowledgement
-> fresh-host recovery of the exact installed package and pending Action
-> scheduler-owned private evaluation of the recovered Action and one singleton Tick
-> exact compiler-declared result bytes in the committed outcome and Receipt
-> decided-Tick WAL commit before publication
-> second fresh-host package, Action, Tick, state, result, outcome, and Receipt recovery
-> typed duplicate-create obstruction with no hidden mutation or application result
-> refusal to recover against a mutated initial state
```

#### Action validity across ticks

**Decision 2026-10-14 ([#837](https://github.com/flyingrobots/echo/issues/837)),
superseding in part [ADR 0023](../adr/0023-admitted-executable-operation-packages.md)'s
exact-basis requirements and [ADR 0025](../adr/0025-scheduler-owned-executable-operation-actions.md)'s
shared parent basis, for Actions that meet its conditions.**

What is implemented today is a conservative subset:

- **Programs.** Compare-and-set and create-if-absent Actions, with the target
  and any observed nodes in the worldline's root warp, and any observation
  captured no later than the origin.
- **Corroborated origin.** The origin must be a coordinate retained in history,
  and no tick between origin and parent may have written the node or alpha slot
  of the target or of an observed node. A claim that holds at the parent then
  held at the origin too. Because of this, a value that changed and was restored
  is not yet accepted: it falls back to the whole-frontier rule.
- **Within one tick.** Overlapping Actions are still rejected as footprint
  conflicts rather than validated against earlier accepted writes, so no Action
  commits on a state an earlier write in its tick changed.
- **Evidence.** The receipt keeps the origin basis and records the parent in its
  Tick fields, and recovery recomputes the rule from retained history. A failed
  dependency is reported as `BasisChanged`.

The interval write set includes both each retained replay patch's declared
`out_slots` and every record slot written by its operations. This includes
runtime-ingress materialization, whose writes occur outside rule footprints.
Node and edge deletion include their removed attachment slots; portal creation
includes its portal attachment and child root. A missing replay patch or a
warp-instance upsert or deletion makes the interval write set unknown, so the
scoped exception is unavailable and the whole-frontier rule applies. This
corroboration change does not change patch encodings, digests, or roots.

Every other Action follows the whole-frontier rule below.

Today an Action carries its whole `EchoOperationEvaluationBasisV1`: writer head
(worldline and head identities), worldline tick, optional commit global tick,
state root, commit id and application basis. It commits only if that basis equals the
current one, so any commit between evaluation and decision obstructs it with
`BasisChanged`, even when it touched nothing the Action depends on.

Under the decided rule, an Action keeps its **origin basis** (what it was
evaluated against) and may commit onto a different **commit parent** only when
all of the following hold:

- **Complete, evaluator-established dependencies.** The dependency set is what
  the evaluator recorded as the Action's actual reads, preconditions and
  single-key absence checks, enforced against its declared footprint. An author
  cannot earn scoped validity by omitting a read. A path that cannot record and
  enforce its reads, including any topology or collection query, keeps the
  whole-frontier rule.
- **Supported dependency kinds only.** Payload (value) dependencies and
  single-key absence are supported. Revision-sensitive and identity-sensitive
  (incarnation) dependencies are refused at admission until sound tracking
  exists; they are never downgraded to value comparison.
- **Validation at a deterministic position.** Actions in a tick are validated
  in canonical order against the commit parent plus the writes of every earlier
  accepted Action. An Action's own expected values never change.
- **Bound evidence, recomputed on recovery.** The receipt binds the Action
  identity, origin basis, commit parent, validation position, each dependency
  descriptor and comparison mode, and a digest of the compared values. Recovery
  recomputes the validation at that position and refuses a history whose
  result differs; it never trusts the evidence field alone. An Action rejected
  as a footprint conflict under the within-one-tick rule above is not
  validated, so recovery recomputes its conflict instead.

An Action is never re-stamped as if evaluated against its commit parent. A
dependency failure names the dependency that changed. The per-tick limit of 64
Actions per head is unchanged. Actions beyond it remain pending for later ticks
and are not obstructed merely because of the limit; each is then validated as
above, and still obstructs if an earlier tick changed one of its dependencies.

`xtask run-edict-operation` owns that local host witness.
`xtask/tests/run_edict_operation.rs` exercises exact external compiler bytes,
malformed and mismatched artifact refusal, input and WAL bounds, and a bounded
fixed-seed stress set. The runner validates the manifest-to-adapter-to-target
configuration chain before Echo independently admits the package. Target
configuration names the key and replacement input fields, node-id derivation,
Action-lane WARP source, authority profile, type profiles, and budget. The
accepted report's Target IR identity must equal the package semantic closure's
Target IR identity, and its result-projection reference must equal the
compiler-owned projection bound into the package. Target configuration is
selected from the adapter implementation whose target intrinsic matches the
package-supported program; an unrelated effect cannot substitute a
configuration with compatible profile and budget values. State validation
checks both the declared node type and the attachment type. The retained report
binds its reading to the input basis and node key, derived worldline and node,
accepted submission, committed Tick, and typed Receipt identities. The
runtime-owned basis selector, configured fields, package meaning, and
verification report all influence the canonical invocation; no application
matcher, executor, footprint callback, or handwritten package participates.

The generic report retains the projection identity, compiler-declared output
type coordinate, exact canonical result bytes, and domain-separated result
identity. The committed Receipt, recovered Action outcome, and recovered WAL
outcome must agree on all four propositions. Corrupting or coherently rebinding
the projection artifact fails independent Echo admission; substituting retained
result bytes fails recovery validation. The machine report exposes the applied
result plus independently comparable fresh-host and WAL-recovered result
records, and fails closed unless all three generic records are exactly equal.
The runner never decodes application-specific fields in production.

The duplicate witness reports the graph-only application-state root and typed
target-value digest immediately before and after the obstructed Action. The
state root commits the entire reachable graph, including attachment values,
while excluding WAL frames, Tick history, Receipts, and commit metadata. The
target digest separately binds the declared attachment type and exact value
bytes. Echo refuses to emit a passing report if either before/after pair
differs.

This is singleton scheduler integration, not a claim that the external
application can compose multiple Actions into one Tick. The kernel's synthetic
multi-Action tests remain separate generic runtime evidence. Product-facing
invocation packaging and the standalone application's own run command remain
downstream integration work.

The operation package owns the public contract and runtime-recognized
invocability. The subordinate program supplies executable meaning only. Echo
cannot install or invoke a naked program digest, and a generated artifact does
not confer caller authority. Provider v1 remains stable while existing
consumers migrate; it is not silently reinterpreted as this new category.
The program bytes bind their interpreter and intrinsic profiles directly.
Direct compatibility commits retain their singleton evidence, while
scheduler-owned Action Ticks use the admitted installed-operation identity for
each receipt-entry rule identity and bind every applied preparation into one
canonical composite consequence. Two packages that reuse identical program
bytes therefore do not collapse into one causal operation identity.
The current slice composes multiple independent, same-basis executable Actions
inside one scheduler-owned Tick. It does not claim cross-category scheduler
composition, Graft-style multi-record mutation, or independent implementation
evidence. Its canonical decoding, identity recomputation, budget and footprint
checks, exact-basis comparison, deterministic repeatability, and WAL recovery
are deterministic self-validation.
For descended targets, the retained footprint and patch inputs include every
portal attachment in the validated root-to-target reachability chain.

Scheduler-owned Action execution reuses `TrustedRuntimeHost`, whose module is
exposed only under the joint `native_rule_bootstrap` and `trusted_runtime`
feature gate. That compile-time coupling does not place a callback in the
operation program, but the scheduler, WAL and commit shell still cannot serve
as a product cutover boundary without the internal feature.

#### Running an authored effect package on generic Echo

`EffectPackageHost` (#1017) is the public route for running an authored effect
package. It needs `trusted_runtime` only. A consumer builds a
`WorldlineRuntime` and an `Engine`, constructs the host, and then:

1. admits the exact package bytes under an exact
   `EchoOperationAdmissionPolicy` (`admit_echo_operation_package`);
2. installs the admitted meaning (`install_admitted_echo_operation_package`);
3. resolves the writer head's exact parent
   (`echo_operation_evaluation_basis_v1`);
4. admits one canonical invocation under an exact
   `EchoOperationInvocationAdmissionPolicy`
   (`admit_echo_operation_invocation`);
5. evaluates it in a recording frame (`effect_evaluation_frame_v1`) and
   derives the proposed patch without applying it
   (`derive_echo_operation_effects`).

Both hosts delegate these steps to one internal route, so admission, basis,
frame and derivation law are identical; only installation differs, because
`TrustedRuntimeHost` also retains it in its runtime WAL and requeues pending
Actions. The public host has
no scheduler, WAL, commit or native rule authoring, and its evaluation
authority is private to each host value, so derivation refuses work evaluated
by another host. `tests/public-effect-host-consumer/` is the downstream
witness: a package outside the workspace that depends on warp-core with
`trusted_runtime` only and runs Echo's retained public `link` package. Through
`TrustedRuntimeHost` it also commits the compiler-built `link` package
(`edict-effect-link-keys`) in a real `tick_once`, reads its `Applied` receipt
entry, and recovers it from a filesystem WAL in a fresh host (echo#1315). It sits
outside the workspace because warp-core's own test targets inherit
`native_rule_bootstrap` from the `echo-dry-tests` dev-dependency. Echo's
`public_*` effect witnesses run through the same host in the
`public_effect_host_tests` target.

#### Application operation semantics authored in Ambyte source

**Decision 2026-10-15, accepted, effective when
[flyingrobots/echo#889](https://github.com/flyingrobots/echo/pull/889) merges to
`main`; until that merge it is a proposal and ADR 0023 governs unchanged. Tracks
[flyingrobots/jim-editor#296](https://github.com/flyingrobots/jim-editor/issues/296).
Supersedes in part [ADR 0023](../adr/0023-admitted-executable-operation-packages.md):
every requirement that assumes the rope law is an imported declarative
resource or lawpack, wherever it appears in ADR 0023 (the rope-law closure,
the package binding direction and obligations, the evidence grades,
Jurisdiction, and Consequences), each marked where it appears and enumerated
in the "Jedit rope-law closure" banner, and its selection under "Alternatives
for Expressing the Rope Law". For bridge Actions,
[Authored Operation Effects](../architecture/authored-operation-effects.md)
also supersedes ADR 0023's prepared-evaluation outcome, as marked there. Every
other provision of ADR 0023 continues to govern, and its original reasoning is
kept. The maintainer decision of 2026-10-17 accepts this authorship decision
and the core architecture of that design on merge, authorizes a bounded
first implementation, and keeps the design's detailed specification
provisional until executable evidence demonstrates it; see
[What merging accepts](../architecture/authored-operation-effects.md#what-merging-accepts).**

Jedit's persistent-rope `ReplaceRange` law is authored in Jedit-owned Ambyte
source and compiled by Ambyte. It is not imported as a declarative executable
resource through a Jedit lawpack, and it is not delegated to a native or
nominally generic sequence-splice capability.

What does not change:

- Echo still learns no editor, text, or rope vocabulary.
- The prohibited forms listed under ADR 0023's rope-law closure remain
  prohibited: Rust function pointers, callback coordinates, host trait
  implementations, Jedit-supplied `MutationPlan`s, a native `replace-range`
  intrinsic, and assertions that ambient code implements an operation.
- Jedit must still publish one versioned canonical text-schema declaration
  that binds the fact, edge, and attachment propositions, codecs, identity law,
  and migration posture, and the package must bind it.
- The evidence-grade table and the handwritten planner's role as test-only
  differential evidence are unchanged.

Evidence for the change, which ADR 0023 did not have on 2026-07-18:

- The declarative resource route was never implemented. No crate in this
  repository decodes or evaluates such a resource, so the route that was chosen
  for speed has not delivered a witness.
- Ambyte source has since grown on its main branch: proven unsigned subtraction,
  bounded byte length, slice, and concatenation, and first-order source
  functions compiled into authenticated Core. Echo now evaluates those
  functions in its pure and bounded-read evaluators (#753). The source route is
  no longer the empty-handed alternative ADR 0023 rejected.
- Neither route can produce a committed rope today, for the same reason: no
  admitted path turns an evaluated Ambyte operation into graph writes. The
  admitted programs remain single-node compare-and-set and create-if-absent of
  caller-supplied bytes. That gap is generic, and it gates every route equally.
- A resource format rich enough to carry rope splitting, joining, balancing,
  and obstruction control would itself be an unreviewed second law language.
  Authoring in Ambyte keeps one language for application behavior.

Consequences:

- This decision accepts an architectural contract, not an implementation. No
  evaluation-to-effect bridge exists until it is built and witnessed.
- The generic evaluation-to-effect boundary must be designed and reviewed
  before it is implemented; the design is
  [Authored Operation Effects](../architecture/authored-operation-effects.md).
  Evaluation proposes effects; it never performs
  them. Echo witnesses the actual read and write dependencies, validates basis,
  identity, budget, and authority, and commits all proposed effects atomically
  within the existing WAL and recovery law, or none. This decision does not
  approve an opaque patch authority.
- Ambyte language features are added only when complete authored source
  demonstrates the need. Isolated probes do not justify a feature.
- A native sequence-splice capability is rejected unless the complete authored
  implementation demonstrates either a fundamental expressiveness gap that no
  small, general language feature closes, or a measured resource problem that
  no generic runtime optimization solves without changing authored semantics.
  Even then, the logical splice contract must be separated from its
  implementation strategy, and the capability requires its own design review.
- Rope completion requires two acceptance targets. The first is semantic
  correctness: an Ambyte-authored `ReplaceRange`, possibly over an inefficient
  representation (flat text is acceptable), commits correct bytes with
  canonical evidence. Its witness creates content, links it, and moves the
  head in one atomic Tick, then recovers that result on a fresh engine. The
  second is
  persistent-rope correctness: path copying, retained identity for unaffected
  subtrees, preserved invariants, and bounded work. The first does not complete
  the rope.

## Footprint Honesty

Generated footprints are compile-time claims. Runtime footprint checking in
debug builds is a generator-correctness oracle, not the primary production
authorization mechanism. Release CI must nevertheless execute representative
generated Wesley and Ambyte packs with `footprint_enforce_release` so a generator
cannot silently ship false declarations.

The `footprint_enforce_release` qualification lane is not wired into CI.
No Wesley or Edict package is currently footprint-release-qualified. The
digest-locked Edict provider package proves publication identity and
reproducibility, not runtime installation or footprint qualification. The Ambyte
path now has positive provider-native installation and invocation witnesses,
but it still needs a deliberately false-footprint negative oracle before it may
claim release qualification. Wesley still needs both a package emitter and its
own positive installed generated-pack witness.

The scheduler can reserve explicit outgoing-edge range claims, including empty
ranges, as described in the [scheduler contract](../spec/scheduler-warp-core.md).
This claim API does not instrument existing graph reads or edge writers. Range
keys survive patch identity, retained provenance encoding and native Tick
metadata. This does not admit a new authored-effect profile or qualify a
generated package for release.

Under `trusted_runtime`, `edict_effects::EffectRangeReadSession` provides a
host recording primitive for the effect interpreter under construction. The
host selects an immutable frontier, allowed range edge types and a whole-bucket
limit. Setup hashes the real state into a worldline/tick/state-root basis and
indexes the policy outside the per-read budget. This reading coordinate is not
an admitted commit-parent identity: the reachable state root alone does not
bind unreachable by-key data. Admission must also bind the writer head and
commit identity. A forbidden type fails before per-read state lookup, charging
or recording. An allowed read first charges one step and
64 read bytes to resolve the source node, recording presence or absence. If the
source exists, the exact bucket length is checked against the edge limit, then
charged in full at one step and 64 read bytes per edge before inspecting any
edge. Nonmatching types count. A refused charge adds nothing to consumption;
the already-observed source node remains recorded when a later scan refuses.
Successful reads retain the source node and the full source/type range,
including empty and absent ranges; matching edge records are ordered by edge
ID. These are real values observed at the selected basis, not caller claims.

Read value-storage declarations have a fixed 16 MiB ceiling. Every attempted
node or range observation reserves 128 logical bytes; each source-bucket edge
reserves 128 bytes in each of the returned and recorded row buffers, including
nonmatches. Both buffers are provisioned before inspection, and unique edge IDs
are sorted without a temporary heap buffer. Reservations are cumulative across
repeated reads. Storage and I/O charges for each resolution succeed together
or leave both counters unchanged; earlier successful resolutions remain
recorded when a later one refuses. A host that cannot provide admitted buffer
capacity reports `HostAllocationFailed`, not `BudgetExceeded`. That host fault
must stop evaluation and must never become an Action obstruction or retained
decision.

`EffectEvaluationFrame` connects that view to the real compiler-package pure
interpreter through one cumulative step and allocation meter. It consumes an
unused session and intersects the interpreter's ceilings with the session's
limits. Current frame declarations are bounded by 536,870,912 (2^29) steps,
64 MiB of read bytes, 16 MiB of write bytes and 256 MiB of cumulative logical
allocation; one stored or read value stays capped at 16 MiB. The step and
allocation ceilings are `EFFECT_STEP_CEILING_V1` and
`EFFECT_ALLOCATION_CEILING_V1`, set by the ruling on flyingrobots/echo#1123. These host-frame
bounds do not establish an admitted operation-profile contract. An already-used session cannot reenter as unspent capacity. Each read
must fit both the view's I/O limits and the shared computation/storage budget;
failed read reservations change neither meter. Each pure component retains its
own declared ceiling relative to its starting usage, while the absolute frame
ceiling continues to bind all components together. Component limits are restored
between calls without refunding work or storage. Any identity, input,
computation, read or resource failure ends the frame; later calls do no work.
The shared interpreter uses atomic failed charges. An admitted concatenation
buffer that cannot be provisioned is a host fault, never budget exhaustion.
The existing standalone pure/read APIs retain their prior accounting behavior.

`TrustedRuntimeHost::effect_evaluation_frame_v1` and
`EffectPackageHost::effect_evaluation_frame_v1` construct that frame
against an expected full runtime parent. The host resolves the registered writer,
worldline tick, committing global tick, state root and commit identity through
the existing scheduler basis resolver, compares all runtime fields, and borrows
its own frontier. Equal reading coordinates from a different commit history are
refused before constructing a frame. The immutable host borrow prevents a
scheduler tick during the frame's lifetime. The typed application basis is
carried as a proposition; this constructor does not validate application input
or grant invocation authority. A frame constructed by this host method exposes
its full `evaluation_basis`; low-level `EffectEvaluationFrame::new` frames expose
`None` and cannot mint a runtime-bound coordinate from caller-supplied storage.
This is private host composition, not an installed or admitted effect profile.
The state-root/by-key caveat of the low-level reading coordinate and the
package-admission and recovery obligations remain as described above and below.
The optional typed mode below constrains runtime-bound reads separately.

A runtime-bound frame can also run an unchanged
`compiler-produced-bounded-read/v1` package through `evaluate_read`. It uses the
same decoded instructions and expression interpreter as standalone
`edict_read::evaluate`, but its access adapter resolves the frame's own frontier
and records dependencies. The trusted caller supplies a sorted, unique bounded
node aperture. A key outside it is refused before graph observation. An unbound
caller-frontier frame cannot enter this recorded interpreter path.

Each source-node resolution charges one step, 64 read bytes and 128 logical
storage bytes before lookup, and records presence or absence. A missing node
stops that read without resolving its attachment. For a present owner, resolving
its alpha attachment charges one step, 64 read bytes plus any atom payload
length, and 128 logical storage bytes plus that payload length before retention
or value delivery. The interpreter retains its existing byte-copy work and
value-storage charges. Source and attachment reservations are individually
atomic across the read and shared meters. A later failure retains the resolved
prefix, including negative observations. Wrong types, oversized atoms, missing
attachments and authored guards keep their existing obstruction coordinates;
the actual observations remain distinct from the caller's expected values.

The frame intersects package/input/output ceilings with each requested read
component, preserves its declared local limits, and keeps work/storage consumed
by earlier reads and computations. Every refusal or host fault terminates the
frame. Failed observation reservations add no read/storage charge, and host
allocation failure while provisioning precharged atom bytes remains a host
fault rather than an authored obstruction. Standalone bounded-read accounting
and outputs are unchanged. This legacy entry point uses an untyped trusted-host
node aperture. It is refused before work or observation after a typed law is
bound to the frame. It grants no application mutation or admission authority.

An unused runtime-bound frame can bind an `EffectFootprintLaw` through
`with_footprint_law`. The decoder requires canonical CBOR with exactly the nine
footprint-law fields: six type-id sets and `max_reads`, `max_writes`, and
`max_range_edges`. Set arrays contain distinct, strictly ascending 32-byte IDs;
unsorted or repeated entries are refused rather than normalized. Zero counts
are allowed. Read, write and whole-bucket ceilings are 4096, 256 and 65536.
Decoding is bounded to 16 MiB and occurs during trusted-host preparation. The
write permissions are validated as data but grant no write API. Binding refuses
an unbound frame, previous work, a prior failure, or replacement of an existing
law. These are host-selected permissions, not an authenticated package policy
or admission token.

Typed mode provides `read_typed_node`, `read_typed_range`, and
`evaluate_typed_read`. Present nodes and atoms are authorized by their actual
stored types. `TypedNodeRead::absent_node_type` authorizes node absence only;
absent atoms use the requested atom type. A present, authorized atom with a
different requested type still yields the existing authored type-mismatch
obstruction. Node and atom permissions are checked before retaining or
returning their values. Raw slot readings retain authorized resolved values;
`authorized_reads` additionally retains distinct slot/type pairs, so absence
under two named types does not collapse into one authorization. `max_reads`
bounds those pairs after deduplication. Permission roles are checked on every
resolution even when a pair already exists: a portal-owner permission does not
permit an ordinary node read. Range pairs carry a zero read type, since their
edge type is already in the range key. Range edge types must pass both the
host's policy and the law before any state access. Source nodes use their
actual or absent type, and the law's bucket ceiling intersects the host limit.
Legacy untyped range and compiled-read entry points cannot bypass a bound law.

Before a typed read resolves a descended-warp target, it follows bounded
instance metadata back to the root or a previously validated ancestor. It then
resolves and authorizes alpha portals root-first. Each portal contributes its
actual owner-node and descent-attachment observations, both authorized by
`portal_owner_types`. Edge-owned or non-alpha portals are refused before an
owner record is read. Unknown, cyclic or disconnected chains report
`UnreachableWarp`; no target value is resolved. A validated chain is reusable
within the frame's immutable parent. This cache never grants a different
permission role. The low-level untyped session retains its existing by-key
behavior.

Typed resolutions keep the existing atomic observation and payload charges.
Each new authorization pair reserves 64 additional logical storage bytes. Each
uncached reverse-metadata hop costs one step, 64 read bytes and 256 logical
storage bytes before extending its bounded chain/cycle indexes; actual portal
owner and attachment resolutions separately cost one step, 64 read bytes and
128 observation bytes each. These are private-frame charges, not a shipped
operation-profile recipe or a physical allocator limit. Failed charges change
neither meter. Any law, reachability, resource or authored failure ends the
frame. Accepted authorization pairs can precede a later payload-budget failure;
they are host-private authorization evidence, not the persisted canonical
`ReadRow` image. The executable-operation pipeline tests exercise real bound
frontiers, compiled reads, nested alpha portals, beta refusal, distinct named
absence, role separation, whole-bucket limits and atomic failure prefixes.

`EffectEvaluationFrame::into_read_set_image(max_bytes)` consumes a typed,
runtime-bound frame into an owned, eight-byte-aligned `EffectReadSetImage`.
Successful and failed frames can export their completed observation prefix.
Permission reservations without a completed raw value resolution are omitted;
a failed atom payload charge cannot turn into a false absence row. Unbound or
untyped frames report `MissingTypedParent`. The owned export preserves the
actual full runtime parent, cumulative work/I/O and logical allocation usage
separately from the image bytes. Consuming the frame prevents further evaluation
against an already-exported read set.

The image is the read-set digest preimage after its domain: a little-endian
`u64` row count, the 200-byte `EffectReadRow`s, a little-endian `u64` pair count,
and the 64-byte `EffectEdgePairRow`s. There is no new retained-history record
magic. A read row contains a 104-byte `EffectSlotRow`, outcome, a bucket tag and
zero padding, a 32-byte authorizing type, a 32-byte subject digest, a WSC range
descriptor and a little-endian `u64` bucket length.
All rows are `repr(C, align(8))`, `Pod` and `Zeroable`, with explicit padding.
The slot classes are node `0`, attachment `1`, edge `2`, range `3`. Their wire
order is explicit and differs from native `SlotId` ordering. Slots sort by
class, warp, local ID, range edge type, attachment owner and plane; read rows
then sort by authorizing type. A present slot has one actual-type row. Only
absent slots can repeat under distinct ascending named types.

Node subjects hash `echo.bridge.node-value.v1\0` followed by the node type.
Atom subjects hash `echo.bridge.attachment-value.v1\0`, tag `0`, atom type,
little-endian byte length and bytes. Portal subjects use that attachment domain,
tag `1` and the child warp ID; their read type is the owner's node type. Edge
subjects hash `echo.bridge.edge-value.v1\0`, edge type, source and target local
IDs. Absent subjects are zero. Range subjects and read types are zero; the range
slot already names its edge type. Matching edge/target pairs are packed in
range-row order, sorted and unique by edge local ID within each run. Separate
source-node rows distinguish an absent source from a present empty bucket.

A bucket's size decides a scan's bound and charge, so the image witnesses it.
`GraphStore` keeps one outgoing bucket per source, so the size is recorded once,
on the source's present node row: bucket tag `1` and the number of edges of
every type in that bucket. A typed range read, an outgoing-edge read and each
range a closure reads set it, whether the scan then runs or is refused by the
scan bound, the range bound or the budget; a refused scan leaves the source row
with its bucket and no range row. Every other row carries tag `0` and length zero. The read-set
digest hashes `echo.bridge.read-set.v2\0` and the exact image. Version 2
replaced the 192-byte row of version 1 in place, with no compatibility reader.
The image bytes carry no version tag: the version is the digest domain, so no
version-1 digest can match a version-2 image, and the 192-byte rows of a
version-1 image do not generally frame as version 2 (a one-row image is refused
as `InvalidImage`).
The parent and accounting metadata are not part of this read-set digest; an
admitted proposal/decision must separately bind them.

`EffectReadSetView::parse` borrows rows and pairs directly from an aligned input
buffer. Its structural validator allocates no collections and checks exact
framing, checked size arithmetic, tag legality, zero padding/unused fields,
canonical order, duplicate rules, pair bounds, strict edge order and contiguous
complete pair-section coverage. Each range must follow its source's node row: a
present source must witness its bucket, which must hold every pair its ranges
retain together, because edge types partition one bucket; an absent source
yields no pairs. A suffix, an orphan pair or overlapping range
is invalid. The fixed ceiling is 4096 read rows and 65536 pairs per range, with
an image no larger than 16 MiB. The total pair section can exceed 65536 when
individual ranges and the image limit permit it. This view proves canonical
structure only; it does not authenticate a law, parent, dependency completeness
or historical Action decision.

`EffectReadSetView::confirm_bucket_sizes(state)` checks every witnessed bucket
length against the source's whole bucket in the state the caller supplies for
the image's basis. A differing length, or a source absent there, refuses with
`BucketSizeMismatch`, distinct from a malformed image. It checks bucket sizes
only, not values or the basis identity, and allocates nothing. It confirms the
sizes an image records; it cannot tell that a refused scan's witness was
removed, since that refusal leaves no range row. Only re-evaluation at the basis
detects that. Effect derivation calls it on the parent it has matched to the
image's basis and refuses a mismatch as `OriginMismatch`
([#982](https://github.com/flyingrobots/echo/issues/982)).

Export is bounded host retention work, outside the consumed evaluation budget.
The caller's output limit intersects the fixed 16 MiB ceiling; the temporary
sorted descriptor table is bounded by the authorized-read ceiling. Export uses
only completed recorded values and does not resample the frontier. Provisioning
failure reports `HostAllocationFailed`, while an insufficient output allowance
reports `ExportLimitExceeded`; neither is an authored Action obstruction.
These buffers are separate from the interpreter's logical reservations. This
codec does not implement the single physical arena, receipt/WAL retention,
proposal admission or fresh-engine effect recovery. Independent wire fixtures
exercise malformed inputs, maximum counts, alignment and field encoding; real
runtime witnesses exercise exact node bytes/digests, atoms, portals, absence,
range packing, failed prefixes and preserved parent/resource metadata.
The codec integration target declares `trusted_runtime` in Cargo's
`required-features`; CI explicitly runs and lints it in the trusted-runtime
lane. The feature-gated-test scheduling guard rejects missing declarations or
missing feature-qualified CI execution.

This is trusted-host composition of pinned pure packages and recorded reads.
It provides no mutation or admission path and is not a compiler-authored
effect-program format. Package/input decoding remains bounded host preparation.
Logical value-storage reservations bound the row buffers and observation count;
policy preparation, indexes and allocator overhead remain host storage. The
physical interpreter arena, package-authenticated footprint law, receipt/WAL
integration of typed read images, authored outgoing-range/effect instructions, derived effects and
installed-profile validation remain required before a new authored-effect profile can ship.
Existing package profiles and graph accessors are unchanged.

Conflicts remain explicit receipt rejections. A footprint failure must not
trigger hidden retries or widen access.

## Required Guards

- Default builds do not expose raw `RewriteRule` construction or public raw
  registration.
- Product and adapter crates do not enable `native_rule_bootstrap`.
- Generators emit artifacts, descriptors, and opaque proposals without
  registering themselves. Trusted hosts separately admit proposal claims,
  corroborate exact package evidence, and register package-qualified generated
  material through the appropriate provider-native or Wesley compatibility
  record—not an app-specific engine escape hatch.
- Newly authored executable operations resolve installation and invocation from
  an admitted `ExecutableOperationPackage`; a naked
  `EchoOperationProgram` cannot install or invoke.
- Newly authored executable operations expose no application matcher, executor,
  footprint callback, or prebuilt mutation plan. Provider-v1 callback bindings
  remain explicitly labeled compatibility infrastructure.
- Registry/package identity, operation identity, codec/schema compatibility,
  and footprint metadata are verified before the engine mutates registration
  state.
- Provider invocation requires the exact EINT intent kind, an installed
  provider operation, and receipt evidence from the exact bound scheduler rule.
- Runtime patches and receipts retain the generated package or rule-pack
  identity needed to explain execution.

### Executable graph-schema preparation

What an authored effect program's body may compute, and which range facts
prove its slices, subtractions and additions, is described under
[Bounded compiler-package computation](#bounded-compiler-package-computation).

`EffectGraphSchema::from_canonical_bytes` decodes the graph contract required by
the current authored-effect program contract. The root has exactly `node_types` and
`edge_types`. A node-type entry has exactly `addressing` (`0` content or `1`
mutable) and `atom_types`; an edge-type entry contains source/target node-type
pairs. Every identifier is exactly 32 bytes. Set arrays are strictly ascending
and distinct, including lexicographic ordering by both endpoint types. Invalid
order or duplicates refuse rather than being normalized.

The prepared value answers node-addressing, node/atom compatibility and edge
endpoint-type membership queries. Empty relations deny membership. This is
schema preparation, not graph-record resolution, identity-law enforcement,
package authentication or Action admission. It creates no read or mutation
capability. Input is bounded to 16 MiB and canonical decoding retains its
combined node/depth ceilings; these host preparation allocations are outside
the evaluation meter and do not implement its physical arena.

### Current operation publication preparation

`ExecutableOperationPackage::prepare` is a data-only check available without
`trusted_runtime` or `native_rule_bootstrap`. It uses the same current package
and embedded-program checker as trusted-host preparation. A fresh outer package
pin does not bypass compiler-bundle or semantic-closure checks. This API neither
authenticates source-to-Core compilation nor determines which release pin is
authorized. The runtime helper modules remain private without `trusted_runtime`,
and owner constructors retain their existing feature gates. Preparation grants
no installation, invocation, scheduler, WAL or mutation authority.

`ExecutableOperationPackage::prepare` checks a trusted host's expected current
package identity against exact canonical publication bytes. There is one
`ExecutableOperationPackage`, one `EchoOperationSemanticClosure`, and one
`EchoOperationProgram` definition and codec. The program kind selects
compare-and-set, create-if-absent, or the authored-effect payload. The former
V2 package definition and decoder have been removed without aliases, wrappers,
or schema-version dispatch.

The current package and program schema strings are `echo.operation-package/v1`
and `echo.operation-program/v1`. Their identities use the corresponding
length-prefixed `echo:operation-package:v1\0` and
`echo:operation-program:v1\0` domains. These are labels for the sole current
formats; the former V2 publication/program schemas are refused even when their
bytes have a matching current-domain pin.

The shared package envelope binds the operation, obstruction, authority,
semantic closure, exact nested program, budget, profile identities and footprint
contract. Fixed programs require a real paired lawpack coordinate and identity.
Authored effects forbid both lawpack fields and the application-result
projection; their closure has exactly the six upstream source/meaning/Core/
Target IR/schema fields. No sentinel lawpack is introduced. The closure and
effect program must bind the same Target IR identity.

The authored-effect program payload has exactly thirteen fields. Its
`edict-effect-program/v1` kind requires the declared effect interpreter and
intrinsic profiles, ContentAddressV1, exact executable graph schema, exact
footprint law, compiled bytes, output type and resource ceilings. Its footprint
identity is BLAKE3 over `echo:operation-footprint-law:v1\0` followed directly by
the canonical law bytes. The package's effect target, input, result, obstruction,
interpretation and basis profiles are checked by the same package validator
that validates the fixed program kinds.

Input and result declarations permit zero and are capped at 65,536 bytes.
Allocation permits zero and is capped at 256 MiB of cumulative logical
allocation (`EFFECT_ALLOCATION_CEILING_V1`, flyingrobots/echo#1123). The output coordinate is
nonempty UTF-8 of at most 1,024 bytes; other coordinates retain the current
nonempty-text rule. Effect package steps must be positive and byte budgets may
be zero. Preparation is outside evaluation metering and does not provision the
physical evaluation arena.

The generated provider configuration schema recognizes the current
`edict-effect-program/v1` kind under `echo.operation-lowering-configuration/v1`.
Its declaration requires `identityLaw: 1`, encoded `graphSchema` and
`footprintLaw` byte payloads, explicit input/result/allocation limits, and an
explicit steps/read-bytes/write-bytes budget ceiling, and a nonempty
`authorityProfile` label. Input and result limits
are at most 65,536 bytes, allocation at most 256 MiB, and the encoded law/schema
payloads must be nonempty and at most 16 MiB. Zero resource declarations are
explicit values; steps must be positive. Unknown or missing fields refuse.
Ambyte lawpack authoring can carry those byte payloads through `$edictBytes`.

The provider lowerer also refuses a configuration whose `maxAllocatedBytes`
is below the program's static allocation bound, the worst-case cumulative
allocation its own effect-program judgment verified
(flyingrobots/echo#1313). The refusal names both values, for example
`configured maxAllocatedBytes 16777216 is below the program's static
allocation bound 139937630`. Such a package could otherwise be admitted and
fail only at run time with a budget refusal. The independent verifier
repeats the comparison on the package itself: `verify_effect_package`
refuses a program whose `max_allocated_bytes` is below the bound its own
judgment verifies, with `AllocationBelowBound` and the same message
(flyingrobots/echo#1319). Runtime admission repeats it at installation
(flyingrobots/echo#1325): after the lowering-relation and typing-certificate
checks it computes the same bound with
`echo_edict_pure::core_cost::allocation_bound` and refuses below it with
`EffectProgramRefusal::AllocationBelowBound`
(`effect-program.allocation-below-bound`) and the same message. When the
shared judgment refuses the program outright (a Core evaluation budget it
cannot meet), installation computes no bound and still admits it, as before;
flyingrobots/echo#1353 tracks refusing those too. Installation still enforces
the 256 MiB ceiling and meters the actual charge.

The configuration is the only source of an effect package's requested
authority. The package's `authority_profile_identity` is the same label digest
fixed operations use: BLAKE3 over `echo:operation-profile:v1\0`, the label's
length as a little-endian `u64`, and the label bytes. It hashes a label, not a
permission manifest, so it is a request: a label does not make a package
read-only or confine its writes. What the package may do follows from the runtime
owner's independently selected admission policy, which pins the exact package,
operation, authority profile and budget, and from the admitted program, grants,
footprint law and runtime checks.

An authored effect package carries no `obstruction_coordinate`. Its program can return several obstructions, and every one is declared in the package's embedded lawpack exports and checked arm by arm at admission: each arm's coordinate must name exactly one declared obstruction with the failure's authority class. A fixed-profile package keeps its single nonempty `obstruction_coordinate` unchanged, so its bytes and identities are the same as before; the program kind decides which shape a package has, as it already decides whether a lawpack binding is present.

This schema crossing validates the configuration's shape and bounds. It does
not validate the embedded law/schema semantics, produce an effect package, or
provide runtime authority.

The public lowerer component emits an effect package for that configuration
and the separate verifier component judges it against the compiler request:
it rebuilds the package the request determines and accepts only that package,
and only when its own effect-program judgment accepts it. Both bind the
request's lawpack, adapter and configuration to the single-intent Core and its
Target IR. A flat program compiled from public source travels this path and
runs on the generic runtime (`crates/warp-core/tests/fixtures/edict-effect-program`).
The checked `echo.dpo@1` target profile is not an effect target resource
declaration: its catalog declares only `echo.dpo@1.replace` and it names
`echo.span-ir/v1`, while an effect step requires the catalog to declare the
intrinsic and the profile's Target IR to equal the adapter's accepted ordered
IR. Through `echo.dpo@1`, therefore, only programs without effect steps
are published; effect steps fail closed at the judgment.

### The `echo.dpo@2` effect target profile

`echo.dpo@2` is the second, separately versioned target profile in the checked
provider package (`target-profile.echo-dpo-2`). It is `echo.dpo@1` with its own
version, intrinsic namespace, catalog and Target IR declaration: its catalog,
`echo.dpo.intrinsics/v3`, declares the eight runtime intrinsics as
`echo.dpo@2.node-atom-read`, `echo.dpo@2.outgoing-edge-read`,
`echo.dpo@2.closure-read`, `echo.dpo@2.ensure-node`, `echo.dpo@2.create-node`,
`echo.dpo@2.replace-atom`, `echo.dpo@2.ensure-edge` and
`echo.dpo@2.replace-edge`, each typed by its ABI coordinates
(`<name>.input`, `<name>.result`), and it names the structured `echo.span-ir/v3`
through a generated declaration. Every other reference and doctrine field is
`echo.dpo@1`'s. The provider's semantic source declares it under
`effectTargetProfiles`, and the generator emits the profile, catalog and
declaration beside `echo.dpo@1`, whose bytes and identity are unchanged.

Both components accept exactly these two profiles. `echo.dpo@2` admits only
the authored-effect route: every other route refuses it as an unsupported
target profile. Each profile admits only the catalog it pins. The runtime and
both components key their intrinsic tables (effect kind, read failure names,
ABI coordinates, mutation kinds) on the operation below either namespace, so
the two coordinates name one implementation of each intrinsic, and a program
may call only intrinsics in the namespace of the profile it selects.

This second coordinate is an owner-approved, bounded exception to "One
Current Version" (flyingrobots/echo#985): `echo.dpo@1` stays because existing
lawpack adapters, Jedit lawpacks and graph-read fixtures pin it, and a
consumer opts into effect steps by pinning `echo.dpo@2`. No other coordinate
or alias is admitted. The public compiler selects structured `echo.span-ir/v3`
lowering when the adapter pins the current profile's generated Target IR
declaration. The `echo.dpo@2` adapter, lawpack and public compiler outputs must
be regenerated together when that declaration changes. The retained public
compiler witnesses must select the same declaration.
A program that reads one atom through `echo.dpo@2.node-atom-read` travels the
public path and runs on the generic runtime
(`crates/warp-core/tests/fixtures/edict-effect-step`); the same program under
`echo.dpo@1`, or under a substituted `echo.dpo@2` profile, is refused at the
lowerer. From Ambyte `0034605` (ambyte-lang/ambyte#311) source can bind an
effect with an empty failure set without a failure map: a program calling all
five `echo.dpo@2` mutation intrinsics so is lowered, verified, admitted and run,
emitting its five intents in source order
(`crates/warp-core/tests/fixtures/edict-effect-mutations`). Because the compiler
takes a lawpack's empty failure set on trust, the judgments' failure-set
equality checks are the backstop: an effect that declares and maps no failures
but is bound to `node-atom-read`, which pins four, is refused by the lowerer,
the verifier and the runtime.

#### Graph reads in effect programs

An authored effect program may call `echo.dpo@2.outgoing-edge-read` and
`echo.dpo@2.closure-read` as effect steps and use what they read in the
effects it commits ([#982](https://github.com/flyingrobots/echo/issues/982)).
Each is the bounded-read route's primitive with that route's ABI, and each
catalog failure name maps to the runtime tag that route records:
`edgeSourceMissing`, `edgeBoundExceeded` and `edgeScanBoundExceeded`;
`closureStartMissing`, `closureNodeBoundExceeded`,
`closureDepthBoundExceeded`, `closureScanBoundExceeded` and
`closureWorkBoundExceeded` are `resourceFault`, `closureSelectorInsufficient`
is `domainMappable` and `closureStorageMalformed` is `integrityFault`.

As on the bounded-read route, the lowering configuration declares graph reads
with the optional `graphReads` record (`maxEdgeScans`, `maxClosureNodes`,
`maxClosureDepth`, and `closureSelector` for a closure), and the package
carries it. The runtime, the lowerer and the verifier each refuse a graph-read
step without the declaration, a declaration no step uses (in any block,
including loop bodies and branch arms), and a closure without a conforming
selector helper. Both providers charge each graph read the work a recording
frame pays for its whole scan allowance and its recorded ranges and nodes, and
do not count it as a mutation. A package without graph reads keeps its exact
bytes.

At run time the read runs over the recording frame, under one scan allowance
per evaluation, so the effect's read image records every scanned bucket's size.
Derivation confirms those sizes at the image's basis, including buckets in a
child warp, and a stale basis refuses with `BasisMismatch` before any read.
The public witness `crates/warp-core/tests/fixtures/edict-effect-graph-read`
reads a node's outgoing edges and links another node to the target of the first
edge it read; the same program under `echo.dpo@1`, or under a substituted
`echo.dpo@2` profile, is refused at the lowerer.

#### Structured effect control under `echo.dpo@2`

The owner decision on flyingrobots/echo#947 gives structured control to
`echo.dpo@2`: a program whose Target IR declares `echo.span-ir/v3`
(`structuredTargetIrArtifact`) may run bounded `for` loops and statement
`branch`es around its instructions. `echo.dpo@1` stays frozen, so the
runtime, the lowerer and the verifier each refuse a structured program
pinned to it. The provider lowerer and verifier require the selected `echo.dpo@2`
profile's Target IR declaration to name the selected Target coordinate, including
when the program has no effect steps. An ordered (`echo.span-ir/v2`) program keeps
its flat order and may carry no control entry; it does not satisfy the current
`echo.dpo@2` profile's `echo.span-ir/v3` declaration.

At runtime, a zero-effect bundle carries null lowering artifacts and cannot
authenticate the profile bytes. Only the frozen ordered `echo.dpo@1` route is
admitted in that case; a zero-effect `echo.dpo@2` bundle is refused. Programs
with effects authenticate the selected profile through their lowering artifacts.

The three judgments agree on the structured relation:

- **Order tree.** Each `for` or `branch` entry repeats its Core node's binder,
  iterable, bound or predicate exactly and nests one order per Core block;
  every instruction appears exactly once; control ids are nonempty, unique and
  never an instruction id. Loop bodies and branch arms are statement blocks
  whose result is `null`, and a branch that binds a value is not a control
  entry.
- **Bounds.** Only a literal bound is admitted (Target IR cannot authenticate
  a coordinate bound), and it must cover the maximum of the iterable's list
  type. The binder's type must accept the list's items.
- **Scopes.** A loop body or branch arm claims its locals from its own table.
  They are visible to later nodes of the same block only and never after it;
  no local identity is declared twice anywhere in the intent, and an inner
  local never shadows an outer one. A branch predicate is not a fact for
  either arm.
- **Worst case.** A loop costs its iterable once and then, `bound` times, one
  step, the validation of its binder's type and its body. A branch costs its
  predicate and the larger of its arms. Mutations multiply and add the same
  way, so a bound times a body's emissions must stay within the runtime's
  1,024-mutation ceiling, and the declared step, allocation and output
  budgets must cover the result before installation.

At run time the evaluator evaluates a loop's list once in the enclosing scope,
validates and binds each item fresh, runs only the arm a branch's predicate
selects, and forgets each block's locals when it ends. Every emission joins
the one atomic buffer: a failed later iteration or arm discards all of them,
while the meter keeps the steps and write bytes already charged and charges
nothing for work that did not run, so an unchosen arm performs no read and
needs no aperture. The shared verdict corpus carries structured controls and
forgeries for each rule above, judged by all three.

The lawpack pins the effect judgments check are framed the way the compiler frames
them: the lawpack's `exports` and each target adapter's `adapter` digest use
the coordinate the reference names as their digest domain. The lowerer, the
verifier and the runtime previously used the fixed artifact domains
`edict.lawpack-exports/v1` and `edict.lawpack-adapter/v1` there, so every
compiler-produced program with an effect step was refused; only flat programs,
which skip that relation, had passed. The synthetic effect-program corpus is
regenerated with the compiler's framing. Those flat programs
pass only because the judgment and the runtime compare the profile's Target IR
with the adapter's accepted ordered IR for effect steps alone, the tolerance the
bounded-read route already relies on. The verifier report names the compiler's
result projection by digest, but the effect route does not judge it: an effect
package carries no projection, and its result is the Core intent's own.

The `compiled_program` payload uses one current
`echo.compiler-produced-effect-program/v1` artifact bundle with exactly
`schema`, `intent`, `core_artifact`, `target_ir_artifact`,
`lawpack_exports_artifact`, and `lowering_artifacts`. The first three artifacts
are exact canonical CBOR bytes. `lowering_artifacts` is null for a selected body
without effects. For an effect body it is an exact map containing canonical
`source_artifact`, `lawpack_artifact`, `adapter_artifact`,
`target_profile_artifact`, and `intrinsics_artifact` byte strings;
the source decodes to UTF-8 bytes. This replaces the former bundle shape;
there is one decoder and no compatibility path. Opaque program bytes,
an unbundled Core module, extra bundle fields, and noncanonical nested
encodings refuse.

Preparation recomputes the Ambyte canonical SHA-256 identities for Core, Target
IR and exports and checks them against the package closure and program. The
Target IR must name the same Core coordinate and SHA-256 Core identity. Only
the current ordered Target IR schema is accepted. The selected bundle intent
must name the package operation; its Core output type must equal the program's
output type. The Core and Target IR must agree on operation profile, input
constraints, evaluation budget, optional basis and result. Instruction IDs are
nonempty and unique across step, requirement and pure-binding collections;
execution order must contain each ID exactly once. Artifact roots and selected
Core intent/body fields have exact shapes.

The selected Core body and ordered Target IR must now correspond node for
node. `let`, terminal `require`, and `effect` nodes preserve their bindings,
values, predicates, failure reasons and inputs exactly. Added, omitted,
reordered and substituted nodes refuse, as do unknown Core node kinds and
extra Target node fields. A single validator
checks the execution order against Core; the former ID-only check was removed.

Core local declarations use the shared current local-identity check. IDs,
complete type references and alpha names must match their declaration exactly;
the input is `arg.0` with the authored input type. Declared types resolve through
the existing bounded syntax parser. Basis and input constraints see only the
input; a local becomes available after its definition. Each obstruction binder
is available only within its own arm, every declaration is accounted for, and
an obstruction local cannot leak into the operation's result. Source arm
binders/values and lowered arm values have a one-to-one correspondence, and
lowered failure names are unique and cover the lowered arm keys exactly.
Expression syntax, type expansion and reference traversal retain the existing
combined work/depth ceilings. Unsupported control-flow and optic bodies refuse
until their instruction contracts exist.

Effect bodies additionally require a single lawpack pinned identically by the
Core imports and Target semantic closure. The lawpack must pin the exact exports
and declarative adapter bytes. Its selected adapter entry must match the Target
profile reference and Target IR schema ID. The current bounded source preamble
requires the same package coordinate and an explicit lawpack import with that
lawpack digest and one alias. Effect names must use that alias or the fully
qualified lawpack coordinate. A uniquely matching adapter operation profile
must authorize every effect. Each lowered intrinsic name must equal its adapter
implementation. Source failure names map to the exact lowered tags and arm
bodies through the adapter; mappings are bijective and agree with exported
failure declarations. Effect result bindings and failure payload binders must
use the exported type names. Collection storage order does not replace the
explicit execution order.

Every Core type declaration in the selected lawpack's namespace must now name
an exported type and match its canonical definition. The metadata check uses
exact Core declaration shapes, renders record fields in lexical name order,
preserves explicit byte bounds and nominal contract names, and follows exported
whole-definition aliases with bounded cycle detection. Unknown imported members,
changed field types or bounds, duplicate export coordinates and extra declaration
fields refuse even under recomputed Core/Target/package identities. It checks
all declarations in that namespace, including unused ones. Alias/reference walks
have fixed work, depth and reference-length limits.

The metadata renderer authenticates the current primitive, string/bytes, record,
nominal, option/list/map, capability-reference and external-action-request
shapes. Unsupported shapes, including variants, refuse until implemented.
Metadata authentication does not enable evaluation of those type families;
the executable expression checker still admits its current pure subset.
Named unsigned aliases use the compiler's canonical `{"kind":"U64"}` form
and corresponding widths. The synthetic `Int`/`width` decoder was removed and
its fixture producer updated; there is no alternate decoder for that shape.

The bundled target profile's canonical identity must equal the Target IR
reference and the lawpack adapter's selected profile reference. Its Core ABI,
coordinate and intrinsic namespace must agree, and its Target IR resource
reference must equal the adapter's complete accepted reference. The profile's
`echo.dpo.intrinsics/v1` reference must pin the exact bundled intrinsic catalog.
Only the current catalog schema is accepted, and the selected intrinsic must be
present as an effect in the declared namespace. The previous evidence shape
without profile/catalog artifacts refuses; there is no alternate decoder.

Concrete catalog declarations must have exact fields and agree with the exported
effect's execution class, write class and supported guard posture. Free type
parameters and positional argument lists requiring unpacking refuse until
implemented. Catalog named-fault entries are indexed by the adapter's mapped
target tags; their complete tag set and authority classes must agree with
exported failures. Cost/footprint template names are present and nonempty, but
their calculus is not validated by this check.

For an application intrinsic, the catalog's single argument type, return type
and fault payload types must equal the exported effect's input, output and
failure payload coordinates by name. This is concrete declared agreement, not
general structural or polymorphic signature unification.

The six shared runtime intrinsics below are the one exception. Echo's provider
catalog is shared by every application, so it cannot name any application's
types. For these exact intrinsic identities, and no others, the catalog names
Echo-owned ABI coordinates, and the effect the adapter explicitly binds to the
intrinsic must declare types whose representations conform to that ABI. The
application's types keep their nominal identity: conformance establishes a
lawful representation crossing at this one boundary, not that equal
representations are equal types anywhere else. A matching shape never selects
an intrinsic; the adapter's explicit binding and its ambiguity checks still
apply.

| Intrinsic                                          | Catalog argument / return                     | Input representation                                                      | Successful result                                         |
| -------------------------------------------------- | --------------------------------------------- | ------------------------------------------------------------------------- | --------------------------------------------------------- |
| `echo.dpo@1.node-atom-read`                        | `echo.dpo@1.node-atom-read.input` / `.result` | exactly `warpId`, `nodeId`, `typeId`                                      | bytes, minimum zero, positive maximum at most the ceiling |
| `echo.dpo@1.ensure-node`, `echo.dpo@1.create-node` | `<intrinsic>.input` / `<intrinsic>.result`    | exactly `warpId`, `nodeId`, `nodeType`, `atomType`, `atomBytes`           | the empty record                                          |
| `echo.dpo@1.replace-atom`                          | `<intrinsic>.input` / `<intrinsic>.result`    | exactly `warpId`, `nodeId`, `expectedAtomDigest`, `atomType`, `atomBytes` | the empty record                                          |
| `echo.dpo@1.ensure-edge`                           | `<intrinsic>.input` / `<intrinsic>.result`    | exactly `warpId`, `edgeId`, `fromId`, `toId`, `edgeType`                  | the empty record                                          |
| `echo.dpo@1.replace-edge`                          | `<intrinsic>.input` / `<intrinsic>.result`    | exactly `warpId`, `edgeId`, `expectedToId`, `toId`                        | the empty record                                          |

Under `echo.dpo@2` the same rows apply to the `echo.dpo@2.*` names and their
ABI coordinates; the read's failure table below is keyed the same way.

Every field other than `atomBytes` has a representation of exactly 32 bytes; a
maximum-bounded or differently sized field does not conform. `atomBytes` and
the read result are bytes with minimum zero and a positive declared maximum no
greater than the 16 MiB runtime ceiling, so an application may declare a
smaller maximum. Field membership is exact: a missing, renamed, duplicated or
extra field does not conform. The mutation intrinsics declare no failures. The
read intrinsic's four failures carry `echo.dpo@1.node-atom-read.input` in the
catalog, and each exported failure must carry the effect's own declared input
type, so the fault payload stays nominally tied to that application's input.

The catalog names the read's failures with Ambyte ABI identifiers, and Echo pins each one, for this intrinsic only, to the versioned tag its runtime records:

| Catalog name            | Runtime tag                        | Authority class  |
| ----------------------- | ---------------------------------- | ---------------- |
| `atomMissing`           | `echo.atom-missing/v1`             | `resourceFault`  |
| `atomRequired`          | `echo.atom-required/v1`            | `integrityFault` |
| `atomTypeMismatch`      | `echo.atom-type-mismatch/v1`       | `integrityFault` |
| `atomByteBoundExceeded` | `echo.atom-byte-bound-exceeded/v1` | `integrityFault` |

The pairs belong to `(echo.dpo@1.node-atom-read, catalog name)`; there is no global dictionary and no fallback that forwards an unfamiliar string. The provider's semantic source records each pair as the failure's `runtimeTag`, so changing one changes the pinned provider; the catalog entry itself carries only `authorityClass` and `payloadType`. On the authored route an adapter maps its own failure names to these catalog names, Ambyte keys the lowered read step's arms by them, and the runtime translates each arm to its tag before matching the obstruction it records: a missing, unknown, repeated or tag-spelled name refuses the package. Application aliases stay in the application's adapter. Jim's `missing` maps to `atomMissing`, which Echo records as `echo.atom-missing/v1`; `missing` never appears in Echo's table. The bounded-read route keeps its existing runtime-tag mappings.

Declarations cannot redefine the existing node/atom recording primitive's ABI.
The runtime currently recognizes `echo.dpo@1.node-atom-read` here. Its input
representation has exactly `nodeId`, `typeId` and `warpId`, each 32 bytes; its
output is a byte type with minimum zero and a positive maximum under the
runtime's logical storage ceiling. The four named atom-read fault tags and their resource
or integrity classes are fixed, and each carries the input-address type.
Mutually agreeing Core, lawpack and catalog declarations cannot change these
requirements. Five mutation-emitter ABIs are also supported as described below.
Other intrinsic names refuse until their handlers and ABI contracts exist. Static
binding does not itself execute instructions.

The retained profile/catalog declares only the original replace fixture and a
prior Target IR resource; it does not declare node/atom read. Positive tests now
construct an explicitly synthetic read catalog and consistently repin its
profile, lawpack, Core imports, Target references and source preamble. The raw
capture remains a refusal case. Neither this synthetic chain nor matching hashes
is evidence of successful public effect compilation or verifier approval.

The retained raw public capture has inconsistent export/adapter pins in its
lawpack and now refuses. Positive correspondence tests use an explicitly
repinned synthetic chain derived from that capture. They do not prove a
successful compiler build or verifier acceptance.

Data-valued `let` expressions, effect inputs, operation results, basis expressions,
terminal-reason payload values, and predicates now use the shared pure-expression
type checker. Expected effect input names come from the pinned exports and
resolve through Core's current type definitions. Byte bounds, integer widths,
record fields, conditional branches and helper argument/result representations
must agree. The same helper signature collector and body checker serve pure
and effect preparation; there is no second helper authority implementation.
Every source/imported helper body is checked, including unused definitions.
Unpublished calls, effect names used as pure helpers, invalid arguments,
recursive helper cycles, and excess combined expression/call depth refuse.
These checks retain the existing pure-helper subset and bounded work limits.

The shared inferred type model now preserves each nominal contract name and
representation. Resolved nominal declarations must name their own Core table
identity. Effect data expressions and checked helper bodies cannot substitute
another nominal contract with the same representation, implicitly unwrap a
nominal value, or construct one from an untyped literal. Helper argument/result
checks and conditional joins retain this identity. Predicates require identical
nominal identities before applying the supported scalar representation operator.
The synthetic effect fixture's numeric result is now an ordinary unsigned alias,
rather than relying on implicit construction of a nominal value.

Nominal identity is static metadata over the existing wire representation.
Runtime value validation follows that representation and retains its existing
CBOR bounds, meter costs and physical value depth; it does not invent a nominal
wire tag or charge an extra physical frame for the static name. This does not
establish a complete static typing proof for every pure-program main/projection
path. Those paths still require full refinement-aware checking or independent
compiler/verifier authority, and explicit nominal construction operations are
not introduced by this checkpoint.

Failure-arm values currently support declared zero-argument obstruction
constructors. Their exported authority class must equal the exported failure's
class: `domainMappable`, `resourceFault`, or `integrityFault`. A matching arm body
and fresh pins cannot turn an exported integrity failure into a resource or
domain obstruction. Parameterized or computed obstruction expressions refuse
until their contracts are implemented. Constructor payload schemas and terminal
reason authority are not yet checked by this relation.

These checks establish artifact binding, ordered correspondence, lexical scope,
and data representation typing/helper authority within the current pure subset.
Imported declarations in the selected lawpack namespace now bind to exports,
but this does not authenticate every source/local definition or establish a
complete typing proof across every pure main/projection path. General intrinsic families, structural/polymorphic signatures and the remaining
runtime handlers remain open. Adapter
correspondence binds declared names and failure arms; it does not prove a
source-to-Core translation or an independently verified source closure. The
bounded preamble reader is not a full Ambyte parser. Multiple lawpacks and
ambiguous adapter profiles refuse explicitly. Complete target schema/profile
artifacts beyond the supplied profile/catalog, obstruction-taxonomy resources,
cost/footprint/configuration obligations and the complete lowering relation
remain unchecked. These checks do not establish verifier approval,
interpret instructions, or prove that an application graph schema corresponds
to compiler exports. Resource execution and the physical arena remain required.
Static preparation grants no invocation or mutation authority.

### Private ordered authored evaluation

`EffectEvaluationFrame::evaluate_effect` evaluates the prepared current authored
program against the runtime-selected immutable parent and typed node aperture.
The frame's exact footprint law must equal the prepared program's law. Whole
authored evaluation requires an unused frame, so it cannot adopt reads or work
from another private component. Unbound/used frames, mismatched laws and invalid
apertures refuse before new graph observations.
This is trusted-host private evaluation, without installed dispatch, invocation
grants or mutation authority.

The checked Core body and ordered Target IR are decoded into typed `let`,
node/atom-read and terminal `require` instructions. Expressions, predicates,
helper calls and value validation reuse the existing pure evaluator. Input,
Core, program and frame ceilings intersect; computation and real recorded reads
spend the same cumulative meter. Each component retains its own declared work
and storage ceiling. Basis expressions are evaluated and must yield 32 bytes;
this does not establish the invocation's separate input-derived basis grant.

Reads resolve the actual atom through the existing typed recording adapter.
Successful node/atom pairs must satisfy the prepared graph schema before their
values reach subsequent instructions. Actual absence and mapped read failures
retain completed dependencies. The currently supported zero-argument failure
constructors yield their authored source-context name and empty canonical
payload; false requirements evaluate their terminal payload expressions. These
are private evaluation errors, not persisted Action decisions or a complete
obstruction taxonomy/schema proof.

The final result is validated and encoded under the intersected output ceiling.
Failure or successful whole authored evaluation ends the frame; later evaluation
calls do no work. Completed output, usage and observations remain available for
inspection or consuming retention. The result is borrowed from frame-owned
storage, so completion retention does not make an uncharged second output copy. The new runtime witnesses use the
explicitly synthetic, coherently pinned read fixture, not a genuine public
compiler/verifier output. Private whole-parent derivation is described below.
Physical arena guarantees, atomic scheduler settlement, receipts/WAL and
original-decision recovery remain required for the complete bridge.

### Buffered compiled mutation intents

The current interpreter recognizes five `echo.dpo@1` mutation-emitter names.
Each declares the provider effect kind that names what it does, `create` for
`create-node`, `ensure` for `ensure-node` and `ensure-edge`, and `replace` for
`replace-atom` and `replace-edge`, and declares that same value as its
`writeClass`, because Ambyte's intrinsic ABI has no `write` class. Its named
intrinsic failure set must be empty. They require the explicit
`continuum.profile.graph-effects/v1` Core/Target operation profile; a matching
read-only profile and adapter cannot authorize them.

Each emitter accepts one record argument and returns an empty record. The
runtime fixes every field other than `atomBytes` to exactly 32 bytes. The byte
payload has minimum zero and a positive declared maximum within the 16 MiB
logical storage ceiling. Declaration/catalog agreement cannot redefine this ABI.

| Intrinsic suffix             | Required input fields                                             |
| ---------------------------- | ----------------------------------------------------------------- |
| `ensure-node`, `create-node` | `warpId`, `nodeId`, `nodeType`, `atomType`, `atomBytes`           |
| `replace-atom`               | `warpId`, `nodeId`, `expectedAtomDigest`, `atomType`, `atomBytes` |
| `ensure-edge`                | `warpId`, `edgeId`, `fromId`, `toId`, `edgeType`                  |
| `replace-edge`               | `warpId`, `edgeId`, `expectedToId`, `toId`                        |

At emission the evaluator admits one fixed step, a deterministic 280-byte row
reservation, and fixed write bytes atomically: 64 plus the atom payload length
for node/atom effects, or 128 for edge effects. The typed intent moves the already
charged expression payload without copying it. A failed row/step/write reservation
commits none of that emission charge. Earlier expression work remains consumed. It
retains separate node and atom types and both sides of replacement comparisons.
Host allocation failure remains a host error. Only a successfully completed whole authored operation exposes intents through
`EffectEvaluationFrame::buffered_mutations`, in execution order. Later
output/resource/guard failure discards the operation's entire partial buffer.
Another program cannot append to the completed operation, and prior private
component work cannot be adopted into it. The buffer is not a validated proposal.

`EffectMutation` values are data. No public API accepts caller-constructed
values as evaluation evidence or grants a write from them. Emission does not resolve or modify graph slots. Its write-byte charge applies
even when a later Ensure resolves identically and contributes no write slots. A
whole operation may emit at most 1,024 effects, including identical targets and
intents that later become no-ops; the next emission refuses without exposing a
partial intent buffer. Completed read-image usage retains these emission costs
alongside computation and read costs. These intents are not a canonical
proposal, approved footprint, derived patch or successful Action. Reachability,
canonical ordering, duplicate targets, schema/identity/footprint rules,
preconditions and validation-read charges are handled by the private whole-parent
derivation crossing described below. Scheduler integration remains required.
Tests use explicitly synthetic pinned artifacts; genuine
compiler/verifier production and physical arena guarantees remain open.

### Completed authored origin evidence

`EffectEvaluationFrame::into_effect_evaluation` consumes a successful whole
operation into one `CompletedEffectEvaluation`. It retains the exact producing
program identity, canonical-input application-basis binding, actual result,
emitted intents and bounded recorded-read image. The image supplies the sole
full runtime parent and the actual usage counters. Result and intent storage move
into the completed value without copying their payloads. There is no public
constructor or setter for this completed value.

Program identity uses the same current program identity recipe as
`EchoOperationProgram::identity`; preparation caches the identity over the exact
canonical program. Input binding reuses the current invocation-admission recipe,
not a second projection/hash rule. Completion requires that binding to equal the
runtime-selected parent's application basis. Changing otherwise valid input
under an original parent therefore cannot yield completed origin evidence.
The frame also carries the runtime owner's process-local evaluation authority
into completion. No public API constructs or replaces that authority. Matching
program and parent coordinates do not permit another owner's completion to
cross the derivation boundary: reachable-state roots exclude detached records,
so matching roots alone cannot establish equal underlying stores. This owner
binding is process-local origin evidence, not a serialized recovery proof.
Unused, failed or mixed-component frames cannot complete, and read-image export
limits/faults deliver no partial completed value. Failed typed read prefixes may
still be retained through the existing diagnostic read-image path.

This value establishes private execution origin. It does not authenticate an
installed package or independent compiler/verifier approval, resolve mutation
preconditions, derive a patch or grant invocation authority. Proposal validation
and installed scheduler dispatch must still check the producing program and exact
parent against their own authoritative evidence.

### Private whole-parent patch derivation

The trusted runtime owner can consume `CompletedEffectEvaluation` through
`derive_echo_operation_effects` with an independently admitted invocation.
The owner checks both admission and completed-evaluation authority, current
installation, producing program
and exact full parent before resolving mutation intents against immutable state.
This returns a `DerivedEffectPatch` for inspection without applying its operations.
The patch binds the runtime policy, installation and invocation identities.

Resolution retains charged validation reads alongside evaluation usage and
checks schema, content or mutable-slot identity, duplicate targets, typed write
permissions, resolved write limits, comparisons and endpoint presence. All five
mutation forms derive operations; identical Ensure intents derive no writes but
retain emission charges and must still have write permission. Attachment and
outgoing-range writes count toward the resolved write limit.

This is a private whole-parent checkpoint. It does not provide scoped-history
admission, same-Tick composition, installed Action execution, receipt/WAL
publication or fresh-engine effect-decision recovery. The physical arena and
public compiler/verifier production proof also remain required. Synthetic
runtime fixtures do not establish those obligations.

### Current invocation input, basis and owner grant admission

`EchoOperationInvocation` is the sole current invocation representation and
codec. All program kinds use `echo.operation-invocation/v1` with an explicit
`kind` field. Fixed compare-and-set and create-if-absent kinds retain their
actual node anchor and optional projected input. Authored-effect invocations
require canonical application input and carry no node anchor or replacement
bytes. Unknown fields, old kind-specific invocation schemas, and the former
V2 schema refuse. Historical decoders and compatibility aliases were removed.
Observation envelopes remain a separate fixed-operation reading precondition;
nested envelopes and effect observation wrappers refuse.

`EchoOperationInvocation::prepare` checks the selected publication identity,
operation, program kind, input contract and each package budget axis. Effect
input must fit the selected program's declared ceiling, including CBOR framing.
The effect application-basis schema is the effect-basis profile. Its value is
BLAKE3 over `echo:operation-edict-effect-basis:v1\0`, the input length as a
little-endian u64, and the exact input bytes. All kinds share the current
invocation identity domain. Static preparation establishes neither runtime
freshness nor a grant.

`TrustedRuntimeHost::admit_echo_operation_invocation` resolves the installed
package and the actual current worldline parent. The common owner policy checks
the independent authority profile and grant identity, delegated package and
policy budgets, input binding and exact parent evidence. The admitted token
retains the current invocation, including the absence of an effect anchor.
Admission does not execute the compiled program or mutate the graph.

For an admitted Edict effect, `TrustedRuntimeHost::dispatch_admitted_effect_v1`
checks host ownership and repeats admission under the installed Action policy
before submitting the edit. The admission identity binds the installed operation,
invocation, policy and basis. Replacing the grant or retiring the authority
profile invalidates the old admission. Advancing the parent also invalidates it.
In each case dispatch returns `None` without enqueueing the edit or naming
a new head.

On success the host submits the exact-head Action and runs one scheduler Tick
under the same exclusive borrow. The returned submission ID identifies the
Action. Check `echo_operation_action_outcome_v1` for the committed effect and
its commit coordinate. A busy scheduler can leave work pending. If the
Action policy changes, the scheduler must admit a pending edit again under
the new policy before execution, even when its parent is unchanged. A fresh host
can recover a completed decision from the WAL after authority changes.
Bounded reads keep their existing admitted-grant semantics.

### Runtime-owner package policy admission

`TrustedRuntimeHost::admit_echo_operation_package` is the sole package-admission
crossing. It consumes the current `EchoOperationAdmissionPolicy` and exact
canonical publication bytes for any supported program kind, returning one
opaque `AdmittedExecutableOperationPackage`. The former version-specific owner
methods, effect-admission module and effect token definition were removed
without aliases or wrappers. Retained recovery reruns the same validator.

The independently selected policy pins package identity, operation coordinate,
authority profile and maximum budget. The common validator checks the exact
pin, canonical artifact and profile contracts, operation/authority agreement,
and every budget axis. A matching pin does not replace structural validation
or independent authority policy. Both fixed and authored-effect programs cross
these same checks and produce the same current evidence type.

The token retains the prepared package, exact publication bytes, checked
package/program identities, policy and policy identity. Its admission identity
uses `echo:operation-package-admission:v1\0` followed by the raw package and
policy identities. There is no alternative effect-admission identity recipe.
Policy identity uses the existing current
`echo:operation-admission-policy:v1\0` recipe. Different independent policies
therefore retain distinct admission evidence for otherwise identical bytes.
Installation consumes the token's checked program identity; recovery rebuilds
and checks this evidence rather than trusting retained hashes alone.

This method is exposed only on runtime-owner hosts: `TrustedRuntimeHost`
under the joint `native_rule_bootstrap` and `trusted_runtime` boundary, and
`EffectPackageHost` under `trusted_runtime`. The restricted
application handle cannot admit a package. The token has no public constructor
and is neither an installation nor an invocation grant. Installation uses one
evidence type and catalog for every program kind. Package admission does not
infer compiler/verifier approval from publication identities.

After separate invocation admission, `TrustedRuntimeHost` can dispatch an
Edict effect as an exact-head Action and run one Tick as described above.
The scheduler decides which Actions compose in that Tick. A submission ID
alone does not establish that the edit committed.

### Runtime-owned installation and retained catalog recovery

`TrustedRuntimeHost::install_admitted_echo_operation_package` consumes the
opaque common package-admission token and installs one `InstalledEchoOperation`
in the engine's sole package catalog and operation-coordinate index. Fixed and
authored-effect program kinds use the same owner API, evidence type, preflight,
retained codec, recovery collection and restoration path. The former effect
installation module/type, second catalog/index, version-dispatch decoder and
version-specific methods were removed without aliases or wrappers. Application
handles cannot call the owner method.

The installed object retains the exact admitted package/program/policy evidence.
A lawpack identity is `Some` for fixed programs and `None` for authored effects;
absence is not a sentinel hash. Installation grants no invocation authority and
does not validate the compiled effect instruction language. Its read-only
`retained_bytes` and `from_retained_bytes` methods reconstruct evidence without
inserting registry entries.

Exact repeats are idempotent. A changed policy for the same package or a changed
package at an occupied operation coordinate refuses before any WAL append,
regardless of program kind. Batch recovery preflights the same single catalog
before publication. The installation identity uses
`echo:operation-installation:v1\0`, then raw package identity, package-admission
identity, length-prefixed operation coordinate, program identity and
length-prefixed exact package bytes, in that order.

The sole retained installation record has exactly seven fields with schema
`echo.operation-installation/v1`: independent policy, policy identity, exact
package bytes and identity, package-admission identity and installation identity.
Recovery reruns the common package-policy validator, recomputes the identities
and reproduces exact record bytes. Unsupported installation schemas, including
the former V2 schema, refuse. Recomputed hashes cannot make a false independent
policy acceptable.

With a runtime WAL configured, installation commits before the registry entry
becomes visible. Failed append/commit paths publish no entry. Uncertain
filesystem errors refresh the writer and compare the exact recovered
installation, including policy and program evidence, before reporting success.
A commit-marker sync failure leaves the live adapter closed and publishes no
entry; a fresh store reopen may establish and recover the committed history.
Without a WAL, installation is volatile; an empty WAL cannot attest an earlier
volatile installation. These checks apply to every program kind.

The current receipt type has nullable lawpack evidence. Its canonical field
is either a 32-byte identity or null; its identity hash includes a presence byte
and, when present, the raw identity. Absence therefore differs from a present
zero hash. Receipt corroboration checks the value against the exact installed
program evidence; a structurally valid absent claim cannot replace a fixed
program's real lawpack. This updates the one current receipt recipe rather than
retaining an older decoder or hash path.

The existing installation transaction and catalog-frontier recipes bind the
exact retained bytes. Recovery certificates use one current operation-index
recipe, under `echo:trusted-runtime-wal:executable-operation-index:v3\0`, for
every catalog and outcome shape. It hashes the preceding index root, then three
count-prefixed sections: installations, execution receipts, and Action outcomes.
Each record is length-prefixed. Installations are ordered by raw package identity
and then retained bytes; receipts and Action outcomes retain their causal order.
Action-outcome records bind the submission and ingress identities as well as the
typed outcome. Empty sections contribute their zero counts, including when all
three sections are empty. There is no older index recipe, empty-index bypass,
or recipe switch based on the presence of effect installations or Action outcomes.
The historical index recipes were removed under the one-current-version policy.

A fresh filesystem-backed host restores all supported program kinds through
the sole installation collection and rechecks coordinate conflicts. For a
completed Edict edit, the host also recovers the recorded Action outcome and
commit coordinate from the WAL. Lookup by submission ID still works after the
authority binding changes. Replay does not apply the edit a second time. Restoring the
package alone provides no evidence that an edit committed.

Physical allocation guarantees and scoped-history admission remain unfinished.
