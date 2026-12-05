// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo's one calculation of the bound `U` of a bounded-read target IR intent.
//!
//! Ruling C008 of `docs/architecture/one-admission-path.md` ("The bound `U`:
//! computation and carriage") fixes the calculation: refuse a tariff other
//! than `ambyte-tariff/2`, then check the whole intent against the domain D1
//! to D8, then add the charged events in `executionOrder` with checked `u64`
//! arithmetic: the typed atom read's `5 + 1 × M`, the comparison's 2 and the
//! guard's 1, each as its own addition. The domain is `N >= 1` straight-line
//! reads of distinct declared atoms, each followed by its own comparison and
//! guard (flyingrobots/amblicit#411), so `U = sum(5 + M_i) + 3N`; for one
//! read this is C008's `(5 + M) + 2 + 1`.
//!
//! This crate depends only on `echo-edict-canonical`, which the lowerer, the
//! verifier and `warp-core` already depend on, so each can depend on this
//! crate without a cycle; one implementation serves all three. The lowerer
//! and verifier components link it (flyingrobots/echo#1052), so a change to
//! it changes their component bytes and needs a promotion round.
//!
//! # Input contract
//!
//! - **The calculator recomputes.** It works on an intent with or without a
//!   carried `semanticBound` and never reads one. The strict carried format,
//!   in which the field is required, is enforced by the components that
//!   decode the package and the intent; comparing a carried value with this
//!   result belongs to the lowerer, the verifier and installation (C008,
//!   Table 51 and Table 56).
//! - **`M` comes from the Core artifact.** The caller passes the Core artifact
//!   its program is pinned to, and the calculation resolves the read binding's
//!   type itself; no caller chooses `M`.
//! - **Unique keys where read.** Every map whose keys the calculation reads
//!   must have unique keys, by the canonical codec's key identity (equal
//!   canonical encodings). The canonical decoder guarantees this; a
//!   hand-built [`CanonicalValueV1`](echo_edict_canonical::CanonicalValueV1)
//!   may not, and is refused as `UnsupportedConstruct`.
//! - **Types every party resolves alike.** Under ruling V2 (C008's
//!   clarifications), a read is priced only for an unqualified name defined
//!   once, or a qualified name external to the Core, whose record is exactly
//!   `{ kind: "Bytes", max }`; every other type text is refused. The rule is
//!   on `bytes_maximum`. D3's range is enforced by the decoding consumers.
//! - **What is read.** Re-derived from every lookup on the path:
//!   - the intent's keys, and the values of `steps`, `requirements`,
//!     `executionOrder`, `result` and `basis` as far as D3 to D7 look:
//!     - each read step's keys, `id`, `effect` and `targetIntrinsic`;
//!     - its `binding` (`id`, `type`, `alphaName`) and `input`;
//!     - the keys of `obstructionArms`, each arm's keys, and each arm
//!       value's `kind`, `callee`, `args` and `typeArgs`;
//!     - each requirement's keys and `id`, its `predicate` (`kind`, `op`,
//!       `left`, `right`), and its `onFailure` (`kind`, `reason`,
//!       `reasonKind`, and whether `payload` is empty);
//!     - each expression's `kind`, `ref`, `base` and `field`;
//!   - whether `inputConstraints` is an empty array;
//!   - the configuration's keys (for `graphReads`);
//!   - the Core's keys, `coordinate`, `imports` and `types`;
//!   - for every import, its keys, its `ref`'s keys, `ref.id` (text) and the
//!     presence of `ref.digest`;
//!   - the value of `ref.digest` of every import whose `ref.id` qualifies
//!     the read type, sole or not: it must be a schema-valid
//!     `sha256-digest` (`["sha256", 32 bytes]`), checked before any
//!     comparison; same id and same digest count once; same id and different
//!     digests refuse. Other imports' digests are opaque;
//!   - the keys of `types`, and the read type's record (its keys, `kind` and
//!     `max`).
//!
//!   A repeated key is refused only in a map whose keys are read. Every other
//!   value is opaque: the carried `semanticBound`, an arm's `binder`,
//!   `obstructionFailures`, an import's `kind` and `alias`, and the digest of
//!   an import that does not qualify the read type.
//! - **Not a structural validator.** The calculation checks C008's domain and
//!   what "one node-atom read step" means structurally; full validation of the
//!   read step, such as its obstruction failure list, stays with the decoder
//!   that owns it. An intent this function accepts may still be refused by
//!   decoding.
//! - **What implementations agree on.** Two implementations agree when both
//!   compute the same tagged value, or both refuse `UnsupportedTariff`, or
//!   both report the same subreason. Which domain condition a refusal names
//!   is diagnostic. C008 fixes tariff rejection before the domain, the whole
//!   domain before arithmetic, and the read, comparison, guard order of
//!   summation; it fixes no order among D1 to D8 (ruling C013, V3).
//!   [`BoundAgreement`] is that comparison key.
//!
//! The function never reads the five execution ceilings (C008, Table 50).

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};

