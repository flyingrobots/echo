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
- **Opening decides what is undecided.** A process can stop after the log took a proposal and before its Tick. The next opening runs that Tick before it returns the aperture. It decides under the capability the host names then. If that is not the one the proposal was made with, the proposal is denied for good.
- **The two belong together.** The operation the log holds is named after the genesis. A log beside the record of another genesis is refused, also when it holds no save. So is a log that was emptied.
- **A shortened log is not always noticed.** The runtime takes a log that ends early for one whose last write was torn, and drops the unfinished rest. So a log that was cut, or an older copy, opens with fewer saves. What is dropped is kept in the log's `removed` directory.
- **A damaged log is refused.** The runtime opens no log with a damaged record, and changes nothing in it. The error names the segment, the offset and the reason. [Damage and torn writes](../../docs/topics/WAL.md#damage-and-torn-writes) says what counts as damage.
- **The record's digest finds damage.** It does not stop somebody who can write to the directory. Protecting the directory is up to the host.
- **One owner.** A second process is refused while the first has the log open, and the message names `WriterEpochLeaseUnavailable`.

## How a proposal is decided

A read issues a basis token and keeps what the runtime needs to know about that read. A proposal is submitted to the runtime on that basis, and one Tick decides it. The runtime finds out whether the site was written since the read. This crate compares nothing itself.

When a Tick fails, its proposal stays in the log undecided. The next proposal is submitted only after that one is decided. While that fails too, the answer is `InfrastructureFailure` and nothing is submitted.

| What the runtime did                                   | The answer                                                                                   |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------- |
| Committed it                                           | `Committed`, or `Unchanged` when nothing differed                                            |
| Found the site written since the read                  | `Obstructed`, stale basis                                                                    |
| Decided another proposal for the site in the same Tick | `Obstructed`, footprint conflict. Each proposal gets its own Tick here, so no caller sees it |
| Refused the capability                                 | `Obstructed`, policy denial                                                                  |
| Refused it for a reason that is not the caller's       | `InfrastructureFailure`, and the site is as it was                                           |
| Failed after it may have logged the proposal           | `IndeterminateSettlement`                                                                    |

The crate answers four things without the runtime: another contract version, an operation ID the log holds with other input, content above `MAX_CONTENT_BYTES`, and a site or a token it does not know.

## What is missing

The tasks are part of flyingrobots/echo#1752.

- **Sessions.** An operation's session is part of its identity and nobody checks who issued it. So `FileAperture` is not implemented, and the contract's shared cases do not run here.
- **Remembered refusals.** A refusal for an unknown site or token is not in the log. The same operation ID can be decided later.
- **Authority.** A read asks for none. A proposal for an unknown site or token gets that answer before the runtime sees its capability.
- **After a storage failure** an operation that this host no longer shows can be in the log. The crate does not say so yet.
- **Tokens grow.** Each read at a new coordinate keeps a token for as long as the aperture is open.
