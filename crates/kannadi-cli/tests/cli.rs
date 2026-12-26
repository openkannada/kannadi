use std::path::Path;
use std::process::{Command, Output};

fn kannadi(args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kannadi"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run kannadi")
}

#[test]
fn converts_a_folder_and_reports_problems() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(
        docs.join("clean.txt"),
        [0x50, 0xC0, 0xA3, 0xC0, 0xDF, 0x71, 0xC0],
    )
    .unwrap();
    std::fs::write(docs.join("broken.txt"), [0x50, 0xC0, 0xF5]).unwrap();

    let run = kannadi(&["to-unicode", "docs", "--out", "out"], tmp.path());
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let out = tmp.path().join("out/docs");
    assert_eq!(
        std::fs::read_to_string(out.join("clean.txt")).unwrap(),
        "ಕನ್ನಡ"
    );
    assert!(!out.join("clean.txt.report.tsv").exists());
    let report = std::fs::read_to_string(out.join("broken.txt.report.tsv")).unwrap();
    assert!(
        report.contains("line 1\tunknown glyph\tglyph F5"),
        "{report}"
    );
    assert!(String::from_utf8_lossy(&run.stderr).contains("1 with issues"));

    let strict = kannadi(
        &["to-unicode", "docs", "--out", "out", "--strict"],
        tmp.path(),
    );
    assert_eq!(strict.status.code(), Some(1));
}

#[test]
fn likely_typos_are_reported_without_failing_strict() {
    let tmp = tempfile::tempdir().unwrap();
    // ನೈರೃತ್ಯ in Nudi: well formed, with ರೃ where Kannada writes ಋ.
    std::fs::write(tmp.path().join("t.txt"), "£ÉÊgÀÈvÀå").unwrap();
    let run = kannadi(
        &["to-unicode", "t.txt", "--out", "out", "--strict"],
        tmp.path(),
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let report = std::fs::read_to_string(tmp.path().join("out/t.txt.report.tsv")).unwrap();
    assert!(
        report.contains("line 1\tlikely typo\tಋ for ರೃ (ra-vocalic-r)\tನೈರೃತ್ಯ"),
        "{report}"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("t.txt: 1 likely typo"), "{stderr}");
    assert!(stderr.contains("0 with issues"), "{stderr}");
}

#[test]
fn strict_passes_on_clean_input_both_ways() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("u.txt"), "ಕನ್ನಡ ನಾಡು").unwrap();
    let run = kannadi(
        &["to-nudi", "u.txt", "--out", "nudi", "--strict"],
        tmp.path(),
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let back = kannadi(
        &["to-unicode", "nudi/u.txt", "--out", "back", "--strict"],
        tmp.path(),
    );
    assert_eq!(back.status.code(), Some(0), "{back:?}");
    let text = std::fs::read_to_string(tmp.path().join("back/u.txt")).unwrap();
    assert_eq!(text, "ಕನ್ನಡ ನಾಡು");
}

#[test]
fn errors_exit_with_2() {
    let tmp = tempfile::tempdir().unwrap();
    let run = kannadi(&["to-unicode", "missing.txt", "--out", "out"], tmp.path());
    assert_eq!(run.status.code(), Some(2));
    std::fs::write(tmp.path().join("bad.txt"), [0xC0]).unwrap();
    let run = kannadi(&["to-nudi", "bad.txt", "--out", "out"], tmp.path());
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("not UTF-8"));
}

#[test]
fn a_clean_rerun_removes_the_old_report() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, [0x50, 0xC0, 0xF5]).unwrap();
    kannadi(&["to-unicode", "a.txt", "--out", "out"], tmp.path());
    let report = tmp.path().join("out/a.txt.report.tsv");
    assert!(report.exists());
    std::fs::write(&file, [0x50, 0xC0]).unwrap();
    kannadi(&["to-unicode", "a.txt", "--out", "out"], tmp.path());
    assert!(!report.exists());
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_fails_the_run_but_not_the_others() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(docs.join("a.txt"), [0x50, 0xC0]).unwrap();
    std::fs::write(docs.join("b.txt"), [0x50, 0xC0]).unwrap();
    std::fs::set_permissions(docs.join("b.txt"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let run = kannadi(
        &["to-unicode", "docs", "--out", "out", "--strict"],
        tmp.path(),
    );
    std::fs::set_permissions(docs.join("b.txt"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("converted 1 file, 0 with issues, 1 failed"),
        "{stderr}"
    );
    assert!(tmp.path().join("out/docs/a.txt").exists());
}

#[test]
fn unicode_text_files_pass_strict_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let text = "ನಮಸ್ಕಾರ, ಕನ್ನಡ ನಾಡು ನುಡಿ.\nOffice hours 10 to 5\n";
    std::fs::write(tmp.path().join("u.txt"), text).unwrap();
    let run = kannadi(
        &["to-unicode", "u.txt", "--out", "out", "--strict"],
        tmp.path(),
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("out/u.txt")).unwrap(),
        text
    );
    assert!(!tmp.path().join("out/u.txt.report.tsv").exists());
}

