<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# One graph decision through five pinned programs

The entry passes a request to the observer. The observer follows the first
edge and returns its destination. The decision passes that destination to
the child, which proposes a link. The child turns the order into an outcome
whose destination the continuation projects into a view. The
negative test repeats the write in the continuation slot and requires
the duplicate write to cancel the candidate. Another program tries to write
during observation. Its intent must fail even for an existing edge.
`missingDestination` returns a distinct outcome but proposes a link to an
absent node. Derivation refuses after the continuation completes.
`resolve` reads the graph again and returns the rejection identity it settles.

The nine source files were built independently with Ambyte
`2bca3f16c885b120cf1798507e41ef4dc6997322` and Echo provider package
`schemas/edict-provider/package/v1` at `685207dff4fefe209b21f140ff9659fdebe798d4`.
Each `<intent>.cbor` is the unmodified executable package. Each
`<intent>-report.cbor` is the accepting provider verification report.

To reproduce a pair, copy this application manifest into an empty directory.
Copy the provider package there as `provider` and the [link
lawpack](../edict-effect-link-keys/source/edict.lawpack.json) as
`edict.lawpack.json`. Copy the chosen source to `src/Program.edict`.
Run `amblicit` twice in that directory, passing the first record on standard
input for the first build and the second record for the second build.

```jsonl
{"schema":"edict.compiler.settings/v1","type":"compilerSettings","operation":"build","lawpack":"edict.lawpack.json"}
{"schema":"edict.compiler.settings/v1","type":"compilerSettings","operation":"build","application":"edict.application.json"}
```

Compare `application-output/executable-operation-package.cbor` and
`application-output/verification-report.cbor` with the corresponding pair.
