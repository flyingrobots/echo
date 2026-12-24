<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo Docs

Echo's documentation describes a deterministic WARP runtime over witnessed
causal history. Git history is the archive; GitHub owns live work and status.

## Start Here

- [Documentation standards](DOCUMENTATION_STANDARDS.md)
- [Architecture outline](architecture/outline.md)
- [Application contract hosting](architecture/application-contract-hosting.md)
- [Local contract host quickstart](quickstart-local-contract-host.md)
- [Echo 1.0 release contract](releases/echo-1.0-contract.md)
- [WARP core runtime](spec/warp-core.md)
- [Scheduler WARP core](spec/scheduler-warp-core.md)

## Current Architecture

- [There Is No Graph](architecture/there-is-no-graph.md)
- [Sliced readings and copy-on-write strands](architecture/sliced-readings-and-copy-on-write-strands.md) (accepted design, not implemented)
- [Authored operation effects](architecture/authored-operation-effects.md) (architecture accepted on merge of #889, detailed specification provisional, not implemented)
- [Batched strict submission](architecture/batched-strict-submission.md)
- [One admission path into the tick](architecture/one-admission-path.md) and its [owner decisions](architecture/one-admission-path-decisions.md) (accepted design, not implemented except installation of the bounded-read program kind)
- [Scheduler time and causal time](architecture/scheduler-and-causal-time.md) (accepted design, not implemented)
- [Participant history as a braid](architecture/participant-history-as-a-braid.md) (accepted design, not implemented)
- [How the file-aperture contract names files](architecture/file-names.md) (accepted design, not implemented)
- [Continuum transport](architecture/continuum-transport.md)
- [Echo WAL v2 RFC](architecture/wal-v2-rfc.md) and its [failure model](architecture/wal-v2-model/README.md) (design accepted, format not frozen, not implemented)
- [A certificate for a normal shutdown](architecture/shutdown-certificate.md) (proposed design, direction approved, not implemented)
- [Witnessed commitments RFC](architecture/witnessed-commitments-rfc.md) and [Causal reconstruction RFC](architecture/causal-reconstruction-rfc.md), with their [lab](architecture/causal-reconstruction-lab/README.md) (direction adopted, in part provisional, not implemented)
- [Promotion waiting room RFC](architecture/promotion-waiting-room-rfc.md) and [decision record, ADR 0027](adr/0027-promotion-waiting-room.md) (accepted design, not implemented; the per-PR promotion workflow stays in force)
- [Echo optics adapter notes](architecture/echo-optics-adapter-notes.md)
- [Echo × Keep physical content boundary](architecture/echo-keep-physical-content-boundary.md)

## Case Studies

- [Jim and Echo](case-studies/JimAndEcho.md)

## Studies

- [Footprint blockers from an owner index](topics/scheduler/studies/lazy-blockers.md)

## Living Topics

- [Topic map](topics/README.md)
- [Bounded worklists, from first principles](topics/BoundedWorklists.md)
- [Runtime authority](topics/RuntimeAuthority.md)
- [Generated rules](topics/GeneratedRules.md)
- [Provider component promotion](topics/ProviderComponentPromotion.md)
- [WARP optics](topics/WarpOptics.md)
- [Strands and braids](topics/StrandsAndBraids.md)
- [Obstructions](topics/Obstructions.md)
- [Causal anchors](topics/CausalAnchors.md)
- [Contract inverse admission](topics/ContractInverseAdmission.md)
- [External actions](topics/ExternalActions.md)
- [WAL](topics/WAL.md)
- [Runtime constellation](topics/RuntimeConstellation.md)
- [File aperture](topics/FileAperture.md)
- [Security posture and threat models](topics/security/README.md)

## Decision History

Current decisions are reached through the semantic architecture, topic, and
contract sections above and below. This section routes to the retained numbered
archive; it is not an allocation queue or a substitute for explicit
relationships.

- [Legacy numbered decision archive](adr/README.md)
- [Superseded repository knowledge model](adr/0012-repository-knowledge-model.md)
- [Echo/Continuum authority boundary](adr/0013-echo-continuum-authority-boundary.md)
- [Generated rule authorship and footprints](adr/0014-generated-rule-authorship-and-footprints.md)
- [Registry, provider, and host boundary](adr/0015-registry-provider-host-boundary.md)
- [Continuum transport identity](adr/0016-continuum-transport-identity.md)
- [Universal little-endian codec](adr/0017-universal-little-endian-codec.md)
- [Session causal posture and authority](adr/0018-sessions-causal-posture-and-authority.md)
- [Bunny owns reusable geometry](adr/0019-bunny-owns-reusable-geometry.md)
- [Retained reading storage and proof boundary](adr/0020-retained-reading-storage-and-proof-boundary.md)
- [Public optic and observation boundary](adr/0021-public-optic-observation-boundary.md)
- [Application-requested causal-anchor admission](adr/0022-application-requested-causal-anchor-admission.md)
- [Admitted executable-operation packages](adr/0023-admitted-executable-operation-packages.md)
- [Anchored-node creation from absence](adr/0024-anchored-node-creation-from-absence.md)
- [Scheduler-owned executable-operation Actions](adr/0025-scheduler-owned-executable-operation-actions.md)
- [Durable external-action settlement](adr/0026-durable-external-action-settlement.md)

## Normative Contracts

- [WASM ABI](spec/SPEC-0009-wasm-abi.md)
- [JS-to-CBOR mapping](spec/js-cbor-mapping.md)
- [ABI golden vectors](spec/abi-golden-vectors.md)
- [Two-plane law](invariants/warp-two-plane-law.md)
- [Strand contract](invariants/STRAND-CONTRACT.md)
- [Fixed timestep](invariants/FIXED-TIMESTEP.md)
- [Declarative rule authorship](invariants/DECLARATIVE-RULE-AUTHORSHIP.md)
- [Uncertainty is part of the causal state](invariants/UNCERTAINTY-IS-CAUSAL-STATE.md) (normative for new work, not kept everywhere yet)

## Determinism Evidence

- [Deterministic math policy](determinism/SPEC_DETERMINISTIC_MATH.md)
- [Deterministic math hazards](determinism/DETERMINISTIC_MATH.md)
- [DIND harness](determinism/dind-harness.md)
- [Scheduler performance](benchmarks/scheduler-performance-warp-core.md)
- [Stack measurements on main](topics/scheduler/studies/stack-measurements.md)
- [Benchmark scene fixtures](topics/BenchmarkSceneFixtures.md)
- [Experimental application root](topics/ApplicationRoot.md)

## Knowledge Ownership

Current architecture belongs in architecture documents, specifications,
invariants, and living topics. Durable decisions update the named document that
owns their concept and state relationships explicitly. Numbered ADRs are a
closed historical archive, not the current decision queue. Externally
meaningful shipped behavior belongs in `CHANGELOG.md`. Live design, priority,
dependencies, review state, and follow-up work belong in GitHub Issues,
Projects, pull requests, and review threads. The
[documentation standards](DOCUMENTATION_STANDARDS.md) define the complete
contract.
