// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo's one calculation of the bound `U` of a bounded-read target IR intent.
//!
//! Ruling C008 of `docs/architecture/one-admission-path.md` ("The bound `U`:
//! computation and carriage") fixes the calculation: refuse a tariff other
//! than `ambyte-tariff/2`, then check the whole intent against the domain D1
//! to D8, then add the charged events in `executionOrder` with checked `u64`
//! arithmetic: the typed atom read's `5 + 1 × M`, the comparison's 2 and the
//! guard's 1, each as its own addition.
//!
//! The lowerer, the verifier and `warp-core` all depend on this crate, so one
//! implementation can serve all three. None of them calls it yet.
//!
//! The function reads only the intent's own fields, the lowering
//! configuration's `graphReads` key (D8) and the read binding's resolved type
//! (D3). It never reads the five execution ceilings (C008, Table 50) or a
//! supplied `semanticBound`.

use crate::CanonicalValueV1 as Value;

/// The one tariff this calculation supports (C008; C005, "The tariff that `B`
/// is counted in").
pub const AMBYTE_TARIFF_2: &str = "ambyte-tariff/2";

/// The one read intrinsic of the domain (C008, D3).
const NODE_ATOM_READ: &str = "echo.dpo@1.node-atom-read";

/// The local that names the invocation input in a target IR intent.
const INPUT_LOCAL: &str = "arg.0";

/// The fields a domain intent may carry (C008, D1). `semanticBound` is the
/// calculation's own output: it may be present and is never read.
const INTENT_FIELDS: [&str; 8] = [
    "basis",
    "steps",
    "result",
    "requirements",
    "executionOrder",
    "inputConstraints",
    "operationProfile",
    "coreEvaluationBudget",
];
const SUPPLIED_BOUND: &str = "semanticBound";

/// The fields of a read step (oracle `package/translate.rs:237-275`, seven).
const READ_STEP_FIELDS: [&str; 7] = [
    "id",
    "input",
    "effect",
    "binding",
    "obstructionArms",
    "targetIntrinsic",
    "obstructionFailures",
];

// `ambyte-tariff/2`: the Ambyte specification, Table 6b
// (`docs/SPEC_ambyte-core-semantics-v0.md`), and the tariff decision, Table 2
// (`docs/design/ambyte-tariff-2-decision.md`), in flyingrobots/amblicit at
// f04228dfa8c2e2bd352e45bfb62376c62ae94d48. These are the only copies of the
// prices in Echo.

/// Typed atom read: the lookup fee `a`.
const TARIFF_2_READ_LOOKUP: u64 = 5;
/// Typed atom read: the price `b` of each byte of the declared maximum `M`.
const TARIFF_2_READ_PER_BYTE: u64 = 1;
/// `Cmp`: one comparison.
const TARIFF_2_CMP: u64 = 2;
/// `Require`: one guard.
const TARIFF_2_REQUIRE: u64 = 1;

/// The value `U` in the shape of C008 Table 55: the tariff and the units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticBound {
    /// The tariff `T` the units are counted in.
    pub tariff: &'static str,
    /// `U`, in tariff units of `T`.
    pub units: u64,
}

/// The resolved type of the read binding, when it is a `Bytes` type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadBytesType {
    /// The type's minimum length; the domain requires 0.
    pub min: u64,
    /// The type's maximum length: the read's `M`.
    pub max: u64,
}

/// A charged event of the domain, in `executionOrder` (C008, Table 52).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargedEvent {
    /// The typed atom read, bounded by `a + b × M`.
    TypedAtomRead,
    /// The requirement's equality comparison.
    Comparison,
    /// The requirement's guard.
    Guard,
}

/// The condition of C008's domain that an intent failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundDomainRule {
    /// D1: exactly the intent fields of the domain; no `pureBindings`, no
    /// `externalActionRequests`.
    D1ExactIntentFields,
    /// D2: `inputConstraints` is the empty array.
    D2NoInputConstraints,
    /// D3: exactly one `echo.dpo@1.node-atom-read` step bound to
    /// `Bytes { min: 0, max: M }`, whose obstruction arms are argument-free
    /// calls naming the failures it lists.
    D3OneNodeAtomRead,
    /// D4: exactly one `==` requirement, terminal with an empty payload.
    D4OneEqualityRequirement,
    /// D5: each operand, and the read's input, is the read binding or one
    /// input field; at least one operand names the read binding.
    D5OperandForms,
    /// D6: `executionOrder` is the read, then the requirement.
    D6Order,
    /// D7: the result is the read binding; the basis a nonempty chain of input
    /// fields.
    D7ResultAndBasis,
    /// D8: the lowering configuration has no `graphReads`.
    D8NoGraphReads,
}

