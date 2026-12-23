"""Candidate 1: straightforward Python 3 standard-library evaluator for Axio M0.2."""

from __future__ import annotations

import hashlib
import json
import math
import sys
import time
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, cast

import jcs

if TYPE_CHECKING:
    from typing import TypeGuard

INPUT_SCHEMA = "axio.m0.2.input/1"
RECEIPT_SCHEMA = "axio.m0.2.receipt/1"
ERROR_SCHEMA = "axio.m0.2.error/1"
EVALUATOR_SEMANTICS = "axio.m0.2.eval/1"
MAX_INPUT_BYTES = 16 * 1024 * 1024

POSITIVE_OUTCOMES = frozenset({"success", "approved"})
NEGATIVE_OUTCOMES = frozenset({"failure", "changes_requested"})


@dataclass(frozen=True, slots=True)
class Subject:
    """Exact pull-request subject evaluated by the policy."""

    id: str
    repository: str
    pull_request: str
    target: str
    base: str
    head: str
    integration: str


@dataclass(frozen=True, slots=True)
class Context:
    """Explicit evaluation clock, freshness window, and trust configuration."""

    evaluation_tick: int
    window_start_tick: int
    window_end_tick: int
    trusted_producers: Mapping[str, frozenset[str]]
    trusted_grant_issuers: frozenset[str]


@dataclass(frozen=True, slots=True)
class PolicyDependency:
    """Directed obligation dependency edge (from_id requires to_id)."""

    from_id: str
    to_id: str


@dataclass(frozen=True, slots=True)
class Policy:
    """Authoritative policy rules for one evaluation."""

    id: str
    semantics: str
    required: tuple[str, ...]
    dependencies: tuple[PolicyDependency, ...]
    exception_allowed: frozenset[str]


@dataclass(frozen=True, slots=True)
class Observation:
    """Single producer observation record with oracle-free fields."""

    identity: str
    obligation: str
    producer: str
    repository: str
    pull_request: str
    target: str
    base: str
    head: str
    integration: str
    attempt: int
    tick: int
    collection: str
    outcome: str

    def semantic_payload(self) -> tuple[object, ...]:
        """Return all semantic fields used to detect conflicting duplicate identities."""
        return (
            self.obligation,
            self.producer,
            self.repository,
            self.pull_request,
            self.target,
            self.base,
            self.head,
            self.integration,
            self.attempt,
            self.tick,
            self.collection,
            self.outcome,
        )


@dataclass(frozen=True, slots=True)
class Grant:
    """Optional exception grant excusing one failed obligation."""

    issuer: str
    policy: str
    subject: str
    obligation: str
    first_tick: int
    last_tick: int
    reason: str
    remediation: str


@dataclass(frozen=True, slots=True)
class CandidateInput:
    """Validated axio.m0.2.input/1 evaluation request."""

    subject: Subject
    context: Context
    policy: Policy
    observations: tuple[Observation, ...]
    grant: Grant | None


def _reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON object key: {key!r}")
        result[key] = value
    return result


def _reject_constant(token: str) -> object:
    raise ValueError(f"non-standard JSON constant {token!r} is not allowed")


def _parse_finite_float(token: str) -> float:
    value = float(token)
    if not math.isfinite(value):
        raise ValueError(f"non-finite JSON number {token!r} is not allowed")
    return value


def load_json_bytes(raw: bytes) -> object:
    """Strictly decode bounded UTF-8 JSON bytes, rejecting duplicate keys and non-finite numbers."""
    if len(raw) > MAX_INPUT_BYTES:
        raise ValueError(f"input exceeds maximum size of {MAX_INPUT_BYTES} bytes")
    return json.loads(
        raw.decode("utf-8"),
        object_pairs_hook=_reject_duplicate_keys,
        parse_constant=_reject_constant,
        parse_float=_parse_finite_float,
    )


def _is_array(value: object) -> TypeGuard[list[object]]:
    return isinstance(value, list)


