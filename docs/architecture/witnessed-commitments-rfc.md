<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Witnessed commitments

- **Status:** Proposed, for the owner's review. Nothing here is implemented. Echo issues no signed statement today.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`, as audited in [RFC: Echo WAL v2](wal-v2-rfc.md)
- **Depends on:** [RFC: Echo WAL v2](wal-v2-rfc.md), whose design is accepted and whose format is not frozen, for a commit that is durable before it is acknowledged
- **Related:** [RFC: Causal reconstruction](causal-reconstruction-rfc.md), [the lab](causal-reconstruction-lab/README.md), [File aperture](../topics/FileAperture.md), [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)

## 1. What is asked

> An acknowledged event may outlive the runtime that acknowledged it.

Echo tells a caller that a save was committed. Then its whole store is rolled back, the log and its frontier together. Echo reopens and finds nothing wrong, because nothing inside the store can show the loss ([WAL v2, section 9](wal-v2-rfc.md#9-storage-profiles-and-the-limits-of-detecting-a-rollback)). The caller still remembers. The same section names a narrower case, in which only the frontier goes back and the last acknowledged save is damaged. Echo then sets that save aside as if it had never been acknowledged, and opens. A caller that kept a statement can contradict that too, and the copy that was set aside is part of the evidence.

This RFC asks for approval of a read-only way to present such a memory to Echo, and of three rules for it:

1. **Presenting evidence gives no authority to rewrite history.** It can show that something is missing. A repair needs an approval of its own.
2. **A finding of missing history holds dependent writes, preserves the evidence, and never replays the intent.**
3. **Recovery does not wait for witnesses.** One may be offline, may have lost its copy, or may share the failure. A store that opens has passed its local check. That is no promise that everything ever acknowledged is there.

This RFC says what one statement is and what it can show. How a lost history is put together from several witnesses is the subject of [Causal reconstruction](causal-reconstruction-rfc.md). They are separate because the first is useful without the second: detecting a loss needs one digest, while undoing it needs the records or their causes.

## 2. The smallest case

Echo stores A, then B, and acknowledges B with a statement. The caller keeps the statement somewhere the rollback does not reach. Log and frontier go back to A.

| Who          | What they have                                                 | What follows                          |
| ------------ | -------------------------------------------------------------- | ------------------------------------- |
| Echo         | A, and a frontier that fits it                                 | The store is consistent up to A       |
| The witness  | A statement of this Echo that B was committed with parent A    | This Echo once attested to B          |
| A comparison | Both, and proof that they are about the same store and lineage | A witnessed successor of A is missing |

The last line depends on the lineage. Someone may have forked the history at A on purpose, or this may be a replica that is behind. A signature does not tell a rollback from a fork. It also does not show that the issuer was right, or who caused the difference.

## 3. What a save receipt is today

It is not such a statement ([WAL v2, section 3.4](wal-v2-rfc.md#34-what-does-a-caller-hold-after-a-save)):

- its commit is that of the worldline, not of the WAL, so it cannot be checked against the chain of commits;
- it is not signed, so it shows only what its holder says Echo said;
- it names no store, and no digest in the log does either. Two stores with the same inputs have equal digests. WAL v2 adds a storage lineage to its framing for this;
- it does not say whether the commit was durable.

A receipt can still be compared with a store through the worldline commit. If the store has that commit, the receipt is confirmed. If it does not, that is a reason to look and not a proof. **An existing receipt must never be treated as a statement of the kind proposed here.**

## 4. The proposed statement

It is a portable, signed record with one canonical encoding, a domain tag and bounded fields.

| Field                                                                                | Why                                                          |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------ |
| Issuer, key period, format, durability                                               | Who says it, and what kind of promise it is                  |
| Store, lineage, worldline, writer epoch                                              | To tell a rollback from a fork or an unrelated history       |
| Operation identity, digest of the request, decision, digest of the result            | To match the settlement without repeating its content        |
| WAL commit digest, its LSN, the digest of the commit before it, the worldline commit | To place it in the chain, and to link it to today's receipts |
| The rule for groups, and an optional inclusion proof                                 | To say what an acknowledgement of a group covers             |

The WAL commit digest proves where bytes were stored. The worldline commit, the state root and the result digest say what they mean, and two stores that were created apart can agree on those. The statement names both kinds and never derives one from the other. WAL v2 may yet split its commit digest into semantic, execution and storage commitments ([decision 7](wal-v2-rfc.md#decision-7-amended-the-format-is-not-frozen-before-the-scheduler-is-understood)), so this field waits for that.

It is issued only after the frontier that covers the commit is durable. A refusal, a speculative reading, or a receipt with unavailable evidence is no statement of a durable commit. A save that changed nothing qualifies only if its statement names a committed transaction. If the answer is lost on its way, there may be no witness at all.

A statement grants nothing and holds no content. It leaves out raw authority references and file names that are not needed. Its digests and positions are sensitive metadata.

## 5. Presenting it

1. **Authorize the presenter** for the scope it asks about, before comparing anything. Limit the input. A caller without authority gets one uniform denial, whether or not there is something to find.
2. **Verify the statement** against the known keys of the issuer and the period each was valid in. An unknown key or a bad signature gives a statement no force. "Could not verify" and "is false" are kept apart internally.
3. **Settle the lineage.** A higher tick proves nothing. In a graph, compare ancestry. Never invent an order for concurrent branches.
4. **Inspect one fixed generation** of the store, with its checkpoints. If continuity cannot be decided, say so. A commitment whose segment was reclaimed under a verified checkpoint is still confirmed.
5. **Record a contradiction** under the writer lease, after checking that neither the store nor the authority has changed. The evidence and the affected scope go to a journal outside the suspect history. If that write fails, the scope stays unavailable. The journal is read before the store opens for writing, so a restart clears no hold.
6. **Answer** with what the caller may know. The same statement presented again adds no hold, submits no work and moves no worldline.

| Finding              | Meaning                                                                         | Hold on dependent writes |
| -------------------- | ------------------------------------------------------------------------------- | ------------------------ |
| Confirmed            | The commitment is in the history, or under a verified checkpoint                | No                       |
| MissingHistory       | The history ends before a commitment it must contain                            | Yes                      |
| ConflictingHistory   | Another commit stands where this one must be. Both are kept, and none is chosen | Yes                      |
| Foreign              | The statement is about another store, lineage or branch. Nothing is imported    | No                       |
| InsufficientEvidence | Ancestry, durability or scope cannot be decided                                 | No                       |
| Unverifiable         | The statement does not verify                                                   | No                       |
| Denied               | The caller may not ask                                                          | No                       |

The lab adds NoWitness for silence, which shows nothing.

A finding of missing history is stronger than an unknown outcome. The operation is known to have been settled, so it must never be evaluated as new. A hold ends in one of two ways: the repaired history was verified, or someone with the authority recorded a change of lineage. A rollback is never quietly renamed a fork.

## 6. Keeping statements

A witness that keeps its statements in the same volume, snapshot or backup as the store keeps nothing independent. Two copies that are restored together are one copy.

A product that promises outside coverage has to wait until the witness has stored the statement before it says so. If the commit succeeded and the witness failed, the answer is "saved, not covered". That is never a reason to save again. A witness that prunes needs a proof for what it dropped, or it says which part it no longer covers. The latest digest alone does not answer questions about any earlier commit.

**WARP DRIVE keeps no such journal today.** It shows the receipt of the last proposal in memory, and it keeps records of refused and undecided saves, but nothing of successful ones. What a journal of settlements would need for each kind of recovery is in [Causal reconstruction, section 4](causal-reconstruction-rfc.md#4-what-a-witness-has-to-keep).

Continuum may carry statements between runtimes. The issuer's exact bytes are preserved, and a runtime's own reading of them is labeled as its own.

## 7. The experiment

`witnessed.py` in [the lab](causal-reconstruction-lab/README.md) presents one signed statement twice to stores that all pass their local check. It covers every finding above, and it checks the holds, the bytes afterwards, and that nothing was submitted. Eight controls show that Axio's receipts name what was wrong.

The issuer is synthetic, the comparison is between two images in memory, and the lineage is one simple sequence. Holds that survive a restart, revoked keys, checkpoints, real ancestry and any interface of Echo are not tested. A trusted adapter checks the signatures and makes the claims. Axio judges the claims and decodes nothing. A native Axio implementation that reads the statement and the log by itself is later work, and only that one could be evidence about Echo.

## 8. Before it is switched on

- **Echo** reproduces the rollback with a real statement and a separate process as the witness. It covers forks, lagging replicas, lost answers, checkpoints, and a kill while a hold is written. Submissions are counted at the admission port.
- **A witness** shows which statements survive when the store is restored from a backup.
- **Continuum** shows that a denial looks the same whether or not the history exists.
- **Axio** judges a campaign that was fixed outside the tested program, with its own decoder.

The first milestone is to detect a loss and preserve the evidence. Repair comes later.

## 9. Decisions for the owner

1. **Signing.** May Echo hold a signing key? Who issues, rotates and revokes it, and is it the store's key or the host's?
2. **Lineage.** WAL v2 gives a store its storage lineage. Who may record a fork, so that a rollback can be told apart from one? [WAL v2](wal-v2-rfc.md#still-open) leaves open which lineage a restored or copied store has, and the finding depends on the answer.
3. **Holds.** Which writes depend on a missing commit: the file, the worldline or the store? The proposal is the worldline.
4. **The journal of holds** can be lost in a second rollback. Is it enough that the witness can present again?
5. **Coverage.** Does any product promise it, and so wait for a witness before it answers?

## 10. What the draft had wrong

This RFC follows a draft of the owner of 2026-12-23. Its decision, protocol and findings are kept. Three assumptions do not hold in the code:

- It started from existing receipts with evidence that can be unavailable. The evidence that is available is not a WAL commit either (section 3).
- It bound a "commit identity" without saying which. Echo has two, and only the WAL commit pins the log.
- It bound the store's lineage as if Echo had one. No digest in Echo names a store.