/// Why `U` is unavailable: C005's `SemanticBoundUnavailable` subreasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticBoundUnavailable {
    /// A multiplication or addition left `u64` at this event.
    Overflow {
        /// The event whose contribution or addition overflowed.
        event: ChargedEvent,
    },
    /// The tariff has no price for this event. `ambyte-tariff/2` prices every
    /// event of the domain, so this calculation does not return it today.
    MissingPrice {
        /// The unpriced event.
        event: ChargedEvent,
    },
    /// The intent is outside the domain; it is never priced as zero.
    UnsupportedConstruct {
        /// The first domain condition that failed.
        rule: BoundDomainRule,
    },
}

/// Why no bound was computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticBoundRefusal {
    /// The tariff is not `ambyte-tariff/2`; checked before the domain.
    UnsupportedTariff,
    /// The tariff is supported but `U` could not be computed.
    Unavailable(SemanticBoundUnavailable),
}

/// The supported tariffs; one today.
#[derive(Clone, Copy)]
enum Tariff {
    AmbyteTariff2,
}

/// A price under a tariff.
#[derive(Clone, Copy)]
enum Price {
    /// A fixed price per event.
    Fixed(u64),
    /// The typed atom read's static bound `lookup + per_byte × M`.
    Read { lookup: u64, per_byte: u64 },
}

/// The price of `event` under `tariff`. `ambyte-tariff/2` prices every event
/// of the domain, so the lookup is total; a supported tariff that left an
/// event unpriced would make this return an `Option` and the caller report
/// `MissingPrice`.
const fn price(tariff: Tariff, event: ChargedEvent) -> Price {
    match (tariff, event) {
        (Tariff::AmbyteTariff2, ChargedEvent::TypedAtomRead) => Price::Read {
            lookup: TARIFF_2_READ_LOOKUP,
            per_byte: TARIFF_2_READ_PER_BYTE,
        },
        (Tariff::AmbyteTariff2, ChargedEvent::Comparison) => Price::Fixed(TARIFF_2_CMP),
        (Tariff::AmbyteTariff2, ChargedEvent::Guard) => Price::Fixed(TARIFF_2_REQUIRE),
    }
}

/// Computes `U` for one bounded-read target IR intent, or refuses.
///
/// - `tariff` is the identifier `T` of the bound being checked.
/// - `intent` is the target IR intent map.
/// - `configuration` is the lowering configuration map; only the presence of
///   `graphReads` is read (D8).
/// - `read_type` resolves the read binding's type coordinate through the
///   caller's type table, returning `None` when it is not a `Bytes` type.
///
/// The function has no state and reads nothing else.
///
/// # Errors
///
/// [`SemanticBoundRefusal::UnsupportedTariff`] for any tariff but
/// [`AMBYTE_TARIFF_2`], before the domain is checked; otherwise
/// [`SemanticBoundRefusal::Unavailable`] with `UnsupportedConstruct` when the
/// intent is outside D1 to D8, and `Overflow` when the checked sum leaves
/// `u64`. `MissingPrice` is not reachable under `ambyte-tariff/2`.
pub fn bounded_read_semantic_bound<F>(
    tariff: &str,
    intent: &Value,
    configuration: &Value,
    read_type: F,
) -> Result<SemanticBound, SemanticBoundRefusal>
where
    F: Fn(&str) -> Option<ReadBytesType>,
{
    if tariff != AMBYTE_TARIFF_2 {
        return Err(SemanticBoundRefusal::UnsupportedTariff);
    }
    let tariff = Tariff::AmbyteTariff2;
    let max = domain(intent, configuration, &read_type).map_err(|rule| {
        SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::UnsupportedConstruct { rule })
    })?;
    let mut sum: u64 = 0;
    for event in [
        ChargedEvent::TypedAtomRead,
        ChargedEvent::Comparison,
        ChargedEvent::Guard,
    ] {
        let contribution = match price(tariff, event) {
            Price::Fixed(units) => Some(units),
            Price::Read { lookup, per_byte } => per_byte
                .checked_mul(max)
                .and_then(|bytes| lookup.checked_add(bytes)),
        };
        let Some(next) = contribution.and_then(|units| sum.checked_add(units)) else {
            return Err(SemanticBoundRefusal::Unavailable(
                SemanticBoundUnavailable::Overflow { event },
            ));
        };
        sum = next;
    }
    Ok(SemanticBound {
        tariff: AMBYTE_TARIFF_2,
        units: sum,
    })
}

