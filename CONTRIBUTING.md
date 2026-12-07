<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Contributing to Echo

Welcome, chrononaut! Echo thrives when timelines collaborate. Please read this guide before diving in.

## Table of Contents

- [Contributing to Echo](#contributing-to-echo)
    - [Table of Contents](#table-of-contents)
    - [Project Philosophy](#project-philosophy)
    - [Getting Started](#getting-started)
    - [Branching \& Workflow](#branching--workflow)
    - [Testing Expectations](#testing-expectations)
    - [Documentation \& Telemetry](#documentation--telemetry)
    - [Submitting Changes](#submitting-changes)
        - [Changelog](#changelog)
    - [Code Style](#code-style)
        - [Git Hooks (recommended)](#git-hooks-recommended)
            - [Partial Staging \& rustfmt](#partial-staging--rustfmt)
    - [Communication](#communication)

## Project Philosophy

Echo is a deterministic WARP runtime over witnessed causal history. We
prioritize:

- **Causal integrity**: admission, transitions, frontiers, receipts, and
  witnesses remain explicit.
- **Executable evidence**: behavior and invariants are proved by focused tests,
  gates, schemas, or artifact checks.
- **Bounded interfaces**: application nouns stay in authored contracts and
  adapters; Echo core exposes generic causal and optic boundaries.

## Getting Started

1. Clone the repo and run `cargo check` to ensure the Rust workspace builds.
2. Read `docs/architecture/outline.md`.
3. Review `AGENTS.md` for architecture, Git safety, and the executable-claim loop before touching runtime code.
4. Optional: develop inside the devcontainer for toolchain parity with CI.
    - Open in VS Code → "Reopen in Container" (requires the Dev Containers extension).

- The container includes Rust 1.96.0 (via `rust-toolchain.toml`), clippy/rustfmt, Node, and gh.
- Post-create installs the pinned toolchain (no override); wasm32 target and components are added automatically.

## Branching & Workflow

- Keep `main` pristine. Create feature branches like `echo/<feature>` or `timeline/<experiment>`.
- Before starting work, ensure `git status` is clean. If not, resolve or coordinate with the human operator.
- Keep change-local design, test plans, review state, and follow-up work in the
  GitHub issue or pull request. Record durable architectural decisions in the
  semantically named current document that owns the concept, following
  `docs/DOCUMENTATION_STANDARDS.md`.

## Testing Expectations

- Write tests before or alongside code changes.
- Use narrow local slices while iterating. For example:
    - `cargo xtask test-slice strand`
    - `cargo xtask test-slice settlement`
    - `cargo xtask test-slice observation`
    - `cargo xtask test-slice neighborhood`
    - `cargo xtask test-slice warp-core-smoke`
- Avoid broad filtered commands such as `cargo test -p warp-core settlement`
  during normal development. Cargo still compiles and launches every
  `warp-core` integration-test binary before applying that runtime filter.
- The broader local gate must pass before PR submission.
- Add unit or integration coverage that directly witnesses new logic and
  invariants.
- For WASM work, install the required target with
  `rustup target add wasm32-unknown-unknown` and use the crate-specific build
  instructions for the surface you are changing.

## Documentation & Telemetry

- Update relevant docs in `docs/` whenever behavior or architecture changes.
- Record durable architectural decisions with their owning concept under
  `docs/DOCUMENTATION_STANDARDS.md`. Keep change-local rationale in the issue or
  pull request; treat `docs/adr/` as a closed historical archive.
- If you change the provider lowerer or verifier, or anything they build
  from, the checked-in components need a promotion. Follow
  [Provider component promotion](docs/topics/ProviderComponentPromotion.md).
  Promoting the `promotion-queue` branch to `main` follows the owner's merge
  policy; read the "Promote the queue" section of that page first.
  A pull request whose components are not yet promoted passes CI only on the
  `promotion-queue` base; on `main` it is refused with a retarget message.

## Submitting Changes

1. Run `cargo fmt`, focused `cargo xtask test-slice …` checks for the changed surface, and the appropriate broader local gate (`cargo xtask pr-preflight` before PRs).
2. Commit with conventional commit messages: `type(scope): summary` (e.g., `fix(warp-core): prevent NaN propagation`).
3. Push your branch and open a PR. Include:
    - Summary of changes and motivation.
    - Tests performed.
    - Any timeline or determinism considerations.
    - A `## Changelog` section (see [Changelog](#changelog)).
4. Request review from maintainers (see CODEOWNERS).

### Changelog

Pull requests do not edit `CHANGELOG.md`. Describe the user-visible change in
the PR description's `## Changelog` section instead, as one or more paragraphs
or a Markdown list. For a change with no user-visible effect, write
`none: <reason>`, for example `none: CI configuration only`.

The `PR Changelog` CI check fails when the section is missing or empty, or when
the PR edits `CHANGELOG.md`. At release time, a release PR from a `release/*`
branch runs
`python3 scripts/changelog_sections.py release <previous-tag> <release-commit> <version> --write`,
which lists the PRs merged on `main`'s first-parent line between the two refs,
extracts their `## Changelog` sections and writes the new release section. Only
`release/*` branches in this repository (not in a fork) may edit `CHANGELOG.md`.

Transition: pull requests opened before this rule merged (`EDIT_CUTOFF` in
`scripts/changelog_sections.py`) keep their existing
`CHANGELOG.md` edits and are not rewritten. The existing Unreleased entries stay
until the next release folds them into its section.

## Code Style

- Rust code must pass `cargo fmt` and `cargo clippy` without warnings.
- TypeScript packages live in `packages/` and `apps/`; follow local lint configs.
- Avoid non-deterministic APIs (no wall-clock, no uncontrolled randomness). Use Echo’s deterministic services.

### Git Hooks (recommended)

- Install repo hooks once: `make hooks` (configures `core.hooksPath` to `.githooks`).
- Pre-commit runs:
    - PRNG version/golden coupling checks when the PRNG changes.
    - Toolchain and lockfile-format verification.
    - Rust and Markdown formatting (`ECHO_AUTO_FMT=1` by default).
    - Targeted verification for staged Rust crates.
    - SPDX and Markdown lint checks.
- Set `ECHO_AUTO_FMT=0` for check-only formatting.

#### Partial Staging & rustfmt

- Formatters rewrite entire files, not only staged hunks. When the relevant
  working tree is clean relative to the index, the hook auto-stages formatter
  changes and continues the commit.
- If unstaged changes existed before formatting, the hook applies formatting
  but aborts rather than guessing which staged and unstaged hunks are safe to
  combine. Review `git status` and `git diff`, restage intentionally, and commit
  again.
- Tips:
    - For a partial-staged commit, format and stage the intended whole-file
      result first, or separate formatter-only changes into their own commit.
    - With `ECHO_AUTO_FMT=0`, formatting failures abort without changing files.
- Do not bypass hooks. Pre-push runs changed-scope checks on the pinned
  toolchain. Broad tests and rustdoc are CI-owned by default. Run
  `VERIFY_LOCAL_FULL_TESTS=1 VERIFY_LOCAL_RUSTDOC=1 scripts/verify-local.sh pre-push`
  to opt in locally.
- Toolchain: pinned to Rust 1.96.0. Ensure your local override matches:
    - rustup toolchain install 1.96.0
    - rustup override set 1.96.0

### Runtime and provider toolchains

The isolated `experiments/echo-keep` workspace requires Rust 1.96.0 and remains outside default dependency resolution. Its manifest is part of the same explicit MSRV inventory; experimental packages do not bypass the version guard.

The general toolchain is Rust 1.96.0 because `bunny-num` 0.6.0 requires it.
Numerical consumers declare MSRV 1.96.0. Independent leaves retain the workspace
default MSRV 1.90.0; [the explicit policy](scripts/rust-msrv-policy.tsv) enumerates
each manifest, and `scripts/check_rust_versions.sh` rejects unknown packages or
policy drift, including a final policy row without a newline. It reads package
MSRVs only from `[package]`, excluding metadata, and checks that the standalone
host witness selects its declared compiler in its nested toolchain file. That
guard validates declarations; compile checks against the
respective toolchains establish dependency compatibility. Native provider tests that consume `warp-core` use the general
toolchain even though the provider libraries retain MSRV 1.90.0.

Provider component construction deliberately uses two toolchains. Run the outer
`xtask` with Rust 1.96.0; it resolves and authenticates the existing exact Rust
1.90.0 compiler and Cargo for the inner WASM build. Install both when building
components. The designated builder image, authenticated tool identities, and
checked component digests remain independently verified. Do not use
`--ignore-rust-version` or change the provider's inner compiler to match the
outer driver. The standalone frozen Edict-host witness now runs with Rust 1.96.0
for its Echo dependency; its upstream Git pins remain unchanged.

Adding a dependency or changing the root toolchain also changes the generator's
explicit source bundle. Refresh owner assets, generated provenance, and the
provider package through their supported commands; unchanged component bytes do
not make stale source-bound package assets current.

### Shared Workspace Settings

- The repo tracks a minimal [.vscode/settings.json](.vscode/settings.json) for project-safe tooling settings only.
- Keep personal editor preferences such as theme, font family, and UI layout in your user-level VS Code settings, not the tracked workspace file.
- The tracked Rust Analyzer target dir uses the repo-local ignored `target-ra/` path to avoid fighting the default Cargo build directory during background checks.

## Communication

- Rely on GitHub discussions or issues for longer-form proposals.
- Respect the temporal theme—leave the codebase cleaner for the next timeline traveler.

Thanks for helping forge Echo’s spine. 🌀