/// The one tariff this calculation supports (C008; C005, "The tariff that `B`
/// is counted in").
pub const AMBYTE_TARIFF_2: &str = tariff_2::IDENTIFIER;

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

pub mod tariff_2;

// The prices live in `tariff_2.rs`, the only copy in Echo; the evaluator's
// charge in `warp-core` compiles the same file.
const TARIFF_2_READ_LOOKUP: u64 = tariff_2::READ_LOOKUP;
const TARIFF_2_READ_PER_BYTE: u64 = tariff_2::READ_PER_BYTE;
const TARIFF_2_CMP: u64 = tariff_2::CMP;
const TARIFF_2_REQUIRE: u64 = tariff_2::REQUIRE;

/// The value `U` in the shape of C008 Table 55: the tariff and the units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticBound {
    /// The tariff `T` the units are counted in.
    pub tariff: &'static str,
    /// `U`, in tariff units of `T`.
    pub units: u64,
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

/// The condition of C008's domain that an intent failed. Diagnostic only:
/// when several conditions fail, which one is named is not part of the
/// contract (see [`BoundAgreement`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundDomainRule {
    /// D1: exactly the intent fields of the domain; no `pureBindings`, no
    /// `externalActionRequests`; no map read with a repeated key.
    D1ExactIntentFields,
    /// D2: `inputConstraints` is the empty array.
    D2NoInputConstraints,
    /// D3: one or more `echo.dpo@1.node-atom-read` steps of distinct input
    /// fields and distinct bindings, each of the read step's shape, bound to a type the Core artifact defines as
    /// `Bytes { min: 0, max: M }`, whose obstruction arms are argument-free
    /// calls.
    D3OneNodeAtomRead,
    /// D4: exactly one `==` requirement per read, terminal with an empty
    /// payload.
    D4OneEqualityRequirement,
    /// D5: each operand, and the read's input, is the read binding or one
    /// input field; at least one operand names the read binding.
    D5OperandForms,
    /// D6: `executionOrder` is read 1, requirement 1, read 2, requirement 2,
    /// and so on.
    D6Order,
    /// D7: the result is one of the read bindings; the basis a nonempty chain of input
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
    /// The tariff has no price for this event. Under `ambyte-tariff/2` every
    /// event the domain admits is priced, so the public function cannot
    /// return this today; the subreason exists for a tariff that omits a
    /// price.
    MissingPrice {
        /// The unpriced event.
        event: ChargedEvent,
    },
    /// The intent is outside the domain; it is never priced as zero.
    UnsupportedConstruct {
        /// A domain condition that failed; diagnostic only.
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

/// What two implementations of `U` must agree on: the value, the tariff
/// refusal, or the subreason. It drops the diagnostic detail (the domain
/// condition named, the overflowing event).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundAgreement {
    /// `U` was computed.
    Bound(SemanticBound),
    /// `UnsupportedTariff`.
    UnsupportedTariff,
    /// The subreason `Overflow`.
    Overflow,
    /// The subreason `MissingPrice`.
    MissingPrice,
    /// The subreason `UnsupportedConstruct`.
    UnsupportedConstruct,
}

impl BoundAgreement {
    /// The comparison key of one result.
    pub const fn of(result: &Result<SemanticBound, SemanticBoundRefusal>) -> Self {
        match result {
            Ok(bound) => Self::Bound(*bound),
            Err(SemanticBoundRefusal::UnsupportedTariff) => Self::UnsupportedTariff,
            Err(SemanticBoundRefusal::Unavailable(reason)) => match reason {
                SemanticBoundUnavailable::Overflow { .. } => Self::Overflow,
                SemanticBoundUnavailable::MissingPrice { .. } => Self::MissingPrice,
                SemanticBoundUnavailable::UnsupportedConstruct { .. } => Self::UnsupportedConstruct,
            },
        }
    }
}

