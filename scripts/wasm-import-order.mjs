// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//
// Diagnoses two wasm modules that should be byte-identical: exits 0 when their
// import lists (module, name, kind) are the same sequence, 1 when they differ
// (printing the first difference), 2 on a usage or read error. The
// browser-wasm workflow runs it when the byte comparison fails, so the failure
// names where the builds diverge.
//
// Usage: node scripts/wasm-import-order.mjs A.wasm B.wasm
import { readFileSync } from 'node:fs';

if (process.argv.length !== 4) {
    console.error('usage: node scripts/wasm-import-order.mjs A.wasm B.wasm');
    process.exit(2);
}

function importsOf(file) {
    try {
        return WebAssembly.Module.imports(new WebAssembly.Module(readFileSync(file))).map(
            (entry) => `${entry.module}::${entry.name} (${entry.kind})`,
        );
    } catch (error) {
        console.error(`error: cannot read imports of ${file}: ${error.message}`);
        process.exit(2);
    }
}

const [left, right] = [importsOf(process.argv[2]), importsOf(process.argv[3])];
const length = Math.max(left.length, right.length);
for (let index = 0; index < length; index += 1) {
    if (left[index] !== right[index]) {
        console.log(`imports differ at index ${index}: ${left[index]} vs ${right[index]}`);
        process.exit(1);
    }
}
console.log(`imports identical (${left.length})`);
