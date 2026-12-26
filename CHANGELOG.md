# Changelog

## Unreleased

The next release is 0.3.0, since `kannadi-flow` has a breaking change.

### Added

- Shree-Lipi 7, `Layout::ShreeLipi7` and `shree-lipi-7`: text in SHREE-KAN7-0850 and SHREE-KAN7-Shreenidhi-0850, which Karnataka's school exam board uses for its SSLC papers. These fonts moved ಧಿ, ಫ, ್ಫ and ್ತ್ರ from their codes in Shree-Kan-0850. The fonts were known as legacy fonts with no table, so 22 papers of 2021 to 2024 gave no Kannada; they now give 122,752 Kannada characters with 18 unknown glyphs and 3 malformed syllables. Some phrases in these PDFs are saved as pictures and are still missing.
- `kannadi-flow`: `pdf::read`, the PDF reader moved out of `kannadi-cli` behind a new `pdf` feature. It gives each page's lines as legacy glyph codes with their layout and text to keep, marks where a paragraph starts by the gap above a line, lists the pages and fonts it left out, and refuses a PDF that needs a password to open. `kannadi to-unicode` reads PDFs through it, with output unchanged on 7 public PDFs and the test suite.
- `kannadi-wasm`: `readPdf(bytes)`, behind the `pdf` feature, reads a PDF into the same segments as `readWord`, with an empty line between paragraphs and pages, and lists the pages, fonts and glyphs it could not read. It throws a plain message for a PDF that needs a password, has no text layer, or has no Kannada it can read. The feature takes the module from 696 KB to 1.3 MB, so a page can load that build only when a PDF is opened. Font encodings are read from tables kept in `kannadi-flow`: lopdf looks glyph names up in 1 function of 527 KB of WebAssembly, which Node 24 runs out of memory compiling.

- `legacy::nudi_unicode_font` and `nudi_legacy_font`: the NudiUni font of the same design as a numbered Nudi font, and back. `nudi_font_with_digits`: its `k` or `e` font.
- `kannadi to-unicode --nudi-uni` sets text from Nudi 01 to Nudi 20 in the NudiUni font of the same number, for moving a document from Nudi 4 to Nudi 6.
- `kannadi-wasm`: `syllableStarts(text, layout)`, the offsets where legacy text can be cut without splitting a syllable.
- `kannadi-wasm`: `readWord(bytes).fonts`, the font of each segment kept as it is, so a page can name a font it could not read.
- `kannadi-wasm`: `readWord(bytes).parts`, where in the file each segment is from, such as `"body"`, `"header"` or `"footer"`, so a page can label headers and footers. In `kannadi-flow`, `Document::story_lines` gives the lines of each story with its name.

### Changed

- `kannadi-flow`: `Part::Text` is `Part::Text { font, text }`, with the font of the run it came from. Text in 2 fonts gives 2 parts. Breaking: code that matches `Part::Text(text)` needs `Part::Text { text, .. }`, and the variant is `#[non_exhaustive]`, so only this crate can build one.
- Each header and footer of a DOC or RTF file is a story of its own, named `header` or `footer`, in place of 1 story named `headers and footers`. `kannadi to-unicode` writes the headers, then the footers, with a blank line before each. RTF files now give a repeated one once, as DOC files did. Text typed over the line Word draws above notes in a DOC file is a story named `note separators`. Breaking for `kannadi-flow` code that looks for `headers and footers`, which is now only for a DOC file that doesn't say where each one starts.
- Font names in DOC and RTF files lose the spaces around them, and have 1 space between words.
- `Layout::ALL` has 6 entries, with `Layout::ShreeLipi7` last, so its type is `[Layout; 6]`. Code that names the type `[Layout; 5]` needs the new length. `best_layout` gives a text that reads equally well in 2 layouts to the first of them.
- `kannadi to-nudi` sets text from a NudiUni font in the older font of the same number, such as Nudi 05 e for NudiUni05e, unless `--font` names a font for all of it.
- `legacy::draws_kannada_digits` knows the `k` fonts of Nudi web, vedic and kvk, Nudi Akshara, Nudi B-Akshara, BAkshara1, Nudi 18 e and the NudiUni `k` fonts. Digits in these fonts become ೦ to ೯ in DOC, RTF and PDF files.

