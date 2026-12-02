# kannadi-flow

Reads Word 97 to 2003 `.doc` files and RTF files for their text and the font of each run, and sorts the runs into legacy Kannada font text and other text. The `kannadi` command and the [online editor](https://openkannada.org/editor/) use it to convert old Nudi, Baraha, Akruti, Shree-Lipi, Nudi B-Akshara and Kan-Eng documents to Unicode.

```rust
use kannadi::legacy::{font_layout, to_unicode, Options};
use kannadi_flow::Part;

let bytes = std::fs::read("letter.doc")?;
for line in kannadi_flow::read(&bytes)?.lines(font_layout) {
    for part in line {
        match part {
            Part::Legacy { codes, layout, kannada_digits } => {
                let options = Options { kannada_digits, ..Options::default() };
                print!("{}", to_unicode(&codes, layout, &options).text);
            }
            Part::Text(text) => print!("{text}"),
            Part::NoTable { text, .. } => print!("{text}"),
        }
    }
    println!();
}
# Ok::<(), anyhow::Error>(())
```

The `.doc` reader follows [MS-DOC]: the piece table, character and paragraph property pages, the stylesheet and the font table, with the body, footnotes, headers and footers, comments, endnotes and text boxes as separate stories. The RTF reader handles the font table, `\'hh` bytes, `\uN` characters with their fallback, fields and destinations. Neither reads Word 6 or 95 files or password-protected files; both refuse them with an error. Neither needs the file system, so both run in WebAssembly.

Licensed under MIT or Apache-2.0, at your option.

[MS-DOC]: https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/
