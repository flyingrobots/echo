<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# UNCERTAINTY-IS-CAUSAL-STATE

**Status:** Normative for new work. The owner ruled the principles and the tables of R1, R6 and R7 on 2026-12-23. The other text paraphrases his rulings of that day, and marks what this page infers. Echo does not keep all of it yet, see [What Echo does today](#what-echo-does-today).

## Invariant

> **Uncertainty is part of the causal state.**

The owner's explanation: "An unresolved operation isn't merely an error condition. It's information about what the runtime can and cannot establish. That information has consequences for subsequent lawful execution."

And: "Uncertainty should propagate through causal dependencies."

Two principles of the owner belong to it:

> **The inability to establish a fact is not evidence of its absence.**

And, about a normal shutdown:

> […] **the absence of an event is itself consequential information that must be witnessed.**

## Rulings

"MUST" and "MUST NOT" follow RFC 2119 convention.

### R1 — Four situations are told apart

The owner's table:

| Evidence                               | Permitted behavior                                |
| -------------------------------------- | ------------------------------------------------- |
| Original settlement established        | Return original settlement                        |
| Operation demonstrably never settled   | Resume under the original identity                |
| Settlement uncertain                   | `OutcomeUnknown`                                  |
| Committed history demonstrably missing | Fence affected history and require reconciliation |

### R2 — An uncertain operation is never silently decided again

A surviving request establishes that the request existed. It does not establish that it was never settled, and it is no permission to decide it again. It may be decided if sufficient evidence shows that settlement has not occurred, see R7.

Deleting evidence is no such permission either. "Deleting evidence must not silently convert an uncertain operation into a new operation."

### R3 — One uncertain operation is not a damaged store

Uncertainty about one operation MUST NOT be treated as evidence that committed history is missing, and the reverse. Missing committed history still needs the recovery hold. An unresolved operation MUST NOT block later work that is causally independent of it.

### R4 — Dependents do not assume an absence

An operation whose correctness depends on unresolved effects MUST NOT assume that those effects were absent.

### R5 — No frontier passes an unresolved operation silently

An acknowledgement frontier MUST NOT advance over an unresolved operation without saying so, and a bounded window stays bounded. A recovery path has to keep the uncertainty. This page infers that it must not be removed to make room.

### R6 — A failed observation is not an absence

Whoever observes uncertain storage MUST tell three outcomes apart. "Only the second permits conclusions based on absence." The owner's table:

| Observation     | Meaning                                      |
| --------------- | -------------------------------------------- |
| `Present`       | The record exists                            |
| `Absent`        | A successful observation establishes absence |
| `Indeterminate` | Storage could not establish either           |

### R7 — That something did not happen needs a witness of its own

The owner's states of an operation:

| State            | Meaning                                                             |
| ---------------- | ------------------------------------------------------------------- |
| `Pending`        | Accepted, with sufficient evidence that settlement has not occurred |
| `OutcomeUnknown` | Settlement cannot be established                                    |
| `Committed`      | Successful settlement established                                   |
| `Refused`        | Definitive refusal established                                      |

"A clean shutdown is a positive assertion that certain things did _not_ happen." So a normal shutdown can preserve `Pending` across a restart. That a host merely ended asserts nothing. The assertion holds only until Echo runs again: it MUST be consumed or ended durably before resumed work can have an acknowledged effect, and it MUST NOT come back because later history was lost. What cannot be excluded inside one store is documented with [the design](../architecture/shutdown-certificate.md#8-what-the-next-opening-finds-after-a-loss), a rollback of the whole store above all.

## What Echo does today

- **R1 and R2** hold for a file operation that was forgotten ([File aperture](../topics/FileAperture.md#forgotten-decisions)). They do not hold for a submission that the log holds without a settlement: the file aperture's runtime binding decides it when it opens. After a Tick whose write failed the same host decides nothing more, and the next opening does. They do not hold either for an operation in an unfinished submission, which the binding decides as a new one when it is sent again. A Tick that was refused before anything was written demonstrably settled nothing, and its submission may be decided again. [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) holds a submission without an established outcome back, and [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) answers `OutcomeUnknown`. The owner decided that this holds for the log of today, also for a request of which no trace of a settlement is left, unless the certificate of a normal shutdown covers it ([WAL v2, decision 18](../architecture/wal-v2-rfc.md#11-the-owners-decisions)).
- **R3 and R4** have no mechanism for submitted operations and file saves: nothing records there that an outcome is unresolved, or what depends on it. [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) adds both for file saves. For other submissions [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) lets one go on only if recorded facts show that it does not depend on a held one. External actions do have a durable `OutcomeUnknown` settlement ([ADR 0026](../adr/0026-durable-external-action-settlement.md)).
- **R5** holds while an aperture is open: an acknowledgement that covers an undecided operation is refused. The runtime binding loses its acknowledgements at a restart. [flyingrobots/echo#1839](https://github.com/flyingrobots/echo/issues/1839) adds a recorded way for a session to go on.
- **R6** has no common type yet, and it is not kept everywhere. A known case is a write that failed and a read after it that failed too ([flyingrobots/echo#1842](https://github.com/flyingrobots/echo/issues/1842)). [The design of the shutdown certificate](../architecture/shutdown-certificate.md#4-present-absent-indeterminate) proposes the type. It also says which readers have to keep the rule before a certificate can be trusted.
- **R7** has no mechanism. No host shuts down in a way that the log shows. [flyingrobots/echo#1844](https://github.com/flyingrobots/echo/issues/1844) adds it, and [its design](../architecture/shutdown-certificate.md) is a proposal.
- WAL v2 is designed to keep these rulings and is not built. [Its RFC](../architecture/wal-v2-rfc.md#an-operation-whose-outcome-is-unknown) has the details and the open points.
