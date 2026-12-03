<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# ReplaceRange semantic inputs with an effect bound

Two semantic inputs of the provider lowering request for Jim's ReplaceRange
(flyingrobots/echo#1277), exactly as the compiler sent them:

| File | Role | SHA-256 |
| --- | --- | --- |
| `01-lawpack-adapter.cbor` | `01-lawpack-adapter`, carries `keyTemplates` | `98f9175b10c30c84bea4b1e27086b2720c903f1bd010172c62624ba44036327e` |
| `06-target-ir.cbor` | `06-target-ir`, its intent carries `effectBound` and `effectKeys` | `6b15dff7db3526e1e1c06eeb9a7594f9ff3b0e3b68391983b179032fb26325f4` |

Produced by the Amblicit CLI at `11dcb097` (flyingrobots/amblicit#440 on
`design/ambyte-language`) with the request dump hook `01b0f4b6` applied, from
Jedit `cb32456` with the six `jedit.text@2` key templates of the
flyingrobots/amblicit#439 ruling, through the echo#1124 harness
(`build-request.sh <jedit> <echo> <amblicit> <out> 62392118 139937694`).
Against the `catalog-v3-only-v1` package, request validation refuses both
with `ArtifactSchemaMismatch`.
