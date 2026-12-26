# Print an optspec for argparse to handle cmd's options that are independent of any subcommand.
function __fish_kannadi_global_optspecs
    string join \n h/help V/version
end

function __fish_kannadi_needs_command
    # Figure out if the current invocation already has a command.
    set -l cmd (commandline -opc)
    set -e cmd[1]
    argparse -s (__fish_kannadi_global_optspecs) -- $cmd 2>/dev/null
    or return
    if set -q argv[1]
        # Also print the command, so this can be used to figure out what it is.
        echo $argv[1]
        return 1
    end
    return 0
end

function __fish_kannadi_using_subcommand
    set -l cmd (__fish_kannadi_needs_command)
    test -z "$cmd"
    and return 1
    contains -- $cmd[1] $argv
end

complete -c kannadi -n "__fish_kannadi_needs_command" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c kannadi -n "__fish_kannadi_needs_command" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "to-unicode" -d 'Convert documents in legacy Kannada fonts to Unicode'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "to-nudi" -d 'Convert Unicode Kannada documents to Nudi glyph codes'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "normalize" -d 'Normalize Unicode Kannada text, following the Kannada text normalization profile'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "type" -d 'Show the Kannada words for words typed in English letters, best first'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "completions" -d 'Print a shell completion script to standard output'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "manpages" -d 'Write the man pages to a folder'
complete -c kannadi -n "__fish_kannadi_needs_command" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -s o -l out -d 'Folder to write the converted files and reports to' -r -F
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l layout -d 'Layout of text files, and of fonts added with --legacy-font that name none. nudi covers the Nudi and Baraha ANSI fonts' -r -f -a "nudi\t''
akruti\t''
shree-lipi\t''
nudi-b\t''
kan-eng\t''
shree-lipi-7\t''"
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l font -d 'Font to set converted text in, in HTML and DOCX files' -r
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l legacy-font -d 'Treat this font as a legacy font too, in the layout after `=` ("My Font=akruti") or else the --layout one. Repeat for more fonts' -r
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l strict -d 'Exit with status 1 if any file has unknown glyphs, malformed syllables or unencodable characters; likely typos do not count'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l kannada-digits -d 'Write digits as Kannada digits, for text set in the k variants of the Nudi fonts'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l keep-zeros -d 'Keep a zero typed between letters as a digit; by default it becomes ಂ'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -l nudi-uni -d 'Set text from Nudi 01 to Nudi 20 in the Unicode Nudi font of the same number, such as NudiUni05e for Nudi 05 e, in HTML and DOCX files. Other text takes --font'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-unicode" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-nudi" -s o -l out -d 'Folder to write the converted files and reports to' -r -F
complete -c kannadi -n "__fish_kannadi_using_subcommand to-nudi" -l font -d 'Font to set converted text in, in HTML and DOCX files. By default, text in a Unicode Nudi font takes the older font of the same number, such as Nudi 05 e for NudiUni05e, and other text takes Nudi 01 e' -r
complete -c kannadi -n "__fish_kannadi_using_subcommand to-nudi" -l legacy-font -d 'Treat this font as a legacy font too, so text already set in it is left as it is. Repeat for more fonts' -r
complete -c kannadi -n "__fish_kannadi_using_subcommand to-nudi" -l strict -d 'Exit with status 1 if any file has unknown glyphs, malformed syllables or unencodable characters; likely typos do not count'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-nudi" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c kannadi -n "__fish_kannadi_using_subcommand to-nudi" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_using_subcommand normalize" -l form -d 'How far to go' -r -f -a "canonical\t''
legacy\t''
search\t''"
complete -c kannadi -n "__fish_kannadi_using_subcommand normalize" -l stats -d 'Print how many times each rule changed the text to standard error, as TSV'
complete -c kannadi -n "__fish_kannadi_using_subcommand normalize" -l check -d 'Write nothing; exit with status 1 if any input is not already in the form'
complete -c kannadi -n "__fish_kannadi_using_subcommand normalize" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c kannadi -n "__fish_kannadi_using_subcommand normalize" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_using_subcommand type" -s n -d 'How many words to show for each' -r
complete -c kannadi -n "__fish_kannadi_using_subcommand type" -l prev -d 'The Kannada word before, which can change the order' -r
complete -c kannadi -n "__fish_kannadi_using_subcommand type" -l scores -d 'Show 1 word per line, with its score and kind: word, spelling (not in the word list) or completion'
complete -c kannadi -n "__fish_kannadi_using_subcommand type" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c kannadi -n "__fish_kannadi_using_subcommand type" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_using_subcommand completions" -s h -l help -d 'Print help'
complete -c kannadi -n "__fish_kannadi_using_subcommand completions" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_using_subcommand manpages" -s h -l help -d 'Print help'
complete -c kannadi -n "__fish_kannadi_using_subcommand manpages" -s V -l version -d 'Print version'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "to-unicode" -d 'Convert documents in legacy Kannada fonts to Unicode'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "to-nudi" -d 'Convert Unicode Kannada documents to Nudi glyph codes'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "normalize" -d 'Normalize Unicode Kannada text, following the Kannada text normalization profile'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "type" -d 'Show the Kannada words for words typed in English letters, best first'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "completions" -d 'Print a shell completion script to standard output'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "manpages" -d 'Write the man pages to a folder'
complete -c kannadi -n "__fish_kannadi_using_subcommand help; and not __fish_seen_subcommand_from to-unicode to-nudi normalize type completions manpages help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
