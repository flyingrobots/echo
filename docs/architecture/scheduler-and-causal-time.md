<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Scheduler time and causal time

- **Status:** Proposed, for the owner's review. Nothing here is implemented.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`. Every line number refers to that commit, and paths without a directory are in `crates/warp-core/src`.
- **Informs:** decision 7 of the WAL v2 RFC, as the owner amended it on 2026-12-23, [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)
- **Continues:** [flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206), which first reported that a reopened host has another tick than the live one
- **Would supersede, once accepted and implemented:** the parity rule in [ADR 0025](../adr/0025-scheduler-owned-executable-operation-actions.md) and in decision 6 of [the scheduler specification](../spec/scheduler-warp-core.md), and rule 6 of ruling C016 N1 in [One admission path](one-admission-path.md)
- **Related:** [Fixed timestep](../invariants/FIXED-TIMESTEP.md), [Merkle commit](../spec/merkle-commit.md), [WAL](../topics/WAL.md)

## 1. The problem

A scheduler pass that finds no work commits nothing and writes nothing. It still advances `GlobalTick` (`coordinator.rs:6401`). When a writer head has executable Actions and other ingress waiting together, the parity of `GlobalTick` decides which of the two runs (`head_inbox.rs:1246`). So a pass that did nothing can decide what happens next.

The count of such passes is not in the log. A restart sets `GlobalTick` back to the largest value that a recorded commit or attempt holds. The same log, the same waiting work and the same rule then give another order.

The smallest case has one commit in the log and two waiting requests: `A`, a compare-and-set of a node, and `N`, a native rule that hashes the value of the same node.

| Silent passes before the contest | Tick, if the process lives on | Runs first | Tick after a restart | Runs first |
| -------------------------------: | ----------------------------: | ---------- | -------------------: | ---------- |
|                                0 |                             1 | `N`        |                    1 | `N`        |
|                                1 |                             2 | **`A`**    |                    1 | **`N`**    |
|                                2 |                             3 | `N`        |                    1 | `N`        |
|                             1000 |                          1001 | `N`        |                    1 | `N`        |

When `N` runs first, `A` is refused, because the value it names has changed. When `A` runs first, both take effect. The histories, the decisions and the final states differ.

No unusual host is needed. `run_until_idle` returns only after a pass that found nothing, so an ordinary drain followed by a restart is enough.

## 2. What was reproduced

The Silent Scheduler Experiment is in `crates/warp-core/tests/executable_operation_pipeline/silent_scheduler.rs`. It runs nine workloads on a real host with a real filesystem log, each with 0, 1, 2 and 1000 silent passes at one place and with random numbers of passes at every place from four fixed seeds, all of it with and without restarts. It compares each run with the one that has no silent pass and no restart.

