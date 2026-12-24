<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Causal reconstruction from several witnesses

- **Status:** Adopted by the owner on 2026-12-23 as a **provisional** design; who approves and which lineage results are decided (section 9). Nothing here is implemented.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`, as audited in [RFC: Echo WAL v2](wal-v2-rfc.md)
- **Depends on:** [RFC: Witnessed commitments](witnessed-commitments-rfc.md), whose direction is adopted and which is not implemented, for the signed statement that names what was lost
- **Related:** [the lab](causal-reconstruction-lab/README.md), the RFC on observer-relative equivalence and the experiment "The Missing Middle", both proposed for Continuum, and [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)

## 1. What is asked

A signed statement shows that history is missing. It does not bring the history back. This RFC describes a way to collect what several witnesses kept, build a candidate apart from the store, and report the strongest claim the evidence supports. Four rules hold throughout:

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

**What makes each level checkable.** A level may only be claimed against something the issuer signed:

| Level             | Compared with                                                                                                                                                      |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Existence         | The statement and its signature                                                                                                                                    |
| Semantic          | A signed digest of the reading, together with the observer and its version. Without one, a reading is only as good as a state or a transaction it was derived from |
| State             | A signed state root. A matching worldline commit serves too, if its parents, patch digest, policy and receipt digest are known, since it covers all of them        |
| Exact transaction | The WAL commit digest, which covers the records, or a signed digest of each record                                                                                 |

A level is claimed for a stated interval of a stated history. Exact transactions give the state, and the state gives every reading that depends only on it. The reverse never holds. Agreement at a low level never permits an action that needs a higher one.

"The same readings" is always relative to an observer, with its scope and its rules. Continuum's RFC on observer-relative equivalence defines that relation, and this page only uses it.

**Echo shows that the levels differ.** Observed for this RFC, with a throwaway test that is not included: a log was cut and the save was made again, after scheduler passes that had committed nothing. The state root and the worldline commit came out equal. The records of the transaction did not, because they hold the global tick, which also counts empty passes. [WAL v2, section 3.5](wal-v2-rfc.md#35-could-the-same-bytes-be-written-again) describes that cause and does not record this comparison. That recovery reached the state and must not be reported as exact.

**It can be worse than that.** The global tick also decides, when two kinds of work are pending, which one runs next. A restart forgets empty passes. So a rerun in Echo can take work in another order and end in another state. Today a run of the law from intents alone may claim no level before its result was compared, not even state.

## 3. Two ways back

**From records.** Witnesses kept the transactions, or parts that together cover them. Each record is checked against the digest the issuer signed, whoever supplies it. This is what [the lab](causal-reconstruction-lab/README.md) does.

**From causes.** Nobody kept the transaction, but witnesses kept the inputs, the order, the law and outside observations. The law is run again, apart from the store. The model for this is the experiment **The Missing Middle** in Continuum: a ball rolls for five seconds, no witness holds any part of the lost ticks, and each knows one fact. Start and end position are enough to fix where the ball was at every whole second. They do not fix how many ticks that took. That is a semantic recovery, and a further fact makes it exact.

What a run of the law establishes is decided by comparison with the authenticated commitment. If the bytes match the signed digest, the transaction is exact, however it was found. If only the state root agrees, the claim is state. If several candidates remain, all of them are reported and none is picked. A run of Echo's law needs the order in which work was admitted, as evidence and not as a guess. With WAL v2 no causal record holds a count of scheduler passes any more, and each round serves Actions first, by a policy that has a version ([WAL v2, decision 7](wal-v2-rfc.md#decision-7-amended-the-format-is-not-frozen-before-the-scheduler-is-understood)). As this page reads that, a run has to use the version that the lost history was made under. It still needs the order as evidence, because the policy does not say which work was there in which round.

A run in recovery is never a submission: it uses no admission path, issues no receipt and causes no outside effect.

## 4. What a witness has to keep

For one save of a file at `b8468ab7b`, which is two WAL transactions: the submission and its tick. "Statement" means the signed statement of [Witnessed commitments, section 4](witnessed-commitments-rfc.md#4-the-proposed-statement). Each row adds to the rows above it, except where it says otherwise.

| Level             | A witness has to keep                                                                                                                                                                                                                                                                                                            | What WARP DRIVE receives today                                                                                            |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Existence         | The statement, and the issuer's key with its period                                                                                                                                                                                                                                                                              | Operation, site, request digest, decision and worldline commit, all unsigned. This shows what WARP DRIVE says it was told |
| Semantic          | The site, the revision before and after, the **proposed bytes** and not only their digest, and the version of the aperture's contract                                                                                                                                                                                            | All of it passes through the mount. Nothing of a successful save is kept after the next one                               |
| State             | A verified starting state, and **every** operation that changed the worldline since then, from every client, with its canonical intent, and **the order in which they were admitted to ticks**, not only the order they were sent in. The state roots before and after, and the installed operation package and policy by digest | Its own saves and their state roots. Not the canonical intents, not the saves of others, not the package                  |
| Exact transaction | The encoded frames and commit records of both transactions, and the commit records from there to a signed commit digest. **This alone is enough**, without the intents and the package                                                                                                                                           | None of it. A save receipt has no record and no WAL commit digest. Only the program that hosts Echo can read them         |

An exact transaction can also be made again from its causes. Then the state row is needed, and in addition every value that does not follow from the intent and the state: writer epoch, segment, LSNs, the digests of the previous frame and commit, the global tick, the sequence number of the action attempt, the generation of the submission and whether it was a duplicate, and which submissions shared the tick. Keeping the records is smaller and safer.

The records are not out of reach in principle. The host interface already reads commits and frames ([trusted_runtime_host.rs:2045](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L2045), [3671-3679](https://github.com/flyingrobots/echo/blob/b8468ab7be7e6ebcdd9919b37fb3b516eee0ee36/crates/warp-core/src/trusted_runtime_host.rs#L3671-L3679)). It says of itself that this is what the log holds and not what is durable, and it knows no caller and no scope. An export to witnesses needs all three.

What this means for a journal in WARP DRIVE is in [Witnessed commitments, section 6](witnessed-commitments-rfc.md#6-keeping-statements).

One commit digest pins the whole history before it, but it does not list it. A witness that holds only a digest can show that something is missing and cannot name the parts. The lab gives every witness the digest of each record. In Echo, that list would be the chain of commit records.

## 5. The protocol

1. **Fix the question.** Name the verified basis, the issuer, the store and lineage, the target commitment and the level that is wanted. Without a claim of continuity a shorter history may be a fork or a replica that is behind.
2. **Ask within the scope.** Ask for statements first, then for records by name. Telepathy is proposed for finding whom to ask, Continuum for carrying the answers, and Keep for storing what a witness holds. The question itself is disclosed only to those who may see it, and a missing answer must not reveal a hidden history.
3. **Judge each packet by itself**, as section 6 says.
4. **Close the dependencies.** Start from the verified basis and admit each record whose digest is expected and whose parents are all admitted, until nothing changes. Report what is missing apart from what is held and waits for a parent. The order of concurrent records is never guessed.
5. **Compare** with the signed target, and report the level that was reached, or that it was not.
6. **Restore separately.** Hold dependent writes, check the basis again and start over if it changed, obtain the authority, publish a new generation and preserve the damaged one with all evidence. Outside effects are reconciled on their own.

## 6. Quarantine and dispute

The owner's ruling of 2026-12-23:

> Invalid packets should be quarantined without blocking a valid reconstruction. Two authenticated, incompatible commitments are a genuine dispute.

And later the same day, for packets whose sender may not take part as well:

> Invalid or unauthorized packets cannot veto valid reconstruction. Authenticated contradictions remain disputes.

| What arrives                                                                     | What happens                                                               |
| -------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| The sender may not take part                                                     | The packet is set aside and **not opened**                                 |
| The packet does not verify, names another sender, or its form is wrong           | The packet is set aside. **The issuer's statement in it is still judged**  |
| The issuer's statement does not verify, or its form is wrong                     | The packet is set aside                                                    |
| The statement is authentic and about another store, lineage or worldline         | The packet is set aside                                                    |
| It verifies, and a record in it does not match the target                        | **That record is set aside. The statement and the other records are used** |
| Two authentic statements name different records **at any place that both cover** | A dispute                                                                  |
| An authentic statement excludes the verified local basis                         | A dispute                                                                  |

**A wrong record in a signed packet** needs a rule of its own. The rule rests on who vouches for what. The issuer's signature covers the history. The witness's signature covers only the packet it sent. So a record that does not match is no second version of history, and there is no dispute. The other records are safe to use, because each is checked against the issuer's digest and none is believed because of its sender. Setting the whole packet aside would lose the only copy of a good record for no gain in safety. The mismatch is reported with the name of the sender, whose signature proves that it sent it. What that means for trust in the sender is a decision for a person.

Setting aside is not deleting. What was set aside is kept with its reason, and a report says how much there was, to those who may know. Arrival order changes neither the result nor what is set aside.

**The issuer's statement is judged apart from the packet around it.** Its own signature vouches for it, whoever carries it and however badly it was wrapped. Otherwise a broken wrapper would hide a genuine contradiction behind a reason like "unverifiable". Two statements are compared at every place they share, so a statement about a shorter or a longer interval can contradict too. If they agree, they are used together, and fields that say nothing about the history make no dispute. If the issuer attests to more than was asked for, the answer says so. If it attests only to a part, nothing is established about the target, not even that it existed, and the answer says how far the statements reach.

**A denied sender.** Its packet is kept unopened. The sender gets the uniform denial, and the asker's answer says only that a number of packets were not examined. So "reconstructed" means: from the evidence that was admitted. A contradiction in a denied packet stays unseen at this point, which is the price of the denial. **They cannot veto a repair,** however many there are. Anyone can send packets, so a repair that waited for a decision about each one could be blocked by strangers. Before a candidate is put in place, whoever decides about participation sets a cutoff: packets that arrive later do not count for this repair. Those before it may be admitted one by one, and the rest dismissed together in one act. The program that reconstructs dismisses none. A reading of this page, which the owner has not confirmed: the plan says how many were not examined, and that number is no reason to refuse it. The record names who did it, when, how many, and their digests. The packets are kept, so a contradiction can still be found afterwards. How to limit what is kept is open.

**A dispute stops the reconstruction**, even if one of the candidates is complete, and preserves both statements. It takes two genuine signatures of the issuer, or one against the local basis. A dispute ends when the person who runs the store settles it. The usual ways are a recorded fork, which makes one statement superseded, and a revoked key.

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

Quarantine was tested with 27 pairings of a sufficient set and one packet from outside it, altered and denied, at every place in the order, and with 26 sets of signed packets for the rest of the table in section 6. An earlier version of the lab restored the history although a genuine contradiction had arrived: in a packet with a broken signature, in one whose records were malformed, and in statements about a shorter and a longer interval. All four are disputes now.

**What Axio does here.** Axio's evaluator decides, for each set, whether the evidence is enough to restore the exact history. A correct "incomplete" is therefore not eligible, and that is an expected result. The evaluator is given claims by a trusted research adapter, which reads the records and checks the signatures. That is not a native Axio implementation. A native one would decode Echo's records and check the statements by itself, against keys and a list of cases fixed elsewhere. The two must be named apart wherever a receipt is shown. In neither case is a receipt an approval to repair.

## 8. Before a native pilot

- A real rollback with witnesses in separate storage, and recovery in a process that sees neither the unselected evidence nor the original.
- Echo's own encoding, checkpoints, changed keys, and evidence that is out of reach told apart from evidence that does not exist.
- Lineage and forks in the lab for several witnesses, which today compares only store and worldline. A superseded statement would still be a dispute there.
- Late, repeated, contradictory and hostile answers, with limits on size and time.
- An outside observer that counts no submissions, sees the store unchanged, and finds the holds after a crash.
- The second way of section 3 with an Echo operation: remove every copy of a transaction, keep its causes, run the law apart, and report the level that was reached.

The pilot publishes no recovered history. Keeping copies stays voluntary unless a product promises recovery from outside.

## 9. The owner's decisions

Made on 2026-12-23. **Provisional** means "Adopt as provisional design": later work starts from it, nothing is built, and it is decided again before anything is. Points 4 and 5 come from WAL v2 and are decided, not provisional.

1. **A wrong record in a signed packet: provisional.** Only the record is set aside, not the packet.
2. **Denied packets: provisional.** They stay unopened and are counted. Whoever decides about participation sets the cutoff and may dismiss them together, and never the program that reconstructs. They cannot veto a valid reconstruction. (Section 6)
3. **The level Echo aims at: provisional.** Existence first. After WAL v2, an export of complete records, only of durable ones and only to witnesses with explicit permission.
4. **Authority: decided.** The person who runs the store approves putting a reconstructed history in place, one plan at a time, and settles a dispute. Neither the program that reconstructs nor a witness does ([WAL v2, decisions 5 and 12](wal-v2-rfc.md#11-the-owners-decisions)).
5. **Lineage: decided.** A store that was restored from witnesses keeps its storage lineage only if every restored record is exactly the original. Anything less starts a new lineage that names the old one ([WAL v2, decision 13](wal-v2-rfc.md#11-the-owners-decisions)).

The scope of a hold, forks, signing and a journal in WARP DRIVE are among the decisions of [Witnessed commitments](witnessed-commitments-rfc.md#9-the-owners-decisions).

## 10. What the draft had wrong

This RFC follows a draft of the owner of 2026-12-23. Its target, protocol and results are kept. These points changed:

- Its lab stopped at the first denied or invalid packet, so one bad sender could block everyone. The owner's ruling replaces that.
- It treated an issuer's statement with another basis as foreign. For the same store and interval it contradicts the local history, so it is a dispute.
- It named levels of claim without what a witness must keep for each in Echo. Echo puts neither records nor their digests in a save receipt today, so only its synthetic witnesses could do what the lab does.
- It left "exact" for a run of the law to a later experiment. The audit shows where such a run in Echo falls short today (section 2).
