<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# UNCERTAINTY-IS-CAUSAL-STATE

**Status:** Normative for new work. The owner ruled the principle and the table of R1 on 2026-12-23. R2 to R5 paraphrase the same ruling, and mark what this page infers. Echo does not keep all of it yet, see [What Echo does today](#what-echo-does-today).

## Invariant

> **Uncertainty is part of the causal state.**

The owner's explanation: "An unresolved operation isn't merely an error condition. It's information about what the runtime can and cannot establish. That information has consequences for subsequent lawful execution."

And: "Uncertainty should propagate through causal dependencies."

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

A surviving request establishes that the request existed. It does not establish that it was never settled, and it is no permission to decide it again.

### R3 — One uncertain operation is not a damaged store

Uncertainty about one operation MUST NOT be treated as evidence that committed history is missing, and the reverse. Missing committed history still needs the recovery hold. An unresolved operation MUST NOT block later work that is causally independent of it.

### R4 — Dependents do not assume an absence

An operation whose correctness depends on unresolved effects MUST NOT assume that those effects were absent.

### R5 — No frontier passes an unresolved operation silently

An acknowledgement frontier MUST NOT advance over an unresolved operation without saying so, and a bounded window stays bounded. A recovery path has to keep the uncertainty. This page infers that it must not be removed to make room.

## What Echo does today

- **R1 and R2** hold for a file operation that was forgotten ([File aperture](../topics/FileAperture.md#forgotten-decisions)). They do not hold for a submission that the log holds without a settlement: the file aperture's runtime binding decides it when it opens. After a Tick whose write failed the same host decides nothing more, and the next opening does. They do not hold either for an operation in an unfinished submission, which the binding decides as a new one when it is sent again. A Tick that was refused before anything was written demonstrably settled nothing, and its submission may be decided again. [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) holds a submission without an established outcome back, and [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) answers `OutcomeUnknown`. The owner said "D4 applies to today's WAL", where D4 is [decision 16 of WAL v2](../architecture/wal-v2-rfc.md#11-the-owners-decisions), and named only WAL v2 for a request of which no trace of a settlement is left. That today's log follows the same rule there is a reading of the first statement.
- **R3 and R4** have no mechanism for submitted operations and file saves: nothing records there that an outcome is unresolved, or what depends on it. [flyingrobots/echo#1838](https://github.com/flyingrobots/echo/issues/1838) adds both for file saves. For other submissions [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) lets one go on only if recorded facts show that it does not depend on a held one. External actions do have a durable `OutcomeUnknown` settlement ([ADR 0026](../adr/0026-durable-external-action-settlement.md)).
- **R5** holds while an aperture is open: an acknowledgement that covers an undecided operation is refused. The runtime binding loses its acknowledgements at a restart. [flyingrobots/echo#1839](https://github.com/flyingrobots/echo/issues/1839) adds a recorded way for a session to go on.
- WAL v2 is designed to keep these rulings and is not built. [Its RFC](../architecture/wal-v2-rfc.md#an-operation-whose-outcome-is-unknown) has the details and the open points.
