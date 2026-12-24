<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Scheduler time and causal time

- **Status:** The proposal of section 7 was accepted by the owner on 2026-12-23, with amendments (section 13). The first step of section 7 is implemented ([flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206)). Nothing else is, and the format of WAL v2 is not frozen.
- **Describes:** `flyingrobots/echo` at `b8468ab7b`. That is the code before the first step, so "today" means that commit, except in section 14. Every line number refers to that commit, and paths without a directory are in `crates/warp-core/src`.
- **Informs:** decision 7 of the WAL v2 RFC, as the owner amended it on 2026-12-23, [flyingrobots/echo#1789](https://github.com/flyingrobots/echo/issues/1789)
- **Continues:** [flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206), which first reported that a reopened host has another tick than the live one
- **Changed with the first step:** the meaning of `GlobalTick` in [Fixed timestep](../invariants/FIXED-TIMESTEP.md) and in the reading ABI, and the gaps in rule 6 of ruling C016 N1 in [One admission path](one-admission-path.md)
- **Will change, with the code that implements it:** the parity rule in [ADR 0025](../adr/0025-scheduler-owned-executable-operation-actions.md) and in decision 6 of [the scheduler specification](../spec/scheduler-warp-core.md), and the rest of rule 6. WAL v2 also ends the rule in ADR 0025 and the specification that a head serves one category in each pass, and the refusal in rulings C004, S1, and C016, N1, of a pass with more than one Tick transaction on a filesystem log. The two categories still never share a batch. Each of those texts now has a note that says which decision replaces it and which task implements that. Until then they describe the code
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

The Silent Scheduler Experiment is in `crates/warp-core/tests/executable_operation_pipeline/silent_scheduler.rs`. It runs twelve workloads on a real host with a real filesystem log. Each runs with 0, 1, 2 and 1000 silent passes at one place and with random numbers of passes at every place from four fixed seeds, all of it with and without restarts. Each run is compared with the one that has no silent pass and no restart.

Three separate causes came out.

**The parity chooses the category.** An odd number of silent passes reverses two waiting categories, as in section 1. In that workload the final commit is `4da1919f` without a silent pass, `52ce3ef3` after one, `e9bc8986` after two and `2aebaf90` after 1000.

**The tick in a basis chooses the winner inside a category.** An Action names the commit it was formed on, with that commit's tick. The request's id hashes that name, and settlement decides in the order of the ids (`echo_operation/settlement.rs:119`). Take k silent passes, then a commit, then two Actions `X` and `Y` that compare and set the same node:

| Silent passes before the parent commit | 0   | 1   | 2   | 3   | 4   | 6   | 8   | 1000 |
| -------------------------------------- | --- | --- | --- | --- | --- | --- | --- | ---- |
| Winner, if the process lives on        | Y   | X   | Y   | X   | Y   | X   | X   | X    |
| Winner, after a restart                | Y   | Y   | Y   | Y   | Y   | Y   | Y   | Y    |

Here the count matters and not its parity. There is only one category, so no rule about categories repairs it.

**A restart forgets what was waiting.** The log holds that a native request was accepted, and not that it was staged. After a restart Actions are admitted again by the next pass, while native work waits until the host stages it. With both waiting when the process stops, the live host runs `N` first and refuses `A`. The restarted one runs `A` first. No silent pass is involved. A host that stages everything again before its first pass gets the live order.

What a restart does otherwise: the tick goes back to the largest recorded one, and the results are exactly those of the run without silent passes. There is one exception. A pass that only refuses a request at admission records the refusal and not its tick, so a restart keeps the refusal and forgets the pass.

| What is compared                                       | Changed by silent passes                                                 |
| ------------------------------------------------------ | ------------------------------------------------------------------------ |
| Which category runs first                              | By an odd number                                                         |
| Which of two Actions wins                              | By any number, as the hash falls                                         |
| Decisions and final state                              | With either of the two                                                   |
| Worldline commits and tick receipts                    | With either, and for each Action formed on a later commit, in every case |
| Operation receipts, receipt references, the frontier   | Always                                                                   |
| WAL commit digests                                     | Always. A restart changes them too, since it starts a new writer epoch   |
| Simulation time that an application keeps in its state | Never                                                                    |

Further findings from the same tests:

- **Another worldline decides too.** The counter belongs to the whole runtime, so one commit on worldline 2 reverses the order on worldline 1.
- **Void work can starve the other category.** A pass whose Actions are all void records nothing. If the process restarts after each such pass, the Actions are chosen each time, and the native request never runs.
- **Direct commits can starve a category.** If the host commits once directly between every two passes, the tick has the same parity at each pass. With both categories refilled each time, eight passes ran eight Actions and no native request.
- **Void work could starve its own category. Repaired by [flyingrobots/echo#1834](https://github.com/flyingrobots/echo/issues/1834).** With a budget of one, a request that was void each time kept every Action with a larger id waiting, also in a process that lived on. An abort did not do this, since its violator is terminal. Now a void request does not use up the budget (section 6).
- **A silent pass can keep a host from opening a log** (`trusted_runtime_host.rs:3409`).
- **A recorded refusal could keep a log from opening. Repaired by [flyingrobots/echo#1829](https://github.com/flyingrobots/echo/issues/1829).** This has nothing to do with passes. An Action that names a value its basis never held is refused with `PreconditionMismatch`, and the refusal is recorded with that claim. Recovery required the claim to be true and refused the whole log, each time. Now it checks that the refusal was lawful at the reconstructed parent, and not that the claim was true, so such a log opens, also one written before the repair. For a request that commits, the claim must still be true. The writer does not check that for a compare-and-set whose expected value is right, so such a commit still keeps the log from opening (`known_defect_a_commit_with_an_invented_value_keeps_the_log_closed`).

**The file aperture.** Its saves are Actions, so the second cause applies to them. Two saves put into one pass by hand showed it: the winner changed with the number of silent passes, and not after a reopen. Its public calls decide each save before they take the next one, so no call reaches this today. That is a property of the calls and not of the runtime below them. The identities of saves do depend on silent passes today.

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

| Use                                                                                                                              | Job today                   | What depends on it                                                         | What it becomes                                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------- | --------------------------- | -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| Advance once per completed pass, `coordinator.rs:5807`, `:6401`. A failed pass is undone and does not advance                    | pass                        | Everything below                                                           | `SchedulerPass`, in the process only                                                                      |
| Category choice, `coordinator.rs:5846`, `head_inbox.rs:1246`                                                                     | policy                      | Order of admission, decisions, state                                       | A rule without a tick (section 7)                                                                         |
| Order inside a category, through the ids: `echo_operation/settlement.rs:119`, `head_inbox.rs` (pending work is kept by id)       | policy (by accident)        | Which of two requests wins                                                 | The ids no longer cover a tick                                                                            |
| Run id, `coordinator.rs:4731`, and through it the fault id, `:4742`                                                              | pass, identity              | Fault records in memory                                                    | `SchedulerPass` and an identity of the process. Never causal                                              |
| Overflow of the counter, `coordinator.rs:5807-5814`                                                                              | pass                        | A runtime fault                                                            | The same for `SchedulerPass`; it no longer stops causal work for good, as a restart ends it               |
| Strand settlement, one step per decision, `settlement.rs:1015`                                                                   | order, policy (by accident) | Tick of the imported entry, and the parity of the next contest             | No counter. The entry has its worldline tick                                                              |
| Direct commit by the host, `trusted_runtime_host/direct_seam.rs:91`                                                              | order, policy (by accident) | The same                                                                   | No counter. It takes no turn, since it leaves no inbox                                                    |
| Evaluation basis, `echo_operation.rs:3731`, `:3759`, resolved at `coordinator.rs:160`                                            | identity                    | Request bytes, ingress and submission ids, the next commit                 | Removed. The worldline tick and the commit already name the parent                                        |
| Check that a stale basis is real, `echo_operation.rs:6273`; checks in recovery, `trusted_runtime_host.rs:7048`, `:7069`, `:7178` | identity                    | Refusal of a forged basis                                                  | Commit, state root and worldline tick are compared, as now                                                |
| Causal receipt reference, `causal_receipt.rs:58`, and its indexes, `coordinator.rs:2140`                                         | identity, order             | Causal parents of an intent, lookup of receipts, submission id             | Removed. The commit and the worldline tick after it remain                                                |
| Operation receipt, `echo_operation.rs:9561`; decision coordinate, `:6896`, `action_record.rs:1309`                               | identity, group             | Receipt digest                                                             | Removed                                                                                                   |
| Attempt record, `action_record.rs:2035`, `:2101`                                                                                 | identity, order, group      | Member-binding digest, recovery checks                                     | Removed                                                                                                   |
| Order check across the log, `trusted_runtime_host.rs:7977`                                                                       | order                       | Refusal of a reordered log                                                 | The position in the log, and the chain of each worldline                                                  |
| Recovery of the counter, `coordinator.rs:3198-3228`, `trusted_runtime_host.rs:1964`, `:3390`                                     | pass                        | The next choice after a restart                                            | Nothing                                                                                                   |
| Activation check, `trusted_runtime_host.rs:3409`                                                                                 | pass                        | Refusal to open a log                                                      | Compares causal state, never passes                                                                       |
| Provenance entry and patch header, `provenance_codec.rs:122`, `:361`                                                             | order, group                | State delta digest, WAL payload                                            | Removed from both                                                                                         |
| Runtime state frontier, `trusted_runtime_host.rs:12692`                                                                          | identity                    | Root of the affected frontiers, WAL commit digest                          | Removed. It already covers the commit and the worldline tick                                              |
| Boundary digest of a tick record, `braid_shell.rs:1400`, `:1422`                                                                 | identity                    | Braid shells and members                                                   | Removed. The commits are covered already                                                                  |
| Order in which recovered read observations are evicted, `observation_cache.rs:153`                                               | order                       | Which observations stay in the cache                                       | Position in the log                                                                                       |
| Coordinate of a reading: `commit_global_tick` and `observed_after_global_tick`, `observation.rs:2002-2098`                       | group, pass                 | The artifact hash covers both (`:2104`)                                    | Removed from the hash. The pass may stay beside the reading as telemetry                                  |
| Payloads of head and snapshot readings, `observation.rs:1299-1313`                                                               | group                       | The payload, and with it the artifact hash                                 | Removed. They hold the worldline tick and the commit                                                      |
| Keys that group or match recovered members, `trusted_runtime_host.rs:2902`, `:4594`, `:6756`                                     | group                       | Members of one unit are found again                                        | The head, the commit and the worldline tick, which are in the keys already. An attempt needs its sequence |
| Identity of a neighborhood site, `neighborhood.rs:523-524`                                                                       | identity                    | A silent pass renames the site although nothing in it changed              | Removed from the identity                                                                                 |
| Query identity, `observation.rs:2255`                                                                                            | none                        | It already leaves `observed_after_global_tick` out, and a test guards that | Unchanged. The commit tick leaves it with the basis                                                       |
| Scheduler status in the ABI, `echo-wasm-abi/src/kernel_port.rs:497-501`                                                          | pass                        | Hosts that show the scheduler                                              | `SchedulerPass`. This is the use the counter is right for                                                 |
| Output of `warp-cli` and of the Edict operation runner                                                                           | group                       | People                                                                     | Worldline tick                                                                                            |

A test-only use is not listed. In the row for boundary digests and those for site identities the finding comes from reading the code and has no test yet.

## 5. Definitions

- **`SchedulerPass`** counts how often this process ran the scheduler. It starts at zero in every process. It is telemetry, it is in no log and in no digest, and nothing but telemetry reads it.
- **`AdmissionRound`** was meant for the case that turns are kept, which was not chosen (section 13). It counts the units that one writer head took from its inbox and that were recorded. A unit is recorded when it is written as a commit or as an attempt.
- **`WorldlineTick`** is the position of a commit on one worldline. Its meaning does not change.
- **Simulation time** is application state. A transition changes it, and nothing else does. Echo keeps no counter for it. [Fixed timestep](../invariants/FIXED-TIMESTEP.md) already says how an application derives it.

The law: **a scheduler pass that records nothing changes nothing that a causal decision can see.** That includes the category of the next unit, the winner between two requests, every identity except those of telemetry, and what a restart finds.

## 6. Four options, against the three causes

Three patches were tried on the unchanged experiment and then taken back: (a), (b), and (b) with the rule for void turns. They and their results are in [scheduler-time-model/trials](scheduler-time-model/trials/README.md). They say what an option does to the workloads. They are not implementations. In the table, _run_ means that a trial showed it, and _read_ means that it follows from the code or from the rule and nobody ran it.

| Option                                                     | Parity chooses the category | Tick chooses the winner      | Restart forgets staging | Direct commits starve a category | Changes the format of the log |
| ---------------------------------------------------------- | --------------------------- | ---------------------------- | ----------------------- | -------------------------------- | ----------------------------- |
| (a) take the tick out of the basis                         | no, run                     | **repairs**, run             | no, run                 | no, run                          | yes, read                     |
| (b) do not advance the tick on a pass that records nothing | **repairs**, run            | **repairs**, run             | no, run                 | no, run                          | no, run                       |
| (b) with the rule for void turns                           | **repairs**, run            | **repairs**, run             | no, run                 | no, run                          | no, run                       |
| (c) decide inside a category in the order of acceptance    | no, read                    | the order, not the ids, read | no, read                | no, read                         | the rule of replay, read      |
| (d) both categories in every pass, Actions first           | **repairs**, read           | no, read                     | mostly, read            | **repairs**, read                | with WAL v2, read             |
| A fairness value per writer head, computed from the log    | **repairs**, read           | no, read                     | no, read                | **repairs**, read                | no, read                      |

### (a) Take the tick out of the basis

The worldline tick, the commit and the state root still name the parent. In the trial the winner no longer changed, and neither did any commit of a workload without a contest between categories. The identity of a request then depends on nothing but its own history, not even on other worldlines. It is a break of the request encoding and of everything that hashes it, so it belongs with WAL v2. It changes no meaning of a Tick: a field leaves that only repeated what the commit already says.

### (b) Do not advance the tick on a pass that records nothing

The tick then counts passes that recorded a commit or an attempt. The log holds each such value, so the recovered tick equals the live one. In the trial every violation was gone in eleven of twelve workloads, the identities included. Only the interrupted contest was left. Of the other tests of `warp-core` and the file aperture's runtime, one failed: `reopen_restores_the_global_tick_of_durable_attempts` runs a pass that records nothing and expects the tick to move. The tests of `warp-wasm` were run with (b) and the void turns together, and passed.

An earlier version of this page rejected (b). That was wrong: it is the only option that repairs both choices without a new format of the log.

**It changes the meaning of `GlobalTick`, openly.** Today it is a coordinate of every completed pass. It would become a coordinate of passes that recorded something, and of the direct commits that advance it as well. These statements change with it:

| Statement                                                                                                                                             | What becomes wrong                                                                    |
| ----------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `latest_cycle_global_tick`: "Latest completed runtime cycle, even if no commit occurred" (`echo-wasm-abi/src/kernel_port.rs:497`)                     | It names the latest cycle that recorded something                                     |
| "`latest_cycle_global_tick = None` means the kernel has not completed a runtime cycle yet" (`kernel_port.rs:482`), and the same in the GraphQL schema | It stays `None` after any number of silent passes                                     |
| `last_quiescent_global_tick`: "Most recent cycle that transitioned the runtime into quiescence" (`kernel_port.rs:501`)                                | A silent pass that ends in quiescence reports the tick of an earlier cycle, or `None` |
| "global ticks for runtime-cycle correlation" ([SPEC-0009](../spec/SPEC-0009-wasm-abi.md), decision 4)                                                 | Silent cycles have no tick of their own                                               |
| "`GlobalTick` is scheduler-cycle correlation metadata" (`crates/warp-core/README.md:46`)                                                              | The same                                                                              |
| "alternates the selected category for every head on each scheduler pass" ([the scheduler specification](../spec/scheduler-warp-core.md), decision 6)  | It alternates over passes that recorded something, and a void turn passes on          |
| "advances once per scheduler pass" ([ADR 0025](../adr/0025-scheduler-owned-executable-operation-actions.md), and the comment at `admit_partitioned`)  | It does not advance on a silent pass                                                  |
| "A gap is allowed: an unrecorded idle or void pass leaves one" ([One admission path](one-admission-path.md), ruling C016 N1, rule 6)                  | Such a pass leaves no gap any more. Older logs have them                              |
| The rows for `GlobalTick`, `latestCycleGlobalTick` and `lastQuiescentGlobalTick` in [Fixed timestep](../invariants/FIXED-TIMESTEP.md)                 | As above                                                                              |

Operators who read passes from the tick need a counter of their own, or the silent passes become invisible. The experiment's `traces` obligation fails in the trials for exactly that reason.

**"No new format" is true of the log only.** The WASM ABI has to be considered apart from it:

- The shape of `SchedulerStatus` can stay, and the 55 tests of `warp-wasm` with its `engine` feature pass with (b) and the void rule. So no test pins what these fields say after silent passes. But two of its fields mean something else. `ABI_VERSION` (12) exists to detect a host that expects something different, so it should go to 13 even though no field is added. The change is then the constant and the test that pins it, the comments in `kernel_port.rs`, and the descriptions in `schemas/runtime/artifact-d-scheduler-results.graphql:105-113`.
- Putting `SchedulerPass` into `SchedulerStatus` costs more: a new field in the Rust type, in that schema, in the kernel of `warp-wasm` and in the fixture of `echo-wesley-gen`, and every host that decodes the status changes with it.
- **The counter can stay out of the ABI in the first step.** It is then readable on the runtime and on the trusted host, whose run report counts its passes already (`trusted_runtime_host.rs:475`). A WASM host loses the number of silent passes until the field comes. It still learns that a run ended and why, from `run_id` and `last_run_completion`. The field can come when `GlobalTick` leaves the ABI, since that changes the status anyway.
- Neither way needs a promotion of the provider. Its list of inputs (`schemas/edict-provider/components/v1/inputs.paths`) names the `Cargo.toml` of `warp-core` and `echo-wasm-abi` and all of `xtask/src`, but no source of these crates and no runtime schema. It would be needed only if one of the listed files changed.

It has four limits:

1. The tick still belongs to the whole runtime, so work on one worldline still renames requests on another and moves their contests. That is repeatable, since the work is in the log, but it is not local.
2. A direct commit by the host also moves the tick by one. If both categories refill and the host commits once between every two passes, the tick moves by two from pass to pass, its parity stays, and **one category never runs.** Today's rule has the same defect, and (b) inherits it (`known_defect_direct_commits_starve_a_category`: eight Actions in eight passes, no native request). Only tests call the direct commit in this repository, and gate G6 of [One admission path](one-admission-path.md) removes it.
3. An entry of strand settlement moves the tick without being in the runtime log. No writer puts one there today.
4. A pass of void work no longer changes the parity, so **void work would starve the other category in a process that lives on.** (b) must not ship without the next rule.

**The turn passes on when it is void.** If a head's Actions are all void and nothing is recorded, the same pass offers the other category. Only Actions can be void, so one direction is enough. Together with (b) this was tried as well: 27 changed lines, the same repairs, and the native request ran in the first pass. No workload of the trial had void work on one head beside work on another. What was implemented holds the second turn back until the whole pass has recorded nothing (section 7).

### (c) Decide in the order of acceptance

The log has that order, it is fair, and nobody can choose it by trying ids. It would repair the winner without a new byte. But Echo forbids it: "The runtime must not use arrival order" ([canonical inbox sequencing](../spec/canonical-inbox-sequencing.md), decision 4), and "Arrival order cannot decide scheduler order" ([ADR 0016](../adr/0016-continuum-transport-identity.md)). The reason holds here. Two hosts that receive the same set of requests in another order would come to different histories, where a content order gives one. It would also change the rule by which recovery replays existing batches, and commit identities would still depend on silent passes. The hash is not the fault. The fault is that the hash covers a runtime coordinate, and (a) and (b) remove that.

### (d) Both categories in every pass

The owner chose this for WAL v2 (section 13). Actions first, then the other category, in one transaction. No head needs a fairness value, nothing starves the other category, direct commits included, and no turn has to be explained in the log. An interrupted contest comes out the same, unless new Actions arrive before the host has staged the native work again. The price is a fixed priority: in every contest the Action wins. Today's log refuses two tick transactions in one pass, so it needs WAL v2. One transaction for the whole round also ends the limit in [flyingrobots/echo#819](https://github.com/flyingrobots/echo/issues/819). It does nothing about the winner inside a category, so it needs (a) or (b) beside it.

### A fairness value per writer head

Each head keeps the category of its last recorded unit and tries the other one first. Recovery computes the value from the recorded units. No other head can move it, which the comment in `head_inbox.rs` was afraid of: the parity of the **worldline** tick failed because two heads move it by two in each pass (commit `4086a353b`). A direct commit cannot move it either, since it leaves no inbox and takes no turn.

**No category starves.** Take a head that stays runnable, a category `d` with a unit to offer in every pass, and passes that do not fail. If the other category is tried first and recorded, the next pass tries `d` first. If it is void, the same pass offers `d`. If `d` is tried first and is void, the value does not change, so `d` is tried first again. So after at most one recorded unit of the other category, `d` is evaluated in every pass until one of its units is recorded. ∎

An earlier version of this page proposed this as the first change. It repairs only the first cause, and the starvation by direct commits. It is the right rule once the tick has gone and (d) is not taken. It can also replace the parity in the first step, beside (b): then neither another worldline nor a direct commit steers the choice of the category any more. That costs new code in recovery, which is dropped again if (d) comes.

### Neither repairs what was waiting

Whether a request waits depends on acts of the host that the log does not show: staging, installing a policy, installing a grant. The WAL has record kinds for tickets and staged ingress (`causal_wal.rs:432-434`), and nothing writes them. Until something does, a host that wants the live order has to install its packages and policies and stage all accepted native work before its first pass. That is a duty of the host, and no check enforces it.

### Order and starvation inside a category

The order stays as it is in every option above. The smallest ids go first, and under a budget a steady flow of smaller ids can hold back a larger one.

Void work had the same effect, and that is repaired without any state ([flyingrobots/echo#1834](https://github.com/flyingrobots/echo/issues/1834)). A void request does not use up the budget of its pass. If the unit records anyway, the next id joins it in the place of a void one, and the unit is then one that a larger budget would have admitted. If the first requests of a head are all void, its turn is given up as before, and its second turn goes on behind them, in the same category, before it offers the other one. Second turns keep the rule of section 7, so they add no record to a pass that has one. A pass can evaluate more than its budget, but never more than one batch for each head, which is 64 Actions. The void request stays pending, and each later pass evaluates it again. Behind 64 requests that are all void in each pass, the next one still waits, because nothing records that they were void.

## 7. The proposal

The owner accepted the first step now and the second with WAL v2. The alternatives at the end of this section were not taken.

**First step, now, without a new format of the log.**

1. The tick does not advance on a pass that records neither a commit nor an attempt.
2. When every head has had its turn and the pass has recorded nothing, each head whose Actions were all void takes a second turn, with the other category. The first of these turns that records ends the pass.
3. `SchedulerPass` counts all passes of the process for operators. It stays out of the ABI for now. `ABI_VERSION` goes to 13, because two fields of the scheduler status change their meaning.

It repairs the order of categories, the winner between Actions and the commit identities, for silent passes and for passes that only refuse at admission. It also repairs the starvation of one category by void work of the other, and the host that cannot open a log after a silent pass. It meets the acceptance that [flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206) has had from the start, that a reopened host has the live tick, without recording a pass. The estimate for this is 6 hours.

The second turns come after all first ones for a reason. A filesystem log takes one Tick transaction per pass and undoes a pass with more ([flyingrobots/echo#819](https://github.com/flyingrobots/echo/issues/819)). If a second turn could record beside the commit of another head, each pass would be undone, and the next one would be the same. If something was recorded, no second turn is needed: the tick moves, and the parity gives the next pass to the other category. The older limit stays: two heads whose first turns both record are refused, with or without void work.

It does **not** repair the interrupted contest, starvation inside a category ([flyingrobots/echo#1834](https://github.com/flyingrobots/echo/issues/1834) later did this for void work, up to one batch of it), the starvation of a category by direct commits, or the influence of other worldlines. The tick stays in every record and digest.

**With WAL v2.**

1. The tick leaves the basis (a) and every other causal record. What it does there today moves to the worldline tick, the position in the log and `SchedulerPass`.
2. The choice of the category gets a rule of its own, since no tick is left for it: (d), with a bound on the work of each category and with its priority as a versioned policy (section 13). The value per head was the alternative.
3. Staging becomes a record, so that recovery knows what was waiting.

If the owner does not want the meaning of the tick to change, even openly and for a time, the value per head can come first. It then repairs the first cause only, and two Actions still have a winner that depends on silent passes until WAL v2.

**Or wait for WAL v2 and change it once.** Every reader of the tick then changes one time, and the tick never has a meaning that lasts only until then. Until WAL v2 is done, silent passes go on choosing the order and the winner, and a host can still be kept from opening a log after one. The file aperture of today cannot reach the wrong winner through its public calls (section 2), which makes waiting easier to defend than it would be otherwise.

## 8. What a unit has to say

This section weighs what a turn in the log would have needed. WAL v2 has no turns (section 13), so only the last paragraph still applies.

A reader of the log should be able to tell a turn that was given up from a rule that was broken. "Both categories waited" is not enough for that: the same category twice in a row is lawful if the other one was void, and a violation if it was not.

With a value per head, each unit therefore says why the category whose turn it was did not run: it ran, nothing of it was waiting, or it had only void work. The round of the head and the category are written beside it, and recovery compares both with what it computes. The reason cannot be computed. It is the word of the host that ran the pass, because void can come from a failed allocation (`echo_operation.rs:7347-7361`), which leaves no other trace.

For the same cause no rule makes the choice repeatable in every sense. **Recovery** repeats it, because it replays recorded units and chooses nothing. **Another host** that runs the same requests can meet a void where this one did not, and then its history differs. With (d) the question of the turn disappears, and only this last point stays.

## 9. The three commitments

| Commitment | Covers                                                                                                                                                 | Does not cover                                 | Today                                                                      |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------- | -------------------------------------------------------------------------- |
| Semantic   | The laws in force (rules, packages, policy), the causal parents, the admitted inputs, each decision, the patch and the resulting state                 | Ticks of the runtime, turns, stores            | Worldline commit v3, once the basis and the receipt reference hold no tick |
| Execution  | The semantic commitment, or for an attempt its parent and members; the writer head; the consumed budgets; and the head's previous execution commitment | Silent passes, the process, where it is stored | Mixed into operation receipts, attempts and coordinates                    |
| Storage    | The records that carry the two above; the store and its lineage, the writer epoch, the segment, the position, and the previous storage commitment      | Nothing below needs it                         | WAL commit digest, without the store                                       |

Each level names the one below it, and none names the one above. Storage provenance is checked on its own, and does not enter an identity that two stores should agree on.

**The order of admission stays in the semantic commitment**, through the parents. It has to: `A` before `N` is another history than `N` before `A`. What leaves is the reason for the order.

## 10. Telemetry

Operators keep what they have, and more plainly named. `SchedulerPass` counts passes, together with how many were silent, how many units were void, and the last pass that recorded something. The scheduler status in the ABI shows these once the field is there (section 6). A trace of a pass may name the units it recorded; a unit never names its pass. Fault records keep a run id made from the pass and an identity of the process, because the pass alone repeats after each restart.

Telemetry may be written to a file of its own. It is never written to the causal log.

## 11. Existing logs and WAL v2

The first step changes no format of the log and no rule of a digest. It does change what the scheduler status of the WASM ABI means (section 6). Existing logs open as before, since recovery replays recorded units and chooses nothing. They hold ticks with gaps, and no check forbids those.

Taking the tick out changes the request encoding, the ids that hash it, the receipt references, the operation outcome, the attempt record, the provenance entry, the frontier digest and the reading ABI. Under [One Current Version](../../AGENTS.md#one-current-version) all of them are replaced at once, with new domains, magics and golden vectors. An older log is refused by name and left as it is. The owner's statement of 2026-10-19 that no saved history has to be kept was made before the file aperture wrote logs, so it needs to be confirmed. It is one break if it happens together with WAL v2, and two if it does not.

| Part of the format                                                               | Depends on this design                                                                                               |
| -------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| Record header, trailer, lengths, the frontier file, segments, order of the syncs | No. They can be decided now                                                                                          |
| How many tick units a transaction holds                                          | Yes: (d) and [#819](https://github.com/flyingrobots/echo/issues/819) need more than one                              |
| Payload of a submission                                                          | Yes: the request holds a basis                                                                                       |
| Payload of a tick: receipt reference, provenance entry, operation outcome        | Yes: the tick leaves                                                                                                 |
| Payload of an attempt                                                            | Yes: the tick leaves                                                                                                 |
| A record of staging                                                              | Yes: it is new                                                                                                       |
| Root of the affected frontiers, and through it the commit digest                 | Yes: the runtime state frontier hashes the tick                                                                      |
| A checkpoint, when there is one                                                  | Yes: it has to keep staged work that is still undecided, if it replaces the log that recorded it. It carries no turn |

**The answer to decision 7** follows from this. Passes that record nothing are not written. In the first step the tick is defined so that they do not count, and says so. With WAL v2 nothing causal reads a tick any more.

One value still keeps a rebuilt log from being equal in every byte. The sequence number of an attempt advances before the write and is never taken back (`trusted_runtime_host.rs:2848-2851`), so a failed write leaves a gap that a restart does not. The gap is deliberate: it keeps two attempts apart when the first write is uncertain. It has to be decided together with the freezing of the writer after a failed write.

## 12. Also considered

**Record every pass.** The counter would be durable and every rule could stay. An idle host that runs 60 passes per second would write and sync 60 records per second, to preserve the fact that nothing happened.

**Prefer one category always, without serving the other in the same pass.** The other one starves as soon as the first has a steady flow.

**Use the worldline tick for the parity.** It is durable and local, and it is the rule that failed with two heads.

## 13. The owner's decisions

The owner answered on 2026-12-23. Two answers cover the first four points and the sixth: "Approve recorded-round semantics now, including the WASM interface version change and a separate operational pass counter. WAL v2 serves both categories in bounded rounds, Actions first. Treat that priority as explicit, versioned execution policy. Preserve fairness, durable readiness evidence and atomic publication of consequential round results."

1. **`GlobalTick` stops counting passes that record nothing, before WAL v2: decided and implemented.** "Count only rounds that record consequential work." It comes with the void rule, with `SchedulerPass` as a counter of its own, and with `ABI_VERSION` 13 ([flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206)).
2. **The tick leaves the requests and all causal records, in the same break as WAL v2: decided** ([flyingrobots/echo#1830](https://github.com/flyingrobots/echo/issues/1830), [flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831)).
3. **Both categories in every round, Actions first, and all consequential results of a round in one transaction: decided, with three conditions** ([flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831)). The mechanism of turns goes: "Removing the turn-taking mechanism entirely is an elegant solution."
    - **The priority is a policy with a version.** "**Actions first is an explicit execution policy**. It should be versioned, documented and represented in the applicable execution semantics. Changing it later could change history." Which of the commitments in section 9 covers it is open. That a log written under another version is not replayed under this one without notice is a reading of this page, which [flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831) has as an acceptance.
    - **The work of each category in a round is bounded.** "Also require bounded work per category so a continuously replenished Action queue cannot monopolize a round." Actions that arrive during a round do not keep it from reaching the other category. The bounds themselves are not chosen.
    - **A round is published whole or not at all.** After a crash, the log has all of its consequential results or none.
4. **Staging is recorded, in WAL v2: decided.** The owner calls it "durable readiness evidence" ([flyingrobots/echo#1833](https://github.com/flyingrobots/echo/issues/1833)). [WAL v2, decisions 17 and 18](wal-v2-rfc.md#11-the-owners-decisions) limit it: the record tells a restarted host what was waiting, and is no permission to decide it. Work of which it is not established that it was never settled is held as uncertain. After a normal shutdown [a certificate](shutdown-certificate.md) can establish it. After a crash, what can is [open](wal-v2-rfc.md#still-open). Until then staging is a duty of the host. The documentation of `enable_runtime_wal` does not say so yet, and that issue adds it.
5. **The content order inside a category stays.** This was not asked again, since two accepted rules demand it (section 6). The owner said "Preserve fairness" and no more. This page reads that as fairness between the two categories. Within one, a steady flow of smaller ids can still hold back a larger one.
6. **The name `GlobalTick` goes with WAL v2: decided.** `SchedulerPass` remains as telemetry ([flyingrobots/echo#1835](https://github.com/flyingrobots/echo/issues/1835)).
7. **The attempt sequence: open.** It is decided with the freezing of the writer in WAL v2.

**Open for the format:** where the version of the policy stands, which commitment of section 9 covers it, and the layout of the payloads and of the staging record. The direction is decided and the format is not frozen.

## 14. Evidence and its limits

The experiment fails when an obligation is broken that is not on its list, and also when a repair leaves its entry behind. A repair empties entries and does not touch the comparison. The first step emptied all of them but the interrupted contest, and pointed the pass count at `SchedulerPass`, which a trusted host shows as `scheduler_passes()`. The tests named `known_defect_*` describe today's behavior and are replaced when it changes. One of them is the negative control: in every contested pass of one workload the parity of the tick alone predicts the category.

`fairness` allows a category two turns in a row when the other one had only void work. The first step can still break it in two cases. **After a void turn** the parity can give the native category a second turn although the Action is no longer void. No workload has that case, so the experiment would not show it. **With direct commits between the passes** one category can be passed over without any bound (section 6). The test `known_defect_direct_commits_starve_a_category` shows it on the code of today, and it passed unchanged in all three trials, so the first step does not repair it. By reading, a value per head or (d) rules out both cases.

`ECHO_SILENT_SCHEDULER_OUT=<file>` writes the raw observations. [The adapter to Axio](scheduler-time-model/README.md) derives eight obligations from them in another language and has Axio's evaluator judge them.

Not covered: options (c), (d) and the value per head, which were compared by reading; state roots of the fixture nodes that are not reachable from the root, which a root does not cover, so the tests compare the stored atoms as well; strand settlement as a source of transitions; passes that stop halfway; and the consequences for reading and site identities, which were read and not run.
