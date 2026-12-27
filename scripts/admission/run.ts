// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
import { inventory } from "./inventory.ts";
import { verify } from "./verify.ts";
import { asset, reachable, hash, policy, git } from "./check.ts";
import { discover } from "./discover.ts";
const dir = process.argv[2] ?? ".";
const paths = new Map<string, string>();
for (const entry of git(dir, "ls-tree", "-rz", "HEAD").toString().split("\0")) {
  if (!entry) continue;
  const split = entry.indexOf("\t");
  const oid = entry.slice(0, split).split(" ")[2];
  if (!oid || split < 0) throw Error("invalid tree entry");
  paths.set(entry.slice(split + 1), oid);
}
const members = discover(
  paths,
  (path) => git(dir, "show", "HEAD:" + path).toString(),
  inventory,
);
const rows = await verify(
  [
    ...inventory,
    ...members,
    {
      kind: "snapshot",
      source: "base declaration",
      path: policy,
      identity: hash(".", policy),
    },
  ],
  { reachable, asset, hash: (path) => hash(dir, path) },
);
console.log(
  JSON.stringify(
    { candidate: git(dir, "rev-parse", "HEAD").toString().trim(), rows },
    null,
    2,
  ),
);
if (rows.some((row) => row.result !== "pass")) process.exitCode = 1;
