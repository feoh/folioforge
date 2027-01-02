//! The man page, made from the table of options and the registered formats.
//! Packages ship `man/man1/folioforge.1`; the test below keeps it as it is
//! made here, and writes it anew when `UPDATE_MAN_PAGE` is set:
//!
//! ```sh
//! UPDATE_MAN_PAGE=1 cargo test -p folio-cli man_page
//! ```

use crate::options::{OPTIONS, OptionSpec, PDF_ENGINES, Value};
use folio_formats::registry::{Direction, FormatRegistry};

const INTRODUCTION: &str = r#".SH NAME
folioforge \- convert documents between formats
.SH SYNOPSIS
.B folioforge
.RI [ OPTION ]...
.RI [ FILE ]...
.SH DESCRIPTION
Folioforge converts documents between markup, office, e\-book and wiki formats.
It aims to give the output of Pandoc 3.14 for the built\-in formats and options of Pandoc, but does not contain or run Pandoc.
.PP
Without a
.IR FILE ,
or if it is
.BR \- ,
standard input is read.
Several files are read as one document, unless
.B \-\-file\-scope
is given.
The result goes to standard output unless
.B \-\-output
names a file.
.PP
Without
.B \-\-from
and
.BR \-\-to ,
the endings of the file names tell the formats.
Where they do not, the input is Markdown and the output HTML.
.PP
Extensions of a format are turned on and off behind its name, as in
.BR \%markdown\-smart+emoji .
.B \-\-list\-extensions
prints them.
.PP
Without
.BR \-\-standalone ,
text formats are written without a header and footer.
.PP
Folioforge never uses the network, and runs no filters or Lua scripts.
"#;

const PDF: &str = r#".SH PDF OUTPUT
A PDF is made if the name of the output ends in
.B .pdf
or the output format is
.BR pdf .
This needs one of these programs, which
.B \-\-pdf\-engine
selects:
"#;

const AFTER_ENGINES: &str = r#"The default is
.BR pdflatex .
It cannot print many characters outside of Latin text.
.B xelatex
can, with fonts that have them; see
.BR EXAMPLES .
"#;

