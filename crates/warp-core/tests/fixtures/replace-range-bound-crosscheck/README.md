<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# ReplaceRange bound cross-check

`source/` holds the build inputs of Jim's ReplaceRange: the lawpack
definition, the application and the ten source modules. They come from Jedit
`cb32456` as the echo#1124 harness prepares them (`rope-build.mjs` and
`writePinnedRopeSources`). `scripts/replace-range-bound-crosscheck.sh` builds
them with the pinned compiler and this checkout's provider package, at Echo's
static bound (62,392,116 steps, 139,937,630 bytes) and at one step or byte
less (flyingrobots/echo#1334, ruling on flyingrobots/echo#1326). The script
sets the budgets, rebuilds the lawpack and re-pins each source import to the
rebuilt lawpack and module digests before every build.

Ambyte `4805882c` charges a branch arm's `null` block result and needs
62,392,118 / 139,937,694, so it fails the first check. Ambyte `1f46a521`
(flyingrobots/amblicit#455) passes all four.

`source/src/Octets.edict` is generated. Its header names
`tests/octets-source.mjs`, which is in Jedit, not here: at Jedit `cb32456` it is
`edict/replace-range/tests/octets-source.mjs`, and its exported
`octetsSource()` returns the file's text (Jedit's `rope-sources.spec.mjs`
checks it). To refresh the fixture, copy the sources from the new Jedit
revision as a whole rather than editing them here, then rerun the cross-check.
