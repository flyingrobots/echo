<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Echo WAL v2, or what recovery may safely forget

- **Status:** Design accepted by the owner on 2026-12-23, and its open points answered the same day. **The format is not frozen**, and section 11 says what that waits for. Nothing here is implemented, and this page changes neither the format nor the behavior of Echo.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`. Every line number below refers to that commit.
- **Tracking issue:** [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)
- **Related:** [WAL](../topics/WAL.md), [Batched strict submission](batched-strict-submission.md), [the failure model](wal-v2-model/README.md), and the repair of today's recovery, [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788)

## 1. What is asked

Echo acknowledges a save once its commit record is synced. Nothing outside the log records how far the acknowledged history reached. If the end of the log is lost later, recovery cannot tell that loss from a write that never finished.

This RFC proposes three things, which the owner approved with the decisions in section 11: records whose length can be checked before it is used, a durable lower bound on committed history that is published before an acknowledgement, and a recovery that inspects, plans and changes a store in separate steps.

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

This needs no new format to fix. Comparing the stored ends with the scan before reconciling would have refused. The owner decided that it belongs in v1, after [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788): [flyingrobots/echo#1800](https://github.com/flyingrobots/echo/issues/1800).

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

- **Recovery does not check the chain.** It checks each transaction by itself and the order of the LSNs ([causal_wal.rs:9148-9189](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L9148-L9189)), but never compares a commit with the digest of the one before it. The import of a WSC store at least compares where each segment starts and ends ([store.rs:3794-3803](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/wsc/store.rs#L3794-L3803)). Observed: in a log of seven transactions, with any one of the first six commit records taken out, the scan was clean and reported six transactions. The file aperture refused those logs through other checks. [flyingrobots/echo#1819](https://github.com/flyingrobots/echo/issues/1819) adds the check to v1.
- **It names no store.** The chain starts at a constant ([trusted_runtime_host.rs:5259-5267](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L5259-L5267)). Observed: two new stores given the same inputs wrote identical logs and ledgers, so their digests are equal.
- **Its frontier rows are not stored**, only their root ([causal_wal.rs:11116](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L11116)).

### 3.4 What does a caller hold after a save?

A `FileContentIntentReceipt` ([aperture/lib.rs:1005-1024](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture/src/lib.rs#L1005-L1024)). Its runtime evidence holds a receipt digest, the submission, a commit identity, two state roots and a tick ([evidence.rs:201-216](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture/src/evidence.rs#L201-L216), [aperture.rs:365-373](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture-runtime/src/aperture.rs#L365-L373)). The commit is the worldline commit of the tick ([runtime.rs:327-335](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/echo-file-aperture-runtime/src/runtime.rs#L327-L335)), described in [the Merkle commit specification](../spec/merkle-commit.md). It is not the WAL commit digest. Observed: neither the receipt digest nor the commit of any receipt equalled any WAL commit digest in the log. The worldline commit does occur inside the payload of the tick's transaction, so a receipt can be matched against a log that still has it, but cannot be checked against the chain.

Nothing is signed. Echo has no signing dependency, and no store or issuer is named. The append returns the WAL commit to the host ([trusted_runtime_host.rs:4477-4518](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L4477-L4518)), and the host drops it. Causal anchor admission is the exception: it hands the WAL commit digest and LSN to its caller ([trusted_runtime_host.rs:4806-4812](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L4806-L4812)).

A usable statement of a commit would need: the WAL commit digest and LSN of the settling transaction, the identity of the store and its lineage, the durability that was reached, issue only after the frontier of section 5 is durable, and authentication by a named key.

### 3.5 Could the same bytes be written again?

Partly. Observed: a store reopened after the end of its log was cut, and given the same intent again, wrote equal payloads. With the original epoch and previous digest put back into the frames, their digests and the commit digest came out equal too. After scheduler passes that committed nothing, the payloads differed.

There is no clock and no random source in this path. These parts do not follow from the intent and the state it is applied to:

- the writer epoch, which depends on how often the store was opened ([causal_wal.rs:8906-8937](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L8906-L8937));
- the segment, the LSNs and the digests of the previous frame and commit, which depend on position;
- the global tick, which also counts passes that committed nothing. The log has its value at a commit and nothing about the passes in between, so once that commit is lost, so is the value ([coordinator.rs:6401](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/coordinator.rs#L6401));
- the sequence number of the action attempt, which advances before the write and is not taken back ([trusted_runtime_host.rs:2848-2851](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L2848-L2851));
- the generation of the submission and whether it was a duplicate, which the acceptance digest covers ([trusted_runtime_host.rs:10680](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L10680));
- which submissions share a tick, and **which intent runs next**. When a head has both kinds of work pending, the parity of the global tick chooses between them ([head_inbox.rs:1218-1253](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/head_inbox.rs#L1218-L1253)). An empty pass changes that choice, and a restart forgets the pass, since recovery takes the highest tick it finds in the log ([flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206)). So a rerun can differ in order and in state, and not only in a number. Decision 7 is about this.

A witness that wants the same bytes back should keep the transaction's records. The alternative is to keep the intent, the state it applied to and all of the values above, and to have the same operation package and policy installed.

## 4. Which losses are seen

"Refuse" means: name the segment, the offset and the reason, and change no byte. "Today" is `b8468ab7b`, without the repair of [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788).

| Loss                                                                                 | Today                                                                                                                                       | With this proposal                                                                                                                                                        |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cut inside a transaction that was never acknowledged, within a record or between two | Seen as a torn tail and removed                                                                                                             | Seen, and shown by the frontier to be past the acknowledged history. Set aside with a durable copy, and the store opens                                                   |
| Cut inside a transaction that was acknowledged                                       | Not told apart from the row above. Removed                                                                                                  | Refused: the frontier is not reached                                                                                                                                      |
| Cut at the end of a record, acknowledged                                             | Not seen in the active epoch. In an earlier epoch the ledger contradicts it, and the contradiction is overwritten                           | Refused: the frontier is not reached                                                                                                                                      |
| Damaged record, length intact                                                        | Refused by its digest                                                                                                                       | Refused                                                                                                                                                                   |
| Damaged length                                                                       | Taken for a torn tail if it points past the end, otherwise refused                                                                          | Refused by the header's own check                                                                                                                                         |
| Missing commit record in the middle                                                  | Not seen by the scan. The file aperture refused in the cases tried                                                                          | Refused by the chain                                                                                                                                                      |
| Missing last commit record, acknowledged                                             | Its frames are removed as a tail. Observed: the pending submission was then **decided again**, against the second rule in section 1         | Refused: the frontier is not reached                                                                                                                                      |
| Incomplete commit record at the end of a segment that is not the last                | Observed on a log split by hand: read-only recovery reports a tail, writable recovery rewrites that segment without a committed transaction | Refused                                                                                                                                                                   |
| Log and frontier rolled back together                                                | Not seen                                                                                                                                    | **Not seen.** Only evidence outside the store can show it                                                                                                                 |
| Only the frontier goes back to an older version                                      | Does not arise: there is no frontier                                                                                                        | Refused if a record survives that was written after a later publication. **Not seen** if the log ends early too: any number of acknowledged saves can be gone (section 9) |

## 5. Proposed format

The semantic frame and commit records stay as they are where possible. Exact offsets and test vectors are fixed only after a prototype has been reviewed.

- **Header.** A fixed header binds the magic, the kind, the store, the segment, the offset, a sequence number, the payload length, and **the mark**: how far the published frontier reached when the record was written. It has its own check. The whole header is checked before the length is used. Kinds, sizes and sums that cannot be are refused.
- **Body.** The encoded frame or commit. Reading checks inner lengths, the transaction, the records root, the frontier root and **the previous commit digest**.
- **Trailer.** The length again, an end mark, and a digest over header, body and trailer. A backward scan may use it to locate damage. It never justifies skipping damaged bytes.
- **Frontier.** One small named file that says how far committed history certainly reached: store, generation, writer epoch, segment, end offset, last LSN, commit digest, the start of the retained chain, and the checkpoint that stands for anything before it. It also says in which **phase** the store is: being created, open, or being rewritten by a recovery. It has its own check. A missing frontier never means an empty store.

**Storage lineage.** The store in the header and in the frontier is its storage lineage: an identity given to the store when it is created, by the host, since this part of Echo has neither clock nor random source. The proposal is that the commit digest covers it through the records root. What the commit digest covers is not settled (section 11). Decision 13 says which copy keeps its lineage and which gets a new one. How a copy with a new lineage keeps its older records is open. Without lineage, a statement about one store fits any store with the same inputs, and a segment or a frontier from another store with equal history would pass.

Lineage says where bytes were stored, and nothing about what they mean. Two stores that were created apart and given the same inputs then have different WAL commit digests and the same worldline commits, state roots and operation receipts. So lineage never enters those, and comparing two stores for equal meaning never uses the WAL commit digest.

**The mark** costs a few bytes in the envelope and no sync. It lets the log contradict a frontier that went back to an older version by itself: a record that was written after a later publication says so. It lies in the envelope and outside the frame and commit digests, so it changes neither.

**Directories.** The frontier, the ledger and the lease file lie in the root of the store, and the segments in `segments/` below it, as today ([causal_wal.rs:108](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L108)). "Sync the directory" always means the directory in which the name was changed. Publishing the frontier syncs the root and makes no name in `segments/` durable. No rule here relies on one sync covering the other.

**A transaction lies in one segment**, as it does today: a segment is only closed when it ends with a commit ([causal_wal.rs:6478-6513](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/causal_wal.rs#L6478-L6513)).

**Creating a store.** A store is built in a new directory next to its place, under a name that is never opened. It gets its lineage, its ledger, an empty first segment and a frontier in the phase "being created". Each file and each directory in it are synced. Then the directory is renamed to its place and the parent directory is synced. Only after that sync has succeeded is a frontier with the phase "open" published, and only then is the creation reported and work accepted.

So the frontier itself shows that the place of the store was durable before anything was stored in it. An opener that finds the phase "being created" and an empty log does not open the store and says that its creation was not finished. Nothing was ever acknowledged there. A new, explicit creation moves that directory aside, under another name that is never opened, and starts again. With the phase "being created" and any record in the log, the store is refused.

- **The lease.** The lease file lies in the store's directory, as today, and moves with it. A creator takes it while the store still has its building name and holds it until the store is closed, so also through the rename. Moving an unfinished store aside needs that same lease. So a second creator cannot take the place away from one that is still at work, and gets the lease only after the first has ended. Because a waiting process may get the lease of a directory that was moved meanwhile, everyone who takes a lease then checks that the place still names the directory whose lease it holds, and starts again if not. A creator checks it once more before it publishes "open".
- **What an opener does with a store under a building name:** it names it in its report and neither opens nor removes it. If a directory under such a name has a frontier that is not "being created", the storage broke its promise or a person moved it. Then no new store is created until a person has looked.
- **Every open syncs the parent directory** before it publishes anything. A person may have moved the store there without a sync.
- A rename over a directory that holds anything fails, so creation cannot replace an old log. A directory that has files and no frontier is always refused.
- The parent directory has to exist. Echo creates none above the store, and does not vouch for their entries.

The frontier is a file of its own, apart from the epoch ledger, which is written when an epoch changes and not when a commit happens. Extending the ledger instead would have cost the same.

An append-only file of bounds would save one sync. But a crash can tear its last entry, and later damage to an acknowledged entry looks the same. That is the problem of section 2 again, so this RFC does not propose it.

## 6. The order of an acknowledgement

```mermaid
sequenceDiagram
    participant C as Callers
    participant W as Writer
    participant S as Segments
    participant F as Frontier
    C->>W: one intent, or a group
    loop each segment the group touches, in order
        opt the segment is new
            W->>S: create it, and sync the directory
        end
        W->>S: append frames and commits
        W->>S: sync the segment
    end
    W->>F: write a temporary frontier and sync it
    W->>F: rename it over the frontier
    W->>F: sync the directory
    W-->>C: acknowledge every commit the frontier covers