def _is_string_array(value: object) -> TypeGuard[list[str]]:
    return _is_array(value) and all(isinstance(item, str) for item in value)


def _require_mapping(value: object, label: str) -> dict[str, object]:
    if not isinstance(value, Mapping):
        raise TypeError(f"{label} must be a JSON object")
    validated: dict[str, object] = {}
    # No assumptions about keys or values precede the key check.
    for key, item in cast(Mapping[object, object], value).items():
        if not isinstance(key, str):
            raise TypeError(f"{label} keys must be strings")
        validated[key] = item
    return validated


def _require_str(mapping: Mapping[str, object], key: str, label: str) -> str:
    if key not in mapping:
        raise ValueError(f"{label}.{key} is required")
    value = mapping[key]
    if not isinstance(value, str):
        raise TypeError(f"{label}.{key} must be a string")
    return value


def _require_int(mapping: Mapping[str, object], key: str, label: str) -> int:
    if key not in mapping:
        raise ValueError(f"{label}.{key} is required")
    value = mapping[key]
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError(f"{label}.{key} must be an integer")
    return value


def _require_str_list(
    mapping: Mapping[str, object], key: str, label: str
) -> tuple[str, ...]:
    if key not in mapping:
        raise ValueError(f"{label}.{key} is required")
    raw_list = mapping[key]
    if not _is_array(raw_list):
        raise TypeError(f"{label}.{key} must be a list of strings")
    items: list[str] = []
    for idx, item in enumerate(raw_list):
        if not isinstance(item, str):
            raise TypeError(f"{label}.{key}[{idx}] must be a string")
        items.append(item)
    return tuple(items)


def _parse_subject(raw: object) -> Subject:
    obj = _require_mapping(raw, "subject")
    return Subject(
        id=_require_str(obj, "id", "subject"),
        repository=_require_str(obj, "repository", "subject"),
        pull_request=_require_str(obj, "pull_request", "subject"),
        target=_require_str(obj, "target", "subject"),
        base=_require_str(obj, "base", "subject"),
        head=_require_str(obj, "head", "subject"),
        integration=_require_str(obj, "integration", "subject"),
    )


def _parse_context(raw: object) -> Context:
    obj = _require_mapping(raw, "context")
    raw_producers = _require_mapping(
        obj.get("trusted_producers"), "context.trusted_producers"
    )
    trusted_producers: dict[str, frozenset[str]] = {}
    for obligation_id, producers in raw_producers.items():
        if not _is_string_array(producers):
            raise ValueError(
                f"context.trusted_producers.{obligation_id} must be a list of strings"
            )
        trusted_producers[obligation_id] = frozenset(producers)
    return Context(
        evaluation_tick=_require_int(obj, "evaluation_tick", "context"),
        window_start_tick=_require_int(obj, "window_start_tick", "context"),
        window_end_tick=_require_int(obj, "window_end_tick", "context"),
        trusted_producers=trusted_producers,
        trusted_grant_issuers=frozenset(
            _require_str_list(obj, "trusted_grant_issuers", "context")
        ),
    )


def _parse_policy(raw: object) -> Policy:
    obj = _require_mapping(raw, "policy")
    raw_deps = obj.get("dependencies")
    if not _is_array(raw_deps):
        raise TypeError("policy.dependencies must be a list")
    deps: list[PolicyDependency] = []
    for idx, item in enumerate(raw_deps):
        dep_obj = _require_mapping(item, f"policy.dependencies[{idx}]")
        deps.append(
            PolicyDependency(
                from_id=_require_str(dep_obj, "from", f"policy.dependencies[{idx}]"),
                to_id=_require_str(dep_obj, "to", f"policy.dependencies[{idx}]"),
            )
        )
    return Policy(
        id=_require_str(obj, "id", "policy"),
        semantics=_require_str(obj, "semantics", "policy"),
        required=_require_str_list(obj, "required", "policy"),
        dependencies=tuple(deps),
        exception_allowed=frozenset(
            _require_str_list(obj, "exception_allowed", "policy")
        ),
    )


