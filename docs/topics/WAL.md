<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# WAL

Echo's write-ahead log is the durable commit boundary for causal history.
Applications submit canonical intents. A trusted Echo host admits those intents,
records the accepted-submission fact, schedules lawful work, records decided
tick evidence, and exposes outcomes only after the relevant WAL fact is
committed.

The short rule is:

```text
Echo may only claim what its WAL can recover.
```

[Batched strict submission](../architecture/batched-strict-submission.md)
states how a host submits several intents behind one commit step, and what
an acknowledgement means for each store. Only the filesystem store syncs
storage in that step; the in-memory store has no storage to sync.

[Echo WAL v2](../architecture/wal-v2-rfc.md) proposes a durable record of how far committed history reached. Its design is accepted, its format is not frozen and nothing of it is implemented. This page describes the log as it is.

## Minimum retention for WAL material

For every recoverable frontier, retain a validated starting basis and the
complete ordered committed suffix needed to reach it. Preserve the identities
and evidence that link submissions, decisions, patches and receipts to their
worldlines. Keep referenced bytes available for every replay or audit the
host promises. A digest alone cannot restore missing bytes.

Recovery must distinguish an accepted submission still awaiting a decision
from a committed decision. Never apply a decided submission again. Exclude
an uncommitted tail from the recovered frontier. A gap in required committed
material obstructs recovery through that gap. A checkpoint that restores
state alone cannot answer an audit of earlier decisions.

These guarantees cover local recovery and inspection within the retained
range. They grant no transport authority, payload disclosure or reliance
outside that range. A `RetentionContractId` identifies a contract. Its hash
alone does not establish that the host kept the required material.

## What We Found

The current runtime WAL evidence says twelve concrete things.

First, accepted-submission evidence is not just an in-memory editor event. The
WAL-backed ACK path, `submit_intent_with_runtime_wal_ack(...)`, returns only
after the runtime WAL has committed the submission-acceptance transaction. That
acceptance fact recovers as an `AcceptedPending` submission if the scheduler has
not yet produced a decided outcome.

`submit_intents_with_runtime_wal_ack(...)` accepts several intents in order
and returns after one storage sync covers all of their acceptance
transactions. Each intent still writes its own acceptance transaction, so
recovery reads a batch exactly as it reads single submissions. Until that sync
succeeds, no acceptance of the batch counts as durable and none can be
scheduled. A batch is not atomic across a crash: a prefix can survive, none of
it acknowledged, and each survivor recovers as `AcceptedPending`.

An intent that repeats a submission Echo already holds is a duplicate: it
writes no transaction and its handle names the existing submission. An empty
batch, and a batch of duplicates only, writes nothing and forces no sync.

If the runtime or the WAL refuses an intent of a batch before anything is
written for it, the intents before it are still synced and stay accepted; the
call returns the refusal and no handles.

If storage fails during an append or the shared sync, Echo rolls back the
in-memory intake of every submission that call accepted, returns the storage
error, and refuses further WAL work with `StorageFailed` until the host
reopens the WAL. A record that is readable after a storage failure is not
treated as durable by the running host.

A host that opens an existing log, and a writer that takes it over, sync its
segment files before reading them as recovered history. An earlier writer may
have stopped, or failed a sync, after writing records; those records are
readable and not yet durable. If that sync fails, the host does not open the
log and the writer does not take it over.

Second, failed WAL acceptance is not allowed to leave half-visible runtime
state. If no runtime WAL is configured, the ACK path returns an explicit
unavailable error before mutating intake state. If WAL commit fails, Echo rolls
back the in-memory intake mutation before returning the error.

A commit record can reach the log and then fail its storage sync. The record
is readable and is not durable, and a readable record is not a durable one.
When that happens for a submission, a scheduler tick, an attempt, an admission
refusal, a causal anchor, an operation installation or an operation tick, Echo takes
back the in-memory effect, acknowledges nothing, and refuses further WAL work
with `StorageFailed` until the host reopens the WAL. It does not re-read the
log to see whether the record is there. A host that reopens the log syncs it
first, so a record that did reach storage recovers then.

An error that arrives after a commit record was written and synced is a
different case: the record is durable, so the host re-reads the log and
acknowledges what it finds.

If the log cannot be read then, nobody knows whether the record is there. The inability to establish a fact is not evidence of its absence. So Echo takes back the in-memory effect, returns the error of the write, and refuses further WAL work with `StorageFailed` as after a failed sync. This holds after a failed write of each of the seven kinds above. After a failed attempt or refusal, a later pass can return `StorageFailed` as the text of an `OperationContext` error. A host has to be opened again after such an error, also when the log can be read a moment later.

**A log that lacks its known end was not read.** A host knows the last commit that it found when it opened the log, appended, or read again after a failed write. It also knows that its segment was there. A log without that commit or without that segment was moved, cut or replaced. It is not an empty log, and it does not show that a record is missing. The host treats it as one it cannot read, also when it is complete again a moment later.

**This is noticed only when the host reads the log, and an append does not read it.** If somebody puts an older copy of the segment under a running host and no write fails, the host appends to that copy. The next submission is acknowledged. But the copy lacks what came before that submission, so the next host refuses the log with `LsnContinuityMismatch`, and nothing in it can be used. Nothing may replace or restore the files of a log while a host has it open.

Other writes do not ask the log afterwards: the grant of a bounded read, an observation and the fork of a strand. A change to a host session asks, and reports `MayBeRecorded` if it gets no answer. An unreadable log does not fail the storage after one of these. But the host appends nothing more until it has read the log again. If the sync of such a write failed, that is a storage failure like any other.

After a storage failure the application does not get an answer that the log may contradict. Every new submission is refused, also one without an acknowledgement, because the log can hold another one of the same occurrence. A repeat of a submission that was durable before the failure still gets its acknowledgement from `submit_intent_with_runtime_wal_ack`. `observe_intent_outcome` answers `Obstructed` by a runtime fault where it would say `Unknown` or `Pending`, and an observation of the latest state is `ObservationUnavailable`. The lookups on the runtime and on the host itself, such as `WorldlineRuntime::occurrence_submission`, still show what is in memory. They do not know the state of the log.

Third, tick receipts are published only after scheduler-tick WAL evidence is
committed. Recovery can rebuild both the submission posture and the receipt
index from committed WAL facts. If tick WAL recording fails, Echo rolls back the
visible receipt/outcome instead of exposing a receipt that recovery cannot
rebuild.

Fourth, read-only recovery rebuilds submission and receipt indexes from the WAL
without scheduler callbacks, application callbacks, wall-clock interpretation,
or external I/O. Recovery also emits a certificate over the committed replay
range and recovered index root.

Fifth, an admitted intent may cite typed causal parent tick receipts. Echo does
not interpret a parent as undo, redo, compensation, or any other application
operation. It commits the citation with the child receipt and rebuilds both
parent lookup and reverse child lookup during read-only recovery. A contract can
therefore define inverse semantics while Echo preserves the provenance chain
across process loss. Recovery rejects explicitly empty, duplicated, or
out-of-order parent receipt coordinates instead of normalizing committed
non-canonical bytes. Before exposing a recovered correlation, it also requires
that correlation's parent set to match the independently retained ingress
envelope.

