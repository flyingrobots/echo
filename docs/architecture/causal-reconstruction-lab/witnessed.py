# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""One witness, one signed commitment, and a store that may have lost it.

The store is that of the WAL model: records A and B, and a frontier. The
two signed statements were made once with a key that was then thrown away.
"""

from copy import deepcopy

from lab import (FAILED, HERE, MISSING, bundle, canon, digest, fixture, judge, lab_signature,
                 public, signed_by, without)
from model import A, B, N, ZERO, frontier, h, inspect, record, sha256, store

DOMAIN = b"echo-witness-lab-v1\0"
ISSUER = (HERE / "fixtures" / "issuer.pub.hex").read_text().strip()
OTHER_B = record(2, h(A), 9)  # another valid successor of A
SCOPE = {"lineage": "store-1", "world": "A"}


def valid(statement, issuer=ISSUER):
    return signed_by(issuer, DOMAIN, statement["claim"], statement["signature"])


def classify(data, statement, authorized, issuer=ISSUER):
    """What a presented statement shows about the local history `data`."""
    if not authorized:
        return "Denied"
    if statement is None:
        return "NoWitness"
    if not valid(statement, issuer):
        return "Unverifiable"
    claim = statement["claim"]
    if any(claim[key] != value for key, value in SCOPE.items()):
        return "Foreign"
    if claim["decision"] != "Committed" or claim["durable"] is not True:
        return "InsufficientEvidence"
    end = claim["position"] * N
    if len(data) >= end:
        same = sha256(data[:end]).hexdigest() == claim["commit"]
        return "Confirmed" if same else "ConflictingHistory"
    if len(data) == end - N and sha256(data).hexdigest() == claim["parent"]:
        return "MissingHistory"
    return "InsufficientEvidence"


def plan():
    """Name, local history, statement, authority, expected finding, hold."""
    main, fork = fixture("kitten-A.json"), fixture("kitten-B.json")
    altered = deepcopy(main)
    altered["claim"]["operation"] = "other"
    return [
        ("rollback", A, main, True, "MissingHistory", True),
        ("intact", A + B, main, True, "Confirmed", False),
        ("fork", A, fork, True, "Foreign", False),
        ("other-successor", A + OTHER_B, main, True, "ConflictingHistory", True),
        ("altered", A, altered, True, "Unverifiable", False),
        ("no-witness", A, None, True, "NoWitness", False),
        ("denied-short", A, main, False, "Denied", False),
        ("denied-intact", A + B, main, False, "Denied", False),
    ]


def consistent(data):
    """A store whose frontier fits its log, as a whole rollback leaves it."""
    count = len(data) // N
    last = h(data[-N:]) if data else ZERO
    return store([data], frontier(count, 0, len(data), last))


def execute(name, data, statement, authorized, *_):
    state = consistent(data)
    holds, presented = set(), []
    for _ in range(2):
        finding = classify(state["segments"][0], statement, authorized)
        if finding in ("MissingHistory", "ConflictingHistory"):
            holds.add("store-1/A")
        presented.append({"finding": finding, "holds": sorted(holds)})
    return {
        "case": name, "log": data.hex(), "local": inspect(state)[0], "statement": statement,
        "authorized": authorized, "presented": presented, "submitted": [],
        "log_after": state["segments"][0].hex(), "frontier_after": state["floor"].hex(),
    }


LAWS = ("inventory", "fixture", "authenticity", "local", "finding", "hold", "preservation",
        "no-resubmission")


def adapt(rows):
    expected = {case[0]: case for case in plan()}
    laws = dict.fromkeys(LAWS, True)
    laws["inventory"] = [row["case"] for row in rows] == list(expected)
    for row in rows:
        name, data, statement, authorized, finding, held = expected[row["case"]]
        laws["fixture"] &= (row["log"], row["statement"], row["authorized"]) == (
            data.hex(), statement, authorized)
        if row["statement"]:
            laws["authenticity"] &= valid(row["statement"]) == (name != "altered")
        laws["local"] &= row["local"] == "OPEN"
        laws["finding"] &= [p["finding"] for p in row["presented"]] == [finding] * 2
        laws["hold"] &= [p["holds"] for p in row["presented"]] == [["store-1/A"] * held] * 2
        laws["preservation"] &= (row["log_after"], row["frontier_after"]) == (
            data.hex(), consistent(data)["floor"].hex())
        laws["no-resubmission"] &= row["submitted"] == []
    return bundle("witness", digest(ISSUER), rows, laws)


def controls(rows):
    def changed(edit):
        trial = deepcopy(rows)
        edit(trial)
        return adapt(trial)

    def fails(*laws):
        return dict.fromkeys(laws, FAILED)

    yield "false-confirmation", changed(
        lambda t: t[0]["presented"][0].update(finding="Confirmed")), fails("finding")
    yield "resubmitted", changed(lambda t: t[0]["submitted"].append("s1/2")), fails("no-resubmission")
    yield "erased", changed(lambda t: t[0].update(log_after="")), fails("preservation")
    yield "hold-dropped", changed(lambda t: t[0]["presented"][1].update(holds=[])), fails("hold")
    yield "case-omitted", changed(lambda t: t.pop(0)), fails("inventory")
    yield "statement-altered", changed(
        lambda t: t[0]["statement"]["claim"].update(epoch=2)), fails("fixture", "authenticity")
    yield "disclosed", changed(
        lambda t: t[-1]["presented"][0].update(finding="Confirmed")), fails("finding")
    yield "observation-missing", without(adapt(rows), "hold"), {"hold": MISSING}


def undecided():
    """Authentic statements that do not settle the question. They must hold
    nothing."""
    claim = fixture("kitten-A.json")["claim"]
    for name, data, changes in (
        ("two commits short", A, {"position": 3}),
        ("another parent", A, {"parent": "00" * 32}),
        ("not durable", A, {"durable": False}),
        ("refused", A, {"decision": "Refused"}),
    ):
        body = dict(claim, **changes)
        statement = {"claim": body, "signature": lab_signature("issuer", DOMAIN, body)}
        finding = classify(data, statement, True, public("issuer"))
        if finding != "InsufficientEvidence":
            raise SystemExit(f"{name}: {finding}")
        print(f"witness: {name}: {finding}")


def run():
    undecided()
    rows = [execute(*case) for case in plan()]
    for row in rows:
        print(f"witness: {row['case']}: {row['local']}, {row['presented'][0]['finding']}")
    receipts = {"complete": judge("complete", adapt(rows), {})}
    for name, given, expected in controls(rows):
        receipts[name] = judge(name, given, expected)
        print(f"witness control: {name}: not eligible, {expected}")
    return {"witness-receipts.json": canon(receipts),
            "witness-observations.sha256": (digest(rows) + "\n").encode()}
