<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# echo-file-aperture-runtime

This crate binds the [file-aperture contract](../../docs/topics/FileAperture.md) to Echo's trusted runtime. It holds the content of a fixed set of files in one worldline, decides proposals to replace that content, and keeps every accepted save across a restart.

It owns the runtime host, its Ticks and its log. A caller sees the types of [`echo-file-aperture`](../echo-file-aperture/README.md) and of this crate, and none of `warp-core`.

It is not finished, and nothing in Echo uses it yet. [What is missing](#what-is-missing) says what a consumer cannot rely on.

## Use

```rust,no_run
use echo_file_aperture::{FileApertureIncarnation, FileCapabilityRef, FileSessionLimits};
use echo_file_aperture_runtime::{FileGenesis, OpenError, RuntimeFileAperture};
use std::path::Path;

fn start(
    directory: &Path,
    first: &FileGenesis,
    store: FileApertureIncarnation,
) -> Result<(), OpenError> {
    let granted = FileCapabilityRef::from_bytes([7; 32]);
    let limits = FileSessionLimits::DEFAULT;
    drop(RuntimeFileAperture::create(directory, first, store, granted, limits)?);
    // Later, and in every process after this one:
    let _aperture = RuntimeFileAperture::open(directory, granted, limits)?;
    Ok(())
}
```

`RuntimeFileAperture::ephemeral` keeps its log in memory. Everything it accepts is gone when it is dropped.

## The directory

| Name                 | What it is                                                                |
| -------------------- | ------------------------------------------------------------------------- |
| `genesis`            | The name of the store, the files, their bindings and what each first held |
| `genesis.unfinished` | The same record while the creation has not finished                       |
| `log`                | The runtime's log, with the lock that gives it one owner                  |

- **Creating and opening are two calls.** Creating needs an empty directory. Opening creates no aperture, and refuses a directory without one.
- **The genesis record is needed for recovery.** The log records changes. What they started from is only in the record.
- **The record gets its final name last**, after the log is on disk. A creation that stopped earlier is refused by both calls and never repaired. It holds no save, because opening first makes that name durable.
- **Opening decides what is undecided.** A process can stop after the log took a proposal and before its Tick. The next opening runs that Tick before it returns the aperture. It decides under the capability the host names then. If that is not the one the proposal was made with, the runtime refuses the proposal for good. That refusal is the settlement of an operation, and its receipt names the submission.
- **The two belong together.** The operation the log holds is named after the genesis. A log beside the record of another genesis is refused, also when it holds no save. So is a log that was emptied.
- **A shortened log is not always noticed.** The runtime takes a log that ends early for one whose last write was torn, and drops the unfinished rest. So a log that was cut, or an older copy, opens with fewer saves. What is dropped is kept in the log's `removed` directory. That directory is part of the recovery state of the log, so do not delete from it. [WAL](../../docs/topics/WAL.md) says what is lost with a file there.
- **A damaged log is refused.** The runtime opens no log with a damaged record, and changes nothing in it. The error names the segment, the offset and the reason. [Damage and torn writes](../../docs/topics/WAL.md#damage-and-torn-writes) says what counts as damage.
- **The record's digest finds damage.** It does not stop somebody who can write to the directory. Protecting the directory is up to the host.
- **One owner.** A second process is refused while the first has the log open, and the message names `WriterEpochLeaseUnavailable`.

## Sessions

A caller numbers its operations in a session, as [the contract](../../docs/topics/FileAperture.md#identity-and-retries) says. The log records that a session was opened, confirmed and closed, and each change is synced before the call returns.

- **A session belongs to an authority.** It is the capability the aperture was opened with. The log and the session's identity name it by a digest. A caller that knows a session of another authority cannot propose in it, confirm it or close it, and is not told whether it exists. The aperture looks a session up under its own authority and never under the one an identity states, so a made-up identity reaches nothing.
- **A store has a name.** The host gives `create` a `FileApertureIncarnation`, sixteen bytes that it gives no other store, such as random ones. It is part of every session identity, so two stores never issue the same one. It is kept in the `genesis` file and in `log/store-identity.ecwal`. It is no part of the genesis identity, the records of the log or the worldline. A log without that file gets it at the next opening, once its history fits the genesis. A directory from before stores had names is refused as `OlderFormat`, and nothing in it changes.
- **A copy has the same name.** So does a backup that is restored. Both copies can issue the same identity, and nothing here notices it. A log that was swapped for that of another store with the same genesis is refused as `LogMismatch`, but one without a name takes the name of the store that opens it. Use one copy. [The WAL v2 proposal](../../docs/architecture/wal-v2-rfc.md) has a lineage for a store that could take the place of this name.
- **Limits are per authority.** The host gives `FileSessionLimits` each time it opens the aperture. When an authority has as many sessions as its limit, its oldest unconfirmed one gives way, and a session of another authority never does. If all are confirmed, the answer is `NoRoom` with that limit.
- **The log has one limit for all.** It holds 1024 live sessions of all authorities together. When it is full, `NoRoom` names 1024 and not the limit of the authority. That is the one answer in which the sessions of others show. At the default of 16, 64 authorities fill it. To free the sessions of an authority that is not used any more, open the aperture with its capability, list them and close them.
- **An authority can list its own.** `live_sessions` names the sessions of the aperture's authority that are not closed, oldest first, and whether each is confirmed. An issuer that confirms a session and loses its identity fills a place for good, and this is how it is found. The list says nothing of other authorities. A session in it can belong to another user of the same authority that is still running, so closing one is a decision of the authority's owner. No confirmed session closes by itself.
- **Acknowledgements are in memory.** A restart loses them. That decides nothing twice, because the log holds every operation. It costs room: the window starts at its beginning again, so a new operation past it gets `WindowFull` until the caller sends its next acknowledgement. That one can cover everything at once, and the aperture then looks at each operation it covers.
- **Closing decides first.** An operation the log took and did not decide is decided before its session closes. If that fails, the session stays open and the answer is `NotRecorded`.

After a close, an operation the log holds still gets its first receipt. One it does not hold is `OutcomeUnknown`, and is never decided.

## How a proposal is decided

**Authority comes first.** The aperture is bound to the capability the host opened it with, and Echo's admission policy admits that one and no other. For each proposal the crate asks that policy whether it admits the capability the proposal claims. The session has to be of that authority too. Echo's policy decides that, and this crate compares no capability itself. A proposal without authority is an attempt and not an operation. It gets `FileProposalError::Denied` before its site, its token, its session, its operation ID or its length is looked at. Nothing is submitted, no Tick runs, and neither the log nor the aperture keeps anything of it. The denial is one value for everything it can name. It says nothing about an earlier submission under the operation ID, which may have committed. Only the contract version is read earlier. The answers are equal, and the time they take may differ, because each has a digest of the proposed bytes.

**Then the session and the operation.** A new operation needs a confirmed session of this store and a place in its window. What a proposal acknowledges has to be decided. An operation the log holds gets the decision it first got, also when its site is no longer bound. A new one is submitted to the runtime, and one Tick decides it. A read issued its basis token and kept what the runtime needs to know about that read, so the runtime finds out whether the site was written since.

**A refusal is submitted too.** For a site that is not bound, or a token of no read of the site this aperture knows, there is no basis to submit. The request then states that there is none, and the runtime refuses it at admission. So the log holds the refusal with the refused bytes, at most `MAX_CONTENT_BYTES` of them, and the operation gets the same receipt after a restart. The worldline does not advance.

When the Tick of an earlier proposal failed, or a host stopped before it, that proposal is in the log undecided. Today opening the aperture decides it before anybody reads or proposes, so no other proposal shares its Tick. That is part of the known gap under [What is missing](#what-is-missing): its outcome should be unknown.

| What the runtime did                                   | The answer                                                                                   |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------- |
| Committed it                                           | `Committed`, or `Unchanged` when nothing differed                                            |
| Found the site written since the read                  | `Obstructed`, stale basis                                                                    |
| Decided another proposal for the site in the same Tick | `Obstructed`, footprint conflict. Each proposal gets its own Tick here, so no caller sees it |
| Refused a request that states no basis                 | `Obstructed`, unresolved site or unknown basis                                               |
| Refused the capability in the Tick                     | `Obstructed`, policy denial. The host granted another one after the proposal was submitted   |
| Refused it for a reason that is not the caller's       | `InfrastructureFailure`, and the site is as it was                                           |
| Failed after it may have logged the proposal           | `IndeterminateSettlement`                                                                    |

These proposals are answered and not submitted: one in another contract version, one without authority or in a session of another, one with content above `MAX_CONTENT_BYTES`, one that acknowledges what was not decided, one in a session that was never issued or never confirmed, one under an operation ID the log holds with other input, one past the window, and a new one in a session that is closed or of another store.

## When the log fails

A write to the log can fail so that nobody here knows whether the log has the record. The aperture then uses the log no more, and says only what stays true whatever the next host finds. The host has to open it again. That is so after a failed proposal and a failed Tick, whatever failed, and after a change to a session that may be in the log. It stays so when the log can be read or written again, because the runtime does not go back for a record it lost sight of. A Tick with nothing to decide succeeds then, so its success would prove nothing.

| What is asked                            | Until the aperture is opened again                                                                     |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| The proposal that failed                 | `IndeterminateSettlement` at first. Then the same if this aperture holds it, and else `OutcomeUnknown` |
| An operation that was decided before     | Its receipt                                                                                            |
| Any other operation                      | `OutcomeUnknown`                                                                                       |
| A proposal without authority             | `Denied`                                                                                               |
| Opening, confirming or closing a session | `NotRecorded`                                                                                          |
| `live_sessions`                          | `SessionsUnavailable`                                                                                  |
| The content of a site                    | `StorageFailed`. The log can hold a later content than the one in memory                               |

There is one more answer in the code, and no ordinary path to it is known. A proposal that finds an earlier one undecided has that one decided first, and ends in `InfrastructureFailure` when that fails. This host then sent nothing for its own. But opening the aperture decides what waits, and after a failed proposal or Tick the aperture gives the answers above. So no earlier one is left undecided while the log works. A test gets there by submitting a proposal without its Tick.

If the decision survived, the next host gives it. If nothing of the operation survived, the caller sends it again, and it is decided then. If anything else survived, the next host decides the operation too, and should not: see the known gap under [What is missing](#what-is-missing). A token from before the restart is known once the site is read again. Confirming and closing again is safe. A session whose opening was not recorded is unconfirmed or was never issued.

A creation that fails before its last step leaves a directory that is `CreationUnfinished`. When only the last sync fails, the directory opens as a whole aperture. No save can be in it yet, so nothing is lost if a power loss makes it unfinished again.

## What is missing

The tasks are part of flyingrobots/echo#1752.

- **Authority to read.** A read asks for none, flyingrobots/echo#1798. So any caller that holds the aperture can still learn from a read whether a site is bound. The five shared cases about it are skipped here, and `tests/conformance_tests.rs` names them.
- **Names.** A genesis cannot state any, so every name is answered with `WithoutNames`, flyingrobots/echo#1805 and flyingrobots/echo#1806.
- **Ending a binding.** Nothing here ends one.
- **Known gap: an operation without an established outcome is decided.** The owner's rule is that such an operation stays uncertain, so `OutcomeUnknown`, unless its settlement or the absence of one is independently established. This binding does otherwise in three cases:
    1. The submission is an unfinished piece at the end of the log. The operation is decided as a new one when it is sent again.
    2. The submission is whole and its decision is an unfinished piece. The operation is decided again when the aperture opens.
    3. The submission is whole and nothing of a decision is left. The operation is decided when the aperture opens. An ordinary crash between the two is enough. The owner decided that such an operation goes on only after a normal shutdown that certified it, see [the design of that certificate](../../docs/architecture/shutdown-certificate.md). It is not implemented.

    In the last two cases another grant can give another decision. Recovery moves an unfinished piece to `log/removed` and tells nobody what is in it. The tests named `known_defect_*` in `src/aperture/failed_sync_tests.rs` show the first two. Other tests expect the decision of the third, among them `opening_decides_what_was_accepted_before_anybody_reads`. flyingrobots/echo#1837 makes recovery report the pieces and hold a submission back, flyingrobots/echo#1838 corrects the answers here, and flyingrobots/echo#1839 adds an explicit reconciliation.

- **A failed sync the next host cannot see.** After a failed sync some filesystems still show the bytes, and the next sync of the file succeeds without writing them. The next host can then decide on a record that a later power loss takes away. Echo's log has no answer to that yet. [The design of its next version](../../docs/architecture/wal-v2-rfc.md) covers it.
- **Tokens grow.** Each read at a new coordinate keeps a token for as long as the aperture is open.
