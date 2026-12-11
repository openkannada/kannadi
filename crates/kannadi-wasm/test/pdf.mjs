// Checks readPdf in the package pdf.sh builds: node crates/kannadi-wasm/test/pdf.mjs [build directory]
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const dir = resolve(process.argv[2] ?? join(here, "../../../target/pdf-web"));
const wasm = await import(pathToFileURL(join(dir, "kannadi_wasm.js")).href);
wasm.initSync({ module: readFileSync(join(dir, "kannadi_wasm_bg.wasm")) });

// legacy.docx exported to PDF by LibreOffice; see the README beside it.
const pdf = wasm.readPdf(readFileSync(join(here, "../../kannadi-cli/tests/fixtures/legacy.pdf")));
const { texts, layouts, problemPages, skippedFonts, unreadableGlyphs } = pdf;
pdf.free();
assert.deepEqual([...problemPages], []);
assert.deepEqual(skippedFonts, []);
assert.equal(unreadableGlyphs, 0);
const options = new wasm.NudiOptions();
const text = texts.map((t, i) => (layouts[i] ? wasm.toUnicode(t, layouts[i], options).text : t)).join("");
options.free();
assert.ok(layouts.includes("nudi") && layouts.includes("akruti"), layouts.join());
assert.ok(text.startsWith("ಕಾಮಗಾರಿ ಕೈಗೊಳ್ಳವುದು. ಸರ್ಕಾರಿ ಪ್ರೌಢಶಾಲಾ ಕಟ್ಟಡಗಳಿಗೆ ಅಗತ್ಯವಿರುವ\n\nಪೀರಿಕೆ ರಾಜ್ಯದಲ್ಲಿನ"), text);
assert.ok(text.includes("\nRural Development Department, 2002: ಸುಧಾರಣೆಯನ್ನು ಅವಲಂಬಿಸಿದ್ದು, ಮಾನವ\n"), text);
assert.ok(text.includes("\nಶಿಕ್ಷಣ, ಆರೋಗ್ಯ, ವೈದ್ಯಕೀಯ ಶಿಕ್ಷಣ, ನೀರು ಸರಬರಾಜು, ಮತ್ತು\n"), text);
assert.ok(text.endsWith("\n\nTotal\n\nEnd"), text);

assert.throws(() => wasm.readPdf(new Uint8Array([1, 2, 3])), /not a readable PDF/);
// The editor's other functions are in this build too.
assert.equal(wasm.fontLayout("BRH Kannada"), "nudi");
console.log(`readPdf: ${texts.length} segments, ${text.length} characters`);