| What is compared                                           | A silent pass changes it                                                                | A restart after silent passes, except for refusals (see below) |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| Order of admission, when two categories wait               | Yes, for an odd number                                                                  | Goes back to the order without silent passes                   |
| Decisions and final state, when the two do not commute     | Yes, for an odd number                                                                  | Go back too                                                    |
| Worldline commits and tick receipts                        | Yes, with the order. Also for an even number, from the second Action on (see section 3) | Go back too                                                    |
| Operation receipts, causal receipt references              | Yes, always                                                                             | Go back too                                                    |
| Runtime state frontier (seen through the frontiers' root)  | Yes, always                                                                             | Goes back too                                                  |
| WAL commit digests                                         | Yes, always                                                                             | Differ in any case, since a restart starts a new writer epoch  |
| Simulation time that an application keeps in its own state | No                                                                                      | No                                                             |

In eight of the nine workloads a restart adds no difference of its own to the causal results. It removes the effect of the passes, and gives exactly the results of the run without them. The defect is that a process that lives on and one that restarts disagree.

The ninth, with refusals, shows that the passes need not be silent. A pass that only refuses a request at admission records the refusal and not its tick. A restart keeps the refusal and forgets the pass, so there it reverses the order even with no silent pass at all.

In the workload of section 1 the final commit is `4da1919f` without a silent pass, `52ce3ef3` after one, `e9bc8986` after two and `2aebaf90` after 1000. After one pass and a restart it is `4da1919f` again. The state is the same in all but the second.

Four further findings came out of the same tests:

- **Another worldline decides too.** The counter belongs to the whole runtime, so one commit on worldline 2 reverses the order on worldline 1.
- **A choice that yields nothing can starve the other category.** A pass whose Actions are all void records nothing. If the process restarts after each such pass, the tick is even each time, the Actions are chosen each time, and the other request never runs.
- **A silent pass can keep a host from opening a log.** Recovery refuses a host whose `GlobalTick` is above the recovered one (`trusted_runtime_host.rs:3409`). One silent pass on a new host is enough.
- **A recorded refusal can keep a log from opening.** This has nothing to do with passes. An Action that names a value its basis never held is refused with `PreconditionMismatch`, and the refusal is recorded. A host then refuses the whole log with "Action basis disagrees with reconstructed causal state" (`trusted_runtime_host.rs:6384-6389`), each time. Nothing is lost: the records stay whole and readable, and the same log opens once that check allows for such a refusal. The file aperture cannot send such a request today. It needs its own issue.

## 3. How the tick reaches the commit identity

The worldline commit hashes the state root, the parents, the patch digest and the policy, and, in version 3, the digest of the tick receipt. `GlobalTick` is in none of these fields. It arrives another way:

```mermaid
flowchart LR
    G[Global tick of commit n] --> B[Evaluation basis that names commit n]
    B --> I[Bytes of the next request]
    I --> N[Ingress id]
    N --> S[Submission id]
    S --> R[Attribution in the tick receipt]
    R --> C[Commit n + 1, hash v3]
```

An Action names the commit it was evaluated against, and that basis includes the tick of the commit (`echo_operation.rs:3731`, `:3759`). The basis is part of the request's bytes. The ingress id hashes the bytes, the submission id hashes the ingress id, the tick receipt lists the submission, and commit hash v3 covers the receipt (`snapshot.rs:774`).

So the first Action on a worldline is not affected, since its basis has no tick. From the second on, the identity of an Action, and of every commit after it, depends on how many passes found nothing before its parent was committed. An intent that names a causal parent receipt has the same property, because the reference holds the tick (`causal_receipt.rs:58`). A native intent without causal parents has neither, which is why [flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206) found equal commit hashes for one.

This also means that the tick cannot be taken out of one hash alone. The basis is input that a caller sends.

## 4. The audit

The jobs are: **pass**, a count of scheduler passes; **policy**, the state of a fairness rule; **order**, a position in history; **group**, which units shared a pass; **identity**, a part of a digest or a key.

| Use                                                                                                                              | Job today                   | What depends on it                                                         | What it becomes                                                                             |
| -------------------------------------------------------------------------------------------------------------------------------- | --------------------------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| Advance once per completed pass, `coordinator.rs:5807`, `:6401`. A failed pass is undone and does not advance                    | pass                        | Everything below                                                           | `SchedulerPass`, in the process only                                                        |
| Category choice, `coordinator.rs:5846`, `head_inbox.rs:1246`                                                                     | policy                      | Order of admission, decisions, state                                       | The head's fairness state                                                                   |
| Run id, `coordinator.rs:4731`, and through it the fault id, `:4742`                                                              | pass, identity              | Fault records in memory                                                    | `SchedulerPass` and an identity of the process. Never causal                                |
| Overflow of the counter, `coordinator.rs:5807-5814`                                                                              | pass                        | A runtime fault                                                            | The same for `SchedulerPass`; it no longer stops causal work for good, as a restart ends it |
| Strand settlement, one step per decision, `settlement.rs:1015`                                                                   | order, policy (by accident) | Tick of the imported entry, and the parity of the next contest             | No counter. The entry has its worldline tick                                                |
| Direct commit by the host, `trusted_runtime_host/direct_seam.rs:91`                                                              | order, policy (by accident) | The same                                                                   | No counter. It takes no turn, since it leaves no inbox                                      |
| Evaluation basis, `echo_operation.rs:3731`, `:3759`, resolved at `coordinator.rs:160`                                            | identity                    | Request bytes, ingress and submission ids, the next commit                 | Removed. The worldline tick and the commit already name the parent                          |
| Check that a stale basis is real, `echo_operation.rs:6273`; checks in recovery, `trusted_runtime_host.rs:7048`, `:7069`, `:7178` | identity                    | Refusal of a forged basis                                                  | Commit, state root and worldline tick are compared, as now                                  |
| Causal receipt reference, `causal_receipt.rs:58`, and its indexes, `coordinator.rs:2140`                                         | identity, order             | Causal parents of an intent, lookup of receipts, submission id             | Removed. The commit and the worldline tick after it remain                                  |
| Operation receipt, `echo_operation.rs:9561`; decision coordinate, `:6896`, `action_record.rs:1309`                               | identity, group             | Receipt digest                                                             | Removed from the semantic part. Round and category go to the execution part                 |
| Attempt record, `action_record.rs:2035`, `:2101`                                                                                 | identity, order, group      | Member-binding digest, recovery checks                                     | Replaced by round and category                                                              |
| Order check across the log, `trusted_runtime_host.rs:7977`                                                                       | order                       | Refusal of a reordered log                                                 | The rounds of each head increase by one                                                     |
| Recovery of the counter, `coordinator.rs:3198-3228`, `trusted_runtime_host.rs:1964`, `:3390`                                     | pass                        | The next choice after a restart                                            | Recovery folds the fairness state from the units                                            |
| Activation check, `trusted_runtime_host.rs:3409`                                                                                 | pass                        | Refusal to open a log                                                      | Compares the fairness state, never passes                                                   |
| Provenance entry and patch header, `provenance_codec.rs:122`, `:361`                                                             | order, group                | State delta digest, WAL payload                                            | Removed from both                                                                           |
| Runtime state frontier, `trusted_runtime_host.rs:12692`                                                                          | identity                    | Root of the affected frontiers, WAL commit digest                          | Removed. It already covers the commit and the worldline tick                                |
| Boundary digest of a tick record, `braid_shell.rs:1400`, `:1422`                                                                 | identity                    | Braid shells and members                                                   | Removed. The commits are covered already                                                    |
| Order in which recovered read observations are evicted, `observation_cache.rs:153`                                               | order                       | Which observations stay in the cache                                       | Position in the log                                                                         |
| Coordinate of a reading: `commit_global_tick` and `observed_after_global_tick`, `observation.rs:2002-2098`                       | group, pass                 | The artifact hash covers both (`:2104`)                                    | Removed from the hash. The pass may stay beside the reading as telemetry                    |
| Identity of a neighborhood site, `neighborhood.rs:523-524`                                                                       | identity                    | A silent pass renames the site although nothing in it changed              | Removed from the identity                                                                   |
| Query identity, `observation.rs:2255`                                                                                            | none                        | It already leaves `observed_after_global_tick` out, and a test guards that | Unchanged. The commit tick leaves it with the basis                                         |
| Scheduler status in the ABI, `echo-wasm-abi/src/kernel_port.rs:497-501`                                                          | pass                        | Hosts that show the scheduler                                              | `SchedulerPass`. This is the use the counter is right for                                   |
| Output of `warp-cli` and of the Edict operation runner                                                                           | group                       | People                                                                     | Worldline tick, and the round where there is one                                            |

A test-only use is not listed. In the row for boundary digests and those for site identities the finding comes from reading the code and has no test yet.

## 5. Definitions

- **`SchedulerPass`** counts how often this process ran the scheduler. It starts at zero in every process. It is telemetry, it is in no log and in no digest, and nothing but telemetry reads it.
- **`AdmissionRound`** counts the units that one writer head took from its inbox and that were recorded. A unit is recorded when it is written as a commit or as an attempt.
- **`WorldlineTick`** is the position of a commit on one worldline. Its meaning does not change.
- **Simulation time** is application state. A transition changes it, and nothing else does. Echo keeps no counter for it. [Fixed timestep](../invariants/FIXED-TIMESTEP.md) already says how an application derives it.

The law: **a scheduler pass that records nothing changes nothing that a causal decision can see.** That includes the category of the next unit, every identity except those of telemetry, and what a restart finds.

## 6. The fairness rule

### State and scope

Each writer head has one value: `last`, the category of its last recorded unit, or none. The category to try first is the other one. A head without a unit begins with Actions, as an even tick does today.

```text
for each runnable head, in canonical order:
    waiting := the categories that have a unit to offer
    if waiting is empty: continue
    first := if both wait: the category that is not `last`, else the one that waits
    for category in [first, then the other if it waits]:
        evaluate its unit
        if it is recorded, as a commit or as an attempt:
            last := category; round := round + 1
            break
```

`round` is not needed to choose. It lets a reader of the log check that no unit of a head is missing or out of order.

### What moves the state

| Event                                                                         | Recorded                   | Moves the state                            |
| ----------------------------------------------------------------------------- | -------------------------- | ------------------------------------------ |
| A commit from the inbox, also one in which every member was refused           | Yes                        | Yes                                        |
| An attempt, also one whose members all stay pending because the unit aborted  | Yes                        | Yes, to Actions                            |
| A unit in which every member is void                                          | No                         | No                                         |
| A refusal at admission. It is durable, but the request never reached an inbox | As a refusal, not a unit   | No                                         |
| A pass without work                                                           | No                         | No                                         |
| A direct commit by the host, or an entry that strand settlement appends       | Yes, but not from an inbox | No                                         |
| A pass that fails and is undone, or whose record cannot be written            | No                         | No, it is undone with the rest of the pass |

### Nothing starves

**Claim.** Take a head that stays runnable, a category `d` that has a unit to offer in every pass, and passes that do not fail. After at most one recorded unit of the other category, `d` is evaluated in every pass until one of its units is recorded.

**Proof.** Suppose the head tries the other category first. If that unit is recorded, `last` is the other category, so the next pass tries `d` first. If it is void, the same pass evaluates `d`. Now suppose the head tries `d` first. Either the unit is recorded, which ends the wait, or it is void. Then `last` does not become `d`, so `d` is not passed over for a turn it did not use. The other category may be recorded in that pass, and the next pass again tries `d` first. ∎

**The second step is not optional.** With `last` alone, a category whose units are all void would be chosen again in every pass, and the other would wait forever, also without a restart. Today's parity avoids that only while the process lives.

**Restarts change nothing.** `last` changes exactly when a unit is recorded, and recovery computes it from the same units. The process that lives on and the one that restarts hold the same value at each position in the log. If the process stops before the record is durable, the unit did not happen, and the same category is tried again.

The claim has three limits. It says nothing about order within a category: ingress ids decide there, and under a budget a steady flow of smaller ids can hold back a larger one, as today. It assumes that the pass ends, so a head that faults is outside it. And `d` being evaluated does not mean that its request succeeds.

### Several heads

The comment in `head_inbox.rs` asks for one counter for the whole runtime. The reason was a real defect in the rule before it, which used the parity of the **worldline** tick. Two heads that each commit once per pass move a shared worldline by two, so each head sees the same parity forever. Commit `4086a353b` replaced the worldline tick by the global one.

A value per head does not have this problem, because no other head can move it. It also removes the coupling between worldlines.

Between heads, Echo needs no fairness state. A pass visits every runnable head, so none waits for another. Two limits remain, and neither is new:

- Heads on one worldline run in a fixed order. The later head always sees the commit of the earlier one, so its requests are the ones that go stale. That is priority, not starvation.
- A filesystem log refuses a pass that would write two tick transactions (`trusted_runtime_host.rs:2952`). Two heads with work at the same time are therefore refused as a whole, in every pass, until one of them has none. If this is ever solved by serving one head per pass, the choice of the head becomes consequential, and needs a recorded state like the one above. Writing all units of a pass in one transaction needs none, and is what this page recommends.

## 7. How the state becomes durable

It already is. Each recorded unit shows its category: an attempt is always of Actions, and a commit from an inbox names its submissions, whose envelopes are in the log and all have one kind. Recovery folds them in log order. No record is written for a pass that recorded nothing, and none for the state itself.

That holds while recovery reads the whole log, as it does today. A checkpoint that stands for a part of the log has to carry `last` and `round` of every head.

WAL v2 should also write the round, the category and whether both categories waited into each unit. The first two let recovery check the fold and refuse a contradiction. The third cannot be derived: whether a request was waiting also depended on staging, on grants and on which heads were runnable. Without it, a reader cannot tell a turn that was given up from a rule that was broken.

## 8. The three commitments

| Commitment | Covers                                                                                                                                                                                               | Does not cover                                 | Today                                                                      |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------- | -------------------------------------------------------------------------- |
| Semantic   | The laws in force (rules, packages, policy), the causal parents, the admitted inputs, each decision, the patch and the resulting state                                                               | Ticks of the runtime, rounds, stores           | Worldline commit v3, once the basis and the receipt reference hold no tick |
| Execution  | The semantic commitment, or for an attempt its parent and members; the writer head, the round, the category, whether both waited; the consumed budgets; and the head's previous execution commitment | Silent passes, the process, where it is stored | Mixed into operation receipts, attempts and coordinates                    |
| Storage    | The records that carry the two above; the store and its lineage, the writer epoch, the segment, the position, and the previous storage commitment                                                    | Nothing below needs it                         | WAL commit digest, without the store                                       |

Each level names the one below it, and none names the one above. A semantic commitment can be checked without knowing how the work was scheduled, and an execution commitment without knowing which store holds it. Storage provenance is checked on its own, and does not enter an identity that two stores should agree on.

**The order of admission stays in the semantic commitment**, through the parents. It has to: `A` before `N` is another history than `N` before `A`. What leaves is the reason for the order. Two hosts that receive the same requests in different contests can still end in different histories. This design makes the choice repeatable; it does not make all choices equal.

## 9. What happens to identities and existing logs

Two changes have to be kept apart.

**The admission rule** changes no format and no digest. Existing logs open as before, since recovery replays recorded units and does not choose again. The next contest after opening may go the other way than parity would have sent it.

**Taking the tick out of identities** changes the request encoding, the ids that hash it, the receipt references, the operation outcome, the attempt record, the provenance entry, the frontier digest and the reading ABI. Under [One Current Version](../../AGENTS.md#one-current-version) all of them are replaced at once with new domains and magics, and the golden vectors with them. An older log is refused by name and left as it is. The owner's statement of 2026-10-19 that no saved history has to be kept was made before the file aperture wrote logs, so it needs to be confirmed, as the WAL v2 RFC asks as well.

It is one break if it happens together with WAL v2, and two if it does not.

### What WAL v2 depends on

| Part of the format                                                               | Depends on this design                                    |
| -------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Record header, trailer, lengths, the frontier file, segments, order of the syncs | No. They can be decided now                               |
| Payload of a submission                                                          | Yes: the request holds a basis                            |
| Payload of a tick: receipt reference, provenance entry, operation outcome        | Yes: the tick leaves                                      |
| Payload of an attempt                                                            | Yes: round, category and the waiting bit replace the tick |
| Root of the affected frontiers, and through it the commit digest                 | Yes: the runtime state frontier hashes the tick           |
| A checkpoint, when there is one                                                  | Yes: `last` and `round` of every head                     |

**The answer to decision 7** is neither of the two that it offers. Passes that record nothing are not written, and `GlobalTick` is not redefined to skip them. They stop mattering, because nothing causal reads a count of passes. The semantic and execution parts of a unit can then be rebuilt from the requests, the parent and the head's state.

One value keeps that from being complete. The sequence number of an attempt advances before the write and is never taken back (`trusted_runtime_host.rs:2848-2851`), so a failed write leaves a gap that a restart does not. The gap is deliberate. It keeps two attempts apart when the first write is uncertain. It has to be decided together with the freezing of the writer after a failed write in WAL v2, after which the round can take its place.

## 10. Telemetry

Operators keep what they have, and more plainly named. `SchedulerPass` counts passes, together with how many were silent, how many units were void, and the last pass that recorded something. The scheduler status in the ABI shows these. A trace of a pass may name the units it recorded; a unit never names its pass. Fault records keep a run id made from the pass and an identity of the process, because the pass alone repeats after each restart.

Telemetry may be written to a file of its own. It is never written to the causal log.

## 11. The smallest first change

**There is one that is safe before the rest:** the rule of section 6 with the fold of section 7, and nothing else. `admit_partitioned` takes the head's `last` instead of the tick, the scheduler offers the other category after a void unit, the value is part of the pass's checkpoint, and `enable_runtime_wal` sets it from the recovered units. `GlobalTick` stays where it is in every record and digest.

It touches `head_inbox.rs`, `coordinator.rs`, `trusted_runtime_host.rs`, their tests, the scheduler specification and none of the files that need a provider promotion. The estimate is 8 hours. It empties `admission-order`, `state` and `decisions` in the experiment's list of known violations. `semantic-commitments` stays until the tick leaves the identities.

Leaving out the second step to make it smaller would trade this defect for a worse one, as section 6 shows.

## 12. Alternatives

**Do not advance `GlobalTick` when a pass recorded nothing.** This is the strongest one. It is a few lines, it changes no format, and it repairs the order **and** the commit identities at once, since the counter then follows from the log. It loses on three points. It changes what a Tick means without saying so, and hosts that read the scheduler status would see it. The choice on one worldline, and the identities there, would still depend on commits on another. And a category whose units are void would keep the parity where it is and starve the other one, so it needs the second step of section 6 anyway. It is a sound emergency repair if the identities must be stable before WAL v2.

**Record every pass.** The counter would be durable, the rule could stay, and an auditor could see each pass. An idle host that runs 60 passes per second would write and sync 60 records per second, to preserve the fact that nothing happened.

**Serve both categories in every pass, Actions first.** This needs no fairness state at all: nothing to store, recover or verify, and nothing can starve. A filesystem log refuses it today, because the pass would write two tick transactions, and the work of one pass doubles. If WAL v2 can write all units of a pass in one transaction, this deserves another look before the fairness state enters the format.

**Prefer one category always.** No state, and starvation of the other one as soon as the first has a steady flow.

**One round for the whole runtime, counting recorded units.** It is durable, and it keeps worldlines coupled.

**Use the worldline tick.** It is durable too, and it is the rule that failed with two heads.

## 13. Decisions for the owner

1. **Do the first change now,** before WAL v2? Recommended: yes. It has no format cost and it repairs the wrong decisions.
2. **Take the tick out of the identities in the same break as WAL v2?** Recommended: yes, and freeze the outer format without waiting for it.
3. **Write round, category and the waiting bit into each unit?** Recommended: yes. The first two are redundant while the whole log is kept, and are there to be checked.
4. **All units of a pass in one transaction on a filesystem log?** Recommended: yes, in WAL v2. If so, decide between this design and "both categories in every pass" before the payloads are frozen.
5. **What becomes of the name `GlobalTick`?** Recommended: it is removed. Keeping it for telemetry would leave its old meaning in every reader's mind.
6. **The attempt sequence:** keep it, or let the round replace it once a failed write freezes the writer? Recommended: decide it with WAL v2.

## 14. Evidence and its limits

The experiment fails when an obligation is broken that is not on its list, and also when a repair leaves its entry behind. An implementation empties the list and does not touch the comparison. The tests named `known_defect_*` describe today's behavior and are replaced then.

The parity is the negative control: in every contested pass of every run, the parity of the tick alone predicts the category that ran.

`ECHO_SILENT_SCHEDULER_OUT=<file>` writes the raw observations. [The adapter to Axio](scheduler-time-model/README.md) derives eight obligations from them in another language and has Axio's evaluator judge them.

Not covered: state roots of the fixture nodes that are not reachable from the root, which a root does not cover, so the tests compare the stored atoms as well; strand settlement as a source of transitions, since no writer puts such an entry into the runtime log; restarts between two passes of a contest that has begun; passes that stop halfway; and the two consequences for reading and site identities, which were read and not run.