def _parse_observation(raw: object, index: int) -> Observation:
    label = f"observations[{index}]"
    obj = _require_mapping(raw, label)
    return Observation(
        identity=_require_str(obj, "identity", label),
        obligation=_require_str(obj, "obligation", label),
        producer=_require_str(obj, "producer", label),
        repository=_require_str(obj, "repository", label),
        pull_request=_require_str(obj, "pull_request", label),
        target=_require_str(obj, "target", label),
        base=_require_str(obj, "base", label),
        head=_require_str(obj, "head", label),
        integration=_require_str(obj, "integration", label),
        attempt=_require_int(obj, "attempt", label),
        tick=_require_int(obj, "tick", label),
        collection=_require_str(obj, "collection", label),
        outcome=_require_str(obj, "outcome", label),
    )


def _parse_grant(raw: object) -> Grant | None:
    if raw is None:
        return None
    obj = _require_mapping(raw, "grant")
    return Grant(
        issuer=_require_str(obj, "issuer", "grant"),
        policy=_require_str(obj, "policy", "grant"),
        subject=_require_str(obj, "subject", "grant"),
        obligation=_require_str(obj, "obligation", "grant"),
        first_tick=_require_int(obj, "first_tick", "grant"),
        last_tick=_require_int(obj, "last_tick", "grant"),
        reason=_require_str(obj, "reason", "grant"),
        remediation=_require_str(obj, "remediation", "grant"),
    )


def parse_input(document: object) -> CandidateInput:
    """Validate and convert a decoded JSON object into a typed CandidateInput."""
    root = _require_mapping(document, "input")
    schema = _require_str(root, "schema", "input")
    if schema != INPUT_SCHEMA:
        raise ValueError(
            f"unsupported input schema {schema!r}; expected {INPUT_SCHEMA!r}"
        )
    raw_observations = root.get("observations")
    if not _is_array(raw_observations):
        raise TypeError("input.observations must be a list")
    observations = tuple(
        _parse_observation(item, idx) for idx, item in enumerate(raw_observations)
    )
    return CandidateInput(
        subject=_parse_subject(root.get("subject")),
        context=_parse_context(root.get("context")),
        policy=_parse_policy(root.get("policy")),
        observations=observations,
        grant=_parse_grant(root.get("grant")),
    )


def _has_dependency_cycle(dependencies: tuple[PolicyDependency, ...]) -> bool:
    """Return True if the directed policy dependency graph contains any cycle."""
    adjacency: dict[str, list[str]] = {}
    nodes: set[str] = set()
    for edge in dependencies:
        adjacency.setdefault(edge.from_id, []).append(edge.to_id)
        nodes.add(edge.from_id)
        nodes.add(edge.to_id)

    # 0 = unvisited, 1 = visiting, 2 = visited
    state: dict[str, int] = {}

    def dfs(node: str) -> bool:
        state[node] = 1
        for neighbor in adjacency.get(node, ()):
            neighbor_state = state.get(neighbor, 0)
            if neighbor_state == 1:
                return True
            if neighbor_state == 0 and dfs(neighbor):
                return True
        state[node] = 2
        return False

    return any(state.get(node, 0) == 0 and dfs(node) for node in sorted(nodes))


def _has_conflicting_duplicate_identity(observations: tuple[Observation, ...]) -> bool:
    """Return True if any observation identity is reused with a conflicting payload."""
    seen: dict[str, tuple[object, ...]] = {}
    for obs in observations:
        payload = obs.semantic_payload()
        previous = seen.get(obs.identity)
        if previous is None:
            seen[obs.identity] = payload
        elif previous != payload:
            return True
    return False


