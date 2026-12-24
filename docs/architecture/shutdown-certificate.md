<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# A certificate for a normal shutdown

- **Status:** Proposed design. The owner approved the direction and its conditions on 2026-12-23. The mechanism below is a proposal. **Nothing here is implemented.**
- **Describes:** `flyingrobots/echo` at `b2db2dfad`. Line numbers refer to that commit, and `causal_wal.rs` and `trusted_runtime_host.rs` lie in `crates/warp-core/src`.
- **Tracking issue:** [flyingrobots/echo#1844](https://github.com/flyingrobots/echo/issues/1844). [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) comes after it and holds back what no certificate covers. **Until then the certificate changes no decision.**
- **Related:** [Uncertainty is part of the causal state](../invariants/UNCERTAINTY-IS-CAUSAL-STATE.md), [WAL](../topics/WAL.md), [Echo WAL v2](wal-v2-rfc.md)

## 1. The problem

Echo writes an operation in two steps: the request, and later its settlement. After a restart, a request without a settlement can mean two things. Either it was never settled, or it was settled, acknowledged, and the settlement was lost. The log looks the same in both cases, so Echo must not decide the request again.

A normal shutdown can tell the two apart, because the host that stops knows what it never decided. The owner: "**the absence of an event is itself consequential information that must be witnessed.** A clean shutdown is a positive assertion that certain things did _not_ happen."

That statement is true only until Echo runs again. The owner's example of what goes wrong:

1. Echo accepts operation A.
2. It shuts down normally and records that A is pending.
3. It restarts, commits A and acknowledges it.
4. Storage loses everything in the log after the shutdown record.
5. Echo restarts. The old record is at the end of the log again, and says that A was never settled.

Another record in the log that ends the first one does not help: "That invalidation can disappear alongside the subsequent history."

## 2. The proposal

- **The certificate is a file of its own** in the log's directory, `shutdown.ecwal`. It is not a record in the log.
- **It is consumed in two places before any work is resumed.** The next opening first replaces the file by one that says "open". Then it admits its writer epoch in the epoch ledger, `writer-epochs.ecwal`, as every opening does today. Both are durable before the host can append anything.
- **It counts only if both files agree.** The file has to say "closed", and the ledger has to show that no later epoch was ever admitted.

So a loss at the end of the log changes nothing about the consumption. For A to be decided twice, the log, the certificate file and the ledger all have to go back to the shutdown.

```mermaid
stateDiagram-v2
    [*] --> Open1: an opening
    Open1: open, generation n
    Closed: closed, generation n (the certificate)
    Open2: open, generation n + 1
    Open1 --> Closed: normal shutdown
    Closed --> Open2: next opening, before any work
    Open1 --> Open2: next opening after a crash, no certificate
```

### Why there

| Where the certificate and its consumption live             | The log loses its end | The log's end and the certificate file go back | The log's end and the ledger go back | Verdict                                                                                                                                         |
| ---------------------------------------------------------- | --------------------- | ---------------------------------------------- | ------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| Records in the log                                         | **A decided twice**   | Does not apply                                 | **A decided twice**                  | Rejected. One loss is enough, as the owner showed                                                                                               |
| A file of its own, without a look at the ledger            | Safe                  | **A decided twice**                            | Safe                                 | One old copy of one small file is enough, together with the cut                                                                                 |
| In the epoch ledger, consumed by admitting an epoch        | Safe                  | Does not apply                                 | **A decided twice**                  | One atomic step, and no new file. But one old copy of one file is enough again, and it needs a new ledger format that existing logs do not have |
| **A file of its own, and the ledger has to agree**         | Safe                  | Safe                                           | Safe                                 | **Proposed.** The ledger is written at every opening anyway, so the second witness costs nothing                                                |
| Deleting the file instead of replacing it by an "open" one | Safe                  | Safe                                           | Safe                                 | Not chosen. A deleted file and one that was never written look the same, and the generation is lost                                             |

Consuming the certificate only before the first write, and not at the opening, was considered. It would keep the certificate through an opening that does nothing. But then the ledger could not be the second witness, because it already names a later epoch by then.

## 3. What is bound

The certificate is used only if every row holds. Otherwise nothing is pending because of it, and the report names the first row that failed.

| Binding                | What the certificate states                                                                                                                                                           | Checked against                                                                                                                                                       |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Integrity**          | A digest over its whole content, with a domain tag. It finds damage. It does not stop somebody who can write to the directory                                                         | Its bytes                                                                                                                                                             |
| **Store**              | The identity of the store, see below                                                                                                                                                  | `store-identity.ecwal`                                                                                                                                                |
| **Writer epoch**       | The epoch that shut down                                                                                                                                                              | The ledger **as stored**: this epoch is its latest closed one, and no epoch is active                                                                                 |
| **Position**           | LSN and digest of the last commit in the log, or that the log is empty                                                                                                                | The last commit of the scanned log. Nothing may follow it, no torn piece either. If the epoch committed something, the end that the ledger has for it is the same one |
| **Pending operations** | For each operation that was accepted and never settled: its submission ID, and the digest of its request                                                                              | Together with the next row: exactly the submissions that the log holds without a settlement, with the same digests                                                    |
| **Unresolved ones**    | The same for each whole submission without a settlement whose outcome this host does **not** know                                                                                     | As above. They stay uncertain                                                                                                                                         |
| **Generation**         | A number that names the shutdown. An opening writes "open" with a number one higher than the file had, and 1 if there was none or it could not be read. The shutdown keeps the number | The number is reported. The epoch, not the number, is what tells an old certificate from the current one                                                              |

**The ledger is compared as stored.** Today an opening first brings the ledger up to what the log holds (`causal_wal.rs:9142-9147`), and that replaces what the ledger itself said. The comparison comes before that. [flyingrobots/echo#1800](https://github.com/flyingrobots/echo/issues/1800) needs the same order. That issue also refuses a log that ends before the end that the ledger has. Without it such a log opens, and here its certificate is not used.

**A shutdown never turns uncertainty into permission.** If Echo opens after a crash, finds B without a settlement and then shuts down normally, it still does not know whether B was settled before the crash. So B goes into the list of unresolved ones and never into the list of pending ones. An operation is pending for a host only if one of these holds, no unfinished piece of the log names it, and it has no settlement:

- this opening accepted it, or
- the certificate that this opening consumed lists it as pending.

This has to be recorded from the first version on, before anything is held back. Otherwise the first shutdowns would certify operations that a crash had made uncertain. Until [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) reports the pieces, a host does not know whom they name. A log whose `removed` directory holds any piece then gets only unresolved entries.

### What identifies a store in today's log

Nothing does. The epoch identity is derived from the place in the chain, the start position and the epoch before (`causal_wal.rs:9048-9079`), so the first epoch of every store has the same one. Two stores with the same inputs write identical logs and ledgers ([WAL v2, section 3.3](wal-v2-rfc.md#33-what-does-the-commit-digest-cover)). The file aperture has a name for its store, but in its own genesis file, and the log does not know it.

**Proposed: a file `store-identity.ecwal`** beside the ledger, with sixteen bytes that the host gives no other store, and a digest. It is written once, under the lease, and never changed. The host supplies the bytes, because this part of Echo has neither clock nor random source.

- The file aperture passes its `FileApertureIncarnation`. An opening that expects a name and finds another refuses the log.
- A host can name a log that has no name yet, also one that exists already. A host that gives none gets a log that works as today and cannot be certified.
- No existing format changes, so existing logs open. They have no certificate and are read as if they had ended in a crash.
- If the file is lost, a new name can be given. Every older certificate then names another store, which is the safe direction.
- **A copy has the same name,** and so has a restored backup. If both copies of a certified log are opened, each decides the pending work once for itself. WAL v2 has the rule for copies (its decision 13), and today's log cannot see them.

Putting the name into the epoch identity instead would bind every commit to its store. It would also change every digest in the log. WAL v2 does that once, with its lineage.

## 4. Present, Absent, Indeterminate

The owner: "**The inability to establish a fact is not evidence of its absence.**" An observation of storage has three outcomes. "Only the second permits conclusions based on absence."

| Outcome         | The owner's meaning                          | For `shutdown.ecwal`                                                                                                                         | What the opening does                                                                                                                                                                                                                                                      |
| --------------- | -------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Present`       | The record exists                            | The file was read, its digest is right and its version is known. It says "open" or "closed"                                                  | "Closed": checks section 3. "Open": the host before ended without a normal shutdown, so no permission                                                                                                                                                                      |
| `Absent`        | A successful observation establishes absence | The directory was read without an error and has no such name                                                                                 | No permission. It concludes only that this log has no certificate, and begins with generation 1                                                                                                                                                                            |
| `Indeterminate` | Storage could not establish either           | **a)** An error while looking or reading. **b)** The bytes were read, and their digest is wrong, they end early, or their version is unknown | No permission in both. **a)** The opening is refused and has changed nothing, so it can be tried again when the storage works. **b)** The file is renamed to `shutdown-unreadable-<digest of its bytes>.bin` and kept as evidence. Then the opening goes on and reports it |

`Absent` and `Indeterminate` give the same permission, which is none, and they are still not the same. If a read error counted as absence, the opening would write "open" over a certificate that may be good, and work that is demonstrably pending would become uncertain for good.

The type is meant for every place where Echo observes storage, as the owner asked:

```rust
pub enum StorageObservation<T> {
    Present(T),
    Absent,
    Indeterminate(StorageObservationFailure),
}
```

[flyingrobots/echo#1842](https://github.com/flyingrobots/echo/issues/1842) needs it for a failed write that is followed by a failed read. Whichever lands first adds it. **Today's code breaks the rule in the files this design relies on:** the reader of the ledger asks `path.exists()` (`causal_wal.rs:9097`), and that is `false` also after an error. An unreadable ledger is then taken for a missing one. With commits in the log the opening is still refused. The search for segments uses the same call (`causal_wal.rs:5847`, `8740`, `8811`). The change has to correct it at least for the ledger, because the ledger is the second witness.

## 5. The states of an operation

The owner's definitions, and what establishes each after a restart:

| State            | Meaning                                                             | Established by                                                                                                                                                      | What Echo does                                                                           |
| ---------------- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `Pending`        | Accepted, with sufficient evidence that settlement has not occurred | A certificate that was used and lists it, or its acceptance by this opening                                                                                         | Decides it under its original identity                                                   |
| `OutcomeUnknown` | Settlement cannot be established                                    | A request without a settlement and without that evidence. Also an operation that an unfinished piece names, and a refusal that may have replaced an earlier outcome | Never decides it silently. Keeps its identity and its evidence. Independent work goes on |
| `Committed`      | Successful settlement established                                   | A whole settlement in the log                                                                                                                                       | Returns that settlement                                                                  |
| `Refused`        | Definitive refusal established                                      | A whole refusal in the log, and no evidence that it may be a second decision                                                                                        | Returns that refusal                                                                     |

- **A settlement in the log always wins** over any certificate.
- **A certified operation can still be refused.** If the grant changed between the two hosts, the refusal is the first settlement, and it is definitive.
- **An old refusal that may be a second decision** answers `OutcomeUnknown`. The owner: "Preserve the refusal as evidence without asserting it was the original settlement." [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) marks such refusals and [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) answers.

## 6. Shutdown, step by step

The host has generation n open under epoch E1. A was accepted and never decided. All steps run under the writer lease. "New file" means: write a temporary file, sync it, rename it over the old one, sync the directory. A file is never synced again after a failed sync, but written again as a new one. Each row is a test, with a stop after the step.

| Row    | Step                                                                      | What a stop after it leaves                                         | What the next opening concludes about A     |
| ------ | ------------------------------------------------------------------------- | ------------------------------------------------------------------- | ------------------------------------------- |
| **S0** | Before the call                                                           | "Open n", E1 active                                                 | Unknown                                     |
| **S1** | Take no more work. Refuse the shutdown if any write has an unknown result | The same                                                            | Unknown                                     |
| **S2** | Sync what the log still owes                                              | The same                                                            | Unknown                                     |
| **S3** | Close E1 in the ledger, as a new file. The lease stays                    | "Open n", E1 closed with its end                                    | Unknown. The file does not say "closed"     |
| **S4** | Write and sync the temporary certificate                                  | The same, and a temporary file that nobody reads                    | Unknown                                     |
| **S5** | Rename it to `shutdown.ecwal`                                             | A stopped process: "closed n". A power loss: "open n" or "closed n" | With "closed n": pending. Otherwise unknown |
| **S6** | Sync the directory                                                        | "Closed n", E1 closed                                               | **Pending**                                 |
| **S7** | Release the lease and report the certificate                              | The same                                                            | **Pending**                                 |

**The certificate is written last,** so it can be there only if all steps before it succeeded. If a step fails, the shutdown returns an error, tries nothing else, and releases the lease.

**One failure cannot be undone.** If only the sync in S6 fails, the caller gets an error, and the next opening can still find a whole certificate. What it says is true, since this host wrote nothing after it, so it may be used. For every earlier step a failed shutdown leaves no certificate. The acceptance criterion "After a shutdown that failed halfway, the operations are not taken for pending" has to say this. Removing the file again would be one more write on storage that has just failed.

## 7. Opening, step by step

The state is that of S7: "closed n", E1 closed, A pending. Again each row is a test, with a stop after the step.

| Row    | Step                                                                                                                               | What a stop after it leaves                                                          | What the next opening concludes about A                                  |
| ------ | ---------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------ |
| **R1** | Take the lease, and sync the segments                                                                                              | "Closed n", E1 closed                                                                | Pending                                                                  |
| **R2** | Read the certificate, the store's identity, the ledger as stored, and the log. Change nothing. Judge the certificate               | The same                                                                             | Pending                                                                  |
| **R3** | Check everything that can refuse this opening: the recovered history, the packages, the genesis                                    | The same. A refused opening ends here                                                | Pending                                                                  |
| **R4** | **Consume:** write "open n + 1" as a new file                                                                                      | After a power loss before its last sync, the old or the new file. Later "open n + 1" | With the old file: pending, since nothing was resumed. Otherwise unknown |
| **R5** | Only if the log has a torn tail: set it aside and cut it. A certificate was not used then, because something followed its position | "Open n + 1"                                                                         | Unknown                                                                  |
| **R6** | **Consume, second witness:** admit epoch E2 in the ledger, as a new file                                                           | "Open n + 1", E2 active                                                              | Unknown                                                                  |
| **R7** | Resume. A is pending on this host                                                                                                  | The same                                                                             | Unknown                                                                  |
| **R8** | Write the settlement of A and sync it                                                                                              | The same, with A settled in the log                                                  | Settled                                                                  |
| **R9** | Acknowledge A                                                                                                                      | The same                                                                             | Settled                                                                  |

- **If R4 or R6 fails, the opening fails** and nothing is resumed. The next one starts at R1 and writes the files again.
- **Today the order is another.** `TrustedRuntimeWal::from_config` cuts a tail and admits the epoch (`trusted_runtime_host.rs:3587-3611`) before `enable_runtime_wal` has checked what it recovered (`trusted_runtime_host.rs:1917-2041`). With that order a host with the wrong configuration would be refused and would still use up the certificate. So the admission moves behind the checks. The store already allows that: it can hold the lease and recover before an epoch is admitted.
- **A host that refuses after the opening** has written nothing, so it closes normally. The file aperture does so when it finds that the log belongs to another genesis.
- **The price:** a stop between R4 and R8 makes A uncertain, also if nothing was decided yet. Nobody can tell those two cases apart later. Work that waits longer, for example for a package, has the same risk until the next normal shutdown.

## 8. What the next opening finds after a loss

The state before each loss: A was certified as pending in generation n, then committed and acknowledged under E2.

| Row    | What is lost                                                                          | What the opening finds                            | What it concludes about A                                    |
| ------ | ------------------------------------------------------------------------------------- | ------------------------------------------------- | ------------------------------------------------------------ |
| **L1** | The end of the log, back to the shutdown. **The owner's example**                     | "Open n + 1", and a ledger that names E2          | Unknown                                                      |
| **L2** | L1, and the certificate file is the old one again                                     | "Closed n" for E1, and a ledger that names E2     | Unknown                                                      |
| **L3** | L1, and the ledger is the old one again                                               | "Open n + 1", and a ledger that ends with E1      | Unknown                                                      |
| **L4** | Only the certificate file is the old one again                                        | The log goes on behind the certified position     | Settled, from the log                                        |
| **L5** | Only the ledger is the old one again                                                  | Commits of an epoch that the ledger does not know | The opening is refused, as today (`causal_wal.rs:9175-9180`) |
| **L6** | L1, and the certificate file is gone or damaged                                       | `Absent` or `Indeterminate`                       | Unknown                                                      |
| **L7** | **The end of the log, the certificate file and the ledger, all back at the shutdown** | Exactly the store as it was shut down             | **Pending. A is decided a second time**                      |

**L7 is what remains.** It is a rollback of the whole store: a restored backup or machine image, a copy, or a device that forgets everything it confirmed after some moment. In that last case the owner's example is L7 and not L1. The consumption was confirmed as durable before A was resumed, and nothing in the store can show that it was forgotten together with the rest. The owner accepted that limit: "We cannot solve that locally". A witness outside the store can show it.

There is no smaller case in which the consumption is lost and the certificate is not. The consumption lies in two files. If one of them goes back, the other still shows it.

Two limits are not about the consumption:

- **A certificate file, a ledger and a name that all come from another store** pass if that store has the same history up to the certified position. Somebody would have to swap three files.
- **Unfinished pieces.** The certificate covers submissions that are whole in the log. An operation whose own submission was torn exists only as a piece in `log/removed/`. In today's log those pieces are part of the recovery state. If one is deleted, its operation counts as new when it is sent again. [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) and [flyingrobots/echo#1845](https://github.com/flyingrobots/echo/issues/1845) cover that.

## 9. What counts as a normal shutdown

**A normal shutdown is one explicit call that succeeded.** It takes the host by value, so no work can follow:

```rust
impl TrustedRuntimeHost {
    pub fn shutdown(self) -> Result<ShutdownReport, ShutdownError>;
}
```

- **Dropping a host is not a shutdown.** `Drop` cannot report an error and also runs while a panic unwinds. A host that is dropped, killed or taken apart with `into_parts` leaves "open", and the next opening reads that as a crash. Today no host closes its epoch at all: only tests call `close_epoch`.
- **A host that does not know its own state cannot certify.** After a failed sync, or after a write whose result it could not read back, `shutdown` returns an error and writes nothing.
- **What it does not cover:** external actions, which have their own durable records and their own `OutcomeUnknown` ([ADR 0026](../adr/0026-durable-external-action-settlement.md)), and sessions, which are complete transactions already.

| Host                                               | Its normal shutdown                                                                                                                                                                                                                 |
| -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A `TrustedRuntimeHost` with a log on disk          | `shutdown`                                                                                                                                                                                                                          |
| A host whose log is in memory, such as `warp-wasm` | None. Nothing survives, and `shutdown` says that there is nothing to certify                                                                                                                                                        |
| `RuntimeFileAperture`                              | A new `close(self)`. It normally has nothing pending, because each proposal is decided in its call. After a failed write it uses its log no more, and then it closes without a certificate                                          |
| `cargo xtask run-edict-operation`                  | Each of its hosts shuts down explicitly. The first one accepts the Action and certifies it. The second one uses the certificate and commits the Action. `pendingActionRecovered` in its report then means: pending by a certificate |
| `cargo xtask run-edict-operation --serve`          | At the end of its input, and also when it stops because a request was too long. A signal or a kill is a crash. If the shutdown fails, the command says so and exits with an error                                                   |

`--serve` decides each request before it answers, so a normal end usually certifies that nothing waits. If it is killed in the middle of a request, that request has no certificate. After [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) the command no longer completes it when it is sent again.

The last step of `run-edict-operation` opens the log with a changed initial state and expects a refusal. That is the test for R3 in a real command: the certificate of the host before it is still there afterwards.

## 10. What WAL v2 takes over

**The certificate becomes a phase of the frontier.** [The frontier file of v2](wal-v2-rfc.md#5-proposed-format) already names the store, a generation, the writer epoch, and the position and digest of the last commit. It has phases too. A normal shutdown publishes it with a phase "closed". The next opening publishes "open" before it resumes anything, as every opening of v2 has to do anyway. Then `shutdown.ecwal` and `store-identity.ecwal` go away. The lists can be a record in the log, because the permission lies in the frontier and not in the list.

| Loss after a consumed certificate                 | What v2 does                                                                                                                                       |
| ------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| The end of the log                                | Refuses, because committed history before the frontier is missing. Today's log can only say "unknown"                                              |
| The frontier goes back to "closed", the log stays | The mark in a later record contradicts it, if one was written after a later publication. The ledger contradicts it in any case, as in the next row |
| Both, and the ledger stays                        | Has to refuse: the ledger names an epoch that the frontier does not know. The RFC does not have that case yet                                      |
| All three                                         | The rollback of the whole store, as here                                                                                                           |

**Unresolved operations get a record of their own.** The owner ruled for v2: "unresolved operation identity must survive independently of raw fragment retention. Evidence deletion must not silently authorize reconsideration." A proposal for how:

1. Recovery copies the tail and publishes the frontier in the phase "being rewritten". That frontier names the copy by its digest. If the copy is gone before step 2 is done, recovery knows that identities are missing and does not open the store as if there had been none.
2. It cuts the tail, and appends a record that lists the identities the tail named, and says if it named none or could not be read to its end.
3. Only when that record is durable does it publish "open".

So a store that is open always has the identities in its own history, whatever becomes of the copy. A stop in between leaves the phase, and the next recovery repeats the steps. The record is carried forward by checkpoints like the acceptance of any operation, and it ends only with a recorded reconciliation. Its layout is open.

## 11. Tests

Every row of the tables S, R and L is a test. The state after a stop is built by hand from the steps, and the expected conclusion comes from the table and not from the code under test. Rows with a power loss are built with the old and with the new version of each file that was not yet synced. In addition:

- **One test for each binding** of section 3: another store, another epoch, another position, another digest, a missing operation, one too many, and another request digest. In each the certificate is not used, and the report names the reason.
- **Each failing step** of S2 to S6, R4 and R6, through the fault plan that the store has for tests.
- **Damage:** the certificate cut at every byte, and each byte changed. Never a permission.
- **An error while reading** refuses the opening, and after the error is gone the same certificate is used.
- **Uncertainty is not washed off:** a crash, then an opening, a normal shutdown and another opening. The operation is still unresolved.
- **Two shutdowns in a row** with the operation still waiting: it stays pending.
- **A changed grant:** a certified operation that is refused after the restart has that refusal for good.
- **`run-edict-operation`** succeeds, and the certificate survives its refused last opening.

Until flyingrobots/echo#1837 the conclusions are read from the host's report, because the code still decides every request without a settlement.

## 12. Size

It is more than the eight hours of the issue. A split into two changes, each safe alone:

| Change           | Content                                                                                                                                                     | Issue hours |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------- |
| **1. The file**  | The two files, `StorageObservation`, the order of the opening, publishing and consuming, and the tables S, R and L on the store                             | 8           |
| **2. The hosts** | `TrustedRuntimeHost::shutdown`, which operation is pending and which unresolved, `RuntimeFileAperture::close`, `run-edict-operation`, and the documentation | 6           |

An opening then replaces one more file, and a shutdown replaces two. A save costs nothing more.
