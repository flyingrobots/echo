// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const lowerer = 'echo-edict-provider-lowerer';
const verifier = 'echo-edict-provider-verifier';
const strict = '-- -D warnings -D missing_docs';
const wasm = 'wasm32-unknown-unknown';

// Capture the external tool boundary. Use the actual changed-file classifier,
// package selection and lane functions without installing a target or running builds.
function dispatch(packages: string[], failWasm = false) {
  const scratch = mkdtempSync(join(tmpdir(), 'echo-provider-'));
  try {
    const changed = join(scratch, 'changed');
    writeFileSync(changed, packages.map(name => `crates/${name}/src/lib.rs\n`).join(''));
    return spawnSync('bash', ['-c', `
      rustup() { echo "rustup $*"; }
      cargo() {
        echo "cargo $*"
        if [[ $FAIL_WASM == yes && " $* " == *" --target "* ]]; then return 42; fi
      }
      unset PINNED
      source scripts/verify-local.sh detect
      prepare_full_scope
      if [[ $FULL_SCOPE_RUN_EDICT_PROVIDER_HOST == 1 ]]; then
        run_full_lane_edict_provider_wasm_clippy
      fi
      run_full_lane_clippy_support
    `, 'scripts/verify-local.sh'], {
      cwd: new URL('../../', import.meta.url),
      encoding: 'utf8',
      timeout: 10_000,
      env: {
        ...process.env,
        FAIL_WASM: failWasm ? 'yes' : 'no',
        VERIFY_CHANGED_FILES_FILE: changed,
        VERIFY_STAMP_DIR: scratch,
        VERIFY_LANE_ROOT: scratch,
      },
    });
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

for (const packages of [[lowerer], [verifier], [lowerer, verifier]]) {
  test(`Wasm adapter and subsequent workspace dispatch for ${packages.join(', ')}`, () => {
    const result = dispatch(packages);
    assert.ifError(result.error);
    assert.equal(result.status, 0, result.stderr);
    const calls = result.stdout.split('\n').filter(line => /^(cargo|rustup) /.test(line));
    assert.deepEqual(calls, [
      `rustup target add ${wasm} --toolchain 1.90.0`,
      ...packages.map(name => `cargo +1.90.0 clippy -p ${name} --target ${wasm} --lib ${strict}`),
      `cargo +1.96.0 clippy -p ${packages.join(' -p ')} --lib --tests ${strict}`,
    ]);
  });
}

test('a failed Wasm Clippy invocation fails verification', () => {
  const result = dispatch([lowerer, verifier], true);
  assert.ifError(result.error);
  assert.equal(result.status, 42, result.stderr);
});
