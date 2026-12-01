// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The prices of `ambyte-tariff/2` for the bounded-read domain: the Ambyte
//! specification, Table 6b (`docs/SPEC_ambyte-core-semantics-v0.md`), and
//! the tariff decision, Table 2 (`docs/design/ambyte-tariff-2-decision.md`),
//! in flyingrobots/amblicit at f04228dfa8c2e2bd352e45bfb62376c62ae94d48.
//!
//! This file is the only copy of the prices in Echo. The bound `U`
//! (`echo-edict-semantic-bound`) and the per-run charge `C` (`warp-core`'s
//! bounded-read evaluator, which compiles this same file as a module) both
//! price from it, so the charge and the bound cannot disagree on a price.
//! It holds constants only, so it compiles unchanged in either crate.

/// The tariff these prices belong to (C005, "The tariff that `B` is counted
/// in"; C008).
pub const IDENTIFIER: &str = "ambyte-tariff/2";
/// Typed atom read: the lookup fee `a`, charged when the read fires.
pub const READ_LOOKUP: u64 = 5;
/// Typed atom read: the price `b` of each logical payload byte, delivered
/// (charge) or declared as the maximum `M` (bound).
pub const READ_PER_BYTE: u64 = 1;
/// `Cmp`: one comparison.
pub const CMP: u64 = 2;
/// `Require`: one guard.
pub const REQUIRE: u64 = 1;