```

All of it happens under the exclusive writer lease. One publication covers a group, so a group costs one round of syncs however many commits it holds. No member is acknowledged before the publication, and a group whose publication failed is uncertain for every caller in it.

**A crash may leave unsynced writes in any order.** The model finds two consequences:

- When a group crosses into a new segment, the first segment has to be synced before anything is written to the second. Otherwise a crash alone can leave the second commit without the first. The diagram shows this order.
- Within one segment, later bytes can survive while earlier ones do not. That holds for two commits of a group and also for the frames and the commit record of a single one. Such a log is not merely unfinished, so recovery refuses it, although nothing was damaged and nothing acknowledged was lost. Whether this can happen is a property of the storage. A storage profile has to establish, for the failures it names, that of the bytes appended to a file a crash keeps a first part and nothing behind it (decision 15). Where that holds, one sync covers a group in one segment. Where it does not hold, a sync between commits makes the case rarer and does not remove it.

**A failed write or sync freezes the writer.** The result is reported as uncertain, and the operations stay without an answer. The store takes no new work until it has been opened again.

**What a process reads is not what is on the disk.** If a process dies after a write and before the sync, the next one reads the bytes from the cache, and a power loss can still remove them. Syncing them again is not enough. After a failed sync, ext4, XFS and Btrfs mark the pages clean although they were not written, so the next sync succeeds and writes nothing, while a read still returns the new content on ext4 and XFS (Rebello and others, [Can Applications Recover from fsync Failures?](https://www.usenix.org/system/files/atc20-rebello.pdf), USENIX ATC 2020). Linux reports the error to the files that were open when it was recorded, and once to each ([writeback errors in the kernel documentation](https://docs.kernel.org/filesystems/vfs.html#handling-errors-during-writeback)). So a process that opens the store later may never hear of it. What macOS does is not known here, and its storage profile has to say.

The rule is therefore: **bytes beyond the frontier are never trusted because they can be read.** The same holds for the name of a segment in its directory. Recovery writes each segment that has bytes or a name beyond the frontier again, **as a new file**: temporary name, sync, rename over the old one, sync of the directory. Only then does it publish a frontier over them. If a sync fails, the store stays closed. Bytes up to the frontier do not need this, because the frontier was published after a sync of them had succeeded. The frontier itself is always replaced by a new file and never synced a second time.

**Why a new file and not the same place.** An interrupted write over existing bytes can leave a later part new and an earlier part old, also on storage that keeps a first part of what is appended. That would be a gap, and the store would refuse although nothing acknowledged was lost. A rename leaves the old file or the new one.

**After a directory sync that failed,** repeating the sync may prove nothing. So the change is made again, by a new file and a new rename, and that is synced. This rests on the storage: a sync that succeeds has to cover a rename made after an earlier failure. In the measurements cited above, ext4 becomes read-only and XFS shuts down when a write to the journal fails, so there nothing is acknowledged until the filesystem was mounted again. For APFS it is not known. It is part of what a profile has to show.

**A rewrite is announced.** When the sync after renaming a rewritten segment fails, the next process reads a segment that looks finished, while the disk still has the old one. So recovery first publishes the same frontier in the phase "being rewritten". Whoever finds that phase writes the last segments again, whatever they look like. The last publication sets the phase back to "open".

This costs a recovery that finds something beyond the frontier one copy of each such segment, one more publication, and the free space for the copy. If there is no space, the store stays closed. A store that was closed cleanly costs one publication and one sync of the parent.

### Grouping the submission and the tick of a save

A save makes two commits today, the submission and its tick. They can share one publication where every guarantee stays:

- **Nobody was told of the submission alone.** A caller that waits for the settlement gets one answer, after the frontier covers both. A caller that asks only for the acceptance of a submission gets that answer only after a frontier covers it, so its submission is published at once and the tick later.
- **A crash between the two leaves an operation whose outcome is unknown.** If only the submission survived, with or without a part of its tick, it is reconciled and not decided. Its outcome is `OutcomeUnknown` unless the original settlement, or that there was none, can be established (decision 17).
- **Nothing outside Echo happens before the publication** of what caused it.

### To investigate: submission and settlement under one commitment

The owner sees more than speed in grouping: "If a save's submission and settlement are published under **one durable commitment boundary**, we can reduce the number of legitimate intermediate states that recovery must distinguish." The investigation is whether that can remove the ordinary window in which a crash leaves a request without a result, for synchronous saves. One publication for two transactions, as above, does not remove it, because the first transaction can survive whole without the second. **Nothing here shows that one commitment works.** To check:

- **What a crash can still leave.** A transaction that holds both can also be torn, and its request can then be read in the tail that is set aside. That operation is uncertain too. So the window may only get smaller, or change its form.
- **What a frontier that went back leaves.** If the log is cut before the joint transaction, no trace of the operation is left, and it looks new.
- **The cost.** The preliminary figures below were measured for two commits with one publication. What one transaction costs, and whether it saves a sync, has to be measured with real saves.
- **Groups.** Several submissions share one sync today, each with its own transaction, and a round of the scheduler becomes one transaction for every head. Which of these a joint commitment holds, and what one torn transaction then leaves unknown, is open.
- **Who reads a submission before its settlement.** The acknowledgement of a submission alone, the recovery of accepted work, staging and the scheduler itself all start from a submission that is already durable. A caller that asks only for the acceptance needs the two apart in any case. Each such reader has to be found and listed.

### What it costs

The program [measure_sync.py](wal-v2-model/measure_sync.py) times only the storage steps, without Echo, in three runs each of 300 rounds on one Apple M1 Pro with macOS 26.7.3, under heavy load from other work. It uses `F_FULLFSYNC`, as Rust's `sync_all` does there. The figures are medians in milliseconds.

| Steps                                           | Run 1 | Run 2 | Run 3 |
| ----------------------------------------------- | ----: | ----: | ----: |
| Append and sync, as today                       |   8.5 |   5.4 |   5.2 |
| The same, and an append to a second file        |  17.6 |  12.6 |  10.5 |
| The same as the first, and replace a frontier   |  29.7 |  19.9 |  16.3 |
| Eight commits, one sync, and replace a frontier |  40.0 |  25.2 |  19.0 |

Replacing a frontier took between three and four times as long as today's single sync. In three later runs of 200 rounds, the steps of a whole save of two commits took:

| Steps of a save                     | Syncs | Run 1 | Run 2 | Run 3 |
| ----------------------------------- | ----: | ----: | ----: | ----: |
| Both commits synced, as today       |     2 |  11.1 |  11.3 |  13.6 |
| One sync for both, and one frontier |     3 |  18.6 |  18.1 |  20.8 |
| A sync after each, and one frontier |     4 |  23.8 |  23.0 |  28.5 |
| A frontier for each                 |     6 |  37.0 |  35.4 |  42.2 |

The owner accepted this cost, and ruled that it is no reason to weaken durability. The numbers say nothing about other machines or filesystems. **The latency of a save in Echo is not measured.** Before v2 is switched on, a benchmark saves real files through the file aperture on a qualified profile, today and with v2, grouped and not. It reports the median, the tail and the number of syncs for one writer and for several.

## 7. Recovery in separate steps

```mermaid
flowchart TD
    I[Inspect: read all evidence, change nothing] --> C{Classify}
    C -->|history ends at the frontier| O[Publish the frontier again, then open]
    C -->|complete transactions beyond it| P[Reconcile: write the segments again as new files, publish, then open]
    C -->|an unfinished transaction at the end| T[Copy it durably, then rewrite without it]
    C -->|creation not finished| N[Do not open, say so]
    C -->|anything else| X[Refuse, all bytes kept]
    T --> P
    P --> V[Verify by a new inspection]
    X --> R[Plan a repair]
    R --> A{Authority for this plan?}
    A -->|no| X
    A -->|yes| E[Check store, damage and basis again, copy, then change]
    E --> V
