<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Continuum Transport

_Echo exports and imports witnessed causal suffix bundles through Continuum
families. It does not synchronize materialized state._

## Boundary Rule

Continuum is the shared WARP protocol layer. Like HTTP, it lets independent
runtimes exchange lawful boundary artifacts without sharing implementation
internals. Unlike a graph database protocol, it does not claim there is one
canonical graph to synchronize.

Continuum transport uses Echo's witnessed suffix evidence model:

```text
export_suffix -> CausalSuffixBundle
import_suffix -> ImportSuffixResult
```

The shared Continuum runtime-boundary family must name Echo's actual transport
objects:

- `WitnessedSuffixShell`
- `CausalSuffixBundle`
- `WitnessedSuffixAdmissionResponse`
- `WitnessedSuffixAdmissionOutcome`
- `ImportOutcome`

The older generic `SuffixShell` wording is not the canonical boundary. It was a
placeholder for the shape now present in Echo.

## Ownership

Continuum owns the shared authored family.

Echo owns the runtime evidence shape for this boundary because Echo is the first
runtime implementing and consuming it. If a Continuum schema or registry row
does not match Echo's witnessed suffix model, update Continuum.

Wesley compiles the authored family. It does not define transport semantics.

Other Continuum-speaking tools may consume the family, but they do not get to
weaken the causal evidence contract into state snapshots, summary strings, or
host-time ordering.

Echo and `git-warp` are compatible because they exchange witnessed causal
history through Continuum-shaped families. They are not compatible because they
both model "the graph." There is no substrate-owned graph.

## Transport Object

A `CausalSuffixBundle` is a compact witnessed history object:

- source and target provenance frontiers
- ordered source provenance entries
- boundary witness when the suffix has no importable entries yet
- deterministic source shell identity
- deterministic bundle identity
- optional basis/overlap evidence reused from settlement

It is not:

- a materialized graph snapshot
- a reading cache
- a raw patch stream
- a peer mutation command
- a last-writer-wins delta

## Mapping sender and receiver frontiers

For a suffix from source S at tick 4 addressed to receiver R at tick 9,
Echo's bundle keeps S4 as its exported endpoint. Continuum's
`targetFrontier` is R9, taken from the import request's target basis.

Call `ImportSuffixRequest::verify_transport` with independent source history
and the receiver's local resolution of the requested basis. The adapter
reconstructs the export with `export_suffix` and compares the entire bundle,
including the shell and both digests. A nonempty suffix ends at its last
entry. An empty suffix needs a boundary witness and ends at its base.

The resolved receiver must match the requested worldline, tick and commit
hash, and the worldline must match the destination. Missing or inconsistent
evidence yields no mapping. The mapping preserves the original sender bundle
and exposes the receiver separately. It does not establish shared ancestry,
normalize claims or authorize admission.

## Import Law

Import is ordinary admission at a distance.

Inbound transport admission is Intent-driven:

```text
transport adapter receives bytes
-> adapter forms a canonical import proposal
-> dispatch_intent(EINT import intent)
-> ingress / scheduler / admission
-> tick + receipt / witness
```