#[test]
fn a_long_line_full_of_problems_gives_short_rows() {
    let tmp = tempfile::tempdir().unwrap();
    // Nudi ಕ followed by F5, which no Nudi glyph uses.
    std::fs::write(tmp.path().join("u.txt"), "P\u{C0}\u{F5} ".repeat(5_000)).unwrap();
    let run = kannadi(&["to-unicode", "u.txt", "--out", "out"], tmp.path());
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let report = std::fs::read_to_string(tmp.path().join("out/u.txt.report.tsv")).unwrap();
    assert!(report.lines().count() > 5_000);
    assert!(
        report.lines().all(|l| l.chars().count() < 120),
        "a row is too long"
    );
}

#[test]
fn html_round_trips_through_nudi() {
    let tmp = tempfile::tempdir().unwrap();
    let page = "<html><head><title>t</title></head><body><p>ಕನ್ನಡ ನಾಡು, 2026</p></body></html>";
    std::fs::write(tmp.path().join("p.html"), page).unwrap();
    let run = kannadi(
        &["to-nudi", "p.html", "--out", "nudi", "--strict"],
        tmp.path(),
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let nudi = std::fs::read_to_string(tmp.path().join("nudi/p.html")).unwrap();
    assert!(nudi.contains("font-family:'Nudi 01 e'"), "{nudi}");
    let back = kannadi(
        &[
            "to-unicode",
            "nudi/p.html",
            "--out",
            "back",
            "--font",
            "Tunga",
            "--strict",
        ],
        tmp.path(),
    );
    assert_eq!(back.status.code(), Some(0), "{back:?}");
    let html = std::fs::read_to_string(tmp.path().join("back/p.html")).unwrap();
    assert!(
        html.contains("<span style=\"font-family:'Tunga'\">ಕನ್ನಡ ನಾಡು</span>, 2026"),
        "{html}"
    );
}

#[test]
fn nudi_6_pages_go_to_nudi_4_and_back_in_the_same_design() {
    let tmp = tempfile::tempdir().unwrap();
    let page =
        "<p style=\"font-family:NudiUni05e\">ಕನ್ನಡ</p><p style=\"font-family:Tunga\">ನಾಡು</p>";
    std::fs::write(tmp.path().join("p.html"), page).unwrap();
    let read = |path: &str| std::fs::read_to_string(tmp.path().join(path)).unwrap();
    let ok = |args: &[&str]| {
        let run = kannadi(args, tmp.path());
        assert_eq!(run.status.code(), Some(0), "{run:?}");
    };

    ok(&["to-nudi", "p.html", "--out", "nudi", "--strict"]);
    let nudi = read("nudi/p.html");
    assert!(
        nudi.contains("font-family:'Nudi 05 e'\">PÀ£ÀßqÀ<"),
        "{nudi}"
    );
    assert!(nudi.contains("font-family:'Nudi 01 e'\">£ÁqÀÄ<"), "{nudi}");

    ok(&["to-nudi", "p.html", "--out", "one", "--font", "Nudi 03 e"]);
    assert_eq!(read("one/p.html").matches("'Nudi 03 e'").count(), 2);

    ok(&["to-unicode", "nudi/p.html", "--out", "back", "--nudi-uni"]);
    let back = read("back/p.html");
    assert!(back.contains("font-family:'NudiUni05e'\">ಕನ್ನಡ<"), "{back}");
    ok(&["to-unicode", "nudi/p.html", "--out", "plain"]);
    let plain = read("plain/p.html");
    assert!(
        plain.contains("font-family:'Noto Sans Kannada'\">ಕನ್ನಡ<"),
        "{plain}"
    );
}

#[test]
fn unicode_pdfs_from_chrome_read_whole() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let expected = "ನಮಸ್ಕಾರ, ಕನ್ನಡ ನಾಡು ನುಡಿ.\n\
        ಶ್ರೀ ಕೃಷ್ಣ ಅರ್ಜುನ ಸ್ತ್ರೀ ಕ್ಷೇತ್ರ ಜ್ಞಾನ ಋಷಿ ೧೨೩\n\
        English line 2026 & more\n\
        ಕಾರ್ಯಕ್ರಮಗಳನ್ನು ಹಮ್ಮಿಕೊಳ್ಳಲಾಗುತ್ತಿದೆ.\n";
    let tmp = tempfile::tempdir().unwrap();
    for name in ["unicode-sans.pdf", "unicode-serif.pdf"] {
        let run = kannadi(
            &[
                "to-unicode",
                &format!("{fixtures}/{name}"),
                "--out",
                "out",
                "--strict",
            ],
            tmp.path(),
        );
        assert_eq!(run.status.code(), Some(0), "{name}: {run:?}");
        let text = std::fs::read_to_string(tmp.path().join(format!("out/{name}.txt"))).unwrap();
        assert_eq!(text, expected, "{name}");
        assert!(!tmp
            .path()
            .join(format!("out/{name}.txt.report.tsv"))
            .exists());
    }
}

