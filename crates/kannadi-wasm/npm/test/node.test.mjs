// Tests the packed npm package: KANNADI_TGZ=kannadi-x.y.z.tgz node --test crates/kannadi-wasm/npm/test/node.test.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, test } from "node:test";

const tarball = resolve(process.env.KANNADI_TGZ ?? assert.fail("set KANNADI_TGZ to the packed .tgz"));
const dir = mkdtempSync(join(tmpdir(), "kannadi-npm-"));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(join(dir, "package.json"), '{ "type": "module" }');
execFileSync("npm", ["install", "--no-audit", "--no-fund", "--offline", tarball], { cwd: dir, stdio: "ignore" });
const kannadi = await import(join(dir, "node_modules", "kannadi", "node.mjs"));
const viaName = execFileSync("node", ["-e", 'import("kannadi").then(k => console.log(k.bestLayout("PÀ£ÀßqÀ")))'], { cwd: dir }).toString().trim();

const NUDI = "¸ÀPÁðj ¥ÁæxÀ«ÄPÀ ±Á¯ÉUÀ¼À°è ²PÀëPÀjUÉ vÀgÀ¨ÉÃw ¤ÃqÀÄªÀÅzÀÄ.";
const UNICODE = "ಸರ್ಕಾರಿ ಪ್ರಾಥಮಿಕ ಶಾಲೆಗಳಲ್ಲಿ ಶಿಕ್ಷಕರಿಗೆ ತರಬೇತಿ ನೀಡುವುದು.";

test("the package name resolves to the Node entry", () => {
  assert.equal(viaName, "nudi");
});

test("the browser pattern, await init(), also works in Node", async () => {
  await kannadi.default();
  assert.equal(kannadi.toUnicode("PÀ£ÀßqÀ", "nudi", new kannadi.NudiOptions()).text, "ಕನ್ನಡ");
});

test("converts a real Nudi line and back", () => {
  const c = kannadi.toUnicode(NUDI, "nudi", new kannadi.NudiOptions());
  assert.equal(c.text, UNICODE);
  assert.equal(c.isClean, true);
  assert.equal(kannadi.toUnicode(kannadi.unicodeToNudi(UNICODE).text, "nudi", new kannadi.NudiOptions()).text, UNICODE);
});

test("reports unknown glyphs in UTF-16 units of the output", () => {
  const c = kannadi.toUnicode("PÀ£ÀßqÀ õ ¥Àæ õ", "baraha", new kannadi.NudiOptions());
  assert.equal(c.unknownInText.length, 2);
  for (const at of c.unknownInText) assert.equal(c.text[at], "õ");
});

test("finds layouts from fonts and text, and rejects unknown layouts", () => {
  assert.equal(kannadi.fontLayout("BRH Kannada"), "nudi");
  assert.equal(kannadi.fontLayout("Noto Sans Kannada"), undefined);
  assert.equal(kannadi.bestLayout(NUDI), "nudi");
  assert.throws(() => kannadi.toUnicode("x", "devanagari", new kannadi.NudiOptions()), /unknown layout/);
});

test("reads .doc and RTF files as segments to convert or keep", () => {
  const rtf = new TextEncoder().encode("{\\rtf1\\ansi{\\fonttbl{\\f0 Nudi 04 k;}{\\f1 Arial;}}\\f0 P\\'c0\\'a3\\'df 12\\f1  Office\\par}");
  const word = kannadi.readWord(rtf);
  assert.deepEqual(word.texts, ["PÀ£ß 12", " Office"]);
  assert.deepEqual(word.layouts, ["nudi", ""]);
  assert.deepEqual(word.fonts, ["", "Arial"]);
  assert.deepEqual(word.parts, ["body", "body"]);
  assert.deepEqual(Array.from(word.kannadaDigits), [1, 0]);
  const options = new kannadi.NudiOptions();
  options.kannadaDigits = word.kannadaDigits[0] === 1;
  assert.equal(kannadi.toUnicode(word.texts[0], word.layouts[0], options).text, "ಕನ್ನ ೧೨");
  assert.throws(() => kannadi.readWord(new Uint8Array([1, 2, 3])), /not a Word document/);
});