def _is_observation_admissible(
    obs: Observation, obligation_id: str, doc: CandidateInput
) -> bool:
    """Return True if an observation satisfies obligation, subject, trust, freshness, and completeness."""
    if obs.obligation != obligation_id:
        return False
    subject = doc.subject
    if (
        obs.repository != subject.repository
        or obs.pull_request != subject.pull_request
        or obs.target != subject.target
        or obs.base != subject.base
        or obs.head != subject.head
        or obs.integration != subject.integration
    ):
        return False
    trusted = doc.context.trusted_producers.get(obligation_id, frozenset())
    if obs.producer not in trusted:
        return False
    if not (doc.context.window_start_tick <= obs.tick <= doc.context.window_end_tick):
        return False
    return obs.collection == "complete"


def _evaluate_obligation(obligation_id: str, doc: CandidateInput) -> dict[str, object]:
    """Evaluate a single required obligation from admissible observations."""
    admissible = [
        obs
        for obs in doc.observations
        if _is_observation_admissible(obs, obligation_id, doc)
    ]
    if not admissible:
        return {
            "evidence": [],
            "id": obligation_id,
            "reason": "evidence.missing",
            "state": "unknown",
        }

    highest_attempt = max(obs.attempt for obs in admissible)
    latest = [obs for obs in admissible if obs.attempt == highest_attempt]
    evidence = sorted({obs.identity for obs in latest})

    has_positive = any(obs.outcome in POSITIVE_OUTCOMES for obs in latest)
    has_negative = any(obs.outcome in NEGATIVE_OUTCOMES for obs in latest)
    has_unrecognized = any(
        obs.outcome not in POSITIVE_OUTCOMES and obs.outcome not in NEGATIVE_OUTCOMES
        for obs in latest
    )

    if has_positive and has_negative:
        state = "unknown"
        reason = "evidence.contradiction"
    elif has_unrecognized:
        state = "unknown"
        reason = "evidence.missing"
    elif has_positive:
        state = "met"
        reason = "evidence.satisfied"
    else:
        state = "failed"
        reason = "evidence.failed"

    return {
        "evidence": evidence,
        "id": obligation_id,
        "reason": reason,
        "state": state,
    }


def _evaluate_exception(
    doc: CandidateInput,
    obligations: list[dict[str, object]],
    ordinary_eligibility: bool,
) -> tuple[dict[str, object] | None, bool]:
    """Check whether an authorized exception grant establishes effective eligibility."""
    if ordinary_eligibility or doc.grant is None:
        return None, ordinary_eligibility

    grant = doc.grant
    if grant.issuer not in doc.context.trusted_grant_issuers:
        return None, False
    if grant.policy != doc.policy.id or grant.subject != doc.subject.id:
        return None, False
    if grant.obligation not in doc.policy.exception_allowed:
        return None, False
    if not (grant.first_tick <= doc.context.evaluation_tick <= grant.last_tick):
        return None, False

    target = next((ob for ob in obligations if ob["id"] == grant.obligation), None)
    if target is None or target["state"] != "failed":
        return None, False

    exception_obj: dict[str, object] = {
        "grant_issuer": grant.issuer,
        "obligation": grant.obligation,
        "original_state": "failed",
        "reason": grant.reason,
        "remediation": grant.remediation,
        "validity_interval": [grant.first_tick, grant.last_tick],
    }
    effective = all(
        ob["state"] == "met" or ob["id"] == grant.obligation for ob in obligations
    )
    return exception_obj, effective


def _make_error(
    doc: CandidateInput,
    *,
    error_category: str,
    reason: str,
) -> dict[str, object]:
    """Construct a canonical axio.m0.2.error/1 payload."""
    return {
        "error_category": error_category,
        "evaluator_semantics": EVALUATOR_SEMANTICS,
        "policy_id": doc.policy.id,
        "reason": reason,
        "result_kind": "evaluation_error",
        "schema": ERROR_SCHEMA,
        "subject_id": doc.subject.id,
    }