#[test]
fn a_libreoffice_pdf_of_the_legacy_fixture_converts_cleanly() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let tmp = tempfile::tempdir().unwrap();
    let run = kannadi(
        &[
            "to-unicode",
            &format!("{fixtures}/legacy.pdf"),
            "--out",
            "out",
            "--strict",
        ],
        tmp.path(),
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let text = std::fs::read_to_string(tmp.path().join("out/legacy.pdf.txt")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 14, "{text}");
    assert_eq!(
        lines[3],
        "Rural Development Department, 2002: ಸುಧಾರಣೆಯನ್ನು ಅವಲಂಬಿಸಿದ್ದು, ಮಾನವ"
    );
    assert_eq!(lines[8], "ಶಿಕ್ಷಣ, ಆರೋಗ್ಯ, ವೈದ್ಯಕೀಯ ಶಿಕ್ಷಣ, ನೀರು ಸರಬರಾಜು, ಮತ್ತು");
}

#[test]
fn type_shows_kannada_words_for_english_letters() {
    let tmp = tempfile::tempdir().unwrap();
    let run = kannadi(&["type", "-n", "2", "kannada", "kannda"], tmp.path());
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let out = String::from_utf8(run.stdout).unwrap();
    let lines: Vec<Vec<&str>> = out.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0][..2], ["kannada", "ಕನ್ನಡ"]);
    assert_eq!(lines[1][..2], ["kannda", "ಕನ್ನಡ"]);
    assert_eq!(lines[0].len(), 3);
    let run = kannadi(&["type"], tmp.path());
    assert_eq!(run.status.code(), Some(2));
}

#[test]
fn word_and_rtf_files_saved_by_libreoffice_read_as_the_fixture_lines() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let expected = std::fs::read_to_string(format!("{fixtures}/legacy.expected.txt")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    for name in ["legacy.doc", "legacy.rtf"] {
        let run = kannadi(
            &[
                "to-unicode",
                &format!("{fixtures}/{name}"),
                "--out",
                "out",
                "--strict",
            ],
            tmp.path(),
        );
        assert_eq!(run.status.code(), Some(0), "{name}: {run:?}");
        let text = std::fs::read_to_string(tmp.path().join(format!("out/{name}.txt"))).unwrap();
        assert_eq!(text, expected, "{name}");
    }
}

#[test]
fn folders_pick_up_doc_and_rtf_files_and_to_nudi_refuses_them() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::copy(format!("{fixtures}/legacy.doc"), docs.join("a.DOC")).unwrap();
    std::fs::copy(format!("{fixtures}/legacy.rtf"), docs.join("b.rtf")).unwrap();
    std::fs::write(docs.join("c.doc"), "not a Word file").unwrap();
    let run = kannadi(&["to-unicode", "docs", "--out", "out"], tmp.path());
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(tmp.path().join("out/docs/a.DOC.txt").exists());
    assert!(tmp.path().join("out/docs/b.rtf.txt").exists());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("c.doc: not a Word document"), "{stderr}");
    assert!(
        stderr.contains("converted 2 files, 0 with issues, 1 failed"),
        "{stderr}"
    );

    let back = kannadi(&["to-nudi", "docs/b.rtf", "--out", "nudi"], tmp.path());
    assert_eq!(back.status.code(), Some(2), "{back:?}");
    assert!(String::from_utf8_lossy(&back.stderr)
        .contains("RTF files can only be converted to Unicode"));
}

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
const REGENERATE: &str = "run the tests with KANNADI_BLESS=1 to rewrite crates/kannadi-cli/assets";

/// Compares a generated asset with the committed copy, or rewrites the copy
/// when KANNADI_BLESS is set.
fn check_asset(path: &str, fresh: &[u8]) {
    let committed = format!("{ASSETS}/{path}");
    if std::env::var_os("KANNADI_BLESS").is_some() {
        std::fs::write(&committed, fresh).unwrap();
        return;
    }
    let old = std::fs::read(&committed).unwrap_or_default();
    assert!(old == fresh, "{path} is out of date; {REGENERATE}");
}

