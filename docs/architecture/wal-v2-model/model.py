# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""A bounded failure model of the proposed WAL v2 recovery.

    python3 -B model.py verify        rebuild everything, compare with evidence/
    python3 -B model.py write         rebuild everything, write evidence/
    python3 -B model.py observations  print the raw observations as JSON

A transaction is two frames and a commit, each a record of 128 bytes. A store
is a list of segments, one named frontier, what a repair has set aside, and
its own place in a parent directory.

What a process reads and what is on the disk are kept apart, for the bytes of
a file and for its name in a directory. A process that dies leaves both. A
power loss leaves the disk, with any part of what was not synced. A sync
writes what is marked as unsynced. A sync that fails clears the mark and
writes nothing, so that repeating it succeeds and proves nothing.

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

HEAD = 48  # bytes in a record's header, its own check included
R = 128  # bytes in a record
T = 3 * R  # bytes in a transaction
FLOOR = 104  # bytes in a frontier
ZERO = bytes(32)
STORE, OTHER_STORE = b"store--1", b"store--2"
FRAME, COMMIT = 1, 2
LAWS = ("inventory", "placement", "classification", "preservation", "ack-floor", "repeat",
        "durability", "interruption")


def h(data):
    return sha256(data).digest()


# The format of the model.


def start(kind, position, lineage=STORE):
    return pack("<4sIQQ8s", b"WAL2", kind, position, R - HEAD, lineage)


def header(kind, position, mark, lineage=STORE):
    """`mark` is how many commits the last published frontier covered when the
    record was written."""
    head = start(kind, position, lineage) + pack("<Q", mark)
    return head + h(head)[:8]


def record(kind, position, previous, transaction, place, mark, lineage=STORE, content=0):
    """`place` is a frame's number in its transaction, or a commit's count of
    frames."""
    data = header(kind, position, mark, lineage) + previous + pack("<QII", transaction, place, content)
    return data + h(data)


def link(data):
    """What the next record names: the last record without its mark, which
    pins all before it."""
    return h(data[-R:][:32] + data[-R:][HEAD:-32])


def transaction(number, previous, mark, lineage=STORE, content=0):
    """Two frames and a commit, all chained by digest."""
    data = b""
    for place, kind in enumerate((FRAME, FRAME, COMMIT)):
        position = 3 * (number - 1) + place
        data += record(kind, position, previous, number, place, mark, lineage, content)
        previous = link(data)
    return data


A = transaction(1, ZERO, 0)
B = transaction(2, link(A), 1)
C = transaction(3, link(B), 2)  # written after B was published
C_GROUPED = transaction(3, link(B), 1)  # written in one group with B


CREATING, OPENED, REWRITING = 0, 1, 2


def frontier(number, segment, end, digest, lineage=STORE, phase=OPENED):
    """The store, its phase, and its last durable commit: number, place and
    digest."""
    body = pack("<QQQQ8s", phase, number, segment, end, lineage) + digest
    return body + h(body)


def in_phase(floor, phase):
    body = pack("<Q", phase) + floor[8:-32]
    return body + h(body)


UNFINISHED = frontier(0, 0, 0, ZERO, phase=CREATING)
EMPTY = frontier(0, 0, 0, ZERO)
AT_A = frontier(1, 0, T, link(A))
AT_B = frontier(2, 0, 2 * T, link(B))


def file(cache, disk=None, dirty=None, name="kept", old=None):
    """`disk` are the bytes that are durable, `dirty` the offset from which a
    sync writes. `name` says whether the entry in the directory is durable:
    kept, pending, or failed. Until it is, a power loss can bring back `old`,
    which is None if there was no such file."""
    return {"cache": cache, "disk": cache if disk is None else disk, "dirty": dirty,
            "name": name, "old": old}


def store(segments, floor, aside=(), floor_disk=None, floor_name=None, place="kept"):
    """A store. A segment given as bytes is the same in cache and on disk."""
    changed = floor_disk is not None and floor_disk != floor
    return {
        "segments": [file(s) if isinstance(s, bytes) else s for s in segments],
        "floor": {"cache": floor, "disk": floor_disk if changed else floor,
                  "name": floor_name or ("pending" if changed else "kept")},
        "aside": [[a, "kept"] if isinstance(a, bytes) else a for a in aside],
        "place": place,
    }


NOTHING = store([], b"", place="absent")


