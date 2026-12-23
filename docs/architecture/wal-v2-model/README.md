<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Failure model of the proposed WAL v2 recovery

This belongs to [RFC: Echo WAL v2](../wal-v2-rfc.md). It is not Echo's recovery and no Echo code uses it. It tests the decisions the RFC proposes on small, made-up logs, and shows that wrong evidence about such a test is told apart.

Run it from the root of the repository with Python 3.10 or later. It needs no packages and `verify` writes nothing.

```sh
python3 -B docs/architecture/wal-v2-model/model.py verify
python3 -B docs/architecture/wal-v2-model/compare.py
```

`verify` runs every case, has Axio's evaluator judge the result and fifteen controls, tries eight orders of the same storage steps, and compares all it built with `evidence/`. After a deliberate change, `model.py write` replaces `evidence/`. `model.py observations` prints the raw observations, about 8.6 MB, which are not kept here: `evidence/observations.json` holds their SHA-256, the number of cases and the decisions.

## Files

- `model.py` holds the cases, the recovery under test, the adapter to Axio and the controls.
- `compare.py` does the arithmetic of a flipped length in today's commit record.
- `measure_sync.py` times storage steps without Echo. It is run by hand and is no part of `verify`.
- `evidence/` holds the bundle and the receipt of the correct run, the receipts of the controls, and the digest of the observations.
- `vendor/axio/` holds `evaluator.py` and `jcs.py`, unmodified, from [flyingrobots/axio](https://github.com/flyingrobots/axio/tree/c475f48d36ab80a545b91564f78619c2ae5e1541/experiments/m0/candidates/python-baseline) at commit `c475f48d36ab80a545b91564f78619c2ae5e1541`, directory `experiments/m0/candidates/python-baseline`. Their licence is Apache-2.0, in `vendor/axio/LICENSE`. `verify` checks the three files against `vendor/axio/SHA256SUMS`. `scripts/ensure_spdx.sh` skips the directory, because a header would change the files.

## The cases

A store is a list of segments, one named frontier, and the tails a repair has set aside. Records A, B and C have 316 bytes each, name their store, and are chained by digest. SHA-256 stands in for every check.

| Group                        | What it covers                                                                                                                                                                                                                                                                                                                                        |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| One commit                   | B is written and published after A: every cut of B, every phase up to the acknowledgement, every later loss of its bytes, each of the 64 bits of its length, a damaged or missing frontier, a different history, a record or a frontier of another store, and tails that only look incomplete: noise, zeros, a damaged start, another store or parent |
| A group of two commits       | B and C are written behind one publication, in one segment and across a rotation. After each step a crash keeps or loses each unsynced effect on its own                                                                                                                                                                                              |
| Loss after acknowledgement   | A and B in a first segment and C in a second: every cut of either segment, each bit of B's length, a damaged body or digest, and a missing segment                                                                                                                                                                                                    |
| An interrupted repair        | A crash after each step of setting an incomplete tail aside, and a second tail after the first                                                                                                                                                                                                                                                        |
| Repeated recovery (all rows) | Recovery runs again on what the first run left. It must decide the same, and a refusal must have left every byte                                                                                                                                                                                                                                      |

The expected decision is written down where a case is built, from which steps were done and which bytes survived. It never comes from the recovery under test. The number of acknowledged commits is known to the test and never to the recovery.

## The controls

Each control changes one thing in the correct run and names in advance which obligations Axio must report as not met, and with which reason.

| Control                                                       | Obligations not met                             | Reason  |
| ------------------------------------------------------------- | ----------------------------------------------- | ------- |
| A case removed, or one repeated                               | inventory                                       | failed  |
| A healthy log refused, or an incomplete tail opened           | classification                                  | failed  |
| A log opened without an acknowledged commit                   | classification, ack-floor                       | failed  |
| The log cut, or the frontier lowered, during a refusal        | preservation                                    | failed  |
| An incomplete tail removed without a copy                     | preservation                                    | failed  |
| An acknowledged record that is damaged, treated as a tail     | classification, preservation, ack-floor, repeat | failed  |
| A second attempt that opens what the first one refused        | repeat                                          | failed  |
| The bytes of another case, or another number of acknowledged  | placement                                       | failed  |
| One observation missing                                       | ack-floor                                       | missing |
| Observations of another run                                   | all six                                         | missing |
| A recovery that trusts the stored length and cuts, as v1 does | classification, preservation, ack-floor, repeat | failed  |

## What it does not show

- It encodes no byte of Echo's format and runs no Echo code. "As v1 does" means the same rule, not the same program.
- No file is written and nothing is synced. A crash is a choice of which unsynced effects survived, and bytes that did not survive in front of surviving ones read as zeros. A real filesystem can do more than that.
- The adapter is trusted. Axio judges the adapter's six claims and never sees a log, so an error in the adapter or in an expected decision would pass.
- Checkpoints, reclaimed segments, writer epochs, repairs that need authority, a failed sync during a repair and more than two commits in a group are not modelled.
- Two checks of the recovery can each be removed without failing a case, since the chain, the record digest and the fixed record size catch the same damage here: the header's own digest and the rule for a missing segment. Removing any other one fails the run: the lower bound, the comparison at the bound, the chain, the record digest, the header's fields, the lineage of the frontier, the start of an incomplete tail, the rule for bytes behind one, and the copy before the cut.
