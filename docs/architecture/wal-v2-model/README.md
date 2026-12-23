<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Failure model of the proposed WAL v2 recovery

This belongs to [RFC: Echo WAL v2](../wal-v2-rfc.md). It is not Echo's recovery and no Echo code uses it. It tests the decisions the RFC proposes on small, made-up logs, and shows that wrong evidence about such a test is told apart.

Run it from the root of the repository with Python 3.10 or later. It needs no packages and `verify` writes nothing.

```sh
python3 -B docs/architecture/wal-v2-model/model.py verify
python3 -B docs/architecture/wal-v2-model/compare.py
```

`verify` runs every case, has Axio's evaluator judge the result and twenty-five controls, tries eight orders of the same storage steps, and compares all it built with `evidence/`. After a deliberate change, `model.py write` replaces `evidence/`. `model.py observations` prints the raw observations, about 85 MB, which are not kept here: `evidence/observations.json` holds their SHA-256, the number of cases, of distinct stores and of interruptions, and the decisions. It takes about 60 seconds of processor time.

## Files

- `model.py` holds the cases, the recovery under test, the adapter to Axio and the controls.
- `compare.py` does the arithmetic of a flipped length in today's commit record.
- `measure_sync.py` times storage steps without Echo. It is run by hand and is no part of `verify`.
- `evidence/` holds the bundle and the receipt of the correct run, the receipts of the controls, and the digest of the observations.
- `vendor/axio/` holds `evaluator.py` and `jcs.py`, unmodified, from [flyingrobots/axio](https://github.com/flyingrobots/axio/tree/c475f48d36ab80a545b91564f78619c2ae5e1541/experiments/m0/candidates/python-baseline) at commit `c475f48d36ab80a545b91564f78619c2ae5e1541`, directory `experiments/m0/candidates/python-baseline`. Their licence is Apache-2.0, in `vendor/axio/LICENSE`. `verify` checks the three files against `vendor/axio/SHA256SUMS`. `scripts/ensure_spdx.sh` skips the directory, because a header would change the files.

## The cases

A transaction is two frames and a commit, each a record of 128 bytes, chained by digest. A store is a list of segments, one named frontier, what a repair has set aside, and its own place in a parent directory. SHA-256 stands in for every check.

For the bytes of a file and for its name in a directory, what a process reads and what is on the disk are kept apart. Three events are told apart:

- **A process dies.** Everything it wrote can still be read, and only what was synced is on the disk.
- **A sync fails.** Its bytes, or a new name, can still be read and are not on the disk. A later sync succeeds and does not write them, unless they are written again.
- **The power is lost.** Of what was not synced, any part may be there.

| Group                                  | What it covers                                                                                                                                                                                                                                                                                                    |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| One transaction, 1759 cases            | B is cut at every byte, by a power loss and by a process that dies. Tails and successors that only look unfinished or valid: noise, zeros, another store, parent or transaction, a missing or damaged frame, a gap. Each wrong field also in a record that ends early, at every length from which it can be known |
| Loss after acknowledgement, 2132 cases | Every cut of either segment, each bit of the length of each kind of record, damage, a missing segment, another history, a frontier of another store, a frontier that alone went back, and a copy whose name may not be durable                                                                                    |
| Creating and reopening, 10 cases       | A stop after each step of a creation, a rewrite that was announced, a history in an unfinished store, and a store that was moved by hand                                                                                                                                                                          |
| Stops while writing, 179 cases         | One transaction, a group of two in one segment, a group across a rotation, and a rotation with a transaction published before and after it, stopped after every step by each of the three events                                                                                                                  |

After each recovery the model runs it again, removes the power, and also interrupts the recovery after each of its own steps by a death, a failed sync and every possible power loss, 35669 times in all. Where there is no store, it creates one and interrupts that too. The [table in the RFC](../wal-v2-rfc.md#every-step-and-every-failure) lists the steps. What the next recovery leaves is kept whole and judged like the result of an uninterrupted one. The 4080 cases are 4034 distinct stores: some steps leave the same store as the one before, and some differ only in what was acknowledged.

The expected decision is written down where a case is built, from which steps were done and which bytes survived. It never comes from the recovery under test. The acknowledged history is known to the test and never to the recovery.

## The controls

Each control names in advance which obligations Axio must report as not met, and with which reason. The first thirteen run a wrong recovery, on every case. They show that the cases can find that mistake.

| Wrong recovery                                            | Obligations not met                                            |
| --------------------------------------------------------- | -------------------------------------------------------------- |
| Refuses a transaction that stopped between two records    | classification, preservation, repeat, interruption             |
| Publishes a frontier over bytes it did not sync           | durability, interruption                                       |
| Syncs what it reads and does not write it again           | durability, interruption                                       |
| Writes it again in the same place                         | durability, interruption                                       |
| Trusts the name of an empty segment                       | durability, interruption                                       |
| Does not announce that it rewrites a segment              | interruption                                                   |
| Opens a store whose creation was not finished             | classification, preservation, repeat, durability, interruption |
| Does not sync the parent directory                        | durability, interruption                                       |
| Trusts a copy of the tail that it finds                   | durability, interruption                                       |
| Cuts a tail without a copy                                | preservation, durability, interruption                         |
| Ignores a record that says the frontier reached further   | classification, preservation, repeat, durability, interruption |
| Leaves no frontier if an earlier recovery was interrupted | interruption                                                   |
| Trusts the stored length and cuts, as v1 does             | classification, preservation, ack-floor, repeat, durability    |

The other twelve change the evidence of a correct run in one place. They test the adapter and Axio, not the recovery.

| Changed evidence                                           | Obligations not met       | Reason  |
| ---------------------------------------------------------- | ------------------------- | ------- |
| A case removed, or one repeated                            | inventory                 | failed  |
| A healthy log refused, or an unfinished tail opened        | classification            | failed  |
| A log opened without an acknowledged commit                | classification, ack-floor | failed  |
| The log cut, or the frontier lowered, during a refusal     | preservation              | failed  |
| A second attempt that opens what the first one refused     | repeat                    | failed  |
| The bytes of another case, or another acknowledged history | placement                 | failed  |
| One observation missing                                    | ack-floor                 | missing |
| Observations of another run                                | all eight                 | missing |

## What it does not show

- It encodes no byte of Echo's format and runs no Echo code. "As v1 does" means the same rule, not the same program.
- No file is written and nothing is synced. A power loss is a choice of which unsynced effects survived, and bytes that did not survive in front of surviving ones read as zeros. A real filesystem can do more than that. What a failed sync does is taken from published measurements of Linux filesystems, which say little about directories. [The RFC](../wal-v2-rfc.md#6-the-order-of-an-acknowledgement) cites them and says what is assumed.
- The adapter is trusted. Axio judges the adapter's eight claims and never sees a log, so an error in the adapter or in an expected decision would pass.
- Checkpoints, reclaimed segments, writer epochs, repairs that need authority, competing processes and their lease, a directory of its own for the segments, a second interruption of the same recovery, the content of a store that is being built and more than two transactions in a group are not modelled.
- Besides the rules in the controls, eighteen checks and steps of the recovery were removed by hand, one at a time, and the run failed each time. That is not repeated by `verify`.
