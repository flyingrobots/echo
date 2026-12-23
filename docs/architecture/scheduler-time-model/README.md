<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# A second judge for the Silent Scheduler Experiment

This belongs to [Scheduler time and causal time](../scheduler-and-causal-time.md). Echo's test compares its own runs. `judge.py` takes the raw observations of the same runs, derives the obligations again in another language, and lets the evaluator of [flyingrobots/axio](https://github.com/flyingrobots/axio) decide whether they are met. It is offline, and no Echo code uses it.

Write the observations, then judge them:

```sh
ECHO_SILENT_SCHEDULER_OUT=/tmp/silent-scheduler.json cargo test -p warp-core \
  --features native_rule_bootstrap,trusted_runtime,host_test \
  --test executable_operation_pipeline_tests silent_passes_and_restarts
python3 -B docs/architecture/scheduler-time-model/judge.py \
  /tmp/silent-scheduler.json <directory of Axio's evaluator>
```

The second argument is a directory that holds Axio's `evaluator.py` and `jcs.py`, from `experiments/m0/candidates/python-baseline` at Axio commit `c475f48d36ab80a545b91564f78619c2ae5e1541`. They are not copied here. The branch of the WAL v2 RFC, [flyingrobots/echo#1799](https://github.com/flyingrobots/echo/pull/1799), brings them as `docs/architecture/wal-v2-model/vendor/axio`. Once it is merged, that directory is the argument.

## What it judges

Each workload is a campaign of 16 runs. All eight obligations are required.

| Obligation             | Met when                                                                                       |
| ---------------------- | ---------------------------------------------------------------------------------------------- |
| `inventory`            | every schedule ran once                                                                        |
| `admission-order`      | the same members are decided in the same passes                                                |
| `semantic-commitments` | the worldline commits and tick receipts are the same                                           |
| `state`                | the final state is the same                                                                    |
| `restart-decisions`    | a run and the same run with a restart decide alike                                             |
| `fairness`             | no category runs in two successive passes while both wait, unless the other had only void work |
| `traces`               | a host that did not restart still counts every pass it ran                                     |
| `simulation-time`      | the clock that the application keeps in its state is the same                                  |

`KNOWN` in `judge.py` lists what each workload breaks today. A repair empties it, together with `KNOWN_VIOLATIONS` in the test.

Thirteen controls begin with a campaign in which every run has the causal results of the first one, as a repaired Echo would report. It must be eligible, and so must one with a lawful second turn. Each of the others changes one thing in it and names in advance what Axio must report.

The patches that were tried for the design, and what they did to the workloads, are in [trials](trials/README.md).

## What it does not show

The adapter is trusted: Axio judges its eight claims and never sees a run. The evaluator's policy says nothing about whether these are the right obligations.
