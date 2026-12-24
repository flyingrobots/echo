// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The contract's shared cases on the runtime binding.

use std::error::Error;

use echo_file_aperture::conformance::{failures, skipped, CaseFile, CaseGrant, Subject};
use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileBindingScope, FileCapabilityRef, FileSessionLimits,
};
use echo_file_aperture_runtime::{FileGenesis, GenesisFile, RuntimeFileAperture};

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const STORE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
const GRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xCA; 32]);
const UNGRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBA; 32]);

/// A runtime whose log is in memory. A log on disk is the same code behind
/// one more trait, and `session_tests.rs` is about that one.
struct OnARuntime;

impl Subject for OnARuntime {
    type Aperture = RuntimeFileAperture;

    fn open(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
    ) -> Result<RuntimeFileAperture, Box<dyn Error>> {
        let files = files.iter().map(|file| {
            let resolution = file.identity.site_resolution()?;
            Ok(GenesisFile {
                host_site: resolution.file_site_id,
                posture: resolution.posture,
                causal_site: CausalSiteId::from_bytes(
                    resolution.file_site_id.as_bytes().map(|byte| !byte),
                ),
                bytes: file.bytes.clone(),
            })
        });
        let genesis = FileGenesis::new(SCOPE, files.collect::<Result<_, Box<dyn Error>>>()?)?;
        let aperture = RuntimeFileAperture::ephemeral(&genesis, STORE, GRANTED, limits)?;
        Ok(aperture)
    }

    /// A read asks for no authority yet, flyingrobots/echo#1798.
    fn open_granted(
        &self,
        _: &[CaseFile],
        _: FileSessionLimits,
        _: &CaseGrant,
    ) -> Result<Option<RuntimeFileAperture>, Box<dyn Error>> {
        Ok(None)
    }

    fn capability(&self) -> FileCapabilityRef {
        GRANTED
    }

    fn ungranted(&self) -> Option<FileCapabilityRef> {
        Some(UNGRANTED)
    }
}

#[test]
fn the_runtime_passes_every_case() {
    assert_eq!(failures(&OnARuntime), []);
}

/// These are the ones about authority to read. Nothing else is left out.
#[test]
fn only_the_cases_about_authority_to_read_are_skipped() {
    let named = skipped(&OnARuntime).map_err(|error| error.to_string());
    assert_eq!(
        named,
        Ok(vec![
            "a_read_without_authority_gets_one_denial_whether_or_not_the_site_is_there",
            "a_caller_that_may_only_discover_is_told_what_is_there_and_no_content",
            "a_caller_that_may_only_read_content_is_told_of_no_absence",
            "a_caller_that_may_discover_and_read_is_told_both",
            "a_name_read_without_the_authority_to_discover_gets_one_denial",
        ])
    );
}
