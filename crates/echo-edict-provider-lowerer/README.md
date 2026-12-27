<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo Edict Provider Lowerer

`echo-edict-provider-lowerer` implements Echo's exact
`edict:target-provider/lowerer@1.0.0` component for the first checked provider
closure. Its production boundary is pure: callers supply canonical Core, the
exact target profile, the complete semantic closure, requested output roles,
and response limits through the frozen Ambyte WIT request.

The `0.1.0` Rust source crate is enabled and configured for publication, and its
source archive is self-contained. It packages the four exact admitted provider
resources needed by this first closure, while a repository-owned witness requires
those package-local bytes to remain identical to the checked generated corpus.
Registry publication exposes the pure native model and a reproducible component
source build; the frozen WIT component remains the provider ABI, and neither
distribution channel grants Echo runtime authority. Release
`echo-edict-canonical 0.1.0` first; after that dependency is visible in the
registry index, the lowerer's full package/publish gate becomes executable and
must run from the same clean revision.

The first supported operation is the mutating `a.b@1.t` compatibility fixture.
The lowerer emits canonical `edict.target-ir.artifact/v1` bytes whose decoded
inner domain is `echo.span-ir/v1`. It accepts only the exact Core module
coordinate, local intent key, input/output type bindings, Echo DPO target
profile, and #652 lawpack, authority, and lowerability identities. Rebound
operations, authored optics that this crossing cannot yet discharge, changed
type bindings or definitions, evaluation budgets, unsupported Core ABI, target
profiles, semantics, and undeclared, mismatched, duplicate, or unsorted
output-role claims produce typed provider refusals. The
one-effect closure requires exactly the compiler-owned input, effect-result, and
obstruction declarations, then validates pre-effect, obstruction-arm, and
post-effect scope by their complete identities before cloning expressions into
Target IR. It accepts only an empty input-constraint set and the reviewed
zero-argument `domain.WriteRejected` obstruction constructor. Effect inputs and
intent results admit no call-expression callee in this closure; later
constraint, constructor, or call semantics require explicit lowering laws. Reads
remain unsupported in that checked compatibility closure; the lowerer never
represents a read as a synthetic mutation.

The native Rust source separately supports the opt-in
`compiler-produced-bounded-read/v1` configuration, including explicit `maxReads`
and `maxReadBytes` bounds. It lowers opaque node-atom reads with source-ordered
guards, validates imported signatures and failure mappings, rejects unavailable
locals and altered instruction order, and retains every semantic artifact needed
by subsequent verification and interpretation. The supported expressions are
locals, record construction/selection, byte equality, and unsigned equality or
ordering guards. Failure arms currently require zero-argument application
obstruction constructors; terminal guards require an empty obstruction payload.

The checked schema and component publish this read configuration through the
single current contract publication. Unmodified Ambyte compiles the authored
single and independent-address paired reads through this component and the
independent verifier. The original native fixtures retain their diagnostic
capture provenance; the separate public compiler witness proves package/report
publication without instrumentation. A separate trusted-host private evaluator
consumes pinned packages over real frontier storage; its authority and evidence
limits are documented in
[application contract hosting](../../docs/architecture/application-contract-hosting.md).
Emitting a package grants no observation or execution authority.

The same component now exposes a separate generic executable-operation route.
When Ambyte requests `executable-operation-package.echo`, the lowerer consumes
exact digest-bound source, Core, lawpack, lawpack-exports, target-adapter,
target-configuration, and Target IR artifacts. It derives the operation
coordinate from the authored Core package and intent, validates the complete
portable capability closure, and emits canonical `echo.operation-package/v1`
bytes for Echo's bounded anchored create-if-absent or compare-and-set profile,
as selected by the authenticated operation profile. The route also
consumes the exact compiler-owned `edict.result-projection.artifact/v1`,
validates its operation, output type, bounded expression, and application-input
paths against Core and Target IR, and binds it into the package without
evaluating it. Both the effect and obstruction coordinates are resolved from
source-local aliases through the exact digest-locked lawpack import, so the
package retains stable lawpack-qualified identities. Application
coordinates, intent names, effect names, failure names, type profiles, and
authority profiles remain opaque artifact data; production lowering contains
no application-specific dispatch or native callback.