def evaluate_parsed(doc: CandidateInput) -> tuple[int, dict[str, object]]:
    """Evaluate a validated CandidateInput and return (exit_code, result_object)."""
    if doc.policy.semantics != "baseline":
        return 1, _make_error(
            doc,
            error_category="unsupported-semantics",
            reason="policy.unsupported_semantics",
        )
    if _has_dependency_cycle(doc.policy.dependencies):
        return 1, _make_error(
            doc,
            error_category="invalid-policy",
            reason="policy.dependency_cycle",
        )
    if _has_conflicting_duplicate_identity(doc.observations):
        return 1, _make_error(
            doc,
            error_category="duplicate-identity",
            reason="evidence.duplicate_identity",
        )

    obligations = [
        _evaluate_obligation(obligation_id, doc)
        for obligation_id in sorted(set(doc.policy.required))
    ]
    ordinary_eligibility = all(ob["state"] == "met" for ob in obligations)
    exception_obj, effective_eligibility = _evaluate_exception(
        doc, obligations, ordinary_eligibility
    )

    receipt: dict[str, object] = {
        "effective_eligibility": effective_eligibility,
        "evaluator_semantics": EVALUATOR_SEMANTICS,
        "exception": exception_obj,
        "obligations": obligations,
        "ordinary_eligibility": ordinary_eligibility,
        "policy_id": doc.policy.id,
        "result_kind": "receipt",
        "schema": RECEIPT_SCHEMA,
        "subject_id": doc.subject.id,
    }
    return 0, receipt


def evaluate_document(document: object) -> tuple[int, dict[str, object]]:
    """Evaluate a decoded axio.m0.2.input/1 document and return (exit_code, result_object)."""
    return evaluate_parsed(parse_input(document))


def _obligation_map(receipt: dict[str, object]) -> dict[str, dict[str, object]]:
    raw_obligations = receipt.get("obligations")
    if not _is_array(raw_obligations):
        raise TypeError("receipt missing obligations list")
    mapping: dict[str, dict[str, object]] = {}
    for entry in raw_obligations:
        if isinstance(entry, dict):
            # evaluate_parsed constructs each obligation with string keys.
            obligation = cast(dict[str, object], entry)
            identifier = obligation.get("id")
            if isinstance(identifier, str):
                mapping[identifier] = obligation
    return mapping


def diff_policies(from_document: object, to_document: object) -> dict[str, object]:
    """Compare two input documents under counterfactual policies without mutating inputs."""
    from_code, from_result = evaluate_document(from_document)
    if from_code != 0:
        raise ValueError(
            f"from_input evaluation error: {from_result.get('error_category')}"
        )
    to_code, to_result = evaluate_document(to_document)
    if to_code != 0:
        raise ValueError(
            f"to_input evaluation error: {to_result.get('error_category')}"
        )

    from_obs = _obligation_map(from_result)
    to_obs = _obligation_map(to_result)
    from_ids = set(from_obs)
    to_ids = set(to_obs)

    added = sorted(to_ids - from_ids)
    removed = sorted(from_ids - to_ids)
    changed = [
        {
            "from_state": from_obs[ob_id]["state"],
            "id": ob_id,
            "to_state": to_obs[ob_id]["state"],
        }
        for ob_id in sorted(from_ids & to_ids)
        if from_obs[ob_id]["state"] != to_obs[ob_id]["state"]
    ]
    missing_evidence = sorted(
        ob_id
        for ob_id, entry in to_obs.items()
        if entry.get("state") == "unknown" and entry.get("reason") == "evidence.missing"
    )

    return {
        "added_obligations": added,
        "changed_obligations": changed,
        "from_effective_eligibility": from_result["effective_eligibility"],
        "missing_evidence": missing_evidence,
        "removed_obligations": removed,
        "to_effective_eligibility": to_result["effective_eligibility"],
    }


def _cmd_evaluate(input_path: Path) -> int:
    raw = input_path.read_bytes()
    code, result = evaluate_document(load_json_bytes(raw))
    sys.stdout.buffer.write(jcs.canonicalize_bytes(result))
    return code