/// A price under a tariff.
#[derive(Clone, Copy, Debug)]
enum Price {
    /// A fixed price per event.
    Fixed(u64),
    /// The typed atom read's static bound `lookup + per_byte × M`.
    Read { lookup: u64, per_byte: u64 },
}

/// A tariff: the price of each event it prices.
type PriceTable = [(ChargedEvent, Price)];

/// `ambyte-tariff/2` for the events of the domain.
const TARIFF_2: [(ChargedEvent, Price); 3] = [
    (
        ChargedEvent::TypedAtomRead,
        Price::Read {
            lookup: TARIFF_2_READ_LOOKUP,
            per_byte: TARIFF_2_READ_PER_BYTE,
        },
    ),
    (ChargedEvent::Comparison, Price::Fixed(TARIFF_2_CMP)),
    (ChargedEvent::Guard, Price::Fixed(TARIFF_2_REQUIRE)),
];

/// The events of a domain program, in the order D6 fixes.
const EVENTS: [ChargedEvent; 3] = [
    ChargedEvent::TypedAtomRead,
    ChargedEvent::Comparison,
    ChargedEvent::Guard,
];

/// The checked sum of the events under `tariff` for reads of maxima `maxima`,
/// in `executionOrder`: each read, then its comparison, then its guard.
///
/// For `N` reads this is `sum_i (a + b * M_i) + N * (cmp + guard)`, that is
/// `sum_i (5 + M_i) + 3 * N` under `ambyte-tariff/2`; for one read it is
/// C008's `(5 + M) + 2 + 1`.
fn sum_events(tariff: &PriceTable, maxima: &[u64]) -> Result<u64, SemanticBoundUnavailable> {
    let mut sum: u64 = 0;
    for max in maxima {
        for event in EVENTS {
            let price = tariff
                .iter()
                .find(|(priced, _)| *priced == event)
                .map(|(_, price)| *price)
                .ok_or(SemanticBoundUnavailable::MissingPrice { event })?;
            let contribution = match price {
                Price::Fixed(units) => Some(units),
                Price::Read { lookup, per_byte } => per_byte
                    .checked_mul(*max)
                    .and_then(|bytes| lookup.checked_add(bytes)),
            };
            sum = contribution
                .and_then(|units| sum.checked_add(units))
                .ok_or(SemanticBoundUnavailable::Overflow { event })?;
        }
    }
    Ok(sum)
}

/// Computes `U` for one bounded-read target IR intent, or refuses.
///
/// - `tariff` is the identifier `T` of the bound being checked.
/// - `intent` is the target IR intent map, with or without a carried
///   `semanticBound`, which is never read.
/// - `configuration` is the lowering configuration map; only the presence of
///   `graphReads` is read (D8).
/// - `core` is the Core artifact the program is pinned to; its `types` table
///   gives the read binding's type and so `M`.
///
/// The module documentation states the input contract and what agreement
/// between implementations means. The function has no state.
///
/// # Errors
///
/// [`SemanticBoundRefusal::UnsupportedTariff`] for any tariff but
/// [`AMBYTE_TARIFF_2`], before the domain is checked; otherwise
/// [`SemanticBoundRefusal::Unavailable`] with `UnsupportedConstruct` when the
/// input is outside D1 to D8, and `Overflow` when the checked sum leaves
/// `u64`. Under `ambyte-tariff/2` every event the domain admits is priced, so
/// `MissingPrice` is not returned today.
pub fn bounded_read_semantic_bound(
    tariff: &str,
    intent: &Value,
    configuration: &Value,
    core: &Value,
) -> Result<SemanticBound, SemanticBoundRefusal> {
    if tariff != AMBYTE_TARIFF_2 {
        return Err(SemanticBoundRefusal::UnsupportedTariff);
    }
    let unavailable = SemanticBoundRefusal::Unavailable;
    let maxima = domain(intent, configuration, core)
        .map_err(|rule| unavailable(SemanticBoundUnavailable::UnsupportedConstruct { rule }))?;
    let units = sum_events(&TARIFF_2, &maxima).map_err(unavailable)?;
    Ok(SemanticBound {
        tariff: AMBYTE_TARIFF_2,
        units,
    })
}

