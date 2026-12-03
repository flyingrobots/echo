<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Two typed reads: compiler request

The lowerer's inputs for the two-read program, copied byte for byte from
`fixtures/lowering/bounded-two-reads/` in flyingrobots/amblicit at
`34d56fcb` (the merge of #415, which declares the ceilings the two-read program needs), where
`cargo xtask lowering-capture-goldens --write` regenerates them from the
compiler. `01`, `02`, `03` and `05` equal `../node-atom-read/` byte for byte;
`profile.hex` is that directory's file. Nothing here is written by hand.
