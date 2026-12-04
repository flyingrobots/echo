<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# echo-edict-pure

Echo's pure Core language: parsing, typing, range proofs and metered evaluation of exactly pinned compiler packages. It does no I/O.

`warp-core` re-exports this crate as `edict_pure`. The provider lowerer links it so that one implementation of the typing judgment can both record and check typing certificates (ruling C020, flyingrobots/echo#1245). The effect-body typing judgment, `instruction_relation`, lives here too (flyingrobots/echo#1246); `warp-core` calls it before preparing an effect program for execution. `instruction_relation::certify` runs the same judgment with a recorder and returns the typing certificate (`certificate`, `echo.typing-certificate/v1`), and `check_certificate` is its reference check. The modules other than `content_address` are hidden and are not a stable interface.

`core_cost` is the `edict.core-cost` judgment of a module's source functions and effect intents, moved here from the provider verifier (flyingrobots/echo#1331). `core_cost::allocation_bound` returns an effect intent's static allocation bound in bytes from the inputs `instruction_relation::check` takes plus the graph-read declaration and the catalog's identity admission, so the verifier computes it with the same walk and runtime installation is to call it (flyingrobots/echo#1325), as `certified_bound` does for `U`. The provider lowerer keeps its own copy, held equal to it by a test. For Jim's effect-bound ReplaceRange the bound is 139,937,630 bytes; a branch arm's statement result costs nothing (ruling on flyingrobots/echo#1326).

`content_address` is the single implementation of identity law `1` (`ContentAddressV1`) over raw 32-byte ids. `warp-core::content_address_v1` wraps it in Echo's typed ids.
