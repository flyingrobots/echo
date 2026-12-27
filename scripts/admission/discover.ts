// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
import type { Input } from "./verify.ts";

// The reviewed tree digest is the completeness guard. Report the actual
// lockfile and fixture members too, including files absent from the audit.
export function discover(
  paths: Map<string, string>,
  read: (path: string) => string,
  known: readonly Input[],
): Input[] {
  const members: Input[] = [];
  const copies = new Set(
    known.flatMap((i) => (i.kind === "copy" ? [i.path] : [])),
  );
  for (const [path, oid] of paths) {
    if (
      path.includes("/fixtures/") &&
      !copies.has(path) &&
      /^(crates|tests|xtask)\//.test(path)
    ) {
      members.push({
        kind: "gap",
        source: path,
        identity: "git:" + oid,
      });
    }
    if (path !== "Cargo.lock" && !path.endsWith("/Cargo.lock")) continue;
    for (const entry of read(path).split("[[package]]")) {
      const [, source] = /^source = "([^"]+)"/m.exec(entry) ?? [];
      if (!source) continue;
      const [, name] = /^name = "([^"]+)"/m.exec(entry) ?? [];
      const [, version] = /^version = "([^"]+)"/m.exec(entry) ?? [];
      const [, checksum] = /^checksum = "([a-f0-9]{64})"/m.exec(entry) ?? [];
      members.push({
        kind: "gap",
        source: path + " " + name + "@" + version,
        identity: source.startsWith("registry+")
          ? (checksum ?? "missing checksum")
          : source,
      });
    }
  }
  return members;
}
