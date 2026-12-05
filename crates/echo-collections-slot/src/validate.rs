// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Cross-field rules that need no target state.
//!
//! Reconstructs what the artifact alone determines: the normalized mutations
//! and the exact support keys (ruling W2). It never verifies evidence.

use std::collections::BTreeSet;

use crate::error::{SlotArtifactError, SlotArtifactErrorKind as Kind};
use crate::model::{
    Body, Candidate, Collection, Description, Feature, Limits, Outcome, OutcomeStatus, Place,
    Reading, ReadingStatus, Request, RootOccurrence, Subject, SupportFact, SupportKind,
    SupportSubject,
};
use crate::order::{collection_key, place_key, support_key, PlaceKey, SubjectKey};

type Result<T> = std::result::Result<T, SlotArtifactError>;
type Key = (SupportKind, SubjectKey);

fn refuse(kind: Kind, detail: &str) -> SlotArtifactError {
    SlotArtifactError::new(kind, detail)
}

fn require_slot(features: &[Feature]) -> Result<()> {
    if features.contains(&Feature::Slot) {
        Ok(())
    } else {
        Err(refuse(
            Kind::UndeclaredFeature,
            "slot use requires the slot feature",
        ))
    }
}

fn in_root(root: &RootOccurrence, collection: &Collection) -> Result<()> {
    if &collection.root == root {
        Ok(())
    } else {
        Err(refuse(
            Kind::ForeignRoot,
            "subject is outside the basis root",
        ))
    }
}

fn support_subject_in_root(root: &RootOccurrence, subject: &SupportSubject) -> Result<()> {
    match subject {
        SupportSubject::Place(place) => in_root(root, &place.collection),
        SupportSubject::Collection(c) => in_root(root, c),
    }
}

fn subject_in_root(root: &RootOccurrence, subject: &Subject) -> Result<()> {
    match subject {
        Subject::Operation => Ok(()),
        Subject::Place(place) => in_root(root, &place.collection),
        Subject::Collection(c) => in_root(root, c),
        Subject::Support(key) => support_subject_in_root(root, &key.subject),
    }
}

fn owner_depth(limits: &Limits, collection: &Collection) -> Result<()> {
    if u64::try_from(collection.owner.len()).map_or(true, |depth| depth > limits.owner_depth) {
        return Err(refuse(Kind::BoundExceeded, "owner path exceeds ownerDepth"));
    }
    Ok(())
}

fn work(limits: &Limits, used: u64) -> Result<()> {
    if used > limits.work {
        return Err(refuse(
            Kind::BoundExceeded,
            "workUsed exceeds the work limit",
        ));
    }
    Ok(())
}

fn description(value: &Description) -> Result<()> {
    owner_depth(&value.limits, &value.place.collection)?;
    if value.permits.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(refuse(
            Kind::Unordered,
            "permits are not strictly increasing",
        ));
    }
    Ok(())
}

/// The support facts' keys, refusing any that are not strictly increasing.
fn support_keys(support: &[SupportFact]) -> Result<BTreeSet<Key>> {
    let keys = support
        .iter()
        .map(|fact| support_key(fact.kind, &fact.subject))
        .collect::<Result<Vec<_>>>()?;
    if keys.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(refuse(
            Kind::Unordered,
            "support is not sorted by unique key",
        ));
    }
    Ok(keys.into_iter().collect())
}

/// An observation of `place` needs its owner (if any) and its slot.
fn observation(place: &Place, required: &mut BTreeSet<Key>) -> Result<()> {
    if let Some(owner) = place.collection.owner_place() {
        required.insert((SupportKind::Owner, SubjectKey::Place(place_key(&owner)?)));
    }
    required.insert((SupportKind::Slot, SubjectKey::Place(place_key(place)?)));
    Ok(())
}