const CONCLUSION: &str = r#".SH EXIT STATUS
.TP
.B 0
Success, also if there were warnings.
.TP
.B 1
A file cannot be read or written, a limit was exceeded, or the document holds something that is refused.
.TP
.B 3
There were warnings, and
.B \-\-fail\-if\-warnings
was given.
.TP
.B 4
No PDF can be made from this format or with this engine, or a citation style or the format of a bibliography is not usable.
.TP
.B 5
A template has a mistake.
.TP
.B 6
An option or its value is wrong.
.TP
.BR 20 ", " 21 ", " 22 ", " 23
A format has no name, the input format or the output format is unknown, or a format does not have the extension.
.TP
.B 24
Journal abbreviations cannot be read, or there is no citation locale for the language.
.TP
.B 43
The PDF engine failed, or could not use an image.
.TP
.B 44
A part of a reference document or template is not valid XML.
.TP
.B 47
The PDF engine is not installed.
.TP
.B 61
Something would have to be fetched from the network.
.TP
.B 63
Defaults files include each other or are too many, or a reference document lacks a part.
.TP
.B 64
A defaults file, metadata, a YAML bibliography or a reference document cannot be parsed.
.TP
.B 67
A syntax definition cannot be used.
.TP
.BR 83 ", " 84
A filter or a Lua format was asked for.
.TP
.B 92
A template or citation style is not valid UTF\-8.
.TP
.BR 97 ", " 98 ", " 99
A template or data file, a metadata file, or another file was not found.
.SH ENVIRONMENT
.TP
.B XDG_DATA_HOME
Where the data directory is, if not in
.IR ~/.local/share .
.TP
.B PANDOC_DATA_DIRS
More data directories, which are searched after that of the user.
.TP
.B SOURCE_DATE_EPOCH
The time to use in place of the present, in seconds since 1970, so that output can be reproduced.
.SH FILES
.TP
.I ~/.local/share/pandoc
The data directory, with templates, defaults files and reference documents, for example
.IR templates/default.html5 ,
.I defaults/letter.yaml
and
.IR reference.docx .
Folioforge shares it with Pandoc.
If it does not exist,
.I ~/.pandoc
is used.
On Windows it is
.IR %APPDATA%\epandoc .
.B \-\-data\-dir
names another one.
.SH EXAMPLES
Convert Markdown to a web page with a table of contents:
.PP
.RS 4
.EX
folioforge \-s \-\-toc notes.md \-o notes.html
.EE
.RE
.PP
Read a Word document, and save its images:
.PP
.RS 4
.EX
folioforge \-\-extract\-media=images report.docx \-t gfm \-o report.md
.EE
.RE
.PP
Convert standard input to standard output:
.PP
.RS 4
.EX
echo \(aq*Hello*\(aq | folioforge \-f markdown \-t rst
.EE
.RE
.PP
Make a PDF with characters that
.B pdflatex
cannot print:
.PP
.RS 4
.EX
folioforge notes.md \-o notes.pdf \-\-pdf\-engine=xelatex \e
    \-V mainfont="DejaVu Sans" \-V monofont="DejaVu Sans Mono"
.EE
.RE
.PP
Write the default reference document, to change its styles for
.BR \-\-reference\-doc :
.PP
.RS 4
.EX
folioforge \-o reference.docx \-\-print\-default\-data\-file=reference.docx
.EE
.RE
.SH BUGS
Report problems at
.UR https://github.com/feoh/folioforge/issues
.UE .
.SH COPYING
Folioforge is free software under the GNU General Public License, version 3 or later.
.SH SEE ALSO
.BR pandoc (1),
.BR pdflatex (1),
.BR xelatex (1),
.BR fc\-list (1)
.PP
More documentation is in the directory
.I docs
of the package and at
.UR https://github.com/feoh/folioforge
.UE .
"#;

/// Text that roff prints as it is.
fn escaped(text: &str) -> String {
    let mut output = String::new();
    for character in text.chars() {
        match character {
            '\\' => output.push_str("\\e"),
            '-' => output.push_str("\\-"),
            '\'' => output.push_str("\\(aq"),
            '`' => output.push_str("\\(ga"),
            '^' => output.push_str("\\(ha"),
            '~' => output.push_str("\\(ti"),
            _ => output.push(character),
        }
    }
    if output.starts_with('.') {
        output.insert_str(0, "\\&");
    }
    output
}

/// A value is in italics if it stands for another, and bold if it is to be
/// typed as it is.
fn value(name: &str) -> String {
    let font = if name.contains(|ch: char| ch.is_ascii_uppercase()) {
        'I'
    } else {
        'B'
    };
    format!("\\f{font}{}\\fR", escaped(name))
}

fn option(option: &OptionSpec) -> String {
    let (short, long) = match option.value {
        Value::None => (String::new(), String::new()),
        Value::Switch => (String::new(), format!("[={}]", value("true|false"))),
        Value::Required(name) => (format!(" {}", value(name)), format!("={}", value(name))),
        Value::Optional(name) => (format!("[{}]", value(name)), format!("[={}]", value(name))),
    };
    let names = option
        .short
        .chars()
        .map(|name| format!("\\fB\\-{name}\\fR{short}"))
        .chain(
            option
                .long
                .iter()
                .map(|name| format!("\\fB\\-\\-{}\\fR{long}", escaped(name))),
        )
        .collect::<Vec<_>>()
        .join(", ");
    format!(".TP\n{names}\n{}.\n", escaped(option.help))
}

fn page() -> String {
    let registry = FormatRegistry::builtins();
    let listed = |names: Vec<&str>| {
        // A hyphen at the end of a line would look like a part of the name.
        let names = names
            .into_iter()
            .map(|name| format!("\\%{}", escaped(name)))
            .collect::<Vec<_>>();
        format!("{}.\n", names.join(",\n"))
    };
    let mut page = format!(
        ".\\\" Made by crates/folio-cli/src/man.rs; do not edit.\n.TH FOLIOFORGE 1 \"\" \"folioforge {}\" \"User Commands\"\n",
        escaped(env!("CARGO_PKG_VERSION"))
    );
    page.push_str(INTRODUCTION);
    page.push_str(".SH OPTIONS\nLong options may be shortened as long as they are unique.\n");
    page.extend(OPTIONS.iter().map(option));
    for (title, direction) in [
        ("INPUT FORMATS", Direction::Input),
        ("OUTPUT FORMATS", Direction::Output),
    ] {
        page.push_str(&format!(".SH {title}\n"));
        page.push_str(&listed(registry.names(direction)));
    }
    page.push_str(PDF);
    page.push_str(&listed(PDF_ENGINES.to_vec()));
    page.push_str(AFTER_ENGINES);
    page.push_str(CONCLUSION);
    page
}

#[test]
fn man_page_is_up_to_date() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../man/man1/folioforge.1");
    if std::env::var_os("UPDATE_MAN_PAGE").is_some() {
        std::fs::write(&path, page()).unwrap();
    }
    let shipped = std::fs::read_to_string(&path).unwrap();
    assert!(
        shipped == page(),
        "man/man1/folioforge.1 is out of date. Run: UPDATE_MAN_PAGE=1 cargo test -p folio-cli man_page"
    );
}

#[test]
fn text_cannot_become_a_request_of_roff() {
    assert_eq!(
        escaped(".pdf a-b \\n 'x'"),
        "\\&.pdf a\\-b \\en \\(aqx\\(aq"
    );
    assert_eq!(escaped("'x"), "\\(aqx");
}
