<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# How the file-aperture contract names files

- **Status:** Accepted by the owner under flyingrobots/echo#1770, [with amendments](#the-owners-ruling). **Implemented in part:** the contract and its in-memory reference read names, since flyingrobots/echo#1804. Nothing else here describes what Echo does unless it says "today".
- **Date:** Proposed, amended and accepted on 2026-12-23
- **Depends on:** [File aperture](../topics/FileAperture.md), and [action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks).
- **Related:** [The direct read of one atom](one-admission-path.md#the-direct-read-of-one-atom), and [ADR 0024](../adr/0024-anchored-node-creation-from-absence.md), whose creation program this adds a program beside.

## The owner's ruling

The owner accepted this record on 2026-12-23. He ruled (a) on decisions 1 to 3 and 5 to 7, (b) on decision 4 and (c) on decision 8, [listed below](#the-decisions), with these amendments:

> Preserve binding generations across removal and recreation. Prevent stale operations from affecting replacement files. Require atomic replacement with appropriate preconditions on every affected binding and content revision.
>
> Add the missing historical-read task, including basis-relative authority. Preserve existing unnamed workspace content and identities pending an explicit migration decision. Proceed with the naming design and show me the resulting issue drafts as proposed.

He added:

> A stale operation against `foo` must not accidentally apply to a completely different file that subsequently acquired the name `foo`.
>
> A replacement must validate the expected destination binding and the appropriate content revision before committing.
>
> Historical observation must respect the requested causal basis and applicable authority.
>
> Explicitly amend C009 and preserve the meaning and identity of existing grants.

After a review of the accepted text he ruled where a name and a file's content are joined:

> Echo needs to verify the name binding and content revision refer to the same file in one atomic decision.

| Amendment                      | Where it is worked in                                                                                                                             |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| Binding generations            | [The generation of a name](#the-generation-of-a-name)                                                                                             |
| Stale operations               | [Operations from before a name was made again](#operations-from-before-a-name-was-made-again)                                                     |
| One file for name and content  | [A name and its file in one decision](#a-name-and-its-file-in-one-decision)                                                                       |
| Preconditions on a replacement | [What each change affects](#what-each-change-affects), and [a save of a file and a save at a name](#a-save-of-a-file-and-a-save-at-a-name)        |
| Historical reads               | [Reading the past](#reading-the-past)                                                                                                             |
| Unnamed content                | [Files without names](#files-without-names)                                                                                                       |
| Ruling C009                    | [What generic core needs](#what-generic-core-needs), and [the amendment itself](one-admission-path.md#amendment-of-2026-12-23-the-label-discover) |

## The design

**Each name is one record. One new fixed runtime operation decides a change to at most three records, all or nothing.** A name's record stays when the name is vacated, and says that it holds nothing. A file's record stays when the file is removed, keeps its content, and is marked as ended.

Creation and rename need the new operation in any shape that links a new file to the state root. A removal needs it [in this design](#why-a-removal-writes-the-name). So it comes before all three. A prototype of it works (P12 to P21).

## What the runtime does today

Everything here was read or run at `0a6a1eb41`. Paths are under `crates/warp-core/src/` unless they say otherwise. P1 to P21 are throwaway tests, described under [Evidence](#evidence). Three terms:

- **Atom:** the typed bytes that a node, which is one record, holds.
- **Causal site:** Echo's own identity for a file's content, whatever the file is called.
- **Footprint conflict:** two operations in one Tick touch the same thing and one of them writes it, so one is rejected.

| Fact                                                                                                                                                                                  | Where                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| The contract has one kind of proposal, for the content of a bound site. It has no name, directory or mode.                                                                            | `crates/echo-file-aperture/src/aperture.rs:18`, `lib.rs:877` there                     |
| The runtime binding knows the files its genesis lists, and no others.                                                                                                                 | `crates/echo-file-aperture-runtime/src/aperture.rs:204`                                |
| A fixed operation writes one record: it replaces the atom of a node, or creates a node with its atom. Neither makes an edge or deletes anything.                                      | `echo_operation.rs:716` and `:725`, `echo_operation/admitted_evaluator.rs:542`         |
| A node created that way is outside the state root, and so is every later save of it.                                                                                                  | `snapshot.rs:443`, P1                                                                  |
| A basis for absence works. It outlives unrelated commits. A rival is stale in a later Tick, also with identical bytes, and in the same Tick one of the two gets a footprint conflict. | `echo_operation.rs:6154` and `:6278`, P2                                               |
| Two operations in one Tick are two decisions. A rename made of two can be half refused.                                                                                               | P3                                                                                     |
| An operation can carry an observation of other records, up to 4,096 bytes. It compares values only, so it misses a change that was undone.                                            | `echo_operation/observed.rs:16` and `:213`, P4, P5                                     |
| Two writes to one key in one patch are not an error. The last one wins.                                                                                                               | `tick_patch.rs:265` and `:418`                                                         |
| An authored effect can write several records and edges in one commit. Any commit since its basis refuses it, and its input is at most 64 KiB, while a file can have 1 MiB.            | `echo_operation.rs:5237` and `:214`, `crates/echo-file-aperture-runtime/src/lib.rs:40` |
| A read under a grant sees only the current state, and answers `Denied` for a node that does not exist, also to a caller whose grant covers it.                                        | `trusted_runtime_host/granted_read.rs:159` and `:184`                                  |

## The shapes, weighed again

| Shape                                     | What decides for or against it                                                                                                                                                                                                                                                                                                              |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A directory is one record                 | Two unrelated new files collide, and retrying the refused one unasked is the silent rebase the owner ruled out. A rename inside one directory could do without the new operation, and so could a removal while the record it observes is at most 4,096 bytes. A creation could not, because it writes the file, its link and the directory. |
| **Each name is one record**               | Unrelated names never collide. Every change is one decision over one to three records.                                                                                                                                                                                                                                                      |
| An authored effect                        | Any unrelated commit refuses it, and a file above 64 KiB does not fit in it. Fixing both is more work than the fixed operation.                                                                                                                                                                                                             |
| Each file's record says which name it has | Writing the file's record alone would move it, so an ordinary rename needs no new operation. A rename over another file does, because it ends that file in the same step. Nothing links a new file to the root.                                                                                                                             |

What speaks against the design: it gives the runtime a wider kind of write, and it leaves a record behind for every name and file that ever existed, with the content of each file. The state root is computed over them all.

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

- **A name** is a label in a group: 1 to 1,024 bytes that the contract compares and does not interpret. What a separator, `..` or letter case means is the host's to present.
- **A name's record** is identified by its group and label. It holds the label, what the name leads to (a file, a group or nothing), and its [generation](#the-generation-of-a-name).
- **A file** is a causal site. The identity of a new one is derived from the operation ID, which is never used for two inputs. So a retry names the same file, and two proposals never do.
- **A file's record** holds the content and nothing else, as today. A file is ended by giving its node another type, which is final. The content stays where it is and can be read by its causal site. That reading says that the file has ended, and gives no basis ([decision 8](#the-decisions)).
- **A group** is what a directory becomes. The names in it are linked from the name that holds it, and those in the root group from the worldline's root. It never ends.

The three identities stay apart. The file is the logical content. The name's record is the namespace binding. A `FileSiteBinding` joins a mount's host object to a file and is private to that mount. Ending one and moving one exist since flyingrobots/echo#1767 and flyingrobots/echo#1768, in the in-memory reference and not in the runtime binding ([binding lifetimes](../topics/FileAperture.md#binding-lifetimes)). No change to a name declares, moves or ends one. A host whose file sites are paths therefore moves its own binding after a rename, which makes its own older bases stale. Other mounts' bases are not touched. An observation of host material never makes, moves or ends a name.

**No file has two names.** A creation gives a new file its one name. A rename takes the name away where it gives another. A removal and a replacement take it away and end the file. No request gives an existing file a further name, or gives an ended file a name again. Core keeps this rule for every change to a name, [without knowing what the records mean](#a-name-and-its-file-in-one-decision).

## How long a basis holds

Reading a name gives what it holds and a basis token. "It holds nothing" is an ordinary answer with an ordinary token. A token holds until its record is written. Commits to other records do not end it.

One request can carry tokens from different reads: a workspace sees a name when it lists it and the content when it opens the file. Checking a coordinate for each takes a scan of every commit since each read (`echo_operation.rs:6188-6232`). A digest alone is enough where no state returns. That leaves three ways.

|                                | A coordinate for each record                                    | The current coordinate, and a counter in every record                                                                                                                                                                                               | The content's coordinate, and a counter in names only                                                    |
| ------------------------------ | --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| Shows that nothing was written | Retained history since each read                                | The digests                                                                                                                                                                                                                                         | History for the content, the digest for a name. No record is deleted, so an absence never returns either |
| Scans for a decision           | Up to three                                                     | One, since the submission                                                                                                                                                                                                                           | One, since the content was read, as for a save today                                                     |
| Changes to the format          | Up to three coordinates in an operation, each with its own rule | An envelope around all content, and a new genesis version                                                                                                                                                                                           | None for content                                                                                         |
| Receipt of an identical save   | As today                                                        | It would carry a token for a read nobody made. The binding builds it from the submitted coordinate (`crates/echo-file-aperture-runtime/src/runtime.rs:594`, `aperture.rs:615-619` there), so the read's coordinate would have to travel as evidence | As today                                                                                                 |

**The design uses the third.** Every request has at most one content basis, so one coordinate is enough. The content is the operation's first record, and today's rule covers it: P16 shows that content which was changed and restored is refused, that an unrelated commit does no harm, and that a name may have been read later than the content. The coordinate then vouches for the content only, and is no evidence of when the name was read. A request without a content basis uses the current coordinate. A name's old digest is refused as `PreconditionMismatch` (P10), which the binding already reports as stale (`runtime.rs:546` there). Content proposals stay exactly as they are.

### The generation of a name

Every write of a name's record increases its generation: each creation, removal, replacement by a new file, and rename to or from it. The generation is in the record and so in its digest. A name's basis is a basis for one generation, and "held F" or "held nothing" at another generation is another basis.

It is kept for as long as the worldline is. No request deletes a name's record, and a name that is made again continues its record and its count. It is under the state root and recovers with it. If vacant records are ever dropped, which nothing here does, their generations have to be kept some other way.

It is not a `FileBindingVersion`. That one counts the bindings of a causal site to host file sites, belongs to one aperture, and starts again when an aperture without storage does.

### Operations from before a name was made again

`foo` holds F at generation 1. F is removed, which is generation 2. `foo` is then made again with a new file G at generation 3. G may hold the same bytes as F. P17 submits each of these at that point, and G, its content and `foo` stay as they are.

| Operation, and its basis                                | Why it cannot reach G                                                              |
| ------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| A save of F                                             | It names F, which has ended. It is stale.                                          |
| A save at `foo`, on generation 1 and F's content        | F has ended, and the generation is another. Stale.                                 |
| A removal of `foo`, on generation 1 and F's content     | The same.                                                                          |
| A replacement of F by a new file, on the same           | The same.                                                                          |
| A rename of `foo` to another name, on generation 1      | The generation is another. Stale.                                                  |
| A rename of another file over F at `foo`, on the same   | F has ended, and the generation is another. Stale.                                 |
| A creation at `foo`, on the vacancy of generation 2     | The generation is another. Stale, also when `foo` is vacant again at generation 4. |
| A rename of another file to the free `foo`, on the same | The same.                                                                          |

Four more do not depend on the generation:

- **An operation that was decided before** gets its first receipt again, and nothing is decided.
- **One that was in the log undecided** at a crash is decided at the next open by the same conditions.
- **A save through a host binding.** If the host now binds its file site to G, a token of F is a token of another causal site and is refused (`crates/echo-file-aperture-runtime/src/aperture.rs:529`). If F was renamed instead of removed, the save goes to F under its new name and never to G.
- **A read of the past** at generation 1 answers with F.

### A name and its file in one decision

Two valid bases can be of two different files. `foo` holds F, and a host keeps the basis of F's content. F is renamed to `bar`, and G is created at `foo`. The host reads `foo` again and proposes its removal with the new basis of `foo` and the old one of F's content. Neither is stale. If each were checked by itself, F would end while `bar` leads to it, and G would lose its name. A control in P19 shows that this lands.

**So the operation reads from the name's record which file it leads to, and refuses unless that is the file whose content the request is about.** It does so against the state it is decided on, together with the other conditions, and the request claims nothing about it. The name's record holds the key of the record it leads to in a fixed place, or zeros for nothing. That key is a hash of the causal site, from which the site cannot be recovered. So the record holds the causal site as well, for the answer of a read. Whoever decodes the record checks that the two agree, and reports a record where they do not as damaged, never as vacant. A group is a name that leads to its own record. Each package says what that field must be before and after, [as listed below](#what-generic-core-needs). The same rule keeps three others in core:

- A creation or a rename to a free name is refused if the new name leads to anything.
- The new name of a rename leads to what the old one led to.
- A file that loses its name gets another in the same commit or ends in it.

P19 refuses all of these, for a removal, a save at a name, a replacement, and a rename on both of its sides. P21 puts a rename of F away from `foo` and each of these requests at `foo` into one Tick. The order in a Tick comes from the bytes of the requests and not from when they were submitted (`head_inbox.rs:1077`), so the test varies them until each side has won. One commits and the other is a footprint conflict. The loser is stale when it is submitted again. The one exception is a rename after a save at the name, which commits, because the save did not write the name.

The race that could destroy content is a rename over a file that is saved in the same Tick. P21 runs it with a save of the file and with a save at its name, again until each side has won. The loser is then submitted again on its old basis, and is refused in all four cases. If the save won, the file keeps its name and the saved bytes. If the rename won, the file has ended and holds what it held before.

The aperture compares the two tokens as well, so that a caller gets a useful answer. A content token of another file than the name's basis shows is refused as an unknown basis, as a token of another causal site is today (`crates/echo-file-aperture-runtime/src/aperture.rs:529`). The refusal in core is the guarantee. If it is ever reached, the aperture has a fault.

## The changes

Each is one request with one operation ID, and one commit or none. "Name basis" and "content basis" are tokens of a reading. In every row an unknown token is `Obstructed` as an unknown basis, a missing capability is denied and is no operation, as [a denied request](../topics/FileAperture.md#identity-and-retries) is today, and a rival in the same Tick can be a footprint conflict instead of a stale basis. A request that names one name twice, or removes, renames or replaces a group, is malformed.

| Change                    | Basis                                                    | Request                                | Refused as stale when                                                             | Recovery shows                                            |
| ------------------------- | -------------------------------------------------------- | -------------------------------------- | --------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Creation                  | The name held nothing                                    | Name, bytes or "a group"               | The name was written since, also with identical bytes, also if it is vacant again | The name with the new file and its bytes, or neither      |
| Removal                   | The name held file F, and F's content                    | Name                                   | The name was written, or F was saved                                              | The name holds nothing and F has ended, or both as before |
| Save of a file            | F's content                                              | The content proposal that exists today | F was saved, or has ended                                                         | The new bytes or the old                                  |
| Save at a name            | The name held F, and F's content                         | Name, bytes                            | The name was written, or F was saved                                              | The new bytes or the old                                  |
| Replacement by a new file | The name held F, and F's content                         | Name, bytes                            | The name was written, or F was saved                                              | The name with the new file and F ended, or both as before |
| Rename to a free name     | The old name held F, the new one held nothing            | Both names                             | Either name was written                                                           | F under exactly one of the two names                      |
| Rename over file T        | The old name held F, the new one held T, and T's content | Both names                             | Either name was written, or T was saved                                           | F under the new name and T ended, or all three as before  |

A committed receipt names the file and carries a new basis for each name it wrote.

### What each change affects

The owner requires a precondition on every binding and every content revision a change affects. Each is checked in the commit that makes the change. Where a row has a name and a content, the commit also checks that [the name leads to that file](#a-name-and-its-file-in-one-decision). For a rename over T that is the new name and T, and the old name and the file that moves.

| Change                    | Bindings affected                               | Content revisions affected        | Preconditions                                                       |
| ------------------------- | ----------------------------------------------- | --------------------------------- | ------------------------------------------------------------------- |
| Creation                  | The name                                        | None. The file is new             | The name's generation. The new file's record is absent              |
| Removal                   | The name                                        | F ends                            | The name's generation, F's content                                  |
| Save of a file            | None. It names a file and no name               | F's                               | F's content                                                         |
| Save at a name            | The name is the destination, and is not written | F's                               | The name's generation, F's content                                  |
| Replacement by a new file | The name                                        | F ends                            | The name's generation, F's content. The new file's record is absent |
| Rename to a free name     | Both names                                      | None. F's content does not change | Both generations                                                    |
| Rename over file T        | Both names                                      | T ends                            | Both generations, T's content                                       |

A rename does not check that F is live. It need not, because every change that ends a file also writes the name that held it, so the old name's generation would be another. By decision 3 it does not check F's content either.

### A save of a file and a save at a name

A save of a file carries no name, so it has no destination binding to validate. A program that writes through a file it has open makes one. By decision 3, a rename does not refuse it.

A program that puts new content at a path has a destination. By the amendment that is a save **at a name**, or a replacement by a new file, and it carries the name's basis. In the example of decision 3, A opened `x` and B renamed it to `y`. If A now replaces `x`, the request is refused as stale and nothing goes to `y`. If A writes through the open file, the save goes to F at `y`. P18 shows both.

**A save at a name with the bytes the file already has is `Unchanged`.** Its conditions are checked first, so a stale one is refused also with equal bytes. Then core writes nothing: "replace" with equal bytes only reads, as compare-and-set does today, and "keep" never writes. The bases of all other writers stay valid, for the content and for the name (P20). The binding tells it from a commit as it does today, because the content is the first record (`runtime.rs:594` there). A replacement by a new file is never `Unchanged`, because it makes another file.

**Why it has a slot of its own.** Today's compare-and-set with an observation of the name would do if the name was read no later than the content (P9). A host often reads it later: it opens the file, and looks the name up again when the program replaces it. The observation is then of a time before that, and a valid request is refused. An observation also cannot say that the name leads to this file.

**A host has to propose what the program asked for.** It must not turn a replacement at a path into a save of a file to avoid the refusal. The contract offers no request that names a name and leaves its basis out.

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

A removal can be built from what exists: compare-and-set the file to bytes that say it has ended, and observe the name. P9 shows that this is refused after a rival save or rename, conflicts with either in one Tick, and recovers. The name then still leads to the ended file, and reads as vacant.

The design does not do that, because the name's basis stays valid. A rename on a basis from before the removal still commits (P11). Over a file T, it would end T in favour of a file that is gone. To prevent that, a rename would have to depend on F as well, and a save of F would then refuse it. Listing names would also load each file's record, content included. It would also write over the content that flyingrobots/echo#1773 wants readable, or write it again inside an envelope. With both records written, the name's record answers alone, and every older basis ends by itself. The price is that flyingrobots/echo#1773 waits for the new operation.

### What a denial tells

**Authority is decided first, for the whole request.** A caller needs the capability to discover for every name in it and the capability to propose, before any name, group, token or operation ID is looked up. If one is missing there is one denial, which does not say which. Otherwise a caller who may only propose could learn that a name is vacant: a token derived like `FileBasisToken::derive` (`crates/echo-file-aperture/src/lib.rs:367`) can be computed, and "stale" and "unknown" are different answers. For a content proposal the binding does this today: it asks Echo's policy before it looks up the operation ID, the site or the token (`crates/echo-file-aperture-runtime/src/aperture.rs:387`). A request with names has to keep that order for every capability it needs.

**A name's record is not file content.** Core sees a vacant name as a present record, and what the name leads to is in the record's content. So the labels of a grant do not carry over by themselves: under `Discover` alone core would say "present" for a name that holds nothing, and under `ReadAtoms` alone it would hand out a record that says "nothing". The aperture translates. It asks core whether the caller's grant discovers the name's record, then reads the record on its own authority, and answers with a file, a group or nothing, and the basis. A caller without `Discover` gets the denial, also with `ReadAtoms`. The file's content still needs `ReadAtoms` for the file's record. Core's own read under a grant is for the trusted host, and a host must not pass a name's record on through it.

A listing leaves out what its caller may not discover, with no count and no error. It is a reading and never a basis: "nothing else is in this group" cannot be proposed on. Answers are equal, and the time they take may differ, as for the direct read.

### Reading the past

Every read above is of the current state. A historical read names a coordinate of the worldline and answers for that coordinate and no other: what a name held then, or a file's content then. It gives no basis to propose on.

- **The basis.** The answer names the coordinate it was made at. If the log does not hold what is needed to rebuild that state, the read fails and says so. It never answers with the nearest state it has. Core can rebuild a worldline at a tick (`provenance_store.rs:2196`), and nothing offers that under a grant.
- **The authority.** It is decided first, for the coordinate that is asked for. Authority over the current state is not authority over the past, and a name or file that is visible now says nothing about what was there before. `ReadAtoms` opens only the current state today. Letting it open the past as well would change what grants that exist mean, so the past needs an authority of its own. The topic already lists the authority to inspect historical evidence apart from the others. How a grant states it, and for which coordinates, is for the owner to decide in the task for it.
- **A denial** is one answer, whether the coordinate does not exist, is out of scope, or held no such record. Only a caller who may discover at that coordinate is told of an absence there.

### Files without names

The files of an aperture that exists today have content and causal sites and no names. They keep both. They are read and saved as today.

Nothing names them silently: not opening the aperture, not a path the host knows, not equal bytes. Nothing makes them again under a name either. A creation at the path of such a file would do that, because Echo sees a vacant name. So **an aperture has names only if its genesis says so**, and one without them refuses every request that carries a name, with a reason that says why. In an aperture with names every file has one from the start. A genesis that has names and a file without one is refused. Giving names to such an aperture is an explicit later decision of the owner.

### After a crash

One operation is one runtime transaction, so its records become durable together.

| The process stops                                      | The next open shows                                                                                        | Today's rule for every Tick                                                                  |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| Before the submission is in the log                    | The names as before. The proposal was never made.                                                          | `docs/topics/WAL.md:61-64`                                                                   |
| After that, and before the Tick's commit record        | The names as before, until the open decides the submission, which it does before anybody reads.            | `crates/echo-file-aperture-runtime/src/aperture.rs:175`                                      |
| When the commit record was written and its sync failed | All of the decision or none of it. The live host shows none, and answers that the settlement is not known. | `docs/topics/WAL.md:66-73`                                                                   |
| After the sync, before the reply                       | All of the decision. The same operation ID gets the first receipt.                                         | `docs/topics/WAL.md:205` and `:264`, `crates/echo-file-aperture-runtime/src/aperture.rs:427` |

P14 shows it for the prototype: an injected failure at each of the four frames of the Tick's transaction and before its commit record leaves nothing, and after one at or after the sync of that record the next open shows everything. In the last case the receipt is the same after recovery. A killed process and a torn write were not tried.

_The second row describes the code of today, and it is a known gap ([README of the binding](../../crates/echo-file-aperture-runtime/README.md#what-is-missing)). The owner ruled on 2026-12-23 that an uncertain operation is never silently decided again. That covers a submission of whose decision the log holds an unfinished part, and one without any trace of a decision, unless [the certificate of a normal shutdown](shutdown-certificate.md) shows that it was never settled. With [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) and [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838), the open no longer decides it and its outcome is unknown. See [Forgotten decisions](../topics/FileAperture.md#forgotten-decisions)._

## What generic core needs

**1. A fixed operation over one to three records.** A package fixes a list of slots. An invocation supplies the record keys, the expected states and the bytes. If every condition holds, every write is in one commit. Otherwise nothing is written.

| Slot    | Condition                                                               | Write                                                                 |
| ------- | ----------------------------------------------------------------------- | --------------------------------------------------------------------- |
| Create  | The record is absent                                                    | A node of a fixed type with an atom, and one edge to it from a parent |
| Replace | The record has the fixed types and the expected digest                  | The atom                                                              |
| Put     | The record is in the state the invocation names: absent, or this digest | As for create, or as for replace                                      |
| End     | The record has the fixed types and the expected digest                  | Another fixed node type. The atom stays                               |
| Keep    | The record has the fixed types and the expected digest                  | Nothing                                                               |

"Put" is a compare-and-set in which absence is a state. With it a fresh name and a vacated one need no separate packages, and there are seven. "Put" alone would also replace a name that still holds a file, and that file would lose its name without being ended. The package refuses that, because the record it puts must lead to nothing before. A file is always created by "create", so no package can overwrite one by mistake. Each package is still one closed law, as ADR 0024 requires.

| Package               | Slots                                                   | What the names lead to, before and after                                       |
| --------------------- | ------------------------------------------------------- | ------------------------------------------------------------------------------ |
| Create a file         | Put the name, create the file                           | Nothing, then the created record                                               |
| Create a group        | Put the name                                            | Nothing, then itself                                                           |
| Remove                | End the file, replace the name                          | The ended record, then nothing                                                 |
| Replace by a new file | End the old file, replace the name, create the new file | The ended record, then the created one                                         |
| Save at a name        | Replace the file's content, keep the name               | The replaced record, and the same after                                        |
| Rename                | Replace the old name, put the new one                   | Old: a record X other than itself, then nothing. New: nothing, then X          |
| Rename over a file    | End the file that loses its name, replace both names    | Old: a record X other than itself, then nothing. New: the ended record, then X |

In core's terms the third column is a **reference**: 32 bytes at a fixed place of a record's atom that are the key of another record, or zeros. The package fixes the place and the rule, and core compares bytes. It takes no key from the request that is not also a slot's, and adds no read, because the atom is read for its digest anyway.

A content proposal keeps today's compare-and-set.

- **Repeated keys.** Admission refuses an invocation with two equal record keys, whatever the package.
- **The parent** is not a slot. It is a record the same operation creates, or one that must exist in the root warp with the type the package fixes. It is checked when the operation runs and needs no expected state, because no record is ever deleted. It costs one step and one node read. Its atom is not read: whether a name holds a group is the contract's to check, and that never changes.
- **The edge.** The footprint reads the parent's node, and writes the edge and the outgoing range of the parent and the edge's type. The range must be declared, because it is how a reader of the range learns of an insertion. Two writes of one range conflict (`footprint.rs:419`). So each edge gets a type derived from the record it leads to, and each range has at most one member. P8 shows both: with one shared type one of two creations gets a conflict, and with a type each both commit, also beside a write to the parent's atom. The node of the parent is not declared as written. The guard for native rules asks for that (`footprint_guard.rs:231-240`), and authored effects do not (`edict_effects/derive.rs:169-185`). It would make all creations in one group conflict. The price is that no single range holds a whole group. A listing reads all edges of the parent in one state, which is enough because it is never a basis. No reader misses a creation in its own Tick today. A native rule never shares a commit with an operation (`head_inbox.rs:1235`), and an effect declares the ranges it reads. One check of an effect covers all edges of a node, for a content-addressed one it adopts (`edict_effects/derive/checks.rs:115`). So a package must not name a content-addressed type as its parent's.
- **Refusals.** A digest that does not match, an observation that changed, and a node of the ended type are all stale. Today the binding reports the last two as faults (`crates/echo-file-aperture-runtime/src/runtime.rs:549`). A reference that is not what the package requires is a refusal of its own kind and never reported as stale.

**2. A read that can answer "absent" and names the node's type.** flyingrobots/echo#1794 added it: [`discover_node_under_grant`](one-admission-path.md#the-direct-read-of-one-nodes-presence). The type tells that a file has ended, and the aperture's removal, flyingrobots/echo#1773, tells the caller. A grant has a second capability label, `Discover`. Under it a read of a covered key tells whether the record is present or absent. It names the basis of an absence and the type of a record that is present. The basis of a present record comes with its atom, under `ReadAtoms`, because it is a digest over the content. `ReadAtoms` gives the content and tells of no absence: that answer stays `Denied`, and a caller with both labels asks for the presence. A grant without capabilities confers none. A grant for a whole worldline already covers records created later.

The label joins the format that exists, and there is no second version. That format is an array of labels, limited to one before. Raising the limit to two left every existing grant with its bytes, its identity and its meaning. A host that does not know the label refuses the grant. This amends ruling C009, which fixes what a read grant holds. [The amendment](one-admission-path.md#amendment-of-2026-12-23-the-label-discover) is recorded with that ruling.

Both are stated in records, node types, atoms, edges, keys and grants. Neither mentions a file, name, path, directory or mode.

## The decisions

The options are as the owner saw them. The last column is his ruling. The amendments narrow two of them: a save at a name carries the name's basis, whatever decision 3 (a) says of a save by replacement, and the capability of decision 7 joins the present grant format.

|     | Question                                                   | Options and consequences                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Ruled                                                                                                                                                                                |
| --- | ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1   | Which shape?                                               | **(a)** One record for each name, with the new operation. **(b)** One record for each directory: false conflicts, and a creation needs the operation anyway. **(c)** Effects: unrelated commits refuse them.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | (a)                                                                                                                                                                                  |
| 2   | What does a removal depend on?                             | **(a)** The name and the content: it never wins over a save it did not see, and a later save is refused. **(b)** The name alone: cheaper, and it can hide a save (P6).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | (a), as flyingrobots/echo#1773 asks                                                                                                                                                  |
| 3   | Do a rename and a save of the same file affect each other? | **(a)** No. B renames `x` to `y`, then A saves "x" by replacement, and the save goes to F, which is now at `y`. Nothing is lost, and `x` stays vacant although A just saved it. **(b)** Yes: each makes the other stale, and work is refused that loses nothing. **(c)** The save may carry the name's basis. Then the rename refuses it, and A learns of it. WARP DRIVE would ask for this, for a program that opens and saves by path. Today's observation is enough when the name was read no later than the content (P9).                                                                                                                                                                                                                                                                     | (a). For a save at a name the amendment requires (c)                                                                                                                                 |
| 4   | Does Echo hold directories?                                | **(a)** Not at all: a label is a whole path. Then `a` and `a/b` can both be files, which no mount can show. **(b)** As groups that can be made and listed, and not removed, renamed or replaced. **A name that holds a group can never hold a file again.** When two workspaces both create `docs`, the second is refused, and has to propose everything beneath it again, in the first one's group. **(c)** Fully. That needs "this group is empty" and "this move makes no cycle" as conditions, which nothing here provides.                                                                                                                                                                                                                                                                   | (b)                                                                                                                                                                                  |
| 5   | Does Echo hold modes and symbolic links?                   | **(a)** Refuse both for now. A host has to report what it cannot propose, such as a lost executable bit. Both can come later without a migration: a mode as a record beside the file, whose absence means "not stated", and a symbolic link as one more thing a name can lead to. **(b)** Add them now, with a meaning somebody has to define.                                                                                                                                                                                                                                                                                                                                                                                                                                                    | (a)                                                                                                                                                                                  |
| 6   | Can a caller replace a file by a new one in one decision?  | **(a)** Yes. It is how a caller chooses a new identity explicitly. **(b)** No: removal, then creation, and a rival can take the name in between.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | (a)                                                                                                                                                                                  |
| 7   | Who is told that a name holds nothing?                     | **(a)** A caller with a separate capability to discover. It changes the grant format and amends [ruling C009](one-admission-path.md#the-bounded-read-grant-read-capability-and-authorized-aperture), which knows one capability. **(b)** Every caller that may read content there. No format change, and one authority then implies another, which the topic reads the ruling as excluding.                                                                                                                                                                                                                                                                                                                                                                                                       | (a)                                                                                                                                                                                  |
| 8   | What does an ended file keep?                              | **(a)** The digest and length. The state does not grow by deleted content. It gives up what flyingrobots/echo#1773 requires, that the content stays readable by its causal site. The last content is then in the log, or in the genesis file if it was never saved (`crates/echo-file-aperture-runtime/src/genesis.rs:6-9`), and no granted read shows either. **(b)** The content, written again in an ended form. It stays readable, and every removal writes up to 1 MiB. **(c)** The content, untouched, with the node's type changed. It stays readable and nothing is written again (P15). It costs one more kind of write in the operation, the node's type in the answer of a read, and a type mismatch that has to be reported as stale. As in (b), the state keeps all deleted content. | (c). It meets the acceptance of flyingrobots/echo#1773 at the least cost. Earlier revisions stay in the log and are not readable under a grant, in any option and for live files too |

## Not settled here

- **The prototype has no form of its own.** It travels inside the bytes of today's operation. Its canonical form, packages, admission and budget rules are not tried, and neither is the "put" slot as one kind. It has one rule for the references of all packages, and not the table's rule for each.
- **History.** flyingrobots/echo#1773 and flyingrobots/echo#1774 ask that a file's history stays readable. Its evidence is kept. A granted read of an earlier revision does not exist yet. [Reading the past](#reading-the-past) says what it has to keep, and how a grant states authority over the past is open.
- **Growth.** Nothing drops a vacant name, or an ended file and its content. No bound is stated, and the cost in the state root was not measured.
- **Authority to propose is as wide as the grant.** Admission compares a grant's identity (`echo_operation.rs:5420`), and does not ask which record a proposal writes.
- **How [files without names](#files-without-names) get names**, if they do.

## Evidence

The tests are in no branch. They were run at `0a6a1eb41` in a separate worktree, and all passed. They drive a trusted runtime host. P1 to P11 run on core as it is, except P8, which adds an edge to a creation. P12 to P21 run a prototype of the new operation, about 310 lines in `echo_operation.rs`, its evaluator and one new file. Settlement and recovery needed no change. P7 runs below the host.

|          | Shows                                                                                                                                                                                                                                                                                      |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| P1 to P5 | The facts they are cited for under [What the runtime does today](#what-the-runtime-does-today)                                                                                                                                                                                             |
| P6       | After the name alone is vacated, a save on an older basis commits                                                                                                                                                                                                                          |
| P7       | Writing a node's type alone ends the older basis for its atom, keeps the atom and moves the state root                                                                                                                                                                                     |
| P8       | Two creations with an edge from one parent: one conflict with a shared edge type, two commits with a type each. An older basis for absence holds. The state root covers the new records and later saves of them, and a new host recovers it                                                |
| P9       | A removal by compare-and-set with an observed name: refused after a rival save or rename, one conflict in the same Tick, a later save refused, and all of it recovers                                                                                                                      |
| P10      | With a counter in the bytes, in a new host: the digest from before two writes is refused, a current digest commits, and an identical save ends no basis                                                                                                                                    |
| P11      | After the removal of P9, a rename on an older basis for the name commits                                                                                                                                                                                                                   |
| P12      | Two atoms and a new record change in one commit. With any one of the three conditions false, nothing changes. A file is linked beneath a name of the same operation, and both move the state root. A repeated key is refused at admission                                                  |
| P13      | A rename over file T: refused after a save of T, one conflict with a save of T in the same Tick, and the records, the receipt and the state root recover. A save of the renamed file still commits                                                                                         |
| P14      | [What a stop leaves](#after-a-crash)                                                                                                                                                                                                                                                       |
| P15      | The rename of P13 with T ended by its type: T's content is kept and recovers, and a later save of T is refused                                                                                                                                                                             |
| P16      | [One coordinate, from the content](#how-long-a-basis-holds)                                                                                                                                                                                                                                |
| P17      | [The eight stale operations](#operations-from-before-a-name-was-made-again), each refused, with records and state root unchanged                                                                                                                                                           |
| P18      | [A save at a name](#a-save-of-a-file-and-a-save-at-a-name) is refused after a rename and conflicts with one in the same Tick. A save of the file commits after it                                                                                                                          |
| P19      | [A name and the content of another file](#a-name-and-its-file-in-one-decision): refused for each change that carries both, with records and state root unchanged. Without the reference the same removal lands, `bar` still leads to F, and G is live without a name                       |
| P20      | An identical save at a name leaves the state root as it was. A save and a rename on earlier bases commit after it. It is refused when the name is stale                                                                                                                                    |
| P21      | A rename away from a name in the same Tick as each request at that name, until each side has won once, and then the loser again. The same for a rename over a file and a save of that file, or at its name: the loser is refused on its old basis, and the admitted content stays readable |

Tests in the repository that show the rest: `a_restored_value_does_not_corroborate_its_origin_and_recovery_agrees` and `filesystem_wal_recovers_a_create_from_absence_commit` in `crates/warp-core/tests/executable_operation_pipeline_tests.rs`, `a_deferred_effect_on_an_old_parent_is_refused_stale` in `trusted_runtime_host/effect_tick_tests.rs`, and `after_a_failed_sync_the_live_host_and_the_next_one_read_different_bytes` in `trusted_runtime_host/granted_read_tests.rs`.