fn reading(features: &[Feature], value: &Reading) -> Result<()> {
    require_slot(features)?;
    let root = &value.basis.root;
    in_root(root, &value.description.place.collection)?;
    for fact in &value.support {
        support_subject_in_root(root, &fact.subject)?;
    }
    if let ReadingStatus::Unavailable(subject) | ReadingStatus::Incomplete(subject) = &value.status
    {
        subject_in_root(root, subject)?;
    }
    description(&value.description)?;
    work(&value.description.limits, value.work_used)?;
    let keys = support_keys(&value.support)?;
    let mut required = BTreeSet::new();
    observation(&value.description.place, &mut required)?;
    // A complete observation carries exactly its support; an unavailable or
    // incomplete one carries a subset (W2).
    let complete = matches!(
        value.status,
        ReadingStatus::Present(_) | ReadingStatus::Absent
    );
    let matches = if complete {
        keys == required
    } else {
        keys.is_subset(&required)
    };
    if !matches {
        return Err(refuse(
            Kind::SupportMismatch,
            "support is not the slot observation's support",
        ));
    }
    Ok(())
}

/// One pass over the authored requests.
#[derive(Default)]
struct Walk<'a> {
    nodes: u64,
    group_depth: u64,
    places: Vec<&'a Place>,
    exclusive: Vec<(PlaceKey, &'a Request)>,
    required: BTreeSet<Key>,
}

impl<'a> Walk<'a> {
    fn visit(&mut self, requests: &'a [Request], depth: u64) -> Result<()> {
        for request in requests {
            self.nodes = self.nodes.saturating_add(1);
            let place = match request {
                Request::Group(children) => {
                    let inner = depth.saturating_add(1);
                    self.group_depth = self.group_depth.max(inner);
                    self.visit(children, inner)?;
                    continue;
                }
                Request::Get(place)
                | Request::Add(place, _)
                | Request::Replace(place, _)
                | Request::Remove(place) => place,
            };
            self.places.push(place);
            observation(place, &mut self.required)?;
            if matches!(request, Request::Add(..) | Request::Remove(_)) {
                self.required.insert((
                    SupportKind::Range,
                    SubjectKey::Collection(collection_key(&place.collection)?),
                ));
            }
            if matches!(request, Request::Remove(_)) {
                self.required
                    .insert((SupportKind::Children, SubjectKey::Place(place_key(place)?)));
            }
            if !matches!(request, Request::Get(_)) {
                self.exclusive.push((place_key(place)?, request));
            }
        }
        Ok(())
    }
}

fn candidate(features: &[Feature], value: &Candidate) -> Result<()> {
    let mut walk = Walk::default();
    walk.visit(&value.requests, 0)?;
    if !walk.places.is_empty() {
        require_slot(features)?;
    }
    let root = &value.basis.root;
    for place in &walk.places {
        in_root(root, &place.collection)?;
    }
    for fact in &value.support {
        support_subject_in_root(root, &fact.subject)?;
    }
    let limits = &value.limits;
    if walk.nodes > limits.requests {
        return Err(refuse(
            Kind::BoundExceeded,
            "requests exceed the request limit",
        ));
    }
    if walk.group_depth > limits.group_depth {
        return Err(refuse(
            Kind::BoundExceeded,
            "groups exceed the group depth limit",
        ));
    }
    for place in &walk.places {
        owner_depth(limits, &place.collection)?;
    }
    work(limits, value.work_used)?;
    let keys = support_keys(&value.support)?;
    let mut exclusive = walk.exclusive;
    exclusive.sort_by(|a, b| a.0.cmp(&b.0));
    if exclusive.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(refuse(
            Kind::DuplicateMutation,
            "two exclusive requests name one place",
        ));
    }
    let normalized = exclusive.iter().map(|(_, request)| *request);
    if exclusive.len() != value.mutations.len() || normalized.ne(value.mutations.iter()) {
        return Err(refuse(
            Kind::MutationsMismatch,
            "mutations are not the normalized requests",
        ));
    }
    if keys != walk.required {
        return Err(refuse(
            Kind::SupportMismatch,
            "support is not the requests' complete support",
        ));
    }
    Ok(())
}

fn outcome(value: &Outcome) -> Result<()> {
    match &value.status {
        OutcomeStatus::Refused(failure) => subject_in_root(&value.basis.root, &failure.subject),
        OutcomeStatus::Admitted(_) => Ok(()),
    }
}

pub(crate) fn artifact(features: &[Feature], body: &Body) -> Result<()> {
    match body {
        Body::Description(value) => description(value),
        Body::Reading(value) => reading(features, value),
        Body::Candidate(value) => candidate(features, value),
        Body::Outcome(value) => outcome(value),
    }
}