```

1. **Inspect.** Take the writer lease, read the frontier, the ledger and every segment, and write nothing. Read-only inspection gives the same answer. Nothing is reconciled before it was compared.
2. **Classify.** The table below gives the decision, with separate reasons for evidence that contradicts and evidence that is missing.
3. **Plan.** A repair is a value that names the exact inputs by digest, what would be removed and where the copy goes. Making a plan changes nothing.
4. **Authorize.** Opening and reconciling remove nothing and need no authority. Setting an unfinished transaction aside is authorized by decision 4, under the conditions below. **Every other repair needs explicit authority**, given for one plan by the person who runs the store (decision 12). The authority names the store by its lineage, the damage that was observed, the plan, and the basis the plan expects, each by digest. It is good for that and nothing else, and it is spent when it was used.
5. **Execute.** Compare the store, the damage and the basis with the authority under the same lease. If anything differs, the authority is void. Keep the original bytes durably before removing any.
6. **Verify.** Inspect again, from the start.

| Observation                                                                                                                | Decision                                                                                                                                    |
| -------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| Frontier missing, damaged or of another store                                                                              | Refuse                                                                                                                                      |
| History missing or damaged at or before the frontier                                                                       | Refuse, and name the first commit that is missing                                                                                           |
| The verified chain ends at the frontier                                                                                    | Write empty segments behind it again, publish the frontier again, then open. Their names and its own last rename may not be durable         |
| Complete, valid transactions beyond the frontier                                                                           | Reconcile: write their segments again as new files, publish them, and only then show their decisions. Their intents are not submitted again |
| An unfinished transaction at the end, beyond the frontier, and nothing else wrong                                          | Set it aside, then open. Complete transactions before it are reconciled                                                                     |
| Beyond the frontier: a record that is invalid, bytes behind a gap, or a tail that is not the start of the next transaction | Refuse. It is not clear what happened                                                                                                       |
| The ledger or a checkpoint reaches further than the log, a record carries a mark beyond the frontier, or a lineage differs | Refuse. A ledger that is behind the log is normal, because it is written only when an epoch changes                                         |
| The frontier says "being rewritten"                                                                                        | Decide as above, and write the segments from the frontier on again in every case                                                            |
| The frontier says "being created", and the log is empty                                                                    | There is no finished store. Not opened, and nothing is changed                                                                              |
| The place of the store is empty or does not exist                                                                          | There is no store. Nothing is created without being asked for                                                                               |

**The one automatic repair.** All of these have to hold, and if one cannot be decided, recovery refuses:

- The frontier passed its own check, names this store, and was reached by a chain that was verified from its start.
- Every byte that is removed lies beyond the frontier. So nothing in it was ever acknowledged, unless the frontier itself went back unseen, which is a limit in section 9. Because of that limit, the operations in it stay uncertain, as described below.
- The bytes are **the beginning of the next transaction, without its commit**: no whole record or several, each valid, in order and of that one transaction, and after them at most one record that ends too early. **Each field of that last record is judged as soon as it is there:** magic, kind, lineage, position, the mark, the header's own check, the predecessor, the number of the transaction, the number of the frame or the count in a commit, and what is there of the closing digest once the body is whole. One wrong field, and the tail is refused. The repair of today's recovery in [flyingrobots/echo#1788](https://github.com/flyingrobots/echo/issues/1788) has the same rule. Zeros, noise, a damaged start, a frame that is missing or a frame of another transaction do not qualify.
- They are the last bytes of the last segment.

The tail is first written to a temporary file beside the log and synced. The file is renamed to a name made from the digest of its content, and the directory is synced. A copy that is already there is written again in the same way, since a failed sync may have left it in the cache only. Only then is the segment written again without the tail and renamed over the old one, as in section 6. If the tail was on the disk, a crash at any point leaves it in the log or in a durable copy, and the next recovery finishes the same repair. The copy is evidence and is never read as history. Recovery reports what it set aside. The copy is kept until a person deletes it, and Echo lists the copies with their date and size (decision 14).

### An operation whose outcome is unknown

The frontier is a lower bound. A crash can come after the publication and before the answer, so an unanswered operation may well be settled. If the log holds its settlement, asking again with the same operation returns that settlement.

The owner tells four situations apart:

| Evidence                               | Permitted behavior                                |
| -------------------------------------- | ------------------------------------------------- |
| Original settlement established        | Return original settlement                        |
| Operation demonstrably never settled   | Resume under the original identity                |
| Settlement uncertain                   | `OutcomeUnknown`                                  |
| Committed history demonstrably missing | Fence affected history and require reconciliation |

The third row is about one operation, and the fourth about the history of the store. "An unknown operation should not automatically freeze the universe." Evidence that committed history is missing still needs a refusal or a [recovery hold](witnessed-commitments-rfc.md#how-a-hold-ends). Both follow one principle, which is kept with Echo's invariants: [Uncertainty is part of the causal state](../invariants/UNCERTAINTY-IS-CAUSAL-STATE.md).

**The settlement is uncertain in two cases:**

- **The operation is found only in a tail that was set aside.** That the tail lies beyond the frontier is enough to set it aside with a copy, since nothing is lost by that. It is not enough to decide the operation, because the frontier may have gone back unseen (section 9). The owner decided this against the proposal of this RFC (decision 16):

    > An operation discovered in preserved unfinished evidence remains uncertain unless its original settlement or absence of settlement can be independently established. Never silently reconsider an uncertain operation as new.

- **Only the request survived**, the original settlement cannot be established, and nothing shows that there was none (decision 17). After a normal shutdown a certificate can show that (decision 18). It does not matter whether a part of its tick was set aside or no trace of the tick is left. "A surviving request establishes that the request existed. It doesn't establish that it was never settled."

**Decided for such an operation:**

- No retry decides it, and no scheduler pass does. A proposal under the same identity answers `OutcomeUnknown`.
- **The way to ask is a lookup that never decides,** [flyingrobots/echo#1820](https://github.com/flyingrobots/echo/issues/1820). As that issue describes it, the lookup gives the same answer for an operation that was never proposed, so it alone cannot tell the two apart. Its answer is no permission to decide the operation. The lookup changes nothing about a proposal. For today's log [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) makes a proposal answer `OutcomeUnknown` too.
- It can be resumed under its original identity if it is established that it was never settled.
- **A new operation is not a retry.** A person may go on with one, under a new identity. The first one may have been settled, so the same effect can happen twice, and the person should understand that.
- **It does not block later saves that are causally independent of it.** An operation whose correctness depends on its unresolved effects must not assume that those effects were absent.
- **The session keeps its guarantees.** What a session has acknowledged, its acknowledgement frontier, never passes an unresolved operation silently, and the window stays bounded. That frontier is not the frontier of the log. An unresolved operation can in the end use up the window, so recovery needs a path that keeps the uncertainty and lets the session go on.

- **Deleting the copy does not make the operation new.** The store remembers the identities by itself, apart from the copy (decision 19). How it does is [proposed](shutdown-certificate.md#10-what-wal-v2-takes-over) and has no layout.
- **The log of today follows the same rules,** as described below.

**A reading of this page** that the owner has not confirmed: the frontier is no independent evidence, and neither is the silence of a witness. What is, apart from the certificate, and the protocol for resuming are open (section 11).

**The price.** An ordinary crash can leave operations without an answer until somebody acts. With v2 one transaction holds a whole round, for every writer head (section 11), so one torn tail can leave many of them unknown. If the part that survived names only some, the store cannot say which others were in the round.

**What today's code does.** The file aperture submits the next proposal only after the pending one was decided ([its README](../../crates/echo-file-aperture-runtime/README.md)). It also decides what it finds pending when it opens. That is against the rules above. After its log failed it decides nothing until it is opened again. The owner ruled that D4, which is decision 16, applies to the log of today as well, as a separate task. He then decided the same for a request of which no trace of a settlement is left, with one exception: the certificate of a normal shutdown (decision 18). Several tasks cover it as the table says, and none is part of WAL v2. None is implemented. What a dependent submission is answered is covered for file saves only:

| Task                                                                       | What it covers of the owner's requirements                                                                                                                                                                                                              |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) | No Tick decides a submission that a piece names, or one that the opening finds without a settlement and that no certificate covers. Another submission goes on only if recorded facts show that it does not depend on a held one, and is held otherwise |
| [flyingrobots/echo#1843](https://github.com/flyingrobots/echo/issues/1843) | Recovery reports what an unfinished piece names                                                                                                                                                                                                         |
| [flyingrobots/echo#1844](https://github.com/flyingrobots/echo/issues/1844) | A normal shutdown certifies which accepted work was never settled. [Its design](shutdown-certificate.md)                                                                                                                                                |
| [flyingrobots/echo#1845](https://github.com/flyingrobots/echo/issues/1845) | An operation that only a piece names is refused when it is sent again                                                                                                                                                                                   |
| [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) | The file aperture answers `OutcomeUnknown`. Independent saves go on, dependent ones are refused and assume nothing, and no acknowledgement passes the operation                                                                                         |
| [flyingrobots/echo#1839](https://github.com/flyingrobots/echo/issues/1839) | An explicit, recorded reconciliation, so that a session whose window is used up can go on while the outcome stays unknown                                                                                                                               |

**What stays undetected.** After the loss described in section 9, an operation of which nothing survived cannot be told from one that was never sent. The same holds if what survived does not name it. Echo can take such an operation as new.

### Every step and every failure

A store has these durable objects: the bytes of each **segment** and its **name**, the **frontier** and its name, each **copy** of a tail and its name, the store's **directory**, and its name in the **parent**. The table lists what each event leaves between two steps. "Read" means what the next process finds after a death. After a failed sync it finds the same, and the disk has less than it seems.

| Last step that was done                 | The process dies                                                        | The power is lost                                                 | The next sync fails                                                                                       | Model                                                                                         |
| --------------------------------------- | ----------------------------------------------------------------------- | ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| **Create:** build under another name    | No store. A leftover is reported                                        | The same                                                          | The same                                                                                                  | No store is covered. The leftover's content is not                                            |
| Rename to the place                     | Creation not finished                                                   | No store, or creation not finished                                | Creation not finished                                                                                     | Covered                                                                                       |
| Sync the parent                         | Creation not finished                                                   | The same                                                          | Does not arise                                                                                            | Covered                                                                                       |
| Publish the phase "open"                | Rename read: opened, published again                                    | Creation not finished, or open                                    | As for a death                                                                                            | Covered                                                                                       |
| **Append:** write records               | Read: whole transactions are reconciled, an unfinished one is set aside | A first part survives: the same. With a gap: refused (section 11) | As for a death. If the power is lost before the segment was written again and the disk has a gap: refused | Covered                                                                                       |
| Sync the segment                        | Reconciled                                                              | Reconciled                                                        | Does not arise                                                                                            | Covered                                                                                       |
| **Rotate:** create a segment            | Read: an empty segment, written again                                   | There or not. Both open                                           | As for a death                                                                                            | Covered                                                                                       |
| Sync the directory                      | The same                                                                | There. Opened                                                     | Does not arise                                                                                            | Covered                                                                                       |
| **Publish:** write the temporary file   | Never read                                                              | Never read                                                        | Never read. The writer stops                                                                              | Shown by its absence. A torn one that was renamed too early is among the orders of section 10 |
| Rename the frontier                     | The new one is read, and published again                                | The old or the new one                                            | As for a death                                                                                            | Covered                                                                                       |
| Sync the directory                      | Nothing is unsynced. Acknowledged, or settled without an answer         | The same                                                          | Does not arise                                                                                            | Covered                                                                                       |
| **Recover:** publish "being rewritten"  | Recovery starts again                                                   | The old phase or the new one, and nothing else changed            | As for a death                                                                                            | Covered                                                                                       |
| Rename the copy                         | The copy is written again                                               | With or without the copy. The tail is in the log                  | As for a death                                                                                            | Covered                                                                                       |
| Rename the rewritten segment            | The phase makes recovery write it again                                 | The old or the new one. The copy is durable                       | As for a death                                                                                            | Covered                                                                                       |
| Publish "open"                          | Published again                                                         | Recovery starts again, or is done                                 | As for a death                                                                                            | Covered                                                                                       |
| **Reopen:** a store that a person moved | The parent is synced first                                              | Before that sync: it may be back at its old place                 | The store stays closed. A later sync may prove nothing                                                    | The failed sync is not covered                                                                |
| Refuse                                  | Nothing was written                                                     | The same                                                          | Does not arise                                                                                            | Covered                                                                                       |

After a recovery that succeeded, every object is durable, and the model checks that a power loss changes nothing. So appending after a reopen starts from a state that the rows above cover. The model interrupts a recovery once at each step, in each of the three ways, and lets the next one finish.

**Two more operations change names and are not covered by the model:**

- **Moving an unfinished store aside.** It is renamed under its lease, and the parent is synced before a new store is renamed to the place. If the process dies or the power is lost in between, the place has the unfinished store or nothing, and creation starts again. If the sync fails, creation stops. Nothing was acknowledged in either directory.
- **An authorized repair.** It keeps the original bytes under other names first, changes the store only by new files, and announces itself in the frontier like a rewrite. Its steps depend on the plan and have to be listed and tested with it.

**Not covered:** three or more failures in a row, directories above the parent, the ledger, the lease file, checkpoints and reclaiming, a full disk, and storage that loses what it confirmed. The model also keeps the segments and the frontier in one directory, so it does not show a name in `segments/` that the root's sync leaves behind.

**A store that a person moved, and whose parent sync failed,** is a case that Echo cannot see in a later process. That process syncs the parent again, which succeeds and may prove nothing, opens the store and acknowledges saves. After a power loss the store can be back at its old path, **with those saves in it**, and the new path is empty. Nothing is destroyed, but Echo finds no store where it looks. Whoever moves a store therefore has to sync both parent directories, and to move it again if that fails.

**Later work.** Rotation has to make the new segment and its directory entry durable before the frontier enters it. Reclaiming old segments needs a verified checkpoint at the exact cut, then a frontier that names the new start, and only then the removal. An older checkpoint never lowers the frontier. Echo has no production caller for rotation or checkpoints, so neither is needed for a first version.

## 8. Existing logs

Echo supports one version of each format (`AGENTS.md`, "One Current Version"). So the format is replaced, and there is no reader for both. Two things come first:

- **An inventory.** The owner's statement of 2026-10-19 that no saved histories have to be preserved is older than the file aperture, which now writes logs. Before the format is replaced, the persistent histories that exist are listed: which store, where, written by what, and whether it is wanted. The owner decides on each. This RFC does not contain that list.
- **A refusal that names the old format.** Echo with v2 that meets a log of today's format says so and changes no byte. A new store is created only by an explicit act, and only where no store is. Echo never takes an old log for an empty store, never writes over one and never removes one.

If a history has to be kept, a separate tool converts it into a new store. The tool cannot prove that the old log is complete. It records that the owner accepted the verified history as the starting point, and it leaves the old log unchanged.

## 9. Storage profiles, and the limits of detecting a rollback

**Profiles.** Everything above rests on what a filesystem does with a sync, a rename and a crash. A named profile states that for one filesystem with its mount options and platform, with evidence. The first two are **journaled ext4 on Linux** and **local, writable APFS on macOS**. Echo with v2 refuses to open a store for writing on anything else. Each profile has to show at least that a synced file and a synced directory entry survive, that a replaced file is the old or the new one and never a mixture, that a failed sync is reported, that a new rename and its sync hold after an earlier one failed, and what a read and a second sync do after a failure (section 6). It also has to establish that a crash keeps only a first part of appended bytes (decision 15). None of this has been shown yet.

**What a profile claims, and what it does not.** In the owner's words: "A finite test campaign cannot prove that a filesystem will never produce a hole under every conceivable failure." So a profile names its **failure model**: the failures it is qualified against, such as a process that dies, a sync that reports an error or a loss of power. For those it establishes the properties above, by documentation of the filesystem and by evidence that can be run again. It claims nothing about other failures. **If recovery observes what the profile excludes, it refuses,** for example a gap on storage that is qualified to leave none. The profile is never a reason to explain the observation away.

This qualification belongs to the conformance work of Keep and Axio, which has the architecture for it: shared laws, a profile for each filesystem, crash campaigns, and Axio as the offline judge ([flyingrobots/keep#490](https://github.com/flyingrobots/keep/issues/490)). Echo reuses the laws that are the same, and the laws that only Echo needs are added there. That issue does not fit this yet: it lists "WARP DRIVE and Echo" as out of scope and has no task for Echo's profiles. It needs to be amended.

**Rollback.** This is a known limit of v2. The frontier lies in the same store as the log. A restored backup, a restored machine image or a storage device that forgets both leaves a consistent older store, and recovery opens it. No check inside the store can see that. "Open" means that the local evidence agrees with itself, not that nothing is missing.

**The frontier alone can go back too.** In plain words: **if the frontier goes back to an older version and the end of the log is lost as well, Echo can lose saves that it had acknowledged, open as if nothing had happened, and decide a second time those operations that left no trace.** One that can still be read, as a whole request or in what was set aside, has an unknown outcome and is not decided again (section 7). It does not matter how many saves were made after the older frontier. What matters is what is left of them. A restored file or a device that forgets a confirmed rename can move the frontier. The log has to be cut short too, by the same or by another fault.

The mark shows this only if a record survives that was written after a later publication, at least as far as its mark. An example: A, B and C were acknowledged one after the other, and the frontier is back at A.

| What is left of the log        | What Echo does                                | Acknowledged saves lost     | What an operator sees                                              |
| ------------------------------ | --------------------------------------------- | --------------------------- | ------------------------------------------------------------------ |
| Nothing after A                | Opens                                         | B and C, and any later ones | **Nothing.** No copy and no report                                 |
| A part of B                    | Sets that part aside and opens                | B and C, and any later ones | A report of one unfinished transaction, as after an ordinary crash |
| B, and nothing of C            | Reconciles B and opens                        | C, and any later ones       | A report that B was reconciled, as after an ordinary crash         |
| B, and C up to before its mark | Reconciles B, sets the part of C aside, opens | C, and any later ones       | Both reports, as after an ordinary crash                           |
| B, and C including its mark    | Refuses                                       | None without notice         | The refusal, with both positions                                   |

An acknowledged save is two transactions, a submission and a tick. If the cut lies between them, the submission is whole and is reconciled, and its outcome is unknown. It is not decided a second time (decision 17), but nothing tells the operator that it had been acknowledged. In the second and the fourth row, the operation in the part that was set aside stays uncertain if it can be read there. The operator never sees that a report is about acknowledged work, and never how many saves are missing. This breaks both rules of section 1. A second copy of the frontier would narrow it and cost further syncs for every save. This RFC does not propose one. A witness outside the store can show it.

**What receipts as witnesses need from this format.** [Witnessed commitments](witnessed-commitments-rfc.md) and [reconstruction from several witnesses](causal-reconstruction-rfc.md) are independent follow-up work, and v2 waits for neither. From this format it needs four things: a commit digest that names its store and pins all earlier history, that digest and its LSN handed to the caller, a statement made only after the frontier is durable, and records that can be checked against the digest whoever supplies them.

## 10. The failure model

[The model](wal-v2-model/README.md) builds 4080 cases with a known history and runs a recovery like the one in section 7 on each. A transaction in it is two frames and a commit. For the bytes of every file and for every name, it keeps apart what a process reads and what is on the disk, so a process that dies, a sync that fails and a power loss are three different events. The model stops after every step of creating a store, of one transaction, of a group of two in one and in two segments, and of a rotation with a transaction published before and after. It cuts a transaction at every byte, and it loses or damages what was acknowledged. Each recovery is repeated, followed by a power loss, and interrupted after each of its own steps by a death, a failed sync and every power loss. What the next recovery leaves then is judged like the result of one that was not interrupted: its log, its frontier, what is on the disk, and a further opening. The table in section 7 says which step is covered. Expected decisions are written where the cases are built.

Axio's evaluator turns the comparison into a receipt over eight obligations: the list of cases, their bytes, the decisions, what was preserved, the acknowledged history, a second attempt, durability after a power loss, and interruption. Thirteen controls run a wrong recovery. Most of them are mistakes of earlier versions of this page, for example: it refused a transaction that stopped between two frames, published bytes that were only in the cache, wrote them again in the same place, and trusted the name of an empty segment. That a rewrite has to be announced was found by the model. Twelve controls change the evidence of a correct run. Eight orders of the storage steps are tried as well, and the five that are unsafe, or that lead to a refusal after a stop alone, are found. The table of section 9 is computed for every length of the log.

The model encodes no byte of Echo and writes nothing to storage. It tests the rules of section 7, not an implementation. Axio judges the claims of a trusted adapter and never reads a log.

Before v2 is switched on, the same cases have to run against Echo's own recovery with real files, together with stopped processes and a virtual machine that loses power, several epochs, and a second failure during a repair with real syncs. Axio stays an offline judge and never becomes a dependency of the runtime.

### Conditions on the implementation

These hold for [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789):

1. The ledger is written only after the frontier that covers what it says was published. Otherwise an ordinary crash leaves a ledger that is ahead of the log, and the store refuses.
2. Tests cover repeated interruptions of the same recovery, a full disk at every step that writes, and several processes that compete for the lease, creators among them.
3. Each storage profile brings evidence that a new rename and its sync hold after an earlier sync failed. This matters most for APFS, about which nothing is known here.
4. After a segment was rewritten, the writer appends only through the new file. A handle that was opened before the rename still writes to the old one, which no name leads to.
5. Tests show for an operation in a tail that was set aside, and for a request that survived without its settlement, that neither a retry, a scheduler pass nor a restart decides it, and that the lookup and a proposal answer `OutcomeUnknown`. They show that an independent later save goes on, that a dependent one does not assume an absence, and that the session's acknowledgement does not pass the unresolved operation silently. They show the same after the copy was deleted (decision 19). The model knows no operations and covers none of this.

## 11. The owner's decisions

All of them were made on 2026-12-23. The section that belongs to each is in brackets. The first ten are in the owner's words. Decisions 11 to 19 came later the same day and answer the points that this page had left open.

1. **Frontier.** "Separate frontier file." (Section 5)
2. **Cost.** "Accept the preliminary storage cost. Group submission and Tick publication where doing so preserves every durability and acknowledgement guarantee. Benchmark real end-to-end saves." And: "Don't weaken durability based on that measurement." (Section 6)
3. **Today's recovery.** "Ledger and commit-chain validation belong in v1 after #1788." ([flyingrobots/echo#1800](https://github.com/flyingrobots/echo/issues/1800), [flyingrobots/echo#1819](https://github.com/flyingrobots/echo/issues/1819))
4. **Repair after an ordinary crash.** "Automatic recovery is authorized for provably unacknowledged incomplete tails beyond a verified frontier, with durable preservation before destructive effects. Ambiguity still refuses." (Section 7)
5. **Authority.** "Every other repair requires explicit scoped recovery authority, bound to the store, observed damage, recovery plan and expected basis." (Section 7)
6. **Store identity.** "Include storage lineage identity in v2 framing. Preserve the distinction between storage provenance and semantic equivalence across independently created stores." (Section 5)
7. **Global tick.** First: "Preserve Tick semantics. Record sufficient scheduling evidence for exact reconstruction whenever otherwise invisible passes affect committed history. Investigate separating scheduler time from causal time." Then **amended**, see below.
8. **Existing logs.** "Preserve the one-current-version rule. Inventory existing persistent histories before replacing the format. Never silently destroy or initialize over an old log." (Section 8)
9. **Storage.** "Qualify named storage profiles with explicit evidence, starting with journaled ext4 and local writable APFS. Reuse the filesystem conformance architecture where applicable." (Section 9)
10. **Whole-store rollback.** "Document whole-store rollback as a v2 limitation. Witnessed commitments and collective reconstruction remain independent follow-up work." (Section 9)
11. **Scheduler time: decided.** It completes decision 7 and is described [below](#decision-7-amended-the-format-is-not-frozen-before-the-scheduler-is-understood).
12. **Who gives recovery authority: decided.** "Explicit operator approval, one plan at a time." The person who runs the store approves, after seeing the damage and the plan. An agent may prepare a plan and approves none, unless the owner allows it. The same holds for recording a deliberate fork, for putting a history in place that was rebuilt from witnesses, and for settling a dispute. Neither a witness nor the program that rebuilds a history approves the result. (Section 7)
13. **Identity of a copy: decided.** "Preserve continuity and distinguish independent copies." A moved store keeps its lineage. A copy that goes on by itself gets a new one, which names the old one and the place where they part. A restored backup gets a new one unless it is shown that nothing is missing. A store rebuilt from witnesses keeps the old one only if every record is exactly the original. Echo cannot see that somebody copied a directory with ordinary tools, so whoever copies has to say so or use a command of Echo. (Section 5)
14. **What was set aside: decided.** "Preserve until explicitly released." Echo never deletes a copy by itself. It lists them with date and size, and a person deletes them by a command. (Section 7)
15. **Storage that can leave a gap: decided, as amended.** The proposal was that storage does not qualify unless a test shows that it leaves none. The owner's amendment: "Define the supported failure model, establish the required storage properties through documentation and executable evidence, and refuse recovery when observations contradict those properties." And: "This belongs directly in the Keep/Axio conformance workstream." No profile is qualified yet. (Section 9)
16. **Operations in a tail that was set aside: decided, against the proposal.** This page had proposed to decide them as new when they are sent again. The owner disagreed, because an acknowledged operation could then be decided twice: "We already established the invariant that an operation's settlement cannot change because somebody forgot it. The fact that the failure requires two storage anomalies doesn't change that invariant." And: "If we can independently establish that the operation was never settled, we can resume it under the appropriate protocol. Otherwise, `OutcomeUnknown`." And: "An explicit new operation must remain distinct from a retry, and the user should understand the risk of duplicated effects." (Section 7)
17. **A request that survived without its settlement: decided.** "WAL v2 must return OutcomeUnknown when only the request survives and the original settlement cannot be established." And: "A surviving request alone does not establish permission to decide it again." The owner also answered that decision 16 applies to the log of today, as a separate task, "including the ability to retain an unresolved operation without blocking causally independent subsequent saves. Preserve the acknowledgement frontier and bounded-session guarantees." That decision 17 holds there as well is decision 18. The owner also asked to investigate one commitment for submission and settlement. (Sections 6 and 7)
18. **Waiting work after a restart, in the log of today: decided.** It is decided only after a proven normal shutdown. "If sufficient evidence of pending status is unavailable, return `OutcomeUnknown`. Preserve the independence of unrelated work." The evidence is a certificate, bound to "the applicable store lineage, writer epoch, WAL position and digest, and pending operation identities and inputs", and it is consumed or ended durably "before resumed work can produce acknowledged effects". It amends [ADR 0025](../adr/0025-scheduler-owned-executable-operation-actions.md). [The design](shutdown-certificate.md) is a proposal, and so is its last step, that the frontier of v2 takes the certificate over. The owner also ruled that a historical refusal which may have replaced another outcome answers `OutcomeUnknown`. (Section 7)
19. **Evidence of unresolved operations: decided.** "For WAL v2, unresolved operation identity must survive independently of raw fragment retention. Evidence deletion must not silently authorize reconsideration." In the log of today the pieces in `log/removed/` are "recovery-critical wherever it contributes to operation identity or settlement knowledge", and that a deleted one is forgotten is a documented limit. (Section 7)

### Decision 7, amended: the format is not frozen before the scheduler is understood

The global tick is more than a number in a record. It also chooses which work runs next (section 3.5). The owner amended the decision the same day: before the format is frozen, this behavior is investigated and reproduced. Scheduler passes, the progress of the admission policy, worldline ticks and the time of an application are to be told apart, and not by recording every empty pass. "Empty scheduler invocations that perform no consequential work must be observationally transparent to causal execution." Semantic, execution and storage commitments are to be distinguished. Today's tick semantics stay for now: "Do not remove GlobalTick from hashing in isolation or change existing Tick semantics before the implications are understood."

That investigation is done and written down in [Scheduler time and causal time](scheduler-and-causal-time.md). The owner then decided (decision 11):

- **Before v2,** the global tick stops counting passes that record nothing ([flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206)). This changes its meaning openly and for a time. The instruction above to keep today's tick semantics has ended with the investigation.
- **With v2,** no causal record holds a runtime tick ([flyingrobots/echo#1830](https://github.com/flyingrobots/echo/issues/1830), [flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831)). "WAL v2 serves both categories in bounded rounds, Actions first. Treat that priority as explicit, versioned execution policy. Preserve fairness, durable readiness evidence and atomic publication of consequential round results."

For the format this means that one transaction holds all consequential results of a round, for every writer head in it. A record says which accepted work was staged ([flyingrobots/echo#1833](https://github.com/flyingrobots/echo/issues/1833)). The log needs no turn of the admission policy, but the execution semantics it states have to include the version of the priority policy.

**The direction is decided, and the format is still not frozen.** These parts have no layout yet:

- the payloads of a submission, a tick and an action attempt without the global tick, and the record of staging;
- where the version of the execution policy stands, and which digests cover it;
- what the commit digest covers, if semantic, execution and storage commitments become separate digests;
- which of those digests a statement for a witness names.

The envelope, the frontier's place in the acknowledgement, and the recovery of section 7 do not depend on them. Exact offsets and test vectors still wait for a prototype that has been reviewed (section 5).

### Still open

The five points that stood here first are decisions 12 to 16, and later ones are decisions 17 to 19. These follow from the answers and are not decided:

1. **What establishes independently** that an uncertain operation was settled, or that it never was, and the protocol for resuming it. A verified statement of a witness could show the first. The certificate of a normal shutdown shows the second for work that waited then (decision 18). Nothing is known yet that shows it after a crash. That includes a request that was published on its own before its tick was due.
2. **How the store remembers** the identities of uncertain operations after a copy was deleted. That it does is decision 19, and a way is [proposed](shutdown-certificate.md#10-what-wal-v2-takes-over). Also open is what it does with a copy in which not every identity can be read.
3. **How a copy with a new lineage keeps its older records,** which carry the old lineage. Section 7 refuses a record whose lineage differs.
4. **How later saves go on beside an unresolved operation.** That independent ones do is required. Open are how Echo tells which saves are independent, what a dependent one is answered, and how a session goes on without its acknowledgement passing the unresolved operation silently.
5. **How v2 records that a shutdown was normal.** After one, waiting work goes on. After a crash it is held as uncertain (decisions 17 and 18), and the "durable readiness evidence" of [flyingrobots/echo#1833](https://github.com/flyingrobots/echo/issues/1833) tells a restarted host what was waiting, without being a permission to decide it. The proposal is a phase of the frontier that says "closed" ([design](shutdown-certificate.md#10-what-wal-v2-takes-over)). It needs a row in the table of section 7 for a ledger that names a later epoch than the frontier.
6. **Whether one commitment can hold submission and settlement** of a synchronous save (section 6).
7. **Whether the reading in section 7 is right,** that the frontier and a witness's silence are no independent evidence.
8. **How an approval is written down and checked.** Decision 12 says who gives it and that it covers one plan. A signed form was considered and not chosen.

## 12. Where the first draft was wrong

This RFC follows a first draft of 2026-12-23. Its line references, its description of the length defect and its main decisions hold. The code contradicts or completes it in these places:

- It missed the **manifest**, which names the last commit and would contradict a shorter log, though nothing publishes it.
- It asked that a ledger ahead of the log "demands explanation". Today the ledger is not only left uncompared, it is **overwritten** (section 3.1).
- It treated the previous commit digest as checked. **Recovery never checks it** (section 3.3).
- It proposed to reuse how checkpoints are published. That code has no production caller, and neither have rotation, the manifest and the regular closing of an epoch.
- It said that checkpoint validation compares the LSN with the end of the log. It does, but only as an upper limit, while the digest has to equal the **last** one. So a valid older checkpoint is always called invalid.
- It planned a migration with both versions side by side and an atomic switch. Echo's rule of one version excludes that (section 8).
- Its steps for a group did not order the syncs of two segments, and did not mention that a crash can reorder writes within one (section 6).
- Its companion takes the receipt of a save as evidence of a durable commit. The commit in that receipt is not a WAL commit (section 3.4).