/// Decides membership in C008's domain D1 to D8, without a tariff and
/// without pricing (ruling C015, rules 2 and 7).
///
/// This is the one domain predicate: [`bounded_read_semantic_bound`] applies
/// the same check after its tariff check. The lowerer, the verifier, the
/// standalone decoder and installation call this to decide whether a valid
/// program without `graphReads` is inside the domain, and so whether it must
/// carry the bound (C015 rule 1). The arguments are those of
/// [`bounded_read_semantic_bound`].
///
/// # Errors
///
/// The [`BoundDomainRule`] of a condition the input fails. Which condition is
/// named when several fail is diagnostic only (ruling C013, V3).
pub fn bounded_read_domain(
    intent: &Value,
    configuration: &Value,
    core: &Value,
) -> Result<(), BoundDomainRule> {
    domain(intent, configuration, core).map(|_| ())
}

/// Checks D1 to D8 and returns each read's `M`, in `steps` order.
///
/// The domain is a straight-line sequence of `N >= 1` reads of distinct
/// declared atoms (distinct input fields, distinct bindings), each followed
/// by its own `==` requirement: read 1, requirement 1, read 2, requirement 2,
/// and so on (flyingrobots/amblicit#411). With `N = 1` it is C008's domain.
fn domain(
    intent: &Value,
    configuration: &Value,
    core: &Value,
) -> Result<Vec<u64>, BoundDomainRule> {
    use BoundDomainRule::{
        D1ExactIntentFields, D2NoInputConstraints, D3OneNodeAtomRead, D4OneEqualityRequirement,
        D5OperandForms, D6Order, D7ResultAndBasis, D8NoGraphReads,
    };
    // Every map whose keys are read goes through `keyed`, which refuses a
    // repeated key; values the calculation does not read stay opaque.
    let fields = keyed(intent).ok_or(D1ExactIntentFields)?;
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

    let steps = array(get("steps")?).ok_or(D3OneNodeAtomRead)?;
    if steps.is_empty() {
        return Err(D3OneNodeAtomRead);
    }
    let reads = steps
        .iter()
        .map(|step| read_step(step, core).ok_or(D3OneNodeAtomRead))
        .collect::<Result<Vec<_>, _>>()?;
    // Distinct declared atoms and distinct bindings: a repeated one is
    // outside the domain.
    for (at, read) in reads.iter().enumerate() {
        let atom = input_field_name(read.input).ok_or(D5OperandForms)?;
        let earlier = &reads[..at];
        if earlier.iter().any(|other| {
            other.binding == read.binding || input_field_name(other.input) == Some(atom)
        }) {
            return Err(D3OneNodeAtomRead);
        }
    }

    let requirements = array(get("requirements")?).ok_or(D4OneEqualityRequirement)?;
    if requirements.len() != reads.len() {
        return Err(D4OneEqualityRequirement);
    }
    let order = array(get("executionOrder")?).ok_or(D6Order)?;
    if order.len() != reads.len().saturating_mul(2) {
        return Err(D6Order);
    }
    // `executionOrder` is read 1, requirement 1, read 2, requirement 2, ...;
    // each entry names its step or requirement by id (as the compiler
    // resolves them), and every id names exactly one and is used once.
    let mut seen: Vec<&str> = Vec::with_capacity(order.len());
    for (first, second) in order.iter().step_by(2).zip(order.iter().skip(1).step_by(2)) {
        let (Some(read_id), Some(requirement_id)) = (text(first), text(second)) else {
            return Err(D6Order);
        };
        let mut steps = reads.iter().filter(|read| read.id == read_id);
        let (Some(read), None) = (steps.next(), steps.next()) else {
            return Err(D6Order);
        };
        let mut matching = requirements
            .iter()
            .filter(|requirement| field(requirement, "id").and_then(text) == Some(requirement_id));
        let (Some(requirement), None) = (matching.next(), matching.next()) else {
            return Err(D6Order);
        };
        if seen.contains(&read_id) || seen.contains(&requirement_id) || read_id == requirement_id {
            return Err(D6Order);
        }
        seen.extend([read_id, requirement_id]);
        let (_, left, right) = equality_requirement(requirement).ok_or(D4OneEqualityRequirement)?;
        let is_read = |expr: &Value| local_id(expr) == Some(read.binding);
        let operand = |expr: &Value| is_read(expr) || input_field_depth(expr) == Some(1);
        if read.binding == INPUT_LOCAL
            || !(operand(left) && operand(right) && (is_read(left) || is_read(right)))
            || input_field_depth(read.input) != Some(1)
        {
            return Err(D5OperandForms);
        }
    }

    let result_is_a_read =
        local_id(get("result")?).is_some_and(|id| reads.iter().any(|read| read.binding == id));
    if !result_is_a_read || input_field_depth(get("basis")?).is_none_or(|d| d < 1) {
        return Err(D7ResultAndBasis);
    }

    if keyed(configuration).is_none() || field(configuration, "graphReads").is_some() {
        return Err(D8NoGraphReads);
    }
    Ok(reads.iter().map(|read| read.max).collect())
}

