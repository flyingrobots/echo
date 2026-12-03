<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Two typed reads: compiler request

The lowerer's inputs for the two-read program, copied byte for byte from
`fixtures/lowering/bounded-two-reads/` in flyingrobots/amblicit at
`34d56fcb` (the merge of #415, which declares the ceilings the two-read program needs), where
`cargo xtask lowering-capture-goldens --write` regenerates them from the
compiler. Only `02` equals `../node-atom-read/` byte for byte: `01`, `03` and `05`
differ from it, because the lawpack declares larger ceilings (2,097,152 read
bytes, 18,884,412 allocation bytes) and so has another digest. `profile.hex`
is that directory's file. Nothing here is written by hand.