/// Checks D1 to D8 and returns the read's `M`.
fn domain<F>(intent: &Value, configuration: &Value, read_type: &F) -> Result<u64, BoundDomainRule>
where
    F: Fn(&str) -> Option<ReadBytesType>,
{
    use BoundDomainRule::{
        D1ExactIntentFields, D2NoInputConstraints, D3OneNodeAtomRead, D4OneEqualityRequirement,
        D5OperandForms, D6Order, D7ResultAndBasis, D8NoGraphReads,
    };
    let fields = entries(intent).ok_or(D1ExactIntentFields)?;
    let named = |name: &str| fields.iter().any(|(key, _)| is_text(key, name));
    let recognised = fields.iter().all(|(key, _)| {
        INTENT_FIELDS
            .iter()
            .chain(std::iter::once(&SUPPLIED_BOUND))
            .any(|name| is_text(key, name))
    });
    if !recognised || !INTENT_FIELDS.iter().all(|name| named(name)) {
        return Err(D1ExactIntentFields);
    }
    let get = |name: &str| field(intent, name).ok_or(D1ExactIntentFields);

    if !matches!(get("inputConstraints")?, Value::Array(items) if items.is_empty()) {
        return Err(D2NoInputConstraints);
    }

    let [step] = array(get("steps")?).ok_or(D3OneNodeAtomRead)? else {
        return Err(D3OneNodeAtomRead);
    };
    let read = read_step(step, read_type).ok_or(D3OneNodeAtomRead)?;

    let [requirement] = array(get("requirements")?).ok_or(D4OneEqualityRequirement)? else {
        return Err(D4OneEqualityRequirement);
    };
    let (requirement_id, left, right) =
        equality_requirement(requirement).ok_or(D4OneEqualityRequirement)?;

    let is_read = |expr: &Value| local_id(expr) == Some(read.binding);
    let operand = |expr: &Value| is_read(expr) || input_field_depth(expr) == Some(1);
    if read.binding == INPUT_LOCAL
        || !(operand(left) && operand(right) && (is_read(left) || is_read(right)))
        || input_field_depth(read.input) != Some(1)
    {
        return Err(D5OperandForms);
    }

    let order = array(get("executionOrder")?).ok_or(D6Order)?;
    let in_order = matches!(order, [first, second]
        if is_text(first, read.id) && is_text(second, requirement_id));
    if read.id == requirement_id || !in_order {
        return Err(D6Order);
    }

    if !is_read(get("result")?) || input_field_depth(get("basis")?).is_none_or(|d| d < 1) {
        return Err(D7ResultAndBasis);
    }

    if entries(configuration).is_none() || field(configuration, "graphReads").is_some() {
        return Err(D8NoGraphReads);
    }
    Ok(read.max)
}

/// The parts of the one read step the later conditions use.
struct ReadStep<'a> {
    id: &'a str,
    binding: &'a str,
    input: &'a Value,
    max: u64,
}

/// D3: the read step's shape, intrinsic, binding type and obstruction arms.
fn read_step<'a, F>(step: &'a Value, read_type: &F) -> Option<ReadStep<'a>>
where
    F: Fn(&str) -> Option<ReadBytesType>,
{
    exact_fields(step, &READ_STEP_FIELDS)?;
    text(field(step, "effect")?)?;
    if text(field(step, "targetIntrinsic")?)? != NODE_ATOM_READ {
        return None;
    }
    let (binding, binding_type) = local_ref(field(step, "binding")?)?;
    let ReadBytesType { min: 0, max } = read_type(binding_type)? else {
        return None;
    };
    // Each arm names the obstruction coordinate the runtime reports; it is
    // not evaluated, so it carries no event only as an argument-free call.
    let failures = array(field(step, "obstructionFailures")?)?;
    let arms = entries(field(step, "obstructionArms")?)?;
    let sorted = failures
        .iter()
        .zip(failures.iter().skip(1))
        .all(|(first, second)| matches!((text(first), text(second)), (Some(a), Some(b)) if a < b));
    let listed = failures.len() == arms.len()
        && arms
            .iter()
            .all(|(key, _)| text(key).is_some_and(|key| failures.iter().any(|f| is_text(f, key))));
    if !sorted || !listed || !arms.iter().all(|(_, arm)| obstruction_arm(arm)) {
        return None;
    }
    Some(ReadStep {
        id: text(field(step, "id")?)?,
        binding,
        input: field(step, "input")?,
        max,
    })
}

