<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# DECLARATIVE-RULE-AUTHORSHIP

**Status:** Normative

## Invariant

Echo's deterministic execution path admits user-authored operation law only as
compiler-produced declarative semantics and verified Echo-targeted artifacts
from an approved contract path. Current approved authoring systems include
Ambyte and Wesley. Native executable rewrite code is a trusted/bootstrap-only
engine implementation surface, not a public user extension boundary.

For Echo, that declarative boundary includes Ambyte-authored semantic operations,
lawpacks, target profiles, and schemas as well as supported Wesley-authored
GraphQL and optic contracts. Mutating operations may lower into Echo Span/DPO
IR; effect-free operations must retain lawful read semantics and may execute
through bounded observers. Declared footprints and any types that cross Rust,
TypeScript, WASM, process, or network boundaries remain part of the authored
contract. The rest of the runtime may remain handwritten Rust as long as it
does not become a shadow authority for user-authored operation law.

## Rulings

The following rulings are normative. "MUST" and "MUST NOT" follow
RFC 2119 convention.

### R1 — User-authored rewrite law is declarative

User-authored operation law MUST enter Echo through an approved declarative
compiler path, deterministic lowering, independent verification where required,
digest-bound packaging, and explicit Echo admission. It MUST NOT enter the
deterministic path as handwritten native callbacks, function pointers, or ad
hoc executable host code.

Ambyte-authored operations and supported Wesley-authored GraphQL/optic contracts
are current declarative sources. Their generated artifacts may describe
semantic operations, reads, declared footprints, and cross-boundary types that
Echo exposes to hosts, `warp-ttd`, or other engines. Compiler or package identity
is evidence for its named crossing; it is not runtime installation, execution,
or receipt authority.

Echo MAY keep handwritten Rust for engine internals, storage, scheduler
mechanics, and other local implementation details, but those details MUST NOT
replace the approved declarative contract and compiler path as the public
authoring boundary for rewrite law or cross-boundary types.

### R1a — Declared footprints are part of the authored boundary

When a user-authored graph rewrite enters Echo through an approved declarative
contract and compiler path, its declared footprint is part of the contract,
not optional commentary.

The long-term target is for generated Rust, registry, and package surfaces from
approved compiler paths to make those capability boundaries explicit enough
that dishonest footprint use becomes structurally impossible or a compile-time
failure, rather than something Echo discovers only after arbitrary native code
has already been admitted.

For dynamic rewrites, the declared boundary should be read as static at the
level of slots, binding sources, closure operators, create/update surfaces,
and forbidden surfaces. Echo then owns the runtime problem of binding concrete
ids and resolving those declared closures without widening the capability
surface.

The runtime binding vocabulary for that problem is fixed even though no
implementation exists yet. An earlier unused draft was removed (#820); this
paragraph keeps its contract. A structured footprint invocation produces one
set of runtime bindings, keyed by authored slot name:

- A **direct slot** binds from invocation-supplied reference material to one
  concrete graph node.
- A **relation slot** binds from an already bound source slot through one
  declared relation, and must resolve to a node of the expected kind.
- A **closure** resolves from an already bound source slot, and optionally a
  second related slot, through one declared closure operator over a requested
  range. It yields a list of members in the order the declared closure
  operator defines. That order is part of the operator's contract and must not
  depend on how a runtime adapter enumerates the graph, so every adapter yields
  the same list for the same basis.

Binding is deterministic and fails closed, never widening the surface. A slot
or closure bound twice is refused. So are: a direct slot whose reference has no
target; a relation or closure whose source slot is unbound; a relation with no
target; an unrecognised closure operator; a range outside the basis head; and a
basis head that does not belong to the requested worldline. A runtime adapter
resolves direct slots, relation slots and range closures against one explicit,
witnessed causal basis: admitted history at a named worldline and head. Any
graph it consults is a derived reading of that basis, not an authority of its
own. The binding set only accumulates what the adapter resolves.

### R2 — Native rewrite functions are bootstrap-only

`RewriteRule`, `MatchFn`, and `ExecuteFn` are bootstrap-only trusted-code
surfaces. They MAY exist for engine internals, internal system rules,
transitional bootstrap code, and tests, but they MUST NOT be treated as the
long-term public authoring boundary for application rewrite logic.

Echo's default public Rust API MUST NOT expose native rewrite authoring as a
supported extension surface. If a temporary bootstrap seam remains, it must be
explicitly internal, non-default, and subordinate to the same declarative
boundary.

### R3 — Host policy is selected, not authored

Hosts MAY select engine-defined deterministic policy by reference. Hosts MUST
NOT inject bespoke executable admission law into Echo's deterministic path.

### R4 — Public host boundaries remain callback-free

The browser/WASM deterministic boundary MUST remain byte-oriented and
callback-free. Public host adapters MUST NOT smuggle executable host callbacks
or host-authored closures into the deterministic kernel loop.

### R5 — Ambient-state exemptions do not legitimize native rule authorship

Allowlist exemptions in determinism scanning MUST NOT be used to legitimize
user-authored native rewrite execution on the deterministic path. If a file is
reachable from user-authored rewrite execution, nondeterministic API usage MUST
be refactored away rather than excused by policy.

### R6 — Transitional sandboxes remain subordinate to the same law

If Echo temporarily introduces a sandboxed authoring layer, that layer is
acceptable only if it compiles or lowers to the same lawful declarative
substrate and does not reopen arbitrary executable host-side escape hatches.

## Rationale

The wasm/browser boundary is not currently the main determinism hole. The real
escape hatch is the native rule API itself: Echo still runs executable matcher
and executor function pointers directly on the deterministic path.

That may be acceptable for trusted bootstrap code, but it is not an acceptable
public authoring story. As long as user-authored logic can enter as arbitrary
native code, Echo cannot fully guarantee that ambient state, hidden callbacks,
or impure helper code will stay out of deterministic execution.

The correct closure is not "be careful." The correct closure is to narrow the
user authoring boundary until it is declarative, inspectable, deterministically
lowerable, independently verifiable where required, and explicitly admitted.

That does not require one compiler to own the entire application. It requires
approved compiler paths such as Ambyte and Wesley to preserve their authored
semantic obligations through generated Echo artifacts so Echo can keep runtime
internals handwritten without exposing arbitrary native author code on the
deterministic path.

## Consequences

- Echo may keep native `RewriteRule` internals for bootstrap and tests.
- Echo MUST move user-facing operation authorship through approved declarative
  Ambyte or Wesley compiler paths instead of stabilizing native rule callbacks
  as product API.
- Determinism audit gates should scrutinize rule-authoring and host-boundary
  files more strictly than ordinary support code.
- A sandboxed language is acceptable only as a front-end to the same
  declarative substrate, not as a new executable bypass around it.

## Cross-references

- [Generated rule authorship and footprints](../adr/0014-generated-rule-authorship-and-footprints.md)
- [Registry, provider, and host boundary](../adr/0015-registry-provider-host-boundary.md)
- [Generated rules](../topics/GeneratedRules.md)
- [WARP optics](../topics/WarpOptics.md)
- [FIXED-TIMESTEP](./FIXED-TIMESTEP.md)
