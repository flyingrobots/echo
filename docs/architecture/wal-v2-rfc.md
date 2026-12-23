<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Echo WAL v2, or what recovery may safely forget

- **Status:** Proposed, for the owner's review. Nothing here is implemented, and this page changes neither the format nor the behavior of Echo.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`. Every line number below refers to that commit.
- **Tracking issue:** [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)
- **Related:** [WAL](../topics/WAL.md), [Batched strict submission](batched-strict-submission.md), [the failure model](wal-v2-model/README.md), and the repair of today's recovery, [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788)

## 1. What is asked

Echo acknowledges a save once its commit record is synced. Nothing outside the log records how far the acknowledged history reached. If the end of the log is lost later, recovery cannot tell that loss from a write that never finished.

This RFC asks the owner to approve three things in principle: records whose length can be checked before it is used, a durable lower bound on committed history that is published before an acknowledgement, and a recovery that inspects, plans and changes a store in separate steps. Section 11 lists the decisions it needs.

Two rules of the owner govern all of it:

> Recovery must never silently discard acknowledged history. When the surviving evidence cannot establish whether destructive recovery is safe, preserve the evidence and report uncertainty.
>
> A missing settlement following storage damage must never authorize reconsideration as a new operation.

## 2. The smallest case

A commit record has 269 bytes: 17 of envelope, 220 of payload and a digest of 32 ([causal_wal.rs:11479-11494](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L11479-L11494), [causal_wal.rs:11527-11534](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L11527-L11534)). Flip the lowest bit of its stored length and the reader expects 221 bytes of payload. It asks for byte 270, meets the end of the file, and calls the tail torn before it checks the digest ([causal_wal.rs:8354-8368](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L8354-L8368)). Every byte of the commit is still there. If this was the last record, no later record can contradict the reading.

Of the 64 bits of that length, 59 end this way. A throwaway test flipped each bit in a real log of the file aperture: 59 were reported as a torn tail, five were refused and none passed. [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788) repairs this in today's format.

Now remove the whole record. The rest is a well-formed log, exactly what a writer leaves that never wrote the commit. A better record format cannot help, because the record is gone. Only evidence kept outside those bytes can.

## 3. What Echo has today

The results marked "observed" come from a throwaway test against `b8468ab7b` that drove the file aperture on a real directory. It is not part of the repository.

### 3.1 Which existing evidence could contradict a shortened log?

| Evidence            | Where it lives                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Can it contradict a shorter log?                                                                                                                                                                                                                                                   |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Commit anchors      | Computed from the scanned commits at each projection ([causal_wal.rs:5318-5340](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L5318-L5340)). Not stored on their own                                                                                                                                                                                                                                                                                                                   | No. They repeat what the log says. An anchor copied out earlier could                                                                                                                                                                                                              |
| Checkpoints         | A file of their own, with the last included LSN and commit digest ([causal_wal.rs:3923](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L3923), [causal_wal.rs:9524-9563](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L9524-L9563)). No production code writes one                                                                                                                                             | In principle. Validation calls a checkpoint invalid when it lies beyond the log ([causal_wal.rs:10150-10176](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L10150-L10176)), and says nothing about the log |
| Manifest            | A file with the last committed LSN, commit digest and segment count ([causal_wal.rs:1747-1758](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L1747-L1758), [causal_wal.rs:6658](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L6658)). No production code publishes one                                                                                                                                        | Yes, where one exists ([causal_wal.rs:6849-6891](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L6849-L6891)). Writable recovery does not read it                                                           |
| Writer epoch ledger | `writer-epochs.ecwal`, replaced atomically when an epoch is acquired or closed ([causal_wal.rs:5994-6117](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L5994-L6117), [causal_wal.rs:6694-6719](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L6694-L6719), [causal_wal.rs:8977](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L8977)) | For the previous epoch only: it holds that epoch's last LSN and digest. For the active epoch it holds neither                                                                                                                                                                      |
| Receipts            | With the caller                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Only through Echo's own index of the worldline. They name no WAL commit (section 3.4)                                                                                                                                                                                              |

The ledger is the one case where evidence exists and is thrown away. Opening a store reads the ledger and at once reconciles it with the segments ([causal_wal.rs:5850-5853](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L5850-L5853)). Reconciliation raises a stored end that lies behind the log and never notices one that lies ahead of it ([causal_wal.rs:8995-9040](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L8995-L9040)).