### Fixed

- The fonts named BRH Latin, Oriya, Odia, Gurumukhi, Punjabi, Assamese, Kalidasa and Braille are no longer known as Nudi fonts. In HTML, DOCX, DOC and RTF files their text came out as Kannada.
- Baraha Kan, Kan New, Kan Vedic, Kan Music, Baraha Vijay and Kai Baraha, which came before the BRH fonts and have other codes, are known as legacy fonts with no table. DOC and RTF files kept their codes with no report.
- PDF: where the ToUnicode map and the embedded TrueType font file give a glyph of a legacy font different codes, the font file's is used. Word 2010 writes maps for SHREE-KAN7-0850 that give 6 glyphs a code 2 too low, so ನ and ಪ came out as other letters.
- Shree-Lipi: codes 5D (ಶ್ರಿ), 83 and 84 (ೃ and ೖ after a subscript), 94 (ಱ), F8 (್ಪ್ರ), FD (ಜ್ಞ) and BF E5 (ಯ್) are read. 5D, 84 and 94 came out as punctuation with no report. The encoder no longer writes ] and „ as themselves, since the font draws ಶ್ರಿ and ೖ there; it reports them as unencodable.
- HTML and DOCX: ASCII digits in a font that draws them as Kannada digits, such as Nudi 01 k, become ೦ to ೯. They stayed ASCII.
- `kannadi to-nudi` sets digits that show as Kannada in the `k` font and Latin ones in the `e` font, with `--font` too. In Nudi 01 e, Kannada digits showed as Latin digits.
- Nudi vedic, Nudi kvk and Nudi web fonts, and the names Nudi-01, K-vanjre-10 and Sri04ethin inside older font files, are read as Nudi.
- The encoder leaves out a ZWNJ or ZWJ after a final virama with no consonant next, where it changes nothing, and does not report it. On 600 Unicode documents set in Tunga, converted to Nudi and back, reported problems fall from 48,603 to 2,706.
- The encoder writes virama + ZWJ before a consonant, as in ಯೂನಿಕೋಡ್‍ಗೆ from the help file of Nudi 6.5, as a visible virama, which is how fonts draw it (rule C7), and ರ + virama + ZWJ as ರ and the subscript (rule C6). It wrote a conjunct and reported the ZWJ.
- PDF: a phrase drawn again in pieces to look bold is read once. It was read 4 times, with the pieces mixed.
- PDF: a syllable that wraps onto the next line of its column goes back to the line it starts on. Its sign was reported as malformed on the next line.
- All layouts: ಆ with the subscript ಯ, the spelling of the English vowel in ಆ್ಯಸಿಡ್ and ಆ್ಯಂಗಲ್, reads without a malformed report, and the encoder writes it as ಆ and the subscript glyph, as typists draw it. It wrote a visible virama and a full ಯ, which read back with a ZWNJ. `aksharas` keeps ಆ್ಯ in 1 akshara; any other virama on a vowel letter is still a malformed segment of its own. On the 37,449 words of the Wikipedia test set, Nudi writes every Kannada character, and every word it has glyphs for reads back as the same text, a stray ೊ with no letter as its 2 canonical parts; `tests/wiki_roundtrip.rs` checks both. In 102 government notices, 2 such words lose their malformed report.
- Nudi: code 8A reads as the en dash U+2013, as in 2011–2012 and 14550–26700 in budget papers of 2011 and 2013. It was reported as an unknown glyph Š. The encoder writes the en dash as 8A, a glyph the fonts draw.
- Nudi B-Akshara: code 88 reads as ಊ, which the encoder can now write. It was reported as unknown, as in ಊರಿನ in the 2016 Assembly debates.
- All layouts: a visible virama typed before a full consonant reads with a ZWNJ after the virama, as in ಗೆಜೆಟ್‌ನ and ಪ್ರಾಜೆಕ್ಟ್‌ಗಳಿಗೆ, so Unicode fonts draw the virama the page shows. It read as a conjunct (ಗೆಜೆಟ್ನ), which fonts stack, and a ರ with a visible virama read as an arkavattu on the next letter. This is the spelling Unicode gives for an explicit virama (section 12.8) and the one Kannada Wikipedia uses 327,530 times. Before a consonant the layout has no subscript glyph for, the visible virama was the only way to type the conjunct, and it still reads as one, except after ರ alone, which could have been typed as the arkavattu.
- All layouts: ರ typed in full with a subscript under it, as in ಕಾರ‍್ಯ, reads as ರ + ZWJ + virama, the Unicode spelling of that form. It read as ರ + virama, which fonts draw as an arkavattu on the subscript letter.
- The encoder writes both spellings back: virama + ZWNJ before a consonant with a subscript glyph becomes a visible virama and the full consonant, and ರ + ZWJ + virama becomes ರ and the subscript. Both were reported as unencodable. On the 37,449 words of the Wikipedia test set, words that convert to Nudi and back exactly went from 98.2% to 99.7%, and every word that encodes cleanly reads back unchanged in all 5 layouts; `tests/wiki_roundtrip.rs` checks this.
- `aksharas` keeps ರ + ZWJ + virama + consonant in 1 akshara. It split it into 3 segments and the syllable check marked the middle one.
- `syllable_starts` no longer offers a split between a visible virama and the consonant after it, where the ZWNJ depends on both sides, including an arkavattu typed after that consonant.
- `kannadi to-nudi` keeps virama + ZWNJ in the same DOCX run as the consonant after it, so the run is written as a visible virama and not left with a stray U+200C.
- `kannadi to-unicode` reports a PDF that needs a password to open as a failed file. It wrote an empty text file.
- PDF: in Word documents printed through PScript5 and Ghostscript 9.06, the ಲ that each Nudi subset's ToUnicode map leaves out reads as ಲ. It read as the subset's bare code, a different one in each subset, so ಇಲಾಖೆ came out as ಇ*ಾಖೆ in one and with a control code in the others, and a short heading font fell back to its raw codes 01 to 0A, each reported as an unknown glyph. A 2018 Chikkaballapura notice goes from 149 unknown glyphs and 158 malformed syllables to 2 unknown glyphs. On 104 legacy-font PDFs from Karnataka district and state sites, unknown glyphs fall from 3,742 to 3,430 and malformed syllables from 5,815 to 5,366.
- PDF: a `Differences` list given by reference is read, and a glyph name with no known character leaves only its own code to the base encoding. Both made the whole font read on StandardEncoding.
- PDF: in a font named as legacy, raw text whose visible characters are all control codes counts as renumbered, so a font whose map cannot be completed is reported as renumbered and its control codes are not written out as glyphs.
- Nudi: code F3 reads as the nukta, after the syllable's first letter, as in ಐ.ಎಫ಼್.ಟಿ and ಫ಼ೈನಾನ್ಸಿಯಲ್. It was reported as an unknown glyph ó. The fonts draw 2 dots below the letter there, and the 2003 Unicode proposal for Kannada gives F3 as the nukta. A nukta on a vowel letter, as typed in ಔ಼ಷಧಿ, is kept and marked malformed. The encoder writes the nukta after its letter's glyphs in every layout, and reports as unencodable a nukta on any consonant other than the one the akshara is drawn on, or on a full ರ with a subscript. A nukta the layout has no glyph for is now kept after its letter instead of at the end of the akshara.
- Nudi: code F1 reads as ೄ, which the fonts draw as ೃ with a longer tail.
- All layouts: a mahaprana stroke with no ಪ ಬ ಡ ದ to turn is left out of the text and still reported as an unknown glyph. On the page it draws only a stray tick, so ಲೈsಸೆನ್ಸ್ now reads ಲೈಸೆನ್ಸ್. The stroke turns up 146 times in 43 of 104 legacy-font PDFs from Karnataka district and state sites. On the 102 of them that still download, 54 stray s inside Kannada words are gone, the 34 nuktas read as nuktas, and unknown glyphs fall from 2,939 to 2,905.

