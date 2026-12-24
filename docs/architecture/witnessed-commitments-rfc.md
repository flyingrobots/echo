<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Witnessed commitments

- **Status:** Direction adopted by the owner on 2026-12-23, the rules on keeping statements as a **provisional** design (section 9). Nothing is built. Except for the point on forks, the owner decides again before anything is. Echo issues no signed statement today.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`, as audited in [RFC: Echo WAL v2](wal-v2-rfc.md)
- **Depends on:** [RFC: Echo WAL v2](wal-v2-rfc.md), whose design is accepted and whose format is not frozen, for a commit that is durable before it is acknowledged
- **Related:** [RFC: Causal reconstruction](causal-reconstruction-rfc.md), [the lab](causal-reconstruction-lab/README.md), [File aperture](../topics/FileAperture.md), [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)

## 1. What is asked

> An acknowledged event may outlive the runtime that acknowledged it.

Echo tells a caller that a save was committed. Then its whole store is rolled back, the log and its frontier together. Echo reopens and finds nothing wrong, because nothing inside the store can show the loss ([WAL v2, section 9](wal-v2-rfc.md#9-storage-profiles-and-the-limits-of-detecting-a-rollback)). The caller still remembers. The same section names a narrower case, in which only the frontier goes back and the last acknowledged save is damaged. Echo then sets that save aside as if it had never been acknowledged, and opens. A caller that kept a statement can contradict that too, and the copy that was set aside is part of the evidence.

This RFC describes a read-only way to present such a memory to Echo, and three rules for it:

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

| Field                                                                                                                                        | Why                                                                |
| -------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| Issuer, key period, format, durability                                                                                                       | Who says it, and what kind of promise it is                        |
| Store, lineage, worldline, writer epoch                                                                                                      | To tell a rollback from a fork or an unrelated history             |
| Operation identity, digest of the request, decision, digest of the result                                                                    | To match the settlement without repeating its content              |
| WAL commit digest, its LSN, the digest of the commit before it                                                                               | To place it in the chain                                           |
| The worldline commit with everything it is computed from: parents, state root, patch digest, policy, and the receipt digest where it has one | To link it to today's receipts, and to make a state root checkable |
| For a save: the observer, and the digest of what it reads afterwards                                                                         | To make a claim about content checkable without the whole state    |
| The rule for groups, and an optional inclusion proof                                                                                         | To say what an acknowledgement of a group covers                   |

**What the issuer signs decides what can be checked later.** The worldline commit alone does not authenticate a state root. It also covers the parents, the patch digest, the policy and sometimes the receipt digest ([snapshot.rs:746-793](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/snapshot.rs#L746-L793)). So the statement carries the state root itself, and the other parts so that it can be tied to the commit. In the same way, a reading is only authenticated if its digest was signed, together with the observer it belongs to. [Causal reconstruction, section 2](causal-reconstruction-rfc.md#2-four-levels) says which field serves which level.

The WAL commit digest proves where bytes were stored. The worldline commit, the state root and the result digest say what they mean, and two stores that were created apart can agree on those. The statement names both kinds and never derives one from the other. WAL v2 may yet split its commit digest into semantic, execution and storage commitments ([decision 7](wal-v2-rfc.md#decision-7-amended-the-format-is-not-frozen-before-the-scheduler-is-understood)), so this field waits for that.

It is issued only after the frontier that covers the commit is durable. A refusal, a speculative reading, or a receipt with unavailable evidence is no statement of a durable commit. A save that changed nothing qualifies only if its statement names a committed transaction. If the answer is lost on its way, there may be no witness at all.

A statement grants nothing and holds no content. It leaves out raw authority references and file names that are not needed. Its digests and positions are sensitive metadata.

## 5. Presenting it

1. **Authorize the presenter** for the scope it asks about, before comparing anything. Presenting is a permission of its own, see below. Limit the input. A caller without authority gets one uniform denial, whether or not there is something to find.
2. **Verify the statement** against the known keys of the issuer, the period each was valid in, and **the one lineage each speaks for**. A key of one lineage proves nothing about another. An unknown key or a bad signature gives a statement no force. "Could not verify" and "is false" are kept apart internally.
3. **Settle the lineage.** A higher tick proves nothing. In a graph, compare ancestry. Never invent an order for concurrent branches. If an authorized fork left the statement's lineage before the position it names, the statement is superseded. After several forks, the earliest common position along the ancestry counts, since a later fork at an earlier place gives up more of every older lineage. A replica that may be behind is no authority on what is missing.
4. **Inspect one fixed generation** of the store, with its checkpoints. If continuity cannot be decided, say so. A commitment whose segment was reclaimed under a verified checkpoint is still confirmed.
5. **Record a verified contradiction** under the writer lease, after checking that neither the store nor the authority has changed. If one has, inspect again from step 3. The evidence and the affected scope go to a journal outside the suspect history. If that write fails, the scope stays unavailable. The journal is read before the store opens for writing, so a restart clears no hold.
6. **Answer** with what the caller may know. The same statement presented again adds no hold, submits no work and moves no worldline.

| Finding              | Meaning                                                                                                                                                                                                       | Hold on dependent writes                              |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- |
| Confirmed            | The commitment is in the history, or under a verified checkpoint                                                                                                                                              | No                                                    |
| MissingHistory       | The authoritative history of this lineage ends before the position of a commitment it must contain, **however far before**                                                                                    | Yes                                                   |
| ConflictingHistory   | Another commit stands where this one, or its named predecessor, must be. Both are kept, and none is chosen                                                                                                    | Yes                                                   |
| Superseded           | An authorized fork left this lineage before the position. The statement stays true of the old lineage                                                                                                         | No                                                    |
| UnknownToFork        | As Superseded, but the position lies beyond the last one that the fork record knew. Either something was lost before the fork, or the old lineage went on elsewhere, for example because this store is a copy | No, but it is reported to whoever holds the authority |
| Foreign              | The statement is about another store, lineage or branch. Nothing is imported                                                                                                                                  | No                                                    |
| InsufficientEvidence | Ancestry, durability or scope cannot be decided, this is a replica that may be behind, or the store is closed by its own check                                                                                | No                                                    |
| Unverifiable         | The statement does not verify                                                                                                                                                                                 | No                                                    |
| Denied               | The caller may not ask                                                                                                                                                                                        | No                                                    |

The lab adds NoWitness for silence, which shows nothing.

**One save is two WAL commits,** the submission and its tick. The statement names the tick. After the save is lost, the history ends two commits before it, and the statement's predecessor is lost too. That is the ordinary case, and it is MissingHistory. The position is enough: a durable commit of this lineage beyond the end of its authoritative history cannot be absent. If the predecessor is out of reach, the answer also says that it is not known whether the remaining history joins the lost one.

A finding of missing history is stronger than an unknown outcome. The operation is known to have been settled, so it must never be evaluated as new.

### Four separate permissions

The owner decided that these are granted independently. None of them includes another.

| Permission       | What it allows, in the owner's words     |
| ---------------- | ---------------------------------------- |
| `PresentWitness` | "Present historical evidence"            |
| `Discover`       | "Discover resources within scope"        |
| `ReadHistory`    | "Observe authorized historical material" |
| `ApproveRepair`  | "Authorize a specific recovery plan"     |

- **Presenting needs no write authority.** "A witness shouldn't need write authority merely to establish that Echo has forgotten something."
- **A writer does not learn the finding by being a writer.** "Likewise, a writer doesn't automatically need to know whether a presented historical claim is valid." A reading of this page, which the owner has not confirmed: if a hold refuses its write, the answer says that writes are held, and not which claim was presented or what was found.
- **Presenting does not allow repair.** A verified statement can hold the store. It approves no plan.

Echo has a permission to discover in its read grants today. The other three do not exist. How each is granted ([flyingrobots/echo#1814](https://github.com/flyingrobots/echo/issues/1814) asks it for reading the past), and how much of the finding someone with `PresentWitness` alone is told, are open.

### How a hold ends

A hold names the lineage, the position and the commit. The same statement presented again adds none. **A known hold that is not resolved is never dismissed automatically,** neither by a restart nor by a recovery. It ends in one of three ways, each recorded:

1. **The history was repaired,** and a new inspection confirms the commitment. A repair that puts something else there leaves the hold.
2. **Someone with the authority recorded a fork** that leaves the old lineage before the contradiction. The old statement is then superseded, now and whenever it is replayed. A rollback is never quietly renamed a fork: the record says who decided it, what was given up, and **the last position that was known** then. A statement beyond that position does not vanish as superseded. It is reported as unknown to the fork, which is no claim that something was lost: the old lineage may have gone on elsewhere. **One loss stays hidden.** If lost commits were overwritten by others before the fork, their positions were known, and the statement is only superseded. It is proposed that the fork record also holds the digest of the last known commit, which would show a statement about that position to be different.
3. **Someone with the authority revoked the key** for the period of the statement. It no longer verifies. That also silences the honest statements of the same period, and with them the evidence of a real loss. So the holds and statements of that key are reviewed first, and the record names those that were given up. As this page reads the owner's rule on known holds, a hold that the record does not name stays.

**A hold must not be a way to stop a store.** It takes a caller who may present for this scope and a genuine statement of the issuer for this very lineage. An old statement about a position after the fork cannot hold a store once the fork is recorded. One about the common history before it still can, and should. **A stolen key can.** With it, and with a caller who may present, someone can name any position and hold the whole store until a person has reviewed and revoked the key. What remains is a store that somebody restored on purpose without recording it. It is held until they do, and that is the intention.

### How far a hold reaches

The chain of WAL commits is one for the whole store. If only the affected worldline is held, the others write on, at the positions where the lost commits belong. From then on the lost transactions cannot be put back exactly without removing newer acknowledged work.

| Hold            | What it keeps possible                                                            | What it costs                                                            |
| --------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| The whole store | Exact repair in place                                                             | Every writer waits for a person                                          |
| The worldline   | The others go on. The lost content can come back as a new lineage or as new saves | Exact repair in place is lost with the next commit                       |
| The file        | The same, for more writers                                                        | The same, and later saves of the worldline may depend on what is missing |

The owner decided for "initially fencing the whole store when authenticated evidence establishes a contradiction in its shared chain". Someone with the authority may then narrow the hold to the worldline when they accept that cost.

## 6. Keeping statements

A witness that keeps its statements in the same volume, snapshot or backup as the store keeps nothing independent. Two copies that are restored together are one copy.

A product that promises outside coverage has to wait until the witness has stored the statement before it says so. If the commit succeeded and the witness failed, the answer is "saved, not covered". That is never a reason to save again. A witness that prunes needs a proof for what it dropped, or it says which part it no longer covers. The latest digest alone does not answer questions about any earlier commit.

### A journal of settlements in WARP DRIVE

**WARP DRIVE keeps none today.** It shows the receipt of the last proposal in memory, and it keeps records of refused and undecided saves, but nothing of successful ones. What such a journal would give, by the levels of [Causal reconstruction](causal-reconstruction-rfc.md#4-what-a-witness-has-to-keep):

- **With what WARP DRIVE receives today, no level by itself.** It is unsigned testimony. It helps to find a loss, and with the proposed bytes it lets a person restore a file by a new save, which is a new operation and not a recovery.
- **With signed statements, existence.** With the proposed bytes and a signed reading it also gives the content of the files it saved itself, and no more.
- **State and exact transactions are beyond a single mount,** since other clients write to the same worldline. They need Echo to hand out its records, or a replica of the log.

The owner wants an interface for it before Echo signs anything: "WARP DRIVE should have an interface for retaining successful settlement evidence even before signed statements arrive. Unsigned evidence can be diagnostically useful, provided we don't promote it into independently authoritative proof." So such an entry helps a person to notice a loss and to look for it. As this page reads that, it is Unverifiable when it is presented: it holds no store and does not make an unknown outcome known. The interface is not designed here and is work of WARP DRIVE.

### Proposed roles of other systems

All three are proposals and nothing here depends on them. What each system can do today belongs in its own documentation.

- **Continuum** may carry statements between runtimes. The issuer's exact bytes are preserved, and a runtime's own reading of them is labeled as its own.
- **Telepathy** may find witnesses that a caller is allowed to ask.
- **Keep** may store a witness's statements and records. A second file in the same snapshot is still one copy.

## 7. The experiment

`witnessed.py` in [the lab](causal-reconstruction-lab/README.md) runs 34 trials. In 28 of them a statement, or none, is presented, the store is restarted and it is presented again. They cover every finding above, among them the loss of one save with both its commits. Six trials go further: a repair, a repair with another history, a fork and a revoked key, each first without authority, a fork after a loss that nobody knew of, and a history that is caught up between the inspection and the hold.

The store in the lab has an admission port that counts and a log that can be written. An observer reads both, not the report of the code under test. Fifteen controls run a wrong procedure on every trial, for example one that submits the operation again, cuts a conflict away, sees only the next commit, or loses its journal. Three change the evidence. Axio's receipts name what each one broke.

The issuer is synthetic, the store and its journal are objects in memory, and a restart does not read a disk. **A hold in the lab is only an entry in the journal. It blocks no write**, so nothing here shows that a hold protects anything. How far it reaches, checkpoints, ancestry that is more than a line of forks, the review before a key is revoked, and any interface of Echo are not tested either. A trusted adapter checks the signatures and makes the claims. Axio judges the claims and decodes nothing. A native Axio implementation that reads the statement and the log by itself is later work, and only that one could be evidence about Echo.

## 8. Before it is switched on

- **Echo** reproduces the rollback with a real statement and a separate process as the witness. It covers forks, lagging replicas, lost answers, checkpoints, and a kill while a hold is written. Submissions are counted at the admission port, and a hold is shown to refuse them there.
- **A witness** shows which statements survive when the store is restored from a backup.
- **Continuum** shows that a denial looks the same whether or not the history exists.
- **Axio** judges a campaign that was fixed outside the tested program, with its own decoder.

**Open for later design:** how the four permissions are granted, and how much a presenter is told (section 5). Also whether a statement about another worldline, which is Foreign today, should reveal a loss that concerns the whole store. The chain of WAL commits is shared, so it could. It would also tell a caller something about a worldline outside its scope.

The first milestone is to detect a loss and preserve the evidence. Repair comes later.

## 9. The owner's decisions

Made on 2026-12-23. **Decided** means the direction: "Adopt the architectural direction." **Provisional** means "Adopt as provisional design." Nothing is built on either, and both are decided again before anything is. **Point 3 is the exception:** it comes from decisions 12 and 13 of WAL v2, which are decided and not only a direction.

1. **Signing: decided.** "Per-store signing authority." A key for each store lineage, issued and revoked by the host, with a validity period in every statement. How keys are kept and rotated is open.
2. **Presenting: decided, as amended.** This page had proposed that those who may write to the worldline may present. The owner replaced that: "Define witness presentation as independently grantable authority. Presentation, discovery, historical reading and repair approval are separate permissions." (Section 5)
3. **Forks: decided, by [WAL v2, decisions 12 and 13](wal-v2-rfc.md#11-the-owners-decisions).** The person who runs the store records one, one plan at a time. Which lineage a moved, copied or restored store has is decided there too.
4. **How far a hold reaches: decided.** The whole store first, for a verified contradiction in its shared chain. An authorized person may narrow it to the worldline and accepts the loss of exact repair in place. The price is that a stolen key can stop every writer until it is revoked.
5. **The journal of holds: provisional, as amended.** "Losing a recovery hold during another rollback is a documented limitation of the initial implementation. A known unresolved hold must never be automatically dismissed during normal recovery." If the store and the journal go back together, the hold is gone and nothing says so. The witness has to present again, and may no longer exist. The journal is kept outside the store's snapshot where that is possible.
6. **Coverage: provisional.** No product promises it for now, so none waits for a witness before it answers.
7. **A journal in WARP DRIVE: provisional, as amended.** This page had proposed to wait for signed statements. The owner wants an interface before that, for diagnosis and never as authoritative proof. (Section 6)

## 10. What the draft had wrong

This RFC follows a draft of the owner of 2026-12-23. Its decision, protocol and findings are kept, with Superseded and UnknownToFork added for old statements after an authorized fork. Three assumptions do not hold in the code:

- It started from existing receipts with evidence that can be unavailable. The evidence that is available is not a WAL commit either (section 3).
- It bound a "commit identity" without saying which. Echo has two, and only the WAL commit pins the log.
- It bound the store's lineage as if Echo had one. No digest in Echo names a store.