def flip(data, bit):
    changed = bytearray(data)
    changed[bit // 8] ^= 1 << (bit % 8)
    return bytes(changed)


def power_losses(state):
    """Every store that a power loss can leave."""
    if state["place"] == "failed":
        return [NOTHING]
    found = [NOTHING] if state["place"] == "pending" else []
    choices = []
    for f in state["segments"]:
        images = [f["disk"]] if f else [None]
        if f and f["dirty"] is not None:
            at = f["dirty"]
            images += [f["cache"], f["cache"][: at + R]]
            if len(f["cache"]) > at + R:
                if f.get("over"):  # bytes written over others, in any order
                    images.append(f["disk"][:at].ljust(at + R, b"\0")[: at + R] + f["cache"][at + R :])
        if f and f["name"] != "kept":
            images = [f["old"]] + (images if f["name"] == "pending" else [])
        choices.append(images)
    floor = state["floor"]
    floors = {"kept": [floor["cache"]], "failed": [floor["disk"]],
              "pending": [floor["disk"], floor["cache"]]}[floor["name"]]
    asides = [[a] if a[1] == "kept" else [None] if a[1] == "failed" else [None, a[0]]
              for a in state["aside"]]
    seen = set()
    for image in product(floors, product(*choices), product(*asides)):
        if repr(image) in seen:
            continue
        seen.add(repr(image))
        segments = list(image[1])
        while segments and segments[-1] is None:
            segments.pop()
        found.append(store(segments, image[0], [a if isinstance(a, bytes) else a[0]
                                                for a in image[2] if a is not None]))
    return found


def directory_synced(state):
    """Makes every pending name durable, and does nothing for a failed one."""
    floor = state["floor"]
    if floor["name"] == "pending":
        floor = {"cache": floor["cache"], "disk": floor["cache"], "name": "kept"}
    return dict(
        state, floor=floor,
        segments=[dict(f, name="kept", old=None) if f and f["name"] == "pending" else f
                  for f in state["segments"]],
        aside=[[a, "kept" if name == "pending" else name] for a, name in state["aside"]])


def sync_failed(state):
    """The same store after a failed sync of everything that is unsynced, or
    None if there is nothing to sync."""
    def failed(name):
        return "failed" if name == "pending" else name

    changed = dict(
        state, place=failed(state["place"]), floor=dict(state["floor"], name=failed(state["floor"]["name"])),
        segments=[f and dict(f, dirty=None, name=failed(f["name"])) for f in state["segments"]],
        aside=[[a, failed(name)] for a, name in state["aside"]])
    return None if changed == state else changed


# Recovery, which is what the model tests. `omit` leaves a rule out, for the
# controls.

REFUSED = "REFUSE", None, None


def inspect(state, omit=()):
    """Reads a store and returns a decision, the tip it verified, and where
    an unfinished transaction begins, if there is one."""
    floor = state["floor"]["cache"]
    if state["place"] == "absent":
        return "ABSENT", None, None
    if len(floor) != FLOOR or h(floor[:-32]) != floor[-32:] or floor[32:40] != STORE:
        return REFUSED
    if floor[:8] == pack("<Q", CREATING) and "unfinished" not in omit:
        if floor == UNFINISHED and not any(f is None or f["cache"] for f in state["segments"]):
            return "UNFINISHED", None, None  # nothing was ever acknowledged here
        return REFUSED
    floor = in_phase(floor, OPENED)
    bound, at_segment, at_end = unpack("<QQQ", floor[8:32])
    position, commits, frames, previous = 0, 0, 0, ZERO
    tip, reached = floor, bound == 0
    begins = None  # an unfinished transaction
    for number, segment in enumerate(state["segments"]):
        if segment is None or begins:
            return REFUSED  # a segment is missing, or follows something unfinished
        data, offset = segment["cache"], 0
        while offset < len(data):
            rest = data[offset : offset + R]
            if len(rest) < R:
                # What is there has to be the start of the next record, as far
                # as that is known. Anything else is not merely unfinished.
                kinds = (FRAME, COMMIT) if frames else (FRAME,)
                if not any(rest[:32] == start(kind, position)[: len(rest)] for kind in kinds):
                    return REFUSED
                mark = int.from_bytes(rest[32:40], "little") if len(rest) >= 40 else 0
                if mark > bound and "mark" not in omit:
                    return REFUSED
                if len(rest) >= HEAD and h(rest[:40])[:8] != rest[40:HEAD]:
                    return REFUSED
                due = previous + pack("<QI", commits + 1, frames)
                if rest[HEAD:92] != due[: max(0, len(rest) - HEAD)]:
                    return REFUSED
                if len(rest) > R - 32 and not h(rest[: R - 32]).startswith(rest[R - 32 :]):
                    return REFUSED
                begins = begins or (number, offset)
                break
            kind = int.from_bytes(rest[4:8], "little")
            mark = int.from_bytes(rest[32:40], "little")
            number_of, place = unpack("<QI", rest[80:92])
            if kind not in (FRAME, COMMIT) or rest[:HEAD] != header(kind, position, mark):
                return REFUSED
            if rest[HEAD:80] != previous or h(rest[:-32]) != rest[-32:]:
                return REFUSED
            if number_of != commits + 1 or place != frames or (kind == COMMIT and not frames):
                return REFUSED
            if mark > bound and "mark" not in omit:
                return REFUSED  # the frontier once reached further than it does now
            begins = begins or (number, offset)
            position, previous, offset = position + 1, link(rest), offset + R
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


def recover(state, omit=()):
    """Inspects, then does what the decision allows without an approval.
    Returns the decision and the store after each step.

    A new file is always written under a temporary name and synced before it
    is renamed. That a crash can leave a temporary file is not shown, because
    nothing ever reads one."""
    action, tip, begins = inspect(state, omit)
    if tip is None:
        return action, [("nothing", state)]
    steps = []

    def did(name, new):
        steps.append((name, new))
        return new

    if state["place"] == "pending" and "parent" not in omit:
        state = did("parent synced", dict(state, place="kept"))
    if begins:
        number, offset = begins
        piece = state["segments"][number]["cache"][offset:]
        names = [a for a, _ in state["aside"]]
        if "copy" not in omit and not ("copy again" in omit and piece in names):
            # A copy that is there may be one that a failed sync left.
            aside = [[a, "pending" if a == piece and name != "kept" else name]
                     for a, name in state["aside"]]
            if piece not in names:
                aside.append([piece, "pending"])
            state = did("copy renamed", dict(state, aside=aside))
            state = did("copy synced", directory_synced(state))
    # Bytes and names beyond the frontier may be in the cache only, and a sync
    # that failed earlier, perhaps in another process, may have left them so
    # that no sync will write them. So each such segment is written again as a
    # new file, and renamed over the old one.
    at_segment, at_end = unpack("<QQ", state["floor"]["cache"][16:32])
    floor, rewritten = state["floor"]["cache"], len(state["segments"]) > at_segment + 1
    # If the sync of that rename fails, the next process reads a segment that
    # looks finished. So the frontier says first that a rewrite has begun.
    rewriting = floor[:8] == pack("<Q", REWRITING)
    rewritten |= rewriting or len(state["segments"][at_segment]["cache"]) > at_end
    if rewritten and not {"sync", "sync again", "in place", "say so"} & set(omit):
        state = did("rewriting renamed", dict(state, floor=dict(
            state["floor"], cache=in_phase(floor, REWRITING), name="pending")))
        state = did("rewriting synced", directory_synced(state))
        rewriting = True
    for number in range(at_segment, len(state["segments"])):
        old, begin = state["segments"][number], at_end if number == at_segment else 0
        cuts = begins and begins[0] == number
        content = old["cache"][: begins[1]] if cuts else old["cache"]
        beyond = len(old["cache"]) > begin or (rewriting and number == at_segment)
        if {"sync", "sync again", "in place"} & set(omit):
            if cuts:
                state = did("cut", changed(state, number, cache=content, dirty=len(content)))
            if "in place" in omit and len(content) > begin:
                state = did("written over", changed(state, number, dirty=begin, over=True))
            now = state["segments"][number]
            if now["dirty"] is not None and "sync" not in omit:
                at = now["dirty"]
                state = did("synced", changed(
                    state, number, disk=now["disk"][:at].ljust(at, b"\0") + now["cache"][at:],
                    dirty=None, over=False))
        elif beyond or (number > at_segment and "empty segment" not in omit):
            under_name = old["disk"] if old["name"] == "kept" else old["old"]
            state = did("segment renamed", changed(
                state, number, cache=content, disk=content, dirty=None, name="pending", old=under_name))
            state = did("segment synced", directory_synced(state))
    state = did("frontier renamed", dict(state, floor=dict(state["floor"], cache=tip, name="pending")))
    did("frontier synced", directory_synced(state))
    return action, steps


def create(state):
    """What an explicit creation does where no finished store is. A store that
    was not finished is moved aside, and a new one is built and renamed."""
    built = store([b""], UNFINISHED, place="pending")
    yield "renamed", built
    yield "parent synced", dict(built, place="kept")
    yield "frontier renamed", store([b""], EMPTY, floor_disk=UNFINISHED)
    yield "frontier synced", store([b""], EMPTY)


def recover_like_v1(state, omit=()):
    """Another wrong recovery: it trusts the stored length, takes a length
    past the end for a torn tail, cuts to the last commit and never looks at
    the frontier."""
    kept = []
    for old in state["segments"]:
        data, offset, end_of_commit = old["cache"] if old else b"", 0, 0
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
    return "OPEN", [("cut", dict(state, segments=[file(data) for data in kept]))]


# The cases. Each is (name, store, acknowledged history, expected decision,
# expected store after recovery).


def case(name, state, acknowledged, action, after=None):
    return name, state, acknowledged, action, state if after is None else after


def refused(name, segments, floor, acknowledged):
    return case(name, store(segments, floor), acknowledged, "REFUSE")


def one_transaction():
    """A is acknowledged. B is written, published and acknowledged."""
    yield case("nothing-was-created", NOTHING, b"", "ABSENT")
    yield case("empty-store", store([b""], EMPTY), b"", "OPEN")
    yield refused("files-without-frontier", [b""], b"", b"")
    yield refused("empty-store-of-another", [b""], frontier(0, 0, 0, ZERO, OTHER_STORE), b"")
    yield case("before-write", store([A], AT_A), A, "OPEN")
    for size in range(1, T):
        done = store([A], AT_A, [B[:size]])
        yield case(f"power-lost-after-{size}", store([A + B[:size]], AT_A), A, "SET-ASIDE", done)
        for disk in {0, size // 2}:
            yield case(f"process-died-after-{size}-disk-{disk}",
                       store([file(A + B[:size], A + B[:disk], T + disk)], AT_A),
                       A, "SET-ASIDE", done)
    for name, tail in (
        ("noise", b"noise"),
        ("zeros", bytes(100)),
        ("damaged-mark", flip(B, 8 * 32)[:60]),
        ("damaged-start", flip(B, 70)[:100]),
        ("another-store", transaction(2, link(A), 1, OTHER_STORE)[:100]),
        ("another-parent", transaction(2, link(C), 1)[:70]),
        ("another-transaction", record(FRAME, 3, link(A), 3, 0, 1)),
        ("wrong-frame-first", record(FRAME, 3, link(A), 2, 1, 1)),
        ("commit-without-frames", record(COMMIT, 3, link(A), 2, 0, 1)),
        ("damaged-frame", flip(B[:R], 8 * 90)),
        ("damaged-frame-then-more", flip(B, 8 * 90)[: 2 * R]),
        ("frame-missing", B[R : 2 * R]),
        ("gap-in-front", bytes(R) + B[R:]),
    ):
        yield refused(f"tail-{name}", [A + tail], AT_A, A)
    # The same mistakes in a record that also ends too early. They are known
    # from the place where the first wrong field begins to differ.
    for name, whole, seen_at in (
        ("another-store", transaction(2, link(A), 1, OTHER_STORE)[:R], 32),
        ("another-parent", transaction(2, link(C), 1)[:R], 49),
        ("another-transaction", record(FRAME, 3, link(A), 3, 0, 1), 81),
        ("wrong-frame-first", record(FRAME, 3, link(A), 2, 1, 1), 89),
        ("commit-without-frames", record(COMMIT, 3, link(A), 2, 0, 1), 5),
        ("damaged-digest", flip(B[:R], 8 * 96), 97),
        ("a-later-mark", record(FRAME, 3, link(A), 2, 0, 2), 40),
    ):
        for size in range(seen_at, R):
            yield refused(f"cut-tail-{name}-{size}", [A + whole[:size]], AT_A, A)
    second = B[:R]
    for name, whole, seen_at in (
        ("another-transaction", record(FRAME, 4, link(second), 3, 1, 1), 81),
        ("count-wrong", record(COMMIT, 4, link(second), 2, 2, 1), 89),
    ):
        for size in range(seen_at, R):
            yield refused(f"cut-second-{name}-{size}", [A + second + whole[:size]], AT_A, A)
    for name, wrong in (
        ("other-parent", transaction(2, link(C), 1)),
        ("other-store", transaction(2, link(A), 1, OTHER_STORE)),
        ("frame-dropped", B[:R] + B[2 * R :]),
        ("count-wrong", B[: 2 * R] + record(COMMIT, 5, link(B[: 2 * R]), 2, 3, 1)),
    ):
        yield refused(f"successor-{name}", [A + wrong], AT_A, A)


def loss_after_acknowledgement():
    """B, or B and then C in a second segment, are acknowledged. Then storage
    loses or changes something."""
    at_c = frontier(3, 1, T, link(C))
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
    other = transaction(2, link(A), 1, content=1)
    for name, segments, floor, history in (
        ("damaged-first", [flip(A, 64) + B], AT_B, A + B),
        ("damaged-digest", [A + flip(B, 8 * T - 1)], AT_B, A + B),
        ("missing-frontier", [A + B], b"", A + B),
        ("damaged-frontier", [A + B], flip(AT_B, 90), A + B),
        # Whole and consistent, but not the history the frontier names.
        ("other-history", [A + other], AT_B, A + B),
        ("other-place", [A + B], frontier(2, 0, T, link(B)), A + B),
        ("other-store-frontier", [A + B], frontier(2, 0, 2 * T, link(B), OTHER_STORE), A + B),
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
    # The copy is there, and its name may not be on the disk.
    for name in ("pending", "failed"):
        yield case(f"set-aside-copy-{name}", store([A + B[:9]], AT_A, [[B[:9], name]]), A,
                   "SET-ASIDE", store([A], AT_A, [B[:9]]))


def creation():
    """A stop after each step of creating a store, before anything is stored."""
    empty = store([b""], EMPTY)
    for name, place in (("renamed", "pending"), ("parent-sync-failed", "failed"), ("parent-synced", "kept")):
        yield case(name, store([b""], UNFINISHED, place=place), b"", "UNFINISHED")
    for name in ("pending", "failed"):
        yield case(f"finishing-{name}", store([b""], EMPTY, (), UNFINISHED, name), b"", "OPEN", empty)
    yield refused("unfinished-with-history", [A], UNFINISHED, A)
    yield refused("unfinished-of-another", [b""], frontier(0, 0, 0, ZERO, OTHER_STORE, CREATING), b"")
    # The renamed segment without the tail is read, and is not on the disk.
    for name in ("pending", "failed"):
        torn = file(A, A, None, name, A + B[:9])
        yield case(f"rewriting-{name}", store([torn], in_phase(AT_A, REWRITING), [B[:9]]), A,
                   "OPEN", store([A], AT_A, [B[:9]]))
    # Someone moved a finished store to its place, and did not sync that.
    yield case("moved-by-hand", store([A], AT_A, place="pending"), A, "OPEN", store([A], AT_A))


# What can happen while B, or B and C, are written. A program is a list of
# steps. It stops after any of them, by a death of the process, by a sync that
# fails, or by a power loss, after which every effect that no later step has
# synced may or may not be there.

PUBLISH = "temp sync:temp rename sync:dir ack"
SINGLE = f"B@0 sync:0 {PUBLISH}".split()
ONE_SEGMENT = f"B@0 C@0 sync:0 {PUBLISH}".split()
ROTATED = f"B@0 sync:0 create:1 sync:dir C@1 sync:1 {PUBLISH}".split()
NEW_SEGMENT = f"create:1 sync:dir B@1 sync:1 {PUBLISH} C@1 sync:1 {PUBLISH}".split()
CUTS = (0, 1, 40, HEAD, R, 2 * R + 5, T - 1, T)


def replay(program):
    """What is written, durable and acknowledged after these steps."""
    now = {"chunks": [[A, 0, True]], "names": {0: "kept"}, "floor": 1, "floor_disk": 1,
           "temp": True, "count": 1, "acknowledged": 1}
    for step in program:
        what, _, where = step.replace("@", ":").partition(":")
        if what in "BC":
            mark = now["floor"]
            data = B if what == "B" else C if mark == 2 else C_GROUPED
            now["chunks"].append([data, int(where), False])
        elif what == "create":
            now["names"][int(where)] = "pending"
        elif step == "sync:dir":
            now["names"] = dict.fromkeys(now["names"], "kept")
            now["floor_disk"] = now["floor"]
        elif step == "sync:temp":
            now["temp"] = True
        elif what == "sync":
            now["chunks"] = [[d, s, kept or s == int(where)] for d, s, kept in now["chunks"]]
        elif what == "temp":
            now.update(temp=False, count=len(now["chunks"]))
        elif what == "rename":
            now["floor"] = now["count"]
        else:
            now["acknowledged"] = len(now["chunks"])
    return now


def layout(chunks, sizes, segments):
    """The segments, if of each chunk only the first bytes are there. A file
    has one length, so what is missing in front of later bytes reads as zeros."""
    files = []
    for number in range(segments):
        data = b""
        for (chunk, where, _), size in zip(chunks, sizes):
            if where == number and size:
                begin = sum(T for c, w, _ in chunks[: [c[0] for c in chunks].index(chunk)] if w == number)
                data = data.ljust(begin, b"\0") + chunk[:size]
        files.append(data)
    return files


def tip_of(chunks, count):
    chunk, where, _ = chunks[count - 1]
    end = T * sum(w == where for _, w, _ in chunks[:count])
    return frontier(count, where, end, link(chunk))


def decided(chunks, sizes, segments, floor):
    """The decision and the store after it, from what is there of each chunk."""
    whole = next((i for i, size in enumerate(sizes) if size < T), len(sizes))
    rest = sizes[whole:]
    unfinished = bool(rest and rest[0])
    behind = any(rest[1:]) or (unfinished and chunks[whole][1] < segments - 1)
    if whole < floor or behind:
        return "REFUSE", None
    after = store(layout(chunks, [T] * whole + [0] * len(rest), segments), tip_of(chunks, whole),
                  [chunks[whole][0][: rest[0]]] if unfinished else [])
    return "SET-ASIDE" if unfinished else "RECONCILE" if whole > floor else "OPEN", after


def stops(program, prefix=False):
    """Every store a stop can leave. With `prefix`, a power loss keeps of the
    bytes appended to a segment only a first part."""
    seen = set()

    def new(state, acknowledged):
        key = json.dumps([shown(state), acknowledged])
        return key not in seen and not seen.add(key)

    for stopped in range(len(program) + 1):
        now = replay(program[:stopped])
        chunks, names, upcoming = now["chunks"], now["names"], ([*program, ""])[stopped]
        label = f"{stopped}-{program[stopped - 1] if stopped else 'start'}"
        acknowledged = b"".join(c[0] for c in chunks[: now["acknowledged"]])
        full, unsynced = [T] * len(chunks), [i for i, c in enumerate(chunks) if not c[2]]
        floors = {n: tip_of(chunks, n) for n in {now["floor"], now["floor_disk"]}}
        action, after = decided(chunks, full, len(names), now["floor"])

        # The process dies, after a step or because its next sync failed. All
        # it wrote can be read. Of the first unsynced transaction, some part
        # is on the disk, or one with a gap if the sync failed.
        endings = [("died", part) for part in (0, R, T - 1)]
        if upcoming.startswith("sync:") and upcoming != "sync:temp":
            endings += [("sync-failed", part) for part in (0, R, T - 1)]
            if unsynced and upcoming != "sync:dir":
                endings.append(("sync-failed", "gap"))
        for ending, part in endings:
            failed = ending == "sync-failed"
            files = []
            for number, name in names.items():
                mine = [i for i in unsynced if chunks[i][1] == number]
                cache = layout(chunks, full, len(names))[number]
                synced = layout(chunks, [T * c[2] for c in chunks], len(names))[number]
                if mine:
                    data = chunks[mine[0]][0]
                    synced += bytes(R) + data[R:] if part == "gap" else data[:part]
                lost = failed and upcoming == f"sync:{number}"
                name = "failed" if failed and upcoming == "sync:dir" and name == "pending" else name
                files.append(file(cache, synced, len(cache) - T * len(mine) if mine and not lost else None, name))
            floor_name = "kept" if now["floor"] == now["floor_disk"] else (
                "failed" if failed and upcoming == "sync:dir" else "pending")
            state = store(files, floors[now["floor"]], (), floors[now["floor_disk"]], floor_name)
            if new(state, now["acknowledged"]):
                yield case(f"{label}-{ending}-{part}", state, acknowledged, action, after)
            if part == "gap":
                torn = store([f["disk"] for f in files], floors[now["floor"]])
                if new(torn, now["acknowledged"]):
                    yield case(f"{label}-power-lost-{part}", torn, acknowledged, "REFUSE")

        # The power is lost.
        sizes = [(T,) if c[2] else CUTS for c in chunks]
        entries = [(True,) if name == "kept" else (False, True) for name in names.values()]
        moved_over = sorted({now["floor"], now["floor_disk"]})
        for sizes_now, there, floor in product(product(*sizes), product(*entries), moved_over):
            segments = sum(there)
            if any(size and c[1] >= segments for c, size in zip(chunks, sizes_now)):
                continue
            if prefix and any(a < T and b for a, b in zip(sizes_now, sizes_now[1:])):
                continue
            torn_floor = floor == now["count"] == now["floor"] and not now["temp"]
            for length in (0, 40, FLOOR) if torn_floor else (FLOOR,):
                state = store(layout(chunks, sizes_now, segments), floors[floor][:length])
                if not new(state, now["acknowledged"]):
                    continue
                action, after = decided(chunks, sizes_now, segments, floor)
                if length < FLOOR:
                    action, after = "REFUSE", None
                parts = "-".join(map(str, sizes_now[1:]))
                yield case(f"{label}-power-{parts}-{segments}-{floor}-{length}", state,
                           acknowledged, action, after)


PROGRAMS = {"single": SINGLE, "group": ONE_SEGMENT, "rotated": ROTATED, "new-segment": NEW_SEGMENT}


def cases():
    yield from one_transaction()
    yield from loss_after_acknowledgement()
    yield from creation()
    for label, program in PROGRAMS.items():
        for name, *rest in stops(program):
            yield (f"{label}-{name}", *rest)


# Observations, and what Axio is given of them.


def shown(state):
    floor = state["floor"]
    return {
        "segments": [f and [f["cache"].hex(), f["disk"].hex(), f["dirty"], f["name"], f["old"] and f["old"].hex()]
                     for f in state["segments"]],
        "floor": [floor["cache"].hex(), floor["disk"].hex(), floor["name"]],
        "aside": [[a.hex(), name] for a, name in state["aside"]],
        "place": state["place"],
    }


def read(view):
    """What a process reads of a store that was shown."""
    return [f and f[0] for f in view["segments"]], view["floor"][0], [a for a, _ in view["aside"]]


def log_of(state):
    return "".join(f["cache"].hex() for f in state["segments"] if f)


def broken_off(state):
    """The store as the next process can find it, if this one stops here."""
    yield state
    if failed := sync_failed(state):
        yield failed
    yield from power_losses(state)


NO_STORE = ("ABSENT", "UNFINISHED")
CLOSED = ("REFUSE", *NO_STORE)


def without_frontier(state, omit=()):
    """A wrong recovery that leaves no frontier, for use after an interruption."""
    action, steps = recover(state, omit)
    if action not in CLOSED:
        steps.append(("frontier lost", dict(steps[-1][1], floor={"cache": b"", "disk": b"", "name": "kept"})))
    return action, steps


def observe(recovery, omit=(), resumed=None):
    """Runs a recovery on every case, again on what it left, again after a
    power loss, and again after an interruption at each of its steps. Where
    there is no store, it also creates one and interrupts that."""
    rows = []
    for name, state, acknowledged, _, _ in cases():
        action, steps = recovery(state, omit)
        after = steps[-1][1]
        again, more = recovery(after, omit)
        interrupted, runs = {}, 0
        for step, reached in steps[:-1]:
            for image in broken_off(reached):
                second, last_steps = (resumed or recovery)(image, omit)
                end = last_steps[-1][1]
                third, once_more = recovery(end, omit)
                outcome = {"action": second, "after": shown(end), "again": third,
                           "after_again": shown(once_more[-1][1]),
                           "after_power_loss": [shown(i) for i in power_losses(end)]}
                interrupted[json.dumps(outcome)] = outcome
                runs += 1
        created = []
        if action in NO_STORE:
            for step, reached in create(state):
                created.append([step, sorted({recovery(i, omit)[0] for i in broken_off(reached)}),
                                [shown(i) for i in power_losses(reached)]])
        rows.append({
            "case": name, "acknowledged": acknowledged.hex(), "before": shown(state),
            "action": action, "after": shown(after),
            "again": again, "after_again": shown(more[-1][1]),
            "after_power_loss": [] if action in CLOSED else [shown(i) for i in power_losses(after)],
            "interrupted": list(interrupted.values()), "runs": runs, "created": created,
        })
    return rows


def raw(rows):
    return json.dumps(rows, sort_keys=True, separators=(",", ":")).encode("ascii")


def without_empty(segments):
    """The segments as a key, without empty ones at the end."""
    kept = list(segments)
    while kept and not kept[-1]:
        kept.pop()
    return tuple(kept)


def resumed_well(seen, end, history, tails, frontiers):
    """Whether what a recovery left after an interruption is as good as what
    an uninterrupted one leaves. A power loss may have taken what was never
    acknowledged, so the log may be shorter than in `end`."""
    segments, floor, aside = read(seen["after"])
    log, whole = "".join(filter(None, segments)), "".join(filter(None, read(end)[0]))
    return (
        seen["action"] not in CLOSED and seen["again"] == "OPEN"
        and log.startswith(history) and whole.startswith(log)
        # The frontier that belongs to this log, by how the cases were built.
        and floor == frontiers.get(without_empty(segments))
        and read(seen["after_again"]) == read(seen["after"])
        and seen["after_power_loss"] == [seen["after"]]
        and all(a in aside for a in tails)
        and all(whole.startswith(log + a) or any(t.startswith(a) for t in read(end)[2]) for a in aside))


def adapt(rows, subject=None):
    """Compares the observations with the cases as they were built. This code
    is trusted: Axio evaluates its claims and never sees a log."""
    expected = {name: rest for name, *rest in cases()}
    frontiers = {without_empty(read(shown(after))[0]): after["floor"]["cache"].hex()
                 for _, _, action, after in expected.values() if action not in CLOSED}
    laws = dict.fromkeys(LAWS, True)
    laws["inventory"] = [row["case"] for row in rows] == list(expected)
    for row in rows:
        state, acknowledged, action, after = expected[row["case"]]
        history, end = acknowledged.hex(), shown(after)
        opened = row["action"] not in CLOSED
        laws["placement"] &= (row["before"], row["acknowledged"]) == (shown(state), history)
        laws["classification"] &= row["action"] == action
        # What a process reads afterwards, and what is set aside.
        laws["preservation"] &= read(row["after"]) == read(row["after_again"]) == read(end)
        laws["repeat"] &= row["again"] == (action if action in CLOSED else "OPEN")
        if opened:
            laws["ack-floor"] &= "".join(f[0] for f in row["after"]["segments"] if f).startswith(history)
            # What was shown as settled is still there after a power loss.
            laws["durability"] &= row["after_power_loss"] == [end]
        # A second failure during the recovery refuses nothing, loses nothing
        # that was acknowledged, invents nothing, and drops no tail that was
        # on the disk. If a failed sync had left a gap on the disk, a power
        # loss before the segment was written again ends in a refusal.
        tails = [a for a, _ in end["aside"] if any(f and f[1].endswith(a) for f in row["before"]["segments"])]
        for seen in row["interrupted"]:
            if seen["action"] == "REFUSE" and row["case"].endswith("-gap"):
                continue
            if seen["action"] == "UNFINISHED" and row["before"]["floor"][1] == UNFINISHED.hex():
                continue  # its creation was not finished on the disk
            laws["interruption"] &= resumed_well(seen, end, history, tails, frontiers)
        # A creation that stops leaves no store, or an empty one.
        for step, decisions, _ in row["created"]:
            laws["interruption"] &= set(decisions) <= {*NO_STORE, "OPEN"}
        if row["created"]:
            laws["durability"] &= row["created"][-1][2] == [shown(store([b""], EMPTY))]
    head = sha256(raw(rows)).hexdigest()
    identity = {
        "repository": "flyingrobots/echo", "pull_request": "synthetic", "target": "wal-v2",
        "base": "plan-5", "head": head, "integration": "model-5",
    }
    return {
        "schema": "axio.m0.2.input/1",
        "subject": dict(identity, id=head) if subject is None else subject,
        "context": {
            "evaluation_tick": 2, "window_start_tick": 0, "window_end_tick": 2,
            "trusted_producers": {law: ["adapter"] for law in laws}, "trusted_grant_issuers": [],
        },
        "policy": {
            "id": "wal-model-5", "semantics": "baseline", "required": list(laws),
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
    decides = ("classification", "preservation", "repeat")
    yield "refuses-whole-frames", recover, ("whole frames",), fails(*decides, "interruption")
    yield "publishes-without-a-sync", recover, ("sync",), fails("durability", "interruption")
    yield "syncs-and-does-not-write-again", recover, ("sync again",), fails("durability", "interruption")
    yield "writes-again-in-place", recover, ("in place",), fails("durability", "interruption")
    yield "skips-an-empty-segment", recover, ("empty segment",), fails("durability", "interruption")
    yield "does-not-say-that-it-rewrites", recover, ("say so",), fails("interruption")
    yield "opens-an-unfinished-store", recover, ("unfinished",), fails(
        *decides, "durability", "interruption")
    yield "does-not-sync-the-parent", recover, ("parent",), fails("durability", "interruption")
    yield "cuts-without-a-copy", recover, ("copy",), fails("preservation", "durability", "interruption")
    yield "trusts-a-copy-it-finds", recover, ("copy again",), fails("durability", "interruption")
    yield "ignores-the-mark", recover, ("mark",), fails(*decides, "durability", "interruption")
    yield "like-v1", recover_like_v1, (), fails(*decides, "ack-floor", "durability")


def edited(rows, name, **changes):
    if not any(row["case"] == name for row in rows):
        raise SystemExit(f"no case is named {name}")
    return [dict(row, **changes) if row["case"] == name else row for row in rows]


def wrong_evidence(rows):
    """Correct runs whose evidence was changed in one place."""
    by_name = {row["case"]: row for row in rows}
    damaged, torn = by_name["commit-length-0"], by_name["power-lost-after-1"]
    cut = dict(damaged["before"], segments=[[A.hex(), A.hex(), None, "kept", None]])
    lowered = dict(damaged["before"], floor=[AT_A.hex(), AT_A.hex(), "kept"])
    yield "removed-case", adapt(rows[:-1]), fails("inventory")
    yield "repeated-case", adapt([*rows, rows[-1]]), fails("inventory")
    yield ("opened-unfinished-tail", adapt(edited(rows, "power-lost-after-1", action="OPEN")),
           fails("classification"))
    yield ("opened-without-acknowledged-commit", adapt(edited(
        rows, "loss-0", action="OPEN", after_power_loss=[by_name["loss-0"]["before"]])),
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
    for name, state, acknowledged, _, _ in stops(program, prefix):
        if name.endswith("-gap"):
            continue  # needs a failed sync, not only a stop
        refusals += inspect(state)[0] == "REFUSE"
        uncovered += int.from_bytes(state["floor"]["disk"][8:16], "little") * T < len(acknowledged)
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

# What recovery cannot see. A, B and C were acknowledged one after the other,
# the frontier went back to A, and the log ends early. For each length of the
# log: the decision, and how many acknowledged commits are gone.


def limits():
    found = {}
    for size in range(T, 3 * T + 1):
        action, steps = recover(store([(A + B + C)[:size]], AT_A))
        lost = 0 if action == "REFUSE" else 3 - len(log_of(steps[-1][1])) // (2 * T)
        found.setdefault((action, lost), []).append(size - T)
    return {key: (sizes[0], sizes[-1], len(sizes)) for key, sizes in found.items()}


LIMITS = {
    # Cut at the border of a transaction: no copy and no report.
    ("OPEN", 2): (0, 0, 1),
    ("SET-ASIDE", 2): (1, T - 1, T - 1),
    ("RECONCILE", 1): (T, T, 1),
    # C is torn before its mark can be read.
    ("SET-ASIDE", 1): (T + 1, T + 39, 39),
    ("REFUSE", 0): (T + 40, 2 * T, T - 39),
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
    name = "loses-the-frontier-after-an-interruption"
    receipts[name] = judge(name, adapt(observe(recover, (), without_frontier)), fails("interruption"))
    for name, bundle, expected in wrong_evidence(rows):
        receipts[name] = judge(name, bundle, expected)
    files["control-receipts.json"] = canonicalize_bytes(receipts)
    counts = {}
    for row in rows:
        counts[row["action"]] = counts.get(row["action"], 0) + 1
    stores = len({json.dumps(row["before"]) for row in rows})
    interruptions = sum(row["runs"] for row in rows)
    files["observations.json"] = canonicalize_bytes({
        "cases": len(rows), "distinct_stores": stores, "interruptions": interruptions,
        "decisions": counts, "sha256": sha256(raw(rows)).hexdigest()})
    print(f"{len(rows)} cases, {stores} distinct stores, {interruptions} interruptions, {counts}")
    for name, (program, *expected) in ORDERS.items():
        refusals, uncovered = order_faults(program, "prefix" in name)
        print(f"order: {name}: {refusals} refused after a stop alone, {uncovered} acknowledged without a frontier")
        if [bool(refusals), bool(uncovered)] != expected:
            raise SystemExit(f"{name}: expected {expected}")
    if limits() != LIMITS:
        raise SystemExit(f"the limits changed: {limits()}")
    for (action, lost), (first, final, _) in LIMITS.items():
        print(f"limit: frontier back at A, {first} to {final} bytes after it: {action}, {lost} acknowledged lost")
    for name, content in files.items():
        path = HERE / "evidence" / name
        if argv == ["write"]:
            path.write_bytes(content)
        elif path.read_bytes() != content:
            raise SystemExit(f"{name} differs from what this run built")
    print("evidence", "written" if argv == ["write"] else "matches")


if __name__ == "__main__":
    main(sys.argv[1:])
