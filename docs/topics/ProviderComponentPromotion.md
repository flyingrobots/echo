<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Provider component promotion

If you change the provider lowerer or verifier, or any other build input of
their components, your change needs a **promotion**: two independent builds
of the components in the designated builder must agree byte for byte, and
then one command writes those bytes and every digest that depends on them
into your working tree, for you to commit. This holds even when the bytes
come out unchanged, because the promotion record names the exact inputs it
was promoted for. The documented route for the two builds is the det-gates G4
job; the component contract also admits equivalent operator evidence from two
independent designated builds, which this page does not cover. This page is for a contributor who has never done one. It
explains what is promoted and why, then gives the procedure and the failures
you are likely to meet.

**Depends on:** the component contract in
[Echo Edict Provider Components v1](../../schemas/edict-provider/components/v1/README.md),
which owns the exact builder, the input projection format and the promotion
record's field contract. This page owns the contributor workflow.

> **Note:** The owner accepted a redesign on 2026-12-07 that separates source
> integration from publication through a protected `promotion-queue` and
> batched promotions. See the
> [promotion waiting room RFC](../architecture/promotion-waiting-room-rfc.md)
> and its [decision record, ADR 0027](../adr/0027-promotion-waiting-room.md).
> Queue activation is pending. Until its activation gates and acceptance witnesses
> pass, the per-PR workflow on this page stays in force and every step below
> applies unchanged.

## What a promoted component is

Echo ships two WebAssembly components that implement Ambyte's target-provider
worlds:

- `lowerer.echo-dpo.component.wasm`, built from `echo-edict-provider-lowerer`;
- `verifier.echo-dpo.component.wasm`, built from `echo-edict-provider-verifier`.

Both live in `schemas/edict-provider/components/v1/` and are committed as
bytes, not built on demand. The provider package
(`schemas/edict-provider/package/v1/`) names each component by SHA-256, and the
package digest and the manifest digest follow from those bytes.

The bytes are committed for two reasons:

- **Determinism.** A component's identity is its SHA-256. Rust and LLVM do not
  promise byte-identical code across hosts, so only bytes built in the
  designated `linux/amd64` builder image, twice, independently, and compared
  exactly count as the component. A local build is a structural witness, not
  the artifact.
- **Downstream pins.** The Ambyte compiler adopts Echo's provider package from
  an Echo merge commit (see ruling C010 in
  [one admission path decisions](../architecture/one-admission-path-decisions.md)),
  and Jim's CI checks out a pinned Echo commit and builds through that
  package. A component whose bytes changed without a promotion would break
  every digest they pin.

`promotion.json` is the single record of the promoted digests. xtask reads it
at compile time to know which component identity is approved, and the
`echo-wesley-gen` package goldens read it at test time, so no digest is
hand-copied into code.

## Which changes need a promotion

A change needs a promotion when it touches a build input of the components.
The inputs are listed in
[`inputs.paths`](../../schemas/edict-provider/components/v1/inputs.paths), a
generated file of `path <glob>` and `lock <name> <version> <source> <checksum>` lines.
It covers more than the provider crates, so read it before assuming a change
is outside it. On current `main` it lists:

- every file in the lowerer, verifier, `echo-edict-pure`,
  `echo-edict-semantic-bound` and `echo-edict-canonical` crates, `README.md`
  included;
- all of `xtask/src/**` and `xtask/Cargo.toml`;
- the `Cargo.toml` of other workspace crates xtask links, such as
  `crates/warp-core/Cargo.toml`;
- individual files the closure embeds from elsewhere, such as
  `crates/warp-core/tests/fixtures/content-address-v1/*.hex` and a package
  resource `.cbor`;
- the `Cargo.lock` closure, as `lock` lines; a change to an entry's version,
  source or checksum counts;
- `rust-toolchain*`, `.cargo/config*`, the workspace `Cargo.toml` and
  `.github/workflows/det-gates.yml`.

Ask the repository directly instead of reading the list:

```sh
cargo xtask provider-components status
```

It reads committed git objects only, not your working tree. It prints
`current` and exits 0 when the committed `promotion.json` was promoted for
exactly the committed inputs at `HEAD`, prints `pending` and exits 3 otherwise,
and fails with exit 1 when the record or the list is missing or malformed. It
says nothing about whether the component bytes themselves are right; that is
G4's and `regenerate --check`'s job. On
current `main`:

```text
current
```

To check another commit, pass `--rev`. For example, a commit that only appends
a line to `crates/echo-edict-provider-lowerer/README.md` reads `pending`,
because that README is an input. `scripts/component-promotion-status.sh [REV]`
gives the same answer with `git`, `jq`, Bash and `sha256sum` or `shasum`, and its `--digest REV`
form prints the input digest of `REV`:

```sh
scripts/component-promotion-status.sh --digest HEAD
```

