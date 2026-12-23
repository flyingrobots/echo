// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The runtime's read of one node under a grant, as a downstream host.
//!
//! This is the part of the contract's "Authority to read" that Echo decides:
//! `TrustedRuntimeHost::read_atom_under_grant`, `discover_node_under_grant` and
//! the question `admits_authority_grant`, used with `trusted_runtime` alone. The binding's
//! own `projection` does not use them and still names no authority.

use warp_core::{
    EchoBoundedReadCapabilityV1, EchoOperationObstructionKindV1, GrantedAtomReadError,
    GrantedDiscoveryError, GrantedNodePresence, Hash, MAX_GRANTED_ATOM_READ_BYTES,
};

use crate::support::{
    mount, site, wal_dir, Retained, RuntimeFileAperture, MAIN, NOTES, README, README_AT_GENESIS,
};

const READ: &[EchoBoundedReadCapabilityV1] = &[EchoBoundedReadCapabilityV1::ReadAtoms];

/// A path the mount holds no file for.
const NO_FILE: &str = "/no-such-file";

/// A mount whose grant covers `README`, `NOTES` and a node that does not
/// exist, and not `MAIN`.
fn granted_mount() -> (RuntimeFileAperture, Hash) {
    let mut aperture = mount();
    let grant = aperture.install_read_grant(READ, &[README, NOTES, NO_FILE]);
    (aperture, grant)
}

/// All a caller can observe of a read that must be denied.
fn denial(aperture: &RuntimeFileAperture, grant: &Hash, path: &str) -> String {
    let error = aperture
        .read_under(grant, path)
        .expect_err("the read is denied");
    assert!(matches!(error, GrantedAtomReadError::Denied), "{error:?}");
    format!("{error:?}: {error}")
}