**Receiver staging (#1149).** The engine-backed WASM kernel accepts a plain
import proposal when it can reconstruct the sender's contiguous suffix from
independently retained provenance, with the sender base as boundary witness.
For a new proposal, the receiver basis must equal the named receiver's tip
at dispatch. Missing history, inconsistent digests, self-import, settlement
reports and stale bases return `INVALID_INTENT` before ingress.

The receiver's default writer processes the intent. Its tick records a
`Staged` result attached to the result node derived from the ingress ID.
The witness binds the bundle and shell digests, receiver basis and staged
references. Staging leaves the sender's changes unapplied. Dispatch does
not establish shared ancestry or invoke the general `import_suffix` evaluator.

The [receiver history test](../../crates/warp-wasm/src/warp_kernel/tests/import_history.rs)
separates intake from admission. A stale proposal leaves no queued work.
A valid proposal can return `accepted: true` while the receiver still has
its original history. Holding the writer dormant keeps that history intact
even through a scheduler run. Enabling the writer lets the same submission
produce one local commit. The tick receipt attributes the applied import
rule to the submission. The patch binds the staged result bytes. A detached
result can leave the reachable state root unchanged, so comparing visible
state alone cannot establish whether admission happened.

After a staging tick, an exact retry can name an older basis. The engine
looks up the committed envelope on the receiving writer and checks its
local result node before testing freshness. It returns `accepted: false`
with the original intent ID, submission ID and generation. The intent ID
still names the same staged result. The retry queues no work. A different
envelope cannot reuse that result, even at the same target basis.

**Filesystem observations.** A native host using the `engine` feature of
`warp-wasm` allocates a unique epoch for each [file import
adapter](../../crates/warp-wasm/src/warp_kernel/file_import.rs), including
after a restart. It calls `FileImportAdapter::propose` once for each stable
read, with a `HostFileSnapshot` and the witnessed import request for that
observation. The host owns the file access, checks that the read was stable
and retains the evidence. A snapshot alone cannot establish the history
of an external writer.

The adapter checks the identity, length and fingerprint against the supplied
material. It derives an occurrence key from the epoch and read number. The
applied digest binds the file site, content digest, metadata digest and
canonical import intent. The path and file bytes stay with the host. Two
reads of identical content at one site have distinct keys.

The [native integration test](../../crates/warp-wasm/tests/file_import.rs)
shows how a trusted host establishes both histories. Commit a base on
`WarpKernel::import_source()` through normal dispatch and a trusted tick.
Read its `import_tip` and pass that exact reference, a fresh receiver ID,
a fresh strand ID and an explicit retention posture to `fork_import_receiver`.
The runtime copies the witnessed prefix and installs one default writer
on the receiver. Use the receiver’s own tip as the target basis. Commit
the source change through another tick and build the suffix from the
retained source references. Forking neither stages an import nor grants
scheduler control to application dispatch.

Retain the proposal and call `WarpKernel::dispatch_file_import` with that
same proposal for every retry. It uses the same receiver verification,
ingress and scheduling as a plain import. The [file import
tests](../../crates/warp-wasm/src/warp_kernel/tests/file_import.rs) show
that retry returns the original submission before and after staging.
A new read at the old basis cannot borrow that result.

The runtime must:

1. Verify the source shell and bundle identities.
2. Resolve the explicit target basis.
3. Reuse retained prior import outcomes for idempotence.
4. Classify the result as `Admitted`, `Staged`, `Plural`, `Conflict`, or
   `Obstructed`.
5. Emit a receipt or witness for the local decision.

The runtime must not:

- silently mutate the current frontier when the base is stale
- dedupe by visible state hash alone
- dedupe by runtime-local tick, Lamport clock, or receipt hash alone
- hide self-history loops as new remote work
- collapse alternate support paths into no-op folklore

The host adapter may receive, decode, retain, and cache transported bytes. It
must not mutate worldlines, strands, braids, settlement state, provenance, or
retained import outcomes directly. A transported suffix affects Echo history
only when an import Intent is admitted.

## Causal Mutation Rule

The same rule applies to every external topology-changing operation:

- fork worldline / create strand
- append braid member
- collapse or settle braid
- merge / settlement import
- pin or unpin support when exposed to application flows
- admit transported causal suffix
- append inverse / compensating operation

External callers propose these operations as Intents against explicit causal
bases. Echo admits, stages, pluralizes, conflicts, or obstructs them under a
named law and emits receipts.

Internal services and evaluators may remain implementation details. They are not
public mutation authority.

## Idempotence

Exact bundle re-import is not new work. It is the same import question returning
again. Echo may return the retained result or emit a local receipt pointing at
the prior result, but it must preserve the evidence that the bundle was already
adjudicated.

Same final state is not enough for idempotence. Two bundles can produce the
same visible reading while preserving different provenance, support, or intent
observer structure.

## Relation To Optics

Transport uses the same WARP shape as optics:

```text
slice/project/normalise -> lower/admit -> pack/retain
```

Distribution changes the basis construction and transport path. It does not
create a second admission law.

More generally, tick admission, transport import, fork, merge, braid,
settlement, support mutation, inverse admission, observation, materialization,
and hologram slicing are all WARP optic operations over witnessed causal
history. Their outputs are holograms with different effect postures: admitted
history, observer-relative reading, retained artifact, or obstruction.

## Current Authority

- [Continuum transport identity](../adr/0016-continuum-transport-identity.md)
- [Echo/Continuum authority boundary](../adr/0013-echo-continuum-authority-boundary.md)
- [Runtime authority](../topics/RuntimeAuthority.md)
- [Strands and braids](../topics/StrandsAndBraids.md)
