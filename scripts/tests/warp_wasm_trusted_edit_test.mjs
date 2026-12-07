// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const require = createRequire(import.meta.url);
const wasm = require(
  path.join(REPO_ROOT, 'crates', 'warp-wasm', 'pkg-trusted-edit', 'trusted_edit.js'),
);

test('a committing tick runs on wasm32 and replaces the atom', () => {
  const report = JSON.parse(wasm.witness_committing_tick('before', 'after'));
  assert.equal(report.posture, 'committed');
  assert.equal(report.atom, 'after');
  assert.equal(report.worldlineTickAfter, 1);
  assert.match(report.commitId, /^[0-9a-f]{64}$/);
  assert.notEqual(report.stateRootBefore, report.stateRootAfter);
});
