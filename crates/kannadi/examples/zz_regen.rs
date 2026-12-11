use kannadi::legacy::*;
use std::io::BufRead;
// stdin: layout \t hex codes ; stdout: converted text
fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let (l, hex) = line.split_once('\t').unwrap();
        let layout: Layout = Layout::ALL
            .into_iter()
            .find(|x| x.to_string() == l)
            .unwrap();
        let bytes: Vec<u8> = hex
            .split_whitespace()
            .map(|h| u8::from_str_radix(h, 16).unwrap())
            .collect();
        let kd = l == "nudi" && false;
        let _ = kd;
        let t = to_unicode(&decode_windows_1252(&bytes), layout, &Options::default()).text;
        println!("{}", t.replace('\n', "\\n").replace('\t', "\\t"));
    }
}