```text
f22c90cd567b50968f45c134d14cfec7ac1ddd06b92061ac26dbe613ebdc906d
```

That value is what `promotion.json` records as `inputs` (see
[the promotion record](#the-promotion-record-and-its-inputs-digest)).

If you added a dependency or an embedded file, the list itself may be stale.
`status` does not detect that; this does:

```sh
cargo xtask provider-components inputs --check
```

```text
provider components: inputs current (schemas/edict-provider/components/v1/inputs.paths)
```

On a stale list it fails and names the drift; run
`cargo xtask provider-components inputs --write` and commit the result. Never
edit `inputs.paths` by hand.

## The det-gates G4 job

G4 is the reproducible-build gate in
[`det-gates.yml`](../../.github/workflows/det-gates.yml). The workflow runs on
every pull request and every push to `main`, but its `classify-changes` job
schedules G4 only when the changed paths (the pull request diff, or
`HEAD~1..HEAD` on a push) include a path that `det-policy.yaml` classes as
needing G4. That covers the provider crates and `schemas/edict-provider/**`,
but not every input: `.cargo/config*`, for example, is an input that falls
through to the noncritical class when changed on its own. A `pending`
projection therefore schedules G4 by itself: a step of `classify-changes`
reads the status of the checked-out commit and forces G4 (and so the
rehearsal) on.

| Job                                            | What it does                                                                                                                                                                                                                                                                                                                                                                |
| ---------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `G4 build candidate 1`, `G4 build candidate 2` | Each job checks out the exact head commit in a fresh container of the pinned `docker.io/library/rust@sha256:3914…` image and runs `cargo xtask provider-lowerer-component designated-build` and `provider-verifier-component designated-build`. It uploads `build<N>.{lowerer,verifier}.component.wasm` and `{lowerer,verifier}-hash<N>.txt`.                               |
| `G4 independent build comparison` | Downloads both candidates and compares the `warp-wasm` builds, the lowerer candidates and the verifier candidates (hash files by `diff`, bytes by `cmp`). On a `current` commit it then runs `cargo xtask provider-components regenerate --candidates . --check`, which audits all four candidates and checks the committed bytes, both manifests and the record. On a `pending` commit it skips that check (see [the base branch decides](#the-base-branch-decides)). It uploads everything as the `build-repro-artifacts` artifact, whether or not a step failed. |
| `Pending promotion rehearsal` | Runs only for a `pending` commit on a pull request into `promotion-queue`. It regenerates the promotion from the G4 artifacts in its own workspace (nothing is committed), then runs the component, package and resource tests and the C010 witness against those bytes. For a `current` commit it passes without running anything. It reports whenever G4 is due and fails unless the G4 comparison succeeded, so a skipped, cancelled or failed predecessor never satisfies it. |

The committed-bytes check installs nothing: it only compares. So on a pull
request whose change altered the component bytes but has not been promoted
yet, the commit is `pending` and the check does not run on the queue; on
`main` the pull request is refused (see
[the base branch decides](#the-base-branch-decides)). A `current` commit whose
head builds bytes other than the promoted ones fails the check, which lists
every stale output (see [Common failures](#common-failures)). The
`build-repro-artifacts` artifact of the run holds the bytes you promote
whichever way the run ended. If your change left the bytes identical, the
commit still reads `pending` until you promote from a run.

To find the run and download its artifact:

```sh
BRANCH="${BRANCH:?set BRANCH to your pull request branch}"
gh run list --repo flyingrobots/echo --workflow det-gates.yml --branch "$BRANCH" --limit 5
```

```sh
RUN_ID="${RUN_ID:?set RUN_ID to the det-gates run id}"
gh run download "$RUN_ID" --repo flyingrobots/echo --name build-repro-artifacts --dir g4-candidates
```

The directory then holds `build1.lowerer.component.wasm`,
`build2.lowerer.component.wasm`, the two verifier candidates, their four hash
files, and the `warp-wasm` builds with their hashes. `regenerate` reads the
component candidates and their hash files.

## What `regenerate` rewrites

```sh
cargo xtask provider-components regenerate --candidates <dir> --write \
  --run-id <det-gates run id> --source-commit <commit>
cargo xtask provider-components regenerate --candidates <dir> --check
```

(Synopsis; the procedure below gives copyable forms.)

Both modes first audit all four candidates and require the two builds of each
component to be byte-identical and to be two distinct files.

`--write` then:

1. checks that both G4 hash files of each component name the candidate's
   SHA-256;
2. checks that `--source-commit` has the same input digest as `HEAD`.
   Neither check authenticates the run id or the commit against the download:
   both are your assertion, recorded as given (det-gates does not yet record
   the built commit in its artifacts; see flyingrobots/echo#1339). Check them
   yourself, as the procedure below does;
3. writes the component bytes to `schemas/edict-provider/components/v1/` and
   to their `echo-wesley-gen` asset carriers;
4. regenerates the provider package and its manifest
   (`schemas/edict-provider/package/v1/provider-manifest.echo.json`) through
   `echo-edict-provider-package`, and resynchronizes the asset carriers;
5. rewrites `promotion.json`;
6. runs the `--check` pass over everything it wrote.

`--check` writes nothing. It reports every stale output in one pass: the
component bytes, the package and manifest, each digest in `promotion.json`,
and an `inputs` value that is not `HEAD`'s.

Neither mode regenerates the C010 witness or any golden that records
behaviour rather than a digest.

## The promotion record and its `inputs` digest

`regenerate --write` is the only writer of
[`promotion.json`](../../schemas/edict-provider/components/v1/promotion.json).
On current `main` it reads:

```json
{
    "apiVersion": "echo.provider-component-promotion/v1",
    "g4": {
        "runId": 47412999629,
        "sourceCommit": "03a0c7441f485a126c1c4cdc60ce97f30dde1a77",
        "lowererCandidateSha256": ["4559a84f…", "4559a84f…"],
        "verifierCandidateSha256": ["6be2887f…", "6be2887f…"]
    },
    "inputs": "f22c90cd567b50968f45c134d14cfec7ac1ddd06b92061ac26dbe613ebdc906d",
    "lowererSha256": "4559a84f…",
    "verifierSha256": "6be2887f…",
    "packageArtifactSha256": "ba3937dc…",
    "manifestRawSha256": "a3872fde…"
}
```

(Abridged: digests are shortened to eight characters and the arrays are
folded onto one line. Never edit the file by hand: `status` refuses any form other than the one
`regenerate` writes, and xtask then approves no component identity.)

- `g4` names the run that built the bytes, the commit it built, and both
  candidates' digests.
- `lowererSha256`, `verifierSha256`, `packageArtifactSha256` and
  `manifestRawSha256` are the promoted identities.
- `inputs` is the SHA-256 of the input projection: every tracked file matching
  an `inputs.paths` glob, as `<mode> <oid>\t<path>`, plus the `lock` lines,
  sorted, under a version line. The
  [component contract](../../schemas/edict-provider/components/v1/README.md#promotion-state)
  defines the exact bytes.

Because the projection is read from git objects, `inputs` answers one
question for any commit: were these bytes promoted for exactly this commit's
inputs? That is what `status` prints. A later change to any input, including
a comment or a README, makes the answer `pending` until the next promotion,
even when the component bytes would not change.

## The C010 witness is never regenerated

The C010 witness is the compiler-produced bounded-read package in
[`crates/warp-core/tests/fixtures/ambyte-node-atom-read/`](../../crates/warp-core/tests/fixtures/ambyte-node-atom-read/MANIFEST.json),
retained under ruling C010 of
[one admission path decisions](../architecture/one-admission-path-decisions.md).
Its manifest pins the Ambyte compiler commit and the Echo commits that
produced it, with the package's byte length and digests, and records separate
standalone evaluation evidence. The public compiler witness
(`scripts/verify-edict-provider-host-v1.sh witness`) compiles the bounded read
with the pinned compiler through the current provider and requires the
resulting package to equal the retained fixture byte for byte. It proves that
the provider still generates exactly the package the compiler commit `E`
produced under C010.

A promotion changes component digests, not that package, so `regenerate`
never touches the witness. If the witness fails after your change, your
provider now generates different package bytes for that program. Fix the
change, or treat the re-derivation as its own reviewed work under C010's
rules; never refresh the fixture to make a promotion pass.

## Why only one promotion can land at a time

Every promotion writes the same paths: the components, their asset
carriers, the package, the manifest and `promotion.json`. Two promotions in
flight usually conflict there, and `promotion.json` changes in every
promotion. More importantly, each promotion is valid only for the inputs it
was built from. When another promotion merges first and changes inputs, the
projection of your intended merge result is no longer the one your record
names, and your bytes were not built from it. G4 on your pull request keeps
building your branch head until your branch includes that change.

So land promotions one at a time, as a coordination rule: nothing enforces it.
When another promotion that changed inputs merges before yours, merge `main`
into your branch, push, and promote again from the new G4 run.

```mermaid
flowchart TD
  A[Change a build input] --> B{"provider-components status"}
  B -- current --> Z[No promotion needed]
  B -- pending --> C[Push; det-gates G4 builds two candidates]
  C --> D{"Candidates byte-identical?"}
  D -- no --> E[Fix the nondeterminism; push again]
  E --> C
  D -- yes --> F["Download build-repro-artifacts;<br/>regenerate --write"]
  F --> G[Commit and push the promotion]
  G --> H{"G4 equals checked-in bytes,<br/>status current?"}
  H -- yes --> I[Merge]
  H -- "no: an input changed<br/>or main moved" --> C
```

The diagram shows the loop in the procedure below; it omits the ordinary
review and CI gates every pull request also passes.

## External inputs at queue admission

For a pull request into `promotion-queue`, the Queue inputs job runs the
base branch's [verifier](../../scripts/admission/verify.ts) and
[inventory](../../scripts/admission/inventory.ts) against the proposed merge.
To inspect a committed candidate locally, run
`node --experimental-strip-types scripts/admission/run.ts .` from the
trusted checkout with Node 24. Replace the final dot with the candidate
checkout directory to compare another HEAD. The JSON log names the candidate
and reports each source, identity, criterion and result. Any refusal exits 1.
Missing lookups refuse admission, including public API rate limits.

The inventory binds the component scan and root Cargo lockfile. As a
conservative completeness check it also binds the entire recursive Git tree
(SHA-256 of NUL-delimited `git ls-tree -rz HEAD` entries excluding the
inventory, which must separately match the base). Even unrelated tree changes
require fresh review under this interim policy. A pin edit cannot approve
itself. Before activation, replace this broad check with an equally complete
classification of build and witness inputs and protect the workflow itself.

- The C010 host script pins the Ambyte compiler and four earlier Echo
  providers. The W9 and core-cost witness manifests still spell the renamed
  Ambyte repository as flyingrobots/amblicit. Verify each exact commit against
  the current main ref in its canonical repository.
- The Ambyte contract pair and host fixtures have reviewed SHA-256 values
  tied to upstream commits, including the former flyingrobots/edict origins.
  The verifier checks these local bytes and origin ancestry. A named release
  contract additionally requires a published tag and matching asset digest.
- The local Wesley generator consumes wesley-core 0.3.0-alpha.4 from crates.io.
  Cargo.lock records SHA-256
  `e7c00693d0a53ef708d3965b4d32ab02efd92fb3fabb5231c666d9209d3f32b6`.
  The inventory reports each external package in every tracked Cargo.lock,
  including experiments/echo-keep. Git entries retain the source and locked
  revision even when several packages share one commit.
  Archive availability and independent checksum verification remain open.
- Remaining fixture trees (including historical Wesley schemas, compiler
  captures and the xtask operation corpus) need individual provenance review.
  Rust 1.96.0, the 1.90.0 Wasm target, the digest-pinned Rust builder,
  mutable workflow actions and runner packages still lack complete publication
  evidence. These gaps block every queue admission until resolved. Ordinary
  pull requests into main keep the existing procedure.

## Automatic routing

Pull requests are routed by the files they change, so a contributor does not
choose the base branch (flyingrobots/echo#1343, for the `promotion-queue`
waiting room of flyingrobots/echo#1336). The default branch stays `main`.

- `scripts/route-pr.sh INPUTS_FILE [HEAD_CARGO_LOCK] < paths` is the
  classifier. It prints `promotion-queue` when any changed path matches a
  `path` glob of [`inputs.paths`](../../schemas/edict-provider/components/v1/inputs.paths)
  (or is that list), and `main` otherwise. Both sides of a rename count. A
  `Cargo.lock` change counts only when a `lock` entry of the closure is
  missing or different in the head lock (name, version, source and checksum);
  an unrelated bump goes to `main`. With no head lock to read, or when the
  file listing may be incomplete (a short listing, 3000 files, a control
  character in a path), it routes to the queue. It is pure; the glob syntax is
  the status script's.
- `.github/workflows/route-pr.yml` runs on `pull_request` (opened,
  reopened, synchronize, edited) with `permissions: contents: read` only, a
  checkout that keeps no credentials, and actions pinned to full SHAs. It is
  advisory: `scripts/route-pr-apply.sh` lists the files through the API,
  fetches the head as git objects to read its promotion state, and appends its
  verdict to the job summary. It never comments, labels or retargets. It
  classifies the delta the pull request shows against its own base, never the
  `current` or `pending` state of the branch head, so a queue that already holds
  pending changes does not make an unrelated pull request input-affecting; a
  coherent mixed pull request (source with its tests and docs) is one unit.
- **Trust boundary.** Under `pull_request` the workflow and the script come
  from the pull request's own branch, so its verdict is advisory and untrusted:
  a pull request can change either. The earlier `pull_request_target` form,
  which runs the base branch's copy, ended in `startup_failure` on every run
  (flyingrobots/echo#1685, still open as an account-level question). Enforcement
  must later be a ruleset-required workflow pinned to `main`, as a refusing
  check (flyingrobots/echo#1675 and #1659). Until then no pull request is
  routed to the queue, and `PROMOTION_ROUTING` is not read.
- Never retargeted: the queue-to-`main` promotion pull request (head
  `promotion-queue`), a same-repository `back-merge/*` or `promote/*` branch into the queue,
  and a pull request that promotes by hand (its head `status` is `current`)
  and so keeps `main`.
- The hand-promotion exemption reads the head's own list and record, so it is
  advisory like the rest of the router: only the component checks on the merge
  ref stop a pending commit from merging into `main`.
- Known limits, for the enforcement task to settle:
  a branch cut from the queue whose own delta is docs only classifies as
  `main`, and an enforcing router would retarget it to a base that its queue
  ancestry cannot merge into (the component checks refuse it there); any same-repository
  `promote/*` or `back-merge/*` branch name is exempt, which bounds trust to
  people with push access; and advisory mode gives a job-summary line, not a
  stable diagnostic code on the pull request.
- The router does nothing until the `promotion-queue` branch exists. GitHub
  runs a `pull_request` workflow from the pull request's merge commit, so the
  workflow comes from the pull request itself, not from the base branch: a
  pull request can add or change `route-pr.yml`, and the queue needs no copy of
  it to be routed to.
- The router's answer is advice. A pending commit on `main` is still refused
  by the component checks on the merge ref, so a wrong base cannot merge.

Tests: `scripts/tests/route_pr_test.sh` (the classifier fixtures, and that
every `path` line of the real list routes to the queue) and
`scripts/tests/route_pr_apply_test.sh` (the advisory verdicts against stub
`gh` and `git` commands, that nothing mutates the pull request, and the
workflow's trigger, permissions and pins).

## Promote your change

### Prerequisites

- Your source change is committed and pushed on a pull request branch.
- `gh` is authenticated for `flyingrobots/echo`.
- No other promotion is in flight (see
  [the previous section](#why-only-one-promotion-can-land-at-a-time)).

### Procedure

1. Confirm the list of inputs is current and that a promotion is pending:

    ```sh
    cargo xtask provider-components inputs --check
    cargo xtask provider-components status
    ```

    `status` prints `pending`. If it prints `current`, the committed record
    already names your committed inputs and no promotion is needed.

2. Make every other change to an input now, including any README text in the
   provider crates. An input change after the G4 run makes the promotion
   `pending` again, and `regenerate --write` refuses it. The crate READMEs
   can therefore quote only an already-promoted digest, never the one this
   promotion produces (see [Common failures](#common-failures)).

3. Push, and wait for the `det-gates` run on your head commit. Find it and
   note its run id:

    ```sh
    BRANCH="${BRANCH:?set BRANCH to your pull request branch}"
    gh run list --repo flyingrobots/echo --workflow det-gates.yml --branch "$BRANCH" --limit 5
    ```

    The two `G4 build candidate` jobs must pass. `G4 independent build comparison`
    compares only the two builds on a `pending` commit and passes if they
    agree. If G4 did not run, see
    [the det-gates G4 job](#the-det-gates-g4-job).

    Then read the commit the run built, and check that it is exactly your
    clean, committed `HEAD`:

    ```sh
    RUN_ID="${RUN_ID:?set RUN_ID to the det-gates run id}"
    SOURCE_COMMIT="$(gh run view "$RUN_ID" --repo flyingrobots/echo --json headSha --jq .headSha)"
    test "$SOURCE_COMMIT" = "$(git rev-parse HEAD)" && git diff --quiet HEAD && echo same
    ```

    For run 47412999629, `gh run view … --json headSha --jq .headSha` prints
    `03a0c7441f485a126c1c4cdc60ce97f30dde1a77`, the `g4.sourceCommit` of the
    current promotion. The `test` line prints `same`; if it prints nothing,
    push your latest commit and use that run instead.

4. Download the candidates:

    ```sh
    RUN_ID="${RUN_ID:?set RUN_ID to the det-gates run id}"
    gh run download "$RUN_ID" --repo flyingrobots/echo --name build-repro-artifacts --dir g4-candidates
    ```

5. Promote them, with `SOURCE_COMMIT` from step 3:

    ```sh
    RUN_ID="${RUN_ID:?set RUN_ID to the det-gates run id}"
    SOURCE_COMMIT="${SOURCE_COMMIT:?set SOURCE_COMMIT to the full commit G4 built}"
    cargo xtask provider-components regenerate --candidates g4-candidates --write \
      --run-id "$RUN_ID" --source-commit "$SOURCE_COMMIT"
    ```

6. Update the descriptive digests and the source commit in
   [the component contract README](../../schemas/edict-provider/components/v1/README.md),
   which is not an input, and add a `CHANGELOG.md` entry.

7. Commit only the promoted files and those docs, then push. Do not commit
   `g4-candidates/`.

### Verify the promotion

Run the first check after step 5, before you commit:

```sh
cargo xtask provider-components regenerate --candidates g4-candidates --check
```

It exits 0. For the candidates of the current promotion (det-gates run 47412999629) on current `main`, it prints:

```text
provider components: promotion current (schemas/edict-provider/components/v1/promotion.json)
```

On a stale output it exits 1 and lists every stale file and digest. Run the second after step 7, once the promotion is committed:

```sh
cargo xtask provider-components status
```

It prints `current`. (Before the commit it still reads `pending`, because it
reads the old `HEAD`.) Then run the
package goldens, which read `promotion.json`:

```sh
cargo test --locked -p echo-wesley-gen
```

The component contract asks for this run in the guarded Docker worker; the
generator `--check` commands alone do not exercise the package corpus pins.

After the push, `G4 independent build comparison` passes on the new head:
its two candidates equal the checked-in bytes.

## Exact candidate activation blocker

Keep the waiting-room protocol disabled on both targets. The protection
inspection on 2026-12-26 found the following effective branch rules.

| Target | Ruleset | Strict required checks | Merge queue |
| --- | --- | --- | --- |
| `main` | 9174777 | Off | Absent |
| `promotion-queue` | 28783412 | Off | Absent |

Echo is public and owned by a GitHub user. [GitHub merge queues](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/merging-a-pull-request-with-a-merge-queue)
require organization ownership. A workflow trigger cannot enable that service.

### Reproduce the read-only preflight

Run from the repository root with Rust 1.96 and authenticated GitHub CLI.
The diagnostic uses GET requests for ownership and effective rules. It
never submits a merge or changes a branch.

```sh
dir=$(mktemp -d)
rustc --edition=2021 --test scripts/candidate-preflight/main.rs -o "$dir/tests"
"$dir/tests"
rustc --edition=2021 scripts/candidate-preflight/main.rs -o "$dir/preflight"
"$dir/preflight"
```

Exit 1 means the diagnostic could not establish ownership or required check
configuration for at least one target. Exit 2 means the evidence was readable
and activation remains blocked. Neither outcome permits publication. Even a
future queue rule would require a separate demonstration on the protected
service.

### Why strict checks and a head pin fall short

[Strict checks](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches)
require the head branch to be up to date. The [merge API](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request)
can reject a replacement head through `sha`. It has no expected base or
checked tree parameter. [Required check selection](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks#conflicts-between-head-commit-and-test-merge-commit)
can fall back to head checks when the test merge has no status. A passing
context alone therefore cannot establish which tree was checked.

The regression models a history B → I → H. With H pinned, a divergent
base requires an update. If the base instead moves from B to I, H still
contains it. The modeled tree stays equal, but strictness and the head pin
alone do not invalidate the old base authorization. This is a predicate
test. It does not demonstrate a permitted fast-forward on either live
branch or a GitHub merge of a different tree.

Before activation, demonstrate on **each** target that the protected merge
accepts the checked candidate or its proven identical tree. Repeat with a
concurrent base advance and a head replacement separately. Both must
invalidate the old authorization at merge time. Retain the checked and landed
identities and both refusals as evidence for
[RFC section 9.3](../architecture/promotion-waiting-room-rfc.md#93-review-and-exact-integration-candidate).
Ordinary PR procedures remain unchanged.

## Promote the queue

> **Activation is gated.** The owner accepted the revised waiting-room RFC
> (`RFC-echo-promotion-waiting-room-editors-edition.md`) and its ADR
> (`ADR-echo-promotion-waiting-room.md`; flyingrobots/echo#1336) as the
> normative design. This section's pieces are only part of it: the queue must
> not accept routed pull requests, and the router stays advisory, until the
> RFC's activation gates (section 13) and acceptance witnesses (section 14)
> pass and an activation task says so. The batch protocol, the exclusive
> publication claim, exact-candidate integration, reconciliation, the
> external-publication gate and the triggers are separate tasks beyond
> flyingrobots/echo#1341. Follow the RFC and ADR for them; this page links
> them when they are in the repository.

> **Status.** The `promotion-queue` branch, its ruleset, the `promote-queue`
> run and the guard are the stage-4 pieces of
> [flyingrobots/echo#1336](https://github.com/flyingrobots/echo/issues/1336)
> (flyingrobots/echo#1341). **When to run this procedure is the owner's merge
> policy, which is not decided and not written here.** Nothing in CI starts it
> or enforces a cadence, and no rule here makes it wait for an external
> publication such as an Ambyte commit or a compiler pin. Until that policy is
> recorded in this section, do not promote the queue on your own initiative.

The queue is the branch `promotion-queue`. Source pull requests that change
component inputs land there without a promotion, one reviewed merge commit
each. One promotion later turns the whole batch into promoted bytes, and one
pull request carries the queue to `main` with a merge commit, never a squash,
so each pull request's history and evidence remain.

The branch is protected by the ruleset `promotion-queue` (id 28783412). It
copies the `main` ruleset (pull request required with thread resolution,
signed commits, no deletion, no force-push, the same required check names) and
has **no bypass actors**, so nobody, administrators included, skips a check.
Two deliberate differences from `main`: the queue allows only merge commits,
so a source pull request is never squashed into it, and it has no `creation`
rule, which with no bypass would stop anyone creating the branch.

| Piece                                                  | What it is                                                                                                                                                                                                                                                                       |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [`promote-queue.yml`](../../.github/workflows/promote-queue.yml) | `workflow_dispatch` only. Builds the components twice, independently, on the queue head with the same steps as G4, compares the builds, and uploads the `promotion-candidates` artifact with the run id and the commit built. It commits nothing. A failed run opens or updates the one `component-promotion-failure` issue. |
| [`promotion-guard.yml`](../../.github/workflows/promotion-guard.yml) | The `Promotion guard` job. On a pull request from `promotion-queue` into `main` it runs `scripts/promotion-guard.sh`; every other pull request passes untouched. |
| `scripts/promotion-guard.sh`                           | Refuses any commit on the queue that is not a `Merge pull request #N` merge listed in the pull request body, a back-merge of `main`, or a commit that touches only the regenerated set (component bytes, the provider manifest, the generation evidence, `promotion.json`, the contract README). A squash or direct commit fails. The job is **not yet a required check on `main`**: that is a `main` ruleset change for the owner, so until it is made the guard reports but does not block. It catches accidents (a squash, a direct commit, a stray path), not a forged merge subject by someone with push access: it checks paths and parents, not that the listed pull request exists or that component bytes are right (the committed-bytes checks do that). |

### Procedure

1. Dispatch the run on the queue head, and note its run id:

    ```sh
    gh workflow run promote-queue.yml --repo flyingrobots/echo
    gh run list --repo flyingrobots/echo --workflow promote-queue.yml --limit 3
    ```

    The run summary gives the exact commands of step 2. If a build
    comparison fails, nothing is promoted: read the `component-promotion-failure`
    issue, fix the cause through a normal pull request into the queue, and
    dispatch again.

2. On a branch off the queue head the run built (if the queue has moved
   since, dispatch again), download the candidates and
   promote, with the run id and commit from the run summary:

    ```sh
    RUN_ID="${RUN_ID:?set RUN_ID to the promote-queue run id}"
    SOURCE_COMMIT="${SOURCE_COMMIT:?set SOURCE_COMMIT to the queue head the run built}"
    git switch -c "promote/${SOURCE_COMMIT:0:12}" "$SOURCE_COMMIT"
    gh run download "$RUN_ID" --repo flyingrobots/echo --name promotion-candidates --dir g4-candidates
    cargo xtask provider-components regenerate --candidates g4-candidates --write \
      --run-id "$RUN_ID" --source-commit "$SOURCE_COMMIT"
    ```

    Commit the regenerated files (and, by hand, the contract README's descriptive digests; not `g4-candidates/`), push, and open a
    pull request into `promotion-queue`. The router never retargets a
    `promote/*` branch. It is a queue pull request like any other: its commit
    is `current`, so it passes today's committed-bytes checks.

3. When that pull request is merged into the queue, open the promotion pull
   request, from `promotion-queue` into `main`, with the list of merged pull
   requests in its body:

    ```sh
    git fetch origin main promotion-queue
    git log --first-parent --merges --format='- %s' origin/main..origin/promotion-queue
    ```

    The `Promotion guard` job refuses a body that omits a merged pull request.

4. Review three things: the promotion delta (read the diff of the `promote/*`
   pull request and run `regenerate --check` on the merge ref; the guard
   checks the paths of the commits on the queue's first-parent path and the
   parents of each merge, but it does not inspect the contents of a listed
   merge, so the diff review is yours); the resolution of any merge of `main`
   into the queue; and the gate results, Baker Street on the delta and the
   safety review.

5. Merge with a **merge commit**. The merge ref's CI is the check of the tree
   that lands: the build-and-check jobs rebuild the components and compare them
   with the committed bytes, and the C010 witness runs on it. If `main` moved
   an input and one of those fails, or GitHub reports a conflict, merge `main`
   into the queue through a pull request from a `back-merge/<sha12>` branch
   into `promotion-queue` (the router never retargets it), then dispatch the
   run again from the new queue head. Do not merge `main` into the queue
   otherwise.

The jobs of the promotion pull request see a `current` commit, so they run
today's committed-bytes checks. A `main` tip that merges the queue is
promoted. A merge commit also makes the queue's older commits reachable from
`main`: pin only validated `main` tips, never an arbitrary ancestor.

## Common failures

**`Check the exact committed bytes` fails in `G4 independent build comparison`.**
The commit is `current`, but the two candidates differ from the committed
bytes, manifests or record, and the step lists each stale output. It says
that this head builds different bytes from the ones you promoted. Compare the head G4 built with the `g4.sourceCommit` you
recorded, find the change between them, and promote again from the newest
run.

**`status` prints `pending` after you promoted, or `regenerate --check`
reports `inputs … is not HEAD's input digest`.** An input changed after the
promoted run: a later commit, a merge from `main`, or a README edit in a
provider crate. If the component bytes are unchanged, a fresh G4 run builds
the same bytes; promote again from it so `inputs` names the new head.

**`regenerate --write` refuses with `G4 built <commit>, whose inputs (…) are
not HEAD's (…)`.** `--source-commit` names a commit with different inputs
from your `HEAD`. Promote from a run that built your current inputs.

**The G4 candidates differ (`Lowerer reproducibility failure: Hashes differ!`
or `candidates differ: build1 … build2 …`).** The build is not deterministic.
Do not promote either candidate. Look for nondeterminism your change added, for
example hash-map iteration order in generated code, timestamps, or absolute
paths that escaped `--remap-path-prefix`, fix it and push again.

**`component sources changed without promotion: retarget to promotion-queue, or promote in this PR`.**
The commit is `pending` and the pull request's base is not `promotion-queue`.
The jobs `Build and check Edict provider lowerer`, `Build and check Edict
provider verifier` and `G4 independent build comparison` print this. Retarget
the pull request to `promotion-queue`, or promote in the pull request by
hand as [the procedure](#promote-your-change) describes. See
[the base branch decides](#the-base-branch-decides).

**A README quotes the component digest, and the README is an input.** The
crate READMEs `crates/echo-edict-provider-lowerer/README.md` and
`crates/echo-edict-provider-verifier/README.md` match the `inputs.paths`
globs, and both quote a component SHA-256. Writing the digest you just
promoted into either one changes the inputs after G4, so `status` reads
`pending` again and the next `regenerate --write` refuses the run. Put the
new digests in `schemas/edict-provider/components/v1/README.md`, which is not
an input. Bring the crate READMEs up to date only inside the next
component-changing pull request, before its G4 run, as
[flyingrobots/echo#1414](https://github.com/flyingrobots/echo/issues/1414)
does for the digests they quote now.

## The base branch decides

[flyingrobots/echo#1336](https://github.com/flyingrobots/echo/issues/1336)
plans a `promotion-queue` waiting room: source pull requests that change the
lowerer or verifier land on a `promotion-queue` branch without a promotion,
and one queue-to-`main` pull request carries a single G4 promotion for the
batch, so every validated `main` tip is promoted. This section is the CI
switch for it ([flyingrobots/echo#1339](https://github.com/flyingrobots/echo/issues/1339)).
The branch itself, its ruleset, the promote run and the merge policy are
not on `main` yet (flyingrobots/echo#1341); until they are, promote by hand
as described above, one promotion at a time.

The jobs switch on the pull request's base branch and the state of the
commit they check. `scripts/component-promotion-mode.sh BASE STATE` holds the
decision, and `scripts/tests/component_promotion_mode_test.sh` pins it.

| State of the checked commit | Base `promotion-queue` | Any other base, including `main` |
| --------------------------- | ---------------------- | -------------------------------- |
| `current`                   | Today's checks: build and compare to the committed bytes | Today's checks |
| `pending`                   | G4 compares the two builds; `Build and check Edict provider lowerer` and `verifier` build and audit only; `Pending promotion rehearsal` regenerates and tests | Refused with the retarget message |

The rehearsal runs the `host`, `package` and `witness` phases of
`scripts/verify-edict-provider-host-v1.sh` against the regenerated bytes, so
the host contract tests that load the components see the pending bytes too.
The required check names do not change. `Build and check Edict provider
lowerer` and `verifier` decide on the merge ref the job runs on, so they see
the state a merge would produce. G4 and the rehearsal decide on the pull
request head they build. A pull request that promotes by hand has a `current`
head and keeps the checks it has today, on any base.

Known limit: G4 does not rebuild the prospective merge tree of a pull request
into the queue. A change that `main` makes to an input after the pull request
branched is caught on the merge ref only by the build-and-check jobs of a
`current` commit, and by the queue-to-`main` promotion (flyingrobots/echo#1341),
which builds the queue head and checks the merge ref again.

> **Merge policy: reserved.** When the queue merges to `main`, and how
> external publications (Ambyte commits, compiler pins) gate that merge, is
> an owner decision that has not been made. It is not written here, and no
> check enforces a cadence or an external-dependency rule. The policy goes in
> this section when it is decided.

## Related

- [Echo Edict Provider Components v1](../../schemas/edict-provider/components/v1/README.md):
  the component contract, the builder, the projection format and the record's
  field contract.
- [`det-gates.yml`](../../.github/workflows/det-gates.yml) and
  `det-policy.yaml`: the G4 jobs and what triggers them.
- [One admission path decisions](../architecture/one-admission-path-decisions.md):
  ruling C010 and the compiler's adoption of Echo's package.
