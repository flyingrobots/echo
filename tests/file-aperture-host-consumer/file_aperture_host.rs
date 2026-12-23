// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Binds the file-aperture contract to a trusted runtime, as a consumer.
//!
//! `echo-file-aperture` states a contract (a file site, a basis token, a
//! content proposal, a stale-basis refusal) and ships an in-memory reference
//! that nothing else in Echo calls. This package puts the same types in
//! front of a real runtime with `trusted_runtime` alone.
//!
//! The tests are in three modules, and the difference matters:
//!
//! - [`conformance`] pins behavior the contract intends, as the owner ruled
//!   in flyingrobots/echo#719 and flyingrobots/echo#447, and that Echo
//!   already has. A failure there is a regression.
//! - [`characterization`] pins where today's runtime, today's contract
//!   types or this binding disagree with that intended contract, which for
//!   authority is the ruling quoted on flyingrobots/echo#1752. Each test names the
//!   intended behavior it does not yet see. A failure there means the
//!   disagreement moved: the test is then rewritten as a conformance test
//!   or deleted, never patched to pass.
//! - [`granted_read`] pins the runtime's own read of a node under a grant,
//!   which a binding is to answer reads from. This binding does not yet.

mod characterization;
mod conformance;
mod granted_read;
mod support;
