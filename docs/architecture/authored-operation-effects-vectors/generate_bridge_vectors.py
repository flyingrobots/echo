# SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Independent byte vectors for the bridge Action encodings of authored-operation-effects.md.

Every expected value is computed here from the layouts written in the design
document, with a standard-library-only implementation that shares no code with
warp-core. Run: ``python3 -I generate_bridge_vectors.py > bridge-vectors.json``.
"""

from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from blake3_reference import blake3  # noqa: E402  (path set on the line above)

DOC = "docs/architecture/authored-operation-effects.md"
OFFICIAL_BLAKE3 = (
    (0, "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"),
    (1024, "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7"),
    (1025, "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444"),
    (2048, "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"),
)
Z32 = bytes(32)


def check_blake3() -> None:
    """Refuse to emit vectors unless BLAKE3 matches the official test vectors."""
    for length, expected in OFFICIAL_BLAKE3:
        if blake3(bytes(i % 251 for i in range(length))).hex() != expected:
            raise SystemExit(f"blake3_reference fails the official vector for length {length}")


def label_id(label: str) -> bytes:
    """A 32-byte vector input named by a label (an input, not an expected value)."""
    return blake3(b"bridge-vector-input:" + label.encode())


def u8(value: int) -> bytes:
    return struct.pack("<B", value)


def u32(value: int) -> bytes:
    return struct.pack("<I", value)


def u64(value: int) -> bytes:
    return struct.pack("<Q", value)


def rng(start: int, length: int) -> bytes:
    """WSC `Range` row: start then length, little-endian u64 each."""
    return u64(start) + u64(length)


def sized(row: bytes, size: int) -> bytes:
    if len(row) != size:
        raise SystemExit(f"row is {len(row)} bytes, layout says {size}")
    return row


def slot_row(cls: int, warp: bytes, local: bytes, *, edge_type: bytes = Z32, owner: int = 0, plane: int = 0) -> bytes:
    return sized(u8(cls) + u8(owner) + u8(plane) + bytes(5) + warp + local + edge_type, 104)


def read_row(slot: bytes, outcome: int, *, bucket: int = 0, read_type: bytes = Z32, subject: bytes = Z32,
             pairs: bytes = bytes(16), bucket_len: int = 0) -> bytes:
    return sized(slot + u8(outcome) + u8(bucket) + bytes(6) + read_type + subject + pairs + u64(bucket_len), 200)


def effect_row(kind: int, key_warp: bytes, key_local: bytes, *, type_id: bytes = Z32, atom_type: bytes = Z32,
               atom: bytes = bytes(16), expected: bytes = Z32, from_local: bytes = Z32, to_local: bytes = Z32,
               expected_to: bytes = Z32) -> bytes:
    body = u8(kind) + bytes(7) + key_warp + key_local + type_id + atom_type + atom + expected
    return sized(body + from_local + to_local + expected_to, 280)


def outcome_row(outcome: int, code: int, authored: bytes = Z32) -> bytes:
    return sized(u8(outcome) + u8(code) + bytes(6) + authored, 40)


def bridge_row(fields: dict[str, object]) -> bytes:
    """BridgeEntryRow, 496 bytes; fields absent from ``fields`` are zero."""
    def h(name: str) -> bytes:
        value = fields.get(name, Z32)
        if not isinstance(value, bytes):
            raise TypeError(name)
        return value

    def n(name: str) -> int:
        value = fields.get(name, 0)
        if not isinstance(value, int):
            raise TypeError(name)
        return value
    tags = bytes(n(t) for t in ("posture", "patch", "validity", "evidence", "outcome", "code")) + bytes(2)
    digests = b"".join(h(d) for d in ("proposal_id", "target_set", "write_set", "patch_digest", "read_set",
                                       "origin_basis", "dependency_set", "compared_values"))
    tail = bytes(112) + h("authored_id") + u64(0) + b"".join(u64(n(b)) for b in
                                                             ("steps", "read_bytes", "write_bytes", "allocated_bytes"))
    result = fields.get("result", bytes(16))
    if not isinstance(result, bytes):
        raise TypeError("result")
    return sized(tags + digests + tail + h("result_identity") + result, 496)


def set_digest(domain: bytes, rows: list[bytes]) -> bytes:
    return blake3(domain + u64(len(rows)) + b"".join(rows))


def read_set_digest(rows: list[bytes], pairs: list[bytes]) -> bytes:
    return blake3(b"echo.bridge.read-set.v2\0" + u64(len(rows)) + b"".join(rows) + u64(len(pairs)) + b"".join(pairs))


def lp(data: bytes) -> bytes:
    return u64(len(data)) + data


def pad8(data: bytes) -> bytes:
    return data + bytes(-len(data) % 8)


def hx(data: bytes) -> str:
    return data.hex()


SRC_DOC = f"computed by this generator from the layout in {DOC}"
SRC_RECEIPT = ("computed by this generator from the receipt digest recipe of warp-core receipt.rs "
               "compute_tick_receipt_digest at 53c78e8a, re-implemented here; not from the production encoder")
SRC_V1 = ("computed by this generator from the :v1 recipes of echo_operation.rs action_batch_rewrites_digest and "
          "action_batch_composition_digest_from_parts at 53c78e8a, re-implemented here")
SRC_SCOPE = "computed by this generator from engine_impl.rs scope_hash (v0) at 53c78e8a and Decision 1 of " + DOC


def slot_key(row: bytes) -> tuple[int, bytes, bytes, bytes, int, int]:
    """Sort key of a SlotRow: class, warp_id, local_id, edge_type, owner, plane."""
    return (row[0], row[8:40], row[40:72], row[72:104], row[1], row[2])


class Vectors:
    """Accumulates named vectors with their inputs and the source of each expected value."""

    def __init__(self) -> None:
        self.items: list[dict[str, object]] = []

    def add(self, name: str, inputs: dict[str, str], expected: bytes, source: str, *, digest: bool = False) -> bytes:
        entry: dict[str, object] = {"name": name, "inputs": inputs, "source": source}
        if digest:
            entry["expected_digest_hex"] = hx(expected)
        else:
            entry["expected_bytes_hex"] = hx(expected)
            entry["expected_len"] = len(expected)
            entry["expected_blake3_hex"] = hx(blake3(expected))
        self.items.append(entry)
        return expected


def scope_vectors(v: Vectors, rule_id: bytes, root_warp: bytes, invocation: bytes) -> bytes:
    scope = v.add("synthetic_scope_node_key", {"root_warp_id": hx(root_warp), "invocation_id": hx(invocation)},
                  root_warp + invocation, SRC_SCOPE)
    return v.add("synthetic_scope_hash", {"rule_id": hx(rule_id), "scope": hx(scope)},
                 blake3(rule_id + scope), SRC_SCOPE, digest=True)


def value_vectors(v: Vectors, warp: bytes, ids: dict[str, bytes], atom: bytes) -> dict[str, bytes]:
    inputs = {
        "node": {"node_type_id": hx(ids["node_type"])},
        "atom": {"atom_type_id": hx(ids["atom_type"]), "atom_bytes_hex": hx(atom)},
        "portal": {"portal_warp_id": hx(warp)},
        "edge": {"edge_type_id": hx(ids["edge_type"]), "from_local_id": hx(ids["a"]), "to_local_id": hx(ids["c"])},
    }
    out = {
        "node": blake3(b"echo.bridge.node-value.v1\0" + ids["node_type"]),
        "atom": blake3(b"echo.bridge.attachment-value.v1\0" + u8(0) + ids["atom_type"] + lp(atom)),
        "portal": blake3(b"echo.bridge.attachment-value.v1\0" + u8(1) + warp),
        "edge": blake3(b"echo.bridge.edge-value.v1\0" + ids["edge_type"] + ids["a"] + ids["c"]),
    }
    for name, value in out.items():
        v.add(f"value_digest_{name}", inputs[name], value, SRC_DOC, digest=True)
    return out


# Charges of the committed example, derived from warp-core's charging rules (line numbers at 25769c02).
# Session meter (edict_effects.rs `charge`, :331-357) carries read_bytes and write_bytes; the frame's
# shared meter carries steps and allocated_bytes (frame.rs `consumed`/`allocated_bytes`, :549-561).
OBSERVATION_STORAGE_BYTES = 128  # edict_effects.rs:71
VALUE_CELL_BYTES = 64  # edict_pure/evaluate.rs:12
EMISSION_ALLOCATION = 280  # frame.rs:70, `candidate.allocate(280)` per successful emission
# The remaining evaluator charges depend on the program's compiled expressions, which the proposal does not
# fix (it gives no program text): the address expressions of the two reads, the type validation of the read
# binding (edict_pure/evaluate.rs:626, cost by the binding's declared type), the expressions that build the
# two emitted mutation values, and the result value. They are declared inputs here, added to the
# rule-derived charges; they are the only unchecked part of these costs.
PROGRAM_EXPRESSION_STEPS = 40
PROGRAM_EXPRESSION_ALLOCATED = 1024
# Validation charges (derive/context.rs at 25769c02). The read set seeds `known` (context.rs:52-83), and a
# known slot is never charged again; a fresh node costs one step and 64 bytes, a fresh edge one step and
# 128 bytes (context.rs:113-124); an attachment already known adds no payload charge (:149-152). A bucket
# scan charges one step and 128 bytes per edge not already known (:263-270); root-warp reachability charges
# nothing (:298-300).
def validation_charges(bucket_len: int) -> dict[str, int]:
    """The committed example's validation accesses, in derive order (checks.rs:129-161)."""
    steps = read = 0
    # ReplaceAtom(a): ctx.node(a) and ctx.alpha(a), both witnessed by evaluation: no charge.
    # EnsureEdge: ctx.edge(edge) is fresh (the read set names no edge slot): 1 step, 128 bytes.
    steps, read = steps + 1, read + 128
    # EnsureEdge: endpoint(a) is known: no charge. endpoint(c) is fresh: 1 step, 64 bytes.
    steps, read = steps + 1, read + 64
    # EnsureEdge from a mutable source: bucket(a, edge_type) scans `bucket_len` unknown edges.
    steps, read = steps + bucket_len, read + 128 * bucket_len
    return {"steps": steps, "read_bytes": read, "write_bytes": 0, "allocated_bytes": 0}


