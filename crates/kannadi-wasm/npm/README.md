# kannadi

Convert Kannada text typed in the legacy Nudi, Baraha, Akruti, Shree-Lipi, Nudi B-Akshara and Kan-Eng fonts to Unicode, and Unicode back to Nudi, in Node and in the browser. This is the [kannadi](https://github.com/openkannada/kannadi) Rust library compiled to WebAssembly, the same code that runs the [online editor](https://openkannada.org/editor/).

```sh
npm install kannadi
```

In Node 18 or later, the module is ready on import:

```js
import { toUnicode, unicodeToNudi, bestLayout, fontLayout, NudiOptions } from "kannadi";

const c = toUnicode("PÀ£ÀßqÀ", "nudi", new NudiOptions()); // text copied from a Nudi or Baraha document
console.log(c.text, c.isClean);       // ಕನ್ನಡ true
console.log(bestLayout("¸ÀPÁðj"));    // nudi
console.log(fontLayout("BRH Kannada")); // nudi
console.log(unicodeToNudi("ಕನ್ನಡ").text); // PÀ£ÀßqÀ, to set in a Nudi font
```

In the browser, or with a bundler such as Vite or webpack, call the default export once to load the WebAssembly file:

```js
import init, { toUnicode, NudiOptions } from "kannadi";

await init();
toUnicode("PÀ£ÀßqÀ", "nudi", new NudiOptions()).text; // ಕನ್ನಡ
```

Layouts are `"nudi"` (also `"baraha"`), `"akruti"`, `"shree-lipi"`, `"shree-lipi-7"`, `"nudi-b"` and `"kan-eng"`. The options argument is required: pass `new NudiOptions()`, which sets `kannadaDigits` and `zeroAsAnusvara`. A conversion keeps glyphs it cannot place and lists their positions in `unknown` (in the input) and `unknownInText` (in the output). `malformed` is a flat list of start and end pairs in the output. All positions are in UTF-16 units, so they index JavaScript strings directly. TypeScript types are included.

`readWord(bytes)` reads a Word 97 to 2003 `.doc` file or an RTF file, given as a `Uint8Array`, and returns its text as segments: `texts`, the `layouts` to convert each one in (`""` for text to keep as it is), `kannadaDigits` (1 for a segment in a font such as Nudi 04 k, which draws Kannada digits), `fonts` (the font of each segment to keep, so you can name one that was not converted), and `parts` (where in the file each segment is from, such as `"body"`, `"header"` or `"footer"`, and `""` for the empty line between 2 parts). Paragraphs are separated by `\n`, with an empty line between the body, the footnotes, each header, each footer and other parts. Each getter copies its array out of WebAssembly, so read each once. It throws for any other file, and for Word 6 or 95 and password-protected files.

```js
import { readFileSync } from "node:fs";
import { readWord, toUnicode, NudiOptions } from "kannadi";

const word = readWord(readFileSync("letter.doc"));
const { texts, layouts, kannadaDigits } = word;
word.free();
const text = texts
  .map((t, i) => {
    if (!layouts[i]) return t;
    const options = new NudiOptions();
    options.kannadaDigits = kannadaDigits[i] === 1;
    return toUnicode(t, layouts[i], options).text;
  })
  .join("");
```

When you bundle for Node (esbuild or webpack with a Node target), mark `kannadi` as external or copy `kannadi_wasm_bg.wasm` next to the bundle, since the Node entry reads it from beside itself.

Licensed under MIT or Apache-2.0, at your option.

Part of [Open Kannada](https://github.com/openkannada), free and open-source tools that make Kannada work properly on computers.
