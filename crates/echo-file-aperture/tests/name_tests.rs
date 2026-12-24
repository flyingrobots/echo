// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Names: labels, the starting names of an aperture, and what reading one
//! answers.

use echo_file_aperture::{
    CausalSiteId, FileAperture, FileApertureError, FileApertureIncarnation, FileBasisToken,
    FileBindingScope, FileCapabilityRef, FileContentProposal, FileGroupId, FileLabel,
    FileLabelError, FileName, FileNameBasisToken, FileNameGeneration, FileNameReadError,
    FileNameReading, FileNameTarget, FileNames, FileNamesError, FileObstructionReason,
    FileOperationId, FileSessionLimits, FileSiteBinding, FileSiteId, HostFileIdentity,
    HostFileSnapshot, InMemoryFileAperture,
};
use std::collections::BTreeSet;
use std::error::Error;
use std::num::NonZeroU64;

type TestResult = Result<(), Box<dyn Error>>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
const F: CausalSiteId = CausalSiteId::from_bytes([0xF1; 32]);
const G: CausalSiteId = CausalSiteId::from_bytes([0x61; 32]);

fn name(group: FileGroupId, label: &[u8]) -> Result<FileName, FileLabelError> {
    Ok(FileName {
        group,
        label: FileLabel::new(label)?,
    })
}

fn at_root(label: &[u8]) -> Result<FileName, FileLabelError> {
    name(FileGroupId::ROOT, label)
}

/// `foo` leads to F, and `docs` to a group in which `foo` leads to G.
fn starting_names() -> Result<(FileNames, FileGroupId), Box<dyn Error>> {
    let mut names = FileNames::new();
    names.add_file(at_root(b"foo")?, F)?;
    let docs = names.add_group(at_root(b"docs")?)?;
    names.add_file(name(docs, b"foo")?, G)?;
    Ok((names, docs))
}

fn with_names(names: FileNames) -> InMemoryFileAperture {
    InMemoryFileAperture::with_names(SCOPE, INCARNATION, FileSessionLimits::DEFAULT, names)
}

fn bind(
    aperture: &mut InMemoryFileAperture,
    host: &HostFileIdentity,
    causal_site: CausalSiteId,
) -> Result<FileSiteId, FileApertureError> {
    let host_site = host.site_id()?;
    aperture.declare_binding(FileSiteBinding {
        scope: SCOPE,
        host_site,
        causal_site,
    })?;
    Ok(host_site)
}