def read_charges(old_atom_len: int, bucket_len: int) -> dict[str, int]:
    """The example's three witnessed reads: atom of `a` (with its node), then the range (a, edge_type)."""
    steps = read = alloc = 0
    # record_atom: node observation, node_reads.rs:105 charge(1, 64, OBSERVATION_STORAGE_BYTES)
    steps, read, alloc = steps + 1, read + 64, alloc + OBSERVATION_STORAGE_BYTES
    # record_atom: the atom, node_reads.rs:117-130 charge(1, 64 + payload, OBSERVATION_STORAGE_BYTES + payload)
    steps, read, alloc = steps + 1, read + 64 + old_atom_len, alloc + OBSERVATION_STORAGE_BYTES + old_atom_len
    # execution.rs:368-374: the copied value charges `count` steps and VALUE_CELL_BYTES + count allocation
    steps, alloc = steps + old_atom_len, alloc + VALUE_CELL_BYTES + old_atom_len
    # range read: edict_effects.rs:251 charge(1, 64, OBSERVATION_STORAGE_BYTES)
    steps, read, alloc = steps + 1, read + 64, alloc + OBSERVATION_STORAGE_BYTES
    # range read: edict_effects.rs:280-294 charge(count, 64 * count, 2 * EDGE_RECORD_STORAGE_BYTES * count + 128)
    if bucket_len != 0:
        raise ValueError("the example's witnessed bucket is empty")
    steps, read, alloc = steps + 0, read + 0, alloc + OBSERVATION_STORAGE_BYTES
    return {"steps": steps, "read_bytes": read, "write_bytes": 0, "allocated_bytes": alloc}


