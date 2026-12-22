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

A `FileSiteId` is a host file site. How it relates to a causal site and to an optic reading is [the translation law](../../docs/topics/FileAperture.md#the-translation-law) in the file-aperture topic. That topic also records the contract this crate is being revised to.

The first slice is intentionally in-memory. Later slices should attach these
receipts and retained materials to Echo WAL/WSC recovery surfaces.

## Runtime binding witness

No Echo crate binds this contract to the runtime. `tests/file-aperture-host-consumer/` is a downstream consumer that does, using only `warp-core`'s `trusted_runtime` feature. It is a test package, not an API.

The binding keeps each file site as a typed atom on its own node in one worldline. A projection retains the evaluation basis Echo named at that read. A proposal is the fixed `AnchoredNodeAttachmentCompareAndSet` Action submitted on that retained basis, so Echo decides whether the site was written since the read. The binding compares nothing itself.

Its tests are in two modules, and a failure means something different in each. The intended contract is [the accepted contract](../../docs/topics/FileAperture.md#the-accepted-contract) in the file-aperture topic, which uses this package as characterization evidence.

### Conformance

`conformance.rs` pins behavior the contract intends and Echo already has. A failure there is a regression. It shows that:

- a save on the basis its writer read commits, and its receipt names the commit the next read is taken at;
- a save on a basis the site has left is obstructed with `BasisChanged`. That holds when the site has returned to the same bytes, and when the proposed bytes equal what the writer read or what the site holds now;
- a commit to one site leaves a basis for another site valid;
- an obstruction takes a Tick and leaves every basis valid;
- saves to different sites submitted before one Tick share one commit, and a second save to the same site in that Tick is `RejectedFootprintConflict`, not `BasisChanged`;
- a token the host never issued is unknown, and nothing is submitted for it;
- a fresh host on the same filesystem WAL holds the saved bytes, still reports the save's outcome and keeps saving, while a second live host cannot open that WAL;
- content above the 64 KiB input ceiling of an authored effect package commits.

It also pins what a basis token is. The binding derives a token from the site, the coordinate of the read (tick, commit and state root) and the content digest. It does not mint one for each read:

- two reads at one coordinate reissue the same token, so two writers that read there hold one token;
- reads of unchanged content at different coordinates issue different tokens, and both stay valid until the site is written. For the runtime, validity is a question about history, not token equality;
- a token issued before a restart is unknown to a fresh host until that host reads the site at the same coordinate, which reissues the identical token;
- a token for a coordinate the site left before a restart stays unknown. The host cannot show the token was ever valid, so it does not call it stale.

### Characterization

`characterization.rs` pins where today's Echo disagrees with the intended contract. Each test passes while its disagreement exists. When one fails, the disagreement moved: rewrite the test as a conformance test or delete it. Do not adjust it to pass. There are three:

- **A valid write of identical bytes.** Intended: `Unchanged`, with every other valid basis left valid. The in-memory reference does that. Echo commits a Tick whose state root does not move and treats the site as written, so a competing writer's basis becomes stale.
- **Operation identity.** Intended: each logical operation has its own identity. Echo identifies a submission by the bytes of its envelope. A second writer that read at the same coordinate and proposes the same bytes therefore sends the same submission. Echo runs nothing, answers with the first writer's receipt, and keeps answering `Committed` after a third writer has replaced those bytes.
- **Typed refusals.** Intended: a stale basis and an unknown basis are different decisions. Echo's binding tells them apart. `FileApertureError` has one refusal, `StaleBasis`, so a binding that speaks today's types reports both as that error.

One more difference has no test because it is a fact about types: `FileContentIntentReceipt` has no field for the submission, commit, or state roots that Echo's receipt carries.