/// The parts of the one read step the later conditions use.
struct ReadStep<'a> {
    id: &'a str,
    binding: &'a str,
    input: &'a Value,
    max: u64,
}

/// D3: the read step's shape, intrinsic, binding type and obstruction arms.
///
/// The shape is the read step as Echo's read decoder defines it: exactly
/// seven fields, and each obstruction arm `{ binder, value }` whose value is
/// a call with no arguments and no type arguments
/// (`crates/warp-core/src/edict_read/instructions.rs`, `read` and
/// `obstruction`). An arm only names the coordinate a failed read reports;
/// it is not evaluated, so in that form it carries no event. Any other arm
/// value is a construct the domain check does not recognise (C008, "A
/// construct the check does not recognise must be refused with
/// `UnsupportedConstruct`"). Which failures are listed, and their order, are
/// the decoder's to validate.
fn read_step<'a>(step: &'a Value, core: &Value) -> Option<ReadStep<'a>> {
    exact_fields(step, &READ_STEP_FIELDS)?;
    text(field(step, "effect")?)?;
    if text(field(step, "targetIntrinsic")?)? != NODE_ATOM_READ {
        return None;
    }
    let (binding, binding_type) = local_ref(field(step, "binding")?)?;
    let max = bytes_maximum(core, binding_type)?;
    if !keyed(field(step, "obstructionArms")?)?
        .iter()
        .all(|(key, arm)| text(key).is_some() && obstruction_arm(arm))
    {
        return None;
    }
    Some(ReadStep {
        id: text(field(step, "id")?)?,
        binding,
        input: field(step, "input")?,
        max,
    })
}

/// The intrinsic type spellings of the Core type-reference grammar
/// (Edict language specification, "Core Type Reference Identity",
/// `intrinsic-ref`). None names a table entry.
const INTRINSICS: [&str; 10] = [
    "Unit", "Bool", "I8", "I16", "I32", "I64", "U8", "U16", "U32", "U64",
];

/// The names a `named-ref` excludes besides the intrinsics. The specification
/// ("Core Type Reference Identity") says: "A `named-ref` additionally excludes
/// every intrinsic spelling, the reserved bare constructor names,
/// `anonymous.record`, and every string that begins like a reserved
/// structural constructor but fails its canonical grammar", and leaves the
/// judgment to "the Core reference classifier" (section "Semantic grammar
/// rules"). The bare constructors are those of the production
/// `structural-ref` (`String`, `Bytes`, `Record`, `Option`, `List`, `Map`,
/// `CapabilityRef`, `edict.external-action.request/v1`) and those the
/// compiler's classifier reserves (`ExternalActionRequest`, `Nominal`,
/// `Variant`; `amblicit-syntax` `core_ir.rs`, `is_named_core_type_reference`).
const RESERVED_BARE_NAMES: [&str; 12] = [
    "String",
    "Bytes",
    "Record",
    "Option",
    "List",
    "Map",
    "CapabilityRef",
    "ExternalActionRequest",
    "Nominal",
    "Variant",
    "edict.external-action.request/v1",
    "anonymous.record",
];

/// The constructor prefixes of structural references in that grammar
/// (`structural-ref`), and the bare constructor names it reserves.
const STRUCTURAL_PREFIXES: [&str; 10] = [
    "String<",
    "Bytes<",
    "Record<",
    "Option<",
    "List<",
    "Map<",
    "CapabilityRef<",
    "edict.external-action.request/v1<",
    "Nominal<",
    "Variant<",
];