The native model accepts exact sorted subsets of three output declarations:
`generated.echo-dpo` / `GeneratedArtifact` / `echo.generated-artifact/v1`,
`review.echo-dpo` / `ReviewPayload` / `echo.review-payload/v1`, and
`target-ir.echo-dpo` / `TargetIr` / `edict.target-ir.artifact/v1`. The generated
and review envelopes use `generated/echo_dpo.rs` and `review/echo_dpo.json`.
The generated envelope binds profile `echo.dpo.registration/v1`, operation
`a.b@1.t`, and the exact Rust source; the permanently non-authoritative review
names the exact generated artifact as its subject. `echo.span-ir/v1` is the
semantic Target IR coordinate, while `edict.target-ir.artifact/v1` is the
artifact output and digest-framing domain. Likewise, `echo.dpo.bundle/v1` is a
target-bundle profile, not an Ambyte contract-bundle occurrence.

Final `edict.bundle.semantic/v1` and `edict.bundle.release/v1` identities are
supplied only after assembly. Generated `bind_contract_bundle` checks their
typed SHA-256 form and domains, expected-versus-actual bundle digests, and the
operation coordinate, Target IR, Echo ABI, helper API,
provider/input/output/effect-failure/obstruction schemas,
target/generated/operation profiles, and abstract footprint obligation and
algebra identities. Every framed identity is compared as a complete
coordinate/domain/digest proposition. The footprint binding does not invent a concrete static
read/write set. `bind_contract_bundle` remains a pure equality and consistency
preflight: it does not authenticate the expected pin, admit or install a
package, or confer registration or runtime authority. This behavior currently
belongs to the native model. The canonical generated profile/package now carry
the Echo-owned `echo.semantic-operation-id.fnv1-32/v1` law and exact persisted
id for `a.b@1.t`; generation refuses both Echo protocol-reserved ids
(`u32::MAX` scheduler control and `u32::MAX - 1` witnessed suffix import) and
package-local collisions without salting or probing. The generated CDDL bounds
the numeric application-id domain, while semantic generation independently
recomputes the law and checks collision freedom; schema admission alone proves
neither proposition. Emitted source carries public expected constants for that
exact law and id without re-deriving them, requires both as untrusted bundle
claims, and refuses a disagreement before its private-state registration
descriptor exposes the matched id claim.

The generated-artifact profile now owns the exact `le-binary-v1` value-codec
claim, and the generated source implements that claim with distinct `Id`,
`Input`, and `Output` types rather than treating equal wire shapes as one
semantic type. The `Id` codec preserves raw UTF-8, enforces the authored
16-Unicode-scalar bound, and performs no normalization. Generated decoders fail
closed on malformed UTF-8, over-bound lengths or values, truncation, and
trailing bytes. Descriptor methods encode and decode the exact input/output
types and `pack_intent(...)` places the encoded input into Echo's canonical EINT
v1 envelope under the matched operation id. The EINT `vars` field is opaque to
Echo; its bytes are owned by the selected profile codec, not universally by
canonical CBOR.

After bundle binding, the descriptor can also expose a borrowed,
provider-generic `ProviderRegistryV1` and can preflight one explicit host
mutation implementation into an opaque `ProviderContractPackageProposalV1`.
That crossing compares the complete Target IR, bundle, target/generated/
operation profiles, provider and value schemas, codec, obstruction, operation
id, ABI, helper API, and footprint identities. It also binds the generated
matcher and canonical rule name. Equality of those identities detects
cross-binding; it does not prove that arbitrary host callbacks semantically
implement the operation. The proposal neither installs nor registers itself:
only a trusted Echo host may perform the later installation crossing. This
proposal constructor supports mutations and refuses a `Query`; authored reads
remain a separate bounded observer/optic path and must never be represented as
synthetic mutations.

The refreshed 1,348,648-byte checked lowerer component has SHA-256
`4559a84f5e003ef1b3eae1452869a7cd41f03e8115a30e7049dc325aa2103e2e` and has
crossed the reproducible promotion boundary. The pinned Edict host admits its
generated envelope under the owning `generated-artifact` CDDL root, and the
isolated host fixture exercises the exact helper binding, typed codecs, EINT
packing, borrowed registry, and non-installing proposal contract. Host-side
admission of the review envelope remains an independent crossing. The same host
witness proves that unrelated application coordinates produce compiler-bound
packages through the generic route without changing the component.
Real Ambyte Core may preserve a source-local capability alias; the lowerer binds
that alias to the canonical effect only through the exact digest-locked
lawpack import in the supplied source. Lawpack-owned export and adapter
references retain their coordinate-framed digests independently from the
provider envelope's schema-domain digests.

