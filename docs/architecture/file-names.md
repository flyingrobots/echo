<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# How the file-aperture contract names files

- **Status:** Proposed. **Not accepted and not implemented.** The owner accepts or amends it under flyingrobots/echo#1770. Nothing here describes what Echo does unless it says "today".
- **Date:** 2026-12-23
- **Depends on:** [File aperture](../topics/FileAperture.md), and [action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks).
- **Related:** [The direct read of one atom](one-admission-path.md#the-direct-read-of-one-atom), and [ADR 0024](../adr/0024-anchored-node-creation-from-absence.md), whose creation program this adds a program beside.

## Recommendation

**Each name is one record. One new fixed runtime operation decides a change to at most three records, all or nothing.** A name's record stays when the name is vacated, and says that it holds nothing. A file's record stays when the file is removed, and says that it has ended. Every record carries a counter, so no state of it ever returns.

Creation, removal and rename all need the new operation, so it comes before all three.

## What the runtime does today

Everything here was read or run at `0a6a1eb41`. Paths are under `crates/warp-core/src/` unless they say otherwise. P1 to P11 are throwaway tests, described under [Evidence](#evidence).

| Fact                                                                                                                                                                                  | Where                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| The contract has one kind of proposal, for the content of a bound site. It has no name, directory or mode.                                                                            | `crates/echo-file-aperture/src/aperture.rs:18`, `lib.rs:844` there                     |
| The runtime binding knows the files its genesis lists, and no others.                                                                                                                 | `crates/echo-file-aperture-runtime/src/aperture.rs:128`                                |
| A fixed operation writes one record: it replaces the atom of a node, or creates a node with its atom. Neither makes an edge or deletes anything.                                      | `echo_operation.rs:716` and `:725`, `echo_operation/admitted_evaluator.rs:542`         |
| A node created that way is outside the state root, and so is every later save of it.                                                                                                  | `snapshot.rs:443`, P1                                                                  |
| A basis for absence works. It outlives unrelated commits. A rival is stale in a later Tick, also with identical bytes, and in the same Tick one of the two gets a footprint conflict. | `echo_operation.rs:6154` and `:6278`, P2                                               |
| Two operations in one Tick are two decisions. A rename made of two can be half refused.                                                                                               | P3                                                                                     |
| An operation can carry an observation of other records, up to 4,096 bytes. It compares values only, so it misses a change that was undone.                                            | `echo_operation/observed.rs:16` and `:213`, P4, P5                                     |
| Two writes to one key in one patch are not an error. The last one wins.                                                                                                               | `tick_patch.rs:265` and `:418`                                                         |
| An authored effect can write several records and edges in one commit. Any commit since its basis refuses it, and its input is at most 64 KiB, while a file can have 1 MiB.            | `echo_operation.rs:5237` and `:214`, `crates/echo-file-aperture-runtime/src/lib.rs:37` |
| A read under a grant sees only the current state, and answers `Denied` for a node that does not exist, also to a caller whose grant covers it.                                        | `trusted_runtime_host/granted_read.rs:159` and `:184`                                  |

## The shapes, weighed again

| Shape                                     | What decides for or against it                                                                                                                                                                                  |
| ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A directory is one record                 | Two unrelated new files collide, and retrying the refused one unasked is the silent rebase the owner ruled out. It still needs the new operation, to link a created file and to end a removed one.              |
| **Each name is one record**               | Unrelated names never collide. Every change is one decision over one to three records.                                                                                                                          |
| An authored effect                        | Any unrelated commit refuses it, and a file above 64 KiB does not fit in it. Fixing both is more work than the fixed operation.                                                                                 |
| Each file's record says which name it has | Writing the file's record alone would move it, so an ordinary rename needs no new operation. A rename over another file does, because it ends that file in the same step. Nothing links a new file to the root. |

What speaks against the recommendation: it gives the runtime a wider kind of write, and it leaves a small record behind for every name and file that ever existed. The state root is computed over them all.

## The records

```mermaid
flowchart LR
    R["Group: root"] --> A["Name 'a'<br/>holds file F1"]
    R --> B["Name 'b'<br/>holds nothing"]
    R --> D["Name 'docs'<br/>holds group G"]
    A --> F1["File F1<br/>content, live"]
    B --> F2["File F2<br/>ended"]
    D --> C["Name 'c' in G<br/>holds file F3"]
    C --> F3["File F3<br/>content, live"]
```

An arrow is an edge that is made with the record it leads to and never changes. It keeps the record under the state root and says nothing else. **What a name holds is in its record, and only there.** After a rename a file is still linked from the name it was created under.

- **A name** is a label in a group: 1 to 1,024 bytes that the contract compares and does not interpret. What a separator, `..` or letter case means is the host's to present.
- **A name's record** is identified by its group and label. It holds the label, a counter, and what the name leads to: a file, a group or nothing.
- **A file** is a causal site. The identity of a new one is derived from the operation ID, which is never used for two inputs. So a retry names the same file, and two proposals never do.
- **A file's record** holds a counter and either the content or an ended form. The ended form holds the digest and length of the last content. It is final. The content itself stays in the log ([decision 8](#decisions-for-the-owner)).
- **A group** is what a directory becomes. The names in it are linked from the name that holds it, and those in the root group from the worldline's root. It never ends.

The counter and the ended form need an envelope around the content, which today is the whole atom. That changes the runtime binding's record format and its genesis version.

The three identities stay apart. The file is the logical content. The name's record is the namespace binding. A `FileSiteBinding` joins a mount's host object to a file and is private to that mount (flyingrobots/echo#1767, flyingrobots/echo#1768). No change to a name declares, moves or ends one. An observation of host material never makes, moves or ends a name.

**No file has two names.** A creation gives a new file its one name. A rename takes the name away where it gives another. A removal and a replacement take it away and end the file. No request gives an existing file a further name, or gives an ended file a name again. The aperture crate keeps this rule, because the runtime does not know what the records mean.

## How long a basis holds

Reading a name gives what it holds and a basis token. "It holds nothing" is an ordinary answer with an ordinary token. A token holds until its record is written. Commits to other records do not end it.

One request can carry tokens from different reads: a workspace sees a name when it lists it and the content when it opens the file. There are two ways to check them.

|                                     | A coordinate for each record                                                                                                                             | One current coordinate and a counter in each record                                                   |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| What shows that nothing was written | Retained history from each read until now                                                                                                                | The digest. The counter makes it unique, and no record is deleted, so an absence never returns either |
| Cost for a decision                 | A scan of every commit since each read (`echo_operation.rs:6188-6232`), shared only between operations with the same origin (`coordinator.rs:6007-6020`) | A scan since the submission                                                                           |
| Cost in the format                  | Up to three coordinates in the operation, each with its own validity rule                                                                                | A counter in each record                                                                              |
| If the log no longer holds the read | The token is refused                                                                                                                                     | No effect                                                                                             |

**The second is recommended.** It is sound (P10): after two writes that restored the content, the old digest is refused as `PreconditionMismatch`, which the aperture already reports as stale (`crates/echo-file-aperture-runtime/src/runtime.rs:344`). An identical save proposes the record it read, counter included, so it stays `Unchanged` and ends no basis.

A token could then survive a restart too. The contract accepts one only because the aperture issued it, and this design leaves that rule alone: after a restart a host reads again.

## The changes

Each is one request with one operation ID, and one commit or none. "Name basis" and "content basis" are tokens of a reading. In every row an unknown token is `Obstructed` as an unknown basis, a missing capability is `Obstructed` as a policy denial, and a rival in the same Tick can be a footprint conflict instead of a stale basis. A request that names one name twice, or removes, renames or replaces a group, is malformed.

| Change                          | Basis                                                    | Request                                | Refused as stale when                                                             | Recovery shows                                            |
| ------------------------------- | -------------------------------------------------------- | -------------------------------------- | --------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Creation                        | The name held nothing                                    | Name, bytes or "a group"               | The name was written since, also with identical bytes, also if it is vacant again | The name with the new file and its bytes, or neither      |
| Removal                         | The name held file F, and F's content                    | Name                                   | The name was written, or F was saved                                              | The name holds nothing and F has ended, or both as before |
| Replacement that keeps the file | F's content                                              | The content proposal that exists today | F was saved, or has ended                                                         | The new bytes or the old                                  |
| Replacement by a new file       | The name held F, and F's content                         | Name, bytes                            | The name was written, or F was saved                                              | The name with the new file and F ended, or both as before |
| Rename to a free name           | The old name held F, the new one held nothing            | Both names                             | Either name was written                                                           | F under exactly one of the two names                      |
| Rename over file T              | The old name held F, the new one held T, and T's content | Both names                             | Either name was written, or T was saved                                           | F under the new name and T ended, or all three as before  |

A committed receipt names the file and carries a new basis for each name it wrote.

### The cases by name

| Case                                                              | Answer                                                                                                                                                                                                                                                                                                                          |
| ----------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Two creations of one name with identical bytes                    | Two proposals. The first commits. The second is refused as stale and keeps its own operation ID and receipt.                                                                                                                                                                                                                    |
| A removal of a file that was saved in between                     | Refused as stale. The save and the name stand.                                                                                                                                                                                                                                                                                  |
| A save that arrives after the removal                             | Refused as stale, because the file has ended.                                                                                                                                                                                                                                                                                   |
| A rename whose new name was taken in between                      | Refused as stale. Both names are as the other proposer left them.                                                                                                                                                                                                                                                               |
| A rename of a name to itself                                      | Malformed. As a rename over a file it would meet every condition with T = F, and leave the name leading to an ended file.                                                                                                                                                                                                       |
| A creation after an admitted removal                              | A new file with a history of its own, on a basis read after the removal or carried by its receipt.                                                                                                                                                                                                                              |
| A rename whose old name is made again before anything is proposed | Echo has decided nothing yet, and F is still under the old name. The host chooses what to propose. By WARP DRIVE's rule that is a save of F for the old name and a creation for the new one. For the other reading it is the rename first, and then a creation on the basis in its receipt. In no order does F have both names. |

### Why a removal writes the name

A removal can be built from what exists: compare-and-set the file to its ended form and observe the name. P9 shows that this is refused after a rival save or rename, conflicts with either in one Tick, and recovers. The name then still leads to the ended file, and reads as vacant.

It is not recommended, because the name's basis stays valid. A rename on a basis from before the removal still commits (P11). Over a file T, it would end T in favour of a file that is gone. To prevent that, a rename would have to depend on F as well, and a save of F would then refuse it. Listing names would also load each file's record, content included. With both records written, the name's record answers alone, and every older basis ends by itself. The price is that flyingrobots/echo#1773 waits for the new operation.

### What a denial tells

**Authority is decided first, for the whole request.** A caller needs the capability to discover for every name in it and the capability to propose, before any name, group, token or operation ID is looked up. If one is missing there is one denial, which does not say which. Otherwise a caller who may only propose could learn that a name is vacant: a token derived like `FileBasisToken::derive` (`crates/echo-file-aperture/src/lib.rs:335`) can be computed, and "stale" and "unknown" are different answers. Today the binding looks up the operation ID, the site and the token first (`crates/echo-file-aperture-runtime/src/aperture.rs:232-263`), and the runtime decides authority at admission. That order has to change.

A listing leaves out what its caller may not discover, with no count and no error. It is a reading and never a basis: "nothing else is in this group" cannot be proposed on. Answers are equal, and the time they take may differ, as for the direct read.

### After a crash

One operation is one runtime transaction, so its records become durable together.

| The process stops                                      | The next open shows                                                                                        | Today's rule for every Tick                                                                  |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| Before the submission is in the log                    | The names as before. The proposal was never made.                                                          | `docs/topics/WAL.md:61-64`                                                                   |
| After that, and before the Tick's commit record        | The names as before, until the open decides the submission, which it does before anybody reads.            | `crates/echo-file-aperture-runtime/src/aperture.rs:107`                                      |
| When the commit record was written and its sync failed | All of the decision or none of it. The live host shows none, and answers that the settlement is not known. | `docs/topics/WAL.md:66-73`                                                                   |
| After the sync, before the reply                       | All of the decision. The same operation ID gets the first receipt.                                         | `docs/topics/WAL.md:205` and `:264`, `crates/echo-file-aperture-runtime/src/aperture.rs:232` |

For the new operation this is a requirement, which its tests have to show with a stop at each step.

## What generic core needs

**1. A fixed operation over one to three records.** A package fixes a list of slots. An invocation supplies the record keys, the expected states and the bytes. If every condition holds, every write is in one commit. Otherwise nothing is written.

| Slot    | Condition                                                               | Write                                                                 |
| ------- | ----------------------------------------------------------------------- | --------------------------------------------------------------------- |
| Create  | The record is absent                                                    | A node of a fixed type with an atom, and one edge to it from a parent |
| Replace | The record has the fixed types and the expected digest                  | The atom                                                              |
| Put     | The record is in the state the invocation names: absent, or this digest | As for create, or as for replace                                      |

"Put" is a compare-and-set in which absence is a state. With it a fresh name and a vacated one need no separate packages, and there are six instead of nine. A file is always created by "create", so no package can overwrite one by mistake. Each package is still one closed law, as ADR 0024 requires.

| Package               | Slots                                                                 |
| --------------------- | --------------------------------------------------------------------- |
| Create a file         | Put the name, create the file                                         |
| Create a group        | Put the name                                                          |
| Remove                | Replace the name, replace the file                                    |
| Replace by a new file | Replace the name, replace the old file, create the new one            |
| Rename                | Replace the old name, put the new one                                 |
| Rename over a file    | Replace the old name, replace the new one, replace the file that ends |

A content proposal keeps today's compare-and-set.

- **Repeated keys.** Admission refuses an invocation with two equal record keys, whatever the package.
- **The parent** is not a slot. It is a record the same operation creates, or one that must exist in the root warp with the type the package fixes. It is checked when the operation runs and needs no expected state, because no record is ever deleted. It costs one step and one node read. Its atom is not read: whether a name holds a group is the contract's to check, and that never changes.
- **The edge.** The footprint reads the parent's node, and writes the edge and the outgoing range of the parent and the edge's type. The range must be declared, because it is how a reader of the range learns of an insertion. Two writes of one range conflict (`footprint.rs:419`). So each edge gets a type derived from the record it leads to, and each range has at most one member. P8 shows both: with one shared type one of two creations gets a conflict, and with a type each both commit, also beside a write to the parent's atom. The node of the parent is not declared as written. The guard for native rules asks for that (`footprint_guard.rs:231-240`), and authored effects do not (`edict_effects/derive.rs:169-185`). It would make all creations in one group conflict. The price is that no single range holds a whole group. A listing reads all edges of the parent in one state, which is enough because it is never a basis.
- **Refusals.** A digest that does not match and an observation that changed are both stale. The aperture has to map each of them. Today it reports a changed observation as a fault (`crates/echo-file-aperture-runtime/src/runtime.rs:347`).

**2. A read that can answer "absent".** A grant gains a capability to discover a record. Under it a read of a covered key says that the record is absent and names the basis. Without it the answer stays `Denied`. A grant for a whole worldline already covers records created later (`echo_operation/bounded_read_grant.rs:76`). The format allows at most one capability label today (`:34` and `:43` there, ruling C009), so this needs a second version of the grant format and an amendment of that ruling.

Both are stated in records, node types, atoms, edges, keys and grants. Neither mentions a file, name, path, directory or mode.

## Decisions for the owner

|     | Question                                                   | Options and consequences                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Recommendation                       |
| --- | ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ |
| 1   | Which shape?                                               | **(a)** One record for each name, with the new operation. **(b)** One record for each directory: false conflicts, and the operation is needed anyway. **(c)** Effects: unrelated commits refuse them.                                                                                                                                                                                                                                                                                                                           | (a)                                  |
| 2   | What does a removal depend on?                             | **(a)** The name and the content: it never wins over a save it did not see, and a later save is refused. **(b)** The name alone: cheaper, and it can hide a save (P6).                                                                                                                                                                                                                                                                                                                                                          | (a), as flyingrobots/echo#1773 asks  |
| 3   | Do a rename and a save of the same file affect each other? | **(a)** No. B renames `x` to `y`, then A saves "x" by replacement, and the save goes to F, which is now at `y`. Nothing is lost, and `x` stays vacant although A just saved it. **(b)** Yes: each makes the other stale, and work is refused that loses nothing. **(c)** The save may carry the name's basis. Then the rename refuses it, and A learns of it. Today's observation is enough for that (P9).                                                                                                                      | (a), and (c) when a host asks for it |
| 4   | Does Echo hold directories?                                | **(a)** Not at all: a label is a whole path. Then `a` and `a/b` can both be files, which no mount can show. **(b)** As groups that can be made and listed, and not removed, renamed or replaced. **A name that holds a group can never hold a file again.** When two workspaces both create `docs`, the second is refused, and has to propose everything beneath it again, in the first one's group. **(c)** Fully. That needs "this group is empty" and "this move makes no cycle" as conditions, which nothing here provides. | (b)                                  |
| 5   | Does Echo hold modes and symbolic links?                   | **(a)** Refuse both for now. A host has to report what it cannot propose, such as a lost executable bit. **(b)** Add them now, with a meaning somebody has to define.                                                                                                                                                                                                                                                                                                                                                           | (a)                                  |
| 6   | Can a caller replace a file by a new one in one decision?  | **(a)** Yes. It is how a caller chooses a new identity explicitly. **(b)** No: removal, then creation, and a rival can take the name in between.                                                                                                                                                                                                                                                                                                                                                                                | (a)                                  |
| 7   | Who is told that a name holds nothing?                     | **(a)** A caller with a separate capability to discover. It changes the grant format and amends ruling C009. **(b)** Every caller that may read content there. No format change, and one authority then implies another, which the topic reads the ruling as excluding.                                                                                                                                                                                                                                                         | (a)                                  |
| 8   | What does an ended file keep?                              | **(a)** The digest and length. A removal is small and the state does not grow by deleted content. The content is in the log, and no granted read shows it today, so restoring it needs a read of the past that does not exist. **(b)** The content. It stays readable, every removal writes up to 1 MiB again, and the state keeps all deleted content.                                                                                                                                                                         | (a)                                  |

## Not settled here

- **The operation as a whole is not prototyped.** P8 shows its linked creation. No test has written two atoms in one commit, or linked a record to one made in the same operation.
- **Growth.** Nothing drops a vacant name or an ended file. No bound is stated, and the cost in the state root was not measured.
- **Authority to propose is as wide as the grant.** Admission compares a grant's identity (`echo_operation.rs:5420`), and does not ask which record a proposal writes.
- **Apertures that exist.** The envelope makes their content unreadable to the new binding. Whether they are converted or created again is open.

## Evidence

The tests are in no branch. They were run at `0a6a1eb41` in a separate worktree, and all passed. They drive a trusted runtime host. P8 needs a change of about 35 lines in `prepare_anchored`, which adds the edge to a creation. The others need none.

|          | Shows                                                                                                                                                                                                                                       |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1 to P5 | The facts they are cited for under [What the runtime does today](#what-the-runtime-does-today)                                                                                                                                              |
| P6       | After the name alone is vacated, a save on an older basis commits                                                                                                                                                                           |
| P8       | Two creations with an edge from one parent: one conflict with a shared edge type, two commits with a type each. An older basis for absence holds. The state root covers the new records and later saves of them, and a new host recovers it |
| P9       | A removal by compare-and-set with an observed name: refused after a rival save or rename, one conflict in the same Tick, a later save refused, and all of it recovers                                                                       |
| P10      | With a counter in the bytes, in a new host: the digest from before two writes is refused, a current digest commits, and an identical save ends no basis                                                                                     |
| P11      | After the removal of P9, a rename on an older basis for the name commits                                                                                                                                                                    |

P7 tested something this record no longer proposes. Tests in the repository that show the rest: `a_restored_value_does_not_corroborate_its_origin_and_recovery_agrees` and `filesystem_wal_recovers_a_create_from_absence_commit` in `crates/warp-core/tests/executable_operation_pipeline_tests.rs`, `a_deferred_effect_on_an_old_parent_is_refused_stale` in `trusted_runtime_host/effect_tick_tests.rs`, and `after_a_failed_sync_the_live_host_and_the_next_one_read_different_bytes` in `trusted_runtime_host/granted_read_tests.rs`.