Sixth, trusted submission intake commits the canonical retained ingress envelope
in the same transaction as acceptance evidence. Reopening a filesystem WAL can
restore witnessed submission identity, generation, route, payload, and causal
parents without scheduler or contract callbacks. Legacy acceptance records that
lack envelope material remain inspectable, but recovery reports them as
obstructed and the trusted host refuses to claim a complete replay.
Transaction construction rejects any retained envelope whose submission or
canonical-envelope identity disagrees with its acceptance record.
Recovery requires exactly one acceptance frame and at most one retained
envelope frame in each intake transaction. An envelope that admits a Continuum
occurrence is retained as `EINGR003`, which keeps the occurrence key and
applied digest; recovery rebuilds the occurrence admission mapping from it.

Seventh, a scheduler-tick transaction for ticketed runtime ingress retains the
canonical local-commit provenance entry, its exact typed `TickReceipt`, and any
installed-invocation identity attached to the outcome. That identity is a
tagged proposition: the existing legacy Wesley/GraphQL evidence keeps its
byte-stable tag-1 encoding, while tag 2 retains provider package id and exact
reference, operation id and coordinate, Target IR identity, and scheduler rule
id. Provider installation applies the same pure package-reference and
operation/Target-IR structural checks used by retained decoding before changing
any Engine index. Provider proposal construction rejects Echo-reserved
operation ids before installation; retained decoding independently rejects
those ids, empty coordinates, and malformed package or Target IR digests rather
than laundering structurally invalid fields through a valid WAL frame checksum.
Provider evidence does not fabricate a legacy retained-contract coordinate.

Every tick receipt written since #873 also carries an attribution section: one
record per accepted submission the tick decided, in submission order, naming
either the receipt entries that carry its decision or that no rule matched it.
The scheduler seals that section from the tick's own batch and refuses to
commit a tick whose decisions and receipt entries disagree. Every new scheduler
tick's receipt is commit-bound (receipt format 4) and retained as `EPRV0003`,
and the tick is committed with commit hash v3, which hashes the receipt digest:
commit hash → receipt digest → attribution. Two historical formats are read
unchanged and keep commit hash v2: `EPRV0002`, an attributed but unbound
receipt written between attribution and commit binding, and `EPRV0001`, a
legacy receipt with no section. See
[the commit-hash specification](../spec/merkle-commit.md).

