# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""A bounded failure model of the proposed WAL v2 recovery.

    python3 -B model.py verify        rebuild everything, compare with evidence/
    python3 -B model.py write         rebuild everything, write evidence/
    python3 -B model.py observations  print the raw observations as JSON

A transaction is two frames and a commit, each a record of 128 bytes. A store
is a list of segments, one named frontier, and what a repair has set aside.
Each file has two images: what a process reads, from the cache, and what is
on the disk. A process that dies leaves both. A power loss leaves the disk,
with any part of what was not synced. A sync writes the bytes that are marked
dirty. A sync that fails clears the mark and writes nothing, as Linux does.

SHA-256 stands in for the checks. No byte of Echo's format is encoded here,
and no file is written or synced to storage.

The expected decision of a case is written down where the case is built. It
never comes from `inspect` or `recover`.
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

HEAD = 40  # bytes in a record's header, its own check included
R = 128  # bytes in a record
T = 3 * R  # bytes in a transaction
ZERO = bytes(32)
STORE, OTHER_STORE = b"store--1", b"store--2"
FRAME, COMMIT = 1, 2
LAWS = ("inventory", "placement", "classification", "preservation", "ack-floor", "repeat",
        "durability", "interruption")


def h(data):
    return sha256(data).digest()


# The format of the model.


def header(kind, position, lineage=STORE):
    head = pack("<4sIQQ8s", b"WAL2", kind, position, 88, lineage)
    return head + h(head)[:8]


def record(kind, position, previous, transaction, place, mark, lineage=STORE):
    """`place` is a frame's number in its transaction, or a commit's count of
    frames. `mark` is how many commits the last published frontier covered
    when the record was written."""
    data = header(kind, position, lineage) + previous + pack("<QQQ", transaction, place, mark)
    return data + h(data)


def transaction(number, previous, mark, lineage=STORE):
    """Two frames and a commit, all chained by digest."""
    data = b""
    for place, kind in enumerate((FRAME, FRAME, COMMIT)):
        position = 3 * (number - 1) + place
        data += record(kind, position, previous, number, place, mark, lineage)
        previous = h(data[-R:])
    return data


def last(data):
    """The digest of the last record, which pins all before it."""
    return h(data[-R:])


A = transaction(1, ZERO, 0)
B = transaction(2, last(A), 1)
C = transaction(3, last(B), 2)  # written after B was published
C_GROUPED = transaction(3, last(B), 1)  # written in one group with B


def frontier(number, segment, end, digest, lineage=STORE):
    """The store, and its last durable commit: number, place and digest."""
    body = pack("<QQQ8s", number, segment, end, lineage) + digest
    return body + h(body)


EMPTY = frontier(0, 0, 0, ZERO)
AT_A = frontier(1, 0, T, last(A))
AT_B = frontier(2, 0, 2 * T, last(B))


def segment(cache, disk=None, dirty=None, entry=True):
    """`dirty` is the offset from which a sync writes the cache to the disk.
    `entry` says whether the file's name in its directory is durable."""
    return {"cache": cache, "disk": cache if disk is None else disk, "dirty": dirty, "entry": entry}


def store(segments, floor, aside=(), floor_disk=None):
    """A store. A segment given as bytes is the same in cache and on disk."""
    return {
        "segments": [segment(s) if isinstance(s, bytes) else s for s in segments],
        "floor": floor, "floor_disk": floor if floor_disk is None else floor_disk,
        "aside": list(aside),
    }


