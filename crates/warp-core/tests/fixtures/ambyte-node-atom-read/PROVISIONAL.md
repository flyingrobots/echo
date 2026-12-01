<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Provisional native package (branch `wip/bounded-read-format` only)

`provisional-native-package.hex` (10,572 bytes, SHA-256
`a38f1b6694a577d71ce7ff89903a8a014fd8670ab2367bc1f75b93a4d72c0e84`) is the
output of Echo's native lowerer (`lower` in `echo-edict-provider-lowerer`) on
the captured `node-atom-read` request whose target IR is the compiler `E`
(`75f78f51`) golden. It is not component-built, has no manifest, and must
not be merged. The retained `executable-operation-package.hex` (ten fields)
is STALE on this branch: the decoder refuses it, as ruling C010 rule 4
requires. Its replacement comes from the public compiler witness with `E`
and the promoted components.
