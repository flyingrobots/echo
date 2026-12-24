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
- **It is consumed in two places before any work is resumed.** The next opening first marks the file as used, in place, and replaces it by one that says "open". Then it admits its writer epoch in the epoch ledger, `writer-epochs.ecwal`, as every opening does today. Both are durable before the host can append anything.
- **It counts only if both files agree.** The file has to say "closed" and carry no mark, and the ledger has to show that no later epoch was ever admitted.

So a loss at the end of the log changes nothing about the consumption. For A to be decided twice, the certificate file has to go back to its state before the mark, and the ledger to the shutdown, together with the end of the log. Both files lie in one directory, so an older state of that directory can bring both back. The mark is there for that case: the old file that comes back says that it was used. That holds on a filesystem that overwrites in place. One that never does can go back as a whole, the mark included (section 8).

```mermaid
stateDiagram-v2
    [*] --> Open1: an opening
    Open1: open, generation n
    Closed: closed, generation n (the certificate)
    Open2: open, generation n + 1
    Open1 --> Closed: normal shutdown
    Closed --> Open2: next opening marks it used and replaces it, before any work
    Open1 --> Open2: next opening after a crash, no certificate
```

### Why there

| Where the certificate and its consumption live                                           | The log loses its end | Log end and certificate file | Log end and ledger  | Log end and the directory that holds both files                                          | Verdict                                                                                                                                         |
| ---------------------------------------------------------------------------------------- | --------------------- | ---------------------------- | ------------------- | ---------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| Records in the log                                                                       | **A decided twice**   | Does not apply               | **A decided twice** | **A decided twice**                                                                      | Rejected. One loss is enough, as the owner showed                                                                                               |
| A file of its own, without a look at the ledger                                          | Safe                  | **A decided twice**          | Safe                | **A decided twice**                                                                      | One old copy of one small file is enough, together with the cut                                                                                 |
| In the epoch ledger, consumed by admitting an epoch                                      | Safe                  | Does not apply               | **A decided twice** | **A decided twice**                                                                      | One atomic step, and no new file. But one old copy of one file is enough again, and it needs a new ledger format that existing logs do not have |
| A file of its own, and the ledger has to agree, without a mark                           | Safe                  | Safe                         | Safe                | **A decided twice**                                                                      | Not enough. One old state of one directory brings both files back                                                                               |
| **A file of its own, marked as used before it is replaced, and the ledger has to agree** | Safe                  | Safe                         | Safe                | Safe on a filesystem that overwrites in place. On another one **A can be decided twice** | **Proposed.** The ledger is written at every opening anyway. The mark costs one more sync when a certificate is used                            |
| Deleting the file instead of marking and replacing it                                    | Safe                  | Safe                         | Safe                | **A decided twice**                                                                      | Not chosen. A deleted file and one that was never written look the same, and the generation is lost                                             |

Consuming the certificate only before the first write, and not at the opening, was considered. It would keep the certificate through an opening that does nothing. But then the ledger could not be the second witness, because it already names a later epoch by then.

## 3. What is bound

The certificate is used only if every row holds. Otherwise nothing is pending because of it, and the report names the first row that failed. If the log ends too early, the whole opening is refused, as described below.

| Binding                   | What the certificate states                                                                                                                                                                  | Checked against                                                                                                                                                                                                                   |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Integrity**             | A digest over its whole content except the mark, with a domain tag. It finds damage. It does not stop somebody who can write to the directory                                                | Its bytes                                                                                                                                                                                                                         |
| **Store**                 | The identity of the store, see below                                                                                                                                                         | `store-identity.ecwal`                                                                                                                                                                                                            |
| **Writer epoch**          | The epoch that shut down                                                                                                                                                                     | The ledger **as stored**: this epoch is its latest closed one, and no epoch is active                                                                                                                                             |
| **Position**              | LSN and digest of the last commit in the log, or that the log is empty                                                                                                                       | The last commit of the scanned log. Nothing may follow it, no torn piece either. If the epoch committed something, the end that the ledger has for it is the same one                                                             |
| **Pending operations**    | For each operation that was accepted and never settled: its submission ID, and the digest of its request                                                                                     | Together with the next row: exactly the submissions that the log holds without a settlement, with the same digests                                                                                                                |
| **Unresolved ones**       | The same for each whole submission without a settlement whose outcome this host does **not** know                                                                                            | As above. They stay uncertain                                                                                                                                                                                                     |
| **Removed pieces**        | The names of all pieces in `log/removed/`. A name holds the segment, the offset and the digest of the piece                                                                                  | Every piece that is there now is listed. One that is not listed means that something ran after the shutdown. A listed one that is gone does not end the certificate. The opening reports it, and the next row keeps what it named |
| **Named only by a piece** | The identities of operations whose own submission was torn, so that only a piece names them: the submission ID, and the operation key and the digest of the request where the piece has them | Nothing. They are unresolved, also if the piece is gone. This list never gives a permission, see below                                                                                                                            |
| **Generation**            | A number that names the shutdown. An opening writes "open" with a number one higher than the file had, and 1 if there was none or it could not be read. The shutdown keeps the number        | Nothing. It is reported, so that a person can tell two shutdowns apart. That a certificate is the current one follows from the ledger, the position and the two lists                                                             |

