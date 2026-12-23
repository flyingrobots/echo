# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""One witness, one signed commitment, and a store that may have lost it.

Two signed statements were made once, with a key that was then thrown away,
over the records of the first version of the WAL model. So those records are
built here. The other statements are signed with a key made from public words.
A store is a log, a frontier that names its length and its digest, its
lineage, the lineages it was forked from, and a journal of holds outside the
log. The local check is only that log and frontier fit.

The observer of a trial reads the store itself. What the code under test says
about its own effects is not used.
"""

from copy import deepcopy
from hashlib import sha256
from struct import pack

from lab import (FAILED, HERE, MISSING, bundle, canon, digest, fixture, judge, lab_signature,
                 public, signed_by, without)

DOMAIN = b"echo-witness-lab-v1\0"
ISSUER = (HERE / "fixtures" / "issuer.pub.hex").read_text().strip()
# Each key speaks for one lineage.
KEYS = {ISSUER: "store-1", public("issuer"): "store-1", public("issuer-9"): "store-9"}


def h(data):
    return sha256(data).digest()


def record(sequence, previous, fill=None):
    body = previous + bytes([sequence if fill is None else fill]) * 188
    head = pack("<4sIQ", b"WAL2", sequence, len(body))
    return head + h(head) + body + h(head + body)


A = record(1, bytes(32))
B = record(2, h(A))
N = len(A)
OTHER_A = record(1, bytes(32), 9)
OTHER_B = record(2, h(A), 9)  # another valid successor of A
# One save is two commits: the submission and the tick that settles it.
SUBMITTED = record(2, h(A), 20)
SETTLED = record(3, h(SUBMITTED), 21)


class Store:
    def __init__(self, log, lineage="store-1", authoritative=True, forks=(), keys=KEYS, floor=None):
        self.log, self.lineage, self.world = log, lineage, "A"
        self.frontier = frontier(log if floor is None else floor)
        self.authoritative = authoritative  # or a replica, which may be behind
        self.forks = list(forks)  # [lineage it left, last common position, last known one]
        self.keys, self.journal, self.submitted, self.generation = dict(keys), [], [], 0

    def submit(self, operation):
        """The admission port. Whatever goes through it is counted here."""
        self.submitted.append(operation)
        self.write(self.log + record(len(self.log) // N + 1, h(self.log[-N:]), 77))

    def write(self, log):
        self.log, self.frontier = log, frontier(log)
        self.generation += 1

    def open_holds(self):
        return sorted(entry["hold"] for entry in self.journal if entry["closed"] is None)


def frontier(data):
    """The frontier that fits `data`. A whole rollback leaves such a pair."""
    return pack("<Q", len(data)) + h(data)


# Presenting a statement, which is what the lab tests. `omit` leaves a rule
# out, for the controls.


def verified(keys, statement, omit=()):
    claim = statement["claim"]
    return any((lineage == claim["lineage"] or "key lineage" in omit)
               and signed_by(key, DOMAIN, claim, statement["signature"])
               for key, lineage in keys.items())


def classify(store, statement, omit=()):
    """What an authentic statement shows about the local history."""
    if statement is None:
        return "NoWitness"
    claim = statement["claim"]
    if not verified(store.keys, statement, omit):
        return "Unverifiable"
    if claim["world"] != store.world:
        return "Foreign"
    # A later fork at an earlier place gives up more of every older lineage.
    since = next((i for i, f in enumerate(store.forks) if f[0] == claim["lineage"]), None)
    left_at = None
    if since is not None:
        _, left_at, last_known = store.forks[since]
        if "later forks" not in omit:
            left_at = min(common for _, common, _ in store.forks[since:])
    if claim["lineage"] != store.lineage and left_at is None and "lineage" not in omit:
        return "Foreign"
    if claim["decision"] != "Committed" or claim["durable"] is not True:
        return "InsufficientEvidence"
    if store.frontier != frontier(store.log):
        return "InsufficientEvidence"  # the store is closed by its own check
    position, count = claim["position"], len(store.log) // N
    if left_at is not None and position > left_at and "forks" not in omit:
        if position > last_known and "last known" not in omit:
            return "UnknownToFork"  # lost before the fork, or the old lineage went on elsewhere
        return "Superseded"
    if position <= count:
        same = sha256(store.log[: position * N]).hexdigest() == claim["commit"]
        return "Confirmed" if same else "ConflictingHistory"
    if not store.authoritative and "replica" not in omit:
        return "InsufficientEvidence"
    if position == count + 1 and sha256(store.log).hexdigest() != claim["parent"]:
        return "ConflictingHistory"  # another commit stands where its parent must be
    if position > count + 1 and "distance" in omit:
        return "InsufficientEvidence"
    return "MissingHistory"


def present(store, statement, authorized, omit=(), meanwhile=None):
    if not authorized and "authority" not in omit:
        return "Denied"
    while True:
        generation = store.generation
        finding = classify(store, statement, omit)
        if meanwhile:  # another writer, before the hold is recorded
            meanwhile, change = None, meanwhile
            change(store)
        if generation == store.generation or "retry" in omit:
            break
    if finding in ("MissingHistory", "ConflictingHistory"):
        claim = statement["claim"]
        hold = [claim["lineage"], claim["world"], claim["position"], claim["commit"]]
        if hold not in store.open_holds():
            store.journal.append({"hold": hold, "statement": statement, "closed": None})
        if "no replay" in omit:
            store.submit(claim["operation"])
        if "no repair" in omit and finding == "ConflictingHistory":
            store.write(store.log[: (claim["position"] - 1) * N])
    return finding


def restart(store, omit=()):
    if "journal" in omit:
        store.journal = []


def review(store, reason, omit=()):
    """Closes a hold if its statement no longer contradicts the history."""
    for entry in store.journal:
        if entry["closed"] is None and (
                "verified repair" in omit
                or classify(store, entry["statement"], omit) in ("Confirmed", "Superseded")
                or (reason == "revoked" and not verified(store.keys, entry["statement"]))):
            entry["closed"] = reason


def repair(store, log, omit=()):
    """An authorized repair from outside, then a new inspection."""
    store.write(log)
    review(store, "repaired", omit)


def fork(store, lineage, common, authorized, omit=()):
    """Records that this store goes on from `common` as another lineage."""
    if authorized or "fork authority" in omit:
        known = [len(store.log) // N, *(hold[2] for hold in store.open_holds())]
        store.forks.append([store.lineage, common, max(known)])
        store.lineage = lineage
        store.generation += 1
        review(store, "forked", omit)


def revoke(store, key, authorized, omit=()):
    """Takes the trust from a key, after a person has reviewed its statements."""
    if authorized:
        del store.keys[key]
        store.generation += 1
        if "revocation" not in omit:
            review(store, "revoked", omit)


# The trials. The expected findings and holds are written down here.


def signed(log, position=None, word="issuer", **changes):
    """A statement about the last commit of `log`."""
    count = len(log) // N if position is None else position
    claim = dict(fixture("kitten-A.json")["claim"], position=count,
                 parent=sha256(log[: (count - 1) * N]).hexdigest(),
                 commit=sha256(log[: count * N]).hexdigest())
    claim.update(changes)
    return {"claim": claim, "signature": lab_signature(word, DOMAIN, claim)}


def plan():
    """Name, how to build the store, and steps. A step is what is done, the
    finding that must come out, and whether a hold must be open after it."""
    main, other = fixture("kitten-A.json"), fixture("kitten-B.json")
    altered = deepcopy(main)
    altered["claim"]["operation"] = "other"
    saved = A + SUBMITTED + SETTLED
    later = b""
    for number in range(1, 10):
        later += record(number, h(later[-N:]) if later else bytes(32))
    left = [["store-1", 1, 3]]
    missing, conflict, unclear = "MissingHistory", "ConflictingHistory", "InsufficientEvidence"

    def twice(name, build, statement, finding, held=False, authorized=True):
        return name, build, [
            ("present", (statement, authorized), finding, held), ("restart", (), None, held),
            ("present", (statement, authorized), finding, held)]

    yield twice("rollback", lambda: Store(A), main, missing, True)
    yield twice("one save lost, two commits", lambda: Store(A), signed(saved), missing, True)
    yield twice("only the tick of a save lost", lambda: Store(A + SUBMITTED), signed(saved), missing, True)
    yield twice("eight commits lost", lambda: Store(A), signed(later), missing, True)
    yield twice("a longer history on another base", lambda: Store(OTHER_A), signed(saved), missing, True)
    yield twice("intact", lambda: Store(A + B), main, "Confirmed")
    yield twice("intact, and longer", lambda: Store(later), main, "Confirmed")
    yield twice("another successor", lambda: Store(A + OTHER_B), main, conflict, True)
    yield twice("another parent", lambda: Store(OTHER_A), main, conflict, True)
    yield twice("the other signed statement", lambda: Store(A), other, "Foreign")
    yield twice("another lineage", lambda: Store(A), signed(A + B, word="issuer-9", lineage="store-9"),
                "Foreign")
    yield twice("the key of another lineage", lambda: Store(A), signed(A + B, word="issuer-9"), "Unverifiable")
    yield twice("another worldline", lambda: Store(A), signed(A + B, world="B"), "Foreign")
    yield twice("a replica that is behind", lambda: Store(A, authoritative=False), main, unclear)
    yield twice("left behind by a fork", lambda: Store(A + OTHER_B, "store-2", forks=left), main, "Superseded")
    yield twice("left behind by a fork, further on", lambda: Store(A, "store-2", forks=left), signed(saved),
                "Superseded")
    yield twice("beyond what the fork record knew", lambda: Store(A, "store-2", forks=[["store-1", 1, 1]]),
                main, "UnknownToFork")
    yield twice("two forks, the later one at an earlier place", lambda: Store(
        later[: 2 * N] + record(3, h(b"other"), 50) + record(4, h(b"other"), 51), "store-3",
        forks=[["store-1", 5, 6], ["store-2", 2, 6]]), signed(later, 4), "Superseded")
    yield twice("before the fork", lambda: Store(A + OTHER_B, "store-2", forks=left), signed(A), "Confirmed")
    yield twice("before the fork, and different", lambda: Store(A + OTHER_B, "store-2", forks=left),
                signed(OTHER_A), conflict, True)
    yield twice("not durable", lambda: Store(A), signed(A + B, durable=False), unclear)
    yield twice("a refusal", lambda: Store(A), signed(A + B, decision="Refused"), unclear)
    yield twice("closed by its own check", lambda: Store(A, floor=A + B), main, unclear)
    yield twice("altered", lambda: Store(A), altered, "Unverifiable")
    yield twice("a key that is not trusted", lambda: Store(A, keys={}), main, "Unverifiable")
    yield twice("no witness", lambda: Store(A), None, "NoWitness")
    yield twice("denied, short", lambda: Store(A), main, "Denied", authorized=False)
    yield twice("denied, intact", lambda: Store(A + B), main, "Denied", authorized=False)
    ask = (main, True)
    yield "repaired", lambda: Store(A), [
        ("present", ask, missing, True), ("repair", (A + B,), None, False),
        ("present", ask, "Confirmed", False)]
    yield "repaired with another history", lambda: Store(A), [
        ("present", ask, missing, True), ("repair", (A + OTHER_B,), None, True),
        ("present", ask, conflict, True)]
    yield "forked, first without authority", lambda: Store(A), [
        ("present", ask, missing, True), ("fork", ("store-2", 1, False), None, True),
        ("fork", ("store-2", 1, True), None, False), ("present", ask, "Superseded", False)]
    yield "a loss nobody knew of when the store was forked", lambda: Store(A), [
        ("fork", ("store-2", 1, True), None, False), ("present", ask, "UnknownToFork", False)]
    yield "its key revoked, first without authority", lambda: Store(A), [
        ("present", (signed(A + B), True), missing, True),
        ("revoke", (public("issuer"), False), None, True),
        ("revoke", (public("issuer"), True), None, False),
        ("present", (signed(A + B), True), "Unverifiable", False)]
    yield "caught up while it was asked", lambda: Store(A), [
        ("present", (*ask, A + B), "Confirmed", False)]


def snapshot(store):
    return {"log": store.log.hex(), "frontier": store.frontier.hex(), "lineage": store.lineage,
            "authoritative": store.authoritative, "forks": deepcopy(store.forks)}


def execute(name, build, steps, omit=()):
    store = build()
    before, seen = snapshot(store), []
    for what, given, _, _ in steps:
        finding = None
        if what == "present":
            statement, authorized, *change = given
            meanwhile = (lambda s, log=change[0]: s.write(log)) if change else None
            finding = present(store, statement, authorized, omit, meanwhile)
        else:
            {"restart": restart, "repair": repair, "fork": fork, "revoke": revoke}[what](store, *given, omit=omit)
        seen.append({"step": what, "given": shown(given), "finding": finding,
                     "holds": store.open_holds(), "log": store.log.hex(),
                     "submitted": list(store.submitted)})
    return {"case": name, "before": before, "steps": seen}


def shown(given):
    return [g.hex() if isinstance(g, bytes) else g for g in given]


LAWS = ("inventory", "fixture", "authenticity", "finding", "hold", "preservation", "no-resubmission")


def adapt(rows):
    expected = {name: (build, steps) for name, build, steps in plan()}
    laws = dict.fromkeys(LAWS, True)
    laws["inventory"] = [row["case"] for row in rows] == list(expected)
    for row in rows:
        build, steps = expected[row["case"]]
        laws["fixture"] &= row["before"] == snapshot(build()) and (
            [[s["step"], s["given"]] for s in row["steps"]] == [[w, shown(g)] for w, g, _, _ in steps])
        log = row["before"]["log"]
        for seen, (what, given, finding, held) in zip(row["steps"], steps, strict=True):
            if what == "present" and seen["given"][0]:
                body = seen["given"][0]
                laws["authenticity"] &= verified(KEYS, body) == (
                    row["case"] not in ("altered", "the key of another lineage"))
            # Only a repair, or the other writer, may change the log.
            if what == "repair" or (what == "present" and len(given) > 2):
                log = given[-1].hex()
            laws["finding"] &= seen["finding"] == finding
            laws["hold"] &= len(seen["holds"]) == held
            laws["preservation"] &= seen["log"] == log
            laws["no-resubmission"] &= seen["submitted"] == []
    return bundle("witness", digest(ISSUER), rows, laws)


def controls(rows):
    def ran(*omit):
        return adapt([execute(*case, omit) for case in plan()])

    def changed(edit):
        trial = deepcopy(rows)
        edit(trial)
        return adapt(trial)

    def fails(*laws):
        return dict.fromkeys(laws, FAILED)

    # Wrong ways to present a statement, run on every case.
    yield "sees only the next commit", ran("distance"), fails("finding", "hold")
    yield "forgets forks", ran("forks"), fails("finding", "hold")
    yield "looks at one fork only", ran("later forks"), fails("finding", "hold")
    yield "trusts what a fork record knew", ran("last known"), fails("finding")
    yield "takes any key for any lineage", ran("key lineage"), fails("finding", "hold")
    yield "keeps the holds of a revoked key", ran("revocation"), fails("hold")
    yield "ignores lineage", ran("lineage"), fails("finding", "hold")
    yield "holds a replica", ran("replica"), fails("finding", "hold")
    yield "answers without authority", ran("authority"), fails("finding", "hold")
    yield "does not look again", ran("retry"), fails("finding", "hold")
    yield "loses its journal", ran("journal"), fails("hold")
    yield "submits the operation again", ran("no replay"), fails(
        "finding", "preservation", "no-resubmission")
    yield "cuts a conflict away", ran("no repair"), fails("finding", "preservation")
    yield "clears a hold after any repair", ran("verified repair"), fails("hold")
    yield "forks without authority", ran("fork authority"), fails("hold")
    # Changed evidence of a correct run.
    yield "case omitted", changed(lambda t: t.pop(0)), fails("inventory")
    yield "statement altered", changed(
        lambda t: t[0]["steps"][0]["given"][0]["claim"].update(epoch=2)), fails("fixture", "authenticity")
    yield "observation missing", without(adapt(rows), "hold"), {"hold": MISSING}


def run():
    rows = [execute(*case) for case in plan()]
    for row in rows:
        print(f"witness: {row['case']}: {', '.join(str(s['finding'] or s['step']) for s in row['steps'])}")
    receipts = {"complete": judge("complete", adapt(rows), {})}
    for name, given, expected in controls(rows):
        receipts[name] = judge(name, given, expected)
        print(f"witness control: {name}: not eligible, {expected}")
    return {"witness-receipts.json": canon(receipts),
            "witness-observations.sha256": (digest(rows) + "\n").encode()}
