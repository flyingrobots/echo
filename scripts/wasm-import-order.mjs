// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//
// Exits 0 when a wasm module's `__wbindgen_cast_*` imports appear in ascending
// name order, 1 when they do not, 2 on a usage or read error.
//
// wasm-bindgen 0.2.106 orders its `__wbindgen_cast_*` imports differently from
// run to run on identical input. The build script reruns it until the order is
// that canonical one, so the published bytes are reproducible.
//
// Usage: node scripts/wasm-import-order.mjs FILE.wasm
import { readFileSync } from 'node:fs';

const file = process.argv[2];
if (process.argv.length !== 3 || file === undefined) {
    console.error('usage: node scripts/wasm-import-order.mjs FILE.wasm');
    process.exit(2);
}
let imports;
try {
    imports = WebAssembly.Module.imports(new WebAssembly.Module(readFileSync(file)));
} catch (error) {
    console.error(`error: cannot read imports of ${file}: ${error.message}`);
    process.exit(2);
}
const keys = imports
    .filter((entry) => entry.name.startsWith('__wbindgen_cast_'))
    .map((entry) => `${entry.module}\u0000${entry.name}`);
const sorted = [...keys].sort();
process.exit(keys.every((key, index) => key === sorted[index]) ? 0 : 1);