**Neither the generation nor the epoch proves that a certificate is current.** An epoch identity is computed from the chain before it. If the log and the ledger both go back, the next epoch can get an identity that was used before.

**The ledger is compared as stored.** Today an opening first brings the ledger up to what the log holds (`causal_wal.rs:9142-9147`), and that replaces what the ledger itself said. The comparison comes before that. [flyingrobots/echo#1800](https://github.com/flyingrobots/echo/issues/1800) needs the same order.

**A log that ends too early is refused, and not only its certificate.** If the stored ledger shows an end that the log does not reach, committed history is demonstrably missing. The opening is refused and changes nothing. Going on would overwrite the entry that shows the loss, and a later shutdown could certify new work on top of it. The ledger shows an end in two ways: the recorded end of the latest closed epoch, and the start of the newest epoch, since an epoch starts right behind the last commit it found. If the bindings of integrity, store and epoch hold, a certified position that the log does not reach shows the same. So does another commit at a recorded position. Two tasks share this: [flyingrobots/echo#1800](https://github.com/flyingrobots/echo/issues/1800) adds the refusal for the recorded end of a closed epoch and for the start of the newest one, and this design needs it first. The refusal for the certified position comes with the certificate (section 12).

**A shutdown never turns uncertainty into permission.** If Echo opens after a crash, finds B without a settlement and then shuts down normally, it still does not know whether B was settled before the crash. So B goes into the list of unresolved ones and never into the list of pending ones. An operation is pending for a host only if one of these holds, no unfinished piece of the log names it, it is not on the list of those that only a piece named, and it has no settlement:

- this opening accepted it, which means that its acceptance is a transaction written under the epoch of this opening, or
- the certificate that this opening consumed lists it as pending.

**Sending an unresolved operation again does not clean it.** The log already holds its acceptance, so no new one is written, and the operation keeps the epoch it was accepted under.

This has to be recorded from the first version on, before anything is held back. Otherwise the first shutdowns would certify operations that a crash had made uncertain.

**What a piece in `log/removed/` does to the rule:**

- **It names submissions:** those are unresolved, whenever they were accepted.
- **It names nothing, or its bytes do not match its name:** it can be the settlement of any submission that was accepted before the piece was set aside. All of those without a settlement are unresolved. The exception is one that a used certificate lists as pending, and it holds only for the pieces that the certificate lists: the host that wrote it had applied this rule to them. **It does not hold for a piece that was set aside later.** If that happens before the opening, the certificate is not used at all. If the running host sets a piece aside, that piece can be the settlement of a certified operation too, so the certified ones without a settlement become unresolved like the others. A submission that was accepted later is not affected. If the piece was the start of a submission, nobody can recognise that one when it is sent again (section 8).
- **The directory or a piece cannot be read because of an error:** the opening is refused and has changed nothing. An error does not mean that there are no pieces. At a shutdown it means that there is no certificate.

**Only a file with the name of a piece is one:** `segment-<number>-at-<offset>-<digest>.bin`. A scratch file (`.rewrite-tmp`) is what a stop left while a piece was written. The bytes were still in the log then, and the next recovery sets them aside again. Any other file is not Echo's. Both are left alone, reported, and change nothing.

**Deleting a piece must not make its operation new.** The owner: "Deleting evidence must not silently convert an uncertain operation into a new operation." An operation whose own submission was torn is in neither the pending nor the unresolved list, because the log has no whole submission of it. So the certificate lists such identities on their own:

- **The list goes on from file to file.** "Open n + 1" takes it over in R4a, and the next shutdown adds what newer pieces name. An identity leaves it only by a recorded reconciliation. Otherwise a crash after the next opening would lose it.
- **It counts even if the certificate does not.** It can only make an operation unresolved. So an opening takes it from every `shutdown.ecwal` that is whole and does not name another store, whether that file says "open" or "closed", and is marked or not.
- **What it does not cover:** a piece that disappears before a normal shutdown has listed what it names, and a piece that nobody could read then.

To refuse such an operation when it is sent again is the work of [flyingrobots/echo#1845](https://github.com/flyingrobots/echo/issues/1845).

**A piece that can never be read** would keep the store closed for ever. What a person does then:

1. **Keep the evidence.** Copy the whole directory of the log to other storage, with everything that can still be read. Nothing is deleted or moved out of `removed/`: a piece that is missing would look as if it had never been there.
2. **Open the original** with an explicit statement that names the piece as unreadable. Echo then treats it as one that names nothing, and every opening reports it. If the certificate does not list the name, it is not used. The statement is needed at each opening, and it covers no other piece. **The danger:** if the piece was the torn submission of an operation X, and X is not on the list above, Echo cannot recognise X. X is accepted as new when it is sent again, and can be decided a second time. The person's statement has to say that this is accepted.
3. **If even the names cannot be listed, open a copy instead.** It has the same danger, and needs the same statement. In its `removed/` the person puts a placeholder: a file with the name of a piece, the end of the log as its position, a digest that the certificate does not list, and a sentence about the loss as its content. The bytes do not match the name, so it is a piece that names nothing. The certificate is not used, everything without a settlement is unresolved, and every opening reports the loss for as long as the store exists. `shutdown.ecwal` stays in the copy, because its list still counts. **Once the copy is in use, the original is not opened again.** Both have the same name, and each would go on for itself.

Until [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) reports the pieces, a host does not know whom they name. A log whose `removed` directory holds any piece then gets only unresolved entries.

### What identifies a store in today's log

Nothing does. The epoch identity is derived from the place in the chain, the start position and the epoch before (`causal_wal.rs:9048-9079`), so the first epoch of every store has the same one. Two stores with the same inputs write identical logs and ledgers ([WAL v2, section 3.3](wal-v2-rfc.md#33-what-does-the-commit-digest-cover)). The file aperture has a name for its store, but in its own genesis file, and the log does not know it.

**Proposed: a file `store-identity.ecwal`** beside the ledger, with sixteen bytes that the host gives no other store, and a digest. It is written once, under the lease, and never changed. Section 7 has the step. The host supplies the bytes, because this part of Echo has neither clock nor random source.

- The file aperture passes its `FileApertureIncarnation`. An opening that expects a name and finds another refuses the log.
- A host can name a log that has no name yet, also one that exists already. A host that gives none gets a log that works as today and cannot be certified. Its shutdown closes the epoch, leaves "open n", and reports that there is no certificate because the store has no name. The next opening then treats it like a crash.
- No existing format changes, so existing logs open. They have no certificate and are read as if they had ended in a crash.
- **If the file is established as absent,** no certificate is used at this opening, and the host can give a name again. That happens after the old certificate was consumed, so it cannot count again under the same name.
- **If looking or reading ends in an error, the file is not lost.** The opening is refused and has changed nothing.
- **If its bytes are damaged,** the opening is refused and has changed nothing. A new name is given only after an established absence. A person can move the damaged file out of the directory and keep it. The next opening then finds none, uses no certificate, and the host can give a name again.
- **A copy has the same name,** and so has a restored backup. If both copies of a certified log are opened, each decides the pending work once for itself. WAL v2 has the rule for copies (its decision 13), and today's log cannot see them.

Putting the name into the epoch identity instead would bind every commit to its store. It would also change every digest in the log. WAL v2 does that once, with its lineage.

## 4. Present, Absent, Indeterminate

The owner: "**The inability to establish a fact is not evidence of its absence.**" An observation of storage has three outcomes. "Only the second permits conclusions based on absence."

| Outcome         | The owner's meaning                          | For `shutdown.ecwal`                                                                                                                         | What the opening does                                                                                                                                                                                                                                                                                                                      |
| --------------- | -------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Present`       | The record exists                            | The file was read, its digest is right and its version is known. It says "open" or "closed"                                                  | "Closed" without a mark: checks section 3. "Closed" and marked as used, or with a torn mark: no permission. "Open": the host before ended without a normal shutdown, so no permission                                                                                                                                                      |
| `Absent`        | A successful observation establishes absence | The directory was read without an error and has no such name                                                                                 | No permission. It concludes only that this log has no certificate, and begins with generation 1                                                                                                                                                                                                                                            |
| `Indeterminate` | Storage could not establish either           | **a)** An error while looking or reading. **b)** The bytes were read, and their digest is wrong, they end early, or their version is unknown | No permission in both. **a)** The opening is refused and has changed nothing, so it can be tried again when the storage works. **b)** The opening goes on without a certificate and reports it. Only after every check that can refuse it (R3) is the file renamed to `shutdown-unreadable-<digest of its bytes>.bin` and kept as evidence |

`Absent` and `Indeterminate` give the same permission, which is none, and they are still not the same. If a read error counted as absence, the opening would write "open" over a certificate that may be good, and work that is demonstrably pending would become uncertain for good.

The type is meant for every place where Echo observes storage, as the owner asked:

```rust
pub enum StorageObservation<T> {
    Present(T),
    Absent,
    Indeterminate(StorageObservationFailure),
}
```

[flyingrobots/echo#1842](https://github.com/flyingrobots/echo/issues/1842) needs it for a failed write that is followed by a failed read. Whichever lands first adds it. **Every reader that this design relies on has to return an error as an error:** those of the certificate, of the store's identity, of the ledger, of the segments and of `log/removed/`. None may use `Path::exists`, which answers "no" when it could not look. An unreadable ledger that is taken for a missing one would be no second witness.

## 5. The states of an operation

The owner's definitions, and what establishes each after a restart:

| State            | Meaning                                                             | Established by                                                                                                                                                                 | What Echo does                                                                           |
| ---------------- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- |
| `Pending`        | Accepted, with sufficient evidence that settlement has not occurred | A certificate that was used and lists it, or its acceptance under the epoch of this opening. Section 3 has the exact rule, and section 8 the case in which the second is wrong | Decides it under its original identity                                                   |
| `OutcomeUnknown` | Settlement cannot be established                                    | A request without a settlement and without that evidence. Also an operation that an unfinished piece names, and a refusal that may have replaced an earlier outcome            | Never decides it silently. Keeps its identity and its evidence. Independent work goes on |
| `Committed`      | Successful settlement established                                   | A whole settlement in the log                                                                                                                                                  | Returns that settlement                                                                  |
| `Refused`        | Definitive refusal established                                      | A whole refusal in the log, and no evidence that it may be a second decision                                                                                                   | Returns that refusal                                                                     |

- **A settlement in the log always wins** over any certificate.
- **A certified operation can still be refused.** If the grant changed between the two hosts, the refusal is the first settlement, and it is definitive.
- **An old refusal that may be a second decision** answers `OutcomeUnknown`. The owner: "Preserve the refusal as evidence without asserting it was the original settlement." [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) marks such refusals and [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) answers.

## 6. Shutdown, step by step

The host has generation n open under epoch E1. A was accepted and never decided. All steps up to S6 run under the writer lease. **Before S3 and again before S5 the host checks that the lease is still exclusive,** which means that the name of the lock file still leads to the file it locked. If not, it stops there. "New file" means: write a temporary file, sync it, rename it over the old one, sync the directory. A file is never synced again after a failed sync, but written again as a new one. Each row is a test, with a stop after the step.

| Row    | Step                                                                                                          | What a stop after it leaves                                         | What the next opening concludes about A     |
| ------ | ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- | ------------------------------------------- |
| **S0** | Before the call                                                                                               | "Open n", E1 active                                                 | Unknown                                     |
| **S1** | Take no more work. Refuse the shutdown if any write has an unknown result                                     | The same                                                            | Unknown                                     |
| **S2** | Sync what the log still owes                                                                                  | The same                                                            | Unknown                                     |
| **S3** | Check the lease. Close E1 in the ledger, as a new file. The lease stays                                       | "Open n", E1 closed with its end                                    | Unknown. The file does not say "closed"     |
| **S4** | Write and sync the temporary certificate, with the names of the pieces and the identities that only they name | The same, and a temporary file that nobody reads                    | Unknown                                     |
| **S5** | Check the lease. Rename the file to `shutdown.ecwal`                                                          | A stopped process: "closed n". A power loss: "open n" or "closed n" | With "closed n": pending. Otherwise unknown |
| **S6** | Sync the directory                                                                                            | "Closed n", E1 closed                                               | **Pending**                                 |
| **S7** | Release the lease and report the certificate                                                                  | The same                                                            | **Pending**                                 |

**The certificate is written last,** so it can be there only if all steps before it succeeded. If a step fails, the shutdown returns an error, tries nothing else, and releases the lease.

**Closing the epoch needs a new operation.** Today's `close_epoch` releases the lock when it succeeds (`causal_wal.rs:6778`), so S4 to S6 would run without the lease, and another host could open the log in between. The new one closes the epoch and keeps the lease until S7.

**The last two steps have a failure that cannot be undone.** If the rename in S5 or the sync in S6 reports an error, the caller gets an error, and the next opening can still find a whole certificate. What it says is true, since this host wrote nothing after it, so it may be used. Removing the file again would be one more write on storage that has just failed. A failure before S5 leaves no certificate. The acceptance criterion about a shutdown that failed halfway therefore reads:

> After a shutdown that failed before the certificate was renamed to its place, the operations are not taken for pending. If that rename or the sync of the directory after it reports an error, the shutdown returns an error too. The next opening may then find the whole certificate and use it, because nothing was written after it.

## 7. Opening, step by step

The state is that of S7: "closed n", E1 closed, A pending. Again each row is a test, with a stop after the step.

| Row     | Step                                                                                                                                                                                                                      | What a stop after it leaves                                                                                                                        | What the next opening concludes about A                                                        |
| ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| **R1**  | Take the lease, and sync the segments                                                                                                                                                                                     | "Closed n", E1 closed                                                                                                                              | Pending                                                                                        |
| **R2**  | Read the certificate, the store's identity, the ledger as stored, the log and `log/removed/`. Change nothing. Judge the certificate. Remember the bytes of the ledger and of the certificate file, and the end of the log | The same                                                                                                                                           | Pending                                                                                        |
| **R3**  | Check everything that can refuse this opening: the recovered history, the packages, the genesis, the name that the host expects, and whether the next epoch can be admitted                                               | The same. A refused opening ends here                                                                                                              | Pending                                                                                        |
| **R4a** | Check the lease and what was judged, see below. Write and sync the temporary file "open n + 1", with the list of identities that only pieces name                                                                         | The same, and a temporary file that nobody reads                                                                                                   | Pending                                                                                        |
| **R4b** | Only if the file says "closed": **consume.** Mark it as used, in place, and sync it                                                                                                                                       | A stopped process: "closed n", with the mark whole, torn or missing. After a power loss before the sync the same. After the sync: "closed n", used | Without any of the mark: pending, since nothing was resumed. With a torn or whole one: unknown |
| **R4c** | Rename the temporary file to `shutdown.ecwal`, and sync the directory. A file that could not be understood is set aside first                                                                                             | After a power loss before the sync, "closed n", used, or "open n + 1". Later "open n + 1"                                                          | Unknown                                                                                        |
| **R5a** | Only if the log has a torn tail: set it aside and cut it. A certificate was not used then, because something followed its position                                                                                        | "Open n + 1"                                                                                                                                       | Unknown                                                                                        |
| **R5b** | Only if the store has no name and the host gives one: check the lease, and that there is still no such file. Write `store-identity.ecwal` as a new file                                                                   | "Open n + 1". After a power loss before its last sync, with or without the name                                                                    | Unknown                                                                                        |
| **R6**  | Check the lease and what was judged again. **Consume, second witness:** admit epoch E2 in the ledger, as a new file                                                                                                       | "Open n + 1", E2 active                                                                                                                            | Unknown                                                                                        |
| **R7**  | Check the lease and what was judged once more. Resume. A is pending on this host                                                                                                                                          | The same                                                                                                                                           | Unknown                                                                                        |
| **R8**  | Write the settlement of A and sync it                                                                                                                                                                                     | The same, with A settled in the log                                                                                                                | Settled                                                                                        |
| **R9**  | Acknowledge A                                                                                                                                                                                                             | The same                                                                                                                                           | Settled                                                                                        |

- **If a step from R4a to R7 fails, the opening fails** and nothing is resumed. The next one starts at R1 and writes the files again.
- **The mark** is a field of fixed length in the certificate, outside of the digest over the rest. A new certificate has one fixed value there, and only that value means "not used". The used value differs from it in every byte. So a torn mark, or any other damage to the field, never reads as an unused certificate. If the write damages what lies beside it, the digest is wrong, and the file gives no permission either.
- **Writing in place is allowed for the mark only,** because it can take a permission away and never give one. The host writes it through the file that it opened and judged in R2, and not through the name. A certificate that another host has put there meanwhile is therefore not touched. An opening that finds a file marked already writes the mark again and syncs it, because an earlier sync of it may have failed.
- **The judgement of R2 has to hold until R7.** Suppose H2 judged "closed n", and somebody then moves the lock file. H3 gets a lease of its own, consumes the certificate, commits A and acknowledges it. If H2 went on, `acquire_fresh_writer_epoch` would read the ledger again, take the epoch of H3 for one that a crash had left (`causal_wal.rs:6051-6085`), and H2 would resume A on its old judgement. So before R4a, R4b, R6 and R7 the host checks two things, and fails if one does not hold:
    - **The lease is still exclusive.** The work on the writer lease adds this check to the store.
    - **The ledger, the certificate file and the end of the log are those judged in R2,** apart from what this opening wrote itself. The admission in R6 must not take over an epoch that R2 did not see.

    A check and the rename after it are two steps, and another host could work between them. The checks before R7 find that too, because the lock file is then another one or the log has grown. They miss it only if the lock file was moved away and back and nothing was committed meanwhile, and then nothing was settled either. Nothing may move the lock file of a live log.

    After R7 the protection is the check of the lease before each write, and once more after the sync that makes a commit durable. Without it no settlement is acknowledged.

- **The checks of the epoch move forward too.** `acquire_fresh_writer_epoch` can refuse a log, for example because of its tail, its chain of epochs or its start position. At R6 the certificate would already be used up. So R3 computes the next epoch and runs those checks, for the log as it will be after R5a. After that only failing storage or another writer can stop R6.
- **Today the order is another.** `TrustedRuntimeWal::from_config` cuts a tail and admits the epoch (`trusted_runtime_host.rs:3587-3611`) before `enable_runtime_wal` has checked what it recovered (`trusted_runtime_host.rs:1917-2041`). With that order a host with the wrong configuration would be refused and would still use up the certificate. So the admission moves behind the checks. The store already allows that: it can hold the lease and recover before an epoch is admitted.
- **An older Echo knows nothing of the file.** It opens a certified store, admits its epoch and leaves "closed n" where it is. The certificate is not used after that, because the ledger names a later epoch. But the ledger alone protects the store then, as in the third row of the table in section 2.
- **A host that refuses after the opening** has written nothing, so it closes normally. The file aperture does so when it finds that the log belongs to another genesis.
- **The price:** a stop between R4b and R8 makes A uncertain, also if nothing was decided yet. Nobody can tell those two cases apart later. Work that waits longer, for example for a package, has the same risk until the next normal shutdown.

## 8. What the next opening finds after a loss

**What the design assumes:** a sync that returned success is durable, for a file and for a directory. Every step above rests on that. The rows below go beyond it. Each says what happens if something durable is lost all the same. A device that forgets some of the writes it confirmed is not covered in general, because the result depends on which ones it forgets. On which storage the assumption is justified is the question of [flyingrobots/echo#1841](https://github.com/flyingrobots/echo/issues/1841).

**A failed sync that a later one hides** breaks the assumption without a loss of anything acknowledged. The sync of a commit fails, and the host acknowledges nothing and stops. The next opening still reads the commit from memory. It syncs the segment, and some systems then report a success without writing the bytes. The opening takes the commit for durable, and the ledger names it as an end or a start. After a power loss the commit is gone, and the ledger shows an end that the log does not reach. The opening is refused (section 3), although nothing acknowledged was lost. Echo cannot tell this from a real loss, so the refusal is right, and a person has to decide. [flyingrobots/echo#1841](https://github.com/flyingrobots/echo/issues/1841) has to say on which storage it can happen.

The state before each loss: A was certified as pending in generation n, then committed and acknowledged under E2. The host is not running.

| Row     | What is lost                                                                                                                                                         | What the opening finds                                  | What it concludes about A                                                                                                          |
| ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| **L1**  | The end of the log, back to the shutdown. **The owner's example**                                                                                                    | "Open n + 1", and a ledger that names E2                | Unknown                                                                                                                            |
| **L2**  | L1, and the certificate file is the old one again, with or without its mark                                                                                          | "Closed n" for E1, and a ledger that names E2           | Unknown                                                                                                                            |
| **L3**  | L1, and the ledger is the old one again                                                                                                                              | "Open n + 1", and a ledger that ends with E1            | Unknown                                                                                                                            |
| **L4**  | Only the certificate file is the old one again                                                                                                                       | The log goes on behind the certified position           | Settled, from the log                                                                                                              |
| **L5**  | Only the ledger is the old one again                                                                                                                                 | Commits of an epoch that the ledger does not know       | The opening is refused, as today (`causal_wal.rs:9175-9180`)                                                                       |
| **L6**  | L1, and the certificate file is gone or damaged                                                                                                                      | `Absent` or `Indeterminate`                             | Unknown                                                                                                                            |
| **L7**  | **The end of the log, the ledger back at the shutdown, and the certificate file back before its mark**                                                               | Exactly the store as it was shut down                   | **Pending. A is decided a second time**                                                                                            |
| **L8**  | The end of the log, and the directory of the log is back in its state at the shutdown. Both files were replaced by renames in it, so the old ones come back together | "Closed n", used, and a ledger that ends with E1        | Unknown, because of the mark, on a filesystem that overwrites in place. On another one the mark can go back too, and then it is L7 |
| **L9**  | The end of the log, back to before the shutdown                                                                                                                      | A ledger that shows an end which the log does not reach | The opening is refused, and nothing is changed                                                                                     |
| **L10** | Certified and not opened since: the end of the log, back to before the shutdown                                                                                      | "Closed n" with a position that the log does not reach  | The opening is refused, and nothing is changed                                                                                     |

**L7 is what remains of the consumption.** On a filesystem that overwrites in place it takes three losses that each undo something a sync had confirmed: the end of the log, the entries of the directory, and the mark inside the old file. **On a filesystem that never overwrites in place one event is enough:** it goes back as a whole to an older state, and the log, the directory and the mark go back together. In both cases it can also be a rollback of the whole store from outside: a restored backup or machine image, a copy, or a device that forgets everything it confirmed after some moment. In that last case the owner's example is L7 and not L1. The owner accepted that limit: "We cannot solve that locally". A witness outside the store can show it.

**What the mark does not promise:** the old file has no name any more after R4c, so the system may use its space again. A directory that goes back can then lead to other bytes or to an error. Other bytes fail the digest, and an error refuses the opening. If they are those of another certificate, that one has to pass section 3 like any other.

**A witness in another directory is not proposed.** It would lie on the same device and usually under the same filesystem journal, so a device that forgets confirmed renames in one directory can forget them in the other. The mark covers the case for less.

Three limits are not about the consumption:

- **An operation of which the log has nothing left.** B is accepted, settled and acknowledged, and the host crashes. Then the log loses its end, back to before the submission of B. If B is sent again, this opening accepts it as new, it counts as pending, and it is decided a second time. No certificate is involved. The refusal of section 3 catches this only if the log also lost what lies before the start of the newest epoch. [WAL v2, section 7](wal-v2-rfc.md#an-operation-whose-outcome-is-unknown) has the same limit under "What stays undetected", and with its frontier it needs a second loss.
- **A certificate file, a ledger and a name that all come from another store** pass if that store has the same history up to the certified position. Somebody would have to swap three files, or put the segments of one store beside the files of the other.
- **A removed piece that is deleted or cannot be read.** An operation whose own submission was torn exists only as a piece in `log/removed/`, until a normal shutdown lists its identity. If the piece is deleted before that, or nobody can read it, its operation counts as new when it is sent again. [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) and [flyingrobots/echo#1845](https://github.com/flyingrobots/echo/issues/1845) recognise it as long as the piece is there.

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

| Loss after a consumed certificate                 | What v2 does                                                                                                                                                                                          |
| ------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The end of the log                                | Refuses, because committed history before the frontier is missing. Today's log can only say "unknown", if it lost no more than what came after the shutdown                                           |
| The frontier goes back to "closed", the log stays | The mark in a later record contradicts it, if one was written after a later publication. The ledger contradicts it in any case, as in the next row                                                    |
| Both, and the ledger stays                        | Has to refuse: the ledger names an epoch that the frontier does not know. The RFC does not have that case yet                                                                                         |
| All three                                         | Decided a second time, as here                                                                                                                                                                        |
| The log's end and the root directory              | Decided a second time, if the frontier is only replaced, because the frontier and the ledger lie in one directory. The same mark in the old frontier would prevent it. The RFC does not have that yet |

**Unresolved operations get a record of their own.** The owner ruled for v2: "unresolved operation identity must survive independently of raw fragment retention. Evidence deletion must not silently authorize reconsideration." A proposal for how:

1. Recovery copies the tail and publishes the frontier in the phase "being rewritten". That frontier names the copy by its digest. If the copy is gone before step 2 is done, recovery knows that identities are missing and does not open the store as if there had been none.
2. It cuts the tail, and appends a record that lists the identities the tail named, and says if it named none or could not be read to its end.
3. Only when that record is durable does it publish "open".

So a store that is open always has the identities in its own history, whatever becomes of the copy. A stop in between leaves the phase, and the next recovery repeats the steps. The record is carried forward by checkpoints like the acceptance of any operation, and it ends only with a recorded reconciliation. Its layout is open.

## 11. Tests

Every row of the tables S, R and L is a test. The state after a stop is built by hand from the steps, and the expected conclusion comes from the table and not from the code under test. Rows with a power loss are built with the old and with the new version of each file that was not yet synced. In addition:

- **One test for each binding** of section 3. For another store, another epoch, a log that goes on behind the position, a missing operation, one too many, another request digest and a piece that is not listed, the certificate is not used and the report names the reason. For a log that ends before the position, and for another commit at it, the opening is refused, and every file is as it was.
- **Two hosts.** H2 stops after R2. The lock file is moved, and H3 opens, commits A, acknowledges it and stops. H2 goes on: it fails and decides nothing. The same with the stop after R3. If H2 stops after R4b, R4c or R6, H3 does not take A for pending, and H2 fails too when it goes on. Each case runs once with the moved lock file and once with the first one put back. And a host whose lock file is moved before S3 or S5 leaves no certificate.
- **No other host gets the lease** between S3 and S6.
- **Each failing step** of S2 to S6, R4 and R6, through the fault plan that the store has for tests.
- **Damage:** the certificate cut at every byte, and each byte changed, those of the mark included. Never a permission.
- **The mark:** every part of it written alone, from the first byte to the last but one, reads as "not usable". A second opening after a failed sync writes it again. A host that lost its lease does not mark the certificate of another.
- **An error while reading** the certificate, the store's identity, the ledger, a segment or `log/removed/` refuses the opening. After the error is gone the same certificate is used.
- **A refused epoch:** everything for which the admission can refuse a log refuses it in R3, and the certificate is still there.
- **Pieces:** one that names an operation, one that names nothing and one that does not match its name, each with a submission accepted before and one accepted after it. A piece set aside between the shutdown and the opening, and one set aside by the running host after a certificate was used: in both the certified operation is unresolved. A scratch file and a foreign file change nothing. A piece named as unreadable lets the store open. If the certificate does not list it, no permission follows.
- **A deleted piece:** a piece names an operation whose submission was torn, Echo shuts down normally, and the piece is deleted. The next opening reports that it is gone and still knows the operation as unresolved, also after a crash and another opening. A placeholder is reported at every opening, and the certificate beside it is not used.
- **The store's identity:** absent, damaged and unreadable, and a stop before and after R5b. A host that expects another name is refused in R3, and the certificate is still there. A store without a name shuts down without a certificate.
- **Uncertainty is not washed off:** a crash, then an opening, a normal shutdown and another opening. The operation is still unresolved, also if it was sent again in between.
- **Two shutdowns in a row** with the operation still waiting: it stays pending.
- **A changed grant:** a certified operation that is refused after the restart has that refusal for good.
- **`run-edict-operation`** succeeds, and the certificate survives its refused last opening.

Until flyingrobots/echo#1837 the conclusions are read from the host's report, because the code still decides every request without a settlement.

## 12. The three tasks

Each is at most eight issue hours and safe alone.

| Task                                                                                                 | Content                                                                                                                                                                                                                                                                                                                                                                                                                                               | Needs first                                                                                                                                                                                                                                                               | Safe alone, because                                                                                                  | Issue hours |
| ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- | ----------- |
| [flyingrobots/echo#1847](https://github.com/flyingrobots/echo/issues/1847): **the store's identity** | `store-identity.ecwal` with its reader and writer, and step R5b                                                                                                                                                                                                                                                                                                                                                                                       | The check that the writer lease is still exclusive ([flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788)), and the type for observations of storage ([flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843))                    | No existing file changes, and only the opening reads the identity                                                    | 4           |
| [flyingrobots/echo#1848](https://github.com/flyingrobots/echo/issues/1848): **the files**            | In the store: `shutdown.ecwal` with its reader and writer, the names of the pieces and the identities that only they name, closing an epoch while the lease stays, publishing, judging, marking and consuming, with the checks before S3, S5, R4a, R4b, R6 and R7, and the refusal of a log that does not reach the certified position or has another commit there. Tests for the tables S, R and L, the bindings, damage and two hosts, on the store | [flyingrobots/echo#1847](https://github.com/flyingrobots/echo/issues/1847), and [flyingrobots/echo#1800](https://github.com/flyingrobots/echo/issues/1800), which refuses a log that ends before the end of the latest closed epoch or before the start of the newest one | No host publishes a certificate yet                                                                                  | 8           |
| [flyingrobots/echo#1844](https://github.com/flyingrobots/echo/issues/1844): **the hosts**            | `TrustedRuntimeHost::shutdown`, the lists of pending and unresolved operations, the order of the opening with R3 before the consumption, `RuntimeFileAperture::close`, `run-edict-operation` with `--serve`, and the documentation. Tests with real hosts                                                                                                                                                                                             | [flyingrobots/echo#1848](https://github.com/flyingrobots/echo/issues/1848)                                                                                                                                                                                                | Until [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) the certificate changes no decision | 8           |

[flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) comes after all three.

An opening then replaces one more file, and syncs the mark if it finds a certificate. A shutdown replaces two files. A save costs nothing more.
