// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Parsing canonical values into closed slot records.
//!
//! Parsing checks closed record shapes, the envelope in contract order and
//! value ranges. Cross-field rules live in `validate`. Recursion through
//! request groups is bounded by the canonical decoder's 128-level nesting
//! limit, which every input has already passed.

use echo_edict_canonical::CanonicalValueV1 as Value;

use crate::error::{SlotArtifactError, SlotArtifactErrorKind as Kind};
use crate::model::{
    Basis, Body, Candidate, Collection, Description, Failure, Feature, Limits, Operation, Outcome,
    OutcomeStatus, OwnerComponent, Permit, Place, Reading, ReadingStatus, Request, ResourceRef,
    RootOccurrence, Subject, SupportFact, SupportKey, SupportKind, SupportSubject, TypedValue,
    FAILURE_CODES,
};
use crate::{COLLECTIONS_ARTIFACT_API_VERSION, COLLECTIONS_SEMANTICS_ID};

type Result<T> = std::result::Result<T, SlotArtifactError>;

fn refuse(kind: Kind, detail: impl Into<String>) -> SlotArtifactError {
    SlotArtifactError::new(kind, detail)
}

fn shape(detail: impl Into<String>) -> SlotArtifactError {
    refuse(Kind::Shape, detail)
}

/// The value under text key `key`, if `value` is a map that has one.
fn lookup<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Map(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find(|(k, _)| matches!(k, Value::Text(t) if t == key))
        .map(|(_, v)| v)
}

/// A closed record: exactly the listed text fields, no others.
struct Record<'a> {
    name: &'static str,
    value: &'a Value,
}

impl<'a> Record<'a> {
    fn open(value: &'a Value, name: &'static str, fields: &[&str]) -> Result<Self> {
        let Value::Map(entries) = value else {
            return Err(shape(format!("{name} is not a map")));
        };
        // Canonical decoding already refused duplicate keys, so a count match
        // with every key known means every listed field is present.
        let all_known = entries
            .iter()
            .all(|(k, _)| matches!(k, Value::Text(t) if fields.contains(&t.as_str())));
        if !all_known || entries.len() != fields.len() {
            return Err(shape(format!("{name} does not have exactly its fields")));
        }
        Ok(Self { name, value })
    }

    fn field(&self, key: &str) -> Result<&'a Value> {
        lookup(self.value, key).ok_or_else(|| shape(format!("{} lacks {key}", self.name)))
    }

    fn text(&self, key: &str) -> Result<String> {
        nonempty_text(self.field(key)?, key)
    }
}

fn nonempty_text(value: &Value, what: &str) -> Result<String> {
    match value {
        Value::Text(t) if !t.is_empty() => Ok(t.clone()),
        _ => Err(shape(format!("{what} is not nonempty text"))),
    }
}

fn nonempty_bytes(value: &Value, what: &str) -> Result<Vec<u8>> {
    match value {
        Value::Bytes(b) if !b.is_empty() => Ok(b.clone()),
        _ => Err(shape(format!("{what} is not nonempty bytes"))),
    }
}

fn uint(value: &Value, what: &str) -> Result<u64> {
    match value {
        Value::Integer(n) => u64::try_from(*n).map_err(|_| shape(format!("{what} is not a uint"))),
        _ => Err(shape(format!("{what} is not a uint"))),
    }
}

fn array<'a>(value: &'a Value, what: &str) -> Result<&'a [Value]> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(shape(format!("{what} is not an array"))),
    }
}

/// The text `kind` of a variant record, read before its closed shape.
fn variant(value: &Value, what: &str) -> Result<String> {
    match lookup(value, "kind") {
        Some(Value::Text(kind)) => Ok(kind.clone()),
        _ => Err(shape(format!("{what} has no text kind"))),
    }
}

fn unsupported(detail: &str) -> SlotArtifactError {
    refuse(Kind::UnsupportedFeature, detail)
}

