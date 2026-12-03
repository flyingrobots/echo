// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The aperture check of ruling C009 ("Admission", step 4) at its own
//! boundary: an admitted grant, the writer head's worldline and a declared
//! aperture. Public admission cannot reach it while `NoProvedBound` precedes
//! it (C007); flyingrobots/echo#1081 owes the public forms.

use crate::WorldlineId;
use proptest::prelude::*;

use super::{
    authorize_read_aperture_v1, read_aperture_digest_v1, EchoBoundedReadAuthorizationV1 as Auth,
    EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1, EchoOperationInvocationAdmissionErrorKind,
    EchoOperationReadApertureV1,
};
use crate::{NodeId, NodeKey, WarpId};

fn key(warp: u8, node: u8) -> NodeKey {
    NodeKey {
        warp_id: WarpId([warp; 32]),
        local_id: NodeId([node; 32]),
    }
}

fn worldline(byte: u8) -> WorldlineId {
    WorldlineId::from_bytes([byte; 32])
}

/// `N`, the key the invocation addresses, and `N'`, another key (C009,
/// "Worked example").
fn n() -> NodeKey {
    key(1, 1)
}

fn n_prime() -> NodeKey {
    key(1, 2)
}

fn grant(read_atoms: bool, authorizations: Vec<Auth>) -> EchoBoundedReadGrantV1 {
    let capabilities = if read_atoms {
        vec![EchoBoundedReadCapabilityV1::ReadAtoms]
    } else {
        Vec::new()
    };
    EchoBoundedReadGrantV1::new(capabilities, authorizations).expect("a lawful grant")
}

fn nodes(worldline_byte: u8, keys: Vec<NodeKey>) -> Auth {
    Auth::Nodes {
        worldline_id: worldline(worldline_byte),
        nodes: keys,
    }
}

fn aperture(keys: Vec<NodeKey>) -> EchoOperationReadApertureV1 {
    EchoOperationReadApertureV1::new(keys).expect("a canonical aperture")
}

fn unauthorized(
    aperture: &EchoOperationReadApertureV1,
) -> EchoOperationInvocationAdmissionErrorKind {
    EchoOperationInvocationAdmissionErrorKind::ReadApertureUnauthorized {
        aperture_digest: read_aperture_digest_v1(aperture),
    }
}

/// C009 Table 61, grant C: `[N']` on `W` does not authorize `[N]`.
#[test]
fn unauthorized_aperture_is_refused_before_selection() {
    let declared = aperture(vec![n()]);
    assert_eq!(
        authorize_read_aperture_v1(
            &grant(true, vec![nodes(7, vec![n_prime()])]),
            &worldline(7),
            &declared
        ),
        Err(unauthorized(&declared))
    );
}

/// C006 (`OAP:1333`): the declared set is refused whole, never intersected
/// down to the authorized part.
#[test]
fn partly_authorized_aperture_is_refused_not_intersected() {
    let declared = aperture(vec![n(), n_prime()]);
    assert_eq!(
        authorize_read_aperture_v1(
            &grant(true, vec![nodes(7, vec![n()])]),
            &worldline(7),
            &declared
        ),
        Err(unauthorized(&declared))
    );
}

/// C009 Table 61, grant C′: `capabilities` = `[]` changes nothing here.
#[test]
fn aperture_refusal_without_read_capability_is_refused() {
    let declared = aperture(vec![n()]);
    assert_eq!(
        authorize_read_aperture_v1(
            &grant(false, vec![nodes(7, vec![n_prime()])]),
            &worldline(7),
            &declared
        ),
        Err(unauthorized(&declared))
    );
}

/// C009 Table 61, grants A and B: an authorized aperture passes whether or
/// not the grant holds `ReadAtoms` (C006: admission does not check it).
#[test]
fn authorized_aperture_passes_with_or_without_read_capability() {
    let declared = aperture(vec![n()]);
    for read_atoms in [true, false] {
        assert_eq!(
            authorize_read_aperture_v1(
                &grant(read_atoms, vec![nodes(7, vec![n()])]),
                &worldline(7),
                &declared
            ),
            Ok(())
        );
    }
}

