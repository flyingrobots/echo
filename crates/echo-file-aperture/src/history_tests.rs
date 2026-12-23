// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What a change to a causal site's content enters into the history.
//!
//! A history also holds every binding declared before the change, and those
//! say which causal site a host file site reached at that point. So no two
//! apertures can show, by their coordinates, that a change left out one of
//! its two sites. These tests ask the entry itself.

use super::{
    CausalSiteId, FileBindingScope, FileContentDigest, FileSiteBinding, FileSiteId,
    FileSiteIdentityPosture, FileState,
};

const BINDING: FileSiteBinding = FileSiteBinding {
    scope: FileBindingScope::from_bytes([0x5C; 32]),
    host_site: FileSiteId::from_bytes([0x01; 32]),
    causal_site: CausalSiteId::from_bytes([0xA1; 32]),
};

/// The history after one content change through `binding`. Everything but the
/// binding is the same for every call.
fn after_a_change_through(binding: FileSiteBinding) -> [u8; 32] {
    FileState::new(
        FileSiteIdentityPosture::PathBound,
        FileContentDigest::for_bytes(b"one"),
        3,
        b"one".to_vec(),
    )
    .recorded_in([0; 32], binding)
}

/// Two changes that differ in the causal site alone are two histories.
#[test]
fn a_content_change_enters_its_causal_site() {
    let other = FileSiteBinding {
        causal_site: CausalSiteId::from_bytes([0xA2; 32]),
        ..BINDING
    };
    assert_ne!(
        after_a_change_through(BINDING),
        after_a_change_through(other)
    );
}

/// Two changes that differ in the host file site alone are two histories.
#[test]
fn a_content_change_enters_the_host_file_site_it_came_through() {
    let other = FileSiteBinding {
        host_site: FileSiteId::from_bytes([0x02; 32]),
        ..BINDING
    };
    assert_ne!(
        after_a_change_through(BINDING),
        after_a_change_through(other)
    );
}
