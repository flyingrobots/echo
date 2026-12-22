<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# echo-file-aperture

`echo-file-aperture` is the Echo-owned standard artifact for host-file
observation, basis tracking, content admission, and materialization
verification.

It is not a filesystem runtime and it is not a FUSE adapter. Callers provide
host capabilities such as reading bytes, writing bytes, and collecting path
evidence. This crate owns the deterministic contract that turns those host
facts into file sites, fingerprints, basis tokens, projections, receipts, and
obstructions.

File-site identity is resolved by authority tier:

- platform identity derives a `PlatformStable` `FileSiteId`;
- path-only evidence derives a weaker `PathBound` `FileSiteId`.

Path evidence is observation evidence, not durable authority. `FileSiteId`
binds local host-aperture observations; it is not `WorldlineId` and must not be
treated as portable WSC causal identity.

The first slice is intentionally in-memory. Later slices should attach these
receipts and retained materials to Echo WAL/WSC recovery surfaces.

## Runtime binding witness

No Echo crate binds this contract to the runtime. `tests/file-aperture-host-consumer/` is a downstream consumer that does, using only `warp-core`'s `trusted_runtime` feature. It records what a binding can rely on and where it differs from the in-memory reference here. It is a test package, not an API.

The binding keeps each file site as a typed atom on its own node in one worldline. A projection retains the evaluation basis Echo named at that read. A proposal is the fixed `AnchoredNodeAttachmentCompareAndSet` Action submitted on that retained basis, so Echo decides whether the site was written since the read. The binding compares nothing itself.

The witness shows that:

- a save on the basis its writer read commits, and its receipt names the commit the next read is taken at;
- a save on a basis the site has left is obstructed with `BasisChanged`, including when the site has returned to the same bytes;
- a commit to one site leaves a basis for another site valid;
- an obstruction takes a Tick and leaves every basis valid;
- saves to different sites submitted before one Tick share one commit, and a second save to the same site in that Tick is `RejectedFootprintConflict`;
- a fresh host on the same filesystem WAL holds the saved bytes and keeps saving, while a second live host cannot open that WAL;
- content above the 64 KiB input ceiling of an authored effect package commits.

The reference and the binding differ in four places:

- **A proposal that changes nothing.** The reference answers `Unchanged` and keeps the basis. Echo commits a Tick whose state root does not move and treats the site as written, so a basis read before it is stale.
- **Basis tokens.** The reference derives one token for each generation of a site, so two reads of unchanged content share a token. The binding's token names the coordinate of the read, so they do not, and both stay valid until the site is written. For the runtime, validity is a question about history, not token equality.
- **Refusals.** The reference returns `StaleBasis` for every token that is not current. Echo reports a late writer as `BasisChanged`, or as `RejectedFootprintConflict` when both saves reach one Tick. `FileApertureError` has no variant for Echo's other obstructions.
- **Receipts.** `FileContentIntentReceipt` has no field for the submission, commit, or state roots that Echo's receipt carries.

The witness informs flyingrobots/echo#719 and flyingrobots/echo#447. It decides neither.
