<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Retained bounded-read package with one input constraint

`executable-operation-package.hex` holds the 11,117 package bytes that the
pinned Ambyte compiler `E` (`fe87531df8dfc21d6301cb364401cc6189ea8c31`)
produces for `ReplaceRange.edict`, through the provider package in
`schemas/edict-provider/package/v1`. Its SHA-256 is
`1352c3378581ea5720c000321456c1ba0068058b04e353bdb3d1f145f75cee3d`.

`ReplaceRange.edict` is the retained `node-atom-read` source
(`crates/echo-edict-provider-lowerer/tests/fixtures/node-atom-read/source`)
with one added clause, `where len(input.expected) > 0`. The lawpack digest in
its import is the placeholder of the retained source; the build substitutes
the digest of the lawpack it builds first, as
`xtask/examples/graph_read_publication.rs` (`control_build`) does. The same
procedure reproduces the retained `ambyte-node-atom-read` package byte for
byte.

The witness of ruling C016 N10 rule 4 step 5 reads this package at the
shared input check's own boundary (`echo_operation::bounded_read_input_tests`).
