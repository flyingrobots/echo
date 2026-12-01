<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Bounded-read target IR with `semanticBound`

`echo-bounded-read.target-ir.hex` is the hexadecimal form of the compiler's
target IR golden `fixtures/target-ir/canonical/echo-bounded-read.target-ir.cbor`
(2,301 bytes, raw SHA-256
`7d4508fb13814e664db0e9f57d79eba98786bb9a1c449a486102954e50e80436`; the
compiler's `.sha256` file records its artifact identity
`sha256:79a173689dbfd4594e2c6fe003d28e3429f8c3a3da6ca205bb286ee8daca3ee3`) at
flyingrobots/amblicit `75f78f51e96df1db1af90fcb28c907e1462ea78d` (the merge commit `E` of flyingrobots/amblicit#387 on `design/ambyte-language`; the bytes equal those of the candidate `fffb6f30`), the head of
flyingrobots/amblicit#387 (a candidate, not a merged commit).

It equals the lowerer's captured `node-atom-read` target IR (2,252 bytes) with
the 49-byte `semanticBound` entry of ruling C008 inserted and the intent map
header changed from `a8` to `a9`; no other byte differs.

The bytes are byte-identical at `E`.