The provider schema also admits the exact zero-choice
`compiler-produced-bounded-pure/v1` target configuration. That admission only
allows a compiler-produced pure-program request to reach this component. The
lowerer validates the effect-free compiler relation and emits a separate
generic package variant that retains the exact Core, lawpack exports, Target
IR, and result-projection bytes under bounded budget, empty-footprint, and
no-effect authority identities. It does not evaluate those bytes, install the
package, mutate a graph, or settle an Echo Tick.

The native Rust model is also the narrow unit-test boundary. A `wasm32` adapter
generated from [`wit/edict-target-provider.wit`](wit/edict-target-provider.wit)
exports the exact Component Model function and performs total conversions to
and from that model. The component imports only the frozen WIT's type closure;
it imports no filesystem, network, environment, clock, randomness, registry,
logging callback, or WASI capability.

Build and audit local component bytes from the repository root with:

```sh
cargo +1.96.0 xtask provider-lowerer-component build \
  --target-dir target/provider-lowerer-component
```

The outer build driver uses Rust 1.96.0 for its Echo numerical dependencies.
Local component construction resolves and authenticates absolute Rust 1.90.0
Cargo and compiler executables, binds the inner Cargo build to that exact
compiler, disables configured wrappers, and validates the complete module,
import/export topology, and contract attestation without claiming cross-host byte
identity. The checked artifact is built and compared exactly on the designated
`linux/amd64` Rust image pinned by OCI digest. The inner build uses a controlled
Cargo home beneath its target directory, removes ambient Cargo
profile/build/target overrides, and remaps dependency source paths to `/cargo`;
physical cache locations therefore cannot alter the component bytes.
`audit` authenticates an existing component without rebuilding it. `promote`
requires two distinct underlying candidate files, byte equality, the
repository-approved SHA-256 identity, complete component admission, and
`--write`; G4 separately proves those candidates came from independently
provisioned designated builds. Successful refresh uses synchronized temporary
bytes and atomic replacement, while write failure preserves the prior artifact.
`designated-build` can emit candidates but refuses the checked repository path.
Edict-host invocation evidence lives in the isolated Rust 1.96 witness under
`tests/edict-provider-host-v1/` so Wasmtime and unpublished Edict host crates do
not enter Echo's workspace dependency graph. The witness retains its frozen
Ambyte Git pins and uses Rust 1.96 for its Echo runtime dependency.

These bytes implement a provider translation. They do not install a package,
admit runtime authority, execute an operation, or attest an Echo consequence.
Those remain explicit Echo runtime crossings.

## Current effect proposal serialization

The native Rust API `effect_publication::encode_effect_publication` serializes
proposals using the current `echo.operation-package/v1` and
`echo.operation-program/v1` effect kind. It preserves the compiler bundle's
exact bytes, derives embedded Core/Target-IR/exports identities, and carries
explicit limits and graph/footprint data. Each failure arm maps to an
obstruction the program's own exports declare; a `require`'s reason kind is not
checked against the exports.
Its requested `authority_profile_identity` is derived only from the
configuration's required `authorityProfile` label, by the same label digest
fixed operations use; no caller supplies it.
It uses the current `steps`, `read_bytes`, and `write_bytes` budget fields and
retains the actual lawpack inside the compiled bundle, without a duplicate outer
lawpack identity.