fn digest(value: &Value) -> Result<[u8; 32]> {
    if let Value::Array(items) = value {
        if let [Value::Text(algorithm), Value::Bytes(bytes)] = items.as_slice() {
            if algorithm == "sha256" {
                if let Ok(digest) = <[u8; 32]>::try_from(bytes.as_slice()) {
                    return Ok(digest);
                }
            }
        }
    }
    Err(refuse(
        Kind::InvalidDigestLength,
        "digest is not [\"sha256\", bytes32]",
    ))
}

fn resource(value: &Value) -> Result<ResourceRef> {
    let r = Record::open(value, "resource-ref", &["id", "digest"])?;
    Ok(ResourceRef {
        id: r.text("id")?,
        digest: digest(r.field("digest")?)?,
    })
}

fn typed(value: &Value) -> Result<TypedValue> {
    let r = Record::open(value, "typed-value", &["type", "value"])?;
    Ok(TypedValue {
        ty: resource(r.field("type")?)?,
        value: r.field("value")?.clone(),
    })
}

fn root(value: &Value) -> Result<RootOccurrence> {
    let r = Record::open(
        value,
        "root occurrence",
        &["targetProfile", "world", "root"],
    )?;
    Ok(RootOccurrence {
        target_profile: resource(r.field("targetProfile")?)?,
        world: nonempty_bytes(r.field("world")?, "world")?,
        root: nonempty_bytes(r.field("root")?, "root")?,
    })
}

fn collection(value: &Value) -> Result<Collection> {
    let r = Record::open(
        value,
        "collection",
        &["namespace", "root", "owner", "field"],
    )?;
    let mut owner = Vec::new();
    for component in array(r.field("owner")?, "owner")? {
        let c = Record::open(component, "owner component", &["field", "key"])?;
        owner.push(OwnerComponent {
            field: c.text("field")?,
            key: typed(c.field("key")?)?,
        });
    }
    Ok(Collection {
        namespace: resource(r.field("namespace")?)?,
        root: root(r.field("root")?)?,
        owner,
        field: r.text("field")?,
    })
}

fn place(value: &Value) -> Result<Place> {
    let r = Record::open(value, "place", &["collection", "key"])?;
    Ok(Place {
        collection: collection(r.field("collection")?)?,
        key: typed(r.field("key")?)?,
    })
}

fn basis(value: &Value) -> Result<Basis> {
    let r = Record::open(value, "basis", &["root", "snapshot", "evidence"])?;
    Ok(Basis {
        root: root(r.field("root")?)?,
        snapshot: nonempty_bytes(r.field("snapshot")?, "snapshot")?,
        evidence: typed(r.field("evidence")?)?,
    })
}

fn operation(value: &Value) -> Result<Operation> {
    let r = Record::open(value, "operation", &["sourceCore", "intent"])?;
    Ok(Operation {
        source_core: resource(r.field("sourceCore")?)?,
        intent: r.text("intent")?,
    })
}

fn limits(value: &Value) -> Result<Limits> {
    let r = Record::open(
        value,
        "limits",
        &[
            "work",
            "scan",
            "results",
            "requests",
            "ownerDepth",
            "groupDepth",
            "contentNodes",
            "contentLinks",
        ],
    )?;
    let get = |name: &str| uint(r.field(name)?, name);
    Ok(Limits {
        work: get("work")?,
        scan: get("scan")?,
        results: get("results")?,
        requests: get("requests")?,
        owner_depth: get("ownerDepth")?,
        group_depth: get("groupDepth")?,
        content_nodes: get("contentNodes")?,
        content_links: get("contentLinks")?,
    })
}

fn support_kind(value: &Value) -> Result<SupportKind> {
    match value {
        Value::Text(t) if t == "slot" => Ok(SupportKind::Slot),
        Value::Text(t) if t == "range" => Ok(SupportKind::Range),
        Value::Text(t) if t == "owner" => Ok(SupportKind::Owner),
        Value::Text(t) if t == "children" => Ok(SupportKind::Children),
        _ => Err(shape("unknown support kind")),
    }
}

