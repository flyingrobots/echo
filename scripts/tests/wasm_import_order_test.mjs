// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const script = join(root, 'scripts', 'wasm-import-order.mjs');
const scratch = join(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), 'wasm-import-order-test');
mkdirSync(scratch, { recursive: true });

// A module whose function imports are, in order, the given names under "wbg".
function moduleWithImports(names) {
    const encoder = new TextEncoder();
    const entries = names.flatMap((name) => {
        const module = encoder.encode('wbg');
        const field = encoder.encode(name);
        return [module.length, ...module, field.length, ...field, 0x00, 0x00];
    });
    const imports = [names.length, ...entries];
    return Uint8Array.from([
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
        0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type section: one () -> ()
        0x02, imports.length, ...imports,
    ]);
}

function run(file) {
    return spawnSync('node', [script, file], { encoding: 'utf8' }).status;
}

test('cast imports in ascending order pass', () => {
    const file = join(scratch, 'sorted.wasm');
    writeFileSync(file, moduleWithImports(['__wbg_a', '__wbindgen_cast_1', '__wbindgen_cast_2']));
    assert.equal(run(file), 0);
});

test('cast imports out of order fail, whatever surrounds them', () => {
    const file = join(scratch, 'unsorted.wasm');
    writeFileSync(file, moduleWithImports(['__wbindgen_cast_2', '__wbg_z', '__wbindgen_cast_1']));
    assert.equal(run(file), 1);
});

test('an unreadable module is a usage error, not a pass', () => {
    const file = join(scratch, 'garbage.wasm');
    writeFileSync(file, 'not wasm');
    assert.equal(run(file), 2);
});
