<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Checked Echo Edict Provider Package

[`v1/`](v1/) is the first exact digest-locked Echo Edict provider
distribution. Its inventory is fixed at 29 files:

- the exact lowerer and verifier component bytes under `components/`;
- the checked 25-file #652 artifact corpus under `generated/`;
- Echo's collections-slot capability offer, `resources/resource.collections-offer.json`,
  published for compilers to judge slot artifacts against; and
- the derived `provider-manifest.echo.json`.

The offer is exact-byte JSON, equal to Ambyte's
`fixtures/lang/collections-slot/echo-collections-offer.json` at 7703c6c4. The
manifest routes it as a `capabilityOffer` artifact (role
`capability-offer.echo-collections`, coordinate `echo.collections-offer@1`) whose
digest is the raw SHA-256 of those bytes. It sits outside `generated/` because
that tree is an exact copy of the generated corpus, and the package layer, not
the generator, adds the offer. Admission refuses any offer that differs from the
current `SlotOffer::echo()` rendering, even when the manifest and package root
are rebuilt around the drift (`CapabilityOfferDrift`). The [public slot consumer](../../../tests/edict-provider-host-v1/tests/package_contract/slot.rs)
compiles a guarded add against these exact offer bytes. The public host routes
the compiler's candidate under `ambyte.collections.artifact/v1` and its derived
requirement under `echo.collections-slot-requirement/v1`. The two schema roots
accept slot candidates and slot requirements only. The checked lowerer and
separate verifier judge the same auxiliary inputs and return no outputs.
The verifier's required Target IR envelope carries the source identity and
profile with no graph operations.

Only Echo admission checks the observed slot and collection membership against
the store. The witness removes the range claim to prove that incomplete
support leaves the store unchanged. With complete support, the receipt binds
the absent read and insertion to the compiler's candidate digest.

The manifest never inventories itself. Its `provider.digest` names an
Echo-owned, domain-framed canonical-CBOR closure over the manifest contract,
routes, 36 schema bindings, and raw identities of all 28 non-manifest members.
The manifest file has a separate raw content identity.

Regenerate the package only from the repository root:

```bash
cargo +1.96.0 run --locked -p echo-wesley-gen \
  --bin echo-edict-provider-package --
```

Check the exact tree without repairing or rewriting it:

```bash
cargo +1.96.0 run --locked -p echo-wesley-gen \
  --bin echo-edict-provider-package -- --check
```

The publisher fails before filesystem access unless every packaged
`generated/` member is byte-identical to the current checked provider corpus
introduced by #652. The checked
package proves a reproducible distribution occurrence. It does not by itself
prove Ambyte schema admission, component-host readiness, Echo installation,
runtime authority, invocation, execution, commitment, observation, or receipt.

The separate isolated Edict host gate retains the revision pinned in
`tests/edict-provider-host-v1/Cargo.toml`, binds this exact manifest, constructs
all 36 schema bindings, validates every canonical primary and generated
resource, proves the field-level resource identity graph, prepares both exact
components, and validates both request kinds. The slot witness also
executes both packaged components and the atomic admission check. Run the
host gate from the repository root.

```bash
scripts/verify-edict-provider-host-v1.sh
```

The package-local archive carriers are checked independently with
`echo-edict-provider-assets --check-package-list`; carrier paths never replace
the original logical source identities recorded in generation provenance.