def emission_charges(new_atom_lens: list[int], edges: int) -> dict[str, int]:
    """mutations.rs:127-136 write bytes (atom effects 64 + len, edge effects 128); frame.rs:59-73 charges
    one step and EMISSION_ALLOCATION per emission; execution.rs:349-350 then charges the empty-map result,
    one step and VALUE_CELL_BYTES (edict_pure/evaluate.rs:149-151)."""
    count = len(new_atom_lens) + edges
    write = sum(64 + n for n in new_atom_lens) + 128 * edges
    return {"steps": 2 * count, "read_bytes": 0, "write_bytes": write,
            "allocated_bytes": (EMISSION_ALLOCATION + VALUE_CELL_BYTES) * count}


def add_costs(*parts: dict[str, int]) -> dict[str, int]:
    return {k: sum(part[k] for part in parts) for k in ("steps", "read_bytes", "write_bytes", "allocated_bytes")}


def main() -> None:
    check_blake3()
    v = Vectors()
    names = ("root_warp", "invocation", "rule_id", "node_type", "atom_type", "edge_type", "a", "c", "edge",
             "basis", "submission", "ingress", "program", "worldline", "head", "commit", "fixed_prep",
             "fixed_patch", "fixed_result", "fixed_basis", "fixed_footprint", "fixed_rule",
             "fixed_submission", "fixed_ingress", "f", "committed_patch", "mixed_tick_patch", "fixed_only_tick_patch", "other_edge", "b")
    ids = {name: label_id(name) for name in names}
    w = ids["root_warp"]
    # `a` is a mutable node, so an edge from it carries the slot id (content_address_v1::slot_edge_id).
    ids["edge"] = blake3(b"echo.bridge.slot-edge-id.v1\0" + w + ids["a"] + ids["edge_type"])
    scope_h = scope_vectors(v, ids["rule_id"], w, ids["invocation"])
    atom, result = b"version 8", b"\xa1\x62ok\xf5"
    vals = value_vectors(v, w, ids, atom)

    # The witnessed bucket (a, edge_type) is empty: no alias exists, and the proposal's EnsureEdge a -> c
    # (slot id `edge`) creates. The write set holds the edge and the range, consistent with the reads.
    v.add("edge_pair_row", {"note": "encoding only: an EdgePairRow for other_edge (a -> b); no read set uses it"},
          sized(ids["other_edge"] + ids["b"], 64), SRC_DOC)
    pairs: list[bytes] = []
    rows = sorted([
        read_row(slot_row(0, w, ids["a"]), 0, bucket=1, read_type=ids["node_type"], subject=vals["node"],
                 bucket_len=0),
        read_row(slot_row(1, w, ids["a"]), 0, read_type=ids["atom_type"], subject=vals["atom"]),
        read_row(slot_row(3, w, ids["a"], edge_type=ids["edge_type"]), 2, pairs=rng(0, 0)),
    ], key=lambda r: (slot_key(r[:104]), r[112:144]))
    for index, row in enumerate(rows):
        v.add(f"read_row_{index}", {}, row, SRC_DOC)
    read_set = v.add("read_set_digest", {}, read_set_digest(rows, pairs), SRC_DOC, digest=True)
    v.add("read_set_digest_empty", {}, read_set_digest([], []), SRC_DOC, digest=True)

    effects = [
        effect_row(2, w, ids["a"], atom_type=ids["atom_type"], atom=rng(0, len(atom)), expected=vals["atom"]),
        effect_row(3, w, ids["edge"], type_id=ids["edge_type"], from_local=ids["a"], to_local=ids["c"]),
    ]
    for index, row in enumerate(effects):
        v.add(f"effect_row_{index}", {}, row, SRC_DOC)
    blob = pad8(atom) + result
    program = {"steps": PROGRAM_EXPRESSION_STEPS, "read_bytes": 0, "write_bytes": 0,
               "allocated_bytes": PROGRAM_EXPRESSION_ALLOCATED}
    reads_cost = read_charges(len(atom), 0)
    evaluation = add_costs(reads_cost, emission_charges([len(atom)], 1), program)
    authored_evaluation = add_costs(reads_cost, program)
    header = (ids["rule_id"] + ids["invocation"] + ids["basis"] + read_set + u64(evaluation["steps"])
              + u64(evaluation["read_bytes"]) + u64(evaluation["write_bytes"]) + u64(evaluation["allocated_bytes"])
              + rng(len(pad8(atom)), len(result)) + u64(len(effects)) + u64(len(blob)))
    image = v.add("proposal_image_EBPRP001", {"costs": ", ".join(f"{k} {n}" for k, n in evaluation.items()),
                                              "declared_program_expression_steps": str(PROGRAM_EXPRESSION_STEPS),
                                              "declared_program_expression_allocated": str(PROGRAM_EXPRESSION_ALLOCATED)},
                  b"EBPRP001" + sized(header, 192) + b"".join(effects) + blob, SRC_DOC)
    proposal = v.add("proposal_identity", {}, blake3(b"echo.bridge.effect-proposal.v1\0" + image), SRC_DOC,
                     digest=True)

    targets = sorted([slot_row(1, w, ids["a"]), slot_row(2, w, ids["edge"])], key=slot_key)
    writes = sorted(targets + [slot_row(3, w, ids["a"], edge_type=ids["edge_type"])], key=slot_key)
    target_set = v.add("target_set_digest", {}, set_digest(b"echo.bridge.target-set.v1\0", targets), SRC_DOC,
                       digest=True)
    write_set = v.add("write_set_digest", {}, set_digest(b"echo.bridge.write-set.v1\0", writes), SRC_DOC,
                      digest=True)
    authored = v.add("authored_id", {"code": "BasisNotCanonical", "detail_hex": "f6"},
                     blake3(b"echo.bridge.authored-obstruction.v1\0" + ids["program"] + lp(b"BasisNotCanonical")
                            + lp(b"\xf6")), SRC_DOC, digest=True)
    result_id = v.add("result_identity", {"output_type": "link.result/v1", "result_hex": hx(result)},
                      blake3(b"echo.bridge.result.v1\0" + ids["program"] + lp(b"link.result/v1") + lp(result)),
                      SRC_DOC, digest=True)
    emit_rows_and_records(v, ids, {"scope_h": scope_h, "proposal": proposal, "target_set": target_set,
                                   "write_set": write_set, "read_set": read_set, "authored": authored,
                                   "result_id": result_id, "result": result},
                          evaluation, authored_evaluation)
    inputs = {"rule": "each named input is BLAKE3 over 'bridge-vector-input:' and its name, except edge, which is "
                      "slot_edge_id(root_warp, a, edge_type) because a is a mutable node",
              "values": {name: hx(value) for name, value in ids.items()}}
    json.dump({"generator": "generate_bridge_vectors.py", "document": DOC, "inputs": inputs,
               "vectors": v.items}, sys.stdout,
              indent=1)
    sys.stdout.write("\n")


