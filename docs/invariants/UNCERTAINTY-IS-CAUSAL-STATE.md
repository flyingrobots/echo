<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# UNCERTAINTY-IS-CAUSAL-STATE

**Status:** Normative for new work, ruled by the owner on 2026-12-23. Echo does not keep all of it yet, see [What Echo does today](#what-echo-does-today).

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

An acknowledgement frontier MUST NOT advance over an unresolved operation without saying so, and a bounded window stays bounded. A recovery path has to keep the uncertainty and must not remove it to make room.

## What Echo does today

- The file-aperture contract has `OutcomeUnknown` for an operation it has forgotten, and never decides that operation again ([File aperture](../topics/FileAperture.md#forgotten-decisions)).
- **R2 is not kept after a crash.** The runtime binding decides a submission that it finds in the log without a decision. The owner ruled that this changes for the log of today, as a task of its own.
- **R3 and R4 have no mechanism.** Nothing records that an operation is unresolved, or what depends on it. How Echo tells that two operations are independent is not designed.
- WAL v2 is designed to keep these rulings and is not built. [Its RFC](../architecture/wal-v2-rfc.md#an-operation-whose-outcome-is-unknown) has the details and the open points.