Publication refuses a configured graph schema or footprint law that runtime
admission would refuse: either outside its exact canonical shape, or a law
above the effect profile's 4,096 reads, 256 writes or 65,536 edges per range
read. It refuses with `EffectPublicationError::Contract`, whose code
(`effect-program.graph-schema` or `effect-program.footprint-law*`) is the one
admission reports for the same check (echo#1023).

Before serializing, publication runs the lowerer's own effect-program
judgment, also available as `effect_publication::judge_effect_program`, and
refuses an unsafe program with `UnsupportedProgram`. The judgment establishes
the program's binding to its own artifacts, the pinned lawpack, adapter,
profile and catalog that authorize each effect, each effect's intrinsic ABI and
failure contract, declared obstructions, Core and Target IR correspondence, and
the body's types, proven ranges and declared Core budget, under a static cost
model over declared types that does not bound the runtime's meter. It does not
judge graph-law semantics or grant authority. The verifier judges the same programs
independently in `effect_package::verify_effect_package`.

The lowerer keeps its own static allocation bound in bytes. The verifier uses
the shared one, `echo_edict_pure::core_cost::allocation_bound`
(flyingrobots/echo#1331), which runtime installation also calls
(flyingrobots/echo#1325). A unit test holds the lowerer's bound equal to it on
every retained-corpus program the verifier accepts and on Jim's effect-bound
ReplaceRange, 139,937,630 bytes (flyingrobots/echo#1332).

## Refusal reasons

`UnsupportedProgram` carries a `refusal_reason::ProgramRefusal` that names the
check that refused and the artifact path it was reading, such as
`effect-program.relation.source-alias` at `/lowering_artifacts/source_artifact`
or `effect-program.budget.steps` at
`/core/intents/<intent>/coreEvaluationBudget`. `RefusalReason::code` returns
the stable code; a code never changes meaning. Codes are grouped by stage:
`bundle-envelope`, the `*-envelope` and `core-pin` checks, `intent-*`,
`correspondence.*` (Core and Target IR node for node), `relation.*` (the pinned
profile, catalog, lawpack, adapter, source closure, source alias, source-module pins and each effect's
authorization, intrinsic contract and failure arms),
`graph-read-declaration`, `type-table`, `failure-sets`, `helpers.*`,
`input-binding`, `basis`, `input-constraint`, `body.*` (one node, with its
path under `body/nodes/<n>`) and `budget.*`. Paths are at most 256 bytes; a
longer path is cut at a character boundary and ends in `...`.

On the component route the refusal keeps its kind (`UnsupportedSemantics`)
and its first diagnostic, `echo.provider.unsupported-semantics`, and adds a
second diagnostic whose code is that code followed by `.` and the reason
code, with the message `refused at <path>`. As the frozen WIT requires, the
refusal is independent of the request's response limits: it is always these
two diagnostics, a few hundred bytes at most with the path bounded, and the
host enforces any smaller bound.
The shared corpus pins the code each refused entry reaches
(`tests/fixtures/effect-programs/reasons.txt`), and the verifier names the
same code for every entry.

A bound artifact that fails its canonical binding is refused as
`InvalidSemanticArtifact` with a second diagnostic of the same shape. Its code
is the first diagnostic's code followed by `.artifact-binding.` and the check
that refused: `reference` (an empty coordinate or domain, or a digest that is
not 32 SHA-256 bytes), `decode` (the bytes are not one canonical CBOR value
within the decoder's bounds), `canonical-form` (the bytes decode but are not
the value's canonical encoding) or `digest` (the domain-framed digest is not
the bound digest). Its message is
`<domain> artifact failed artifact-binding.<check>: <detail>`, which names the
artifact by domain; the refusal's subject names it by coordinate or role. The
domain is the request's own text and is not shortened.
`tests/artifact_binding.rs` pins one named reason per check and every bound
artifact of a request.

The witness uses synthetic crate-local inputs and the current runtime decoder
as a separate native test oracle. Kernel dependencies and their trusted-host
features are dev dependencies only. Publication does not change the frozen WIT
interface or enable installed effect execution.

## Typed function failures

The effect-program judgment admits `core.failure/v1`: declared function
failure sets, `fail` and intent `attempt` nodes, lowered as Target pure
bindings with `failureArms`. One judgment, `source_functions/failure_sets.rs`,
is held identically by warp-core and the verifier. A declared set must equal
what the body produces; an `attempt` maps exactly its callee's set; nothing
else may fail. The static charge is the call plus the larger of result
validation and the costliest arm. See
`docs/architecture/application-contract-hosting.md`.

## Public effect route

When the request's target configuration is `edict-effect-program/v1`, the
component's generic executable-operation route lowers through this producer. It
requires the bound single-intent Core, binds the request's lawpack, adapter and
configuration to that Core and its ordered Target IR (the Target IR must name
the bound profile, Core and single lawpack, and the Core must import exactly that
lawpack), checks the adapter selects the configuration as the bounded-read and
pure routes do, and assembles the compiler bundle from the request's own
artifacts. Lowering artifacts (source, lawpack, adapter, the exact checked
target profile and the configuration's catalog) are carried only when the
program has effect steps. The checked `echo.dpo@1` profile pins a catalog whose
only intrinsic is `echo.dpo@1.replace` and names `echo.span-ir/v1` as its
Target IR, so the judgment refuses any effect step through the component
today; flat programs without effect steps are published. The public compiler
witness under `crates/warp-core/tests/fixtures/edict-effect-program` compiles
one such program through the checked components. It passes because the effect
judgment, like Echo's runtime, compares the profile's Target IR with the
adapter's accepted ordered IR only for programs with effect steps; the checked
profile names `echo.span-ir/v1` while effect adapters accept `echo.span-ir/v2`,
the same tolerance the bounded-read route already has.

The lowerer accepts exactly two target profiles: `echo.dpo@1` and the effect
profile `echo.dpo@2` (#985). `echo.dpo@2` admits only this route and the
collections slot judgment below; every other route refuses it with `echo.dpo@2 admits only authored effect programs`. Its
catalog, `echo.dpo.intrinsics/v3`, declares the runtime's effect intrinsics as
`echo.dpo@2.*` and the profile names `echo.span-ir/v3`; the lowerer still accepts
ordered `echo.span-ir/v2` Target IR, so effect steps can pass the judgment
under it. The configuration's catalog must be the one the selected
profile pins, and the judgment keys its intrinsic tables on the operation below
either namespace.

## Collections slot judgment (echo#1455)

A request that carries an auxiliary semantic input labelled `collections-slot-package` or `collections-slot-requirement` is a slot judgment, run by the one shared `echo_collections_slot::judgment::judge_slot_artifact` (echo#1125) with Echo's offer and ceilings. The request needs the `echo.dpo@2` target profile, exactly one package (domain `ambyte.collections.artifact/v1`) and exactly one requirement header (domain `echo.collections-slot-requirement/v1`, a canonical map of `apiVersion`, `semanticsId`, `semanticsDigest` and `features`), each digest-bound, and no requested outputs. Core must be canonically digest-bound, but its content is not used. A slot judgment also accepts an outcome artifact: it checks the artifact's semantics, features and target roots, not whether the outcome happened, so acceptance grants no authority. Acceptance is a success with no outputs and no diagnostics. A refusal carries the first failed judgment as `echo.provider.collections-slot.<code>`:

| Judgment                                                                                           | Refusal kind               | Code suffix                                                                                            |
| -------------------------------------------------------------------------------------------------- | -------------------------- | ------------------------------------------------------------------------------------------------------ |
| malformed package or requirement, a semantic digest or feature that disagrees with the requirement | `InvalidSemanticArtifact`  | `artifact`, `requirement`, `artifact-semantics-mismatch`, `undeclared-feature`, `overdeclared-feature` |
| semantics or feature Echo does not offer, a limit over Echo's ceiling                              | `UnsupportedSemantics`     | `semantics-mismatch`, `unsupported-feature`, `budget-exceeded`                                         |
| a root that targets another profile                                                                | `UnsupportedTargetProfile` | `target-profile-mismatch`                                                                              |

Either input over 1 MiB is refused before its binding is checked, as a malformed package (`artifact`) or requirement (`requirement-shape`). A wrong input count, domain or digest binding is `InvalidSemanticArtifact` (`input-count`, `input-domain`, `input-binding`, `requirement-shape`), as is a Core that is not canonically digest-bound (`request-binding`); both binding refusals carry the second `artifact-binding` diagnostic described above; another target profile is `UnsupportedTargetProfile` (`profile-required`); a requested output is `UnsupportedOutputRole` (`no-outputs`). The verifier and the lowerer reach the same verdict on the same bytes. Tests: `tests/collections_slot_component.rs`.

## Bounded traversal

The Rust API exposes [the shared traversal judgment](../echo-collections-slot/README.md#bounded-traversal-judgment)
as `collections_traversal::judge`. It checks a reading and candidate against
independent source and snapshot inputs. This API does not extend the component
request route or publish a traversal capability.

## Membership candidates

Use [the shared membership judgment](../echo-collections-slot/README.md#membership-candidates)
through `collections_membership::judge` to check the resolved Rust plan before
runtime admission. The published component offer remains slot-only.
