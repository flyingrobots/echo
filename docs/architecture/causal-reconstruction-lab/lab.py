# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Runs both experiments and has Axio's evaluator judge them.

    python3 -B lab.py verify    rebuild everything, compare with evidence/
    python3 -B lab.py write     rebuild everything, write evidence/

It needs the package `cryptography`, pinned in requirements.txt, and stops
without it: no signature is ever taken as checked when it was not.
"""

import json
import sys
from hashlib import sha256
from pathlib import Path

HERE = Path(__file__).resolve().parent
# The WAL model, and through it the one copy of Axio's evaluator.
sys.path.insert(0, str(HERE.parent / "wal-v2-model"))

try:
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.asymmetric.ed25519 import (
        Ed25519PrivateKey,
        Ed25519PublicKey,
    )
except ImportError:
    raise SystemExit("the lab needs the packages in requirements.txt to check signatures")

import model  # noqa: E402

canon = model.canonicalize_bytes


def digest(value):
    return sha256(canon(value)).hexdigest()


def fixture(name):
    return json.loads((HERE / "fixtures" / name).read_text())


def signed_by(public, domain, body, signature):
    """Whether `signature` is that of the key `public` over `body`."""
    try:
        key = Ed25519PublicKey.from_public_bytes(bytes.fromhex(public))
        key.verify(bytes.fromhex(signature), domain + canon(body))
        return True
    except (InvalidSignature, ValueError, TypeError):
        return False


# Cases the fixtures cannot hold, since the keys that signed those were thrown
# away, are signed with keys made from public words. They prove nothing outside
# this lab.


def key(word):
    return Ed25519PrivateKey.from_private_bytes(sha256(b"not a secret: " + word.encode()).digest())


def public(word):
    return key(word).public_key().public_bytes_raw().hex()


def lab_signature(word, domain, body):
    return key(word).sign(domain + canon(body)).hex()


def bundle(target, base, observed, laws):
    """What Axio is given: the adapter's claims about `observed`. The
    adapter is trusted. Axio never sees a record or a signature."""
    head = digest(observed)
    identity = {
        "repository": "flyingrobots/echo", "pull_request": "synthetic", "target": target,
        "base": base, "head": head, "integration": "lab-3",
    }
    return {
        "schema": "axio.m0.2.input/1",
        "subject": dict(identity, id=head),
        "context": {
            "evaluation_tick": 2, "window_start_tick": 0, "window_end_tick": 2,
            "trusted_producers": {law: ["adapter"] for law in laws}, "trusted_grant_issuers": [],
        },
        "policy": {
            "id": f"{target}-3", "semantics": "baseline", "required": list(laws),
            "dependencies": [], "exception_allowed": [],
        },
        "grant": None,
        "observations": [
            dict(identity, identity=f"{law}-{head}", obligation=law, producer="adapter", tick=1,
                 attempt=1, collection="complete", outcome="success" if met else "failure")
            for law, met in laws.items()
        ],
    }


def without(given, law):
    kept = [o for o in given["observations"] if o["obligation"] != law]
    return dict(given, observations=kept)


FAILED, MISSING = "evidence.failed", "evidence.missing"


def judge(name, given, expected):
    """Evaluates `given` and stops unless exactly the obligations in
    `expected` are unmet, each for the reason named there."""
    code, receipt = model.evaluator.evaluate_document(given)
    if code:
        raise SystemExit(f"{name}: {receipt}")
    unmet = {o["id"]: o["reason"] for o in receipt["obligations"] if o["state"] != "met"}
    if unmet != expected or receipt["effective_eligibility"] is not (not expected):
        raise SystemExit(f"{name}: Axio reports {unmet}, expected {expected}")
    return receipt


def main(argv):
    if argv not in (["verify"], ["write"]):
        raise SystemExit(__doc__)
    import collective
    import witnessed

    model.check_vendored()
    files = {**witnessed.run(), **collective.run()}
    for name, content in files.items():
        path = HERE / "evidence" / name
        if argv == ["write"]:
            path.write_bytes(content)
        elif path.read_bytes() != content:
            raise SystemExit(f"{name} differs from what this run built")
    print("evidence", "written" if argv == ["write"] else "matches")


if __name__ == "__main__":
    # The experiments import this file by name. Give them the same module.
    sys.modules["lab"] = sys.modules["__main__"]
    main(sys.argv[1:])
