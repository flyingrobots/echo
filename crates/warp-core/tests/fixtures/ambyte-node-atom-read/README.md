<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Retained Ambyte bounded-read package

This directory pins the single node-atom-read package by full identity, for
gate G0 of the [one-admission-path design](../../../../../docs/architecture/one-admission-path.md).
Acceptance tests that depend on the package read it from here.

| File                                  | Contents                                                                                                                                   |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `executable-operation-package.hex`    | The 10,572 eleven-field package bytes as hexadecimal, a byte-for-byte copy of `../edict-node-read/single-executable-operation-package.hex` |
| `executable-operation-package.sha256` | The SHA-256 of the package bytes                                                                                                           |
| `MANIFEST.json`                       | Full compiler, Echo and oracle commits, the translator, the package digest, the event inventory and the raw outputs of the standalone runs |

The test `ambyte_node_atom_read_fixture` recomputes the SHA-256 and the
`echo.operation-package/v1` digest of the bytes, and the SHA-256 of the hex
file, and compares them with the manifest. It refuses a manifest in which a
commit is not 40 hexadecimal characters, a digest is not 64, the schema is not
`echo.ambyte-node-atom-read-manifest/v1`, or any field is missing, null, empty
or of the wrong type. A sweep test replaces the value at every path in the
manifest with null and with a value of another type, removes every object
field, and checks that each mutation is refused. It does not try empty values,
which separate tests cover for the required sections, and it does not remove
array rows, because the number of recorded rows is evidence, not schema. Every evidence number must be the `value`
of an object labelled actual counter, actual dependency, declared ceiling,
or compiler bound. The only bare numbers allowed are structural, at the paths
the test lists: the package byte length, site identifiers, and the inputs of
the standalone runs (host limits and payload lengths). The compiler bound is
recorded with its value, 1,048,584 in `ambyte-tariff/2`, which the test checks
against the package's own `semantic_bound`; the manifest records no
`U_reference` (flyingrobots/echo#1052).

The package is the eleven-field package of rulings C008 and C015. Echo's
lowerer source lowered the captured `node-atom-read` request with the target IR
of the compiler commit `E`
(`fe87531df8dfc21d6301cb364401cc6189ea8c31`, flyingrobots/amblicit#401); the
same lowering reproduces the retained `pair` package byte for byte. The public
compiler witness (`xtask/examples/graph_read_publication.rs`, the generation
path) compiles the source with `E` through the current provider and compares
the package with this file.

With feature `trusted_runtime`, the same test reruns the standalone read
evaluator over every success and failure row under the recorded host limits.
It compares each actual counter, and for a failure the least step and
allocation ceilings that still reach the authored failure. CI runs it in the
compiler-produced pure evaluation step. The oracle's translated-plan outputs
are recorded from the oracle repository and are not reproduced here.

The oracle charges use the oracle's labelled test coefficients, `a = 7` and
`b = 3`. They are not a tariff. The Echo counters
come from the standalone read evaluator, not from an admitted tick.
