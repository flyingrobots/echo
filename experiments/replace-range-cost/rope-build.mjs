// echo#1124 harness: re-pin the rope lawpack to the echo.dpo@2 profile and the
// /v3 intrinsics catalog of an Echo checkout, regenerate it with a budget, and
// pin the sources. Usage: node rope-build.mjs <jedit> <echo> [steps alloc read write]
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const [jedit, echo, steps, alloc, readB, writeB] = process.argv.slice(2);
const root = path.join(jedit, 'edict/replace-range');
const pinsPath = path.join(root, 'rope/echo-dpo-2-profile.json');
const pins = JSON.parse(readFileSync(pinsPath, 'utf8'));
pins.profile.digest = 'sha256:4e60b1297d4d5e38bb9029d225a7074c9e0a7932792cb8644276cdf7ceeb173c';
pins.intrinsicCatalogHex = readFileSync(
  path.join(echo, 'schemas/edict-provider/package/v1/generated/resources/resource.target-intrinsics-3.cbor'),
).toString('hex');
writeFileSync(pinsPath, `${JSON.stringify(pins, null, 1)}\n`);

const lawpackModule = await import(path.join(root, 'tests/rope-lawpack.mjs'));
const lawpack = lawpackModule.ropeLawpack({ closure: true, outputDirectory: 'vendor/jedit-text-2' });
const adapter = lawpack.lawpack.targetAdapters[0];
const budget = Object.values(adapter.budgets)[0];
if (steps) budget.maxSteps = Number(steps);
if (alloc) budget.maxAllocatedBytes = Number(alloc);
const config = lawpack.lawpack.localResources.find((r) => r.name === 'echo-config').value;
if (steps) config.budgetCeiling.steps = Number(steps);
if (alloc && !process.env.CONFIG_ALLOC) config.maxAllocatedBytes = Number(alloc); if (process.env.CONFIG_ALLOC) config.maxAllocatedBytes = Number(process.env.CONFIG_ALLOC);
if (readB) config.budgetCeiling.readBytes = Number(readB);
if (writeB) config.budgetCeiling.writeBytes = Number(writeB);
if (process.env.GRAPH_SCANS) config.graphReads.maxEdgeScans = Number(process.env.GRAPH_SCANS);
if (process.env.GRAPH_NODES) config.graphReads.maxClosureNodes = Number(process.env.GRAPH_NODES);
if (process.env.GRAPH_DEPTH) config.graphReads.maxClosureDepth = Number(process.env.GRAPH_DEPTH);
writeFileSync(path.join(root, 'rope/edict.lawpack.json'), `${JSON.stringify(lawpack, null, 2)}\n`);
console.log('LAWPACK', JSON.stringify(budget), JSON.stringify(config.budgetCeiling), config.maxAllocatedBytes);
