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

function run(...files) {
    return spawnSync('node', [script, ...files], { encoding: 'utf8' }).status;
}

test('identical import sequences pass', () => {
    const a = join(scratch, 'a.wasm');
    const b = join(scratch, 'b.wasm');
    writeFileSync(a, moduleWithImports(['__wbindgen_cast_1', '__wbindgen_cast_2']));
    writeFileSync(b, moduleWithImports(['__wbindgen_cast_1', '__wbindgen_cast_2']));
    assert.equal(run(a, b), 0);
});

test('the same imports in a different order differ, as wasm-bindgen 0.2.106 produced', () => {
    const a = join(scratch, 'a.wasm');
    const b = join(scratch, 'swapped.wasm');
    writeFileSync(a, moduleWithImports(['__wbindgen_cast_1', '__wbindgen_cast_2']));
    writeFileSync(b, moduleWithImports(['__wbindgen_cast_2', '__wbindgen_cast_1']));
    assert.equal(run(a, b), 1);
});

test('an unreadable module is a usage error, not a pass', () => {
    const a = join(scratch, 'a.wasm');
    const file = join(scratch, 'garbage.wasm');
    writeFileSync(file, 'not wasm');
    assert.equal(run(a, file), 2);
});