/// C009 Table 61, grant A′: a whole-worldline entry authorizes any aperture
/// on `W`; a worldline with no entry is refused.
#[test]
fn whole_worldline_authorizes_any_aperture_on_its_worldline_only() {
    let whole = grant(
        true,
        vec![Auth::WholeWorldline {
            worldline_id: worldline(7),
        }],
    );
    let declared = aperture(vec![key(0, 0), n(), n_prime(), key(9, 9)]);
    assert_eq!(
        authorize_read_aperture_v1(&whole, &worldline(7), &declared),
        Ok(())
    );
    assert_eq!(
        authorize_read_aperture_v1(&whole, &worldline(8), &declared),
        Err(unauthorized(&declared))
    );
}

/// C009 boundary vector 2, first half: the same aperture on `W` and on `W'`
/// with an entry only for `W`.
#[test]
fn same_aperture_is_accepted_on_its_worldline_and_refused_on_another() {
    let only_w = grant(true, vec![nodes(7, vec![n(), n_prime()])]);
    let declared = aperture(vec![n_prime()]);
    assert_eq!(
        authorize_read_aperture_v1(&only_w, &worldline(7), &declared),
        Ok(())
    );
    assert_eq!(
        authorize_read_aperture_v1(&only_w, &worldline(8), &declared),
        Err(unauthorized(&declared))
    );
}

/// C009 boundary vector 2, second half: an empty aperture needs an entry for
/// the worldline; an explicit empty `nodes` is one.
#[test]
fn empty_aperture_needs_an_entry_for_its_worldline() {
    let empty_on_w = grant(true, vec![nodes(7, Vec::new())]);
    let declared = aperture(Vec::new());
    assert_eq!(
        authorize_read_aperture_v1(&empty_on_w, &worldline(7), &declared),
        Ok(())
    );
    assert_eq!(
        authorize_read_aperture_v1(&empty_on_w, &worldline(8), &declared),
        Err(unauthorized(&declared))
    );
}

/// The entry is chosen by worldline, not by position: a grant with entries
/// for two worldlines authorizes each aperture against its own entry.
#[test]
fn each_worldline_is_checked_against_its_own_entry() {
    let two = grant(true, vec![nodes(7, vec![n()]), nodes(8, vec![n_prime()])]);
    let on_seven = aperture(vec![n()]);
    let on_eight = aperture(vec![n_prime()]);
    assert_eq!(
        authorize_read_aperture_v1(&two, &worldline(7), &on_seven),
        Ok(())
    );
    assert_eq!(
        authorize_read_aperture_v1(&two, &worldline(8), &on_eight),
        Ok(())
    );
    assert_eq!(
        authorize_read_aperture_v1(&two, &worldline(8), &on_seven),
        Err(unauthorized(&on_seven))
    );
}

/// The evidence is the declared aperture's digest: two different refused
/// apertures carry different digests, and the digest does not depend on
/// the grant.
#[test]
fn refusal_evidence_is_the_declared_aperture_digest() {
    let first = aperture(vec![n()]);
    let second = aperture(vec![n_prime()]);
    assert_ne!(
        read_aperture_digest_v1(&first),
        read_aperture_digest_v1(&second)
    );
    let empty_grant = grant(true, Vec::new());
    let other_grant = grant(false, vec![nodes(9, vec![key(9, 9)])]);
    assert_eq!(
        authorize_read_aperture_v1(&empty_grant, &worldline(7), &first),
        authorize_read_aperture_v1(&other_grant, &worldline(7), &first)
    );
}

fn subset(universe: &[NodeKey], mask: u16) -> Vec<NodeKey> {
    universe
        .iter()
        .enumerate()
        .filter(|(index, _)| mask & (1 << index) != 0)
        .map(|(_, key)| *key)
        .collect()
}

proptest! {
    /// Over random subsets of twelve keys: accepted exactly when the declared
    /// set is a subset of the authorized set, never by intersection.
    #[test]
    fn accepted_exactly_when_declared_is_a_subset(authorized in 0_u16..4096, declared in 0_u16..4096) {
        let universe: Vec<NodeKey> = (0..12_u8).map(|index| key(index / 4, index)).collect();
        let entry = grant(true, vec![nodes(7, subset(&universe, authorized))]);
        let declared_aperture = aperture(subset(&universe, declared));
        let expected = if declared & !authorized == 0 {
            Ok(())
        } else {
            Err(unauthorized(&declared_aperture))
        };
        prop_assert_eq!(
            authorize_read_aperture_v1(&entry, &worldline(7), &declared_aperture),
            expected
        );
    }
}
