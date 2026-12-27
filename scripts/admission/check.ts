// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";

function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}
async function api(source: string, path: string) {
  const headers: Record<string, string> = {};
  if (process.env.GH_TOKEN)
    headers.Authorization = "Bearer " + process.env.GH_TOKEN;
  const response = await fetch(
    "https://api.github.com/repos/" + source + path,
    { headers, redirect: "error", signal: AbortSignal.timeout(10000) },
  );
  if (!response.ok) throw Error("lookup failed");
  const body: unknown = await response.json();
  if (!object(body)) throw Error("invalid response");
  return body;
}
export async function reachable(source: string, sha: string, get = api) {
  const repo = await get(source, "");
  if (repo.full_name !== source || repo.default_branch !== "main") return false;
  const ref = await get(source, "/git/ref/heads/main");
  if (
    ref.ref !== "refs/heads/main" ||
    !object(ref.object) ||
    ref.object.type !== "commit" ||
    typeof ref.object.sha !== "string" ||
    !/^[0-9a-f]{40}$/.test(ref.object.sha)
  )
    return false;
  const comparison = await get(
    source,
    "/compare/" + sha + "..." + ref.object.sha,
  );
  return (
    object(comparison.base_commit) &&
    comparison.base_commit.sha === sha &&
    object(comparison.merge_base_commit) &&
    comparison.merge_base_commit.sha === sha
  );
}
export async function asset(
  source: string,
  tag: string,
  name: string,
  get = api,
) {
  const release = await get(
    source,
    "/releases/tags/" + encodeURIComponent(tag),
  );
  if (
    release.tag_name !== tag ||
    release.draft !== false ||
    !Array.isArray(release.assets)
  )
    return;
  const match: unknown = release.assets.find(
    (item: unknown) =>
      object(item) && item.name === name && item.state === "uploaded",
  );
  if (
    object(match) &&
    typeof match.digest === "string" &&
    match.digest.startsWith("sha256:")
  )
    return match.digest.slice(7);
}
export const policy = "scripts/admission/inventory.ts";
export function git(dir: string, ...args: string[]) {
  return execFileSync("git", ["-C", dir, ...args], {
    maxBuffer: 16 * 1024 * 1024,
  });
}
export function hash(dir: string, path: string) {
  if (path !== ".")
    return createHash("sha256")
      .update(git(dir, "show", "HEAD:" + path))
      .digest("hex");
  // Preserve arbitrary filename bytes. Only the trusted declaration is self-referential.
  const entries = git(dir, "ls-tree", "-rz", "HEAD")
    .toString("latin1")
    .split("\0");
  const tree = entries
    .filter((entry) => entry.split("\t").slice(1).join("\t") !== policy)
    .join("\0");
  return createHash("sha256").update(tree, "latin1").digest("hex");
}