fn support_subject(kind: SupportKind, value: &Value) -> Result<SupportSubject> {
    if kind == SupportKind::Range {
        Ok(SupportSubject::Collection(collection(value)?))
    } else {
        Ok(SupportSubject::Place(place(value)?))
    }
}

fn support(value: &Value) -> Result<Vec<SupportFact>> {
    array(value, "support")?
        .iter()
        .map(|item| {
            let r = Record::open(item, "support fact", &["kind", "subject", "evidence"])?;
            let kind = support_kind(r.field("kind")?)?;
            Ok(SupportFact {
                kind,
                subject: support_subject(kind, r.field("subject")?)?,
                evidence: typed(r.field("evidence")?)?,
            })
        })
        .collect()
}

fn subject(value: &Value) -> Result<Subject> {
    match variant(value, "subject")?.as_str() {
        "operation" => {
            Record::open(value, "subject", &["kind"])?;
            Ok(Subject::Operation)
        }
        "place" => {
            let r = Record::open(value, "subject", &["kind", "place"])?;
            Ok(Subject::Place(place(r.field("place")?)?))
        }
        "collection" => {
            let r = Record::open(value, "subject", &["kind", "collection"])?;
            Ok(Subject::Collection(collection(r.field("collection")?)?))
        }
        "support" => {
            let r = Record::open(value, "subject", &["kind", "supportKey"])?;
            let k = Record::open(r.field("supportKey")?, "support key", &["kind", "subject"])?;
            let kind = support_kind(k.field("kind")?)?;
            Ok(Subject::Support(SupportKey {
                kind,
                subject: support_subject(kind, k.field("subject")?)?,
            }))
        }
        "content" => Err(unsupported("content subjects need the content feature")),
        _ => Err(shape("unknown subject kind")),
    }
}

fn permit(value: &Value) -> Result<Permit> {
    match value {
        Value::Text(t) if t == "add" => Ok(Permit::Add),
        Value::Text(t) if t == "get" => Ok(Permit::Get),
        Value::Text(t) if t == "remove" => Ok(Permit::Remove),
        Value::Text(t) if t == "replace" => Ok(Permit::Replace),
        Value::Text(t) if t == "iter" => Err(unsupported("iter needs the traversal feature")),
        _ => Err(shape("unknown permit")),
    }
}

fn description(value: &Value) -> Result<Description> {
    let r = Record::open(value, "description", &["focus", "permits", "limits"])?;
    let focus = r.field("focus")?;
    match variant(focus, "focus")?.as_str() {
        "slot" => {}
        "entries" => return Err(unsupported("entries focus needs the traversal feature")),
        _ => return Err(shape("unknown focus kind")),
    }
    let f = Record::open(focus, "focus", &["kind", "place"])?;
    Ok(Description {
        place: place(f.field("place")?)?,
        permits: array(r.field("permits")?, "permits")?
            .iter()
            .map(permit)
            .collect::<Result<_>>()?,
        limits: limits(r.field("limits")?)?,
    })
}

fn reading_status(value: &Value) -> Result<ReadingStatus> {
    match variant(value, "status")?.as_str() {
        "present" => {
            let s = Record::open(value, "status", &["kind", "value"])?;
            Ok(ReadingStatus::Present(typed(s.field("value")?)?))
        }
        "absent" => {
            Record::open(value, "status", &["kind"])?;
            Ok(ReadingStatus::Absent)
        }
        "unavailable" => {
            let s = Record::open(value, "status", &["kind", "subject"])?;
            Ok(ReadingStatus::Unavailable(subject(s.field("subject")?)?))
        }
        "incomplete" => {
            let s = Record::open(value, "status", &["kind", "subject"])?;
            Ok(ReadingStatus::Incomplete(subject(s.field("subject")?)?))
        }
        "entries" => Err(unsupported("entries status needs the traversal feature")),
        _ => Err(shape("unknown reading status")),
    }
}

