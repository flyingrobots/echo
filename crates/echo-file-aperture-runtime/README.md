<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# echo-file-aperture-runtime

This crate binds the [file-aperture contract](../../docs/topics/FileAperture.md) to Echo's trusted runtime. It holds the content of a fixed set of files in one worldline, decides proposals to replace that content, and keeps every accepted save across a restart.

It owns the runtime host, its Ticks and its log. A caller sees the types of [`echo-file-aperture`](../echo-file-aperture/README.md) and of this crate, and none of `warp-core`.

It is not finished, and nothing in Echo uses it yet. [What is missing](#what-is-missing) says what a consumer cannot rely on.

## Use

```rust,no_run
use echo_file_aperture::FileCapabilityRef;
use echo_file_aperture_runtime::{FileGenesis, OpenError, RuntimeFileAperture};
use std::path::Path;

fn start(directory: &Path, first: &FileGenesis) -> Result<(), OpenError> {
    let granted = FileCapabilityRef::from_bytes([7; 32]);
    drop(RuntimeFileAperture::create(directory, first, granted)?);
    // Later, and in every process after this one:
    let _aperture = RuntimeFileAperture::open(directory, granted)?;
    Ok(())
}
```

`RuntimeFileAperture::ephemeral` keeps its log in memory. Everything it accepts is gone when it is dropped.

## The directory

| Name                 | What it is                                               |
| -------------------- | -------------------------------------------------------- |
| `genesis`            | The files, their bindings and what each first held       |
| `genesis.unfinished` | The same record while the creation has not finished      |
| `log`                | The runtime's log, with the lock that gives it one owner |

- **Creating and opening are two calls.** Creating needs an empty directory. Opening creates no aperture, and refuses a directory without one.
- **The genesis record is needed for recovery.** The log records changes. What they started from is only in the record.
- **The record gets its final name last**, after the log is on disk. A creation that stopped earlier is refused by both calls and never repaired. It holds no save, because opening first makes that name durable.
- **Opening decides what is undecided.** A process can stop after the log took a proposal and before its Tick. The next opening runs that Tick before it returns the aperture. It decides under the capability the host names then. If that is not the one the proposal was made with, the runtime refuses the proposal for good. That refusal is the settlement of an operation, and its receipt names the submission.
- **The two belong together.** The operation the log holds is named after the genesis. A log beside the record of another genesis is refused, also when it holds no save. So is a log that was emptied.
- **A shortened log is not always noticed.** The runtime takes a log that ends early for one whose last write was torn, and drops the unfinished rest. So a log that was cut, or an older copy, opens with fewer saves. What is dropped is kept in the log's `removed` directory.
- **A damaged log is refused.** The runtime opens no log with a damaged record, and changes nothing in it. The error names the segment, the offset and the reason. [Damage and torn writes](../../docs/topics/WAL.md#damage-and-torn-writes) says what counts as damage.
- **The record's digest finds damage.** It does not stop somebody who can write to the directory. Protecting the directory is up to the host.
- **One owner.** A second process is refused while the first has the log open, and the message names `WriterEpochLeaseUnavailable`.

## How a proposal is decided

**Authority comes first.** The aperture is bound to the capability the host opened it with, and Echo's admission policy admits that one and no other. For each proposal the crate asks that policy whether it admits the capability the proposal claims. Echo's policy decides that, and this crate compares no capability itself. A proposal without authority is an attempt and not an operation. It gets `FileProposalError::Denied` before its site, its token, its session, its operation ID or its length is looked at. Nothing is submitted, no Tick runs, and neither the log nor the aperture keeps anything of it. The denial is one value for everything it can name. It says nothing about an earlier submission under the operation ID, which may have committed. Only the contract version is read earlier. The answers are equal, and the time they take may differ, because each has a digest of the proposed bytes.

**Then the operation.** One the log holds gets the decision it first got, also when its site is no longer bound. A new one is submitted to the runtime, and one Tick decides it. A read issued its basis token and kept what the runtime needs to know about that read, so the runtime finds out whether the site was written since.

**A refusal is submitted too.** For a site that is not bound, or a token of no read of the site this aperture knows, there is no basis to submit. The request then states that there is none, and the runtime refuses it at admission. So the log holds the refusal with the refused bytes, at most `MAX_CONTENT_BYTES` of them, and the operation gets the same receipt after a restart. The worldline does not advance.

When a Tick fails, its proposal stays in the log undecided. The next proposal is submitted only after that one is decided. While that fails too, the answer is `InfrastructureFailure` and nothing is submitted.

| What the runtime did                                   | The answer                                                                                   |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------- |
| Committed it                                           | `Committed`, or `Unchanged` when nothing differed                                            |
| Found the site written since the read                  | `Obstructed`, stale basis                                                                    |
| Decided another proposal for the site in the same Tick | `Obstructed`, footprint conflict. Each proposal gets its own Tick here, so no caller sees it |
| Refused a request that states no basis                 | `Obstructed`, unresolved site or unknown basis                                               |
| Refused the capability in the Tick                     | `Obstructed`, policy denial. The host granted another one after the proposal was submitted   |
| Refused it for a reason that is not the caller's       | `InfrastructureFailure`, and the site is as it was                                           |
| Failed after it may have logged the proposal           | `IndeterminateSettlement`                                                                    |

Four proposals are answered and not submitted: one in another contract version, one without authority, one under an operation ID the log holds with other input, and one with content above `MAX_CONTENT_BYTES`.

## What is missing

The tasks are part of flyingrobots/echo#1752.

- **Sessions.** An operation's session is part of its identity and nobody checks who issued it. So `FileAperture` is not implemented, and the contract's shared cases do not run here.
- **Authority to read.** A read asks for none, flyingrobots/echo#1798. So any caller that holds the aperture can still learn from a read whether a site is bound.
- **Ending a binding.** Nothing here ends one.
- **After a storage failure** an operation that this host no longer shows can be in the log. The crate does not say so yet.
- **Tokens grow.** Each read at a new coordinate keeps a token for as long as the aperture is open.
