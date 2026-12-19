<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo Edict Provider Components v1

This directory checks the first executable Echo provider components for the
frozen Ambyte target-provider worlds. The digest-locked package assembled under
Issue #655 binds these exact components by digest. Checked presence and package
binding do not claim that Echo has installed, admitted, authorized, or executed
them.

## Promotion record and build inputs

`promotion.json` is the one record of the promoted digests: both component
SHA-256 values, the provider package digest, the provider manifest's raw
SHA-256, and the G4 run (run id, source commit, both candidates' hashes) that
built the bytes. xtask's approved identities and the `echo-wesley-gen` package
goldens read it; the digests quoted below are descriptive copies.

Promote only with:

```sh
cargo xtask provider-components regenerate --candidates <dir> --write \
  --run-id <det-gates run id> --source-commit <commit>
```

`<dir>` holds the G4 candidates `build{1,2}.{lowerer,verifier}.component.wasm`
(the `build-repro-artifacts` artifact). The command audits both candidates,
requires them to be byte-identical, writes the component bytes and their
`echo-wesley-gen` asset carriers, regenerates the provider package and its
manifest through `echo-edict-provider-package`, resynchronizes the carriers, and
rewrites `promotion.json`. `--check` writes nothing and reports every stale
output in one pass. It never regenerates the C010 witness or any golden that
records behaviour rather than a digest.

`inputs.paths` lists the components' build inputs. It is generated, never
edited, by `cargo xtask provider-components inputs --write` from the
`cargo metadata` closure of `echo-edict-provider-lowerer` and
`echo-edict-provider-verifier` (the wasm target, plus the unfiltered host closure for build scripts and
proc-macros; normal and build edges): each
workspace crate's directory, each external package's `Cargo.lock` version,
source and checksum (`lock <name> <version> <source> <checksum>`), each file a closure crate's `src/` or `build.rs` embeds from
outside its directory (`include_bytes!`, `include_str!`, `#[path]`; the scan
refuses a form whose file it cannot derive, such as a non-literal include
outside `cfg(test)`, `#[path]` on or inside an inline module, a symlinked
build target or an escape it does not decode, and a `#[cfg(test)]` inside a
macro call hides nothing), the
closure of xtask's componentization crates, `rust-toolchain*`,
`.cargo/config*`, the workspace `Cargo.toml` (release profile), the G4 workflow
and every xtask source file (`xtask/Cargo.toml`, `xtask/src/**`), because G4
runs the whole xtask binary (flyingrobots/echo#1395), with the external
packages that binary links directly or through other external packages. The
workspace crates only xtask links (`warp-core`, `warp-cli`) and their closures
are not inputs: the designated-build path never calls them. Their
`Cargo.toml` files are, because the features they select unify into the
external packages compiled into xtask. An xtask test fails when the list is stale
or misses a closure dependency (`inputs --check` reports the drift).

### Promotion state

`promotion.json` also records `inputs`, the SHA-256 of the input projection
the bytes are promoted for. The projection of a commit is read from git
objects alone, under that commit's own `inputs.paths`: one
`<mode> <oid>\t<path>` line for every tracked entry whose path matches a
`path` glob (`**` matches any characters, `*` any characters except `/`),
plus the list's `lock` lines verbatim, sorted and deduplicated, after the
version line `echo.provider-component-inputs/v1`, joined by newlines with no
final newline.

```sh
cargo xtask provider-components status [--rev R]   # Rust
scripts/component-promotion-status.sh [R]           # git, jq and a shell
```

Both print `current` (exit 0) when the recorded `inputs` equals the
projection digest at `R` (default `HEAD`), `pending` (exit 3) otherwise, and
fail (exit 1) on a missing or malformed record or list, so a commit from
before this field never reads as `current`. The script's `--digest R`
prints the projection digest. A stale list is caught by `inputs --check`,
not by `status`.

Both refuse, alike, anything outside this contract: a record that is not in
the canonical form `regenerate` writes (two-space JSON in xtask's field
order, final newline), whose `g4.runId` is not below 2^53, or whose
`g4.sourceCommit` is not a full lowercase object id; a list holding a
carriage return or NUL, or that is not UTF-8; a tree path holding byte
0x1e; and an input path that is not UTF-8.

`regenerate --write` records `HEAD`'s projection digest. Before writing, it
checks provenance separately: the G4 hash files
`{lowerer,verifier}-hash{1,2}.txt` in `<dir>` must name the candidates'
SHA-256, and `--source-commit` must have the same projection digest as
`HEAD`, each under its own list. det-gates does not yet record the built
commit in the candidate artifacts, so `--source-commit` is the operator's
assertion until echo#1339. `regenerate --check` reports a recorded `inputs`
that is not `HEAD`'s.

`lowerer.echo-dpo.component.wasm` implements
`edict:target-provider/lowerer@1.0.0`. It was built from
`echo-edict-provider-lowerer` in the `linux/amd64` image
`docker.io/library/rust@sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f`.
Inside that immutable builder, the absolute rustup-resolved Rust 1.90.0 compiler
is commit `1159e78c4747b02ef996e55082b704c09b970588` and Cargo is commit
`840b83a10fb0e039a83f4d70ad032892c287570a`. The build binds Cargo to that
exact compiler, explicitly disables compiler wrappers, creates a controlled
Cargo home beneath the build target, removes ambient Cargo profile/build/target
overrides, and remaps that dependency source root to `/cargo`. The core module
is componentized with `wit-component` 0.251.0.
The source WIT is the exact 7,392-byte Ambyte contract with SHA-256
`2971fe44def7e51d5271dfc0f04f3088aa58754cffdc847681a587605aac749e`.

The checked component is 1,351,739 bytes with SHA-256
`592dec6a185284897ca7d6a70f88705812475df029f66f62b24d623ac199bd66`.
Its sole contract attestation is the top-level custom section
`edict:target-provider-contract` containing
`edict:target-provider/lowerer@1.0.0`. Its only imports are the frozen WIT's
non-callable protocol instance and equality-bounded request/result type aliases;
its only callable world export is `lower`. It has no core, WASI, or ambient
capability imports.

`verifier.echo-dpo.component.wasm` implements
`edict:target-provider/verifier@1.0.0`. It uses the same immutable builder,
authenticated Rust/Cargo identities, frozen WIT bytes, path-remapping law, and
`wit-component` version recorded above. Its checked component is 1,272,359 bytes
with SHA-256
`5f730859cb883775f41e72acfc8e1190e977aca7f6549ac3e9ce516a02dd04b9`.
Its sole contract attestation is the top-level custom section
`edict:target-provider-contract` containing
`edict:target-provider/verifier@1.0.0`. Its only imports are the frozen WIT's
non-callable protocol instance and equality-bounded verification request/result
type aliases; its only callable world export is `verify`. It has no core, WASI,
or ambient capability imports.

In the designated immutable `linux/amd64` builder above, install Rust 1.100.1
with the `wasm32-unknown-unknown` target for both the outer `xtask` driver and
the authenticated inner compiler (rustc commit
`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`, Cargo commit
`3acc79c0c841844675bc53a605922dbfc441e750`). The currently checked-in component
pair above was built with Rust 1.90.0 prior to the Rust 1.100.1 pin and remains
pending G4 promotion.

The outer driver resolves its source root with `git rev-parse --show-toplevel`.
Use an isolated Git checkout and verify that this root is the intended source
directory and that `git rev-parse HEAD` names the selected commit before
building. A nested source archive without its own Git metadata can resolve to
an ancestor checkout and build different sources. Retain the root, commit and
clean-tree checks with the component evidence.

The current component pair implements the bounded read's bound `U` by
domain (flyingrobots/echo#1052, rulings C008 and C015) and links
`echo-edict-semantic-bound`; the verifier's judgment also returns the bound it
recomputed to native callers (flyingrobots/echo#1056, W9 evidence), with no
change to the component protocol. Since ambyte-lang/ambyte#423 and #430
it charges `len`, `at` and `slice` their byte operand one cell and a
comparison its shorter operand. The lowerer also links `echo-edict-pure`
(flyingrobots/echo#1245), and both carry the C022 effect profile (flyingrobots/echo#1258); the lowerer emits and the verifier checks the C020 typing certificate (flyingrobots/echo#1240, #1242), and the effect carriage is read from the
Target IR intent under the `effect-bound-v1` provider schema with the 256 MiB and 2^29-step
effect ceilings (flyingrobots/echo#1275, #1277), and preparation and the check use the `CERTIFIED_WORK` budget (flyingrobots/echo#1243), and the lowerer refuses an `effectBound` that disagrees with the `ambyte-tariff/3` bound computed in `echo-edict-pure` (flyingrobots/echo#1298, #1299, #1296), and the check reports the spend of reading declared type names (flyingrobots/echo#1239), and `certified_bound` delegates to `checked_bound`, which installation calls (flyingrobots/echo#1262), and the bound prices guard failure payloads and certificate recording types each declared name once (flyingrobots/echo#1307, #1305), and the lowerer refuses a configuration whose `maxAllocatedBytes` is below the judged static allocation bound (flyingrobots/echo#1313), and both admit, type and charge effect arm payloads (flyingrobots/echo#1312), and the verifier refuses a package whose `max_allocated_bytes` is below the judged static allocation bound (flyingrobots/echo#1319), and both refuse an effect arm payload that does not match its obstruction's `payloadSchema` (flyingrobots/echo#1327), and both parse a structural type form their decoders recognize as that form, refuse type text that is neither a recognized structural form nor a `named-ref` (never looking it up as a named type), and the bounded-read lowerer refuses a named `Int` record (flyingrobots/echo#1101), and the lowerer requires a read step's `obstructionFailures` to be the read kind's failure set in ascending bytewise order with no duplicates, as the verifier already did (flyingrobots/echo#1129). Both were built from source commit
`e799969f` (#1401) and rebuilt byte-identically from `40c0ab87` (#1448,
which adds the `echo-collections-slot` workspace member and so moves the
package and manifest digests, not the component bytes) by the two
G4 candidate jobs of
[det-gates run 47561322647](https://github.com/flyingrobots/echo/actions/runs/47561322647);
both candidates were byte-identical for each component: lowerer
`592dec6a185284897ca7d6a70f88705812475df029f66f62b24d623ac199bd66`
(1,351,739 bytes), verifier
`5f730859cb883775f41e72acfc8e1190e977aca7f6549ac3e9ce516a02dd04b9`
(1,272,359 bytes).

Historical: the previous component pair, built from echo#1009's source (effect programs
call helpers from digest-pinned source modules, merged with main at
`dc9dcbbf`: echo#1018's refusal reason codes, echo#1002's shared-read cost
schedule and echo#1008), was independently reproduced by the two G4 candidate
jobs in
[CI run 44478993735](https://github.com/flyingrobots/echo/actions/runs/44478993735)
at source commit `0319e734caa7c9a391c38deb01062b87d33d0011`. Both copies of
each component matched byte-for-byte before promotion. Component publication,
runtime interpretation, and public compiler witnesses are separate checks.
Both components' interfaces now call the effect-program judgment for an
`edict-effect-program/v1` configuration, including its
structured loop and branch statements under `echo.span-ir/v3` and its
`echo.dpo@2` outgoing-edge and closure graph-read steps, and the four
`echo.dpo@2` identity intrinsics. Both judge pure Core under the shared-read
cost schedule `edict.core-cost/v2`.

Rebuild and check the artifact without rewriting it:

```sh
cargo +1.100.1 xtask provider-lowerer-component check \
  --target-dir target/provider-lowerer-component \
  --output schemas/edict-provider/components/v1/lowerer.echo-dpo.component.wasm

cargo +1.100.1 xtask provider-verifier-component check \
  --target-dir target/provider-verifier-component \
  --output schemas/edict-provider/components/v1/verifier.echo-dpo.component.wasm
```

Two independently provisioned containers with fresh target and controlled Cargo
home directories must produce byte-identical bytes for each component
independently. Builds on other hosts are local structural and semantic witnesses;
Rust/LLVM cross-host code generation is not claimed to be byte-identical. The
standalone witness audits and invokes both checked components through the pinned
Edict host. Before verifier invocation, the host preflights the exact request
artifacts and declared report schema; afterward, it admits and manifests each
returned accepted or well-formed rejected report. A typed output-role refusal
has neither response nor manifest. Fresh-store replay and separate host
processes reproduce each completed verifier outcome identically. Exact
component identity is build evidence for its translation or verification
crossing only; neither host replay nor identity is runtime Echo authority.

After two designated-builder candidates compare exactly, promote them only with
`cargo xtask provider-components regenerate --write` (see "Promotion record and
build inputs" above). The per-component `promote` commands that G4 runs install
only the digest `promotion.json` already approves; they never change a pin.

Promotion performs no discovery. It requires two distinct underlying files,
exact byte equality, and complete component/world admission. It then
synchronizes a same-directory temporary file and atomically replaces a regular
output; symlink and non-regular outputs fail closed. Each one-build
`designated-build` command refuses its checked repository path, so a refresh
must cross the promotion boundary. Neither command infers how the two files were
produced. G4's two separately provisioned designated container jobs and exact
source checkouts—or equivalent explicit operator evidence—establish independent
build provenance.

The package goldens in `provider_package.rs` and `provider_package_corpus.rs`
read `promotion.json`, so they need no hand refresh. Run
`cargo test --locked -p echo-wesley-gen` in the guarded Docker worker; generator
`--check` commands alone do not exercise package corroboration and corpus pins.