Filesystem WAL reopen loads that evidence into a fresh provenance service,
replays the worldline from its deterministic registered boundary, restores
receipt correlations, and only then publishes the reconstructed runtime. The
recovery witness compares global tick, frontier tick, state root, provenance,
receipt, contract evidence, and the app-facing outcome without running the
scheduler or contract handler. A fresh host may then independently reinstall
the same provider package as host configuration; recovered invocation remains
idempotent and does not become duplicate scheduler work. A legacy digest-only
state-delta record is inspectable but obstructs writable startup.
Transaction construction also requires the receipt and correlation to name the
same causal event and the retained state delta to bind that receipt's content
commitment before the transaction can commit.
Legacy singleton scheduler transactions contain exactly one receipt,
correlation, and runtime state-delta frame. Scheduler-owned
executable-operation Action Ticks instead retain exactly one batched Tick
receipt record containing every per-Action decision, one ordered correlation
and typed Action-outcome pair per selected Action, and exactly one runtime state
delta for the whole Tick. Recovery rejects missing, duplicated, reordered,
mixed, or cross-Tick claims rather than selecting whichever frame appears
first.
WAL activation is non-lossy: if the live host contains submissions, staged
ingress, receipt correlations, provenance, pending inbox work, cycle progress,
worldline state, or issued [host sessions](#host-sessions) that recovered WAL
evidence cannot reproduce, activation fails instead of treating process memory
as durable authority.

Eighth, causal-anchor admission has its own admission-kernel authority,
transaction kind, fact record, receipt record, and affected frontier. The
canonical claim contains no receipt identity. Echo derives that identity from
the claim, host support-policy digest, and WAL coordinate, commits the fact and
receipt in one transaction, and recovers only complete, internally consistent
pairs. Uncommitted frames do
not become admitted anchors; malformed payloads, unknown enum codes, trailing
bytes, missing or duplicate required frames, mismatched fact/receipt evidence,
noncanonical frame order, and mismatched WAL coordinates are rejected. The
trusted-host API requires the current logical durable frontier and exact
host-installed root support before invoking this transition, and returns only
after commit.

Ninth, executable-operation installation and commitment use their own
append-only transaction kinds, record kinds, affected frontiers, and
authorities. Runtime-control authority retains the exact canonical operation
package together with its complete package-admission policy. Fresh-host
recovery canonical-decodes the package, recomputes every identity, reconstructs
the policy identity, and runs the same package-admission checks before restoring
the installed operation. It does not resolve or invoke application callbacks.
Execution-kernel authority separately retains one committed typed operation
receipt and its replayable state delta. Recovery requires exactly one of each,
revalidates the receipt's internal result evidence, checks the state delta's
basis, installed-operation rule identity, patch, tick, and state-root
correspondence, and reconstructs the installed and execution indexes
idempotently. Each new transaction kind rejects missing, duplicate, reversed,
or mis-scoped frame/frontier shapes. These records do not make a naked program
digest invocable and do not persist the process-local authority needed to
commit an unretained preparation.

Tenth, canonical executable-operation Actions use the ordinary WAL-backed
submission acknowledgement before execution. A crash after acknowledgement and
before scheduler selection restores accepted pending work. Runtime-owned
admission resolves the exact installed package, but only scheduler Tick
construction invokes private bounded evaluation. Two independent Actions can
produce one composite Tick with one snapshot, one provenance entry, one
frontier advance, per-Action typed outcomes, and one replayable state delta.

The scheduler transaction commits before state, frontier, receipt, or Action
outcome publication. Construction and WAL failures publish none of them. A
typed evaluator obstruction is retained as a lawful no-mutation Tick entry.
Fresh-host recovery binds each Action outcome back to its exact retained
envelope, invocation identity, installed operation, scope, Tick entry,
disposition, blocker set, composite patch, and final state root. Swapped or
misclassified outcome evidence therefore fails closed.

Eleventh, external actions use a separate request, claim, and settlement
protocol under Echo-owned `ExternalActionCoordinator` authority. The canonical
request commits its originating worldline, operation family, input and
settlement schemas, authority scope, exact basis, retained-result and
single-claim budgets, input digest, and reconciliation law. Echo flushes the
request transaction before it can return a claimable token, and flushes the
claim transaction before it can return adapter work authority. The compiler,
provider seam, Ambyte program, and application receive no filesystem, process,
network, or model authority from those values.

The runtime-owned registry decision is bound to the exact request, basis, and
canonical registry-policy digest. Every transition advances an
`ExternalActionIndex` frontier whose before and after roots Echo derives from
the complete lifecycle index through a request-id-keyed sparse Merkle
commitment. Recovery recomputes those roots and rejects caller-selected or
substituted frontier evidence. The live coordinator advances one planned
256-bit Merkle path after each successful commit; it does not replay the full
WAL on every transition. Full reconstruction is reserved for initial and crash
recovery.

An admitted settlement binds the exact request, attempt, adapter, basis,
settlement schema, canonical result bytes, result digest, schema-admission
evidence, and nonzero external evidence. It has one of four explicit outcomes:
`Succeeded`, `Rejected`, `Failed`, or `OutcomeUnknown`. Echo flushes the
settlement before exposing the result to deterministic resumption. Recovery
reconstructs `REQUESTED`, `CLAIMED`, or the exact settled outcome using only
committed records. It rejects missing predecessors, duplicate requests or
claims, conflicting settlements, malformed payloads, wrong schemas, stale
bases, digest substitution, and budget overruns. A recovered claim is a
reconciliation obligation rather than permission to reissue an effect.
Settled replay, including strict filesystem WAL reopen, consumes retained
result bytes without consulting an adapter. Arbitrary recovery reports are
observation-only. Only a coordinator recovered from one fallible local-store
snapshot can reconstruct request tokens, claim grants, or resumable settlement
facts. Raw WAL builders and commit flushes lack its opaque capability, and the
coordinator derives LSN and predecessor coordinates from the validated local
continuation.

The first operation profile independently admits exact compiler-produced Ambyte
Core and Target IR before deriving the generic request. Its capability-rooted
workspace observer receives only a post-claim work grant and an explicit
relative-path set. Successful settlement retains complete path/content bytes
and a basis commitment; operation-specific schema validation runs before the
generic settlement transaction. Replay consumes those retained bytes without
opening the workspace again.

Twelfth, strict filesystem WAL writer authority survives process loss as a
durable, checksummed epoch ledger rather than process memory. Epoch acquisition
is persisted before the store returns authority. Every committed transaction
then advances that epoch's final LSN and commit-digest evidence in the live
store, and explicit closure persists the exact predecessor link. A commit's
durability boundary is the sync of its commit record in the segment: the store
does not rewrite the ledger for each commit. The ledger file is written when
an epoch is acquired or closed. Opening a store reads the ledger and derives
each epoch's final commit from the committed records in the segment; that
reconciliation updates the live view and does not write the file. The ledger retains the active
epoch and only its latest closed predecessor; the trusted successor identity
recursively commits the preceding epoch identity and final commit while older
transactions remain in the WAL. Reopen cost and ledger size therefore remain
bounded, and reconciliation still admits a commit that reached its segment
sync boundary before the ledger snapshot.

The filesystem store holds an operating-system writer lease for the complete
active epoch. A second live process cannot append, close, or replace that
epoch. After process loss releases the lease, the trusted runtime closes the
recovered active epoch under the newly acquired lease and derives a fresh
successor with a monotonic start LSN, new epoch identity, fencing token, and
lease evidence bound to the exact latest predecessor and its final commit.
Duplicate identities, stale or missing predecessor links, reused fencing
evidence, LSN regression, corrupted ledgers, and commits without their epoch
ledger fail closed before append.

The ledger is a file of its own, so it can show that the log lost committed history. Every opening and recovery of a filesystem log, also a read-only one, compares the ledger as it is stored with the log, before anything is written and before the ledger is brought up to the log. The log is refused in three cases, and the log and the ledger stay as they were:

- It ends before the last commit that the ledger records for an epoch: `WalStoreError::LogEndsBeforeRecordedCommit`.
- It holds another commit at that position: `WalStoreError::LogHoldsAnotherCommit`.
- It ends before the start of the newest epoch: `WalStoreError::LogEndsBeforeEpochStart`. An epoch starts right behind the last commit that its opening found. The start is compared only when the ledger records no end for that epoch or for the one before it. A recorded end already shows the loss, and the first epoch of a log found no commit. Behind an epoch that committed nothing only this position is compared and no digest, so other history of the same length is not noticed there.

The first and the third error name both positions. The ledger does not show a loss behind the start of the newest epoch, because it is not written at a commit. If nobody has opened the log since, such a loss goes unnoticed when the log ends at the end of a transaction. [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789) covers that.

A log that reaches further than the ledger opens. The commits that a ledger knows were synced before it was written, so a crash that loses only an unsynced end does not lead to a refusal. Two stores are refused although nobody lost an acknowledged save:

- The sync of a commit failed, a later sync reported success without writing it, and a power loss then removed it. The ledger names that commit, and Echo cannot tell this from a real loss.
- Earlier versions of `acquire_writer_epoch` accepted a start behind the end of the log. If such an epoch follows one that committed nothing, and its own end is not in the ledger, its ledger looks like that of a log which lost its end. The error says so. The runtime of Echo never asked for such a start. An epoch that follows another is refused now if it would start there, with `WalStoreError::WriterEpochStartsBehindLogEnd`.

If such an epoch committed nothing and follows one whose end is in the ledger, the store opens and can be read, but it takes no writer any more. `acquire_fresh_writer_epoch` continues at the wrong start and refuses it with `WalStoreError::WriterEpochStartsBehindLogEnd`, and an earlier start is refused because epochs do not go back. Before, such a store took a writer, and the next save was acknowledged behind a gap and could not be read again. Only a direct caller of the store can have made it.

The store's internal lease guard explicitly attempts to unlock before its file
descriptor closes, both when the store drops and when `close_epoch` releases
the guard after persisting the closed epoch. This avoids extending that owner's
lease merely because another descriptor retains the same open file description,
as can happen between fork and exec. Closing only one descriptor is insufficient
under Rust's [file-lock lifetime contract](https://doc.rust-lang.org/std/fs/struct.File.html#method.unlock).
Drop is a best-effort fallback: it cannot return an unlock error and does not
prove release succeeded after an OS error. A contender must still acquire its
own lock. Explicit fallible release and the broader process-bound ownership
contract remain in [issue #718](https://github.com/flyingrobots/echo/issues/718).

The operating-system lease is the filesystem adapter's exclusion authority.
The persisted fencing, process, host, and lease fields are deterministic
chain-position markers, not ambient PID or machine measurements and not a
second lock. Their distinct values make epoch transitions attributable and
replayable without sampling time, randomness, or global process state. This
generic WAL authority contains no application vocabulary or callback.

## Slot decisions

With `trusted_runtime`, configure the WAL before calling
`TrustedRuntimeHost::stage_slot_candidate`. Supply a host grant and canonical
candidate bytes (at most 1 MiB). Staging is volatile. The first decision
fixes the namespace and root occurrence for the slot graph in that log.
Only one candidate can wait at a time.
A slot decision counts as scheduler progress in `run_until_idle`. The host
checks for ordinary work on the following pass. Until the first committed
graph change, `slot_observe` returns `None`, including after a refusal or
a failed first append.

The next `tick_once` reserves the pass for this candidate. It returns no
worldline steps. Other rewrites wait for another pass. A single
`SchedulerTick` transaction holds one `SlotOutcomeRecorded` frame (35).
The frame retains the candidate bytes, namespace, grant bits in required
support order and canonical outcome. The transaction identity binds the
previous commit and the bound input. The admitted receipt names that
transaction, the candidate digest and the resulting snapshot. A refusal
names the operation and failure code and leaves the graph unchanged.
Both decisions advance the slot outcome frontier.

Read `slot_result` by candidate digest or iterate `slot_receipt_history` in
commit order. Each entry pairs the candidate digest and scheduler transaction
ID with the canonical outcome bytes. Recovery rebuilds this view from the
validated WAL prefix. Slot passes produce no worldline tick receipts.
Retrying a decided candidate leaves the first decision intact and adds no
history entry. After a storage error reopen the log before
retrying. Recovery reconstructs the graph from committed decisions in order,
rechecks the admission against the recorded grant and compares the encoded
outcome, transaction identity and frontier before applying the changes.
An interrupted attempt without a commit marker contributes no decision.

## Boundaries

The WAL belongs to the trusted runtime host. Application-facing code can submit
intents and observe outcomes, but it cannot append WAL records, tick the
scheduler, install packages, stage ticketed ingress, or perform trusted
recovery.

That split matters because an accepted edit is not durable because an editor
buffer says it is dirty, because a file was written to disk, or because a UI
event happened. It is durable because Echo recorded the accepted submission and
later recorded any decided receipt under host-owned WAL authority.

State roots cover reachable WARP state. A detached create-if-absent cell can leave the root unchanged. The retained patch and commit bind that write. Root equality alone is not a complete recovery or no-mutation witness.

Action parent-state validation indexes verification obligations by exact worldline and tick. A first sweep checks receipt and Action basis obligations, including delayed and cross-worldline bases. A second sweep reconstructs composite Tick decisions from their scheduler Tick parents. Ordered cursors reuse verified prefixes within each sweep. Raw retained decision order remains authoritative. Initial-boundary, checkpoint, patch, commit, result, obstruction, and conflict checks remain required.

Each validation call retains one replay cursor per needed worldline and one transient Tick simulation. Replay-patch applications stay within two history sweeps. This bounds repeated prefix work and private snapshot retention; it does not claim linear elapsed time. State hashing and Tick simulation still depend on graph size. Test-only counters measure applied patches and logical retained data without becoming causal authority.

## Host sessions

A trusted host can issue sessions: identities it hands to its callers, for each of them to number its requests in. The log records whom a session was issued to, and that it was issued, confirmed and closed, and nothing else about it. What a session is for is the host's concern. [File aperture](FileAperture.md#identity-and-retries) is the contract that asks for them, and `crates/echo-file-aperture-runtime` issues them for it.

Each change is one `session` entry in an `ExecutableOperationContextRetained` record, in a transaction of its own. The entry holds the identity and the state the session is now in: `issued`, `confirmed` or `closed`. The calls are `issue_host_session`, `confirm_host_session`, `close_host_session`, `host_session_state` and `live_host_sessions` on `TrustedRuntimeHost`.

- **Identity.** It is the owner the session was issued to, and the number of sessions the log had issued to that owner before. A host answers with it only once the entry is synced, so a host that stops before it answers leaves an identity the next host finds issued and does not issue again. An issue that ends in an error names no identity. One log never issues an identity twice. Two logs do, and so does a log restored from an older copy, so a host that can meet either adds a name of its own.
- **Owner.** The host names one when it issues a session: thirty-two bytes, such as a digest of the authority its caller acts under. The log keeps and compares them and reads nothing into them. They are readable in the log, so a secret does not belong there. Each owner has numbers of its own, so none of them tells an owner that another has a session.
- **No worldline semantics.** A change is not graph state. It moves no worldline's coordinate, writes no provenance and schedules nothing. Like every transaction in the log, it does advance the log's causal-history frontier. That is the basis a causal-anchor request names, so a request made on the basis from before the change is refused as stale.
- **No authority.** Naming a session proves nothing about the caller. The host decides who may use, confirm or close one. To keep one owner out of another's sessions, it builds the identity from the owner it knows its caller to be, and not from one the caller states.
- **Bounds.** At most `MAX_LIVE_HOST_SESSIONS`, 1024, are live at once, for all owners together. The log keeps no share for anybody: one owner can take all 1024, and every other owner is then refused until it closes some. An owner that is refused for want of room can also tell that others hold sessions. A host with more than one owner limits each to a share of its own, and nothing in the log does that for it. The file-aperture binding does, with 16 for each authority unless its host says otherwise. That bounds one authority and not how many there are. A closed session takes no place among them. The bound is not one on the log: each change adds a transaction to it, and an entry to the indexes a host keeps of it, for good. A host also keeps one number for each owner that ever had a session. When 1024 are live, the host refuses to issue another. It never closes one to make room: the caller of these methods decides whether one that was never confirmed gives way, and closes it. `live_host_sessions` lists the sessions of all owners in the order the log issued them, also after a restart, so the first one listed that was never confirmed is the oldest.
- **Failures.** `NotRecorded` means that the host read its log again and the change is not in it. `MayBeRecorded` means that it cannot tell, as after a failed sync. The next host to open the log finds the session changed or as it was. After a failed sync every further call, a read too, is answered `Unavailable` until the log is opened again. That answer says nothing of the call that failed.
- **Replacing the log of a live host.** If the log in use issued any session, `enable_runtime_wal` accepts only a log that holds exactly the same ones: the same next number for each owner, and the same live sessions in the same states, each at the same place among all sessions the log ever issued. With another next number the host could issue an identity again, and with another place it could list the sessions in another order than before. So any other log is refused with `RuntimeWalActivationGap::HostSessions`. Where closed sessions stood is compared only through the places of the live ones. It is refused too when the log in use cannot say how its sessions stand, as after a failed sync. A new host has to open that log. A host that is refused keeps the log it has.
- **Recovery.** It applies the rules a live host applies. A log is refused when an entry issues an identity out of order, confirms a session that does not wait for it, closes one that is not live, exceeds the bound, or is of a kind or a state this version does not know. An Echo from before this entry refuses a log that holds one. A session entry without an owner is refused too, as `session entry names no owner`: an earlier version of Echo could write one, and no crate in Echo did. The refusal repairs nothing and changes no transaction the log holds. It comes after recovery has dealt with the end of the log, though: a torn tail behind the last transaction can already be cut off when a host is refused for an entry.

## Inspecting a receipt coordinate

`echo-cli --format json wal submission-posture` projects a matching recovered
receipt into named `receipt_coordinate` fields: its identity digest,
worldline, worldline and global ticks, commit, submission, ticket, and receipt
content digest. The existing `receipt_ref` remains the hex-encoded canonical
coordinate. Both come from the recovered receipt; neither grants admission or
changes history. A coordinate can name a rejected or obstructed decision.
Without a matching receipt, including an envelope conflict, the structured
coordinate is `null`.

The CLI integration tests compare all named fields with a real host-produced
receipt after filesystem recovery and check pending, unknown, conflicting,
rejected, and obstructed postures.

## Recovery Postures

The useful postures are:

| Posture            | Meaning                                                                                                               |
| ------------------ | --------------------------------------------------------------------------------------------------------------------- |
| `not_accepted`     | The intent never reached WAL-backed accepted submission posture.                                                      |
| `accepted_pending` | Accepted-submission evidence was recovered, but no decided receipt was recovered.                                     |
| `decided_applied`  | A recovered receipt says the work applied under named law.                                                            |
| `decided_rejected` | A recovered receipt says the work was rejected or conflicted.                                                         |
| `obstructed`       | Recovery found accepted or decided evidence, but required material or consistency checks obstruct restoring the work. |
| `recovery_faulted` | Required committed WAL evidence or retained material is missing or corrupt.                                           |

External-action recovery has its own narrower lifecycle:

| Posture                    | Meaning                                                                               |
| -------------------------- | ------------------------------------------------------------------------------------- |
| `REQUESTED`                | The request commit exists; no adapter claim is committed.                             |
| `CLAIMED`                  | One bounded claim exists; recovery must reconcile and must not blindly execute again. |
| `SETTLED(SUCCEEDED)`       | The external postcondition was witnessed and admitted.                                |
| `SETTLED(REJECTED)`        | The external system's typed refusal was witnessed and admitted.                       |
| `SETTLED(FAILED)`          | A definite adapter failure was witnessed and admitted.                                |
| `SETTLED(OUTCOME_UNKNOWN)` | The external outcome is ambiguous and remains explicit causal evidence.               |

An app such as `jedit` maps these generic postures into product language
outside Echo. Echo should not grow editor, file, buffer, or dirty-state nouns in
order to explain them.

## What This Means For Editors

For Jim/jedit, "dirty" should not mean "at risk of being lost." It should mean
"not currently materialized to the host file projection." If an edit intent has
received WAL-backed accepted-submission evidence, the edit's identity and
posture belong to recoverable causal history even before the host file is
written. Restoring the editor text still requires retained material, a decided
receipt, or a recovered reading that carries the content needed for the view. If
that content is unavailable, the editor must keep the materialization warning and
surface the recovered obstruction instead of claiming the buffer can be rebuilt
from an ACK alone.

The correct safety gate is therefore not a classic dirty-buffer warning on quit
or file switch. The correct gate is whether the edit crossed the Echo
WAL-backed ACK boundary and whether recovery can later classify it as pending,
decided, rejected, or obstructed. If that boundary is unavailable, the editor
must say so honestly instead of pretending a local buffer is causal history.

Restored submission material alone is not runtime-state replay. For WAL-backed
ticketed transitions, the trusted host now also requires replayable provenance
and the exact tick receipt, then restores the materialized worldline and outcome
before allowing writable startup. That is the causal authority Jim needs for
durable edit history. It is still not complete editor-session restoration:
viewport, cursor, mode, open-buffer topology, and other application projections
must be expressed as admitted application intents and recovered readings rather
than inferred from the text worldline.

## Topology Intents

The same rule applies to topology. A strand fork, braid creation, member weave,
braid settlement, braid collapse, or replica suffix import should not be a
side-channel runtime call. Each one is a topology intent that changes causal
history or the geometry through which causal history is interpreted.

The current braid and strand implementation already has typed strand
construction, braid event logs, settlement provenance entries, retained braid
shells, and replay/audit optics. Topology operations do not currently have
WAL-backed accepted evidence or recoverable WSC-retained material. Echo must not
claim that braid shells and topology indexes have the same explicit
crash-recovery posture as tick receipts. They are causal/provenance entities
with retained replay shapes, not evidence of WAL/WSC topology recovery.

## WAL, Graph Facts, And WSC

WAL bytes are the durable commit authority. WARP graph facts can track WAL
segment evidence, and WSC can serialize graph facts plus WAL references or
bundled WAL material, but neither graph facts nor WSC replace the WAL commit
boundary.

A WAL path is a storage locator, not causal identity. Causal identity comes from
the writer epoch, LSN range, segment digest, commit digest chain, and validated
commit anchors.

Recovery planning records the bootstrap source, optional checkpoint posture,
committed replay suffix, tail posture, recovered index roots, retained-material
posture, and projected evidence posture. A recovery plan may start from a
projected WAL root or storage manifest, but it does not require graph WAL nodes
as recovery input.

Read-only recovery can rebuild durability indexes from committed transactions:
submission posture, receipt/correlation, retained material, materialization
outbox, topology, causal-anchor admissions, and graph/WSC projection posture.
Uncommitted tail frames are reported through tail posture and do not appear in
rebuilt indexes.
Materialization outbox recovery reports typed posture for missing artifacts,
artifact or metadata mismatches, committed observation mismatches, and retained
material unavailability so restart logic can retry, repair, or obstruct without
blindly replaying effects.

The process-kill crashpoint runner exercises the filesystem WAL across real
parent/child process boundaries. A killed child that already committed WAL
material recovers as committed history; a killed child with only uncommitted
frames recovers as tail posture and does not enter accepted or decided history.

The durable vocabulary is precise:

- Records are recorded.
- Transactions are committed.
- Segments are sealed.

Graph facts are projected evidence. WSC carries or references that evidence;
it does not become a second commit authority.

Release-grade durability requires all of the following executable claims:

- Recovery is deterministic from the same committed evidence.
- The defined crashpoint matrix passes.
- Duplicate replay is idempotent.
- Corrupt or incomplete evidence is deterministically rejected.
- Retained evidence survives restart or produces a typed obstruction.
- Required recovery artifacts are emitted by CI.

Filesystem writer takeover acquires the process lease and checks the recovered tail before closing a predecessor epoch. An uncommitted or torn tail refuses takeover until writable recovery reconciles it. Writable recovery rewrites segment files, so it is a write: only the lease tells the tail of a stopped writer from the save of a live one. Nothing removes a record without it. `FilesystemWalStore::recover` and `recover_filesystem_store` only read. Writable recovery is a method of a lease that is held: `FilesystemWriterLease::recover_writable` for a caller without a store, and `HeldWriterLease::recover_writable` for the lease that a store holds. It judges the log itself, so no earlier reading decides what goes. While a writer lives, `FilesystemWriterLease::acquire` is refused with `WalStoreError::WriterEpochLeaseUnavailable`, and so is `truncate_tail_after` of a store that does not hold the lease. A store and a lease open the directory of the log once and work relative to that open directory. A change of the working directory, a retargeted symbolic link or a renamed directory therefore does not lead them to another log. A `segments` directory that is a symbolic link out of the log directory is refused for the same reason. The lease is a lock on the file `writer-epoch.lock`. If that file is moved away, removed or replaced while a writer lives, another writer can get a lease of its own beside it. So a writer checks that the name still leads to the file it locked, and that the scratch directory is still its own, before each write and before each segment that recovery replaces or removes, and once more after the sync that makes a commit durable. If it does not, the write is refused with the same error and the commit is not acknowledged. The scratch directory, `writer-scratch`, is where a writer prepares every file that it puts in place by a rename: a segment that recovery replaces, a new segment, the manifest and the epoch ledger. A segment that recovery removes goes through it too. Whoever takes the lease removes the directory of the earlier holder and makes a new one. The earlier holder has the old one open, and nothing can be made in a removed directory or be renamed out of it or into it. So it cannot start a segment, and cannot replace or remove such a file any more, at whatever step it stalled, also when it had a scratch file of its own and also when its lock file is put back.

**An append has no such step.** A writer that stalls between its check and its append can still write a record behind those of the later writer. That was reproduced. A stray frame makes recovery refuse the log with `LsnContinuityMismatch`, and a stray commit record with `EmptyTransaction`. The stalled writer does not acknowledge its save. But the saves of the later writer cannot be read any more, and while that writer lives on it still acknowledges its next one, which cannot be read either. This needs a lock file that was moved, removed or replaced while its writer lives. So nothing may do that.

**Scratch cleanup requires evidence of ownership.** A writer opens a new `writer-scratch-<number>` directory, creates the empty regular file `.echo-wal-writer-scratch` inside it and renames the directory to `writer-scratch`. A stop before the rename can leave the numbered directory with at most the marker. After the writer stops, the next lease checks the marker and every entry through the open directory before removing files. Only regular files named for the manifest, epoch ledger, segments or removed pieces belong beside the marker. An unmarked directory, even an empty one left by an interrupted cleanup, requires inspection while all writers are stopped.

Legacy segment rewrite directories may contain only the regular file `removed`. An unexpected name, link, special file, nested directory or separate scratch mount prevents cleanup. If a directory cannot be inspected or its mount identity cannot be established, acquisition stops before cleanup. Linux and Android require readable mount IDs in `/proc/self/fdinfo` to distinguish bind mounts. Other platforms compare device numbers. The marker identifies the layout by convention. Anyone who can modify the log can also imitate that layout or change entries between inspection and removal. Keep other writers and administrative changes out of the log during acquisition.

An earlier version ignores `writer-scratch` and does not replace it. So it does not take the lease away from a stalled writer of this version in the way described here. Nor does a lease of this version stop a stalled writer of an earlier one, which prepares its files outside `writer-scratch`.

**The WAL directory is one mount.** No rename leads from one mount to another. A log whose `segments` or `removed` is a mount of its own is refused when the lease is taken, before anything is written. Reading it still works.

The lock binds only writers that take it. A host takes the lease first, runs writable recovery under it, and only then admits its epoch. A host that opens a log held by a live writer is refused at the lease. It modifies nothing and syncs nothing: making a live writer's unsynced records durable is that writer's decision. An empty predecessor leaves its starting LSN unused, so a distinct linked successor may start at that same coordinate; a committed predecessor requires the successor to start after its final LSN, with overflow refused.

### Damage and torn writes

Recovery of a filesystem log reads every segment before it changes anything. It refuses a log that shows damage, and leaves every byte of it in place, whether it reads or writes. The error is `WalStoreError::DamagedSegment`. It names the segment, the offset of the record that shows the damage, and the reason as a `WalSegmentDamage`. Recovery repairs no damage. An operator keeps a copy of the log's directory and restores the segment from a good one.

A record on disk is a magic, a kind, a length, a payload and a BLAKE3 digest. The digest covers the length, but the length is needed to find it. So the digest alone cannot judge a record that seems to reach over the end of the file. Recovery refuses:

- **A record that is no record.** Its magic is wrong, its kind is unknown, or its length is one that no record of its kind has. Every commit has the same length. A frame is never shorter than an empty one, and never longer than a buffer can be.
- **A whole record whose digest does not match**, or that does not decode.
- **An incomplete frame that contradicts itself.** The frame states the length of its payload twice, and its header has a checksum. If the record's length does not follow from either statement, or the checksum fails, the record is damaged. This is how a damaged length of a frame is found when it points past the end.
- **An incomplete record that is not the next one.** The records before it decide its first fields. A frame has this segment and the next LSN, and it continues the open transaction or starts one. A commit names the epoch, the transaction, the positions and the root of the frames before it. Every byte of those fields that is there has to be the expected one. If one is not, records between are missing.
- **An incomplete frame whose own commit follows.** A commit is written behind its frames, so the frame was whole and lost bytes later. The commit counts only if its root covers this frame. A payload that holds the log of another store can hold a commit with the same transaction and LSN, but never one that covers the payload it is in.
- **A frame without a commit, when later history exists** in the same segment or a later segment exists. A later transaction counts too when it has no commit yet: a writer starts one only behind the commit of the one before.
- **Damage at a segment boundary.** Only the last segment can end in a torn write. A segment that ends inside a record while a later one exists, holds a frame written to another segment, or ends before the LSN at which the next one starts is damaged. So is a log that lacks a segment before the last one, or that does not start at its first LSN.

What is left is a torn tail: the last segment ends inside its last record, and nothing above contradicts a write that stopped there. Frames without a commit at the very end belong to the tail too. Writable recovery removes the tail. Read-only recovery reports it. Not everything in an incomplete record is checked. Its payload is not compared with the payload digest in the header, and a part of the record digest is not compared with anything. Damage in those bytes changes no decision, because the record is incomplete with or without it, and it is kept as it was found.

**The removed bytes are kept.** Before a segment is cut, the bytes that will go are written to the directory `removed` beside `segments`. The file `segment-<id>-at-<offset>-<BLAKE3 of the bytes>.bin` holds them unchanged. It is synced, then gets its name, then the directory is synced. Only then is the segment replaced. A stop at any step leaves the bytes in the segment or in that file, and the next recovery finishes the work. A second torn tail gets a file of its own. If the bytes cannot be kept, recovery fails and cuts nothing.

**`log/removed/` is part of the recovery state of this log.** It is not a diagnostic copy. An operation can have been decided and acknowledged before its commit was lost, and then a file there can be the only trace of it. Recovery never deletes from the directory, and nobody else should while the log is in use. Back it up and move it with the segments.

What a deleted file takes with it depends on what was cut:

- **A piece of a submission** can be the only record of the request, its submission ID and its occurrence key. Without the file nothing in the log names the operation. It looks new, and nobody can notice that a file is missing.
- **A piece of a decision**, a Tick, an attempt or a refusal, belongs to a submission that is still in the log. Without the file that submission looks as if no decision was ever begun.
- **A piece that names no operation** is the only sign that something was cut off there.

This log has no record outside those files of what they name. That is a limit of its format, accepted for it by its owner. In a later format the identity of an unresolved operation has to survive without the raw bytes.

**What a host reports.** `TrustedRuntimeWal::unfinished_work` reads the directory and the log when it is called. So every opening reports the pieces of all earlier ones, and a running host reports what it cut off after a failed write. The answer is a `StorageObservation`. `Present` holds the report. `Absent` means that the log and the directory were read and hold nothing of the kind, which a deleted file does not contradict. `Indeterminate` means that they could not be read or understood, that the log lacks its known end, or that storage failed before. It is not an absence.

- **Each piece** has the segment and offset its bytes were cut from, the kinds of its whole records, the kind of the transaction if its first record shows it, and the submissions and occurrence keys they name. A record that was cut names nothing. So a piece that ends inside its first record is reported with no name, and that does not show that no operation was cut off.
- **A piece whose content is not established** is in the report with its place, and names nothing. Its content is `Indeterminate`, with the reason: `NotRead` if the file could not be read, and `NotUnderstood` if its bytes do not have the digest in its name or cannot be decoded. It is `Absent` only if the file was gone when it was read after its name had been listed, and then nobody knows what it named.
- **A file without the name of a piece** changes nothing and is listed on its own. A scratch file that a stop of an earlier version left is one of these, because the segment still held its bytes.
- **A refusal that may have replaced another outcome** is marked, with the two writer epochs and the admission policy. It was made for the request's grant, by a later opening than the one that accepted the submission. The first opening can have decided otherwise and lost that decision. The refusal is evidence and stays in the log.

The report decides nothing. An operation that only a piece names is still taken for a new one, and a submission whose decision is only in a piece is decided again. Holding such work back is [issue #1837](https://github.com/flyingrobots/echo/issues/1837), and the operation that is sent again is [issue #1845](https://github.com/flyingrobots/echo/issues/1845).

**What the segments cannot show.** A log cut inside its last record looks like a write that never finished. A log cut exactly between two records looks like a log that ended there. Either can have lost history that was acknowledged, and recovery opens both. In the first case the rest of the record is in `removed`. A last segment that is gone altogether is not noticed either. Nor is an earlier segment that was cut between two transactions, when the last one is empty or ends before the LSN of its first record. Nor is a lost commit, when all that follows it is the start of a record, a frame or another commit, that ends before its transaction ID. If bytes are missing from the middle of a frame that reaches over the end of the file, its commit is found only if the frame is the last of its transaction and still has its checksum. In the other cases the records behind the gap look like the rest of the payload and go to `removed` with it. Detecting these losses needs evidence outside the lost bytes, which is [issue #1789](https://github.com/flyingrobots/echo/issues/1789). A settlement that is missing after storage was damaged does not show that its operation was never decided.

**A limit chosen on purpose.** After a power loss, some storage can leave a file at its new length with zeros or other old bytes in it. A tail of zeros is refused as damage, and so is a record header with zeros behind it that reach the frame's segment and LSN, although the write may only have been torn. Zeros do not show whether the record was acknowledged, so recovery keeps the evidence and leaves the decision to an operator.

A store appends only to the last segment of a log and refuses the writer lease for an earlier one. Opening a store judges the log before it writes anything. It creates a segment only as the next one, only behind a segment without an uncommitted tail, and only while no other writer holds the lease. An empty log starts at LSN 0. A writer epoch of the runtime, or a first frame, that starts it later is refused with `WalStoreError::EmptyLogStartsAtFirstLsn`, because recovery would take such a log for one that lost its beginning. When a live store recovers, or cuts its uncommitted tail with `truncate_tail_after`, its own segment stays, also when nothing is left in it. So a segment that is missing was lost, and neither an append nor a truncation makes it again.

### Commits on a false application basis

A fixed operation says twice what it read. A write carries the digest of the value it expects, a creation needs its node to be absent, and both carry an application basis that says the same again. The Tick compares both statements with the parent. A request that would commit and whose application basis is false is refused with `PreconditionMismatch`. So this reason now has two meanings: the expected value or the stated one is wrong. The comparison comes after the evaluation, so a request that is wrong in another way as well keeps that reason.

Until [issue #1859](https://github.com/flyingrobots/echo/issues/1859) the Tick compared only the first statement. A request with a false application basis could commit, and then no host opened the log. Recovery opens such a log now. It derives the commit again as it does every other, with the expected value or the absence, the patch, the receipt, the state and all other coordinates of the basis. Only the application basis may be false, only for a fixed operation, and only if the commit rests on its exact parent. The loser of a conflict and a request that an aborted unit held pending are derived the same way.

**What a host reports.** `TrustedRuntimeHost::commits_on_false_basis` has each commit that the opening let in this way: the submission, the decision, the operation, the node, the application basis it stated and the one its parent held. The records stay as they are, so every opening reports them again. A request that lost its conflict changed nothing and is not in the report.

- **The log has no mark for the version that wrote a commit.** So the report does not say that an old version made it, and recovery would also open a later one.
- **An older Echo does not open a log that holds the new refusal.** It derives the request again, finds that it would commit, and sees a disagreement.

## Evidence

Damage, torn writes, kept bytes and what a piece names are witnessed in `crates/warp-core/src/causal_wal_tests/damaged_log_tests.rs`. The report of a running host and of the next ones, and the log that cannot be read after a failed write, are with the runtime witnesses below. The report on a Tick, an attempt and a refusal, and the marked refusals, are in `crates/warp-core/tests/executable_operation_pipeline/unfinished_pieces.rs`. The log in which a damaged length first lost history is the fixture `crates/warp-core/tests/fixtures/causal-wal/three-saves.ecwal`.

The runtime ACK and recovery witnesses live in
`crates/warp-core/tests/trusted_runtime_host_loop_tests.rs`.

The core test names to read first are:

- `batched_submission_makes_every_acceptance_durable_with_one_sync`
- `batched_submission_handles_duplicates_and_an_empty_batch`
- `batched_submission_refused_before_storage_keeps_earlier_intents_and_the_wal`
- `batched_submission_append_failure_fails_closed_until_the_wal_is_reopened`
- `batched_submission_sync_failure_rolls_back_intake_and_fails_closed`
- `runtime_wal_ack_submit_commits_acceptance_before_returning_handle`
- `runtime_wal_ack_path_requires_configured_runtime_wal`
- `runtime_wal_ack_failure_rolls_back_intake_mutation`
- `runtime_wal_ack_tick_commits_receipt_transaction_before_outcome_is_observed`
- `runtime_wal_ack_tick_failure_rolls_back_visible_outcome`
- `runtime_wal_ack_recover_read_only_rebuilds_submission_and_receipt_indexes`
- `runtime_wal_ack_recover_read_only_exposes_recovery_certificate`
- `filesystem_runtime_wal_recovers_receipt_causal_parents_after_host_restart`
- `filesystem_runtime_wal_restores_witnessed_submission_material_after_restart`
- `filesystem_runtime_wal_recovers_replayable_provenance_after_restart`
- `runtime_wal_activation_rejects_process_only_committed_history`
- `submission_acceptance_rejects_mismatched_retained_material`
- `tick_transaction_rejects_mismatched_receipt_correlation`
- `replayable_tick_transaction_rejects_unrelated_state_delta_receipt`

The host-session witnesses live in `crates/warp-core/src/trusted_runtime_host/host_session_tests.rs`, and `host_sessions_leave_every_worldline_where_it_was` is with the runtime witnesses above. Run the first with `cargo test -p warp-core --features trusted_runtime --lib host_session`.

The canonical retained transition codec witnesses live in
`crates/warp-core/tests/provenance_retention_codec_tests.rs`. They cover every
current patch operation and slot variant, exact receipt and contract-evidence
round-trip, all truncation boundaries, trailing bytes, corrupt commitments,
missing receipts, and non-local events.

The causal-anchor WAL codec and recovery witnesses live in
`crates/warp-core/tests/causal_anchor_wal_tests.rs`. They cover stable persisted
codes, committed round-trip, uncommitted-tail invisibility, required-frame
cardinality, truncation, trailing bytes, malformed enum codes, cross-admission
evidence mismatch, and WAL-coordinate binding.

The hook-free executable-operation and filesystem-recovery witnesses live in
`crates/warp-core/tests/executable_operation_pipeline_tests.rs`. They cover
canonical package and invocation admission, authority and budget refusal,
exact-basis noncommit, program-substitution refusal, same-host preparation
authority, typed private-evaluation obstruction, deterministic duplicate-host
results, append-only WAL codes, activation refusal for process-only
installations, accepted-Action recovery, scheduler-owned decided Ticks, and
fresh-host installation and consequence recovery.

The external compiler-to-runtime singleton witness lives in
`xtask/tests/run_edict_operation.rs`. Its checked fixture contains exact package
and verification-report bytes emitted by the compiler build plus the exact
generator-owned manifest, target adapter, and target configuration inputs that
the build consumed. The runtime witness binds the executable-operation subset
of that closure; dormant declarative verifier, compatibility, and conformance
resource references remain Ambyte fixture identities rather than Echo runtime
inputs. Its report retains the input basis and node key, derived worldline and
node identities, accepted submission identity, committed Tick identity, and
typed Receipt identity. The witness proves
accepted-submission durability before acknowledgement, fresh-host recovery of
the installed package and pending Action before scheduler selection,
scheduler-owned evaluation of that recovered work, decided-Tick durability, a
second complete fresh-host recovery, a typed duplicate-create obstruction
without mutation, and recovery refusal when the registered initial state
changes. Duplicate no-mutation evidence consists of equal graph-only
application-state roots and equal typed target-value digests captured before
and after the obstructed Action. WAL frames, Tick history, Receipts, and commit
metadata are excluded from the application-state root because the obstruction
legitimately extends causal history. It uses the strict filesystem adapter and
no native application callback.

Filesystem writer-epoch and external-action process-loss witnesses live in
`crates/warp-core/tests/causal_wal_hardening_tests.rs` and
`crates/warp-core/tests/external_action_protocol_tests.rs`. Read these first:

- `filesystem_writer_lease_refuses_overlap_before_takeover`
- `filesystem_writer_epoch_chain_crosses_independent_processes`
- `fixed_seed_filesystem_writer_epoch_chain_survives_bounded_reopens`
- `filesystem_external_action_lifecycle_crosses_independent_processes`

The last witness uses four independent processes. Three processes durably
record the request, claim, and settlement under successively fenced writer
epochs. The fourth reconstructs and consumes the settled result without
acquiring writer authority, appending a transaction, or reissuing an adapter
effect.

For a successful projected Action, the decided-Tick transaction also retains
the compiler-owned projection identity, output type coordinate, exact canonical
application-result bytes, and their domain-separated result identity. Recovery
deterministically re-evaluates the installed pure-data projection over the
exact application input retained by the original invocation and requires
byte-for-byte equality with that evidence before publishing the Action outcome
or Receipt. This verification performs no native callback and reads no current
application state. Rebound projection artifacts and substituted result bytes
therefore fail closed. An obstructed Action carries no application result.

The Action/Tick witnesses to read first are:

- `accepted_executable_action_recovers_pending_before_scheduler_evaluation`
- `scheduler_commits_two_independent_executable_actions_in_one_durable_tick`
- `scheduler_tick_construction_failure_publishes_no_action_state_or_receipt`
- `scheduler_wal_failure_rolls_back_and_requeues_action`
- `typed_action_obstruction_is_durable_and_contributes_no_mutation`
- `filesystem_wal_recovers_installed_meaning_consequence_and_typed_receipt`

The host surface lives in `crates/warp-core/src/trusted_runtime_host.rs`,
especially `TrustedRuntimeHost`, `TrustedRuntimeApp`, `TrustedRuntimeWal`,
`submit_intent_with_runtime_wal_ack(...)`, `admit_causal_anchor(...)`,
`causal_anchor_by_id(...)`, and `recover_read_only()`.
`TrustedRuntimeHostParts` makes host decomposition identity-preserving:
`into_parts()` and `from_parts(...)` carry WAL, authority, policy, pending
admission, and typed Action outcomes together with runtime, provenance, and
engine ownership.

Related current authority lives in `docs/topics/RuntimeAuthority.md`,
`docs/architecture/continuum-transport.md`, and
`docs/releases/echo-1.0-contract.md`. Live release-hardening work and status
belong in GitHub.

## Current Caveat

The trusted-runtime suite uses both the fast in-memory adapter and the strict
filesystem adapter. Filesystem witnesses now prove accepted-submission,
ticketed-transition, and executable-operation replay across host
reconstruction. The scheduler replayable state-delta path is currently emitted
from ticketed receipt correlations; work committed through lower-level,
non-ticketed scheduler ingress does not yet have the same trusted-host WAL
reconstruction claim. Jim must therefore use a WAL-backed admitted-operation or
application-intent path for user-facing edits and inverses instead of treating
an internal runtime mutation as durable history.

WSC export/import shape, retained reading availability, multi-correlation tick
packing, and complete application-session projection recovery remain separate
gates. None of those gaps permits falling back to process-local undo authority.

`cargo xtask dind` now carries the `dind_durability_convergence_gate` witness
for the joined durability path. The gate commits one filesystem WAL history,
projects it through read-only recovery, imports the same causal evidence through
WSC, reveals retained reading material, and requires all paths to agree on the
same app-facing receipt and bounded reading. Missing CAS support material and
corrupt embedded retained bytes must surface as typed obstruction evidence
rather than a divergent success.

### Release readiness

The WAL's release readiness is tracked on GitHub (#858), not here. No code
checks the readiness gates together; an earlier aggregator only combined
booleans its caller supplied and was removed (#820).

The builders for topology-intent, checkpoint-publication and
materialization-outbox transactions and the strict object-store validators exist only under `test` or `host_test`. They are
fixtures for the hardening tests that prove recovery understands those record
kinds. No production path writes those transactions or uses an object store.
