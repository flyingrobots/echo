// Writes jedit's schema-2 runtime cases (the 40 fixture rows and the
// additions) with the edge type ids, as jedit's tests/run-rows.mjs does.
// Usage: node write-cases.mjs <jedit-worktree> <out.json>
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const [jedit, out] = process.argv.slice(2);
const fixtures = path.join(jedit, 'contracts/jedit/acceptance/replace-range-schema-2/replace-range-schema-2.fixtures.json');
const { runtimeCases } = await import(path.join(jedit, 'edict/replace-range/tests/runtime-cases.mjs'));
const { profile } = JSON.parse(readFileSync(fixtures, 'utf8'));
const edgeTypeNames = Object.fromEntries(Object.entries(profile.edgeTypes).map(([name, { id }]) => [id, name]));
const edgeTypeIds = Object.keys(edgeTypeNames).sort();
writeFileSync(out, JSON.stringify(runtimeCases(fixtures).map((entry) => ({ ...entry, edgeTypeIds, edgeTypeNames }))));
