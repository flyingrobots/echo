<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Causal reconstruction from several witnesses

- **Status:** Proposed, for the owner's review. Nothing here is implemented.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`, as audited in [RFC: Echo WAL v2](wal-v2-rfc.md)
- **Depends on:** [RFC: Witnessed commitments](witnessed-commitments-rfc.md), also proposed, for the signed statement that names what was lost
- **Related:** [the lab](causal-reconstruction-lab/README.md), the RFC on observer-relative equivalence and the experiment "The Missing Middle", both proposed for Continuum, and [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)

## 1. What is asked

A signed statement shows that history is missing. It does not bring the history back. This RFC asks for approval of a way to collect what several witnesses kept, build a candidate apart from the store, and report the strongest claim the evidence supports. Four rules hold throughout:

1. **We don't vote on what happened.** Ten equal copies are one copy, and a majority decides nothing. A record is accepted because it matches what the issuer signed.
2. **Recovery declares which equivalence it establishes.** "We recovered the history" is not an answer.
3. **An invalid packet is set aside and does not block a valid reconstruction. Two authenticated, incompatible commitments are a genuine dispute.**
4. **The original intents are never submitted again as a way to recover.** Putting a candidate in place needs an approval of its own.

It proposes no consensus, no quorum and no erasure coding, and it cannot create bytes from a digest.

## 2. Four levels

| Level             | The claim                                                                                        | What it leaves open                                     |
| ----------------- | ------------------------------------------------------------------------------------------------ | ------------------------------------------------------- |
| Existence         | The issuer attested that this operation was settled, with this decision, at this place           | Everything about the content                            |
| Semantic          | The candidate gives the same readings as the original, under one named observer                  | What that observer does not read                        |
| State             | The candidate has the same state root                                                            | How the state was reached, and in which transactions    |
| Exact transaction | The candidate has the bytes of the original transaction, and they match its authenticated digest | Nothing about that transaction, and all about its cause |

A level is claimed for a stated interval of a stated history. Exact transactions give the state, and the state gives every reading that depends only on it. The reverse never holds. Agreement at a low level never permits an action that needs a higher one.

"The same readings" is always relative to an observer, with its scope and its rules. Continuum's RFC on observer-relative equivalence defines that relation, and this page only uses it.

