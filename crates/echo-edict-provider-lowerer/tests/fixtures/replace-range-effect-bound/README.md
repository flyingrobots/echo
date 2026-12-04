<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# ReplaceRange with an effect bound

The provider lowering request the public compiler sent for Jim's ReplaceRange
(flyingrobots/echo#1277), one file per bound artifact (`index.tsv` names each
role, coordinate and domain). Compiler: Amblicit `11dcb097`
(flyingrobots/amblicit#440) with the request dump hook `01b0f4b6` applied.
Application: Jedit `cb32456`, with the six `jedit.text@2` key templates of
the flyingrobots/amblicit#439 ruling, through the echo#1124 harness
(`build-request.sh <jedit> <echo> <amblicit> <out> 62392118 139937694`).

The Target IR intent `replaceRange` carries `effectBound`
(`ambyte-tariff/3`, `constant`, 50,516,401,070 units) and `effectKeys`
(525 bytes); the adapter's effects carry `keyTemplates`.