/// `M` for a read binding of type text `X`, or `None`: ruling V2 on
/// flyingrobots/echo#1100, recorded in C008's clarifications.
///
/// A bound is carried only when the compiler, Echo's lowerer, Echo's runtime
/// decoder and the oracle's translator each resolve `X` to the same `Bytes`
/// definition. Let `C` be the Core's `coordinate`. Exactly two disjoint cases
/// are priced, and the record must be a map with exactly `kind` (the text
/// `Bytes`) and `max`:
///
/// 1. **Unqualified:** `X` contains no `.`; `types` defines `X` and does not
///    define `C.X`.
/// 2. **Qualified, external to `C`:** `X` is `D.N` for exactly one coordinate
///    `D` the Core imports (`imports[*].ref.id`), with `D` different from `C`
///    and `N` nonempty; `X` is an exact key of `types`. Whether `C.X` is also
///    defined does not matter: every party looks `X` up verbatim.
///
/// "Qualified by `D`" is decided from the Core alone. The type-reference
/// grammar lets a `named-ref` contain any scalar but whitespace, `<`, `>`,
/// `,`, `:` and `=`, and gives no rule for splitting it into coordinate and
/// name (specification, "Core Type Reference Identity"); it requires imported
/// named definitions to sit "below the exact digest-locked owning lawpack
/// coordinate" (same section). So `X` is qualified by `D` exactly when it
/// begins with `D.` for an imported `D`. Undecidable cases are refused: a
/// dotted `X` with no imported qualifier, and an `X` that more than one
/// imported coordinate, or both an import and `C`, could qualify. Imports
/// are compared by `ref.id`, and among those whose `ref.id` qualifies `X` by
/// `ref.digest`: several aliased imports of one coordinate at one digest
/// count once; one coordinate imported at two different digests is
/// refused, because which definition the name denotes is then not fixed by
/// the Core (fail closed).
///
/// Everything else is refused as `UnsupportedConstruct`: `X` beginning
/// `C.`, including `C.` with an empty rest, tested before any imported
/// qualifier; any intrinsic name or reserved bare constructor name; any
/// structural spelling, complete or not, inline `Bytes<…>` included; a record with `min` (even
/// 0) or any other field; an incomplete `Bytes<…`, `Option<…>` and a
/// named `Int` record, each of which one of the rules above already refuses
/// and both of Echo's decoders refuse (flyingrobots/echo#1101; the lowerer's
/// `Scope::resolve` documents each form's outcome).
///
/// D3's range `1 <= M <= 67,108,864` is not checked here. C008 D3: Echo's
/// read decoder "already limits that type to `Bytes { min: 0, max }` with
/// `1 ≤ max ≤ 67,108,864` …; D3 inherits that limit, and it is not an
/// additional check", and Table 53's vectors are "calculator-level vectors:
/// Echo's read decoder refuses every `M` above 67,108,864 as
/// `UnsupportedProgram` before any bound is computed". The decoding consumers
/// enforce the range.
fn bytes_maximum(core: &Value, coordinate: &str) -> Option<u64> {
    let x = coordinate;
    if x.is_empty()
        || INTRINSICS.contains(&x)
        || RESERVED_BARE_NAMES.contains(&x)
        || STRUCTURAL_PREFIXES
            .iter()
            .any(|prefix| x.starts_with(prefix))
        || x.chars().any(|c| c.is_whitespace() || "<>,:=".contains(c))
    {
        return None;
    }
    let module = text(field(core, "coordinate")?)?;
    let under = |qualifier: &str| {
        x.strip_prefix(qualifier)
            .and_then(|rest| rest.strip_prefix('.'))
            .is_some_and(|name| !name.is_empty())
    };
    // Every `X` beginning `C.` is refused, an empty rest included, before any
    // imported qualifier is considered: Echo's decoders strip `C.` whenever
    // it prefixes `X` and look up only the rest.
    if x.strip_prefix(module)
        .is_some_and(|rest| rest.starts_with('.'))
    {
        return None;
    }
    // The qualifying coordinates, each with the digest it is imported at.
    // Aliased imports of one resource (`core-import`'s optional `alias`) are
    // one coordinate; one coordinate imported at two digests is refused.
    let mut qualifier: Option<(&str, &[u8])> = None;
    for import in array(field(core, "imports")?)? {
        let reference = field(import, "ref")?;
        let imported = text(field(reference, "id")?)?;
        let digest = field(reference, "digest")?;
        if imported == module || !under(imported) {
            continue;
        }
        // Every qualifying import's digest must be the schema's
        // `sha256-digest`, checked first: the check is bounded, so the
        // comparison below only ever compares two 32-byte values.
        let digest = sha256_digest(digest)?;
        match qualifier {
            None => qualifier = Some((imported, digest)),
            Some((id, pinned)) if id == imported && pinned == digest => {}
            Some(_) => return None,
        }
    }
    let qualifiers = usize::from(qualifier.is_some());
    if qualifiers == 0 && x.contains('.') {
        return None;
    }
    let types = field(core, "types")?;
    // Case 1 only: the disputed local pair `T` and `C.T`. A qualified external
    // `X` is looked up verbatim by all four parties; Echo's decoders strip
    // `C.` only when it prefixes `X` (lowerer `relation/types.rs`,
    // `coordinate.strip_prefix(&prefix).unwrap_or(coordinate)`; `warp-core`
    // `edict_pure/syntax.rs`, `name.strip_prefix(self.coordinate)…`).
    if qualifiers == 0 && field(types, &format!("{module}.{x}")).is_some() {
        return None;
    }
    let record = field(types, x)?;
    exact_fields(record, &["kind", "max"])?;
    if text(field(record, "kind")?)? != "Bytes" {
        return None;
    }
    unsigned(field(record, "max")?)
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
        || !keyed(field(reason, "payload")?)?.is_empty()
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

/// The name of the one input field `expr` projects (`input.name`), or `None`
/// for any other expression. Names the declared atom a read addresses.
fn input_field_name(expr: &Value) -> Option<&str> {
    exact_fields(expr, &["kind", "base", "field"])?;
    if text(field(expr, "kind")?)? != "field" || input_field_depth(field(expr, "base")?) != Some(0)
    {
        return None;
    }
    text(field(expr, "field")?)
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

/// The 32 digest bytes of the Core schema's `sha256-digest = [ algorithm:
/// "sha256", bytes: bstr .size 32 ]`, or `None` for any other value. It
/// inspects at most two elements, never recursing.
fn sha256_digest(value: &Value) -> Option<&[u8]> {
    match array(value)? {
        [algorithm, Value::Bytes(bytes)] if is_text(algorithm, "sha256") && bytes.len() == 32 => {
            Some(bytes)
        }
        _ => None,
    }
}

fn unsigned(value: &Value) -> Option<u64> {
    match value {
        Value::Integer(number) => u64::try_from(*number).ok(),
        _ => None,
    }
}

/// The entries of a map whose keys the calculation reads, or `None` when it
/// is not a map or two of its keys are the same key by the canonical codec's
/// identity (equal `edict.canonical-cbor/v1` encodings), or a key cannot be
/// encoded. Only this map's keys are encoded, never its values, so a value
/// the calculation does not read stays opaque.
fn keyed(value: &Value) -> Option<&[(Value, Value)]> {
    let entries = entries(value)?;
    let mut keys = entries
        .iter()
        .map(|(key, _)| encode_canonical_cbor_v1(key).ok())
        .collect::<Option<Vec<_>>>()?;
    keys.sort_unstable();
    keys.windows(2)
        .all(|pair| pair[0] != pair[1])
        .then_some(entries)
}

fn is_text(value: &Value, expected: &str) -> bool {
    text(value) == Some(expected)
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    keyed(value)?
        .iter()
        .find(|(key, _)| is_text(key, name))
        .map(|(_, value)| value)
}

/// `Some(())` when `value` is a map with exactly these text keys.
fn exact_fields(value: &Value, names: &[&str]) -> Option<()> {
    let entries = keyed(value)?;
    (entries.len() == names.len() && names.iter().all(|name| field(value, name).is_some()))
        .then_some(())
}

#[cfg(test)]
mod tests {
    use super::{sum_events, ChargedEvent, Price, SemanticBoundUnavailable, TARIFF_2};

    /// `MissingPrice` through the summation path the public function uses:
    /// a tariff table without the guard's entry.
    #[test]
    fn an_unpriced_event_is_missing_price() {
        let without_guard: Vec<(ChargedEvent, Price)> = TARIFF_2
            .into_iter()
            .filter(|(event, _)| *event != ChargedEvent::Guard)
            .collect();
        assert_eq!(
            sum_events(&without_guard, &[0]),
            Err(SemanticBoundUnavailable::MissingPrice {
                event: ChargedEvent::Guard
            })
        );
        // The full table prices all three: 5 + 0, then 2, then 1 (C008 Table 53, M = 0).
        assert_eq!(sum_events(&TARIFF_2, &[0]), Ok(8));
    }
}