**Echo shows that the levels differ.** Observed in the audit: a log was cut and the save was made again, after scheduler passes that had committed nothing. The state root and the worldline commit came out equal. The transaction did not, because it holds the global tick, which also counts empty passes ([WAL v2, section 3.5](wal-v2-rfc.md#35-could-the-same-bytes-be-written-again)). That recovery reached the state and must not be reported as exact.

**It can be worse than that.** The global tick also decides, when two kinds of work are pending, which one runs next. A restart forgets empty passes. So a rerun in Echo can take work in another order and end in another state. Today a run of the law from intents alone may claim no level before its result was compared, not even state.

## 3. Two ways back

**From records.** Witnesses kept the transactions, or parts that together cover them. Each record is checked against the digest the issuer signed, whoever supplies it. This is what [the lab](causal-reconstruction-lab/README.md) does.

**From causes.** Nobody kept the transaction, but witnesses kept the inputs, the order, the law and outside observations. The law is run again, apart from the store. The model for this is the experiment **The Missing Middle** in Continuum: a ball rolls for five seconds, no witness holds any part of the lost ticks, and each knows one fact. Start and end position are enough to fix where the ball was at every whole second. They do not fix how many ticks that took. That is a semantic recovery, and a further fact makes it exact.

What a run of the law establishes is decided by comparison with the authenticated commitment. If the bytes match the signed digest, the transaction is exact, however it was found. If only the state root agrees, the claim is state. If several candidates remain, all of them are reported and none is picked. A run of Echo's law needs the order in which work was admitted, as evidence and not as a guess. How Echo will keep that order apart from the count of scheduler passes is investigated separately ([WAL v2, decision 7](wal-v2-rfc.md#decision-7-amended-the-format-is-not-frozen-before-the-scheduler-is-understood)), and this RFC relies on no particular answer.

A run in recovery is never a submission: it uses no admission path, issues no receipt and causes no outside effect.

## 4. What a witness has to keep

For one save of a file at `b8468ab7b`, which is two WAL transactions: the submission and its tick. "Statement" means the signed statement of [Witnessed commitments, section 4](witnessed-commitments-rfc.md#4-the-proposed-statement). Each row adds to the rows above it, except where it says otherwise.

| Level             | A witness has to keep                                                                                                                                                                                                                                                                                                            | What WARP DRIVE receives today                                                                                            |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Existence         | The statement, and the issuer's key with its period                                                                                                                                                                                                                                                                              | Operation, site, request digest, decision and worldline commit, all unsigned. This shows what WARP DRIVE says it was told |
| Semantic          | The site, the revision before and after, the **proposed bytes** and not only their digest, and the version of the aperture's contract                                                                                                                                                                                            | All of it passes through the mount. Nothing of a successful save is kept after the next one                               |
| State             | A verified starting state, and **every** operation that changed the worldline since then, from every client, with its canonical intent, and **the order in which they were admitted to ticks**, not only the order they were sent in. The state roots before and after, and the installed operation package and policy by digest | Its own saves and their state roots. Not the canonical intents, not the saves of others, not the package                  |
| Exact transaction | The encoded frames and commit records of both transactions, and the commit records from there to a signed commit digest. **This alone is enough**, without the intents and the package                                                                                                                                           | None of it. Echo returns no record and no WAL commit digest                                                               |

An exact transaction can also be made again from its causes. Then the state row is needed, and in addition every value that does not follow from the intent and the state: writer epoch, segment, LSNs, the digests of the previous frame and commit, the global tick, the sequence number of the action attempt, the generation of the submission and whether it was a duplicate, and which submissions shared the tick. Keeping the records is smaller and safer.

Three consequences for a journal of settlements in WARP DRIVE:

- A journal of what it receives today gives **no** level by itself. It is unsigned testimony. It helps to find a loss, and with the proposed bytes it lets a person restore a file by a new save, which is a new operation and not a recovery.
- With signed statements it gives existence. With the proposed bytes it also gives the content of the files it saved itself, and no more.
- State and exact transactions are beyond a single mount, since other clients write to the same worldline. They need Echo to hand out its records, or a replica of the log.

One commit digest pins the whole history before it, but it does not list it. A witness that holds only a digest can show that something is missing and cannot name the parts. The lab gives every witness the digest of each record. In Echo, that list would be the chain of commit records.

## 5. The protocol

1. **Fix the question.** Name the verified basis, the issuer, the store and lineage, the target commitment and the level that is wanted. Without a claim of continuity a shorter history may be a fork or a replica that is behind.
2. **Ask within the scope.** Ask for statements first, then for records by name. The question itself is disclosed only to those who may see it, and a missing answer must not reveal a hidden history.
3. **Judge each packet by itself**, as section 6 says.
4. **Close the dependencies.** Start from the verified basis and admit each record whose digest is expected and whose parents are all admitted, until nothing changes. Report what is missing apart from what is held and waits for a parent. The order of concurrent records is never guessed.
5. **Compare** with the signed target, and report the level that was reached, or that it was not.
6. **Restore separately.** Hold dependent writes, check the basis again, obtain the authority, publish a new generation and preserve the damaged one with all evidence. Outside effects are reconciled on their own.

## 6. Quarantine and dispute

The owner's ruling of 2026-12-23:

> Invalid packets should be quarantined without blocking a valid reconstruction. Two authenticated, incompatible commitments are a genuine dispute.

| What arrives                                                              | What happens                                                               |
| ------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| The sender may not take part                                              | The packet is set aside                                                    |
| The packet or its statement does not verify, or names another sender      | The packet is set aside                                                    |
| It verifies, but its form is wrong                                        | The packet is set aside                                                    |
| Its statement is authentic and about another store, worldline or interval | The packet is set aside                                                    |
| It verifies, and a record in it does not match the target                 | **That record is set aside. The statement and the other records are used** |
| Two authentic statements about the same interval name different records   | A dispute                                                                  |
| An authentic statement excludes the verified local basis                  | A dispute                                                                  |

**A wrong record in a signed packet** needs a rule of its own. The proposal rests on who vouches for what. The issuer's signature covers the history. The witness's signature covers only the packet it sent. So a record that does not match is no second version of history, and there is no dispute. The other records are safe to use, because each is checked against the issuer's digest and none is believed because of its sender. Setting the whole packet aside would lose the only copy of a good record for no gain in safety. The mismatch is reported with the name of the sender, whose signature proves that it sent it. What that means for trust in the sender is a decision for a person.

Setting aside is not deleting. What was set aside is kept with its reason, and a report says how much there was, to those who may know. Arrival order changes neither the result nor what is set aside.

**A dispute stops the reconstruction**, even if one of the candidates is complete, and preserves both statements. No packet can cause one without two genuine signatures of the issuer, or one against the local basis. A sender that may not take part cannot cause one. Its packet is kept, so an authentic contradiction in it is not lost, and somebody with the authority can admit it.

## 7. The experiment

Six made-up transactions form a small graph. The store has the first two and a frontier that fits them. Five witnesses each hold two of the four lost records and the issuer's signed list of all six digests.

```mermaid
flowchart TD
    A[100, kept] --> B[101, kept]
    B --> C[102: James, Pip, Luna]
    B --> D[103: James, Fable]
    C --> E[104: Fable, Astra, Luna]
    D --> E
    E --> F[105: Astra, Pip]
```

| Witnesses | Sets | Exact | Incomplete | No witness |
| --------: | ---: | ----: | ---------: | ---------: |
|         0 |    1 |     0 |          0 |          1 |
|         1 |    5 |     0 |          5 |          0 |
|         2 |   10 |     2 |          8 |          0 |
|         3 |   10 |     8 |          2 |          0 |
|         4 |    5 |     5 |          0 |          0 |
|         5 |    1 |     1 |          0 |          0 |

Four sets are enough and have no smaller set in them that is: James and Astra, Fable and Pip, Fable with Astra and Luna, and James with Pip and Luna. Every set gave the same answer in every order of arrival. Two well-chosen witnesses were enough while three others were not, so where copies are placed matters more than how many there are. Sixteen of 32 is a count of sets and no estimate of availability.

Quarantine was tested with 27 pairings of a sufficient set and one packet from outside it, altered and denied, at every place in the order, and with thirteen sets of signed packets for the rest of the table in section 6.

**What Axio does here.** Axio's evaluator decides, for each set, whether the evidence is enough to restore the exact history. A correct "incomplete" is therefore not eligible, and that is an expected result. The evaluator is given claims by a trusted research adapter, which reads the records and checks the signatures. That is not a native Axio implementation. A native one would decode Echo's records and check the statements by itself, against keys and a list of cases fixed elsewhere. The two must be named apart wherever a receipt is shown. In neither case is a receipt an approval to repair.

## 8. Before a native pilot

- A real rollback with witnesses in separate storage, and recovery in a process that sees neither the unselected evidence nor the original.
- Echo's own encoding, checkpoints, changed keys, and evidence that is out of reach told apart from evidence that does not exist.
- Late, repeated, contradictory and hostile answers, with limits on size and time.
- An outside observer that counts no submissions, sees the store unchanged, and finds the holds after a crash.
- The second way of section 3 with an Echo operation: remove every copy of a transaction, keep its causes, run the law apart, and report the level that was reached.

The pilot publishes no recovered history. Keeping copies stays voluntary unless a product promises recovery from outside.

## 9. Decisions for the owner

1. **A wrong record in a signed packet.** Is only the record set aside, as proposed, or the whole packet?
2. **The level Echo aims at.** Exact transactions need Echo to hand out its records. Is that wanted, and to whom? If not, existence and the content of single files is what a mount can offer.
3. **The journal in WARP DRIVE.** Should it exist before Echo signs statements, when it proves nothing by itself?
4. **Authority.** Every repair needs authority bound to the store, the damage, the plan and the basis ([WAL v2, decision 5](wal-v2-rfc.md#11-the-owners-decisions)). Who holds it for putting a reconstructed history in place, and who may settle a dispute?
5. **Lineage.** Does a store that was restored from witnesses keep its storage lineage? The proposal is that it does only if every restored transaction is exact, and that anything less starts a new lineage that names the old one.

## 10. What the draft had wrong

This RFC follows a draft of the owner of 2026-12-23. Its target, protocol and results are kept. These points changed:

- Its lab stopped at the first denied or invalid packet, so one bad sender could block everyone. The owner's ruling replaces that.
- It treated an issuer's statement with another basis as foreign. For the same store and interval it contradicts the local history, so it is a dispute.
- It named levels of claim without what a witness must keep for each in Echo. Echo hands out neither records nor their digests today, so only its synthetic witnesses could do what the lab does.
- It left "exact" for a run of the law to a later experiment. The audit shows where such a run in Echo falls short today (section 2).
