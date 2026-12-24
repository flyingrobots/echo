<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Lab for witnessed commitments and causal reconstruction

This is material for two RFCs, whose direction the owner has adopted, in part as provisional: [Witnessed commitments](../witnessed-commitments-rfc.md) and [Causal reconstruction](../causal-reconstruction-rfc.md). No Echo code uses it, and it uses none of Echo's.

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

**One witness.** 34 trials. In 28 of them a statement, or none, is presented, the store restarts, and it is presented again: rollbacks of one, two and eight commits, intact logs, other successors and parents, other lineages and worldlines, a replica that is behind, statements from before and after one or two forks and beyond what a fork record knew, statements that are altered, not durable, refused, or signed with an untrusted key or that of another lineage, a store closed by its own check, no witness, and a denied caller. Six go on to a repair, a wrong repair, a fork, a fork after an unnoticed loss, a revoked key, and a history that changes during the inspection. An observer reads the store's log and the count at its admission port. Fifteen controls run a wrong procedure on every trial, and three change the evidence.

**Five witnesses.** All 32 sets, in all 326 orders of arrival. Sixteen restore the history.

**Quarantine.** Each of the 27 pairings of a sufficient set with a witness outside it, once with an altered packet and once with a denied sender, at every place in the order: 214 runs. The history is restored each time and the packet is set aside with its reason. A signed conflict is a dispute in all six orders. 26 further sets of signed packets, in every order, cover what the fixtures cannot: a bad record in a good packet, a statement about another store or worldline or by another issuer, a malformed packet, a false sender name, statements about shorter and longer intervals, statements that exclude each other or the local basis, and such a statement inside a packet that is itself invalid. Twelve trials go to Axio. Two of them set a packet aside, say so, and are eligible. The other ten are not, each for the obligation named in advance.

Every expected result comes from how the case was built: the table of which witness holds which record, the parents of each record, and the digest of the original history. None comes from the recovery under test.

## What was changed from the first version

The first version stopped at the first packet that was denied or invalid, and a separate script showed the corrected behavior. The corrected behavior is now the only one. In addition:

- the local check of the first experiment is only that log and frontier fit, since its statements were signed over the records of the first WAL model;
- a record that does not belong to the history is set aside by itself, not with its whole packet;
- a statement that excludes the local basis is a dispute, not a foreign statement;
- an incomplete answer names records that are held but wait for a parent;
- every answer says what it establishes;
- the issuer's statement is judged apart from its packet, and at every place that two statements share;
- a loss of more than one commit is found, a fork supersedes older statements, and a hold can end;
- the order of the records is found from their parents and no longer assumed.

The table of the 32 sets came out the same.

## What it does not show

- The issuer stands for Echo. Echo signs nothing today. A public key in a fixture is not a source of trust.
- The extra signed cases use keys made from words in the source. They prove nothing outside this lab.
- There is no network, no storage, no discovery and no real permission check. Holds are entries in memory and block no write. The store and its admission port are small stand-ins, so that nothing was submitted here is no evidence about Echo.
- The lab for several witnesses knows no lineage and no forks.
- A list that names every record of the history comes with each statement. Echo has no such list.
- The adapter is trusted. It decodes the evidence, checks the signatures and makes the claims. Axio decides whether the claims meet the policy. An Axio that reads Echo's records by itself does not exist yet, and a receipt from this lab must not be read as one from it.
- The code is no parser for hostile input.
