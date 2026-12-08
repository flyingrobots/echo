<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# warp-wasm

wasm-bindgen bindings for Echo’s WASM ABI and registry API, targeting tooling and web environments.

See the repository root `README.md` for the full overview.

## What this crate does

- Wraps `echo-wasm-abi` and `echo-registry-api` in `wasm-bindgen` bindings so
  Echo’s deterministic wire protocol can be used from JavaScript/TypeScript in
  web-based tools and playgrounds.
- Exposes the current intent-shaped and optic-shaped surface (`ABI_VERSION` 12
  in `echo-wasm-abi`). `observe_optic(...)` carries the product read shape and
  returns a bounded reading or typed obstruction, but the current engine does
  not verify its caller-supplied capability/law identifiers and obstructs
  generated `QueryBytes` apertures. Installed-contract queries therefore still
  use lower-level raw observation. `dispatch_intent(...)` and
  `dispatch_optic_intent(...)` provide untrusted ingress/proposal paths, while
  `scheduler_status()` exposes read-only scheduler metadata. Neighborhood and
  settlement exports also remain lower-level ABI surfaces.
- The engine-backed boundary uses logical clocks only:
  `WorldlineTick` is per-worldline append identity and `GlobalTick` is runtime
  cycle correlation metadata. No wall-clock time enters Echo internals.
- Public application dispatch rejects privileged scheduler control envelopes.
  Trusted runtime control is kept on a separate host/runtime-owner export,
  `dispatch_control_intent_trusted(...)`, and a separate Rust
  `TrustedKernelControlPort` installation path. Browser adapters must not hand
  the raw kernel/control surface to untrusted application code.
- Intended to power future browser-based visualizers and inspectors built on
  top of the same core engine as native tools.

## Trusted-host edit demo (`trusted-edit-host`)

An off-by-default feature, not an app-safe package. It builds a trusted host
that owns the runtime and calls `tick_once`, holds one text atom on one
worldline, and commits changes as Echo's fixed anchored-atom compare-and-set
operation with the in-memory WAL (state lives only as long as the host).
`witness_committing_tick(before, after)` commits one change on
wasm32-unknown-unknown and returns a JSON receipt summary;
`scripts/tests/warp_wasm_trusted_edit_test.sh` builds the package for node and
runs it, which is the committing-tick witness for flyingrobots/echo#959.

JS API (all offsets are UTF-8 byte offsets; texts are at most 256 KiB; the
page holds no text authority, it proposes and Echo commits through `tick_once`):

- `edit_open(text) -> handle` and `edit_close(handle)`.
- `edit_read(handle, offset, limit) -> {ok: true, view: {basis, text, offset,
  truncated, totalLen}} | {ok: false, refusal}`. `basis` is `{digest, worldlineTick}`, the observed head. The window ends on a character boundary.
- `edit_propose(handle, basis, start, end, replacement) -> {ok: true,
  committed: {receipt, basisBefore, basisAfter, start, end, inserted}} |
  {ok: false, refusal: {kind, message}}`. `receipt` is `{posture, commitId,
  stateRootBefore, stateRootAfter, worldlineTickAfter}`. The edit is the fixed
  anchored-atom compare-and-set Jim's native host commits (whole text is one
  atom), not the Ambyte provider path. A stale `basis` is refused (`kind: "stale_basis"`, see below); other kinds are `unknown_basis`,
  `bad_range`, `too_large`, `echo`. The text is unchanged on refusal.
- `edit_history(handle) -> [committed, ...]`, oldest first: the receipts the
  session observed Echo commit.

Offsets and limits must be whole numbers in `0..=4294967295`; anything else is
refused as `bad_range`, never coerced. A basis is the observed head
`{digest, worldlineTick}`: the hex digest of the text and the worldline tick of
the commit that produced it (0 for the opening text). A refused proposal moves
Echo's worldline but not the head, so it never changes anyone's basis.
`stale_basis` is reported when the text differs and Echo returns its
precondition-mismatch obstruction, or when the digest matches but the commit
tick does not (the document changed and came back, A, B, A). Echo's operation
compares content only, so the second check is made by the host before anything
is submitted. A basis the session never held, or no longer retains (the last 64
commits), is `unknown_basis`.

State is in memory (in-memory WAL) and lasts until `edit_close` or page unload;
there is no durability or crash recovery.

### Browser build artifact (CI)

The `browser-wasm` workflow builds this feature for the browser and publishes
it as the `warp-wasm-browser-trusted-host-demo` workflow artifact: `warp_wasm_bg.wasm`,
`warp_wasm.js` (`wasm-bindgen --target web` glue), the two `.d.ts` files and a
`manifest.json` (Echo commit, promotion status, trust label, trigger event and
ref, toolchain, wasm-bindgen version, sha256 of each file, workflow run id). The build

- pins the toolchain through `rust-toolchain.toml` and wasm-bindgen CLI to the
  exact version in `Cargo.lock`;
- rewrites the workspace, cargo home and rustup roots with
  `--remap-path-prefix`;
- runs `scripts/scan-wasm-host-paths.sh`, which fails on `/home/`, `/Users/`,
  `/runner/`, `/runneradmin/`, `/root/`, `/tmp/`, `/opt/`, `/__w/`, `/private/var/`
  or a drive-letter path (`C:\`) in the `.wasm`, `.js` and `.d.ts` files;
- reruns `wasm-bindgen` until its `__wbindgen_cast_*` imports come out in
  ascending order, because wasm-bindgen 0.2.106 orders them differently from
  run to run on identical input (`scripts/wasm-import-order.mjs`);
- is built twice in separate jobs, and the bytes must match.

`scripts/build-warp-wasm-browser.sh OUT_DIR` runs the same build locally. A
local build is a structural witness only; downstream consumers vendor the
bytes of a `push` run on `main` and cite its run id and digests; pull request
runs publish previews kept for 7 days. This is a trusted-host demo
artifact, not an app-safe package (echo#516), and no GitHub release ships it.

## Package boundary

Echo owns the WASM package build ritual for downstream consumers. Build the
bundler package with:

```sh
# from repository root
scripts/build-warp-wasm-package.sh
```

The command refreshes `crates/warp-wasm/pkg` with:

```sh
# equivalent underlying invocation from crates/warp-wasm/
wasm-pack build --target bundler --out-dir pkg --out-name rmg_wasm -- --features engine
```

The package export smoke test imports `crates/warp-wasm/pkg/rmg_wasm.js` and
asserts the byte ABI export surface:

```sh
# from repository root
scripts/tests/warp_wasm_package_exports_test.sh
```

Consumer-facing app code should not depend on Echo's internal default
worldline. Durable app integration should route through optic-owned basis
resolution; raw worldline coordinates remain substrate/debug evidence, not a
product contract.

## Documentation

- Echo runtime model: `docs/architecture/outline.md`.
- Current WASM ABI contract: `docs/spec/SPEC-0009-wasm-abi.md`.
- JS/CBOR encoding rules: `docs/spec/js-cbor-mapping.md`.