Observed: the ledger said that the previous epoch ended at LSN 21, and the log was cut to end at LSN 14. The scan was clean and the store opened with less history. Opening replaced the ledger, and since only one closed epoch is kept ([causal_wal.rs:75](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L75), [causal_wal.rs:5961](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L5961)), the entry that proved the loss was gone. The next save was acknowledged at LSN 22, behind a gap. The opening after that failed with `LsnContinuityMismatch`, so a save acknowledged after the damage became unreachable too.

This needs no new format to fix. Comparing the stored ends with the scan before reconciling would have refused. It is not in the scope that [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788) states today.

### 3.2 In what order do the writes of a commit happen?

For one transaction ([causal_wal.rs:6200-6319](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L6200-L6319)):

1. Its frames are appended to the segment. No sync.
2. Its commit record is appended, and the segment is synced ([causal_wal.rs:8273-8293](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L8273-L8293)).
3. The end of the epoch is raised in memory. The ledger file is not written.
4. The runtime publishes its state, and the caller is answered.

For a group of submissions ([trusted_runtime_host.rs:10370](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L10370)), steps 1 and 2 are repeated without a sync, one sync covers all of them ([causal_wal.rs:6344-6371](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L6344-L6371)), and then all are acknowledged. A scheduler pass on a filesystem store writes one transaction with its own sync, and refuses to write more than one ([trusted_runtime_host.rs:2952-2966](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L2952-L2966)).

A file save therefore makes two commits and two syncs today: the submission, then its tick. The host always writes to segment 1 ([trusted_runtime_host.rs:3619](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L3619)), and `rotate_segment` has no production caller.

### 3.3 What does the commit digest cover?

It covers a domain tag, the writer epoch, the transaction and its kind, the first and last LSN, the record count, the records root, the root of the affected frontiers, the digest of the previous commit, the durability mode and the schema version ([causal_wal.rs:1086-1101](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L1086-L1101)). The records root covers the digest of each frame ([causal_wal.rs:11106](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L11106)), and a frame digest covers the frame's header and payload ([causal_wal.rs:1014-1022](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L1014-L1022)).

So one digest pins its transaction and, through the previous digest, all commits before it. Whoever holds the digest can check an offered copy of the transaction, whoever offers it. To check an older transaction, the commit records in between are needed as well.

There are three limits:

- **Recovery does not check the chain.** It checks each transaction by itself and the order of the LSNs ([causal_wal.rs:9148-9189](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L9148-L9189)), but never compares a commit with the digest of the one before it. The import of a WSC store at least compares where each segment starts and ends ([store.rs:3794-3803](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/wsc/store.rs#L3794-L3803)). Observed: in a log of seven transactions, with any one of the first six commit records taken out, the scan was clean and reported six transactions. The file aperture refused those logs through other checks.
- **It names no store.** The chain starts at a constant ([trusted_runtime_host.rs:5259-5267](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L5259-L5267)). Observed: two new stores given the same inputs wrote identical logs and ledgers, so their digests are equal.
- **Its frontier rows are not stored**, only their root ([causal_wal.rs:11116](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L11116)).

### 3.4 What does a caller hold after a save?

A `FileContentIntentReceipt` ([aperture/lib.rs:1005-1024](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture/src/lib.rs#L1005-L1024)). Its runtime evidence holds a receipt digest, the submission, a commit identity, two state roots and a tick ([evidence.rs:226-245](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture/src/evidence.rs#L226-L245), [aperture.rs:365-373](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture-runtime/src/aperture.rs#L365-L373)). The commit is the worldline commit of the tick ([runtime.rs:327-335](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture-runtime/src/runtime.rs#L327-L335)), described in [the Merkle commit specification](../spec/merkle-commit.md). It is not the WAL commit digest. Observed: neither the receipt digest nor the commit of any receipt equalled any WAL commit digest in the log. The worldline commit does occur inside the payload of the tick's transaction, so a receipt can be matched against a log that still has it, but cannot be checked against the chain.

Nothing is signed. Echo has no signing dependency, and no store or issuer is named. The append returns the WAL commit to the host ([trusted_runtime_host.rs:4477-4518](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L4477-L4518)), and the host drops it. Causal anchor admission is the exception: it hands the WAL commit digest and LSN to its caller ([trusted_runtime_host.rs:4806-4812](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L4806-L4812)).

A usable statement of a commit would need: the WAL commit digest and LSN of the settling transaction, the identity of the store and its lineage, the durability that was reached, issue only after the frontier of section 5 is durable, and authentication by a named key.

### 3.5 Could the same bytes be written again?

Partly. Observed: a store reopened after the end of its log was cut, and given the same intent again, wrote equal payloads. With the original epoch and previous digest put back into the frames, their digests and the commit digest came out equal too. After scheduler passes that committed nothing, the payloads differed.

There is no clock and no random source in this path. These parts do not follow from the intent and the state it is applied to:

- the writer epoch, which depends on how often the store was opened ([causal_wal.rs:8906-8937](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L8906-L8937));
- the segment, the LSNs and the digests of the previous frame and commit, which depend on position;
- the global tick, which counts passes that committed nothing and is not in the log itself ([coordinator.rs:6401](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/coordinator.rs#L6401));
- the sequence number of the action attempt, which advances before the write and is not taken back ([trusted_runtime_host.rs:2848-2851](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L2848-L2851));
- the generation of the submission and whether it was a duplicate, which the acceptance digest covers ([trusted_runtime_host.rs:10680](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L10680));
- which submissions share a tick.

A witness that wants the same bytes back should keep the transaction's records. The alternative is to keep the intent, the state it applied to and all of the values above, and to have the same operation package and policy installed.

## 4. Which losses are seen

"Refuse" means: name the segment, the offset and the reason, and change no byte. "Today" is `b8468ab7b`, without the repair of [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788).

| Loss                                                                  | Today                                                                                                                                       | With this proposal                                                                                              |
| --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Cut inside a record, never acknowledged                               | Seen as a torn tail and removed                                                                                                             | Seen, and shown by the frontier to be past the acknowledged history. Preserved, then repaired as section 7 says |
| Cut inside a record, acknowledged                                     | Not told apart from the row above. Removed                                                                                                  | Refused: the frontier is not reached                                                                            |
| Cut at the end of a record, acknowledged                              | Not seen in the active epoch. In an earlier epoch the ledger contradicts it, and the contradiction is overwritten                           | Refused: the frontier is not reached                                                                            |
| Damaged record, length intact                                         | Refused by its digest                                                                                                                       | Refused                                                                                                         |
| Damaged length                                                        | Taken for a torn tail if it points past the end, otherwise refused                                                                          | Refused by the header's own check                                                                               |
| Missing commit record in the middle                                   | Not seen by the scan. The file aperture refused in the cases tried                                                                          | Refused by the chain                                                                                            |
| Missing last commit record, acknowledged                              | Its frames are removed as a tail. Observed: the pending submission was then **decided again**, against the second rule in section 1         | Refused: the frontier is not reached                                                                            |
| Incomplete commit record at the end of a segment that is not the last | Observed on a log split by hand: read-only recovery reports a tail, writable recovery rewrites that segment without a committed transaction | Refused                                                                                                         |
| Log and frontier rolled back together                                 | Not seen                                                                                                                                    | **Not seen.** Only evidence outside the store can show it                                                       |

## 5. Proposed format

The semantic frame and commit records stay as they are where possible. Exact offsets and test vectors are fixed only after a prototype has been reviewed.

- **Header.** A fixed header binds the magic, the kind, the store, the segment, the offset, a sequence number and the payload length, and has its own check. The whole header is checked before the length is used. Kinds, sizes and sums that cannot be are refused.
- **Body.** The encoded frame or commit. Reading checks inner lengths, the transaction, the records root, the frontier root and **the previous commit digest**.
- **Trailer.** The length again, an end mark, and a digest over header, body and trailer. A backward scan may use it to locate damage. It never justifies skipping damaged bytes.
- **Frontier.** One small named file that says how far committed history certainly reached: store, generation, writer epoch, segment, end offset, last LSN, commit digest, the start of the retained chain, and the checkpoint that stands for anything before it. It has its own check. A new store writes an empty frontier before it accepts work, so a missing frontier never means an empty store.

The store identity has to enter the frame header, so that the commit digest covers it through the records root. Without that, a statement about one store fits any store with the same inputs.

The frontier is kept apart from the epoch ledger, which is written when an epoch changes and not when a commit happens. Extending the ledger instead is possible. It would then be replaced at each acknowledgement, with the same steps and cost.

An append-only file of bounds would save one sync. But a crash can tear its last entry, and later damage to an acknowledged entry looks the same. That is the problem of section 2 again, so this RFC does not propose it.

## 6. The order of an acknowledgement

```mermaid
sequenceDiagram
    participant C as Callers
    participant W as Writer
    participant S as Segments
    participant F as Frontier
    C->>W: one intent, or a group
    W->>S: append frames and commits
    W->>S: sync each segment, and the directory if a segment is new
    W->>F: write a temporary frontier and sync it
    W->>F: rename it over the frontier
    W->>F: sync the directory
    W-->>C: acknowledge every commit the frontier covers
```

All of it happens under the exclusive writer lease. One publication covers a group, so a group costs one round of syncs however many commits it holds. No member is acknowledged before the publication, and a group whose publication failed is uncertain for every caller in it.

**A crash may leave unsynced writes in any order.** The model finds two consequences:

- When a group crosses into a new segment, the first segment has to be synced before anything is written to the second. Otherwise a crash alone can leave the second commit without the first.
- Within one segment, the later commit of a group can survive while bytes of the earlier one do not. Recovery refuses such a log although nothing was damaged and nothing acknowledged was lost. A sync between the commits avoids it and gives up the gain of the group. Section 7 proposes to accept the state and offer a repair, since the frontier shows that all of it is unacknowledged.

**A failed write or sync freezes the writer.** The result is reported as uncertain, and the operations stay pending. A successful read afterwards proves nothing, because it may come from a cache. Before the store takes new work, the selected history and the frontier are verified and synced again.

### What it costs

The program [measure_sync.py](wal-v2-model/measure_sync.py) times only the storage steps, without Echo, in three runs of 300 rounds each on one Apple M1 Pro with macOS 26.7.3, under heavy load from other work. It uses `F_FULLFSYNC`, as Rust's `sync_all` does there. The figures are medians in milliseconds.

| Steps                                           | Run 1 | Run 2 | Run 3 |
| ----------------------------------------------- | ----: | ----: | ----: |
| Append and sync, as today                       |   8.5 |   5.4 |   5.2 |
| The same, and an append to a second file        |  17.6 |  12.6 |  10.5 |
| The same as the first, and replace a frontier   |  29.7 |  19.9 |  16.3 |
| Eight commits, one sync, and replace a frontier |  40.0 |  25.2 |  19.0 |

Replacing a frontier took between three and four times as long as today's single sync. A file save makes two commits, so it would pay this twice unless both are covered by one publication. These numbers say nothing about other machines or filesystems, and the latency of a save in Echo with a frontier is **not measured**.

## 7. Recovery in separate steps

```mermaid
flowchart TD
    I[Inspect: read all evidence, change nothing] --> C{Classify}
    C -->|history ends at the frontier| O[Open]
    C -->|complete commits beyond it| P[Reconcile: publish them, then open]
    C -->|incomplete bytes beyond it| R[Preserve and plan a repair]
    C -->|frontier not reached, or a contradiction| X[Refuse]
    R --> A{Authorized?}
    A -->|no| K[Stay closed, all bytes kept]
    A -->|yes| E[Check the inputs again, copy, then change]
    E --> V[Verify by a new inspection]
```

1. **Inspect.** Take the writer lease, read the frontier, the ledger and every segment, and write nothing. Read-only inspection gives the same answer. Nothing is reconciled before it was compared.
2. **Classify.** The table below gives the decision, with separate reasons for evidence that contradicts and evidence that is missing.
3. **Plan.** A repair is a value that names the exact inputs by digest, what would be removed and where the copy goes. Making a plan changes nothing.
4. **Authorize.** Opening and reconciling need no approval, because they remove nothing. Who may approve a repair is open (section 11).
5. **Execute.** Compare the inputs with the plan under the same lease. If anything changed, the plan is void. Keep the original bytes durably before removing any.
6. **Verify.** Inspect again, from the start.

| Observation                                                                  | Decision                                                                                                      |
| ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Frontier missing, damaged or of another store                                | Refuse                                                                                                        |
| History missing or damaged at or before the frontier                         | Refuse, and name the first commit that is missing                                                             |
| The verified chain ends at the frontier                                      | Open                                                                                                          |
| Complete, valid commits beyond the frontier                                  | Reconcile: keep them, publish them, and only then show their decisions. Their intents are not submitted again |
| Incomplete bytes at the end, beyond the frontier                             | Preserve. A repair may be planned                                                                             |
| A complete record beyond the frontier that is invalid, or bytes behind a gap | Refuse. A repair may be planned, since the frontier shows that nothing acknowledged lies there                |
| The ledger or a checkpoint contradicts the log                               | Refuse                                                                                                        |

The frontier is a lower bound. A crash can come after the publication and before the answer, so an unanswered operation may well be settled. Asking again with the same operation returns the original settlement. When evidence is missing after damage, the answer is that the outcome is unknown, and never that the operation is new.

**Later work.** Rotation has to make the new segment and its directory entry durable before the frontier enters it. Reclaiming old segments needs a verified checkpoint at the exact cut, then a frontier that names the new start, and only then the removal. An older checkpoint never lowers the frontier. Echo has no production caller for rotation or checkpoints, so neither is needed for a first version.

## 8. Existing logs

Echo supports one version of each format (`AGENTS.md`, "One Current Version"), and the owner confirmed on 2026-10-19 that no saved histories have to be preserved. So the format is replaced: Echo no longer opens a log of today's format, says so by name, and leaves its bytes alone. There is no reader for both.

If a log has to be kept after all, a separate tool converts it into a new store. The tool cannot prove that the old log is complete. It records that the owner accepted the verified history as the starting point, and leaves the old log unchanged.

## 9. The limits of detecting a rollback

The frontier lies in the same store as the log. A restored backup, a restored machine image or a storage device that forgets both leaves a consistent older store, and recovery opens it. No check inside the store can see that. "Open" means that the local evidence agrees with itself, not that nothing is missing.

**What receipts as witnesses need from this format.** [Witnessed commitments](witnessed-commitments-rfc.md) proposes how statements held outside Echo show such a loss, and [Causal reconstruction](causal-reconstruction-rfc.md) how several witnesses help to rebuild it. From this format it needs four things: a commit digest that names its store and pins all earlier history, that digest and its LSN handed to the caller, a statement made only after the frontier is durable, and records that can be checked against the digest whoever supplies them.

## 10. The failure model

[The model](wal-v2-model/README.md) builds 1779 small stores with a known history and runs a recovery like the one in section 7 twice on each. It covers every cut and every step from the first write to the acknowledgement for one commit, the crash states after each step for a group of two commits in one and in two segments, and losses after the acknowledgement, also in a segment that is not the last. Expected decisions are written where the cases are built.

Axio's evaluator turns the comparison into a receipt over six obligations: the list of cases, their bytes, the decisions, what refusals left in place, the acknowledged history, and a second attempt. Thirteen controls show that the receipts tell a removed case, a wrong decision, changed evidence and a missing observation apart. Seven orders of the storage steps are tried as well, and the five that are unsafe or lead to a refusal after a crash alone are found.

The model encodes no byte of Echo and writes nothing to storage. It tests the rules of section 7, not an implementation. Axio judges the claims of a trusted adapter and never reads a log.

Before v2 is switched on, the same cases have to run against Echo's own recovery with real files, together with stopped processes and a virtual machine that loses power, several epochs, and a second failure during a repair. Axio stays an offline judge and never becomes a dependency of the runtime.

## 11. Decisions for the owner

1. **Frontier.** A separate file, as proposed, or a longer epoch ledger? The cost is the same.
2. **Cost.** Is an acknowledgement at three to four times today's storage time acceptable, and should the submission and the tick of a save share one publication?
3. **Today's recovery.** Should the comparison with the ledger (section 3.1) and the check of the commit chain (section 3.3) go into v1 now, with [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788) or after it?
4. **Repair after an ordinary crash.** An incomplete write beyond the frontier was never acknowledged. May recovery set it aside by itself, with a durable copy, or does each such crash wait for an approval? The strict reading keeps a store closed after any crash in the middle of a write. The proposal is to allow it for this one case.
5. **Authority.** Who may approve every other repair?
6. **Store identity.** May it enter the frame header, which changes every digest?
7. **Global tick.** Should passes that commit nothing stop counting, or be recorded, so that a transaction can be rebuilt from its intent?
8. **Existing logs.** Does the statement of 2026-10-19 still hold, now that the file aperture writes logs?
9. **Storage.** Which filesystems qualify, and what evidence is required for each?
10. **Whole-store rollback.** Is a limit that is written down enough for a first version?

## 12. Where the first draft was wrong

This RFC follows a draft of the owner of 2026-12-23. Its line references, its description of the length defect and its main decisions hold. The code contradicts or completes it in these places:

- It missed the **manifest**, which names the last commit and would contradict a shorter log, though nothing publishes it.
- It asked that a ledger ahead of the log "demands explanation". Today the ledger is not only left uncompared, it is **overwritten** (section 3.1).
- It treated the previous commit digest as checked. **Recovery never checks it** (section 3.3).
- It proposed to reuse how checkpoints are published. That code has no production caller, and neither have rotation, the manifest and the regular closing of an epoch.
- It said that checkpoint validation compares the LSN with the end of the log. It does, but only as an upper limit, while the digest has to equal the **last** one. So a valid older checkpoint is always called invalid.
- It planned a migration with both versions side by side and an atomic switch. Echo's rule of one version excludes that (section 8).
- Its steps for a group did not order the syncs of two segments, and did not mention that a crash can reorder writes within one (section 6).
- Its companion takes the receipt of a save as evidence of a durable commit. The commit in that receipt is not a WAL commit (section 3.4).
