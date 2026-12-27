// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
type Origin = { source: string; identity: string };
export type Input = Origin &
  (
    | { kind: "commit" }
    | { kind: "copy"; path: string; digest: string }
    | { kind: "release"; asset: string; digest: string }
    | { kind: "gap" }
    | { kind: "snapshot"; path: string }
  );
type Lookup = {
  reachable: (source: string, revision: string) => Promise<boolean>;
  asset: (
    source: string,
    tag: string,
    name: string,
  ) => Promise<string | undefined>;
  hash: (path: string) => string;
};
const sha256 = /^[a-f0-9]{64}$/;
const criteria = {
  commit: "default branch ancestry",
  copy: "published origin and audited SHA-256",
  release: "named release and asset SHA-256",
  snapshot: "audited SHA-256",
  gap: "unresolved input",
};
async function check(input: Input, lookup: Lookup) {
  const { source, identity } = input;
  if (!source || !identity) return false;
  switch (input.kind) {
    case "gap":
      return false;
    case "snapshot":
      return sha256.test(identity) && lookup.hash(input.path) === identity;
    case "release":
      return (
        !!input.asset &&
        sha256.test(input.digest) &&
        (await lookup.asset(source, identity, input.asset)) === input.digest
      );
    case "copy":
    case "commit":
      return (
        /^[a-f0-9]{40}$/.test(identity) &&
        (input.kind === "commit" ||
          (sha256.test(input.digest) &&
            lookup.hash(input.path) === input.digest)) &&
        (await lookup.reachable(source, identity))
      );
    default:
      return false;
  }
}
export async function verify(inputs: readonly Input[], lookup: Lookup) {
  const rows = [];
  if (!inputs.length)
    inputs = [{ kind: "gap", source: "inventory", identity: "empty" }];
  for (const input of inputs) {
    let pass = false;
    try {
      pass = await check(input, lookup);
    } catch {
      /* An unavailable lookup is never evidence. */
    }
    rows.push({
      ...input,
      criterion: criteria[input.kind] ?? "unknown",
      result: pass ? "pass" : "refuse",
    });
  }
  return rows;
}
