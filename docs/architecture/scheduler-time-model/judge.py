# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Judges the observations of the Silent Scheduler Experiment with Axio.

    python3 -B judge.py <observations.json> <directory of Axio's evaluator>

The observations come from Echo's test `silent_scheduler`. This program does
not use the comparison in that test: it derives the obligations again from the
raw rows, and Axio's evaluator decides whether they are met. It exits with an
error if the result is not the one written down in KNOWN or in a control.
"""

import json
import sys
from hashlib import sha256
from pathlib import Path

LAWS = (
    "inventory",  # every workload ran under every schedule, once
    "admission-order",  # the same members are decided in the same passes
    "semantic-commitments",  # the same commits and tick receipts
    "state",  # the same final state
    "restart-decisions",  # the same decisions with and without a restart
    "fairness",  # no category runs twice in a row while the other has more than void work
    "traces",  # a host that did not restart counts every pass it ran
    "simulation-time",  # the application's own clock is the same
)
UNIFORM = (0, 1, 2, 1000)
SEEDS = (1, 2, 3, 4)
LIVE = [str(n) for n in UNIFORM] + [f"random-{s}" for s in SEEDS]
RESTARTED = [f"{n}+restart" for n in UNIFORM] + [f"random-{s}+restarts" for s in SEEDS]

ORDER = ("admission-order", "semantic-commitments", "state", "restart-decisions")
# KNOWN DEFECT: the obligations each workload breaks today. A repair empties
# the lists, as it empties KNOWN_VIOLATIONS in the test.
KNOWN = {
    "one intent, then one that follows it": ("semantic-commitments",),
    "two competing categories": ORDER,
    "two heads on one worldline": ORDER,
    "two heads on two worldlines": ORDER,
    "refusals": ORDER,
    "deferred work": ORDER,
    "a commit nobody submitted": ORDER,
    "simulation time as application state": ORDER,
    # The Action only reads, so either order leaves the same state.
    "attempts without a commit": ("admission-order", "semantic-commitments", "restart-decisions"),
    # Both are decided in one pass, so only the winner changes.
    "two Actions for one node": ("semantic-commitments", "state", "restart-decisions"),
    "a stop while both categories wait": ORDER,
    "a turn that is only void": (),
}


def laws_of(rows):
    by_name = {row["schedule"]: row for row in rows}
    names = [row["schedule"] for row in rows]
    laws = dict.fromkeys(LAWS, True)
    laws["inventory"] = sorted(names) == sorted(LIVE + RESTARTED)
    base = by_name["0"]
    for row in rows:
        laws["admission-order"] &= row["admission"] == base["admission"]
        laws["semantic-commitments"] &= (row["commits"], row["tick_receipts"]) == (
            base["commits"], base["tick_receipts"])
        laws["state"] &= row["final_state"] == base["final_state"]
        laws["simulation-time"] &= row["clock"] == base["clock"]
        laws["traces"] &= row["restarts"] > 0 or (
            row["global_tick"] + base["passes"] == base["global_tick"] + row["passes"])
        contested = row["contested"]
        laws["fairness"] &= not any(
            b[0] == a[0] + 1 and a[2] == b[2] and not b[3]
            for a, b in zip(contested, contested[1:]))
    for live, restarted in zip(LIVE, RESTARTED):
        if live in by_name and restarted in by_name:
            laws["restart-decisions"] &= (
                by_name[live]["decisions"] == by_name[restarted]["decisions"])
    return laws


def bundle(rows, subject=None):
    """The document Axio evaluates. The adapter is trusted: Axio judges its
    claims and never sees a run."""
    laws = laws_of(rows)
    raw = json.dumps(rows, sort_keys=True, separators=(",", ":")).encode()
    head = sha256(raw).hexdigest()
    identity = {
        "repository": "flyingrobots/echo", "pull_request": "synthetic",
        "target": "scheduler-time", "base": "silent-scheduler-1", "head": head,
        "integration": "judge-1",
    }
    return {
        "schema": "axio.m0.2.input/1",
        "subject": dict(identity, id=head) if subject is None else subject,
        "context": {
            "evaluation_tick": 2, "window_start_tick": 0, "window_end_tick": 2,
            "trusted_producers": {law: ["adapter"] for law in LAWS},
            "trusted_grant_issuers": [],
        },
        "policy": {
            "id": "scheduler-time-1", "semantics": "baseline", "required": list(LAWS),
            "dependencies": [], "exception_allowed": [],
        },
        "grant": None,
        "observations": [
            dict(identity, identity=f"{law}-{head}", obligation=law, producer="adapter", tick=1,
                 attempt=1, collection="complete", outcome="success" if met else "failure")
            for law, met in laws.items()
        ],
    }


def transparent(rows):
    """What a repaired Echo would report: every run has the causal results of
    the first one, and its own trace."""
    base = next(row for row in rows if row["schedule"] == "0")
    return [
        dict(base, schedule=row["schedule"], silent=row["silent"], restarts=row["restarts"],
             passes=base["passes"] + row["silent"],
             global_tick=base["global_tick"] + row["silent"])
        for row in rows
    ]


def controls(rows):
    """Each changes one thing in a repaired campaign, and names before it runs
    what Axio must report."""
    good = transparent(rows)
    last = good[-1]

    def with_last(**changes):
        return bundle([*good[:-1], dict(last, **changes)])

    failed = "evidence.failed"
    missing = "evidence.missing"
    yield "repaired", bundle(good), {}
    yield "removed-run", bundle(good[:-1]), {"inventory": failed}
    yield "repeated-run", bundle([*good, last]), {"inventory": failed}
    yield ("other-order", with_last(admission=last["admission"][::-1]),
           {"admission-order": failed})
    yield ("other-commit", with_last(commits=[*last["commits"][:-1], "00" * 32]),
           {"semantic-commitments": failed})
    yield "other-state", with_last(final_state=["00" * 32]), {"state": failed}
    yield "other-decision", with_last(decisions={}), {"restart-decisions": failed}
    yield "one-category-twice", with_last(contested=[
        [1, 1, "N", False], [2, 2, "N", False]]), {"fairness": failed}
    yield "lawful-second-turn", with_last(contested=[
        [1, 1, "N", False], [2, 2, "N", True]]), {}
    yield "passes-hidden", with_last(
        restarts=0, global_tick=last["global_tick"] + 1), {"traces": failed}
    yield "other-clock", with_last(clock=last["clock"] + 1), {"simulation-time": failed}
    without = bundle(good)
    without["observations"] = [
        o for o in without["observations"] if o["obligation"] != "fairness"]
    yield "missing-observation", without, {"fairness": missing}
    other = dict(bundle(good)["subject"], head="0" * 64, id="0" * 64)
    yield "other-subject", bundle(good, other), dict.fromkeys(LAWS, missing)


def judge(evaluator, name, document, expected):
    code, receipt = evaluator.evaluate_document(document)
    if code:
        raise SystemExit(f"{name}: {receipt}")
    unmet = {o["id"]: o["reason"] for o in receipt["obligations"] if o["state"] != "met"}
    if unmet != expected or receipt["effective_eligibility"] is not (not expected):
        raise SystemExit(f"{name}: Axio reports {unmet}, expected {expected}")
    print(f"{name}: {'eligible' if not unmet else 'not eligible, ' + ', '.join(sorted(unmet))}")


def main(argv):
    if len(argv) != 2:
        raise SystemExit(__doc__)
    sys.path.insert(0, str(Path(argv[1]).resolve()))
    import evaluator

    campaigns = {}
    for row in json.loads(Path(argv[0]).read_text()):
        campaigns.setdefault(row["workload"], []).append(row)
    if list(campaigns) != list(KNOWN):
        raise SystemExit(f"the workloads are {list(campaigns)}")
    for name, rows in campaigns.items():
        judge(evaluator, name, bundle(rows), dict.fromkeys(KNOWN[name], "evidence.failed"))
    for name, document, expected in controls(campaigns["two competing categories"]):
        judge(evaluator, f"control: {name}", document, expected)


if __name__ == "__main__":
    main(sys.argv[1:])
