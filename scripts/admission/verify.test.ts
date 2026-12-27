// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
import { test } from "node:test";
import assert from "node:assert/strict";
import { verify, type Input } from "./verify.ts";
const source = "ambyte-lang/ambyte";
const identity = "a".repeat(40);
const digest = "b".repeat(64);
const commit = { kind: "commit", source, identity } as const;
const release = {
  kind: "release",
  source,
  identity: "v1",
  asset: "compiler",
  digest,
} as const;
const copy = {
  kind: "copy",
  source,
  identity,
  path: "schema",
  digest,
} as const;
const lookup = {
  reachable: async () => true,
  asset: async () => digest,
  hash: () => digest,
};
test("published compiler evidence", async () => {
  assert.deepEqual(await verify([commit], lookup), [
    { ...commit, criterion: "default branch ancestry", result: "pass" },
  ]);
});
for (const [name, input, ports] of [
  ["unpublished", commit, { ...lookup, reachable: async () => false }],
  ["missing release", release, { ...lookup, asset: async () => undefined }],
  [
    "wrong release digest",
    release,
    { ...lookup, asset: async () => "c".repeat(64) },
  ],
  ["moving tag", { ...commit, identity: "v1" }, lookup],
  ["mutable branch", { ...commit, identity: "main" }, lookup],
  ["vendored mismatch", copy, { ...lookup, hash: () => "" }],
  ["unpublished provenance", copy, { ...lookup, reachable: async () => false }],
  [
    "unavailable",
    commit,
    {
      ...lookup,
      reachable: async () => {
        throw Error();
      },
    },
  ],
  ["unknown input", { kind: "gap", source, identity: "unknown" }, lookup],
] as const)
  test(name, async () =>
    assert.equal((await verify([input], ports))[0]?.result, "refuse"),
  );
test("revalidate unchanged inputs after upstream moves", async () => {
  let published = true;
  const ports = { ...lookup, reachable: async () => published };
  const inputs: Input[] = [commit, copy, release];
  assert.deepEqual(
    (await verify(inputs, ports)).map((r) => r.result),
    ["pass", "pass", "pass"],
  );
  published = false;
  assert.deepEqual(
    (await verify(inputs, ports)).map((r) => r.result),
    ["refuse", "refuse", "pass"],
  );
});
test("empty inventory refuses", async () =>
  assert.equal((await verify([], lookup))[0]?.result, "refuse"));
import { discover } from "./discover.ts";
test("undeclared fixture and unchanged registry dependency both surface", () => {
  const registry =
    '[[package]]\nname = "example"\nversion = "1"\nsource = "registry+example"\nchecksum = "' +
    digest +
    '"';
  assert.deepEqual(
    discover(
      new Map([
        ["Cargo.lock", identity],
        ["tests/a/fixtures/new", identity],
      ]),
      () => registry,
      [],
    ),
    [
      { kind: "gap", source: "Cargo.lock example@1", identity: digest },
      {
        kind: "gap",
        source: "tests/a/fixtures/new",
        identity: "git:" + identity,
      },
    ],
  );
});
import { reachable, asset } from "./check.ts";
test("comparison binds the exact default ref, base and merge base", async () => {
  const tip = "e".repeat(40);
  let ancestor = identity;
  async function get(
    repo: string,
    path: string,
  ): Promise<Record<string, unknown>> {
    assert.equal(repo, source);
    if (!path) return { full_name: source, default_branch: "main" };
    if (path === "/git/ref/heads/main")
      return { ref: "refs/heads/main", object: { type: "commit", sha: tip } };
    assert.equal(path, "/compare/" + identity + "..." + tip);
    return {
      base_commit: { sha: identity },
      merge_base_commit: { sha: ancestor },
    };
  }
  assert.equal(await reachable(source, identity, get), true);
  ancestor = tip;
  assert.equal(await reachable(source, identity, get), false);
});
test("release lookup requires the named published asset", async () => {
  const data = {
    draft: false,
    tag_name: "v1",
    assets: [
      { name: "compiler", state: "uploaded", digest: "sha256:" + digest },
    ],
  };
  const get = async () => data;
  assert.equal(await asset(source, "v1", "compiler", get), digest);
  data.draft = true;
  assert.equal(await asset(source, "v1", "compiler", get), undefined);
});

test("experimental workspaces count toward registry coverage", () => {
  const path = "experiments/echo-keep/Cargo.lock";
  const record = [
    "[[package]]",
    'name = "one"',
    'version = "1"',
    'source = "registry+example"',
    'checksum = "' + digest + '"',
  ].join("\n");
  assert.deepEqual(
    discover(new Map([[path, identity]]), () => record, []),
    [{ kind: "gap", source: path + " one@1", identity: digest }],
  );
});

test("each Git package retains the locked source and revision", () => {
  const path = "tests/host/Cargo.lock";
  const pin = "git+https://example.org/project?branch=main#" + identity;
  const records = ["one", "two"].map((name) =>
    [
      "[[package]]",
      `name = "${name}"`,
      'version = "1"',
      `source = "${pin}"`,
    ].join("\n"),
  );
  assert.deepEqual(
    discover(new Map([[path, identity]]), () => records.join("\n"), []),
    [
      { kind: "gap", source: path + " one@1", identity: pin },
      { kind: "gap", source: path + " two@1", identity: pin },
    ],
  );
});

test("captured hex witnesses outside fixture directories surface once", () => {
  for (const path of [
    "crates/warp-core/src/collections_slot/traversal/candidate.hex",
    "lawpacks/example/witness/operation.hex",
    "tests/host/fixtures/reading.hex",
  ]) {
    assert.deepEqual(
      discover(new Map([[path, identity]]), () => "", []),
      [{ kind: "gap", source: path, identity: "git:" + identity }],
    );
  }
});
