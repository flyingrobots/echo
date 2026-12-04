<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# ReplaceRange bound cross-check

`source/` holds the build inputs of Jim's ReplaceRange: the lawpack
definition, the application and the ten source modules. They come from Jedit
`5c0214a` (main after flyingrobots/jedit#474, which closed
flyingrobots/jedit#473) as the echo#1124 harness prepares them
(`rope-build.mjs` and `writePinnedRopeSources`) against Echo `0e86d844`.
`scripts/replace-range-bound-crosscheck.sh` builds them with the pinned
compiler and this checkout's provider package, at Echo's static bound
(62,448,675 steps, 140,027,481 bytes) and at one step or byte less
(flyingrobots/echo#1334, ruling on flyingrobots/echo#1326; refreshed by
flyingrobots/echo#1355). The script sets the budgets, rebuilds the lawpack and
re-pins each source import to the rebuilt lawpack and module digests before
every build.

The bound is under Echo's v1 effect ceilings: 2^29 = 536,870,912 steps and
256 MiB = 268,435,456 bytes. Jedit's own `rope-static-bound.mjs` reports
62,456,867 / 140,247,641 for its own committed inputs, which the harness
does not reuse as they are; this fixture pins Echo's figures for its own
prepared inputs.

The previous sources, from Jedit `cb32456`, had a bound of 62,392,116 /
139,937,630. Ambyte `4805882c` charges a branch arm's `null` block result and
needed 62,392,118 / 139,937,694 for them; Ambyte `1f46a521`
(flyingrobots/amblicit#455) passes all four cases on both source sets.

`source/src/Octets.edict` is generated. Its header names
`tests/octets-source.mjs`, which is in Jedit, not here: at Jedit `5c0214a` it is
`edict/replace-range/tests/octets-source.mjs`, and its exported
`octetsSource()` returns the file's text (Jedit's `rope-sources.spec.mjs`
checks it). To refresh the fixture, copy the sources from the new Jedit
revision as a whole rather than editing them here, then rerun the cross-check.