- Kan-Eng: code 9A reads as ಗಿ, a second code of the glyph at 7B. It read as ಗ, so words such as ಖಾಸಗಿ and ಮಾನಸಿಕವಾಗಿ lost their ಿ with no report. Kan-EngPraja draws the same glyph at both codes. The encoder still writes 7B.
- PDF: standard glyph names in the `Differences` list of a renumbered subset of a font named as legacy, such as `macron` and `mu1`, read as their Windows-1252 codes. Ghostscript 8.70 keeps them in Nudi subsets renumbered from code 1 and leaves those glyphs out of the ToUnicode map, so ಲ and ಷ came out as control codes and their words as malformed syllables. A district paper goes from 176 unknown glyphs and 336 malformed syllables to 29 and 73, and 2 others lose all 126 of theirs.
- PDF: in a font named as legacy, a ToUnicode map that gives U+03BC for the glyph `mu` or U+02C9 for `macron` reads as B5 and AF, the other code point of each name. Nudi fonts draw ಷ and ಲ there. Adobe PDF Library and Distiller maps give them both ways, so ವಿಷಯ and ಜಿಲ್ಲಾ came out with a μ or ˉ and a stranded head stroke. A 2022 textbook paper goes from 363 unknown glyphs to 41, another from 75 to 2, and 2 papers that use ˉ lose all 23 of theirs.
- PDF: the character and word spacing (`Tc`, `Tw`) move the pen, stretched by the horizontal scaling (`Tz`) as the glyph widths are. Acrobat Distiller justifies lines with `Tw` and draws each head stroke in a string of its own, so the stroke after a widened space looked like a new word, and ಕಾರ್ಯ read as ಕಾಂi Àುð. `q` and `Q` save and restore all 3, and `"` sets the spacing. 2 district notices that had 15 unknown glyphs and 19 malformed syllables between them now have 9 malformed syllables.
- PDF: lines are found across the direction text runs, from the full text matrix. Landscape pages printed through Acrobat Distiller have every line turned a quarter turn, and the reader took only the matrix's first number as its scale, which is 0 there, so a letter and its head stroke drawn in separate text objects came out on separate lines. A 2013 landscape table from Dharwad goes from 23 unknown glyphs and 28 malformed syllables to 1 and 2, and 3 other landscape tables with 24 unknown glyphs and 127 malformed syllables between them now convert clean.
- On 201 legacy-font PDFs from 49 Karnataka government sites, unknown glyphs fall from 1,712 to 1,133 and parts not converted from 1,694 to 1,515. Malformed syllables fall from 2,724 to 1,888 in 200 of them; in the other, a Nudi font the reader set aside as another layout is now read, which converts most of the document and reports 1,184 malformed syllables on 1 page that draws codes the font has no glyphs for.