def emit_rows_and_records(v: Vectors, ids: dict[str, bytes], ctx: dict[str, object],
                          evaluation: dict[str, int], authored_evaluation: dict[str, int]) -> None:
    """BridgeEntryRow per posture, OutcomeRow, EOACT004, EPRV0004, receipt v4/v5 and batch digests."""
    def b(name: str) -> bytes:
        value = ctx[name]
        if not isinstance(value, bytes):
            raise TypeError(name)
        return value
    # Receipt rows carry evaluation plus validation charges, with allocated_bytes from evaluation alone (doc :1449).
    validation = validation_charges(0)
    cost = add_costs(evaluation, validation)
    proposed = {"posture": 2, "proposal_id": b("proposal"), "target_set": b("target_set"),
                "read_set": b("read_set"), **cost}
    derived = {**proposed, "patch": 1, "write_set": b("write_set"), "patch_digest": ids["committed_patch"]}
    rows = {
        "D_basis_changed": {"posture": 1, "outcome": 1, "code": 0,
                            "read_set": read_set_digest([], [])},
        "G_authored": {"posture": 1, "outcome": 2, "authored_id": b("authored"), "read_set": b("read_set"),
                       **authored_evaluation},
        "K_dangling_reference": {**proposed, "outcome": 1, "code": 10},
        "L_footprint_mismatch": {**derived, "outcome": 1, "code": 11},
        "N_conflict": dict(derived),
        "O_committed": {**derived, "result_identity": b("result_id"), "result": rng(0, len(b("result")))},
    }
    layout_only = {"note": "framing only: shares the committed proposal's identity, basis and evidence, which a "
                           "deterministic validation cannot both refuse and commit; checks this posture's layout"}
    notes = {"K_dangling_reference": layout_only, "L_footprint_mismatch": layout_only}
    built = {name: v.add(f"bridge_entry_row_{name}", notes.get(name, {}), bridge_row(fields), SRC_DOC)
             for name, fields in rows.items()}
    not_bridge = v.add("bridge_entry_row_not_bridge", {}, bridge_row({}), SRC_DOC)
    outcome_for = {name: outcome_row(f.get("outcome", 0), f.get("code", 0), f.get("authored_id", Z32))
                   for name, f in rows.items()}
    for name, row in outcome_for.items():
        v.add(f"outcome_row_{name}", {}, row, SRC_DOC)
    receipt_v5 = emit_tick(v, ids, b("scope_h"), not_bridge, built["O_committed"], b("result"))
    coordinate = sized(ids["worldline"] + ids["head"] + u64(5) + u64(12) + ids["commit"] + receipt_v5 + u64(1), 152)
    v.add("decision_coordinate", {"worldline_tick_after": "5", "commit_global_tick": "12", "member_index": "1"},
          coordinate, SRC_DOC)
    prefix = b"EOACT004" + ids["submission"] + ids["ingress"]
    v.add("EOACT004_committed", {}, prefix + u8(1) + outcome_for["O_committed"] + built["O_committed"] + coordinate
          + lp(b("result")), SRC_DOC)
    framing_only = "framing only: reuses the committed Tick's decision coordinate, whose receipt binds O_committed; not a valid retained outcome"
    v.add("EOACT004_obstructed_dangling_reference", {"note": framing_only}, prefix + u8(2) + outcome_for["K_dangling_reference"]
          + built["K_dangling_reference"] + coordinate, SRC_DOC)
    v.add("EOACT004_conflict", {"blockers": "[0]", "note": framing_only}, prefix + u8(3) + outcome_for["N_conflict"] + built["N_conflict"]
          + coordinate + u64(1) + u32(0), SRC_DOC)
    emit_batch_digests(v, ids, b("proposal"), b("result_id"), b("write_set"))


