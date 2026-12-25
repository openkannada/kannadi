// Checks the built package in Node: node crates/kannadi-search-wasm/test/smoke.mjs [build directory]
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const dir = resolve(process.argv[2] ?? join(here, "../../../target/search-web"));
const wasm = await import(pathToFileURL(join(dir, "kannadi_search_wasm.js")).href);
wasm.initSync({ module: readFileSync(join(dir, "kannadi_search_wasm_bg.wasm")) });

const text = "ಮರಗಳಲ್ಲಿ 🌳 ಹಕ್ಕಿಗಳಿವೆ";
const tokens = wasm.analyze(text, true);
assert.deepEqual(tokens.keys, ["ಮರ", "ಹಕ್ಕಿ"]);
const offsets = [...tokens.offsets];
assert.equal(text.slice(offsets[2], offsets[3]), "ಹಕ್ಕಿಗಳಿವೆ");
assert.deepEqual(wasm.analyze("ಮರಗಳಲ್ಲಿ", false).keys, ["ಮರಗಳಲ್ಲಿ"]);
assert.deepEqual(wasm.analyze("ಕನ್‌ನಡದ", true).keys, wasm.analyze("ಕನ್ನಡ", true).keys);
assert.deepEqual(wasm.analyze("PÀ£ÀßqÀ", true).keys, ["ಕನ್ನಡ"]);
assert.equal(wasm.latinKey("neeru", "medium"), wasm.phoneticKey("ನೀರು", "medium"));
assert.throws(() => wasm.latinKey("neeru", "wide"));
console.log("kannadi-search-wasm: ok");
