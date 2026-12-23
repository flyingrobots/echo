// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What the answers to a read say, and which of them the reference gives. A
//! denied proposal says as little.

use echo_file_aperture::{
    CausalSiteId, FileAperture, FileApertureError, FileApertureIncarnation, FileBindingFailure,
    FileBindingScope, FileDiscoveryError, FileProposalError, FileReadError, FileSiteBinding,
    FileSiteId, HostFileIdentity, HostFileSnapshot, InMemoryFileAperture,
};
use std::collections::BTreeSet;
use std::fmt::{Debug, Display};

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);

fn printed(answer: &(impl Debug + Display)) -> [String; 3] {
    [
        format!("{answer:?}"),
        format!("{answer:#?}"),
        format!("{answer}"),
    ]
}

/// A denial has nowhere to put a site, a reason or whether a file is there.
/// This is all it prints, for a read, for a discovery and for a proposal.
#[test]
fn a_denial_prints_nothing_of_what_was_asked_for() {
    let want = ["Denied", "Denied", "the request was denied"];
    assert_eq!(printed(&FileDiscoveryError::Denied), want);
    assert_eq!(printed(&FileReadError::Denied), want);
    assert_eq!(printed(&FileProposalError::Denied), want);
}

/// A log line is enough to tell a denial, an absence, a storage failure and
/// an unresolved site apart.
#[test]
fn no_two_answers_print_the_same() {
    let detail = || "the log is gone".to_owned();
    let missing = FileBindingFailure::Missing;
    let discoveries = [
        FileDiscoveryError::Denied,
        FileDiscoveryError::Absent,
        FileDiscoveryError::Unresolved(missing),
        FileDiscoveryError::StorageFailed { detail: detail() },
    ];
    let reads = [
        FileReadError::Denied,
        FileReadError::ContentDenied,
        FileReadError::Absent,
        FileReadError::Unresolved(missing),
        FileReadError::StorageFailed { detail: detail() },
    ];
    let shown = discoveries.iter().map(ToString::to_string);
    assert_eq!(shown.collect::<BTreeSet<_>>().len(), discoveries.len());
    let shown = reads.iter().map(ToString::to_string);
    assert_eq!(shown.collect::<BTreeSet<_>>().len(), reads.len());
}

/// The reference enforces no policy and has no storage. Whatever keeps a
/// site from resolving, it answers that the site is unresolved, and why.
#[test]
fn the_reference_answers_every_failed_read_as_unresolved() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::new(SCOPE, INCARNATION);
    let mut bind = |host: &[u8], causal: u8| -> Result<FileSiteId, FileApertureError> {
        let host_site = HostFileIdentity::new(host, None)?.site_id()?;
        aperture.declare_binding(FileSiteBinding {
            scope: SCOPE,
            host_site,
            causal_site: CausalSiteId::from_bytes([causal; 32]),
        })?;
        Ok(host_site)
    };
    let invalid = bind(b"/holds-nothing", 1)?;
    let ambiguous = bind(b"/bound-twice", 2)?;
    bind(b"/bound-twice", 3)?;
    let missing = HostFileIdentity::new(b"/unbound", None)?.site_id()?;

    for (site_id, failure) in [
        (missing, FileBindingFailure::Missing),
        (ambiguous, FileBindingFailure::Ambiguous),
        (invalid, FileBindingFailure::Invalid),
    ] {
        assert_eq!(
            FileAperture::resolve(&aperture, site_id),
            Err(FileDiscoveryError::Unresolved(failure))
        );
        assert_eq!(
            FileAperture::projection(&mut aperture, site_id),
            Err(FileReadError::Unresolved(failure))
        );
    }

    let held = HostFileIdentity::new(b"/holds-nothing", None)?;
    aperture.observe(HostFileSnapshot::new(held, b"now it does")?)?;
    let read = FileAperture::projection(&mut aperture, invalid);
    assert_eq!(read.map(|read| read.bytes), Ok(b"now it does".to_vec()));
    Ok(())
}
