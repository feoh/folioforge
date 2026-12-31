//! Completion scripts for shells, made from the table of options.

use crate::options::{OPTIONS, OptionSpec, PDF_ENGINES, Value};
use folio_formats::registry::{Direction, FormatRegistry};
use folio_formats::{data_files, extensions, highlight, template};

/// The shells for which there is a script.
pub(crate) const SHELLS: [&str; 3] = ["bash", "zsh", "fish"];

/// The script for a shell, or `None` if there is none.
pub(crate) fn script(shell: &str) -> Option<String> {
    match shell {
        "bash" => Some(bash()),
        "zsh" => Some(zsh()),
        "fish" => Some(fish()),
        _ => None,
    }
}

/// Which names of the file system fit a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Paths {
    None,
    Files,
    Directories,
}

/// What can stand for the value of an option.
struct Candidates {
    words: Vec<String>,
    paths: Paths,
}

impl Candidates {
    fn of(option: &OptionSpec, registry: &FormatRegistry) -> Self {
        let mut words = Vec::new();
        let mut paths = Paths::None;
        let names = match option.value {
            Value::None => "",
            Value::Switch => "true|false",
            Value::Required(names) | Value::Optional(names) => names,
        };
        let formats = |direction| registry.names(direction).into_iter().map(str::to_owned);
        let owned = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        // Names in small letters are values, and those in capitals say what a value is.
        for name in names.split('|') {
            match (name, option.long[0]) {
                ("FORMAT", "from") => words.extend(formats(Direction::Input)),
                ("FORMAT", "to") => words.extend(formats(Direction::Output)),
                ("FORMAT", "print-default-template") => words.extend(
                    formats(Direction::Output)
                        .filter(|name| template::default_template(name, true).is_ok()),
                ),
                ("FORMAT", "list-extensions") => {
                    words.extend(formats(Direction::Input).chain(formats(Direction::Output)));
                    words.retain(|name| extensions::listing(name).is_some());
                    words.sort();
                    words.dedup();
                }
                ("FILE", "print-default-data-file") => words.extend(data_files::names()),
                ("PROGRAM", "pdf-engine") => {
                    words.extend(owned(PDF_ENGINES));
                    paths = Paths::Files;
                }
                ("METHOD", _) => words.extend(owned(&[
                    "plain", "mathml", "webtex", "mathjax", "katex", "gladtex",
                ])),
                ("SHELL", _) => words.extend(owned(&SHELLS)),
                ("STYLE", _) => words.extend(owned(highlight::BUILT_IN_STYLES)),
                ("FILE" | "PATH" | "PROGRAM" | "SCRIPTPATH", _) | ("URL", "css") => {
                    paths = Paths::Files;
                }
                ("DIRECTORY" | "SEARCHPATH", _) => paths = Paths::Directories,
                (name, _) if !name.is_empty() && !name.contains(|c: char| c.is_uppercase()) => {
                    words.push(name.to_owned());
                }
                _ => {}
            }
        }
        Self { words, paths }
    }

    fn is_empty(&self) -> bool {
        self.words.is_empty() && self.paths == Paths::None
    }
}

/// Every option with what can stand for its value.
fn options() -> impl Iterator<Item = (&'static OptionSpec, Candidates)> {
    let registry = FormatRegistry::builtins();
    OPTIONS
        .iter()
        .map(move |option| (option, Candidates::of(option, &registry)))
}

/// The word as it is in all three shells, in quotation marks if it needs them.
fn quoted(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) {
        word.to_owned()
    } else {
        debug_assert!(!word.contains(['\'', '\\']));
        format!("'{word}'")
    }
}

fn joined(words: &[String]) -> String {
    let words: Vec<_> = words.iter().map(|word| quoted(word)).collect();
    words.join(" ")
}

const BASH: &str = r#"# Completion of the options of folioforge in bash. To use it, add this line to
# ~/.bashrc:
#     eval "$(folioforge --completion=bash)"