fn reading(value: &Value) -> Result<Reading> {
    let r = Record::open(
        value,
        "reading",
        &[
            "operation",
            "basis",
            "description",
            "status",
            "support",
            "workUsed",
        ],
    )?;
    Ok(Reading {
        operation: operation(r.field("operation")?)?,
        basis: basis(r.field("basis")?)?,
        description: description(r.field("description")?)?,
        status: reading_status(r.field("status")?)?,
        support: support(r.field("support")?)?,
        work_used: uint(r.field("workUsed")?, "workUsed")?,
    })
}

fn request(value: &Value) -> Result<Request> {
    let kind = variant(value, "request")?;
    let open = |fields: &[&str]| Record::open(value, "request", fields);
    match kind.as_str() {
        "group" => {
            let r = open(&["kind", "requests"])?;
            Ok(Request::Group(requests(r.field("requests")?)?))
        }
        "get" => Ok(Request::Get(place(
            open(&["kind", "place"])?.field("place")?,
        )?)),
        "remove" => Ok(Request::Remove(place(
            open(&["kind", "place"])?.field("place")?,
        )?)),
        "add" | "replace" => {
            let r = open(&["kind", "place", "value"])?;
            let p = place(r.field("place")?)?;
            let v = typed(r.field("value")?)?;
            Ok(if kind == "add" {
                Request::Add(p, v)
            } else {
                Request::Replace(p, v)
            })
        }
        "iter" => Err(unsupported("iter needs the traversal feature")),
        "ensure" => Err(unsupported("ensure needs the content feature")),
        _ => Err(shape("unknown request kind")),
    }
}

fn requests(value: &Value) -> Result<Vec<Request>> {
    array(value, "requests")?.iter().map(request).collect()
}

fn candidate(value: &Value) -> Result<Candidate> {
    let r = Record::open(
        value,
        "candidate",
        &[
            "operation",
            "basis",
            "limits",
            "requests",
            "support",
            "mutations",
            "ensures",
            "workUsed",
        ],
    )?;
    if !array(r.field("ensures")?, "ensures")?.is_empty() {
        return Err(unsupported("ensures need the content feature"));
    }
    Ok(Candidate {
        operation: operation(r.field("operation")?)?,
        basis: basis(r.field("basis")?)?,
        limits: limits(r.field("limits")?)?,
        requests: requests(r.field("requests")?)?,
        support: support(r.field("support")?)?,
        mutations: requests(r.field("mutations")?)?,
        work_used: uint(r.field("workUsed")?, "workUsed")?,
    })
}

fn failure(value: &Value) -> Result<Failure> {
    let f = Record::open(value, "failure", &["category", "code", "subject"])?;
    let code_text = f.text("code")?;
    let (code, category) = FAILURE_CODES
        .iter()
        .find(|(name, _)| *name == code_text)
        .copied()
        .ok_or_else(|| refuse(Kind::UnknownFailureCode, "unknown failure code"))?;
    if f.text("category")? != category_name(category) {
        return Err(refuse(
            Kind::FailureCategoryMismatch,
            "failure category does not match its code",
        ));
    }
    Ok(Failure {
        category,
        code,
        subject: subject(f.field("subject")?)?,
    })
}

const fn category_name(category: crate::model::FailureCategory) -> &'static str {
    use crate::model::FailureCategory as C;
    match category {
        C::Domain => "domain",
        C::Conflict => "conflict",
        C::Integrity => "integrity",
        C::Resource => "resource",
        C::Unavailable => "unavailable",
        C::Contract => "contract",
    }
}