def _cmd_verify(input_path: Path, receipt_path: Path) -> int:
    raw_input = input_path.read_bytes()
    expected_bytes = receipt_path.read_bytes()
    _, result = evaluate_document(load_json_bytes(raw_input))
    actual_bytes = jcs.canonicalize_bytes(result)
    matched = actual_bytes == expected_bytes
    report = {
        "actual_sha256": hashlib.sha256(actual_bytes).hexdigest(),
        "expected_sha256": hashlib.sha256(expected_bytes).hexdigest(),
        "match": matched,
    }
    sys.stdout.buffer.write(jcs.canonicalize_bytes(report))
    return 0 if matched else 1


def _cmd_diff_policy(from_path: Path, to_path: Path) -> int:
    from_doc = load_json_bytes(from_path.read_bytes())
    to_doc = load_json_bytes(to_path.read_bytes())
    diff = diff_policies(from_doc, to_doc)
    sys.stdout.buffer.write(jcs.canonicalize_bytes(diff))
    return 0


def _cmd_bench(input_path: Path, iterations_raw: str) -> int:
    iterations = int(iterations_raw)
    if iterations < 1:
        raise ValueError("iterations must be >= 1")
    raw_input = input_path.read_bytes()

    # Warmup pass to exclude one-time initialization overhead.
    warm_doc = parse_input(load_json_bytes(raw_input))
    _, warm_res = evaluate_parsed(warm_doc)
    expected_bytes = jcs.canonicalize_bytes(warm_res)

    t0 = time.perf_counter_ns()
    parsed_doc = warm_doc
    for _ in range(iterations):
        parsed_doc = parse_input(load_json_bytes(raw_input))
    policy_load_ns = time.perf_counter_ns() - t0

    t1 = time.perf_counter_ns()
    eval_result = warm_res
    for _ in range(iterations):
        _, eval_result = evaluate_parsed(parsed_doc)
    eval_ns = time.perf_counter_ns() - t1

    t2 = time.perf_counter_ns()
    encoded = expected_bytes
    for _ in range(iterations):
        encoded = jcs.canonicalize_bytes(eval_result)
    encode_ns = time.perf_counter_ns() - t2

    t3 = time.perf_counter_ns()
    for _ in range(iterations):
        _, replay_res = evaluate_parsed(parse_input(load_json_bytes(raw_input)))
        if jcs.canonicalize_bytes(replay_res) != encoded:
            raise RuntimeError("verification mismatch during benchmark")
    verify_ns = time.perf_counter_ns() - t3

    divisor = iterations * 1000.0
    metrics = {
        "eval_micros": round(eval_ns / divisor, 3),
        "iterations": iterations,
        "policy_load_micros": round(policy_load_ns / divisor, 3),
        "receipt_encode_micros": round(encode_ns / divisor, 3),
        "verify_micros": round(verify_ns / divisor, 3),
    }
    sys.stdout.buffer.write(jcs.canonicalize_bytes(metrics))
    return 0


def main(argv: list[str] | None = None) -> int:
    """CLI entrypoint for evaluate, verify, diff-policy, and bench subcommands."""
    args = sys.argv[1:] if argv is None else argv
    if not args:
        sys.stderr.write(
            "usage: evaluator.py <evaluate|verify|diff-policy|bench> ...\n"
        )
        return 2
    subcommand = args[0]
    try:
        if subcommand == "evaluate" and len(args) == 2:
            return _cmd_evaluate(Path(args[1]))
        if subcommand == "verify" and len(args) == 3:
            return _cmd_verify(Path(args[1]), Path(args[2]))
        if subcommand == "diff-policy" and len(args) == 3:
            return _cmd_diff_policy(Path(args[1]), Path(args[2]))
        if subcommand == "bench" and len(args) == 3:
            return _cmd_bench(Path(args[1]), args[2])
        sys.stderr.write(f"invalid arguments for subcommand {subcommand!r}\n")
        return 2
    except (OSError, ValueError, TypeError, RuntimeError) as err:
        sys.stderr.write(f"evaluator error: {err}\n")
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