fn save(
    aperture: &mut InMemoryFileAperture,
    site_id: FileSiteId,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<Option<FileObstructionReason>, Box<dyn Error>> {
    let session = aperture.open_session()?;
    aperture.confirm_session(session)?;
    let receipt = aperture.propose_content(FileContentProposal::new(
        FileOperationId::new(session, NonZeroU64::MIN),
        CAPABILITY,
        site_id,
        basis,
        bytes,
    )?)?;
    Ok(receipt.decision.obstruction())
}

#[test]
fn a_label_has_one_to_1024_bytes_and_none_of_them_means_anything() {
    assert_eq!(FileLabel::new(b""), Err(FileLabelError::Empty));
    assert_eq!(FileLabel::MAX_LEN, 1024);
    let longest = vec![b'x'; 1024];
    let label = FileLabel::new(longest.clone());
    assert_eq!(label.as_ref().map(FileLabel::as_bytes), Ok(&longest[..]));
    assert_eq!(
        FileLabel::new(vec![b'x'; 1025]),
        Err(FileLabelError::TooLong { len: 1025 })
    );

    let odd: [&[u8]; 7] = [b".", b"..", b"/", b"a/b", b"\0", b"\xFF", b" "];
    for bytes in odd {
        let label = FileLabel::new(bytes);
        assert_eq!(label.as_ref().map(FileLabel::as_bytes), Ok(bytes));
    }
    assert_ne!(FileLabel::new(b"readme"), FileLabel::new(b"README"));
}

#[test]
fn a_name_reads_as_a_file_a_group_or_nothing_with_its_basis() -> TestResult {
    let (names, docs) = starting_names()?;
    let mut aperture = with_names(names);
    let longest = vec![b'x'; FileLabel::MAX_LEN];
    for (name, leads_to, generation) in [
        (at_root(b"foo")?, FileNameTarget::File(F), 1),
        (at_root(b"docs")?, FileNameTarget::Group(docs), 1),
        (name(docs, b"foo")?, FileNameTarget::File(G), 1),
        (at_root(b"bar")?, FileNameTarget::Nothing, 0),
        // Letter case is not folded.
        (at_root(b"FOO")?, FileNameTarget::Nothing, 0),
        (name(docs, b"docs")?, FileNameTarget::Nothing, 0),
        (at_root(&longest)?, FileNameTarget::Nothing, 0),
    ] {
        let generation = FileNameGeneration::from_u64(generation);
        let want = FileNameReading {
            leads_to,
            basis: FileNameBasisToken::derive(&name, generation, leads_to),
        };
        let read = FileAperture::read_name(&mut aperture, &name);
        assert_eq!(read, Ok(want), "{name:?}");
    }
    Ok(())
}

/// Only what a directory of the starting names leads to is a group.
#[test]
fn a_name_in_a_group_that_is_not_there_has_no_reading() -> TestResult {
    let aperture = with_names(starting_names()?.0);
    for not_a_group in [b"foo".as_slice(), b"bar"] {
        let group = FileGroupId::under(&at_root(not_a_group)?);
        assert_eq!(
            aperture.read_name(&name(group, b"x")?),
            Err(FileNameReadError::UnknownGroup)
        );
    }
    Ok(())
}

/// Nothing changes a name yet, so the tokens are derived and not read.
#[test]
fn every_generation_of_a_name_has_a_token_of_its_own() -> TestResult {
    let foo = at_root(b"foo")?;
    let mut tokens = BTreeSet::new();
    let mut count = 0;
    for target in [
        FileNameTarget::Nothing,
        FileNameTarget::File(F),
        FileNameTarget::File(G),
        FileNameTarget::Group(FileGroupId::under(&foo)),
        // One digest, as a file and as a group.
        FileNameTarget::File(CausalSiteId::from_bytes(
            *FileGroupId::under(&foo).as_bytes(),
        )),
        FileNameTarget::File(CausalSiteId::from_bytes([0; 32])),
    ] {
        for generation in [0, 1, 2, 3, u64::MAX] {
            let generation = FileNameGeneration::from_u64(generation);
            for name in [
                foo.clone(),
                at_root(b"foo2")?,
                name(FileGroupId::under(&foo), b"foo")?,
            ] {
                tokens.insert(FileNameBasisToken::derive(&name, generation, target));
                count += 1;
            }
        }
    }
    assert_eq!(tokens.len(), count);
    Ok(())
}

/// The basis tells the two apart, because a creation on the older vacancy has
/// to be stale, and nothing else in the answer does. The pattern names every
/// field, so a new one makes this test ask again.
#[test]
fn a_vacated_name_and_one_never_used_differ_in_their_basis_alone() -> TestResult {
    let foo = at_root(b"foo")?;
    let read_at = |generation| FileNameReading {
        leads_to: FileNameTarget::Nothing,
        basis: FileNameBasisToken::derive(&foo, generation, FileNameTarget::Nothing),
    };
    let never = read_at(FileNameGeneration::NEVER_WRITTEN);
    assert_eq!(with_names(FileNames::new()).read_name(&foo), Ok(never));

    let FileNameReading { leads_to, basis } = read_at(FileNameGeneration::from_u64(2));
    assert_eq!(leads_to, never.leads_to);
    assert_ne!(basis, never.basis);
    Ok(())
}

#[test]
fn the_starting_names_give_no_file_two_names_and_no_name_twice() -> TestResult {
    let (mut names, docs) = starting_names()?;
    let taken = Err(FileNamesError::NameTaken);
    let other = CausalSiteId::from_bytes([3; 32]);
    assert_eq!(names.add_file(at_root(b"foo")?, other), taken);
    assert_eq!(names.add_file(at_root(b"docs")?, other), taken);
    assert_eq!(
        names.add_group(at_root(b"foo")?),
        Err(FileNamesError::NameTaken)
    );
    assert_eq!(
        names.add_group(at_root(b"docs")?),
        Err(FileNamesError::NameTaken)
    );
    assert_eq!(
        names.add_file(name(docs, b"bar")?, F),
        Err(FileNamesError::FileHasAName { causal_site: F })
    );
    let nowhere = FileGroupId::under(&at_root(b"nowhere")?);
    assert_eq!(
        names.add_file(name(nowhere, b"x")?, other),
        Err(FileNamesError::UnknownGroup)
    );
    assert_eq!(
        names.add_group(name(nowhere, b"x")?),
        Err(FileNamesError::UnknownGroup)
    );

    // A refused addition left nothing behind.
    let aperture = with_names(names.clone());
    for vacant in [name(docs, b"bar")?, at_root(b"nowhere")?] {
        let read = aperture.read_name(&vacant).map(|read| read.leads_to);
        assert_eq!(read, Ok(FileNameTarget::Nothing));
    }
    assert_eq!(names.add_file(name(docs, b"bar")?, other), Ok(()));
    Ok(())
}

/// This is all a denial prints, so it has nowhere to put the name or what it
/// leads to.
#[test]
fn a_denied_name_read_prints_nothing_of_what_was_asked_for() {
    let denied = FileNameReadError::Denied;
    assert_eq!(format!("{denied:?}"), "Denied");
    assert_eq!(denied.to_string(), "the request was denied");
    let printed = [
        denied,
        FileNameReadError::WithoutNames,
        FileNameReadError::UnknownGroup,
        FileNameReadError::StorageFailed {
            detail: "the log is gone".to_owned(),
        },
    ]
    .map(|error| error.to_string());
    assert_eq!(BTreeSet::from(printed).len(), 4);
}

/// The bytes of one token are not a token of the other kind either.
#[test]
fn the_token_of_a_name_is_no_basis_for_the_content_of_its_file() -> TestResult {
    let mut aperture = with_names(starting_names()?.0);
    let host = HostFileIdentity::new(b"/foo", None)?;
    let site_id = bind(&mut aperture, &host, F)?;
    aperture.observe(HostFileSnapshot::new(host, b"one")?)?;
    let before = aperture.projection(site_id)?;
    let of_the_name = aperture.read_name(&at_root(b"foo")?)?.basis;

    let basis = FileBasisToken::from_bytes(*of_the_name.as_bytes());
    let refused = save(&mut aperture, site_id, basis, b"two")?;
    assert_eq!(refused, Some(FileObstructionReason::UnknownBasis));
    assert_eq!(aperture.projection(site_id)?, before);
    Ok(())
}

/// Reading names issues nothing that a save has to wait for or gives way to.
#[test]
fn a_save_of_a_named_file_does_not_change_the_basis_of_its_name() -> TestResult {
    let foo = at_root(b"foo")?;
    let mut aperture = with_names(starting_names()?.0);
    let host = HostFileIdentity::new(b"/foo", None)?;
    let site_id = bind(&mut aperture, &host, F)?;
    aperture.observe(HostFileSnapshot::new(host, b"one")?)?;
    let content = aperture.projection(site_id)?.basis;
    let named = aperture.read_name(&foo)?;

    assert_eq!(save(&mut aperture, site_id, content, b"two")?, None);
    assert_eq!(aperture.read_name(&foo)?, named);
    Ok(())
}

#[test]
fn a_file_without_a_name_is_read_and_saved_as_before_and_gets_none() -> TestResult {
    let mut aperture =
        InMemoryFileAperture::with_session_limits(SCOPE, INCARNATION, FileSessionLimits::DEFAULT);
    let host = HostFileIdentity::new(b"foo", None)?;
    let site_id = bind(&mut aperture, &host, F)?;
    aperture.observe(HostFileSnapshot::new(host, b"one")?)?;
    let before = aperture.projection(site_id)?;

    // The label is what the host calls the file.
    let foo = at_root(b"foo")?;
    let without_names = Err(FileNameReadError::WithoutNames);
    assert_eq!(aperture.read_name(&foo), without_names);
    assert_eq!(aperture.projection(site_id)?, before);

    assert_eq!(save(&mut aperture, site_id, before.basis, b"two")?, None);
    assert_eq!(aperture.projection(site_id)?.bytes, b"two");
    assert_eq!(aperture.read_name(&foo), without_names);
    Ok(())
}

/// In an aperture with names every file has one from the start. A host file
/// that no name leads to would be a file nobody can find by name, and
/// observing it does not make up a name for it.
#[test]
fn an_aperture_with_names_takes_in_no_file_without_one() -> TestResult {
    let mut aperture = with_names(starting_names()?.0);
    let unnamed = CausalSiteId::from_bytes([3; 32]);
    let host = HostFileIdentity::new(b"bar", None)?;
    let site_id = bind(&mut aperture, &host, unnamed)?;
    assert_eq!(
        aperture.observe(HostFileSnapshot::new(host, b"one")?),
        Err(FileApertureError::FileWithoutName {
            causal_site: unnamed
        })
    );
    assert!(aperture.projection(site_id).is_err());
    assert_eq!(
        aperture.read_name(&at_root(b"bar")?)?.leads_to,
        FileNameTarget::Nothing
    );
    Ok(())
}