def flip(data, bit):
    changed = bytearray(data)
    changed[bit // 8] ^= 1 << (bit % 8)
    return bytes(changed)


def power_loss(state, survived=False):
    """The store after a power loss: nothing of what was unsynced is there,
    or, with `survived`, all of it is."""
    if survived:
        return store([s and s["cache"] for s in state["segments"]], state["floor"], state["aside"])
    kept = [s and s["disk"] for s in state["segments"] if s is None or s["entry"]]
    return store(kept, state["floor_disk"], state["aside"])


# Recovery, which is what the model tests. `omit` leaves a rule out, for the
# controls.

REFUSED = "REFUSE", None, None


def inspect(state, omit=()):
    """Reads a store and returns a decision, the tip it verified, and where
    an unfinished transaction begins, if there is one."""
    floor = state["floor"]
    if not state["segments"] and not floor:
        return "ABSENT", None, None
    if len(floor) != 96 or h(floor[:64]) != floor[64:] or floor[24:32] != STORE:
        return REFUSED
    bound, at_segment, at_end = unpack("<QQQ", floor[:24])
    position, commits, frames, previous = 0, 0, 0, ZERO
    tip, reached = floor, bound == 0
    begins = ends = None  # an unfinished transaction, and an incomplete record
    for number, file in enumerate(state["segments"]):
        if file is None or begins:
            return REFUSED  # a segment is missing, or follows something unfinished
        data, offset = file["cache"], 0
        while offset < len(data):
            rest = data[offset : offset + R]
            if len(rest) < R:
                # What is there has to be the start of the next record, as far
                # as that is known. Anything else is not merely unfinished.
                kinds = (FRAME, COMMIT) if frames else (FRAME,)
                known = [header(kind, position) + previous for kind in kinds]
                if not any(rest[: len(k)] == k[: len(rest)] for k in known):
                    return REFUSED
                begins, ends = begins or (number, offset), offset
                break
            kind = int.from_bytes(rest[4:8], "little")
            number_of, place, mark = unpack("<QQQ", rest[72:96])
            if kind not in (FRAME, COMMIT) or rest[:HEAD] != header(kind, position):
                return REFUSED
            if rest[HEAD:72] != previous or h(rest[:-32]) != rest[-32:]:
                return REFUSED
            if number_of != commits + 1 or place != frames or (kind == COMMIT and not frames):
                return REFUSED
            if mark > bound and "mark" not in omit:
                return REFUSED  # the frontier once reached further than it does now
            begins = begins or (number, offset)
            position, previous, offset = position + 1, h(rest), offset + R
            frames += 1
            if kind == COMMIT:
                commits, frames, begins = commits + 1, 0, None
                tip = frontier(commits, number, offset, previous)
                if commits == bound:
                    if tip != floor or (at_segment, at_end) != (number, offset):
                        return REFUSED
                    reached = True
    if not reached:
        return REFUSED
    if begins:
        if frames and "whole frames" in omit:
            return REFUSED
        return "SET-ASIDE", tip, begins
    return ("RECONCILE" if commits > bound else "OPEN"), tip, None


def changed(state, number, **values):
    files = list(state["segments"])
    files[number] = dict(files[number], **values)
    return dict(state, segments=files)


def lower(dirty, offset):
    return offset if dirty is None else min(dirty, offset)


def recover(state, omit=()):
    """Inspects, then does what the decision allows without an approval.
    Returns the decision and the store after each step."""
    action, tip, begins = inspect(state, omit)
    if tip is None:
        return action, [("nothing", state)]
    steps = []

    def did(name, new):
        steps.append((name, new))
        return new

    if begins:
        number, offset = begins
        piece = state["segments"][number]["cache"][offset:]
        if piece not in state["aside"] and "copy" not in omit:
            # Written under another name, synced, renamed, directory synced.
            state = did("copied", dict(state, aside=[*state["aside"], piece]))
        file = state["segments"][number]
        state = did("cut", changed(state, number, cache=file["cache"][:offset],
                                   dirty=lower(file["dirty"], offset)))
    # A sync that failed earlier, perhaps in another process, may have left
    # bytes in the cache that no sync will write. So they are written again.
    _, at_segment, at_end = unpack("<QQQ", state["floor"][:24])
    for number in range(at_segment, len(state["segments"])):
        file, start = state["segments"][number], at_end if number == at_segment else 0
        if len(file["cache"]) > start and "rewrite" not in omit:
            state = did("written again", changed(state, number, dirty=lower(file["dirty"], start)))
        file = state["segments"][number]
        if file["dirty"] is not None and "sync" not in omit:
            start = file["dirty"]
            disk = file["disk"][:start].ljust(start, b"\0") + file["cache"][start:]
            state = did("synced", changed(state, number, disk=disk, dirty=None))
        if not file["entry"] and "sync" not in omit:
            state = did("directory synced", changed(state, number, entry=True))
    state = did("frontier renamed", dict(state, floor=tip))
    did("frontier published", dict(state, floor_disk=tip))
    return action, steps


def recover_like_v1(state, omit=()):
    """Another wrong recovery: it trusts the stored length, takes a length
    past the end for a torn tail, cuts to the last commit and never looks at
    the frontier."""
    kept = []
    for file in state["segments"]:
        data, offset, end_of_commit = file["cache"] if file else b"", 0, 0
        while offset + 24 <= len(data):
            end = offset + HEAD + int.from_bytes(data[offset + 16 : offset + 24], "little")
            if end > len(data):
                break
            whole = data[offset:end]
            if h(whole[:-32]) != whole[-32:]:
                return "REFUSE", [("nothing", state)]
            offset = end
            if whole[4] == COMMIT:
                end_of_commit = offset
        kept.append(data[:end_of_commit])
    return "OPEN", [("cut", dict(state, segments=[segment(data) for data in kept]))]


# The cases. Each is (name, store, acknowledged history, expected decision,
# expected store after recovery).


def case(name, state, acknowledged, action, after=None):
    return name, state, acknowledged, action, state if after is None else after


def refused(name, segments, floor, acknowledged):
    return case(name, store(segments, floor), acknowledged, "REFUSE")


def one_transaction():
    """A is acknowledged. B is written, published and acknowledged."""
    yield case("nothing-was-created", store([], b""), b"", "ABSENT")
    yield case("empty-store", store([b""], EMPTY), b"", "OPEN")
    yield refused("files-without-frontier", [b""], b"", b"")
    yield refused("empty-store-of-another", [b""], frontier(0, 0, 0, ZERO, OTHER_STORE), b"")
    yield case("before-write", store([A], AT_A), A, "OPEN")
    for size in range(1, T):
        done = store([A], AT_A, [B[:size]])
        yield case(f"power-lost-after-{size}", store([A + B[:size]], AT_A), A, "SET-ASIDE", done)
        for disk in {0, size // 2}:
            yield case(f"process-died-after-{size}-disk-{disk}",
                       store([segment(A + B[:size], A + B[:disk], T + disk)], AT_A),
                       A, "SET-ASIDE", done)
    for name, tail in (
        ("noise", b"noise"),
        ("zeros", bytes(100)),
        ("damaged-start", flip(B, 70)[:100]),
        ("another-store", transaction(2, last(A), 1, OTHER_STORE)[:100]),
        ("another-parent", transaction(2, last(C), 1)[:70]),
        ("another-transaction", record(FRAME, 3, last(A), 3, 0, 1)),
        ("wrong-frame-first", record(FRAME, 3, last(A), 2, 1, 1)),
        ("commit-without-frames", record(COMMIT, 3, last(A), 2, 0, 1)),
        ("damaged-frame", flip(B[:R], 8 * 90)),
        ("damaged-frame-then-more", flip(B, 8 * 90)[: 2 * R]),
        ("frame-missing", B[R : 2 * R]),
        ("gap-in-front", bytes(R) + B[R:]),
    ):
        yield refused(f"tail-{name}", [A + tail], AT_A, A)
    for name, wrong in (
        ("other-parent", transaction(2, last(C), 1)),
        ("other-store", transaction(2, last(A), 1, OTHER_STORE)),
        ("frame-dropped", B[:R] + B[2 * R :]),
        ("count-wrong", B[: 2 * R] + record(COMMIT, 5, h(B[R : 2 * R]), 2, 3, 1)),
    ):
        yield refused(f"successor-{name}", [A + wrong], AT_A, A)


def loss_after_acknowledgement():
    """B, or B and then C in a second segment, are acknowledged. Then storage
    loses or changes something."""
    at_c = frontier(3, 1, T, last(C))
    for size in range(T):
        yield refused(f"loss-{size}", [A + B[:size]], AT_B, A + B)
        yield refused(f"last-cut-{size}", [A + B, C[:size]], at_c, A + B + C)
    for size in range(2 * T):
        yield refused(f"first-cut-{size}", [(A + B)[:size], C], at_c, A + B + C)
    for place, name in enumerate(("frame", "second-frame", "commit")):
        for bit in range(64):
            bad = A + flip(B, 8 * (place * R + 16) + bit)
            yield refused(f"{name}-length-{bit}", [bad], AT_B, A + B)
            yield refused(f"unpublished-{name}-length-{bit}", [bad], AT_A, A)
            yield refused(f"first-{name}-length-{bit}", [bad, C], at_c, A + B + C)
    other = transaction(2, last(A), 0)
    for name, segments, floor, history in (
        ("damaged-first", [flip(A, 64) + B], AT_B, A + B),
        ("damaged-digest", [A + flip(B, 8 * T - 1)], AT_B, A + B),
        ("missing-frontier", [A + B], b"", A + B),
        ("damaged-frontier", [A + B], flip(AT_B, 90), A + B),
        # Whole and consistent, but not the history the frontier names.
        ("other-history", [A + other], AT_B, A + B),
        ("other-place", [A + B], frontier(2, 0, T, last(B)), A + B),
        ("other-store-frontier", [A + B], frontier(2, 0, 2 * T, last(B), OTHER_STORE), A + B),
        ("segment-missing", [None, C], at_c, A + B + C),
        ("last-segment-missing", [A + B], at_c, A + B + C),
        ("segment-emptied", [b"", C], at_c, A + B + C),
        ("commit-missing", [A + B[: 2 * R], C], at_c, A + B + C),
        # The frontier alone went back to A. What was written after B was
        # published says so, whole or not.
        ("frontier-reverted", [A + B + C], AT_A, A + B + C),
        ("frontier-reverted-torn", [A + B + C[: R + 9]], AT_A, A + B),
        ("frontier-reverted-damaged", [A + B[: 2 * R], C], AT_A, A + B + C),
        ("unfinished-before-a-segment", [A + B[:R], b""], AT_A, A),
        ("incomplete-before-a-segment", [A + B[:9], b""], AT_A, A),
    ):
        yield refused(name, segments, floor, history)
    # A second unfinished transaction, after one was set aside.
    yield case("set-aside-again", store([A + B[: R + 7]], AT_A, [B[:9]]), A, "SET-ASIDE",
               store([A], AT_A, [B[:9], B[: R + 7]]))
    yield case("set-aside-the-same", store([A + B[:9]], AT_A, [B[:9]]), A, "SET-ASIDE",
               store([A], AT_A, [B[:9]]))


# What can happen while B, or B and C, are written. A program is a list of
# steps. It stops after any of them, by a death of the process, by a sync that
# fails, or by a power loss, after which every effect that no later step has
# synced may or may not be there.

SINGLE = "B@0 sync:0 temp sync:temp rename sync:dir ack".split()
ONE_SEGMENT = "B@0 C@0 sync:0 temp sync:temp rename sync:dir ack".split()
ROTATED = "B@0 sync:0 create:1 sync:dir C@1 sync:1 temp sync:temp rename sync:dir ack".split()
CUTS = (0, 1, HEAD, R, 2 * R + 5, T - 1, T)


def stops(program, prefix=False):
    """Every store a stop can leave. With `prefix`, a power loss keeps of the
    bytes appended to a segment only a first part."""
    rotated, grouped = "create:1" in program, any(s.startswith("C@") for s in program)
    if grouped:
        tip = frontier(3, 1, T, last(C_GROUPED)) if rotated else frontier(3, 0, 3 * T, last(C_GROUPED))
    else:
        tip = AT_B
    everything = A + B + (C_GROUPED if grouped else b"")
    second = "C@1" if rotated else "C@0"
    second_sync = "sync:1" if rotated else "sync:0"
    seen = set()

    def new(state, acknowledged):
        key = json.dumps([shown(state), len(acknowledged)])
        return key not in seen and not seen.add(key)

    def logs(b, c, there):
        if rotated:
            return [A + B[:b]] + ([C_GROUPED[:c]] if there else [])
        # A file has one length. Bytes of B that did not survive in front of
        # surviving bytes of C read as zeros.
        return [A + (B[:b] + bytes(T - b) + C_GROUPED[:c] if c else B[:b])]

    def recovered(b, c, floor, aside=()):
        """The store after recovery, from what of B and C is there."""
        kept_c = grouped and c == T
        files = logs(T if b == T else 0, T if kept_c else 0, rotated and c is not None)
        ends = {True: tip, False: AT_B if b == T else AT_A}[kept_c or (b == T and not grouped)]
        return store(files, max(floor, ends, key=lambda f: f[0]), aside)

    for stopped in range(len(program) + 1):
        done, step = program[:stopped], program[stopped - 1] if stopped else "start"

        def synced(name, sync):
            return name in done and sync in done[done.index(name) :]

        acknowledged = everything if "ack" in done else A
        renamed, there = "rename" in done, "create:1" in done
        floor_durable = synced("rename", "sync:dir")

        # The process dies. Everything written is in the cache.
        b, c = T * ("B@0" in done), T * (second in done)
        upcoming = program[stopped] if stopped < len(program) else ""
        for ending in ("died", "sync-failed") if upcoming in ("sync:0", "sync:1") else ("died",):
            for part in (0, R, T - 1):
                files = [segment(data) for data in logs(b, c, there)]
                if b and not synced("B@0", "sync:0"):
                    files[0].update(disk=A + B[:part], dirty=T)
                if rotated and c and not synced("C@1", "sync:1"):
                    files[1].update(disk=C_GROUPED[:part], dirty=0)
                if ending == "sync-failed":
                    files[int(upcoming[-1])]["dirty"] = None
                if there and not synced("create:1", "sync:dir"):
                    files[1]["entry"] = False
                floor = tip if renamed else AT_A
                state = store(files, floor, (), tip if floor_durable else AT_A)
                if new(state, acknowledged):
                    yield case(f"{stopped}-{step}-{ending}-{part}", state, acknowledged,
                               "OPEN" if renamed or not b else "RECONCILE",
                               recovered(b, c if there or not rotated else None, floor))

        # The power is lost.
        def survives(name, sync):
            if name not in done:
                return (False,)
            return (True,) if synced(name, sync) else (False, True)

        def sizes(name, sync):
            if name not in done:
                return (0,)
            return (T,) if synced(name, sync) else CUTS

        temp_sizes = (0,) if "temp" not in done else (96,) if "sync:temp" in done else (0, 40, 96)
        for b, c, there, temp, moved_over in product(
            sizes("B@0", "sync:0"), sizes(second, second_sync), survives("create:1", "sync:dir"),
            temp_sizes, survives("rename", "sync:dir"),
        ):
            if rotated and c and not there or prefix and not rotated and c and b < T:
                continue
            floor = tip[:temp] if moved_over else AT_A
            state = store(logs(b, c, there), floor)
            if not new(state, acknowledged):
                continue
            aside = ()
            if len(floor) < 96:
                action = "REFUSE"
            elif moved_over:
                action = "OPEN" if b == T and c == T * grouped else "REFUSE"
            elif (c or there) and b < T:
                action = "REFUSE"  # something behind a gap
            elif b % T or c % T:
                action, aside = "SET-ASIDE", [C_GROUPED[:c] if c else B[:b]]
            else:
                action = "RECONCILE" if b else "OPEN"
            after = None if action == "REFUSE" else recovered(
                b, c if there or not rotated else None, floor, aside)
            yield case(f"{stopped}-{step}-power-{b}-{c}-{int(there)}-{len(floor)}-{int(moved_over)}",
                       state, acknowledged, action, after)


def cases():
    yield from one_transaction()
    yield from loss_after_acknowledgement()
    for label, program in (("single", SINGLE), ("group", ONE_SEGMENT), ("rotated", ROTATED)):
        for name, *rest in stops(program):
            yield (f"{label}-{name}", *rest)


# Observations, and what Axio is given of them.


def shown(state):
    return {
        "segments": [s and [s["cache"].hex(), s["disk"].hex(), s["dirty"], s["entry"]]
                     for s in state["segments"]],
        "floor": [state["floor"].hex(), state["floor_disk"].hex()],
        "aside": [a.hex() for a in state["aside"]],
    }


def log_of(state):
    return "".join(s["cache"].hex() for s in state["segments"] if s)


def observe(recovery, omit=()):
    """Runs a recovery on every case, again on what it left, again after a
    power loss, and again after an interruption at each of its steps."""
    rows = []
    for name, state, acknowledged, _, _ in cases():
        action, steps = recovery(state, omit)
        after = steps[-1][1]
        again, more = recovery(after, omit)
        interrupted = []
        for step, reached in steps[:-1]:
            for how, image in (("died", reached), ("power", power_loss(reached)),
                               ("power, all survived", power_loss(reached, True))):
                second, last_steps = recovery(image, omit)
                end = last_steps[-1][1]
                interrupted.append([step, how, second, log_of(end), [a.hex() for a in end["aside"]]])
        rows.append({
            "case": name, "acknowledged": acknowledged.hex(), "before": shown(state),
            "action": action, "after": shown(after),
            "again": again, "after_again": shown(more[-1][1]),
            "after_power_loss": shown(power_loss(after)) if action not in ("REFUSE", "ABSENT") else None,
            "interrupted": interrupted,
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
        history, end = acknowledged.hex(), shown(after)
        opened = row["action"] not in ("REFUSE", "ABSENT")
        laws["placement"] &= (row["before"], row["acknowledged"]) == (shown(state), history)
        laws["classification"] &= row["action"] == action
        # What a process reads afterwards, and what is set aside.
        for seen in (row["after"], row["after_again"]):
            laws["preservation"] &= seen["aside"] == end["aside"] and (
                [s and s[0] for s in seen["segments"]] == [s and s[0] for s in end["segments"]]
                and seen["floor"][0] == end["floor"][0])
        laws["repeat"] &= row["again"] == (action if action in ("REFUSE", "ABSENT") else "OPEN")
        if opened:
            laws["ack-floor"] &= "".join(s[0] for s in row["after"]["segments"] if s).startswith(history)
            # What was shown as settled is still there after a power loss.
            laws["durability"] &= row["after_power_loss"] == end
        # A second failure during the recovery refuses nothing, loses nothing
        # that was acknowledged, invents nothing, and drops no tail that was
        # on the disk.
        tails = [a for a in end["aside"] if any(s and s[1].endswith(a) for s in row["before"]["segments"])]
        for _, _, second, log, aside in row["interrupted"]:
            laws["interruption"] &= (
                second not in ("REFUSE", "ABSENT") and log.startswith(history)
                and log_of(after).startswith(log) and all(a in aside for a in tails))
    head = sha256(raw(rows)).hexdigest()
    identity = {
        "repository": "flyingrobots/echo", "pull_request": "synthetic", "target": "wal-v2",
        "base": "plan-4", "head": head, "integration": "model-4",
    }
    return {
        "schema": "axio.m0.2.input/1",
        "subject": dict(identity, id=head) if subject is None else subject,
        "context": {
            "evaluation_tick": 2, "window_start_tick": 0, "window_end_tick": 2,
            "trusted_producers": {law: ["adapter"] for law in laws}, "trusted_grant_issuers": [],
        },
        "policy": {
            "id": "wal-model-4", "semantics": "baseline", "required": list(laws),
            "dependencies": [], "exception_allowed": [],
        },
        "grant": None,
        "observations": [
            dict(identity, identity=f"{law}-{head}", obligation=law, producer="adapter", tick=1,
                 attempt=1, collection="complete", outcome="success" if met else "failure")
            for law, met in laws.items()
        ],
    }


# Controls. Each names, before it runs, the obligations that must not be met
# and why Axio must say so.

FAILED, MISSING = "evidence.failed", "evidence.missing"


def fails(*laws):
    return dict.fromkeys(laws, FAILED)


def wrong_recoveries():
    """Recoveries that lack one rule, run on every case."""
    yield "refuses-whole-frames", recover, ("whole frames",), fails(
        "classification", "preservation", "repeat", "interruption")
    yield "publishes-without-a-sync", recover, ("sync",), fails("durability")
    yield "trusts-a-second-sync", recover, ("rewrite",), fails("durability")
    yield "cuts-without-a-copy", recover, ("copy",), fails("preservation", "durability", "interruption")
    yield "ignores-the-mark", recover, ("mark",), fails(
        "classification", "preservation", "repeat", "durability")
    yield "like-v1", recover_like_v1, (), fails(
        "classification", "preservation", "ack-floor", "repeat", "durability")


def edited(rows, name, **changes):
    if not any(row["case"] == name for row in rows):
        raise SystemExit(f"no case is named {name}")
    return [dict(row, **changes) if row["case"] == name else row for row in rows]


def wrong_evidence(rows):
    """Correct runs whose evidence was changed in one place."""
    by_name = {row["case"]: row for row in rows}
    damaged, torn = by_name["commit-length-0"], by_name["power-lost-after-1"]
    cut = dict(damaged["before"], segments=[[A.hex(), A.hex(), None, True]])
    lowered = dict(damaged["before"], floor=[AT_A.hex()] * 2)
    yield "removed-case", adapt(rows[:-1]), fails("inventory")
    yield "repeated-case", adapt([*rows, rows[-1]]), fails("inventory")
    yield ("opened-unfinished-tail", adapt(edited(rows, "power-lost-after-1", action="OPEN")),
           fails("classification"))
    yield ("opened-without-acknowledged-commit", adapt(edited(
        rows, "loss-0", action="OPEN", after_power_loss=by_name["loss-0"]["before"])),
        fails("classification", "ack-floor"))
    yield ("refused-healthy-log", adapt(edited(rows, "single-7-ack-died-0", action="REFUSE")),
           fails("classification"))
    yield ("cut-during-refusal", adapt(edited(
        rows, "commit-length-0", after=cut, after_again=cut)), fails("preservation"))
    yield ("frontier-lowered-during-refusal", adapt(edited(
        rows, "commit-length-0", after=lowered, after_again=lowered)), fails("preservation"))
    yield ("opened-on-second-attempt", adapt(edited(rows, "commit-length-0", again="OPEN")),
           fails("repeat"))
    yield ("other-evidence", adapt(edited(rows, "commit-length-0", before=torn["before"])),
           fails("placement"))
    yield ("other-acknowledgement", adapt(edited(
        rows, "commit-length-0", acknowledged=A.hex())), fails("placement"))
    without = adapt(rows)
    without["observations"] = [o for o in without["observations"] if o["obligation"] != "ack-floor"]
    yield "missing-observation", without, {"ack-floor": MISSING}
    other = dict(adapt(rows)["subject"], head="0" * 64, id="0" * 64)
    yield "other-subject", adapt(rows, other), dict.fromkeys(LAWS, MISSING)


def judge(name, bundle, expected):
    code, receipt = evaluator.evaluate_document(bundle)
    if code:
        raise SystemExit(f"{name}: {receipt}")
    unmet = {o["id"]: o["reason"] for o in receipt["obligations"] if o["state"] != "met"}
    if unmet != expected or receipt["effective_eligibility"] is not (not expected):
        raise SystemExit(f"{name}: Axio reports {unmet}, the control expects {expected}")
    print(f"{name}: {'eligible' if not unmet else 'not eligible, ' + str(unmet)}")
    return receipt


# Orders of the same steps. A stop alone, with nothing damaged later, should
# not leave a log that recovery refuses, and an acknowledged group must be
# behind a durable frontier.


def order_faults(program, prefix=False):
    refusals = uncovered = 0
    for _, state, acknowledged, _, _ in stops(program, prefix):
        refusals += inspect(state)[0] == "REFUSE"
        uncovered += int.from_bytes(state["floor_disk"][:8], "little") * T < len(acknowledged)
    return refusals, uncovered


def moved(program, step, before):
    rest = [s for s in program if s != step]
    rest.insert(rest.index(before), step)
    return rest


ORDERS = {
    # name: (program, does a stop alone lead to a refusal, can an
    # acknowledged commit lack a durable frontier)
    "one transaction, as proposed": (SINGLE, False, False),
    "rotated, as proposed": (ROTATED, False, False),
    "one segment, storage that keeps a prefix": (ONE_SEGMENT, False, False),
    "one segment, storage that can leave a gap": (ONE_SEGMENT, True, False),
    "rotated, first segment synced last": (moved(ROTATED, "sync:0", "temp"), True, False),
    "rotated, frontier before the last segment's sync": (moved(ROTATED, "sync:1", "ack"), True, False),
    # The rename replaces the good frontier of A by a file that can be empty.
    "rotated, frontier renamed before its sync": (moved(ROTATED, "sync:temp", "ack"), True, True),
    "rotated, acknowledged before the frontier": (moved(ROTATED, "ack", "temp"), False, True),
}

# What recovery cannot see. Both open, and both have lost an acknowledged B.
LIMITS = {
    "log and frontier went back together": (store([A], AT_A), "OPEN"),
    "only the frontier went back, and the last transaction is torn":
        (store([A + B[: T - 1]], AT_A), "SET-ASIDE"),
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
    receipts = {}
    files = {
        "good-bundle.json": canonicalize_bytes(good),
        "good-receipt.json": canonicalize_bytes(judge("good", good, {})),
    }
    for name, recovery, omit, expected in wrong_recoveries():
        receipts[name] = judge(name, adapt(observe(recovery, omit)), expected)
    for name, bundle, expected in wrong_evidence(rows):
        receipts[name] = judge(name, bundle, expected)
    files["control-receipts.json"] = canonicalize_bytes(receipts)
    counts = {}
    for row in rows:
        counts[row["action"]] = counts.get(row["action"], 0) + 1
    stores = len({json.dumps(row["before"]) for row in rows})
    interruptions = sum(len(row["interrupted"]) for row in rows)
    files["observations.json"] = canonicalize_bytes({
        "cases": len(rows), "distinct_stores": stores, "interruptions": interruptions,
        "decisions": counts, "sha256": sha256(raw(rows)).hexdigest()})
    print(f"{len(rows)} cases, {stores} distinct stores, {interruptions} interruptions, {counts}")
    for name, (program, *expected) in ORDERS.items():
        refusals, uncovered = order_faults(program, "prefix" in name)
        print(f"order: {name}: {refusals} refused after a stop alone, {uncovered} acknowledged without a frontier")
        if [bool(refusals), bool(uncovered)] != expected:
            raise SystemExit(f"{name}: expected {expected}")
    for name, (state, action) in LIMITS.items():
        if inspect(state)[0] != action:
            raise SystemExit(f"the limit changed: {name}")
        print(f"limit: {name}: {action}")
    for name, content in files.items():
        path = HERE / "evidence" / name
        if argv == ["write"]:
            path.write_bytes(content)
        elif path.read_bytes() != content:
            raise SystemExit(f"{name} differs from what this run built")
    print("evidence", "written" if argv == ["write"] else "matches")


if __name__ == "__main__":
    main(sys.argv[1:])
