<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Lab for witnessed commitments and causal reconstruction

This is proposal material for two RFCs: [Witnessed commitments](../witnessed-commitments-rfc.md) and [Causal reconstruction](../causal-reconstruction-rfc.md). No Echo code uses it, and it uses none of Echo's.

Run it from the root of the repository with Python 3.12 to 3.14. It needs the package `cryptography` for its signatures. The versions and hashes are pinned.

```sh
python3 -m venv /tmp/echo-lab
/tmp/echo-lab/bin/pip install --require-hashes --only-binary :all: -r docs/architecture/causal-reconstruction-lab/requirements.txt
/tmp/echo-lab/bin/python -B docs/architecture/causal-reconstruction-lab/lab.py verify
```

`verify` rebuilds everything, compares it with `evidence/`, and writes nothing. Without the package it stops with an error. It never skips a signature.

## Files

- `witnessed.py` has one witness, one signed commitment, and a store that may have lost it.
- `collective.py` has five witnesses with overlapping records, and one lost interval.
- `lab.py` runs both and hands the results to Axio's evaluator, which it takes from [the WAL v2 model](../wal-v2-model/README.md). There is one copy of Axio's files.
- `fixtures/` holds the signed inputs as they were first made: two statements, five packets, one conflicting packet, and the public keys. The private keys were thrown away. `oracle.json` holds the digest of the original history. Recovery is never given it.
- `evidence/` holds the table of all 32 sets of witnesses, the receipts of the controls, and digests of what is not kept.

## What it runs

**One witness.** Eight cases, each presented twice: a rollback, an intact log, a fork, another valid successor, an altered statement, no witness, and a denied caller with a short and with an intact log. Four more authentic statements settle nothing and hold nothing: one two commits ahead, one with another parent, one that is not durable, and one of a refusal. Eight controls alter the result, and Axio has to name what each one breaks.

**Five witnesses.** All 32 sets, in all 326 orders of arrival. Sixteen restore the history.

**Quarantine.** Each of the 27 pairings of a sufficient set with a witness outside it, once with an altered packet and once with a denied sender, at every place in the order: 214 runs. The history is restored each time and the packet is set aside with its reason. A signed conflict is a dispute in all six orders. Thirteen further sets of signed packets, in every order, cover what the fixtures cannot: a bad record in a good packet, a statement about another store or by another issuer, a malformed packet, a false sender name, and statements that exclude each other or the local basis. Twelve trials go to Axio. Two of them set a packet aside, say so, and are eligible. The other ten are not, each for the obligation named in advance.

Every expected result comes from how the case was built: the table of which witness holds which record, the parents of each record, and the digest of the original history. None comes from the recovery under test.

## What was changed from the first version

The first version stopped at the first packet that was denied or invalid, and a separate script showed the corrected behavior. The corrected behavior is now the only one. In addition:

- the local check of the first experiment is only that log and frontier fit, since its statements were signed over the records of the first WAL model;
- a record that does not belong to the history is set aside by itself, not with its whole packet;
- a statement that excludes the local basis is a dispute, not a foreign statement;
- an incomplete answer names records that are held but wait for a parent;
- every answer says what it establishes;
- the order of the records is found from their parents and no longer assumed.

The table of the 32 sets came out the same.

## What it does not show

- The issuer stands for Echo. Echo signs nothing today. A public key in a fixture is not a source of trust.
- The extra signed cases use keys made from words in the source. They prove nothing outside this lab.
- There is no network, no storage, no discovery and no real permission check. Holds are kept in memory. The lab never submits anything because it has nothing to submit to, which is no evidence about Echo.
- A list that names every record of the history comes with each statement. Echo has no such list.
- The adapter is trusted. It decodes the evidence, checks the signatures and makes the claims. Axio decides whether the claims meet the policy. An Axio that reads Echo's records by itself does not exist yet, and a receipt from this lab must not be read as one from it.
- The code is no parser for hostile input.
