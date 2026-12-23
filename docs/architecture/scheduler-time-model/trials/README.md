<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Trials of the options

Three patches that were tried on the unchanged [Silent Scheduler Experiment](../../scheduler-and-causal-time.md#6-four-options-against-the-three-causes) and taken back. They are evidence for the comparison of the options. They are not implementations, and nothing builds them.

| Patch                                                      | What it tries                                                                                                                                                      | Result                                                 |
| ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------ |
| None                                                       | The code of today                                                                                                                                                  | [today.txt](today.txt)                                 |
| [a-basis-without-tick.patch](a-basis-without-tick.patch)   | Option (a): the evaluation basis names no tick, and the two checks of a basis expect none. The field stays, empty, so this shows the effect and not the new format | [a-basis-without-tick.txt](a-basis-without-tick.txt)   |
| [b-tick-counts-records.patch](b-tick-counts-records.patch) | Option (b): the tick advances only on a pass that recorded a commit or an attempt                                                                                  | [b-tick-counts-records.txt](b-tick-counts-records.txt) |
| [b-with-void-turns.patch](b-with-void-turns.patch)         | Option (b), and a turn whose Actions are all void passes to the other category in the same pass                                                                    | [b-with-void-turns.txt](b-with-void-turns.txt)         |

To repeat one, on the commit that added this page:

```sh
git apply docs/architecture/scheduler-time-model/trials/b-with-void-turns.patch
cargo test -p warp-core \
  --features native_rule_bootstrap,trusted_runtime,host_test \
  --test executable_operation_pipeline_tests silent_scheduler
git apply -R docs/architecture/scheduler-time-model/trials/b-with-void-turns.patch
```

Each result lists the outcome of every test, and then the obligations that each workload broke, as the experiment reports them. The second part is empty for the code of today, because the experiment then finds exactly what `KNOWN_VIOLATIONS` lists.

A trial has to fail tests: a repair leaves entries of that list behind, and it changes what a `known_defect_*` test pins. A `known_defect_*` test that still passes shows a defect that the patch does not repair. `traces` appears for every workload under (b), because the experiment reads the number of passes from the tick. An implementation would point it at the new counter.

Two wider runs were made, and their output is not kept. With (b) alone, all tests of `warp-core` with the features above and of `echo-file-aperture-runtime` were run: outside the experiment, only `reopen_restores_the_global_tick_of_durable_attempts` failed. With (b) and the void turns, the 55 tests of `warp-wasm` with the feature `engine` passed. No trial was run on the whole workspace.