/// An obstruction arm: a binder and an argument-free, type-argument-free call.
fn obstruction_arm(arm: &Value) -> bool {
    let call = |value: &Value| -> Option<()> {
        exact_fields(value, &["kind", "callee", "args", "typeArgs"])?;
        let empty = |name| array(field(value, name)?).map(<[Value]>::is_empty);
        (text(field(value, "kind")?)? == "call"
            && text(field(value, "callee")?).is_some()
            && empty("args")?
            && empty("typeArgs")?)
        .then_some(())
    };
    exact_fields(arm, &["binder", "value"]).is_some()
        && field(arm, "binder").and_then(local_ref).is_some()
        && field(arm, "value").and_then(call).is_some()
}

/// D4: one `==` comparison, terminal with an empty payload. Returns the
/// requirement's id and the two operands.
fn equality_requirement(requirement: &Value) -> Option<(&str, &Value, &Value)> {
    exact_fields(requirement, &["id", "predicate", "onFailure"])?;
    let on_failure = field(requirement, "onFailure")?;
    exact_fields(on_failure, &["kind", "reason"])?;
    let reason = field(on_failure, "reason")?;
    exact_fields(reason, &["reasonKind", "payload"])?;
    text(field(reason, "reasonKind")?)?;
    if text(field(on_failure, "kind")?)? != "terminal"
        || !entries(field(reason, "payload")?)?.is_empty()
    {
        return None;
    }
    let predicate = field(requirement, "predicate")?;
    exact_fields(predicate, &["kind", "op", "left", "right"])?;
    if text(field(predicate, "kind")?)? != "compare" || text(field(predicate, "op")?)? != "==" {
        return None;
    }
    Some((
        text(field(requirement, "id")?)?,
        field(predicate, "left")?,
        field(predicate, "right")?,
    ))
}

/// The id and type of a local reference `{ id, type, alphaName }`.
fn local_ref(reference: &Value) -> Option<(&str, &str)> {
    exact_fields(reference, &["id", "type", "alphaName"])?;
    text(field(reference, "alphaName")?)?;
    Some((
        text(field(reference, "id")?)?,
        text(field(reference, "type")?)?,
    ))
}

/// The id a `local` expression names.
fn local_id(expr: &Value) -> Option<&str> {
    exact_fields(expr, &["kind", "ref"])?;
    if text(field(expr, "kind")?)? != "local" {
        return None;
    }
    local_ref(field(expr, "ref")?).map(|(id, _)| id)
}

/// The number of field projections over the input, or `None` when `expr` is
/// not such a chain. The bare input has depth 0. A field name prices nothing
/// (tariff decision, "Invocation unpacking").
fn input_field_depth(expr: &Value) -> Option<usize> {
    let mut depth = 0usize;
    let mut current = expr;
    loop {
        if let Some(id) = local_id(current) {
            return (id == INPUT_LOCAL).then_some(depth);
        }
        exact_fields(current, &["kind", "base", "field"])?;
        if text(field(current, "kind")?)? != "field" {
            return None;
        }
        text(field(current, "field")?)?;
        depth = depth.checked_add(1)?;
        current = field(current, "base")?;
    }
}

fn entries(value: &Value) -> Option<&[(Value, Value)]> {
    match value {
        Value::Map(entries) => Some(entries),
        _ => None,
    }
}

fn array(value: &Value) -> Option<&[Value]> {
    match value {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

fn text(value: &Value) -> Option<&str> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn is_text(value: &Value, expected: &str) -> bool {
    text(value) == Some(expected)
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    entries(value)?
        .iter()
        .find(|(key, _)| is_text(key, name))
        .map(|(_, value)| value)
}

/// `Some(())` when `value` is a map with exactly these text keys.
fn exact_fields(value: &Value, names: &[&str]) -> Option<()> {
    let entries = entries(value)?;
    (entries.len() == names.len() && names.iter().all(|name| field(value, name).is_some()))
        .then_some(())
}