def receipt_preimage(version: int, entries: list[tuple[bytes, bytes, bytes, int]],
                     attribution: list[tuple[bytes, list[int]]]) -> bytes:
    out = struct.pack("<H", version) + u64(len(entries))
    for rule_id, scope_h, scope, disposition in entries:
        out += rule_id + scope_h + scope + u8(disposition)
    out += u64(len(attribution))
    for submission, members in attribution:
        out += submission + u8(1) + u64(len(members)) + b"".join(u32(m) for m in members)
    return out


def emit_tick(v: Vectors, ids: dict[str, bytes], scope_h: bytes, fixed_row: bytes, bridge: bytes,
              result: bytes) -> bytes:
    """A two-entry bridge Tick: entry 0 a fixed applied Action, entry 1 a committed bridge Action."""
    w = ids["root_warp"]
    # The fixed Action anchors on `f`, outside the bridge's complete footprint, so the two applied entries
    # cannot conflict (attachment overlap, engine_impl.rs:3381; composition rejects a later overlapping candidate,
    # echo_operation.rs:6942, :6996). A fixed compare-and-set reads and writes its anchor's node and alpha
    # attachment (echo_operation.rs:5712); the bridge reads node a, alpha(a), range (a, edge_type), node c and
    # the edge slot, and writes alpha(a), the edge and range (a, edge_type).
    fixed_footprint = {("node", ids["f"]), ("alpha", ids["f"])}
    bridge_footprint = {("node", ids["a"]), ("alpha", ids["a"]), ("range", ids["a"]), ("node", ids["c"]),
                        ("edge", ids["edge"])}
    if fixed_footprint & bridge_footprint:
        raise SystemExit("the fixed and bridge Actions of the mixed Tick overlap")
    # Entries are in ingress order (echo_operation.rs:6866): the fixed Action is entry 0, so its ingress id
    # must sort before the bridge's.
    if not ids["fixed_ingress"] < ids["ingress"]:
        raise SystemExit("the fixed Action's ingress id must sort before the bridge Action's")
    fixed_scope = w + ids["f"]
    # scope_hash(rule_id, scope) as engine_impl.rs scope_hash: BLAKE3 over rule id, warp id, local id.
    fixed_scope_hash = blake3(ids["fixed_rule"] + fixed_scope)
    entries = [(ids["fixed_rule"], fixed_scope_hash, fixed_scope, 1),
               (ids["rule_id"], scope_h, w + ids["invocation"], 1)]
    attribution = sorted([(ids["fixed_submission"], [0]), (ids["submission"], [1])])
    v4 = receipt_preimage(4, entries, attribution)
    v.add("receipt_digest_v4_same_entries", {"note": "legacy recipe over the same entries"}, blake3(v4),
          SRC_RECEIPT, digest=True)
    table = fixed_row + bridge
    blob = result
    eprv0003_payload = label_id("eprv0003-payload") + b"opaque-EPRV0003-payload"
    record = pad8(b"EPRV0004" + eprv0003_payload) + table + lp(blob)
    v.add("EPRV0004_record", {"eprv0003_payload_hex": hx(eprv0003_payload),
                              "note": "framing only: the EPRV0003 payload is a placeholder, not an encoded "
                                      "provenance entry, so the existing decoder refuses it "
                                      "(provenance_codec.rs:163); this checks the EPRV0004 wrapper layout"},
          record, SRC_DOC)
    v5 = receipt_preimage(5, entries, attribution) + table + lp(blob)
    v.add("receipt_digest_v5_preimage", {}, v5, SRC_DOC + "; v4 part per " + SRC_RECEIPT)
    return v.add("receipt_digest_v5", {}, blake3(v5), SRC_DOC, digest=True)


