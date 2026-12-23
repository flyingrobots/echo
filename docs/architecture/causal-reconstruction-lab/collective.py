# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Five witnesses with overlapping records, and one lost interval.

A packet is signed by the witness that sends it. In it are a statement signed
by the issuer, with the digest of every record of the history, and some of
the records. Packets are judged one by one. One that is not valid is set
aside with a reason and never stops the others. The issuer's statement is
judged apart from the packet that carries it, since its own signature vouches
for it. Two authentic statements that exclude each other are a dispute, and no
history is chosen.
"""

import csv
import io
from copy import deepcopy
from hashlib import sha256
from itertools import permutations
from struct import pack

from lab import (FAILED, MISSING, bundle, canon, digest, fixture, judge, lab_signature, public,
                 signed_by, without)

DOMAIN = b"collective-1\0"
SCOPE = {"store": "echo-1", "world": "A"}
FIRST, TARGET = 100, 105  # the interval that is asked for

# How the fixtures were built. Every expected result comes from here and from
# the digest of the original history, which recovery is never given.
NAMES = ["James", "Fable", "Astra", "Pip", "Luna"]
HOLDS = [[102, 103], [103, 104], [104, 105], [102, 105], [102, 104]]
PARENTS = {100: [], 101: [100], 102: [101], 103: [101], 104: [102, 103], 105: [104]}
LOST = [102, 103, 104, 105]


# Recovery, which is what the lab tests.


def authentic(public, signed):
    return isinstance(signed, dict) and signed_by(
        public, DOMAIN, signed.get("body"), signed.get("sig"))


def attested(local, packet):
    """Judges the issuer's statement in a packet, whatever is wrong with the
    packet. Returns why it is of no use, or None and the statement."""
    try:
        signed = packet["body"]["receipt"]
        if not authentic(local["issuer"], signed):
            return "unverifiable", None
        claim = signed["body"]
        if any(claim[key] != value for key, value in SCOPE.items()):
            return "foreign", None
        hashes, through = claim["hashes"], claim["through"]
        if (not isinstance(hashes, list) or not isinstance(claim["base"], str)
                or not all(isinstance(d, str) and len(d) == 64 for d in hashes)
                or type(through) is not int or len(hashes) != through - FIRST + 1):
            return "malformed", None
    except (KeyError, TypeError):
        return "malformed", None
    return None, claim


def examine(local, source, packet):
    """Returns why the packet itself is set aside, or None."""
    if source not in local["keys"] or not authentic(local["keys"][source], packet):
        return "unverifiable"
    try:
        if packet["body"]["name"] != source:
            return "unverifiable"
        if not all(isinstance(r["id"], int) and isinstance(r["parents"], list)
                   for r in packet["body"]["records"]):
            return "malformed"
    except (KeyError, TypeError):
        return "malformed"
    return None


def recover(local, packets, allowed):
    basis = local["basis"]
    stored = canon(basis)
    if (pack("<Q", len(stored)) + sha256(stored).digest()).hex() != local["frontier"]:
        raise ValueError("the local store does not match its own frontier")
    claims, usable, aside = {}, [], {}
    for source, packet in packets:
        name = digest([source, packet])
        if source not in allowed:
            reason = "denied"  # not opened, so nothing is said about what is in it
        else:
            unusable, claim = attested(local, packet)
            if claim:
                claims[digest(claim)] = claim
            reason = examine(local, source, packet) or unusable
        if reason:
            aside[name] = {"from": source, "packet": name, "reason": reason}
        else:
            usable.append((source, name, packet["body"]["records"]))
    # What the statements say together, for each place in the history.
    local_base = [digest(record) for record in basis]
    places = {FIRST + i: {d} for i, d in enumerate(local_base)}
    for claim in claims.values():
        for i, d in enumerate(claim["hashes"]):
            places.setdefault(FIRST + i, set()).add(d)
    disputed = any(len(found) > 1 for found in places.values()) or any(
        claim["base"] != digest(basis) for claim in claims.values())
    held = {}
    for source, name, records in usable:
        for record in records:
            own, known = digest(record), places.get(record["id"], set())
            if own in known:
                held[own] = record
            else:
                # The sender vouches for the packet, not for the history. Its
                # other records are checked by digest just as this one was.
                aside[name + own] = {"from": source, "packet": name, "record": own,
                                     "reason": "not in the history" if known else "not attested"}
    result = {"quarantined": [aside[key] for key in sorted(aside)]}
    if disputed:
        return dict(result, status="Disputed", establishes="nothing", statements=sorted(claims))
    if max(places) == basis[-1]["id"]:  # no statement, or none that goes further
        return dict(result, status="NoWitness", establishes="nothing")
    if max(places) < TARGET:  # nobody attests that the target exists
        return dict(result, status="Unattested", establishes="nothing", attested=max(places))
    if max(places) > TARGET:
        result["beyond"] = max(places)  # the issuer attests to more than was asked for
    known, history = set(local_base), list(basis)
    waiting = {d: r for d, r in held.items() if r["id"] in LOST}
    while ready := [d for d in waiting if set(waiting[d]["parents"]) <= known]:
        known.update(ready)
        history.extend(waiting.pop(d) for d in ready)
    history.sort(key=lambda r: r["id"])  # a stable order, not a causal one
    if [r["id"] for r in history] == list(range(FIRST, TARGET + 1)):
        return dict(result, status="Reconstructed", establishes="transactions", candidate=history)
    have = {r["id"] for r in held.values()}
    return dict(
        result, status="Incomplete", establishes="existence",
        missing=[i for i in LOST if i not in have],
        closed=[r["id"] for r in history], blocked=sorted(r["id"] for r in waiting.values()))


# What is expected, from the construction.


def members(mask):
    return [name for bit, name in enumerate(NAMES) if mask >> bit & 1]


def outcome(supplied):
    """The expected answer when the records `supplied` arrive intact."""
    closed = [100, 101]
    for number in LOST:
        if number in supplied and all(p in closed for p in PARENTS[number]):
            closed.append(number)
    missing = [i for i in LOST if i not in supplied]
    if not missing:
        return {"status": "Reconstructed", "establishes": "transactions"}
    return {"status": "Incomplete", "establishes": "existence", "missing": missing,
            "closed": closed, "blocked": [i for i in LOST if i in supplied and i not in closed]}


def expected_for(mask):
    if not mask:
        return {"status": "NoWitness", "establishes": "nothing"}
    return outcome({i for name in members(mask) for i in HOLDS[NAMES.index(name)]})


def agrees(result, expected, history):
    """Whether `result` is the expected answer, quarantine apart."""
    rest = {k: v for k, v in result.items() if k not in ("quarantined", "candidate")}
    whole = "candidate" in result and digest(result["candidate"]) == history
    return rest == expected and whole == (expected["status"] == "Reconstructed")


# Axio.


def adapt(mask, packets, result, stable, fixtures, oracle, aside=()):
    """The question put to Axio is whether the witnesses in `mask` restore
    the exact history, with `aside` declared as set aside. A right answer
    that the records do not suffice is therefore not eligible."""
    declared = [(name, fixtures["packets"][NAMES.index(name)]) for name in members(mask)]
    expected = expected_for(mask)
    candidate = result.get("candidate", [])
    laws = {
        "inventory": [p for p in packets if digest(p) not in dict(aside)] == declared,
        "quarantine": [[q["packet"], q["reason"]] for q in result["quarantined"]]
        == sorted([packet, reason] for packet, reason in aside),
        "order": stable,
        "classification": result["status"] == expected["status"]
        and result["establishes"] == expected["establishes"],
        "gaps": all(result.get(k) == expected.get(k) for k in ("missing", "closed", "blocked")),
        "exact": digest(candidate) == oracle["history"],
        "dependencies": [r["id"] for r in candidate] == list(PARENTS) and all(
            r["parents"] == [digest(candidate[p - 100]) for p in PARENTS[r["id"]]]
            for r in candidate),
        "complete": expected["status"] == "Reconstructed",
    }
    observed = {"mask": mask, "packets": packets, "result": result, "stable": stable}
    return bundle("collective", digest(oracle), observed, laws)


def subsets(local, fixtures, oracle):
    """All 32 sets of witnesses, each in every order of arrival."""
    table, winners, orders, seen = io.StringIO(), [], 0, []
    rows = csv.writer(table, lineterminator="\n")
    rows.writerow(["mask", "witnesses", "status", "missing", "eligible", "minimal"])
    for mask in range(32):
        chosen = [(n, fixtures["packets"][NAMES.index(n)]) for n in members(mask)]
        results = [recover(local, order, NAMES) for order in permutations(chosen)]
        orders += len(results)
        expected = expected_for(mask)
        for result in results:
            if not agrees(result, expected, oracle["history"]) or result["quarantined"]:
                raise SystemExit(f"{members(mask)}: {result}, expected {expected}")
        result, stable = results[0], all(r == results[0] for r in results)
        exact = expected["status"] == "Reconstructed"
        unmet = () if exact else ("exact", "dependencies", "complete")
        given = adapt(mask, chosen, result, stable, fixtures, oracle)
        judge(f"mask {mask}", given, dict.fromkeys(unmet, FAILED))
        minimal = exact and not any(mask & w == w for w in winners)
        if exact:
            winners.append(mask)
        seen.append([mask, digest(result), given["subject"]["head"]])
        rows.writerow([mask, " + ".join(members(mask)), result["status"],
                       result.get("missing", ""), exact, minimal])
    print(f"collective: 32 subsets, {orders} orders, {len(winners)} exact")
    return table.getvalue().encode(), seen


def quarantine(local, fixtures, oracle):
    """A set that suffices, and one packet from outside it that is altered or
    not authorized, at every place in the order."""
    def packet(name):
        return fixtures["packets"][NAMES.index(name)]

    pairs = runs = 0
    for mask in range(32):
        expected = expected_for(mask)
        if expected["status"] != "Reconstructed":
            continue
        group = [(n, packet(n)) for n in members(mask)]
        for outsider in (n for n in NAMES if n not in members(mask)):
            altered = deepcopy(packet(outsider))
            altered["body"]["records"][0]["payload"] = "changed"
            for extra, allowed, reason in (
                ((outsider, altered), NAMES, "unverifiable"),
                ((outsider, packet(outsider)), members(mask), "denied"),
            ):
                aside = [{"from": outsider, "packet": digest(extra), "reason": reason}]
                for place in range(len(group) + 1):
                    result = recover(local, group[:place] + [extra] + group[place:], allowed)
                    if (not agrees(result, expected, oracle["history"])
                            or result["quarantined"] != aside):
                        raise SystemExit(f"{members(mask)} and {outsider}, {reason}: {result}")
                    runs += 1
            pairs += 1
    print(f"quarantine: {pairs} pairings, altered and denied, {runs} runs")
    conflict = [("James", packet("James")), ("Astra", packet("Astra")),
                ("James", fixtures["conflict"])]
    orders = [recover(local, order, NAMES) for order in permutations(conflict)]
    if any(r["status"] != "Disputed" or r["quarantined"] for r in orders):
        raise SystemExit("a signed conflict was not a dispute")
    print(f"quarantine: a signed conflict is a dispute in {len(orders)} orders")
    return {"pairings": pairs, "runs": runs, "conflict_orders": len(orders)}


def sign(word, body):
    return {"body": body, "sig": lab_signature(word, DOMAIN, body)}


def signed_cases(local, fixtures, oracle):
    records = {r["id"]: r for r in fixtures["basis"]}
    for packet in fixtures["packets"]:
        records.update({r["id"]: r for r in packet["body"]["records"]})
    claim = dict(SCOPE, through=TARGET, base=digest(fixtures["basis"]), hashes=[digest(records[i]) for i in PARENTS])
    trust = dict(local, issuer=public("issuer"), keys={n: public(n) for n in [*NAMES, "Nox"]})

    def sent(name, carried, body=claim, issuer="issuer"):
        return name, sign(name, {"name": name, "receipt": sign(issuer, body), "records": carried})

    def good(name):
        return sent(name, [records[i] for i in HOLDS[NAMES.index(name)]])

    def altered(number):
        return dict(records[number], payload="changed")

    james, fable, astra = good("James"), good("Fable"), good("Astra")
    full, dispute = outcome(set(LOST)), "Disputed"
    last = dict(claim, hashes=[*claim["hashes"][:5], "00" * 32])
    shorter = dict(claim, through=104, hashes=claim["hashes"][:5])
    longer = dict(claim, through=106, hashes=[*claim["hashes"], "11" * 32])

    def other_102(body):
        return dict(body, hashes=[*body["hashes"][:2], "00" * 32, *body["hashes"][3:]])

    def unattested(through):
        return {"status": "Unattested", "establishes": "nothing", "attested": through}

    broken = sent("Nox", [], last)
    broken[1]["sig"] = "00" * 64
    # Name, packets, who may present, expected answer, expected reasons.
    cases = [
        ("one bad record beside one that is needed",
         [james, fable, sent("Nox", [altered(104), records[105]])], full, ["not in the history"]),
        ("the bad record is the only copy",
         [fable, sent("Nox", [altered(102), records[105]])], outcome({103, 104, 105}),
         ["not in the history"]),
        ("a record from outside the interval",
         [james, astra, sent("Nox", [dict(records[105], id=106)])], full, ["not attested"]),
        ("a statement about another worldline",
         [james, astra, sent("Nox", [], dict(claim, world="B"))], full, ["foreign"]),
        ("a statement whose digests are not a list",
         [james, astra, sent("Nox", [], dict(claim, hashes=dict.fromkeys(claim["hashes"], 0)))], full, ["malformed"]),
        ("a statement whose digests are empty",
         [james, astra, sent("Nox", [], dict(claim, hashes=[None] * 6))], full, ["malformed"]),
        ("the same history in a statement with one more field",
         [james, astra, sent("Nox", [], dict(claim, epoch=2))], full, []),
        ("a shorter statement that agrees", [james, astra, sent("Nox", [], shorter)], full, []),
        ("a longer statement that agrees",
         [james, astra, sent("Nox", [], longer)], dict(full, beyond=106), []),
        ("a statement that ends where the local history does",
         [sent("Nox", [], dict(claim, through=101, hashes=claim["hashes"][:2]))], expected_for(0), []),
        ("only a shorter statement, and every record",
         [sent("Nox", [records[i] for i in LOST], shorter)], unattested(104),
         ["not attested"]),
        ("only a statement that ends at 102",
         [sent("Nox", [records[102]], dict(claim, through=102, hashes=claim["hashes"][:3]))],
         unattested(102), []),
        ("another end, in a packet with a broken signature",
         [james, astra, broken], dispute, ["unverifiable"]),
        ("another end, in a packet without a list of records",
         [james, astra, sent("Nox", 7, last)], dispute, ["malformed"]),
        ("a shorter statement with another record",
         [james, astra, sent("Nox", [], other_102(shorter))], dispute, []),
        ("a longer statement with another record",
         [james, astra, sent("Nox", [], other_102(longer))], dispute, []),
        ("a statement about another store",
         [james, astra, sent("Nox", [], dict(claim, store="echo-2"))], full, ["foreign"]),
        ("a statement by an unknown issuer",
         [james, astra, sent("Nox", [], last, "someone")], full, ["unverifiable"]),
        ("a signed packet without a list of records",
         [james, astra, sent("Nox", 7)], full, ["malformed"]),
        ("a statement that names too few records",
         [james, astra, sent("Nox", [], dict(claim, hashes=[]))], full, ["malformed"]),
        ("a packet that names another sender",
         [james, astra, ("Nox", sign("Nox", dict(fable[1]["body"])))], full, ["unverifiable"]),
        ("two statements with different ends",
         [james, astra, sent("Nox", [], last)], dispute, []),
        ("two statements, and too few records",
         [james, sent("Nox", [], last)], dispute, []),
        ("a statement that excludes the local basis",
         [sent("Nox", [], dict(claim, base="00" * 32))], dispute, []),
        ("a statement that excludes a record of the local basis",
         [sent("Nox", [], dict(claim, hashes=["00" * 32, *claim["hashes"][1:]]))], dispute, []),
    ]
    trials = [(*case, [*NAMES, "Nox"]) for case in cases]
    trials.append(("an incompatible statement from a denied sender",
                   [james, astra, sent("Nox", [], last)], full, ["denied"], NAMES))
    for name, packets, expected, reasons, allowed in trials:
        results = [recover(trust, order, allowed) for order in permutations(packets)]
        for result in results:
            if expected == dispute:
                right = result["status"] == dispute and result["establishes"] == "nothing"
            else:
                right = agrees(result, expected, oracle["history"])
            if not right or [q["reason"] for q in result["quarantined"]] != reasons:
                raise SystemExit(f"{name}: {result}")
            if result != results[0]:
                raise SystemExit(f"{name}: the order of arrival changed the answer")
        print(f"signed: {name}: {results[0]['status']}, set aside: {reasons}")
    try:
        recover(dict(trust, frontier="00" * 40), [james, astra], NAMES)
    except ValueError:
        return len(trials)
    raise SystemExit("a store that does not fit its frontier was used")


def controls(local, fixtures, oracle):
    """Yields name, what Axio is given, and the obligations it must miss."""
    packets = [(n, p) for n, p in zip(NAMES, fixtures["packets"], strict=True)]
    first = packets[0]

    def trial(sent, allowed=NAMES, mask=31, aside=()):
        return adapt(mask, sent, recover(local, sent, allowed), True, fixtures, oracle, aside)

    def fails(*laws):
        return dict.fromkeys(laws, FAILED)

    altered = deepcopy(first)
    altered[1]["body"]["records"][0]["payload"] = "changed"
    renamed = ("Fable", first[1])
    # Set aside and said so: the other four suffice, and the claim is theirs.
    yield "denied, declared", trial(packets, NAMES[1:], 30, [(digest(first), "denied")]), {}
    yield ("altered, declared",
           trial([altered, *packets[1:]], NAMES, 30, [(digest(altered), "unverifiable")]), {})
    # Set aside and passed over: the claim names five witnesses.
    yield "denied", trial(packets, NAMES[1:]), fails("quarantine")
    yield "altered", trial([altered, *packets[1:]]), fails("inventory", "quarantine")
    yield "misattributed", trial([renamed, *packets[1:]]), fails("inventory", "quarantine")
    yield "omitted", trial(packets[:4]), fails("inventory")
    yield "duplicated", trial([*packets, first]), fails("inventory")
    yield ("disputed", trial([*packets, ("James", fixtures["conflict"])]),
           fails("inventory", "classification", "exact", "dependencies"))
    forged = deepcopy(recover(local, packets, NAMES))
    forged["candidate"][-1]["payload"] = "changed"
    yield ("forged history", adapt(31, packets, forged, True, fixtures, oracle), fails("exact"))
    stronger = dict(recover(local, packets[:2], NAMES), establishes="transactions")
    yield ("claims more than it has", adapt(3, packets[:2], stronger, True, fixtures, oracle),
           fails("classification", "exact", "dependencies", "complete"))
    yield "order-dependent", adapt(
        31, packets, recover(local, packets, NAMES), False, fixtures, oracle), fails("order")
    yield "observation missing", without(trial(packets), "complete"), {"complete": MISSING}


def run():
    fixtures, oracle = fixture("fixtures.json"), fixture("oracle.json")
    if digest(fixtures) != oracle["fixture"]:
        raise SystemExit("the fixtures are not the sealed ones")
    local = {k: fixtures[k] for k in ("basis", "frontier", "issuer", "keys")}
    table, seen = subsets(local, fixtures, oracle)
    summary = {"subsets": digest(seen), **quarantine(local, fixtures, oracle),
               "signed_cases": signed_cases(local, fixtures, oracle)}
    receipts = {}
    for name, given, expected in controls(local, fixtures, oracle):
        receipts[name] = judge(name, given, expected)
        print(f"collective control: {name}: {'not eligible, ' + str(expected) if expected else 'eligible'}")
    return {"subsets.csv": table, "collective-receipts.json": canon(receipts),
            "collective-summary.json": canon(summary)}
