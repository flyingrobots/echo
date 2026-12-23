# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""A bounded failure model of the proposed WAL v2 recovery.

    python3 -B model.py verify        rebuild everything, compare with evidence/
    python3 -B model.py write         rebuild everything, write evidence/
    python3 -B model.py observations  print the raw observations as JSON

A store is a list of segments, one named frontier and a leftover temporary
frontier. Every record has 300 bytes. SHA-256 stands in for the checks. No
byte of Echo's format is encoded here, and no file is written or synced to
storage: a crash is modelled by choosing which unsynced effects survived.

The expected decision of a case is written down where the case is built. It
never comes from `recover`.
"""

import json
import sys
from hashlib import sha256
from itertools import product
from pathlib import Path
from struct import pack, unpack

HERE = Path(__file__).resolve().parent
VENDOR = HERE / "vendor" / "axio"
sys.path.insert(0, str(VENDOR))

import evaluator  # noqa: E402
from jcs import canonicalize_bytes  # noqa: E402

N = 300  # bytes in a record
HEAD = 48  # bytes in a record's header, its own check included
ZERO = bytes(32)
LAWS = ("inventory", "placement", "classification", "preservation", "ack-floor", "repeat")


def h(data):
    return sha256(data).digest()


# The format of the model.


def record(sequence, previous, fill=None):
    body = previous + bytes([sequence if fill is None else fill]) * 188
    head = pack("<4sIQ", b"WAL2", sequence, len(body))
    return head + h(head) + body + h(head + body)


A = record(1, ZERO)
B = record(2, h(A))
C = record(3, h(B))
HISTORY = A + B + C


def frontier(sequence, segment, end, digest):
    """The last durable commit: its number, its place and its digest.

    The digest of a record covers the digest of the one before it, so this
    one digest pins the whole history up to the commit.
    """
    body = pack("<QQQ", sequence, segment, end) + digest
    return body + h(body)


EMPTY = frontier(0, 0, 0, ZERO)


def store(segments, floor, temporary=b""):
    return {"segments": list(segments), "floor": floor, "temporary": temporary}


def flip(data, bit):
    changed = bytearray(data)
    changed[bit // 8] ^= 1 << (bit % 8)
    return bytes(changed)


# Recovery, which is what the model tests.


def inspect(state):
    """Reads a store and returns a decision and the tip it verified."""
    floor = state["floor"]
    if len(floor) != 88 or h(floor[:56]) != floor[56:]:
        return "REFUSE", None
    bound, at_segment, at_end = unpack("<QQQ", floor[:24])
    sequence, previous = 0, ZERO
    tip = floor
    reached = bound == 0
    incomplete = False
    for number, data in enumerate(state["segments"]):
        if data is None:
            return "REFUSE", None  # a segment is missing between others
        offset = 0
        while offset < len(data):
            if incomplete:
                return "REFUSE", None  # something follows incomplete bytes
            rest = data[offset:]
            if len(rest) < HEAD:
                incomplete = True
                break
            magic, stored, length = unpack("<4sIQ", rest[:16])
            if h(rest[:16]) != rest[16:HEAD]:
                return "REFUSE", None
            if (magic, stored, length) != (b"WAL2", sequence + 1, 220):
                return "REFUSE", None
            if len(rest) < N:
                incomplete = True
                break
            whole = rest[:N]
            if whole[HEAD : HEAD + 32] != previous:
                return "REFUSE", None
            if h(whole[:16] + whole[HEAD:-32]) != whole[-32:]:
                return "REFUSE", None
            sequence, previous, offset = sequence + 1, h(whole), offset + N
            tip = frontier(sequence, number, offset, previous)
            if sequence == bound:
                if tip != floor or (at_segment, at_end) != (number, offset):
                    return "REFUSE", None
                reached = True
    if not reached:
        return "REFUSE", None
    if incomplete:
        return "PRESERVE", None
    return ("RECONCILE" if sequence > bound else "OPEN"), tip


def recover(state):
    """Inspects, then does what the decision allows without a separate
    approval: publish the verified tip, or nothing."""
    action, tip = inspect(state)
    if action == "RECONCILE":
        return action, dict(state, floor=tip)
    return action, state


def recover_like_v1(state):
    """A wrong recovery, for a control: it trusts the stored length, takes a
    length past the end for a torn tail, cuts the tail and never looks at
    the frontier."""
    kept = []
    for data in state["segments"]:
        data, offset = data or b"", 0
        while offset + 16 <= len(data):
            length = int.from_bytes(data[offset + 8 : offset + 16], "little")
            end = offset + HEAD + length + 32
            if end > len(data):
                break
            whole = data[offset:end]
            if h(whole[:16] + whole[HEAD:-32]) != whole[-32:]:
                return "REFUSE", state
            offset = end
        kept.append(data[:offset])
    return "OPEN", dict(state, segments=kept)


# The cases. Each is (name, store, acknowledged commits, expected decision,
# expected store after recovery).


def case(name, state, acknowledged, action, floor_after=None):
    after = state if floor_after is None else dict(state, floor=floor_after)
    return name, state, acknowledged, action, after


def single_commit():
    """One segment. A is acknowledged, B is written, published, acknowledged,
    and then lost or damaged."""
    old = frontier(1, 0, N, h(A))
    new = frontier(2, 0, 2 * N, h(B))
    yield case("empty-store", store([b""], EMPTY), 0, "OPEN")
    yield case("empty-store-without-frontier", store([b""], b""), 0, "REFUSE")
    yield case("before-write", store([A], old), 1, "OPEN")
    for size in range(1, N):
        yield case(f"partial-{size}", store([A + B[:size]], old), 1, "PRESERVE")
    for phase in ("before-sync", "sync-failed-readable", "after-sync", "rename-old"):
        yield case(phase, store([A + B], old), 1, "RECONCILE", new)
    for phase, acknowledged in (("rename-new", 1), ("dir-synced", 1), ("acknowledged", 2)):
        yield case(phase, store([A + B], new), acknowledged, "OPEN")
    for size in range(N):
        yield case(f"loss-{size}", store([A + B[:size]], new), 2, "REFUSE")
    for bit in range(64):
        bad = A + flip(B, 64 + bit)
        yield case(f"length-{bit}", store([bad], new), 2, "REFUSE")
        yield case(f"unwitnessed-length-{bit}", store([bad], old), 1, "REFUSE")
    for name, data, floor in (
        ("middle", flip(A, 64) + B, new),
        ("digest", A + flip(B, 8 * N - 1), new),
        ("missing-frontier", A + B, b""),
        ("damaged-frontier", A + B, flip(new, 80)),
        # Whole and consistent, but not the history the frontier names.
        ("other-history", A + record(2, h(A), 9), new),
        ("other-place", A + B, frontier(2, 0, N, h(B))),
        ("other-successor", A + B + record(3, h(A)), new),
    ):
        yield case(name, store([data], floor), 2, "REFUSE")


# A group of two commits, B and C, behind one publication. A program is a list
# of steps. An effect that no later step has synced may or may not survive a
# crash, each on its own.

ONE_SEGMENT = "B@0 C@0 sync:0 temp sync:temp rename sync:dir ack".split()
ROTATED = "B@0 sync:0 create:1 sync:dir C@1 sync:1 temp sync:temp rename sync:dir ack".split()
CUTS = (0, 1, HEAD, N - 1, N)


def crash_images(program):
    """Every store a crash can leave, at the start and after each step."""
    rotated = "create:1" in program
    tip = frontier(3, 1, N, h(C)) if rotated else frontier(3, 0, 3 * N, h(C))
    seen = set()
    for stopped in range(len(program) + 1):
        done = program[:stopped]

        def survives(step, sync):
            """What a crash leaves of `step`: nothing, all of it, or either."""
            if step not in done:
                return (False,)
            return (True,) if sync in done[done.index(step) :] else (False, True)

        def bytes_of(step, sync):
            if step not in done:
                return (0,)
            return (N,) if sync in done[done.index(step) :] else CUTS

        second = "C@1" if rotated else "C@0"
        for b, c, there, temp, renamed in product(
            bytes_of("B@0", "sync:0"),
            bytes_of(second, "sync:1" if rotated else "sync:0"),
            survives("create:1", "sync:dir"),
            (0, 40, 88) if "temp" in done and "sync:temp" not in done else (88 * ("temp" in done),),
            survives("rename", "sync:dir"),
        ):
            if rotated and c and not there:
                continue
            if renamed and temp < 88:
                temp_left, floor = b"", tip[:temp]
            else:
                temp_left = b"" if renamed else tip[:temp]
                floor = tip if renamed else frontier(1, 0, N, h(A))
            if rotated:
                segments = [A + B[:b]] + ([C[:c]] if there else [])
            else:
                # A file has one length. Bytes of B that did not survive in
                # front of surviving bytes of C read as zeros.
                segments = [A + (B[:b] + bytes(N - b) + C[:c] if c else B[:b])]
            key = (stopped, tuple(segments), floor, temp_left)
            if key in seen:
                continue
            seen.add(key)
            acknowledged = 3 if "ack" in done else 1
            if len(floor) < 88:
                action = "REFUSE"
            elif renamed:
                action = "OPEN" if b == c == N else "REFUSE"
            elif c and b < N:
                action = "REFUSE"  # bytes behind a gap
            elif b % N or c % N:
                action = "PRESERVE"
            else:
                action = "RECONCILE" if b else "OPEN"
            floor_after = None
            if action == "RECONCILE":
                floor_after = tip if c else frontier(2, 0, 2 * N, h(B))
            state = store(segments, floor, temp_left)
            step = program[stopped - 1] if stopped else "start"
            yield case(f"{stopped}-{step}-{b}-{c}-{len(segments)}-{len(floor)}-{len(temp_left)}-{int(renamed)}",
                       state, acknowledged, action, floor_after)


def group_commit():
    for label, program in (("group", ONE_SEGMENT), ("rotated", ROTATED)):
        for name, *rest in crash_images(program):
            yield (f"{label}-{name}", *rest)


def segments_after_acknowledgement():
    """Two segments, A and B in the first and C in the second. All three are
    acknowledged. Then storage loses or changes something."""
    first, tip = A + B, frontier(3, 1, N, h(C))
    stale = frontier(1, 0, N, h(A))
    for size in range(2 * N):
        yield case(f"first-cut-{size}", store([first[:size], C], tip), 3, "REFUSE")
    for size in range(N):
        yield case(f"last-cut-{size}", store([first, C[:size]], tip), 3, "REFUSE")
    for bit in range(64):
        bad = A + flip(B, 64 + bit)
        yield case(f"first-length-{bit}", store([bad, C], tip), 3, "REFUSE")
    for name, segments in (
        ("first-body", [A + flip(B, 8 * 100), C]),
        ("first-digest", [A + flip(B, 8 * N - 1), C]),
        ("first-missing", [None, C]),
        ("last-missing", [first]),
        ("first-emptied", [b"", C]),
    ):
        yield case(name, store(segments, tip), 3, "REFUSE")
    # With an older frontier the damage is still in front of intact records.
    yield case("first-cut-old-frontier", store([A + B[:100], C], stale), 1, "REFUSE")
    yield case("first-lost-commit-old-frontier", store([A, C], stale), 1, "REFUSE")


def cases():
    yield from single_commit()
    yield from group_commit()
    yield from segments_after_acknowledgement()


# Observations, and what Axio is given of them.


def shown(state):
    return {
        "segments": [None if s is None else s.hex() for s in state["segments"]],
        "floor": state["floor"].hex(),
        "temporary": state["temporary"].hex(),
    }


def observe(recovery):
    """Runs a recovery twice on every case, the second time on what the first
    one left."""
    rows = []
    for name, state, acknowledged, _, _ in cases():
        action, after = recovery(state)
        again, after_again = recovery(after)
        rows.append({
            "case": name, "ack": acknowledged, "before": shown(state),
            "action": action, "after": shown(after),
            "again": again, "after_again": shown(after_again),
        })
    return rows


def raw(rows):
    return json.dumps(rows, sort_keys=True, separators=(",", ":")).encode("ascii")


def adapt(rows, subject=None):
    """Compares the observations with the cases as they were built. This code
    is trusted: Axio evaluates its claims and never sees a log."""
    expected = {name: rest for name, *rest in cases()}
    laws = dict.fromkeys(LAWS, True)
    laws["inventory"] = [row["case"] for row in rows] == list(expected)
    for row in rows:
        state, acknowledged, action, after = expected[row["case"]]
        settled = "OPEN" if action == "RECONCILE" else action
        laws["placement"] &= (row["before"], row["ack"]) == (shown(state), acknowledged)
        laws["classification"] &= row["action"] == action
        laws["preservation"] &= row["after"] == row["after_again"] == shown(after)
        laws["repeat"] &= row["again"] == settled
        if row["action"] in ("OPEN", "RECONCILE"):
            kept = "".join(s or "" for s in row["after"]["segments"])
            laws["ack-floor"] &= kept.startswith(HISTORY[: acknowledged * N].hex())
    head = sha256(raw(rows)).hexdigest()
    identity = {
        "repository": "flyingrobots/echo", "pull_request": "synthetic", "target": "wal-v2",
        "base": "plan-2", "head": head, "integration": "model-2",
    }
    return {
        "schema": "axio.m0.2.input/1",
        "subject": dict(identity, id=head) if subject is None else subject,
        "context": {
            "evaluation_tick": 2, "window_start_tick": 0, "window_end_tick": 2,
            "trusted_producers": {law: ["adapter"] for law in laws}, "trusted_grant_issuers": [],
        },
        "policy": {
            "id": "wal-model-2", "semantics": "baseline", "required": list(laws),
            "dependencies": [], "exception_allowed": [],
        },
        "grant": None,
        "observations": [
            dict(identity, identity=f"{law}-{head}", obligation=law, producer="adapter", tick=1,
                 attempt=1, collection="complete", outcome="success" if met else "failure")
            for law, met in laws.items()
        ],
    }


# Controls. Each changes one thing in a correct campaign and names, before it
# runs, the obligations that must not be met, and why Axio must say so.

FAILED, MISSING = "evidence.failed", "evidence.missing"


def edited(rows, name, **changes):
    return [dict(row, **changes) if row["case"] == name else row for row in rows]


def controls(rows):
    by_name = {row["case"]: row for row in rows}
    lost, torn = by_name["length-0"], by_name["partial-1"]
    cut = dict(lost["before"], segments=[A.hex()])
    lowered = dict(lost["before"], floor=frontier(1, 0, N, h(A)).hex())

    def fails(*laws):
        return dict.fromkeys(laws, FAILED)

    yield "removed-case", adapt(rows[:-1]), fails("inventory")
    yield "repeated-case", adapt([*rows, rows[-1]]), fails("inventory")
    yield ("opened-incomplete-tail", adapt(edited(rows, "partial-1", action="OPEN")),
           fails("classification"))
    yield ("opened-without-acknowledged-commit",
           adapt(edited(rows, "loss-0", action="OPEN")), fails("classification", "ack-floor"))
    yield ("refused-healthy-log", adapt(edited(rows, "acknowledged", action="REFUSE")),
           fails("classification"))
    yield ("cut-during-refusal", adapt(edited(rows, "length-0", after=cut, after_again=cut)),
           fails("preservation"))
    yield ("frontier-lowered-during-refusal",
           adapt(edited(rows, "length-0", after=lowered, after_again=lowered)),
           fails("preservation"))
    yield ("opened-on-second-attempt", adapt(edited(rows, "length-0", again="OPEN")),
           fails("repeat"))
    yield ("other-evidence", adapt(edited(rows, "length-0", before=torn["before"])),
           fails("placement"))
    yield ("other-acknowledgement", adapt(edited(rows, "length-0", ack=1)), fails("placement"))
    without = adapt(rows)
    without["observations"] = [o for o in without["observations"] if o["obligation"] != "ack-floor"]
    yield "missing-observation", without, {"ack-floor": MISSING}
    other = dict(adapt(rows)["subject"], head="0" * 64, id="0" * 64)
    yield "other-subject", adapt(rows, other), dict.fromkeys(LAWS, MISSING)
    yield ("recovery-like-v1", adapt(observe(recover_like_v1)),
           fails("classification", "preservation", "ack-floor", "repeat"))


def judge(name, bundle, expected):
    code, receipt = evaluator.evaluate_document(bundle)
    if code:
        raise SystemExit(f"{name}: {receipt}")
    unmet = {o["id"]: o["reason"] for o in receipt["obligations"] if o["state"] != "met"}
    if unmet != expected or receipt["effective_eligibility"] is not (not expected):
        raise SystemExit(f"{name}: Axio reports {unmet}, the control expects {expected}")
    print(f"{name}: {'eligible' if not unmet else 'not eligible, ' + str(unmet)}")
    return receipt


# Wrong orders of the same steps. A crash alone, with nothing damaged later,
# must not leave a log that recovery refuses, and an acknowledged group must
# be behind a durable frontier.


def order_faults(program):
    refused = uncovered = 0
    for _, state, acknowledged, _, _ in crash_images(program):
        refused += inspect(state)[0] == "REFUSE"
        bound = int.from_bytes(state["floor"][:8], "little")
        uncovered += bound < acknowledged
    return refused, uncovered


def moved(program, step, before):
    rest = [s for s in program if s != step]
    rest.insert(rest.index(before), step)
    return rest


ORDERS = {
    # name: (program, does a crash alone lead to a refusal, can an
    # acknowledged commit lack a durable frontier)
    "rotated, as proposed": (ROTATED, False, False),
    "one segment, as proposed": (ONE_SEGMENT, True, False),  # zeros before C
    "one segment, a sync between the commits": (
        "B@0 sync:0 C@0 sync:0 temp sync:temp rename sync:dir ack".split(), False, False),
    "rotated, first segment synced last": (moved(ROTATED, "sync:0", "temp"), True, False),
    "rotated, frontier before the last segment's sync": (moved(ROTATED, "sync:1", "ack"), True, False),
    # The rename replaces the good frontier of A by a file that can be empty.
    "rotated, frontier renamed before its sync": (moved(ROTATED, "sync:temp", "ack"), True, True),
    "rotated, acknowledged before the frontier": (moved(ROTATED, "ack", "temp"), False, True),
}


def check_vendored():
    for line in (VENDOR / "SHA256SUMS").read_text().splitlines():
        digest, name = line.split()
        if sha256((VENDOR / name).read_bytes()).hexdigest() != digest:
            raise SystemExit(f"{name} is not the file taken from Axio")


def main(argv):
    if argv not in (["verify"], ["write"], ["observations"]):
        raise SystemExit(__doc__)
    check_vendored()
    rows = observe(recover)
    names = [row["case"] for row in rows]
    if len(set(names)) != len(names):
        raise SystemExit("two cases have one name")
    if argv == ["observations"]:
        print(raw(rows).decode("ascii"))
        return
    good = adapt(rows)
    files = {
        "good-bundle.json": canonicalize_bytes(good),
        "good-receipt.json": canonicalize_bytes(judge("good", good, {})),
        "control-receipts.json": canonicalize_bytes(
            {name: judge(name, bundle, expected) for name, bundle, expected in controls(rows)}),
    }
    counts = {}
    for row in rows:
        counts[row["action"]] = counts.get(row["action"], 0) + 1
    files["observations.json"] = canonicalize_bytes(
        {"cases": len(rows), "decisions": counts, "sha256": sha256(raw(rows)).hexdigest()})
    print(len(rows), "cases,", counts)
    for name, (program, *expected) in ORDERS.items():
        refused, uncovered = order_faults(program)
        print(f"order: {name}: {refused} refused after a crash alone, {uncovered} acknowledged without a frontier")
        if [bool(refused), bool(uncovered)] != expected:
            raise SystemExit(f"{name}: expected {expected}")
    # The limit: a store and its frontier rolled back together look whole.
    if inspect(store([A], frontier(1, 0, N, h(A))))[0] != "OPEN":
        raise SystemExit("the rollback control changed")
    print("limit: a consistent rollback of log and frontier opens")
    for name, content in files.items():
        path = HERE / "evidence" / name
        if argv == ["write"]:
            path.write_bytes(content)
        elif path.read_bytes() != content:
            raise SystemExit(f"{name} differs from what this run built")
    print("evidence", "written" if argv == ["write"] else "matches")


if __name__ == "__main__":
    main(sys.argv[1:])