def emit_batch_digests(v: Vectors, ids: dict[str, bytes], proposal: bytes, result_id: bytes,
                       write_set: bytes) -> None:
    fixed = [ids["fixed_prep"], ids["fixed_patch"], ids["fixed_result"], ids["fixed_basis"], ids["fixed_footprint"]]
    bridge = [proposal, ids["committed_patch"], result_id, ids["basis"], write_set]
    # Composite patch digests are opaque inputs, one per Tick: the mixed Tick's composite patch is not the
    # bridge member's candidate patch, and a Tick in which the bridge member did not apply has neither.
    patch = ids["mixed_tick_patch"]
    fixed_only_patch = ids["fixed_only_tick_patch"]
    v.add("rewrites_v1_fixed_only", {}, blake3(b"echo:operation-action-batch-rewrites:v1\0" + u64(1) + fixed[0]),
          SRC_V1, digest=True)
    v.add("composition_v1_fixed_only", {}, blake3(b"echo:operation-action-batch-composition:v1\0" + fixed_only_patch + u64(1)
                                                  + b"".join(fixed)), SRC_V1, digest=True)
    v.add("rewrites_v2_mixed", {}, blake3(b"echo:operation-action-batch-rewrites:v2\0" + u64(2) + u8(1) + fixed[0]
                                          + u8(2) + bridge[0]), SRC_DOC, digest=True)
    v.add("composition_v2_mixed", {}, blake3(b"echo:operation-action-batch-composition:v2\0" + patch + u64(2)
                                             + u8(1) + b"".join(fixed) + u8(2) + b"".join(bridge)), SRC_DOC,
          digest=True)
    v.add("rewrites_v2_bridge_tick_fixed_member_only", {"note": "bridge obstructed; only the fixed member applied"},
          blake3(b"echo:operation-action-batch-rewrites:v2\0" + u64(1) + u8(1) + fixed[0]), SRC_DOC, digest=True)
    v.add("composition_v2_bridge_tick_fixed_member_only", {},
          blake3(b"echo:operation-action-batch-composition:v2\0" + fixed_only_patch + u64(1) + u8(1) + b"".join(fixed)),
          SRC_DOC, digest=True)


if __name__ == "__main__":
    main()