/// A read returns the bytes, and the runtime accepts a compare-and-set on its
/// basis, also after another site was written. The next read finds what that
/// wrote, at the commit that wrote it, and the older basis is stale.
#[test]
fn a_compare_and_set_is_accepted_on_the_basis_of_a_read_under_the_grant() {
    let (mut aperture, grant) = granted_mount();
    let read = aperture.read_under(&grant, README).expect("a read");
    assert_eq!(&read.atom.bytes[..], README_AT_GENESIS);
    assert_eq!(read.authority_grant_identity, grant);

    let notes = aperture.read_under(&grant, NOTES).expect("a read");
    let elsewhere = aperture.replace_on(&notes, NOTES, b"other notes\n");
    assert!(matches!(elsewhere, Retained::Committed(_)), "{elsewhere:?}");

    let Retained::Committed(commit) = aperture.replace_on(&read, README, b"# WARP DRIVE\n") else {
        panic!("the basis of the read is accepted");
    };
    let next = aperture.read_under(&grant, README).expect("a read");
    assert_eq!(&next.atom.bytes[..], b"# WARP DRIVE\n");
    assert_eq!(next.evaluation_basis.commit_id(), commit.commit_id);
    assert_eq!(next.evaluation_basis.state_root(), commit.state_root_after);

    assert_eq!(
        aperture.replace_on(&read, README, b"late\n"),
        Retained::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
}

/// Under one policy: another grant, a node the grant does not list, and one
/// that does not exist, listed or not. Then a grant that lists everything and
/// lacks `ReadAtoms`.
#[test]
fn reads_without_authority_and_reads_of_nothing_get_equal_answers() {
    let (mut aperture, grant) = granted_mount();
    let not_listed = denial(&aperture, &grant, MAIN);
    assert_eq!(not_listed, denial(&aperture, &grant, NO_FILE));
    assert_eq!(not_listed, denial(&aperture, &grant, "/not-listed-either"));
    let paths = [README, MAIN, NO_FILE];
    for path in paths {
        assert_eq!(not_listed, denial(&aperture, &[9; 32], path), "{path}");
    }

    let powerless = aperture.install_read_grant(&[], &paths);
    for path in paths {
        assert_eq!(not_listed, denial(&aperture, &powerless, path), "{path}");
        // The grant that was replaced covers nothing any more.
        assert_eq!(not_listed, denial(&aperture, &grant, path), "{path}");
    }
}

#[test]
fn the_host_says_which_grant_its_policy_admits() {
    let (mut aperture, grant) = granted_mount();
    assert!(aperture.admits(&grant));
    assert!(!aperture.admits(&[9; 32]));
    let powerless = aperture.install_read_grant(&[], &[README]);
    assert!(aperture.admits(&powerless), "admitting is not covering");
    assert!(!aperture.admits(&grant));
}

#[test]
fn content_up_to_the_limit_is_read_and_longer_content_is_refused() {
    let large = vec![b'x'; 300 * 1024];
    let full = vec![b'y'; MAX_GRANTED_ATOM_READ_BYTES];
    let over = vec![b'z'; MAX_GRANTED_ATOM_READ_BYTES + 1];
    let files: [(&str, &[u8]); 3] = [("/large", &large), ("/full", &full), ("/over", &over)];
    let mut aperture = RuntimeFileAperture::open(&files, None);
    let grant = aperture.install_read_grant(READ, &["/large", "/full", "/over"]);

    for (path, bytes) in &files[..2] {
        let read = aperture.read_under(&grant, path).expect("a read");
        assert!(read.atom.bytes[..] == **bytes, "{path}");
    }
    assert_eq!(MAX_GRANTED_ATOM_READ_BYTES, 1024 * 1024);
    let error = aperture.read_under(&grant, "/over").expect_err("too long");
    assert!(
        matches!(
            error,
            GrantedAtomReadError::TooLarge {
                limit: MAX_GRANTED_ATOM_READ_BYTES
            }
        ),
        "{error:?}"
    );
}

/// With history behind it and a submission waiting, no answer changes the
/// runtime, its history or its log, and none settles the submission.
#[test]
fn a_read_runs_no_tick_writes_nothing_and_moves_nothing() {
    let (mut aperture, grant) = granted_mount();
    let first = aperture.read_under(&grant, README).expect("a read");
    aperture.replace_on(&first, README, b"second\n");
    let second = aperture.read_under(&grant, README).expect("a read");
    let waiting = aperture.submit_on(&second, README, b"third\n");

    let before = aperture.everything_held();
    let read = aperture.read_under(&grant, README).expect("a read");
    assert_eq!(
        read, second,
        "a submission without its Tick changes no read"
    );
    denial(&aperture, &grant, MAIN);
    denial(&aperture, &grant, NO_FILE);
    denial(&aperture, &[9; 32], README);
    assert!(aperture.everything_held() == before, "a read left a trace");

    aperture.tick();
    assert!(matches!(aperture.outcome(&waiting), Retained::Committed(_)));
    assert!(aperture.everything_held() != before, "a Tick leaves one");
}

/// The two authorities at one mount: what is there is told without its
/// content, and what is not there without the authority to read it. Every
/// other path gets one denial. No answer leaves a trace.
#[test]
fn a_grant_to_discover_tells_what_is_there_and_leaves_no_trace() {
    let mut aperture = mount();
    let discover = [EchoBoundedReadCapabilityV1::Discover];
    let grant = aperture.install_read_grant(&discover, &[README, NO_FILE]);
    let before = aperture.everything_held();

    let present = aperture.discover_under(&grant, README).expect("an answer");
    assert!(matches!(
        present.presence,
        GrantedNodePresence::Present { .. }
    ));
    let absent = aperture.discover_under(&grant, NO_FILE).expect("an answer");
    assert!(matches!(
        absent.presence,
        GrantedNodePresence::Absent { .. }
    ));
    let content = denial(&aperture, &grant, README);
    assert_eq!(content, denial(&aperture, &grant, NO_FILE));

    let withheld = [MAIN, "/not-listed-either"].map(|path| {
        let error = aperture.discover_under(&grant, path).expect_err("a denial");
        assert!(matches!(error, GrantedDiscoveryError::Denied), "{error:?}");
        format!("{error:?}: {error}")
    });
    assert_eq!(withheld[0], withheld[1]);
    assert!(aperture.everything_held() == before, "a read left a trace");
}

/// A grant is host policy and not in the log, so the next host installs it
/// again. It then reads what the log holds, on a basis it accepts.
#[test]
fn a_fresh_host_on_the_same_log_reads_what_was_saved_under_the_grant() {
    let dir = wal_dir("granted-read");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let mut first = RuntimeFileAperture::open(&files, Some(&dir));
    let grant = first.install_read_grant(READ, &[README]);
    let read = first.read_under(&grant, README).expect("a read");
    first.replace_on(&read, README, b"saved\n");
    let saved = first.read_under(&grant, README).expect("a read");
    drop(first);

    let mut next = RuntimeFileAperture::open(&files, Some(&dir));
    denial(&next, &grant, README);
    assert_eq!(next.install_read_grant(READ, &[README]), grant);
    assert_eq!(next.read_under(&grant, README).expect("a read"), saved);
    let kept = next.replace_on(&saved, README, b"again\n");
    assert!(matches!(kept, Retained::Committed(_)), "{kept:?}");
    assert_eq!(next.bytes(site(README)), b"again\n");
}