## 0.2.0 - 2026-12-03

The crates.io 0.1.0 versions of `kannadi`, `kannadi-typing`, `kannadi-search` and `kannadi-cli`, published on 2026-12-01, were built from `aa965be`, a later commit than the 2026-11-18 release. They already had most of the changes below: the normalization profile and `kannadi normalize`, `.doc` and `.rtf` reading in `kannadi to-unicode`, `kannadi-typing` and `kannadi type`, `kannadi-search`, the shorter README and the breaking change to `normalize`. 0.2.0 adds the rest: `kannadi-flow`, `readWord` in WebAssembly, the converter fixes and the faster `best_layout`. The GitHub release, the install scripts and the Homebrew formula go from the 2026-11-18 0.1.0 to 0.2.0 with all of it.

### Added

- The Kannada text normalization profile, [NORMALIZATION.md](NORMALIZATION.md): 3 forms (canonical, legacy, search) and 14 rules, each with counts from Kannada Wikipedia and Wikisource, and HarfBuzz rendering checks for the joiner rules. 75 test vectors in `normalization/vectors.tsv` and `vectors.json`.
- `normalize::normalize_as`, `normalize_counted`, `is_normalized`, `Form`, `Rule` and `Counts`.
- `kannadi normalize`: normalize text files or standard input to a form, with `--stats` (changes per rule) and `--check` (exit 1 if not normalized).
- Tests that clean converter output is canonical, on every fixture line and on random glyph sequences.
- `kannadi to-unicode` reads Word 97 to 2003 `.doc` files and `.rtf` files, and folders pick them up. Their text goes to `NAME.doc.txt` and `NAME.rtf.txt`, with runs in legacy fonts converted in their layout and other runs kept, and report rows give the output line. The `.doc` reader follows [MS-DOC] (piece table, character and paragraph properties, stylesheet, font table) and reads the compound file with the `cfb` crate; the RTF reader handles the font table, `\f`, `\'hh`, `\u` with `\uc`, `\upr`, fields and destinations. Footnotes, headers and footers, comments, endnotes and text boxes follow the body. Golden tests use files LibreOffice saved from a DOCX of fixture lines, property tests check that legacy runs convert and Unicode runs survive in both formats, and `crates/kannadi-cli/fuzz` has `cargo fuzz` targets for both readers.
- `legacy::windows_1252_char`: the character of 1 Windows-1252 byte.
- `kannadi-typing`, a new crate: ranked Kannada words for loosely typed English letters, from a 4-gram model over (letters, Kannada unit) pairs trained on the Aksharantar pairs, a beam search through a lexicon of 232,003 Kannada Wikipedia words, completions, strict Baraha and ITRANS readings, the previous word, and the user's picks. 89.19% top-1 and 96.77% top-5 on the Dakshina Kannada test set; IndicXlit published 77.18% top-1. The first word is what the letters spell: the strict reading for 1 or 2 letters ("ka" gives ಕ), and the best-fitting reading when the letters likely start a longer word ("namas" gives ನಮಸ್, then ನಮಸ್ಕಾರ); the strict reading is always in the first 5. The model (`model/kn.typing`) is under CC BY-SA 4.0.
- `kannadi-typing-wasm`, WebAssembly bindings for the typing engine, with a smoke test that times every keystroke.
- `kannadi type`: the ranked Kannada words for words typed in English letters, with `--prev`, `-n` and `--scores`.
- `kannadi-py`, Python bindings built with PyO3 and maturin, and an npm package of the WebAssembly bindings (`crates/kannadi-wasm/npm`), with CI jobs that build and test both. Neither is published yet.
- `kannadi-search`, a new crate: search tokens for Kannada text. Legacy font lines are converted, words split at Unicode word boundaries without breaking an akshara, spelling variants fold to 1 key (the profile's search form, a nasal with virama for ಂ, digits, case), and noun endings are removed with kannada-morph's paradigms, guarded by Wikipedia word counts. A Tantivy `TextAnalyzer` behind the `tantivy` feature, and a Postgres `unaccent` rules file with an example setup. On 1,000 noun queries over held-out Kannada Wikipedia sentences: 98.5% recall and 98.6% precision, against 47.8% and 99.1% for charabia 0.10.0 and 46.8% and 100% for ICU; on Karnataka government PDF text in legacy fonts, 95.9% and 97.4%, where the others find nothing.
- `kannadi-flow`, a new crate: the `.doc` and RTF readers moved out of `kannadi-cli`, with `Document::lines`, which sorts each run into legacy glyph codes with its layout or text to keep. `kannadi-cli` reads both formats through it, with output unchanged on 3,002 files.
- `kannadi-wasm`: `readWord(bytes)` reads a `.doc` or RTF file into text segments, each with the layout to convert it in (none for text to keep) and whether its font draws Kannada digits.

### Fixed

- Akruti: the subscripts ರ and ತೖ typed after a space join the syllable before them, as ಯ and ಮ already did, and so do ಯ, ರ and ತೖ after a no-break space. ನಿಷ್ಕ್ರಿಯ used to read as ನಿಷ್ಕಿ ್ರಯ.
- A table row that keys 1 vowel sign on 2 sign glyphs, such as Akruti's ೆ with ೃ for ೈ and Shree-Lipi's ಾ with ೖ, now also joins those parts when other glyphs of the syllable were typed between them, such as a subscript, a space before the sign or the arkavattu (ಎಪ್ಪತ್ತೈದು, ಅರ್ಥೈಸು). A sign drawn as part of a letter glyph, as in Akruti's ಮೆ, does not join.
- Kan-Eng: ಯೆ built on either circle glyph (F9 or 8C) reads as ಯೆ, and the encoder writes ಯೆ as `F9 E1 E5 E1`, as the budget papers type it, where it used to write ಯ followed by ೆ.
- A repeated anusvara or visarga typed in 1 syllable, such as ಲಿಂಂ, is reported as a malformed syllable in both directions; it used to convert with no report, though it is not canonical text. So is a vowel sign followed by a virama glyph, such as ತೆ್, which reading reported as clean.
- On the documents behind the README results, malformed syllables go from 22 to 15 in Akruti and from 11 to 10 in Kan-Eng. The Nudi B-Akshara and Shree-Lipi write-ups now say what their remaining problems are.

### Changed

- The README is shorter: results, the parts of the workspace, supported fonts and install. The library guide moved to `docs/library.md`, the command-line guide to `docs/cli.md` and the editor page guide to `docs/editor.md`. The library guide's examples run as doctests.
- `legacy::best_layout` (`bestLayout` in WebAssembly) is about 25 times faster natively and 18 times faster in WebAssembly: 10 MB of Nudi text takes 0.3 s natively, down from 7.6 s, and 0.6 s in WebAssembly, down from 10 s. A layout stops being read once its score cannot win, the layout that ranks best on the first 4 KB is tried first, and the glyph lookup no longer hashes a new string per character. It picks the same layout as before, and conversion output is unchanged; `cargo run --release --example best_layout` times it.
- `kannadi-flow`, `kannadi-search` and `kannadi-typing` ship the MIT and Apache-2.0 license texts in their crates, as `kannadi` and `kannadi-cli` did.
- `kannadi-typing` and `kannadi-cli`, and the Homebrew formula, now declare `(MIT OR Apache-2.0) AND CC-BY-SA-4.0` and ship the CC BY-SA 4.0 text, because the typing model they carry is under CC BY-SA 4.0. Before, they named only MIT and Apache-2.0.
- Breaking: `normalize` now gives the profile's canonical form, so it changes text the 2026-11-18 release left alone. Besides NFC, look-alike vowel letters and repeated marks, it builds ಔ from ಒ + ೌ, moves a nukta to its consonant, and settles joiners: ZWJ after a virama becomes ZWNJ, ರ + virama + ZWJ becomes ರ + ZWJ + virama, a joiner between a consonant and its virama goes, and joiners that change nothing are removed.

## 0.1.0 - 2026-11-18

### Added

Library (`kannadi`):

- Akshara segmentation (`aksharas`, `split`, `count_aksharas`), including conjuncts, nukta, ZWJ and ZWNJ after a virama, and Old Kannada letters. `Akshara::is_well_formed` finds stray signs, signs on vowel letters and doubled vowel signs.
- Normalization (`normalize`): NFC, look-alike vowel letters, repeated marks. `fix_zero_as_anusvara` for converted and scanned text.
- Modernization (`modernize`): ೞ to ಳ, ಱ to ರ, ೝ to ನ್.
- Transliteration between Kannada and ISO 15919, IAST and Baraha phonetic, lossless in both directions for Kannada text.
- Kannada numerals: digit conversion, formatting and parsing.
- Nudi and Baraha ANSI to Unicode (`legacy::nudi_to_unicode`), with a glyph table derived from the font files and reports of unknown glyphs and malformed syllables.
- Unicode to Nudi and Baraha ANSI (`legacy::unicode_to_nudi`), writing each akshara in the order typists stored it, with reports of unencodable characters.
- Akruti to Unicode and back (`legacy::to_unicode` and `legacy::from_unicode` with `Layout::Akruti`), with a glyph table derived from the fonts embedded in Karnataka Acts and checked on 908,075 glyphs from 35 documents. `legacy::Layout`, `UnknownLayout` and `syllable_starts`.
- Shree-Lipi to Unicode and back (`Layout::ShreeLipi`), with a glyph table derived from the Shree-Kan-0850 font the Udayavani newspaper served with its web pages, checked on 233,346 glyphs from 173 pages. `legacy::font_layout` gives Shree-Kan-0850 this layout; other Shree-Kan fonts stay legacy fonts with no table.
- Nudi B-Akshara to Unicode and back (`Layout::NudiB`), with a glyph table derived from the fonts embedded in Karnataka Legislative Assembly member pages, whose PDFs dropped the font's name, and in budget papers that name it NudiB-Akshar. `legacy::font_layout` gives NudiB-Akshar this layout; earlier it was read as Nudi. `Layout::draws_latin` for layouts whose fonts keep Latin letters at the ASCII codes.
- Kan-Eng to Unicode and back (`Layout::KanEng`), with a glyph table derived from the Kan-EngPraja and Kan-EngDeepa fonts embedded in Karnataka budget papers of 2002 to 2014, checked on 21,455 glyphs from 45 papers. `legacy::font_layout` gives every font named Kan-Eng this layout. The encoder puts the mahaprana mark on a letter when the layout draws the plain consonant only as a letter.
- `legacy::best_layout` breaks ties by fewer Latin letters, then fewer viramas.
- The encoder writes a consonant whose subscript the layout cannot draw as a half form with a visible virama.
- `chars::Class::is_mark`.
- Sound-alike keys (`phonetic::key`, `keys`, `latin_key`) at 3 levels, for fuzzy search and for suggesting Kannada words from loosely typed Latin letters: "namaskara" and ನಮಸ್ಕಾರ share a medium key. `kannadi-wasm` exports `phoneticKey` and `latinKey`, so the editor page can use them.
- Typo suggestions (`typos::find`): ರೃ at the start of a syllable suggests ಋ, as in ನೈರೃತ್ಯ for ನೈಋತ್ಯ. Sanskrit spells r + ṛ this way, so these are suggestions only. `kannadi-wasm` exports `typos`, with UTF-16 offsets, for editors that mark them.
- Typo rule `ra-virama-vocalic-r`: ರ್ followed by ಋ suggests ಋ, as in ನೈರ್ಋತ್ಯ for ನೈಋತ್ಯ. Nudi text with an arkavattu typed after ಋ converts to ರ್ಋ. ರ್ before other vowel letters is left alone.

Command-line tool (`kannadi-cli`):

- `kannadi to-unicode` and `kannadi to-nudi` for files and folders, with a per-file report of problems and `--strict`.
- `to-unicode` reports likely typos in the converted text as suggestions. They do not make `--strict` fail.
- Release builds with dist: archives for macOS (Apple silicon and Intel), Linux (x86_64 and arm64, glibc and musl) and Windows, with SHA-256 checksums, shell and PowerShell install scripts, and a Homebrew formula that installs the man pages and completions. Both crates have the metadata crates.io needs; the command-line tool installs with `cargo install kannadi-cli`.
- `kannadi completions SHELL` prints a completion script for bash, zsh, fish, PowerShell or Elvish, and `kannadi manpages DIR` writes man pages. Copies are kept in `crates/kannadi-cli/assets`, and a test fails when they fall behind the command line.
- Help lists the exit statuses and gives examples, and each command's help covers only its own options and default font. `--layout` takes `baraha` as another name for `nudi`, in any case, and completion scripts offer the layout names.
- Plain text, including UTF-16 and Windows-1252 input.
- HTML: converts only text set in a legacy font, found from `style`, `<style>` rules and `<font face>`.
- DOCX: converts only runs in a legacy font, following run, character and paragraph styles.
- PDF: extracts text and converts text in legacy fonts, including fonts renumbered behind a ToUnicode map.
- PDF: Ghostscript's glyph names `c<n>` are read as code n; strings drawn several times a fraction of a point apart, to look bold, are read once; short text in a font with a hidden name is not taken as a layout that draws Latin.
- PDF: `T*`, `'` and `"` move down by the text leading, as `TL` and `TD` set it, so the parts of a line that Acrobat Distiller draws with a leading of 0 stay on 1 line.
- PDF: the CID copy Acrobat makes of a WinAnsi font, for glyphs at codes Windows-1252 leaves undefined and at AD and B5, is read back to those codes, so its glyphs join the words around them. Named legacy CID fonts have their ToUnicode map read.
- Akruti in every format: font names give each run's layout in HTML, DOCX and PDF; `to-unicode --layout akruti` for text files; `--legacy-font "NAME=akruti"`. In PDFs, glyph names `G<n>` in renumbered lists are read as code n, fonts with hidden names are judged in each layout, and a gap that would break a syllable adds no space.

Editor page and bindings:

- `kannadi-wasm`: WebAssembly bindings for conversion in both directions, transliteration, normalization, segmentation, syllable checks and fixes, with offsets in UTF-16 code units.
- The editor page reads Akruti: DOCX and HTML text by its font, pasted and plain text in the layout that converts best (`legacy::best_layout`, which breaks ties by fewer viramas), chosen once per paste, file or selection. `kannadi-wasm`: `toUnicode` with a layout name, and `bestLayout`.
- A static Kannada editor in `web/`: open TXT, DOCX and HTML, converting only text set in Nudi or Baraha fonts; inline marks for unknown glyphs and malformed syllables with checked fixes; Baraha and ISO 15919 typing; normalize and modernize; akshara and word counts; save as DOCX, TXT, HTML or Nudi text; autosave in the browser. Self-hosted Noto Sans Kannada and Noto Serif Kannada.
- Landing pages for Nudi to Unicode, Unicode to Nudi, Baraha to Unicode, Kannada typing and English to Kannada typing, built from 1 template with JSON-LD, Open Graph cards, `llms.txt`, and a sitemap when the site URL is set.

Data and tests:

- A benchmark corpus of 207 lines from 31 Karnataka government pages of 2002, with a data card.
- Golden fixtures from Karnataka government pages and Acts, property tests, and a differential test against vidyut-lipi.

Font tools:

- `tools/fontqa`: HarfBuzz shaping tests for Kannada fonts, results for 41 fonts (146 faces) with a data card, proof sheets, and fixes for broken `knd2` tables, broken `morx` tables and missing ೄ, ೢ and ೣ. `measure` and `gate` commands, and a mean stroke width gate.
- `tools/glyphdraft`: drafts U+0CDC, U+0CDD and U+0CF3 into a FontForge source, matched to the font's stems, weight, heights and spacing.
- fontqa `export`: the test strings as FontBakery shaping tests (forbidden glyphs, rare characters apart, collisions) and Shaperglot `kn_Knda` checks (conjuncts, arkavattu), with draft upstream texts. fontqa `dashboard`: a static coverage page built from the results.

Project:

- `CITATION.cff`, `AGENTS.md` and `CONTRIBUTING.md`.
- Licenses: code and glyph tables under MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`), docs under CC BY 4.0, copyright "The Open Kannada Authors". `REUSE.toml` gives the license of every file, `NOTICE.md` lists third-party material, and `TRADEMARKS.md` says how the names and logo may be used.
- Contributions are signed off under the Developer Certificate of Origin. CI checks the `Signed-off-by` line of each commit in a pull request, and runs `reuse lint`.

### Changed

- The Shree-Lipi fixture holds 140 lines written for kannadi and encoded with its own table, with 22 words retyped in the typing habits of the newspaper pages. It replaces 130 lines of Udayavani pages and uses every code and table entry they used.

### Fixed

- `to-unicode` reads Unicode PDFs whole (#42). Conjuncts and vowel signs were lost from PDFs Chrome makes: fonts that are not legacy are now read through their own ToUnicode map, which may give several characters per glyph, and `/ActualText` spans replace the glyphs drawn in them. Glyphs with no Unicode text come out as U+FFFD and are reported as not converted.
- Unicode Kannada in legacy text is no longer reported as unknown glyphs (#43). Kannada characters, the dandas, ZWNJ and ZWJ pass through `legacy::to_unicode` as they are, and `to-unicode` keeps the lines of a text file that are already Unicode, which `legacy::is_unicode` tells by comparing Kannada characters with the layout's glyph codes, converts the other lines, and still suggests likely typos in kept lines. `kannadi-wasm` exports it as `isUnicode(text, layout)`.
- fontqa outline flattening: a TrueType quadratic with several off-curve points is split at its implied on-curve points, and a closed contour with no on-curve point is read. Stroke measurements on TrueType fonts were slightly off before.
- fontqa manifest: Navilu is OFL-1.1 with Reserved Font Name Navilu, not GPL.
- glyphdraft: side bearings come from the median of the font's consonants, not from KA, whose bearings can be an outlier.