_folioforge()
{
    local current="${COMP_WORDS[COMP_CWORD]}" option="${COMP_WORDS[COMP_CWORD-1]}"
    local start="" paths="" word i
    local -a words
    words=()
    COMPREPLY=()

    # After "--" there are only files.
    for ((i = 1; i < COMP_CWORD; i++)); do
        if [[ "${COMP_WORDS[i]}" == "--" ]]; then
            option="--"
        fi
    done

    # Bash makes an equals sign a word of its own, unless it is told otherwise.
    if [[ "$option" == "--" ]]; then
        :
    elif [[ "$current" == "=" ]]; then
        option="$option="
        current=""
    elif [[ "$option" == "=" ]]; then
        option="${COMP_WORDS[COMP_CWORD-2]}="
    elif [[ "$current" == --*=* ]]; then
        option="${current%%=*}="
        start="$option"
        current="${current#*=}"
    fi

    case "$option" in
@VALUES@
        *)
            if [[ "$option" != "--" && "$current" == -* ]]; then
                words=(@OPTIONS@)
            else
                paths=files
            fi
            ;;
    esac

    for word in ${words[@]+"${words[@]}"}; do
        if [[ "$word" == "$current"* ]]; then
            COMPREPLY+=("$start$word")
        fi
    done
    if [[ -z "$paths" ]]; then
        return
    fi
    if [[ ${#COMPREPLY[@]} -eq 0 && -z "$start" ]]; then
        # Bash itself knows best how to complete the name of a file.
        if [[ "$paths" == directories ]]; then
            compopt -o dirnames 2>/dev/null && return
        else
            compopt -o default 2>/dev/null && return
        fi
    fi
    compopt -o filenames 2>/dev/null
    if [[ "$paths" == directories ]]; then
        paths=-d
    else
        paths=-f
    fi
    while IFS= read -r word; do
        COMPREPLY+=("$start$word")
    done < <(compgen "$paths" -- "$current")
}

# Bash before 4.0, as on macOS, has no compopt. Without "filenames" it would put
# the names of files on the command line unquoted, and run what they contain.
if type compopt >/dev/null 2>&1; then
    complete -F _folioforge folioforge
else
    complete -o filenames -F _folioforge folioforge
fi
"#;

fn bash() -> String {
    let mut names = Vec::new();
    let mut values = String::new();
    for (option, candidates) in options() {
        names.extend(option.short.chars().map(|short| format!("-{short}")));
        names.extend(option.long.iter().map(|long| format!("--{long}")));
        let mut patterns = Vec::new();
        // Any other value has to be in the word of the option.
        if matches!(option.value, Value::Required(_)) {
            patterns.extend(option.short.chars().map(|short| format!("-{short}")));
            patterns.extend(option.long.iter().map(|long| format!("--{long}")));
        }
        if option.value != Value::None {
            patterns.extend(option.long.iter().map(|long| format!("--{long}=")));
        }
        if patterns.is_empty() {
            continue;
        }
        values.push_str(&format!("        {})\n", patterns.join("|")));
        if !candidates.words.is_empty() {
            let words = joined(&candidates.words);
            values.push_str(&format!("            words=({words})\n"));
        }
        match candidates.paths {
            Paths::None => {}
            Paths::Files => values.push_str("            paths=files\n"),
            Paths::Directories => values.push_str("            paths=directories\n"),
        }
        values.push_str("            ;;\n");
    }
    BASH.replace("@VALUES@\n", &values)
        .replace("@OPTIONS@", &names.join(" "))
}

const ZSH: &str = r#"#compdef folioforge
# Completion of the options of folioforge in zsh. To use it, write it to a file
# named _folioforge in a directory of $fpath, or add this line to ~/.zshrc after
# compinit:
#     eval "$(folioforge --completion=zsh)"

# Offer words, and the names of files or directories.
_folioforge_value() {
    local paths="$1" result=1
    shift
    if (( $# )); then
        compadd -- "$@" && result=0
    fi
    case "$paths" in
        files) _files && result=0 ;;
        directories) _files -/ && result=0 ;;
    esac
    return result
}

_folioforge() {
    local -a options
    options=(
@OPTIONS@
    )
    _arguments -s -S $options '*:file:_files'
}

if [[ "$funcstack[1]" == _folioforge ]]; then
    _folioforge "$@"
else
    compdef _folioforge folioforge
fi
"#;

/// Text inside a specification for `_arguments` in single quotation marks.
fn zsh_text(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '[' | ']' | ':' | '\\' => escaped.extend(['\\', c]),
            '\'' => escaped.push_str("'\\''"),
            _ => escaped.push(c),
        }
    }
    escaped
}

fn zsh() -> String {
    let mut lines = Vec::new();
    for (option, candidates) in options() {
        let help = zsh_text(option.help);
        let paths = match candidates.paths {
            Paths::None => "none",
            Paths::Files => "files",
            Paths::Directories => "directories",
        };
        let action = if candidates.is_empty() {
            " ".to_owned()
        } else {
            let words = joined(&candidates.words).replace('\'', "'\\''");
            let separator = if words.is_empty() { "" } else { " " };
            format!("{{_folioforge_value {paths}{separator}{words}}}")
        };
        let (short_sign, long_sign, value) = match option.value {
            Value::None => ("", "", String::new()),
            // Whether `-s` has a value shows only in its own word.
            Value::Switch => ("", "=-", format!("::value:{action}")),
            Value::Required(name) => ("+", "=", format!(":{}:{action}", zsh_text(name))),
            Value::Optional(name) => ("-", "=-", format!("::{}:{action}", zsh_text(name))),
        };
        let short_value = if short_sign.is_empty() { "" } else { &value };
        for short in option.short.chars() {
            lines.push(format!(
                "        '*-{short}{short_sign}[{help}]{short_value}'"
            ));
        }
        for long in option.long {
            lines.push(format!("        '*--{long}{long_sign}[{help}]{value}'"));
        }
    }
    ZSH.replace("@OPTIONS@", &lines.join("\n"))
}

const FISH: &str = "\
# Completion of the options of folioforge in fish. To use it, write it to
# ~/.config/fish/completions/folioforge.fish, or add this line to
# ~/.config/fish/config.fish:
#     folioforge --completion=fish | source

";

/// A string of fish in single quotation marks.
fn fish_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn fish() -> String {
    let mut script = FISH.to_owned();
    for (option, candidates) in options() {
        script.push_str("complete -c folioforge");
        for short in option.short.chars() {
            script.push_str(&format!(" -s {short}"));
        }
        for long in option.long {
            script.push_str(&format!(" -l {long}"));
        }
        if matches!(option.value, Value::Required(_)) {
            script.push_str(" -r");
        }
        let mut words = joined(&candidates.words);
        match candidates.paths {
            Paths::Files => script.push_str(" -F"),
            Paths::Directories => {
                script.push_str(" -f");
                words.push_str(" (__fish_complete_directories)");
            }
            Paths::None if option.value != Value::None => script.push_str(" -f"),
            Paths::None => {}
        }
        if !words.is_empty() {
            script.push_str(&format!(" -a {}", fish_string(words.trim_start())));
        }
        script.push_str(&format!(" -d {}\n", fish_string(option.help)));
    }
    script
}