fn outcome(value: &Value) -> Result<Outcome> {
    let r = Record::open(
        value,
        "outcome",
        &["operation", "basis", "status", "workUsed"],
    )?;
    let status_value = r.field("status")?;
    let status = match variant(status_value, "status")?.as_str() {
        "admitted" => {
            let s = Record::open(status_value, "status", &["kind", "receipt"])?;
            OutcomeStatus::Admitted(typed(s.field("receipt")?)?)
        }
        "refused" => {
            let s = Record::open(status_value, "status", &["kind", "failure"])?;
            OutcomeStatus::Refused(Box::new(failure(s.field("failure")?)?))
        }
        _ => return Err(shape("unknown outcome status")),
    };
    Ok(Outcome {
        operation: operation(r.field("operation")?)?,
        basis: basis(r.field("basis")?)?,
        status,
        work_used: uint(r.field("workUsed")?, "workUsed")?,
    })
}

/// The contract's header checks: count, names, strict order, then
/// traversal's slot prerequisite; then this codec's slot-only carriage.
fn features(value: &Value) -> Result<Vec<Feature>> {
    let items = array(value, "features")?;
    if items.len() > 3 {
        return Err(refuse(Kind::TooManyFeatures, "more than three features"));
    }
    let parsed = items
        .iter()
        .map(|item| match item {
            Value::Text(t) if t == "content" => Ok(Feature::Content),
            Value::Text(t) if t == "slot" => Ok(Feature::Slot),
            Value::Text(t) if t == "traversal" => Ok(Feature::Traversal),
            _ => Err(refuse(Kind::UnknownFeature, "unknown feature")),
        })
        .collect::<Result<Vec<_>>>()?;
    // Feature enum order is the UTF-8 order of the names.
    if parsed.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(refuse(
            Kind::NonCanonicalFeatures,
            "features are not strictly increasing",
        ));
    }
    if parsed.contains(&Feature::Traversal) && !parsed.contains(&Feature::Slot) {
        return Err(refuse(Kind::TraversalNeedsSlot, "traversal requires slot"));
    }
    if parsed.contains(&Feature::Traversal) || parsed.contains(&Feature::Content) {
        return Err(unsupported("this codec carries the slot feature only"));
    }
    Ok(parsed)
}

/// Parse the envelope in contract order, then the body.
pub(crate) fn artifact(value: &Value) -> Result<([u8; 32], Vec<Feature>, Body)> {
    // Version and semantic coordinate come before any closed shape, so a
    // newer artifact with other fields still reports its version.
    if !matches!(lookup(value, "apiVersion"), Some(Value::Text(v)) if v == COLLECTIONS_ARTIFACT_API_VERSION)
    {
        return Err(refuse(
            Kind::UnsupportedVersion,
            "unsupported artifact version",
        ));
    }
    let semantics_id = lookup(value, "semantics").and_then(|s| lookup(s, "id"));
    if !matches!(semantics_id, Some(Value::Text(v)) if v == COLLECTIONS_SEMANTICS_ID) {
        return Err(refuse(Kind::UnknownSemantics, "unknown semantic contract"));
    }
    let r = Record::open(
        value,
        "artifact",
        &["apiVersion", "semantics", "features", "kind", "body"],
    )?;
    let semantics = Record::open(r.field("semantics")?, "semantics", &["id", "digest"])?;
    let semantics_digest = digest(semantics.field("digest")?)?;
    let features = features(r.field("features")?)?;
    let body_value = r.field("body")?;
    let body = match r.field("kind")? {
        Value::Text(k) if k == "description" => {
            Body::Description(Box::new(description(body_value)?))
        }
        Value::Text(k) if k == "reading" => Body::Reading(Box::new(reading(body_value)?)),
        Value::Text(k) if k == "candidate" => Body::Candidate(Box::new(candidate(body_value)?)),
        Value::Text(k) if k == "outcome" => Body::Outcome(Box::new(outcome(body_value)?)),
        Value::Text(_) => return Err(refuse(Kind::UnknownKind, "unknown artifact kind")),
        _ => return Err(shape("kind is not text")),
    };
    Ok((semantics_digest, features, body))
}
