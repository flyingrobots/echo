<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# How the file-aperture contract names files

- **Status:** Proposed. **Not accepted and not implemented.** The owner accepts or amends it under flyingrobots/echo#1770. Nothing here describes what Echo does unless it says "today".
- **Date:** 2026-12-23
- **Depends on:** [File aperture](../topics/FileAperture.md), and [action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks).
- **Related:** [The direct read of one atom](one-admission-path.md#the-direct-read-of-one-atom), and [ADR 0024](../adr/0024-anchored-node-creation-from-absence.md), whose creation program this adds a program beside.

## Recommendation

**Each name is one record. One new fixed runtime operation decides a change to at most three records, all or nothing.** A name's record stays when the name is vacated, and says that it holds nothing. A file's record stays when the file is removed, and says that it has ended.

The new operation is not only for a rename. Creation needs it too, because no fixed operation today links a new record to the state root. So does removal, because it depends on two records: the name, and the content somebody may have saved. flyingrobots/echo#1774 holds that operation today and comes last. It has to come first.

## What the runtime does today

Everything here was read or run at `0a6a1eb41`. Paths are under `crates/warp-core/src/` unless they say otherwise. P1 to P7 are throwaway tests, described under [Evidence](#evidence).

| Fact                                                                                                                                                                                                                               | Where                                                                                  |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| The contract has one kind of proposal, for the content of a bound site. It has no name, directory or mode. The only metadata is a length.                                                                                          | `crates/echo-file-aperture/src/aperture.rs:18`, `lib.rs:844` and `lib.rs:445` there    |
| The runtime binding knows the files its genesis lists, and no others.                                                                                                                                                              | `crates/echo-file-aperture-runtime/src/aperture.rs:128`                                |
| A fixed operation writes one record: it replaces the atom of a node, or creates a node with its atom. Neither makes an edge or deletes anything.                                                                                   | `echo_operation.rs:716` and `:725`, `echo_operation/admitted_evaluator.rs:542`         |
| A node that was created that way is outside the state root, and so is every later save of it.                                                                                                                                      | `snapshot.rs:443`, P1                                                                  |
| A basis for absence works. It outlives unrelated commits. A rival is refused as stale in a later Tick, also with identical bytes. In the same Tick one of the two gets a footprint conflict.                                       | `echo_operation.rs:6154` and `:6278`, P2                                               |
| Two operations in one Tick are two decisions. A rename made of two can be half refused.                                                                                                                                            | P3                                                                                     |
| An operation can also carry an observation of other records. That guards a second record, but it is limited to 4,096 bytes, and it compares values only: a change that was undone before the operation's own basis goes unnoticed. | `echo_operation/observed.rs:16` and `:213`, P4, P5                                     |
| A removal that wrote the name alone would leave saves valid. One would then commit to a file no name leads to.                                                                                                                     | P6                                                                                     |
| A node's type is a slot of its own. Writing it ends every older basis for the node's atom, keeps the atom and moves the state root. The compare-and-set refuses a node of another type.                                            | `echo_operation.rs:6278`, `echo_operation/admitted_evaluator.rs:563`, P7               |
| An authored effect can write several records and edges in one commit. It is refused if anything was committed since its basis, and its input is at most 64 KiB, while a file can have 1 MiB.                                       | `echo_operation.rs:5237` and `:214`, `crates/echo-file-aperture-runtime/src/lib.rs:37` |
| A read under a grant answers `Denied` for a node that does not exist, also to a caller whose grant covers it.                                                                                                                      | `trusted_runtime_host/granted_read.rs:159`                                             |

## The shapes, weighed again

| Shape                                     | What decides against or for it                                                                                                                                                                                                                                                                                                                                                                                                                |
| ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A directory is one record                 | Two unrelated new files collide, and retrying the refused one unasked is the silent rebase the owner ruled out. It does not even avoid the new operation: a created file still has to be linked, and a removal still depends on the file's content.                                                                                                                                                                                           |
| **Each name is one record**               | Unrelated names never collide. Every change is one decision over two or three records. It needs the new operation.                                                                                                                                                                                                                                                                                                                            |
| An authored effect                        | Any unrelated commit refuses it, and a file above 64 KiB does not fit in it. Fixing both is more work than the fixed operation, and most of it serves other users.                                                                                                                                                                                                                                                                            |
| Each file's record says which name it has | Found while looking for a better one. A name counts as held only when its record and the file's record agree, so writing the file's record alone moves it. An ordinary rename is then atomic with today's one-record operations. It fails for a rename over another file, which has to end that file in the same step. It also takes several commits for one request, each with its own crash states, and it still links nothing to the root. |

What speaks against the recommendation: it gives the runtime a wider kind of write, and it leaves a record behind for every name and file that ever existed. The state root is computed over them all.

## The records

```mermaid
flowchart LR
    R["Group: root"] --> A["Name 'a'<br/>holds file F1"]
    R --> B["Name 'b'<br/>holds nothing"]
    R --> D["Name 'docs'<br/>holds group G"]
    A --> F1["File F1<br/>content, live"]
    B --> F2["File F2<br/>content, ended"]
    D --> C["Name 'c' in G<br/>holds file F3"]
    C --> F3["File F3<br/>content, live"]
```

An arrow is an edge that is made with the record it leads to and never changes. It keeps the record under the state root and says nothing else. **What a name holds is in its record, and only there.** After a rename a file is still linked from the name it was created under.

- **A name** is a label in a group. The label is 1 to 1,024 bytes that the contract compares and does not interpret. Different bytes are different names. What a separator, `..`, letter case or an unusable label means is the host's to present.
- **A name's record** is identified by its group and label. It holds the label, what the name leads to, and a counter that every write increases. It leads to a file, a group or nothing.
- **A file** is a causal site. The aperture derives the identity of a new one from the operation ID, which is never used for two inputs. So a retry names the same file, and two proposals never do.
- **An ended file** keeps its content. It can be read by its causal site. That reading says it has ended and gives no basis.
- **A group** is what a directory becomes. It has an identity and no record of its own: the names in it are linked from the name that holds it, and those in the root group from the worldline's root. It never ends, so a request to remove, rename or replace one is malformed. See [decision 4](#decisions-for-the-owner).

The three identities stay apart. The file is the logical content. The name's record is the namespace binding. A `FileSiteBinding` joins a mount's host object to a file, is private to that mount, and is the subject of flyingrobots/echo#1767 and flyingrobots/echo#1768. No change to a name declares, moves or ends one. After a creation the host declares a binding to the site its receipt names.

### No file has two names

A creation gives a new file its one name. A rename takes the name away where it gives another. A removal and a replacement take it away and end the file. **No request gives an existing file a further name, or gives an ended file a name again.** So no sequence of decisions leads two names to one file, and none makes two files of one. The aperture crate keeps this rule, because it alone composes these operations. The runtime cannot check it, because it does not know what the records mean.

An observation of host material never makes, moves or ends a name. A closed descriptor or a file missing on the host proposes nothing.

### How long a basis holds

Reading a name gives what it holds and a basis token. "It holds nothing" is an ordinary answer with an ordinary token, whether the name never existed or was vacated.

A token holds until its record is written, and not longer: a name that was taken and vacated again is another state. Commits to other records do not end it. The runtime's conditions for that are those of the direct read: the same writer head, a record in the worldline's root warp, retained history that shows no write since, and a read budget that covers reading the record again.

**One request can carry tokens from different reads.** A workspace sees a name when it lists it and the content when it opens the file. So the operation needs the coordinate of the read for each record. One coordinate for all is wrong both ways: the oldest one refuses a token that was fresh, and the newest one misses a change that was undone in between (P5).

After a restart the aperture knows none of its tokens until the record is read again, as for content today. The counter lets a host that wrote it down see whether the name changed meanwhile. Content has no such counter yet.

## The four changes

Each is one request with one operation ID, and one commit or none. "Name basis" and "content basis" are tokens of a reading. In every row an unknown token is `Obstructed` as an unknown basis, a missing capability is `Obstructed` as a policy denial, and a rival in the same Tick can be a footprint conflict instead of a stale basis.

| Change                          | Basis                                                    | Request                                | Refused as stale when                                                             | Recovery shows                                            |
| ------------------------------- | -------------------------------------------------------- | -------------------------------------- | --------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Creation                        | The name held nothing                                    | Name, bytes or "a group"               | The name was written since, also with identical bytes, also if it is vacant again | The name with the new file and its bytes, or neither      |
| Removal                         | The name held file F, and F's content                    | Name                                   | The name was written, or F was saved                                              | The name holds nothing and F has ended, or both as before |
| Replacement that keeps the file | F's content                                              | The content proposal that exists today | F was saved, or has ended                                                         | The new bytes or the old                                  |
| Replacement by a new file       | The name held F, and F's content                         | Name, bytes                            | The name was written, or F was saved                                              | The name with the new file and F ended, or both as before |
| Rename to a free name           | The old name held F, the new one held nothing            | Both names                             | Either name was written                                                           | F under exactly one of the two names                      |
| Rename over file T              | The old name held F, the new one held T, and T's content | Both names                             | Either name was written, or T was saved                                           | F under the new name and T ended, or all three as before  |

A committed receipt names the file and carries a new basis for each name it wrote, so the next change needs no read. A rename needs no content basis for F and ends none: a save and a rename of one file both commit, in either order.

### The cases by name

| Case                                                              | Answer                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Two creations of one name with identical bytes                    | Two proposals. The first commits. The second is refused as stale and keeps its own operation ID and receipt.                                                                                                                                                                                                                                                                                                                                              |
| A removal of a file that was saved in between                     | Refused as stale. The save and the name stand.                                                                                                                                                                                                                                                                                                                                                                                                            |
| A save that arrives after the removal                             | Refused as stale, because the file has ended.                                                                                                                                                                                                                                                                                                                                                                                                             |
| A rename whose new name was taken in between                      | Refused as stale. Both names are as the other proposer left them.                                                                                                                                                                                                                                                                                                                                                                                         |
| A creation after an admitted removal                              | A new file with a history of its own, on a basis read after the removal or carried by its receipt.                                                                                                                                                                                                                                                                                                                                                        |
| A rename whose old name is made again before anything is proposed | Echo has decided nothing yet, and the last admitted namespace still has F under the old name. The host chooses what to propose. By WARP DRIVE's rule that is a save of F for the old name and a creation for the new one. If the user wants the other reading, it is the rename first and then a creation on the basis in its receipt. A creation proposed before that rename has no basis, because the name is held. In no order does F have both names. |

### What a denial tells

Authority is decided before the name, the group, the token or the operation ID is looked at. The denial is the same for a name that is held, vacant or never used. A listing leaves out what its caller may not discover, with no count and no error. A listing is a reading and never a basis: "nothing else is in this group" cannot be proposed on.

"This name holds nothing" is itself a disclosure, so it needs authority to discover. Today the runtime gives an authorized caller the same `Denied` for a missing node as for a forbidden one. No basis for absence can be issued on that. This is the second change the core needs. Answers are equal, and the time they take may differ, as for the direct read.

### After a crash

One operation is one runtime transaction, so its records become durable together.

| The process stops                                      | The next open shows                                                                                        |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------- |
| Before the submission is in the log                    | The names as before. The proposal was never made.                                                          |
| After that, and before the Tick's commit record        | The names as before, until the open decides the submission, which it does before anybody reads.            |
| When the commit record was written and its sync failed | All of the decision or none of it. The live host shows none, and answers that the settlement is not known. |
| After the sync, before the reply                       | All of the decision. The same operation ID gets the first receipt.                                         |

This is how the log treats every Tick today ([WAL](../topics/WAL.md)). For the new operation it is a requirement that its tests have to show with a stop at each step.

## What generic core needs

**1. A fixed operation over a bounded set of records.** A package fixes a list of one to three slots. Each slot has one condition and one consequence. An invocation supplies the record keys, the expected digests, the coordinate each record was read at, and the bytes.

| Condition                                                          | Consequence                                                                                             |
| ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| The record is absent                                               | Create it with a node type and an atom, and one edge to it from a record the operation reads or creates |
| The record has this node type, and an atom of this type and digest | Replace the atom                                                                                        |
| The same                                                           | Replace the node type and keep the atom                                                                 |

If every condition holds, every consequence is in one commit. Otherwise nothing is written. Each package is one closed law, as ADR 0024 requires: a creation package cannot perform a removal. Its own parts are its canonical form, admission, footprint, budget, validity for each slot, patch shape and recovery. Edge writes conflict only on the same edge (`footprint.rs:413`), so two creations in one group are independent. The footprint reads the parent record's node, which nothing writes.

**2. A read that can answer "absent".** A grant gains a capability to discover a record. Under it a read of a covered key says that the record is absent and names the basis. Without it the answer stays `Denied`. A grant for a whole worldline already covers records created later (`echo_operation/bounded_read_grant.rs:76`), so names nobody has used yet can be covered.

Both are stated in records, node types, atoms, edges, keys and grants. Neither mentions a file, name, path, directory or mode. An application that moves an item between two queues could use them unchanged.

## Decisions for the owner

|     | Question                                                   | Options and consequences                                                                                                                                                                                                                                                                                                                                                                                                 | Recommendation                                                          |
| --- | ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------- |
| 1   | Which shape?                                               | **(a)** One record for each name, with the new operation. **(b)** One record for each directory: false conflicts, and the operation is needed anyway. **(c)** Effects: unrelated commits refuse them.                                                                                                                                                                                                                    | (a)                                                                     |
| 2   | What does a removal depend on?                             | **(a)** The name and the content: a removal never wins over a save it did not see, and a later save is refused. **(b)** The name alone: cheaper, and it can hide a save.                                                                                                                                                                                                                                                 | (a). flyingrobots/echo#1773 already asks for it                         |
| 3   | Do a rename and a save of the same file affect each other? | **(a)** No. Another person's rename does not refuse your save. This takes the unchanged file as the equivalence the ruling on rebinding asks for. **(b)** Yes: each makes the other stale. Stricter, and it refuses work that loses nothing.                                                                                                                                                                             | (a)                                                                     |
| 4   | Does Echo hold directories?                                | **(a)** Not at all: a label is a whole path. Least work. But `a` and `a/b` can then both be files, which no mount can show, and adding directories later is a migration. **(b)** As groups that can be made and listed, and not yet removed, renamed or replaced. An emptied directory stays. **(c)** Fully. That needs "this group is empty" and "this move makes no cycle" as conditions, which nothing here provides. | (b). It adds little, because a group that never ends needs no condition |
| 5   | Does Echo hold modes and symbolic links?                   | **(a)** Refuse both for now. A host has to report what it cannot propose, such as a lost executable bit. **(b)** Add them now, with a meaning somebody has to define. A record beside the file can hold them later without a migration.                                                                                                                                                                                  | (a)                                                                     |
| 6   | Can a caller replace a file by a new one in one decision?  | **(a)** Yes. It is how a caller chooses a new identity explicitly. **(b)** No: removal, then creation. The name is free in between and a rival can take it.                                                                                                                                                                                                                                                              | (a)                                                                     |
| 7   | Who is told that a name holds nothing?                     | **(a)** A caller with a separate capability to discover. **(b)** Every caller that may read content there: simpler, and it makes one authority imply another, which the topic reads the ruling as excluding.                                                                                                                                                                                                             | (a)                                                                     |

## The tasks

Hours are estimates in the unit of `.size_hours`, and judgment. The first four are generic core.

|     | Task                                                                                                      | Hours | After                        |
| --- | --------------------------------------------------------------------------------------------------------- | ----- | ---------------------------- |
| 1   | The record-set program: canonical form, package, invocation, admission                                    | 8     |                              |
| 2   | Its evaluation: conditions, consequences, footprint, budget, and validity for each slot from its own read | 8     | 1                            |
| 3   | Its settlement in a Tick, and recovery from a filesystem log, with a stop at each step                    | 8     | 2                            |
| 4   | A granted read that answers "absent", and the capability for it                                           | 5     |                              |
| 5   | Contract and reference: names, groups, reading a name, its basis                                          | 7     |                              |
| 6   | Contract and reference: creation of a file and of a group                                                 | 6     | 5                            |
| 7   | Contract and reference: removal, and replacement by a new file                                            | 6     | 6                            |
| 8   | Contract and reference: rename                                                                            | 6     | 7                            |
| 9   | Runtime binding: names and groups in the genesis record, reading a name under authority                   | 7     | 4, 5, flyingrobots/echo#1752 |
| 10  | Runtime binding: creation, and a host binding declared after opening                                      | 8     | 3, 6, 9                      |
| 11  | Runtime binding: removal, and replacement by a new file                                                   | 6     | 7, 10                        |
| 12  | Runtime binding: rename, with competing proposers and a stop at each step                                 | 8     | 8, 11                        |
| 13  | Listing a group, in the contract and both implementations                                                 | 6     | 10                           |

That is 89 hours. Tasks 6 and 10 are flyingrobots/echo#1772, 7 and 11 are flyingrobots/echo#1773, and 8 and 12 are flyingrobots/echo#1774. Tasks 1 to 3 leave flyingrobots/echo#1774 and come before all three. The size of 8 hours on flyingrobots/echo#1773 is too small.

## Not settled here

- **The operation itself is not prototyped.** The tests show each property it relies on and not the whole.
- **Growth.** Nothing drops a vacant name or an ended file. A workspace that proposes many short-lived names leaves a record of each. The rule that new files need an explicit proposal limits this, and no bound is stated. Its cost in the state root was not measured.
- **Authority to propose is as wide as the grant.** Admission compares a grant's identity (`echo_operation.rs:5420`), and does not ask which record a proposal writes. A policy for each name is separate work.
- **Exchanging two names** would fit the operation and has no request here.
- **Several files in one decision** stays a future option.

## Evidence

The seven tests are in no branch. They were run at `0a6a1eb41` in a separate worktree, and all passed. P1 to P6 drive a trusted runtime host. P4 also recovers from a filesystem log. P7 drives the scheduler below the host, with a rule written for the test, because no operation writes a node type today.

|     | Shows                                                                                                                                                       |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1  | Creating a node and saving it both commit and leave the state root as it was                                                                                |
| P2  | A basis for absence survives another creation. A rival with the same bytes is refused, by `BasisChanged` later and by a footprint conflict in the same Tick |
| P3  | Of two operations in one Tick, one commits and one is refused                                                                                               |
| P4  | An observation of a small second record refuses after a save and commits without one, and both answers recover. 4,097 bytes cannot be observed              |
| P5  | An observation from before a change and its reversal is accepted under a newer basis                                                                        |
| P6  | After the name alone is vacated, a save on an older basis commits                                                                                           |
| P7  | Writing a node's type alone ends the older basis for its atom, leaves another node's basis valid, keeps the atom and moves the state root                   |

Tests in the repository that show the rest: `a_restored_value_does_not_corroborate_its_origin_and_recovery_agrees`, `filesystem_wal_recovers_a_create_from_absence_commit` and `update_precondition_refuses_when_the_node_has_the_wrong_type` in `crates/warp-core/tests/executable_operation_pipeline_tests.rs`, `a_deferred_effect_on_an_old_parent_is_refused_stale` in `trusted_runtime_host/effect_tick_tests.rs`, and `after_a_failed_sync_the_live_host_and_the_next_one_read_different_bytes` in `trusted_runtime_host/granted_read_tests.rs`.
