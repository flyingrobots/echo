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
  const report = wasm.witness_committing_tick('before', 'after');
  assert.equal(report.posture, 'committed');
  assert.equal(report.atom, 'after');
  assert.equal(report.worldlineTickAfter, 1);
  assert.match(report.commitId, /^[0-9a-f]{64}$/);
  assert.notEqual(report.stateRootBefore, report.stateRootAfter);
});

const SOURCE = 'fn main() {\n    println!("hi");\n}\n';

test('open, propose, read: Echo commits a range edit and the page reads it back', () => {
  const h = wasm.edit_open(SOURCE);
  try {
    const first = wasm.edit_read(h, 0, 4096);
    assert.equal(first.ok, true);
    assert.equal(first.view.text, SOURCE);
    assert.match(first.view.basis.digest, /^[0-9a-f]{64}$/);
    assert.equal(first.view.basis.worldlineTick, 0);

    const done = wasm.edit_propose(h, first.view.basis, 3, 7, 'start');
    assert.equal(done.ok, true);
    assert.equal(done.committed.receipt.posture, 'committed');
    assert.equal(done.committed.receipt.worldlineTickAfter, 1);
    assert.deepEqual(done.committed.basisBefore, first.view.basis);

    const after = wasm.edit_read(h, 0, 4096);
    assert.equal(after.view.text, SOURCE.replace('main', 'start'));
    assert.deepEqual(after.view.basis, done.committed.basisAfter);
    assert.equal(wasm.edit_history(h).length, 1);
  } finally {
    wasm.edit_close(h);
  }
});

test('a stale-basis edit is refused by Echo and the text is unchanged', () => {
  const h = wasm.edit_open('abc');
  try {
    const stale = wasm.edit_read(h, 0, 16).view.basis;
    assert.equal(wasm.edit_propose(h, stale, 0, 0, 'x').ok, true);
    const refused = wasm.edit_propose(h, stale, 0, 0, 'y');
    assert.equal(refused.ok, false);
    assert.equal(refused.refusal.kind, 'stale_basis');
    assert.equal(wasm.edit_read(h, 0, 16).view.text, 'xabc');
    assert.equal(wasm.edit_history(h).length, 1);
  } finally {
    wasm.edit_close(h);
  }
});

test('reads are bounded and bad ranges are refused as data', () => {
  const h = wasm.edit_open('aé€z');
  try {
    const window = wasm.edit_read(h, 0, 2);
    assert.equal(window.view.text, 'a');
    assert.equal(window.view.truncated, true);
    assert.equal(window.view.totalLen, 7);
    const basis = window.view.basis;
    assert.equal(wasm.edit_propose(h, basis, 2, 3, 'x').refusal.kind, 'bad_range');
    assert.equal(
      wasm.edit_propose(h, { digest: '0'.repeat(64), worldlineTick: 0 }, 0, 0, 'x').refusal.kind,
      'unknown_basis',
    );
    assert.equal(wasm.edit_propose(h, 'not a basis', 0, 0, 'x').refusal.kind, 'unknown_basis');
    assert.throws(() => wasm.edit_read(999, 0, 1));
  } finally {
    wasm.edit_close(h);
  }
});

test('offsets that are not whole in-range numbers are refused, never coerced', () => {
  const h = wasm.edit_open('abcdef');
  try {
    const basis = wasm.edit_read(h, 0, 16).view.basis;
    for (const bad of [1.5, -1, Number.NaN, 2 ** 32, Infinity]) {
      const refused = wasm.edit_propose(h, basis, bad, 2, 'x');
      assert.equal(refused.ok, false, `start ${bad}`);
      assert.equal(refused.refusal.kind, 'bad_range', `start ${bad}`);
      assert.equal(wasm.edit_propose(h, basis, 0, bad, 'x').refusal.kind, 'bad_range');
      assert.equal(wasm.edit_read(h, bad, 1).refusal.kind, 'bad_range');
    }
    assert.equal(wasm.edit_read(h, 0, 16).view.text, 'abcdef');
    assert.equal(wasm.edit_history(h).length, 0);
  } finally {
    wasm.edit_close(h);
  }
});

test('the stale refusal names the obstruction Echo returned', () => {
  const h = wasm.edit_open('abc');
  try {
    const stale = wasm.edit_read(h, 0, 16).view.basis;
    wasm.edit_propose(h, stale, 0, 0, 'x');
    const refused = wasm.edit_propose(h, stale, 0, 0, 'y');
    assert.match(refused.refusal.message, /PreconditionMismatch/);
  } finally {
    wasm.edit_close(h);
  }
});

test('a proposal on a text the document returned to is stale (A, B, A)', () => {
  const h = wasm.edit_open('A');
  try {
    const firstA = wasm.edit_read(h, 0, 8).view.basis;
    assert.equal(wasm.edit_propose(h, firstA, 0, 1, 'B').ok, true);
    const b = wasm.edit_read(h, 0, 8).view.basis;
    assert.equal(wasm.edit_propose(h, b, 0, 1, 'A').ok, true);
    const secondA = wasm.edit_read(h, 0, 8).view.basis;
    assert.equal(secondA.digest, firstA.digest);
    assert.equal(secondA.worldlineTick, 2);
    const refused = wasm.edit_propose(h, firstA, 0, 1, 'Z');
    assert.equal(refused.ok, false);
    assert.equal(refused.refusal.kind, 'stale_basis');
    assert.equal(wasm.edit_read(h, 0, 8).view.text, 'A');
    assert.equal(wasm.edit_propose(h, secondA, 0, 1, 'Z').ok, true);
  } finally {
    wasm.edit_close(h);
  }
});

test('the session still edits after a refusal, and malformed bases are unknown', () => {
  const h = wasm.edit_open('abc');
  try {
    const stale = wasm.edit_read(h, 0, 16).view.basis;
    assert.equal(wasm.edit_propose(h, stale, 0, 0, 'x').ok, true);
    assert.equal(wasm.edit_propose(h, stale, 0, 0, 'y').refusal.kind, 'stale_basis');
    const head = wasm.edit_read(h, 0, 16).view.basis;
    assert.equal(wasm.edit_propose(h, head, 0, 0, 'z').ok, true);
    assert.equal(wasm.edit_read(h, 0, 16).view.text, 'zxabc');
    const { digest } = head;
    for (const worldlineTick of [1.5, -1, 2 ** 53, Number.NaN, '1']) {
      const refused = wasm.edit_propose(h, { digest, worldlineTick }, 0, 0, 'q');
      assert.equal(refused.refusal.kind, 'unknown_basis', `tick ${worldlineTick}`);
    }
    assert.equal(
      wasm.edit_propose(h, { digest: 7, worldlineTick: 0 }, 0, 0, 'q').refusal.kind,
      'unknown_basis',
    );
  } finally {
    wasm.edit_close(h);
  }
});

test("another caller's refused proposal does not change the head", () => {
  const h = wasm.edit_open('abc');
  try {
    const first = wasm.edit_read(h, 0, 16).view.basis;
    assert.equal(wasm.edit_propose(h, first, 0, 0, 'x').ok, true);
    const head = wasm.edit_read(h, 0, 16).view.basis;
    assert.equal(wasm.edit_propose(h, first, 0, 0, 'y').refusal.kind, 'stale_basis');
    assert.deepEqual(wasm.edit_read(h, 0, 16).view.basis, head);
    assert.equal(wasm.edit_propose(h, head, 0, 0, 'z').ok, true);
  } finally {
    wasm.edit_close(h);
  }
});