#[test]
fn committed_man_pages_match_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let run = kannadi(&["manpages", "man"], tmp.path());
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let mut made: Vec<String> = std::fs::read_dir(tmp.path().join("man"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    made.sort();
    assert_eq!(
        made,
        [
            "kannadi-completions.1",
            "kannadi-manpages.1",
            "kannadi-normalize.1",
            "kannadi-to-nudi.1",
            "kannadi-to-unicode.1",
            "kannadi-type.1",
            "kannadi.1"
        ]
    );
    for name in made {
        let fresh = std::fs::read(tmp.path().join("man").join(&name)).unwrap();
        check_asset(&format!("man/{name}"), &fresh);
    }
}

#[test]
fn committed_completions_match_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    for (shell, file) in [
        ("bash", "kannadi.bash"),
        ("zsh", "_kannadi"),
        ("fish", "kannadi.fish"),
        ("powershell", "_kannadi.ps1"),
        ("elvish", "kannadi.elv"),
    ] {
        let run = kannadi(&["completions", shell], tmp.path());
        assert_eq!(run.status.code(), Some(0), "{run:?}");
        check_asset(&format!("completions/{file}"), &run.stdout);
        let script = String::from_utf8_lossy(&run.stdout);
        assert!(script.contains("to-unicode"), "{file}");
        if ["bash", "zsh", "fish"].contains(&shell) {
            assert!(script.contains("shree-lipi"), "{file} completes layouts");
        }
    }
}

#[test]
fn help_names_the_exit_statuses_and_version_prints_the_package_version() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["--help"][..],
        &["to-unicode", "-h"],
        &["to-nudi", "--help"],
        &["to-nudi", "-h"],
        &["to-unicode", "--help"],
    ] {
        let run = kannadi(args, tmp.path());
        assert_eq!(run.status.code(), Some(0));
        let help = String::from_utf8_lossy(&run.stdout);
        assert!(
            help.contains("Exit status:\n  0  Success."),
            "{args:?}: {help}"
        );
    }
    let long = String::from_utf8_lossy(&kannadi(&["to-unicode", "--help"], tmp.path()).stdout)
        .into_owned();
    assert!(long.contains("Examples:\n  kannadi to-unicode"), "{long}");
    assert!(long.contains("[default: \"Noto Sans Kannada\"]"), "{long}");
    let nudi =
        String::from_utf8_lossy(&kannadi(&["to-nudi", "--help"], tmp.path()).stdout).into_owned();
    assert!(nudi.contains("other text takes Nudi 01 e"), "{nudi}");
    assert!(!nudi.contains("--layout"), "{nudi}");
    for (args, name) in [
        (&["--version"][..], "kannadi"),
        (&["-V"], "kannadi"),
        (&["to-unicode", "--version"], "kannadi-to-unicode"),
    ] {
        let run = kannadi(args, tmp.path());
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            format!("{name} {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn manpages_into_a_file_path_is_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("taken"), "x").unwrap();
    let run = kannadi(&["manpages", "taken"], tmp.path());
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stderr).starts_with("error: creating taken"));
}

#[test]
fn no_command_shows_help_and_exits_with_2() {
    let tmp = tempfile::tempdir().unwrap();
    let run = kannadi(&[], tmp.path());
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("Usage: kannadi <COMMAND>"));
}

#[test]
fn normalize_writes_text_counts_rules_and_checks() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("in.txt"), "ಆಫ್\u{200C} ಬೆ೦ಗಳೂರು\n").unwrap();
    let run = kannadi(
        &["normalize", "--form", "legacy", "--stats", "in.txt"],
        tmp.path(),
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert_eq!(String::from_utf8(run.stdout).unwrap(), "ಆಫ್ ಬೆಂಗಳೂರು\n");
    let stats = String::from_utf8(run.stderr).unwrap();
    assert!(stats.contains("C8\tstray-joiner\t1\n"), "{stats}");
    assert!(stats.contains("L1\tzero-as-anusvara\t1\n"), "{stats}");

    let check = kannadi(&["normalize", "--check", "in.txt"], tmp.path());
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    assert!(check.stdout.is_empty());
    std::fs::write(tmp.path().join("ok.txt"), "ಕನ್ನಡ\n").unwrap();
    let clean = kannadi(&["normalize", "--check", "ok.txt"], tmp.path());
    assert_eq!(clean.status.code(), Some(0), "{clean:?}");

    let missing = kannadi(&["normalize", "nope.txt"], tmp.path());
    assert_eq!(missing.status.code(), Some(2), "{missing:?}");
}
