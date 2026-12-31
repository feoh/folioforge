//! Command-line options: one table for their names and values, applied in the
//! order given. Keys of defaults files go through the same settings.

use crate::book::BookArguments;
use crate::citations::CitationOptions;
use crate::completion;
use crate::defaults;
use crate::failure::{self, Failure};
use crate::read_local_file;
use folio_core::named_file;
use folio_core::resource::MAX_INPUT_BYTES;
use folio_formats::MetaValue;
use folio_formats::data_files;
use folio_formats::highlight;
use folio_formats::registry::{
    BlockPosition, CaptionPosition, CiteMethod, Direction, EmailObfuscation, IpynbOutput,
    MathMethod, PdfEngineOption, SyntaxHighlighting, TopLevelDivision, TrackChanges,
};
use folio_formats::writer::WrapMode;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Settings of one conversion.
#[derive(Default)]
pub(crate) struct Cli {
    pub inputs: Vec<PathBuf>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub output: Option<PathBuf>,
    pub standalone: bool,
    pub table_of_contents: bool,
    pub toc_depth: Option<usize>,
    pub slide_level: Option<u8>,
    pub citations: CitationOptions,
    pub wrap: Option<WrapMode>,
    pub columns: Option<usize>,
    /// Zero, which only a defaults file can set, keeps tabs as they are.
    pub tab_stop: Option<usize>,
    /// A negative tab stop: tabs are left out.
    pub drop_tabs: bool,
    pub preserve_tabs: bool,
    pub ipynb_output: Option<IpynbOutput>,
    pub math_method: Option<MathMethod>,
    pub number_sections: bool,
    pub number_offset: Option<Vec<i64>>,
    pub section_divs: bool,
    pub incremental: bool,
    pub list_of_figures: bool,
    pub list_of_tables: bool,
    pub top_level_division: Option<TopLevelDivision>,
    pub pdf_engine: Option<String>,
    /// As given: only a conversion to PDF checks them.
    pub pdf_engine_options: Vec<String>,
    pub shift_heading_level_by: Option<i64>,
    pub template: Option<PathBuf>,
    pub reference_doc: Option<PathBuf>,
    pub track_changes: Option<TrackChanges>,
    pub data_dir: Option<PathBuf>,
    pub metadata: BTreeMap<String, MetaValue>,
    pub metadata_files: Vec<PathBuf>,
    pub variables: BTreeMap<String, serde_json::Value>,
    pub include_in_header: Vec<PathBuf>,
    pub include_before_body: Vec<PathBuf>,
    pub include_after_body: Vec<PathBuf>,
    pub language: Option<String>,
    /// As given: a style is looked up when all options are known.
    pub syntax_highlighting: Option<String>,
    pub syntax_definition: Vec<PathBuf>,
    pub resource_paths: Option<Vec<PathBuf>>,
    pub extract_media: Option<PathBuf>,
    pub embed_resources: bool,
    /// Turns `embed_resources` and `standalone` on, whatever they are set to.
    pub self_contained: bool,
    pub link_images: bool,
    pub sandbox: bool,
    pub list: Option<Direction>,
    /// The format whose template to print.
    pub print_template: Option<String>,
    /// What to print instead of a conversion.
    pub printout: Option<Printout>,
    pub book: BookArguments,
    pub ascii: bool,
    pub reference_links: bool,
    pub reference_location: BlockPosition,
    pub figure_caption_position: Option<CaptionPosition>,
    pub table_caption_position: Option<CaptionPosition>,
    pub setext_headings: bool,
    pub list_tables: bool,
    pub html_q_tags: bool,
    pub email_obfuscation: EmailObfuscation,
    pub identifier_prefix: String,
    pub title_prefix: Option<String>,
    pub dpi: Option<u32>,
    pub line_ending: LineEnding,
    pub strip_comments: bool,
    pub default_image_extension: String,
    pub indented_code_classes: Vec<String>,
    pub abbreviations: Option<PathBuf>,
    pub file_scope: bool,
    pub fail_if_warnings: bool,
    pub verbosity: Verbosity,
    pub trace: bool,
    pub log: Option<PathBuf>,
    pub dump_args: bool,
    pub ignore_args: bool,
    /// The files that `--ignore-args` leaves out. Only their names count.
    pub ignored_inputs: Vec<PathBuf>,
    /// Warnings about defaults files.
    pub warnings: Vec<String>,
}

/// What an option such as `--list-extensions` prints.
#[derive(Debug)]
pub(crate) struct Printout {
    pub content: Vec<u8>,
    /// What it is, for messages.
    pub kind: &'static str,
    /// The file for it, or `None` for standard output.
    pub output: Option<PathBuf>,
}

impl Printout {
    fn on_stdout(text: String) -> Self {
        Self {
            content: text.into_bytes(),
            kind: "list",
            output: None,
        }
    }

    fn list<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self::on_stdout(names.into_iter().map(|name| format!("{name}\n")).collect())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    const NATIVE: Self = if cfg!(windows) { Self::CrLf } else { Self::Lf };
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Verbosity {
    Error,
    #[default]
    Warning,
    Info,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Value {
    /// The option takes no value.
    None,
    /// `true` or `false`, true when left out.
    Switch,
    /// A required value, by the name `--help` gives it.
    Required(&'static str),
    /// A value that can be left out, by the name `--help` gives it.
    Optional(&'static str),
}
use Value::{None as Flag, Optional, Required, Switch};

pub(crate) struct OptionSpec {
    pub short: &'static str,
    /// Long names; the first one is the name used in messages and settings.
    pub long: &'static [&'static str],
    pub value: Value,
    pub help: &'static str,
}

const fn option(
    short: &'static str,
    long: &'static [&'static str],
    value: Value,
    help: &'static str,
) -> OptionSpec {
    OptionSpec {
        short,
        long,
        value,
        help,
    }
}

/// Every option, in the order `--help` lists them.
pub(crate) const OPTIONS: &[OptionSpec] = &[
    option(
        "fr",
        &["from", "read"],
        Required("FORMAT"),
        "Input format (overrides filename suffix)",
    ),
    option(
        "tw",
        &["to", "write"],
        Required("FORMAT"),
        "Output format (overrides output suffix)",
    ),
    option(
        "o",
        &["output"],
        Required("FILE"),
        "Output file; '-' means stdout",
    ),
    option(
        "",
        &["data-dir"],
        Required("DIRECTORY"),
        "Search this data directory for templates and defaults",
    ),
    option(
        "M",
        &["metadata"],
        Required("KEY[=VALUE]"),
        "Set a metadata value; repeat a key to make a list",
    ),
    option(
        "",
        &["metadata-file"],
        Required("FILE"),
        "Load local YAML or JSON metadata (repeatable)",
    ),
    option(
        "d",
        &["defaults"],
        Required("FILE"),
        "Load YAML conversion defaults (repeatable)",
    ),
    option(
        "",
        &["file-scope"],
        Switch,
        "Parse each input file on its own",
    ),
    option(
        "",
        &["sandbox"],
        Switch,
        "Read no files other than those named on the command line",
    ),
    option(
        "s",
        &["standalone"],
        Switch,
        "Produce standalone output where supported",
    ),
    option(
        "",
        &["template"],
        Required("FILE"),
        "Use a custom standalone template",
    ),
    option(
        "V",
        &["variable"],
        Required("KEY[=VALUE]"),
        "Set a template variable; repeat a key to make a list",
    ),
    option(
        "",
        &["variable-json"],
        Required("KEY[:JSON]"),
        "Set a template variable to a JSON value",
    ),
    option(
        "",
        &["wrap"],
        Required("auto|none|preserve"),
        "Text wrapping",
    ),
    option(
        "",
        &["ascii"],
        Switch,
        "Write only ASCII characters where the format can escape others",
    ),
    option(
        "",
        &["toc", "table-of-contents"],
        Switch,
        "Include a table of contents",
    ),
    option(
        "",
        &["toc-depth"],
        Required("NUMBER"),
        "Heading depth for the table of contents (default: 3)",
    ),
    option(
        "",
        &["lof", "list-of-figures"],
        Switch,
        "Include a list of figures",
    ),
    option(
        "",
        &["lot", "list-of-tables"],
        Switch,
        "Include a list of tables",
    ),
    option(
        "N",
        &["number-sections"],
        Switch,
        "Number sections in supported writers",
    ),
    option(
        "",
        &["number-offset"],
        Required("NUMBERS"),
        "Set section number offsets (enables numbering)",
    ),
    option(
        "",
        &["top-level-division"],
        Required("section|chapter|part"),
        "Treat level-one headings as this division",
    ),
    option(
        "",
        &["extract-media"],
        Required("PATH"),
        "Extract media to a directory or .zip and rewrite paths",
    ),
    option(
        "",
        &["resource-path"],
        Required("SEARCHPATH"),
        "Directories to search for images and other resources",
    ),
    option(
        "H",
        &["include-in-header"],
        Required("FILE"),
        "Include a file in the document header (repeatable)",
    ),
    option(
        "B",
        &["include-before-body"],
        Required("FILE"),
        "Include a file before the body (repeatable)",
    ),
    option(
        "A",
        &["include-after-body"],
        Required("FILE"),
        "Include a file after the body (repeatable)",
    ),
    option(
        "",
        &["no-highlight"],
        Flag,
        "Deprecated: --syntax-highlighting=none",
    ),
    option(
        "",
        &["highlight-style"],
        Required("STYLE|FILE"),
        "Deprecated: --syntax-highlighting",
    ),
    option(
        "",
        &["syntax-definition"],
        Required("FILE"),
        "Load a local Skylighting XML syntax definition (repeatable)",
    ),
    option(
        "",
        &["syntax-highlighting"],
        Required("none|default|idiomatic|STYLE|FILE"),
        "How to highlight code",
    ),
    option(
        "",
        &["dpi"],
        Required("NUMBER"),
        "Pixels per inch for image sizes (default: 96)",
    ),
    option(
        "",
        &["eol"],
        Required("crlf|lf|native"),
        "Line endings of text output",
    ),
    option(
        "",
        &["columns"],
        Required("NUMBER"),
        "Text output width (default: 72)",
    ),
    option(
        "p",
        &["preserve-tabs"],
        Switch,
        "Keep tabs in code instead of expanding them",
    ),
    option(
        "",
        &["tab-stop"],
        Required("NUMBER"),
        "Spaces per tab (default: 4)",
    ),
    option(
        "",
        &["pdf-engine"],
        Required("PROGRAM"),
        "Program that makes PDF output",
    ),
    option(
        "",
        &["pdf-engine-opt"],
        Required("STRING"),
        "Allowlisted PDF engine option (repeatable)",
    ),
    option(
        "",
        &["reference-doc"],
        Required("FILE"),
        "Take styles from this document in ODT, FODT, DOCX or PPTX output",
    ),
    option(
        "",
        &["self-contained"],
        Switch,
        "Deprecated: --embed-resources --standalone",
    ),
    option(
        "",
        &["embed-resources"],
        Switch,
        "Embed images, stylesheets and scripts in HTML output",
    ),
    option(
        "",
        &["link-images"],
        Switch,
        "Link to images instead of embedding them in ODT output",
    ),
    option(
        "",
        &["request-header"],
        Required("NAME=VALUE"),
        "Accepted; Folioforge never uses the network",
    ),
    option(
        "",
        &["no-check-certificate"],
        Switch,
        "Accepted; Folioforge never uses the network",
    ),
    option(
        "",
        &["abbreviations"],
        Required("FILE"),
        "Abbreviations after which Markdown keeps a non-breaking space",
    ),
    option(
        "",
        &["typst-input"],
        Required("KEY=VALUE"),
        "Pass a value to Typst PDF output",
    ),
    option(
        "",
        &["indented-code-classes"],
        Required("STRING"),
        "Classes for indented code blocks, separated by commas",
    ),
    option(
        "",
        &["default-image-extension"],
        Required("EXTENSION"),
        "Extension for image paths that have none",
    ),
    option(
        "F",
        &["filter"],
        Required("PROGRAM"),
        "Not supported: Folioforge runs no filters",
    ),
    option(
        "L",
        &["lua-filter"],
        Required("SCRIPTPATH"),
        "Not supported: Folioforge runs no filters",
    ),
    option(
        "",
        &["shift-heading-level-by"],
        Required("NUMBER"),
        "Shift heading levels after reading",
    ),
    option(
        "",
        &["base-header-level"],
        Required("NUMBER"),
        "Deprecated: --shift-heading-level-by",
    ),
    option(
        "",
        &["track-changes"],
        Required("accept|reject|all"),
        "What to do with revisions when reading DOCX",
    ),
    option(
        "",
        &["strip-comments"],
        Switch,
        "Drop HTML comments in Markdown and Textile input",
    ),
    option(
        "",
        &["reference-links"],
        Switch,
        "Write reference links in Markdown and reStructuredText",
    ),
    option(
        "",
        &["reference-location"],
        Required("block|section|document"),
        "Where notes and link references go",
    ),
    option(
        "",
        &["figure-caption-position"],
        Required("above|below"),
        "Where figure captions go",
    ),
    option(
        "",
        &["table-caption-position"],
        Required("above|below"),
        "Where table captions go",
    ),
    option(
        "",
        &["markdown-headings"],
        Required("setext|atx"),
        "Style of level-one and level-two Markdown headings",
    ),
    option(
        "",
        &["list-tables"],
        Switch,
        "Write reStructuredText tables as list tables",
    ),
    option(
        "",
        &["listings"],
        Switch,
        "Deprecated: --syntax-highlighting=idiomatic",
    ),
    option(
        "i",
        &["incremental"],
        Switch,
        "Reveal list items one at a time in slide output",
    ),
    option(
        "",
        &["slide-level"],
        Required("NUMBER"),
        "Heading level that starts a slide (0-6)",
    ),
    option(
        "",
        &["section-divs"],
        Switch,
        "Wrap HTML sections in section elements",
    ),
    option(
        "",
        &["html-q-tags"],
        Switch,
        "Use q elements for quotations in HTML",
    ),
    option(
        "",
        &["email-obfuscation"],
        Required("none|javascript|references"),
        "Obscure mail addresses in HTML",
    ),
    option(
        "",
        &["id-prefix"],
        Required("STRING"),
        "Prefix for identifiers and internal links",
    ),
    option(
        "T",
        &["title-prefix"],
        Required("STRING"),
        "Text before the title in the HTML head",
    ),
    option(
        "c",
        &["css"],
        Required("URL"),
        "Use a stylesheet for HTML or EPUB output (repeatable)",
    ),
    option(
        "",
        &["epub-subdirectory"],
        Required("DIRNAME"),
        "Directory of the content in EPUB output (default: EPUB)",
    ),
    option(
        "",
        &["epub-cover-image"],
        Required("FILE"),
        "Use an image as the EPUB cover",
    ),
    option(
        "",
        &["epub-title-page"],
        Switch,
        "Include a title page in EPUB output",
    ),
    option(
        "",
        &["epub-metadata"],
        Required("FILE"),
        "Add Dublin Core elements to the EPUB metadata",
    ),
    option(
        "",
        &["epub-embed-font"],
        Required("FILE"),
        "Embed a font in EPUB output (repeatable)",
    ),
    option(
        "",
        &["split-level"],
        Required("NUMBER"),
        "Deepest heading level that starts a new EPUB or chunked HTML page",
    ),
    option(
        "",
        &["chunk-template"],
        Required("PATHTEMPLATE"),
        "File name pattern for chunked HTML pages",
    ),
    option(
        "",
        &["epub-chapter-level"],
        Required("NUMBER"),
        "Deprecated: --split-level",
    ),
    option(
        "",
        &["ipynb-output"],
        Required("all|none|best"),
        "Notebook output to keep",
    ),
    option(
        "C",
        &["citeproc"],
        Flag,
        "Format citations and add a bibliography",
    ),
    option(
        "",
        &["bibliography"],
        Required("FILE"),
        "Load a local bibliography (repeatable)",
    ),
    option(
        "",
        &["csl"],
        Required("FILE"),
        "Local CSL style (default: Chicago author-date)",
    ),
    option(
        "",
        &["citation-abbreviations"],
        Required("FILE"),
        "Local JSON journal abbreviations",
    ),
    option(
        "",
        &["natbib"],
        Flag,
        "Use natbib for citations in LaTeX output",
    ),
    option(
        "",
        &["biblatex"],
        Flag,
        "Use biblatex for citations in LaTeX output",
    ),
    option(
        "",
        &["math-method"],
        Required("METHOD"),
        "How to write math: plain, mathml, webtex, mathjax, katex or gladtex, with an optional :URL",
    ),
    option("", &["mathml"], Flag, "Deprecated: --math-method=mathml"),
    option(
        "",
        &["webtex"],
        Optional("URL"),
        "Deprecated: --math-method=webtex",
    ),
    option(
        "",
        &["mathjax"],
        Optional("URL"),
        "Deprecated: --math-method=mathjax",
    ),
    option(
        "",
        &["katex"],
        Optional("URL"),
        "Deprecated: --math-method=katex",
    ),
    option("", &["gladtex"], Flag, "Deprecated: --math-method=gladtex"),
    option("", &["trace"], Switch, "Accepted; prints nothing"),
    option(
        "",
        &["dump-args"],
        Switch,
        "Print the output and input names and exit",
    ),
    option("", &["ignore-args"], Switch, "Ignore input file arguments"),
    option("", &["verbose"], Flag, "Report more"),
    option("", &["quiet"], Flag, "Print no warnings"),
    option(
        "",
        &["fail-if-warnings"],
        Switch,
        "Exit with status 3 if there were warnings",
    ),
    option(
        "",
        &["log"],
        Required("FILE"),
        "Write messages to a JSON file",
    ),
    option("", &["lang"], Required("LANG"), "Set the template language"),
    option(
        "",
        &["completion"],
        Required("SHELL"),
        "Print a completion script for bash, zsh or fish",
    ),
    option(
        "",
        &["bash-completion"],
        Flag,
        "Deprecated: --completion=bash",
    ),
    option("", &["list-input-formats"], Flag, "List input formats"),
    option("", &["list-output-formats"], Flag, "List output formats"),
    option(
        "",
        &["list-extensions"],
        Optional("FORMAT"),
        "List the extensions of a format, marked + if on by default (default: markdown)",
    ),
    option(
        "",
        &["list-highlight-languages"],
        Flag,
        "List the languages that a class of code can name",
    ),
    option(
        "",
        &["list-highlight-styles"],
        Flag,
        "List the built-in highlighting styles",
    ),
    option(
        "D",
        &["print-default-template"],
        Required("FORMAT"),
        "Print the default template of a format",
    ),
    option(
        "",
        &["print-default-data-file"],
        Required("FILE"),
        "Print a file that is used by default, such as reference.docx or epub.css",
    ),
    option(
        "",
        &["print-highlight-style"],
        Required("STYLE|FILE"),
        "Print a highlighting style as a theme file",
    ),
    option("v", &["version"], Flag, "Print version"),
    option("h", &["help"], Flag, "Print help"),
];

pub(crate) fn usage() -> String {
    let mut text = format!(
        "folioforge {}\n\nUsage: folioforge [OPTIONS] [FILES]\n\nOptions:\n",
        env!("CARGO_PKG_VERSION"),
    );
    for option in OPTIONS {
        let (short_value, long_value) = match option.value {
            Value::None => (String::new(), String::new()),
            Value::Switch => (String::new(), "[=true|false]".to_owned()),
            Value::Required(name) => (format!(" {name}"), format!("={name}")),
            Value::Optional(name) => (format!("[{name}]"), format!("[={name}]")),
        };
        let names = option
            .short
            .chars()
            .map(|short| format!("-{short}{short_value}"))
            .chain(
                option
                    .long
                    .iter()
                    .map(|long| format!("--{long}{long_value}")),
            )
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&format!("  {names}\n          {}\n", option.help));
    }
    text
}

/// The named option, or the only one whose name starts with `name`.
fn find_long(name: &str) -> Result<(&'static OptionSpec, &'static str), Failure> {
    let mut matches = OPTIONS.iter().flat_map(|option| {
        option
            .long
            .iter()
            .filter(|long| long.starts_with(name))
            .map(move |long| (option, *long))
    });
    if let Some(exact) = matches.clone().find(|(_, long)| *long == name) {
        return Ok(exact);
    }
    let first = matches
        .next()
        .ok_or_else(|| failure::usage(format!("Unknown option --{name}.")))?;
    if matches.any(|(option, _)| !std::ptr::eq(option, first.0)) {
        return Err(failure::usage(format!("option `--{name}' is ambiguous")));
    }
    Ok(first)
}

fn switch(value: Option<&str>, name: &str) -> Result<bool, Failure> {
    match value.map(str::to_ascii_lowercase).as_deref() {
        None | Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(_) => Err(failure::option(format!(
            "Argument of --{name} must be either true or false"
        ))),
    }
}

/// Read the command line. Options take effect in the order they are given, so
/// a defaults file overrides what precedes it and yields to what follows it.
/// One that prints a list or a template ends that, and later ones do not count.
pub(crate) fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Cli, Failure> {
    let args: Vec<OsString> = args.into_iter().collect();
    // The version is printed whatever else the command line has.
    let mut before_files = args.iter().take_while(|argument| *argument != "--");
    if before_files.any(|argument| argument == "--version" || argument == "-v") {
        print_version();
    }
    let mut cli = Cli::default();
    let (options, files) = split_args(args)?;
    for (option, value) in options {
        cli.apply(option, value.as_deref())?;
        if cli.list.is_some() || cli.print_template.is_some() || cli.printout.is_some() {
            break;
        }
    }
    cli.inputs.extend(files);
    if cli.ignore_args {
        cli.ignored_inputs = std::mem::take(&mut cli.inputs);
    }
    Ok(cli)
}

fn print_version() -> ! {
    print_and_exit(&format!("folioforge {}\n", env!("CARGO_PKG_VERSION")))
}

/// It does not matter if nobody reads all of it.
fn print_and_exit(text: &str) -> ! {
    let written = std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes());
    let is_failure = written.is_err_and(|error| error.kind() != std::io::ErrorKind::BrokenPipe);
    std::process::exit(i32::from(is_failure));
}

type GivenOption = (&'static OptionSpec, Option<String>);

/// The options with their values, and the input files.
fn split_args(args: Vec<OsString>) -> Result<(Vec<GivenOption>, Vec<PathBuf>), Failure> {
    let mut options = Vec::new();
    let mut files = Vec::new();
    let mut args = args.into_iter();
    while let Some(raw) = args.next() {
        if raw == "--" {
            files.extend(args.by_ref().map(PathBuf::from));
            break;
        }
        let Some(argument) = raw
            .to_str()
            .filter(|text| text.starts_with('-') && *text != "-")
        else {
            files.push(PathBuf::from(raw));
            continue;
        };
        let mut following = |name: &str, value_name: &str| {
            args.next()
                .ok_or_else(|| {
                    failure::usage(format!("option `{name}' requires an argument {value_name}"))
                })?
                .into_string()
                .map_err(|_| failure::option(format!("the value of {name} must be UTF-8")))
        };
        if let Some(long) = argument.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (long, None),
            };
            let (option, name) = find_long(name)?;
            let value = match (option.value, value) {
                (Value::None, Some(_)) => {
                    return Err(failure::usage(format!(
                        "option `--{name}' doesn't allow an argument"
                    )));
                }
                (Value::Required(value_name), None) => {
                    Some(following(&format!("--{name}"), value_name)?)
                }
                (_, value) => value,
            };
            options.push((option, value));
            continue;
        }
        let mut rest = &argument[1..];
        while let Some(short) = rest.chars().next() {
            rest = &rest[short.len_utf8()..];
            let option = OPTIONS
                .iter()
                .find(|option| option.short.contains(short))
                .ok_or_else(|| failure::usage(format!("Unknown option -{short}.")))?;
            match option.value {
                Value::None => options.push((option, None)),
                Value::Switch => {
                    let value = ["true", "false"].into_iter().find(|value| rest == *value);
                    if value.is_none() && rest.starts_with('=') {
                        return Err(switch(Some(rest), option.long[0]).unwrap_err());
                    }
                    options.push((option, value.map(str::to_owned)));
                    if value.is_some() {
                        break;
                    }
                }
                Value::Optional(_) => {
                    options.push((option, (!rest.is_empty()).then(|| rest.to_owned())));
                    break;
                }
                Value::Required(value_name) => {
                    let value = if rest.is_empty() {
                        following(&format!("-{short}"), value_name)?
                    } else {
                        rest.to_owned()
                    };
                    options.push((option, Some(value)));
                    break;
                }
            }
        }
    }
    Ok((options, files))
}

/// What to use instead of an option that Pandoc calls deprecated.
fn replacement(name: &str) -> Option<&'static str> {
    Some(match name {
        "no-highlight" => "--syntax-highlighting=none",
        "highlight-style" => "--syntax-highlighting",
        "listings" => "--syntax-highlighting=idiomatic",
        "self-contained" => "--embed-resources --standalone",
        "base-header-level" => "--shift-heading-level-by",
        "epub-chapter-level" => "--split-level",
        "mathml" => "--math-method=mathml",
        "webtex" => "--math-method=webtex[:URL]",
        "mathjax" => "--math-method=mathjax[:URL]",
        "katex" => "--math-method=katex[:URL]",
        "gladtex" => "--math-method=gladtex[:URL]",
        "bash-completion" => "--completion=bash",
        _ => return None,
    })
}

fn choice<T: Copy>(name: &str, value: &str, choices: &[(&str, T)]) -> Result<T, Failure> {
    choices
        .iter()
        .find(|(choice, _)| *choice == value)
        .map(|(_, meaning)| *meaning)
        .ok_or_else(|| {
            let names = choices
                .iter()
                .map(|(choice, _)| *choice)
                .collect::<Vec<_>>();
            failure::option(format!(
                "Argument of --{name} must be one of {}",
                names.join(", ")
            ))
        })
}

fn number<T: TryFrom<i64> + PartialOrd>(
    name: &str,
    value: &str,
    range: impl std::ops::RangeBounds<T>,
    expected: &str,
) -> Result<T, Failure> {
    integer(value)
        .and_then(|number| T::try_from(number).ok())
        .filter(|number| range.contains(number))
        .ok_or_else(|| failure::option(format!("Argument of --{name} must be {expected}")))
}

/// An integer as Pandoc reads it: spaces around it and other bases are fine, a
/// plus sign is not.
fn integer(text: &str) -> Option<i64> {
    let text = text.trim();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits.trim_start()),
        None => (1, text),
    };
    let (base, digits) = match digits.get(..2) {
        Some("0x" | "0X") => (16, &digits[2..]),
        Some("0o" | "0O") => (8, &digits[2..]),
        Some("0b" | "0B") => (2, &digits[2..]),
        _ => (10, digits),
    };
    if !digits.starts_with(|digit: char| digit.is_digit(base)) {
        return None;
    }
    // A number of more than 64 bits keeps the last 64, as in Haskell.
    let magnitude = digits.chars().try_fold(0_i64, |number, digit| {
        let digit = digit.to_digit(base)?;
        Some(
            number
                .wrapping_mul(i64::from(base))
                .wrapping_add(i64::from(digit)),
        )
    })?;
    Some(magnitude.wrapping_mul(sign))
}

impl Cli {
    /// Apply an option of the command line. A deprecated one draws a warning
    /// here, before its value is read, and `--quiet` does not hide it. The same
    /// name in a defaults file draws none.
    fn apply(&mut self, option: &OptionSpec, value: Option<&str>) -> Result<(), Failure> {
        let name = option.long[0];
        if let Some(replacement) = replacement(name) {
            eprintln!("folioforge: warning: Deprecated: --{name}. Use {replacement} instead.");
        }
        if option.value == Switch {
            return self.set_switch(name, switch(value, name)?);
        }
        match value {
            Some(value) => self.set_value(name, value),
            None => self.set_flag(name),
        }
    }

    pub(crate) fn set_switch(&mut self, name: &str, on: bool) -> Result<(), Failure> {
        let setting = match name {
            "file-scope" => &mut self.file_scope,
            "sandbox" => &mut self.sandbox,
            "standalone" => &mut self.standalone,
            "ascii" => &mut self.ascii,
            "toc" => &mut self.table_of_contents,
            "lof" => &mut self.list_of_figures,
            "lot" => &mut self.list_of_tables,
            "number-sections" => &mut self.number_sections,
            "preserve-tabs" => &mut self.preserve_tabs,
            "embed-resources" => &mut self.embed_resources,
            "link-images" => &mut self.link_images,
            "strip-comments" => &mut self.strip_comments,
            "reference-links" => &mut self.reference_links,
            "list-tables" => &mut self.list_tables,
            "incremental" => &mut self.incremental,
            "section-divs" => &mut self.section_divs,
            "html-q-tags" => &mut self.html_q_tags,
            "trace" => &mut self.trace,
            "dump-args" => &mut self.dump_args,
            "ignore-args" => &mut self.ignore_args,
            "fail-if-warnings" => &mut self.fail_if_warnings,
            "no-check-certificate" => return Ok(()),
            "epub-title-page" => {
                self.book.omit_title_page = !on;
                return Ok(());
            }
            "listings" => {
                if on {
                    self.syntax_highlighting = Some("idiomatic".to_owned());
                } else if self.syntax_highlighting.as_deref() == Some("idiomatic") {
                    self.syntax_highlighting = None;
                }
                return Ok(());
            }
            "self-contained" => {
                self.self_contained = on;
                return Ok(());
            }
            _ => return Err(failure::usage(format!("Unknown option --{name}."))),
        };
        *setting = on;
        Ok(())
    }

    fn set_flag(&mut self, name: &str) -> Result<(), Failure> {
        match name {
            "no-highlight" => {
                self.syntax_highlighting = Some("none".to_owned());
            }
            "citeproc" => self.citations.citeproc += 1,
            "natbib" => self.citations.method = Some(CiteMethod::Natbib),
            "biblatex" => self.citations.method = Some(CiteMethod::Biblatex),
            "mathml" | "webtex" | "mathjax" | "katex" | "gladtex" => {
                self.math_method = Some(parse_math_method(name)?);
            }
            "verbose" => self.verbosity = Verbosity::Info,
            "quiet" => self.verbosity = Verbosity::Error,
            "list-input-formats" => self.list = Some(Direction::Input),
            "list-output-formats" => self.list = Some(Direction::Output),
            "list-extensions" => self.list_extensions("markdown")?,
            "list-highlight-languages" => {
                self.printout = Some(Printout::list(highlight::language_names()));
            }
            "list-highlight-styles" => {
                let styles = highlight::BUILT_IN_STYLES.iter().copied();
                self.printout = Some(Printout::list(styles));
            }
            "bash-completion" => self.print_completion("bash")?,
            "help" => print_and_exit(&usage()),
            "version" => print_version(),
            _ => return Err(failure::usage(format!("Unknown option --{name}."))),
        }
        Ok(())
    }

    pub(crate) fn set_value(&mut self, name: &str, value: &str) -> Result<(), Failure> {
        const POSITIVE: &str = "a number greater than 0";
        let path = || PathBuf::from(value);
        match name {
            "from" => self.from = Some(value.to_owned()),
            "to" => self.to = Some(value.to_owned()),
            "output" => self.output = Some(path()),
            "print-default-template" => self.print_template = Some(value.to_owned()),
            "list-extensions" => self.list_extensions(value)?,
            "print-highlight-style" => {
                self.printout = Some(Printout {
                    content: highlight::style_as_theme(&parse_highlight_style(value)?).into(),
                    kind: "highlighting style",
                    output: self.output_file(),
                });
            }
            "print-default-data-file" => {
                let content = data_files::read(value).ok_or_else(|| {
                    Failure::new(97, format!("Could not find data file '{value}'"))
                })?;
                self.printout = Some(Printout {
                    content,
                    kind: "data file",
                    output: self.output_file(),
                });
            }
            "completion" => self.print_completion(value)?,
            "data-dir" => self.data_dir = Some(path()),
            "metadata" => {
                let (key, value) = parse_metadata(value);
                self.add_metadata(key, value);
            }
            "metadata-file" => self.metadata_files.push(path()),
            "defaults" => defaults::apply(self, value)?,
            "template" => self.template = Some(path()),
            "variable" => {
                let (key, value) = value.split_once(['=', ':']).unwrap_or((value, "true"));
                self.add_variable(key, value.into());
            }
            "variable-json" => {
                let (key, value) = value.split_once(['=', ':']).unwrap_or((value, "true"));
                let value = serde_json::from_str(value).map_err(|error| {
                    failure::option(format!("Could not parse '{value}' as JSON:\n{error}"))
                })?;
                // Unlike `--variable`, this replaces what the name had.
                self.variables.insert(key.to_owned(), value);
            }
            "wrap" => {
                self.wrap = Some(choice(
                    name,
                    value,
                    &[
                        ("auto", WrapMode::Auto),
                        ("none", WrapMode::None),
                        ("preserve", WrapMode::Preserve),
                    ],
                )?)
            }
            "toc-depth" => self.toc_depth = Some(number(name, value, 1..=6, "a number 1-6")?),
            "number-offset" => {
                let offsets = if value.trim().is_empty() {
                    Some(Vec::new())
                } else {
                    value.split(',').map(integer).collect()
                };
                self.number_offset = Some(offsets.ok_or_else(|| {
                    failure::option("could not parse argument of --number-offset")
                })?);
                self.number_sections = true;
            }
            "top-level-division" => {
                self.top_level_division = Some(choice(
                    name,
                    value,
                    &[
                        ("section", TopLevelDivision::Section),
                        ("chapter", TopLevelDivision::Chapter),
                        ("part", TopLevelDivision::Part),
                        ("default", TopLevelDivision::Default),
                    ],
                )?)
            }
            // An empty name is the working directory.
            "extract-media" => self.extract_media = Some(path()),
            "resource-path" => {
                // A later path is searched before an earlier one.
                let mut paths = std::env::split_paths(value).collect::<Vec<_>>();
                paths.extend(self.resource_paths.take().unwrap_or_default());
                self.resource_paths = Some(paths);
            }
            "include-in-header" => self.include_in_header.push(path()),
            "include-before-body" => self.include_before_body.push(path()),
            "include-after-body" => self.include_after_body.push(path()),
            "highlight-style" => {
                self.syntax_highlighting = Some(value.to_owned());
            }
            "syntax-highlighting" => {
                self.syntax_highlighting = Some(value.to_owned());
            }
            "syntax-definition" => {
                const LIMIT: usize = highlight::MAX_SYNTAX_DEFINITIONS;
                if self.syntax_definition.len() >= LIMIT {
                    return Err(failure::option(format!(
                        "--syntax-definition supports at most {LIMIT} files"
                    )));
                }
                self.syntax_definition.push(path());
            }
            "dpi" => self.dpi = Some(number(name, value, 1.., POSITIVE)?),
            "eol" => {
                self.line_ending = choice(
                    name,
                    &value.to_ascii_lowercase(),
                    &[
                        ("crlf", LineEnding::CrLf),
                        ("lf", LineEnding::Lf),
                        ("native", LineEnding::NATIVE),
                    ],
                )?
            }
            "columns" => {
                const WIDEST: usize = i32::MAX as usize;
                let columns: usize = number(name, value, 1.., POSITIVE)?;
                self.columns = Some(columns.min(WIDEST));
            }
            "tab-stop" => {
                self.tab_stop = Some(number(name, value, 1.., POSITIVE)?);
                self.drop_tabs = false;
            }
            "pdf-engine" => self.pdf_engine = Some(parse_pdf_engine(value)?),
            "pdf-engine-opt" => self.pdf_engine_options.push(value.to_owned()),
            "reference-doc" => self.reference_doc = Some(path()),
            "request-header" | "typst-input" => {}
            "abbreviations" => self.abbreviations = Some(path()),
            "indented-code-classes" => {
                self.indented_code_classes = value
                    .split([',', ' '])
                    .filter(|class| !class.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            "default-image-extension" => self.default_image_extension = value.to_owned(),
            "filter" | "lua-filter" => {
                return Err(failure::filter(value));
            }
            "shift-heading-level-by" => {
                self.shift_heading_level_by = Some(number(name, value, .., "an integer")?);
            }
            "base-header-level" => {
                let level: i64 = number(name, value, 1..=5, "1-5")?;
                self.shift_heading_level_by = Some(level - 1);
            }
            "track-changes" => {
                self.track_changes = Some(choice(
                    name,
                    value,
                    &[
                        ("accept", TrackChanges::Accept),
                        ("reject", TrackChanges::Reject),
                        ("all", TrackChanges::All),
                    ],
                )?)
            }
            "reference-location" => {
                self.reference_location = choice(
                    name,
                    value,
                    &[
                        ("block", BlockPosition::Block),
                        ("section", BlockPosition::Section),
                        ("document", BlockPosition::Document),
                    ],
                )?
            }
            "figure-caption-position" | "table-caption-position" => {
                let position = choice(
                    name,
                    value,
                    &[
                        ("above", CaptionPosition::Above),
                        ("below", CaptionPosition::Below),
                    ],
                )?;
                if name.starts_with("figure") {
                    self.figure_caption_position = Some(position);
                } else {
                    self.table_caption_position = Some(position);
                }
            }
            "markdown-headings" => {
                self.setext_headings = choice(name, value, &[("setext", true), ("atx", false)])?;
            }
            "slide-level" => {
                self.slide_level = Some(number(name, value, 0..=6, "a number between 0 and 6")?);
            }
            "email-obfuscation" => {
                self.email_obfuscation = choice(
                    name,
                    value,
                    &[
                        ("references", EmailObfuscation::References),
                        ("javascript", EmailObfuscation::JavaScript),
                        ("none", EmailObfuscation::None),
                    ],
                )?;
            }
            "id-prefix" => self.identifier_prefix = value.to_owned(),
            "title-prefix" => {
                self.title_prefix = Some(value.to_owned());
                self.standalone = true;
            }
            "css" => self.book.stylesheets.push(path()),
            "epub-subdirectory" => self.book.directory = Some(value.to_owned()),
            "epub-cover-image" => self.book.cover_image = Some(path()),
            "epub-metadata" => self.book.metadata = Some(path()),
            // As in Pandoc, the last one comes first.
            "epub-embed-font" => self.book.fonts.insert(0, path()),
            "split-level" | "epub-chapter-level" => {
                self.book.split_level =
                    Some(number(name, value, 1..=6, "a number between 1 and 6")?);
            }
            "chunk-template" => self.book.chunk_template = Some(value.to_owned()),
            "ipynb-output" => {
                self.ipynb_output = Some(choice(
                    name,
                    value,
                    &[
                        ("all", IpynbOutput::All),
                        ("none", IpynbOutput::None),
                        ("best", IpynbOutput::Best),
                    ],
                )?)
            }
            "bibliography" => self.citations.bibliographies.push(path()),
            "csl" => self.citations.csl = Some(path()),
            "citation-abbreviations" => self.citations.abbreviations = Some(path()),
            "math-method" => self.math_method = Some(parse_math_method(value)?),
            "webtex" | "mathjax" | "katex" => {
                self.math_method = Some(parse_math_method(&format!("{name}:{value}"))?);
            }
            "log" => self.log = Some(path()),
            "lang" => self.language = Some(value.to_owned()),
            _ => return Err(failure::usage(format!("Unknown option --{name}."))),
        }
        Ok(())
    }

    /// The file that an option before this one named, unless that is standard output.
    fn output_file(&self) -> Option<PathBuf> {
        self.output.clone().filter(|path| path.as_os_str() != "-")
    }

    fn print_completion(&mut self, shell: &str) -> Result<(), Failure> {
        let script = completion::script(shell).ok_or_else(|| {
            failure::option(format!(
                "Unknown completion shell '{shell}'.  Expected one of: {}.",
                completion::SHELLS.join(", ")
            ))
        })?;
        self.printout = Some(Printout::on_stdout(script));
        Ok(())
    }

    fn list_extensions(&mut self, format: &str) -> Result<(), Failure> {
        let extensions = folio_formats::extensions::listing(format).ok_or_else(|| {
            failure::option(format!(
                "{format} is not a recognized reader or writer format"
            ))
        })?;
        self.printout = Some(Printout::on_stdout(extensions));
        Ok(())
    }

    /// Set a metadata value, or add it to the values the key already has.
    pub(crate) fn add_metadata(&mut self, key: &str, value: MetaValue) {
        let value = match self.metadata.remove(key) {
            None => value,
            Some(MetaValue::List(mut values)) => {
                values.push(value);
                MetaValue::List(values)
            }
            Some(first) => MetaValue::List(vec![first, value]),
        };
        self.metadata.insert(key.to_owned(), value);
    }

    /// Set a template variable, or add it to the values the key already has.
    pub(crate) fn add_variable(&mut self, key: &str, value: serde_json::Value) {
        use serde_json::Value;
        let value = match self.variables.remove(key) {
            None => value,
            Some(Value::Array(mut values)) => {
                values.push(value);
                Value::Array(values)
            }
            Some(first) => Value::Array(vec![first, value]),
        };
        self.variables.insert(key.to_owned(), value);
    }

    /// Directories that hold what `--data-dir` can hold.
    pub(crate) fn data_directory(&self) -> Option<PathBuf> {
        self.data_dir.clone().or_else(default_data_directory)
    }

    /// The file that supplies the styles of an Office format: the one of
    /// `--reference-doc`, or else `reference.docx` and the like among the
    /// user's data files, which `--sandbox` leaves alone.
    pub(crate) fn reference_document(&self, format: &str) -> Result<Option<Vec<u8>>, Failure> {
        let default_name = match format {
            "docx" => "reference.docx",
            "odt" | "fodt" => "reference.odt",
            "pptx" => "reference.pptx",
            _ => return Ok(None),
        };
        let path = match &self.reference_doc {
            Some(name) => {
                let directories = self.resource_paths.as_deref().unwrap_or_default();
                return named_file::fetch(name, directories, MAX_INPUT_BYTES)
                    .map(Some)
                    .map_err(|error| failure::fetch(name, "reference document", error));
            }
            None if self.sandbox => return Ok(None),
            None => {
                let shared = std::env::var_os("PANDOC_DATA_DIRS").unwrap_or_default();
                let found = self
                    .data_directory()
                    .into_iter()
                    .chain(std::env::split_paths(&shared).filter(|path| path.is_absolute()))
                    .map(|directory| directory.join(default_name))
                    .find(|path| path.is_file());
                let Some(path) = found else {
                    return Ok(None);
                };
                path
            }
        };
        Ok(Some(read_local_file(&path, "reference document")?))
    }
}

/// Where a user keeps data files: the directory for application data, or the
/// older `~/.pandoc` if there is none.
pub(crate) fn default_data_directory() -> Option<PathBuf> {
    let variable = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let home = || variable("HOME").filter(|_| !cfg!(windows));
    let base = variable("XDG_DATA_HOME").or_else(|| {
        if cfg!(windows) {
            variable("APPDATA")
        } else {
            home().map(|home| home.join(".local/share"))
        }
    });
    base.map(|base| base.join("pandoc"))
        .into_iter()
        .chain(home().map(|home| home.join(".pandoc")))
        .find(|path| path.is_dir())
}

pub(crate) fn parse_metadata(value: &str) -> (&str, MetaValue) {
    let Some((key, value)) = value.split_once(['=', ':']) else {
        return (value, MetaValue::Bool(true));
    };
    let value = match value {
        "true" | "True" | "TRUE" => MetaValue::Bool(true),
        "false" | "False" | "FALSE" => MetaValue::Bool(false),
        value => MetaValue::String(value.to_owned()),
    };
    (key, value)
}

fn parse_math_method(value: &str) -> Result<MathMethod, Failure> {
    match value.split_once(':') {
        Some((name, url)) => math_method(name, Some(url)),
        None => math_method(value, None),
    }
}

/// An address that is given but empty stays empty.
pub(crate) fn math_method(name: &str, url: Option<&str>) -> Result<MathMethod, Failure> {
    let url = url
        .unwrap_or(match name {
            "webtex" => "https://latex.codecogs.com/png.latex?",
            "katex" => "https://cdn.jsdelivr.net/npm/katex@latest/dist/",
            "mathjax" => "https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js",
            _ => "",
        })
        .to_owned();
    match name {
        "plain" => Ok(MathMethod::Plain),
        "mathml" => Ok(MathMethod::MathML),
        "webtex" => Ok(MathMethod::WebTeX { url }),
        "katex" => Ok(MathMethod::Katex { url }),
        "mathjax" => Ok(MathMethod::MathJax { url }),
        "gladtex" => Ok(MathMethod::GladTeX { url }),
        _ => Err(failure::option(format!(
            "Unknown math-method '{name}'. Expected one of: plain, mathml, webtex, mathjax, katex, gladtex."
        ))),
    }
}

pub(crate) fn parse_syntax_highlighting(value: &str) -> Result<SyntaxHighlighting, Failure> {
    match value {
        "default" => Ok(SyntaxHighlighting::Default),
        "none" => Ok(SyntaxHighlighting::None),
        "idiomatic" => Ok(SyntaxHighlighting::Idiomatic),
        _ => parse_highlight_style(value),
    }
}

/// A built-in style or a theme file.
fn parse_highlight_style(value: &str) -> Result<SyntaxHighlighting, Failure> {
    let style = value.to_ascii_lowercase();
    if highlight::is_supported_style(&style) {
        return Ok(SyntaxHighlighting::Style(style));
    }
    if value.ends_with(".theme") {
        let source = std::fs::read_to_string(value).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Failure::new(
                    1,
                    format!("{value}: openBinaryFile: does not exist (No such file or directory)"),
                )
            } else {
                failure::option(format!("Could not read highlighting theme {value}"))
            }
        })?;
        let theme = highlight::parse_theme(&source)
            .map_err(|_| failure::option(format!("Could not read highlighting theme {value}")))?;
        return Ok(SyntaxHighlighting::Theme(theme));
    }
    Err(failure::option(format!("Unknown highlight-style {value}")))
}

/// Names of the engines that `--pdf-engine` accepts, bare or as a path, and
/// in no other case.
pub(crate) const PDF_ENGINES: &[&str] = &[
    "weasyprint",
    "wkhtmltopdf",
    "pagedjs-cli",
    "prince",
    "pdflatex",
    "lualatex",
    "xelatex",
    "latexmk",
    "tectonic",
    "pdflatex-dev",
    "lualatex-dev",
    "groff",
    "pdfroff",
    "typst",
    "context",
];

fn parse_pdf_engine(value: &str) -> Result<String, Failure> {
    let name = Path::new(value)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if PDF_ENGINES.contains(&name) {
        return Ok(value.to_owned());
    }
    Err(failure::option(format!(
        "Argument of --pdf-engine must be one of {}",
        PDF_ENGINES.join(", ")
    )))
}

/// The options that an engine may get: others can run programs or write files.
pub(crate) fn parse_pdf_engine_option(value: &str) -> Result<PdfEngineOption, Failure> {
    match value {
        "-file-line-error" => Ok(PdfEngineOption::FileLineError),
        "-synctex=0" => Ok(PdfEngineOption::Synctex(false)),
        "-synctex=1" => Ok(PdfEngineOption::Synctex(true)),
        _ => Err(failure::option(format!(
            "unsupported --pdf-engine-opt {value:?}; allowed options are -file-line-error, -synctex=0, and -synctex=1"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::{Cli, LineEnding, Verbosity, parse_args, parse_pdf_engine_option};
    use crate::failure::Failure;
    use folio_formats::MetaValue;
    use folio_formats::registry::{EmailObfuscation, MathMethod, TopLevelDivision};
    use serde_json::json;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn parse(args: &[&str]) -> Result<Cli, Failure> {
        parse_args(args.iter().map(OsString::from))
    }

    fn message(args: &[&str]) -> String {
        let failure = parse(args).err().expect("the arguments are wrong");
        assert_eq!(failure.status, 6, "{args:?}");
        failure.message
    }

    #[test]
    fn values_follow_or_are_attached() {
        let cli = parse(&["-tlatex", "--fro", "rst", "-so", "out", "a", "--", "-b"]).unwrap();
        assert_eq!(cli.to.as_deref(), Some("latex"));
        assert_eq!(cli.from.as_deref(), Some("rst"));
        assert!(cli.standalone);
        assert_eq!(cli.output, Some(PathBuf::from("out")));
        assert_eq!(cli.inputs, [PathBuf::from("a"), PathBuf::from("-b")]);
        assert!(parse(&["-sN"]).unwrap().number_sections);
        assert!(!parse(&["-sfalse"]).unwrap().standalone);
        assert!(
            !parse(&["-N", "--number-sections=FALSE"])
                .unwrap()
                .number_sections
        );
    }

    #[test]
    fn wrong_options_are_named() {
        assert!(message(&["--f=html"]).contains("ambiguous"));
        assert!(message(&["--nonesuch"]).contains("--nonesuch"));
        assert!(message(&["-Z"]).contains("-Z"));
        assert!(message(&["-o"]).contains("requires an argument FILE"));
        assert!(message(&["--citeproc=true"]).contains("doesn't allow"));
        assert!(message(&["-s=true"]).contains("--standalone"));
        for wrong in [
            "--columns=0",
            "--wrap=other",
            "--toc-depth=0",
            "--toc-depth=7",
            "--slide-level=7",
            "--split-level=0",
            "--base-header-level=0",
            "--number-offset=1,x",
            "--number-offset=+1",
            "--columns=+5",
            "--math-method=nonesuch",
            "--ipynb-output=nonesuch",
            "--email-obfuscation=rot13",
            "--html-q-tags=maybe",
            "--top-level-division=nonesuch",
            "--pdf-engine=nonesuch",
            "--pdf-engine=XELATEX",
            "--pdf-engine=/bin/Pdflatex.exe",
            "--variable-json=a:[1",
        ] {
            message(&[wrong]);
        }
    }

    #[test]
    fn filters_and_lua_are_refused() {
        for args in [["-F", "x"], ["-L", "x.lua"]] {
            let failure = parse(&args).err().expect("filters are refused");
            assert_eq!(failure.status, 83);
            assert!(failure.message.contains("does not support filters"));
        }
    }

    #[test]
    fn repeated_keys_make_lists() {
        let cli = parse(&["-M", "a=A", "-Ma:B", "-M", "a", "-Mb=True", "-Mc=tRUE"]).unwrap();
        assert_eq!(
            cli.metadata["a"],
            MetaValue::List(vec![
                MetaValue::String("A".into()),
                MetaValue::String("B".into()),
                MetaValue::Bool(true),
            ])
        );
        assert_eq!(cli.metadata["b"], MetaValue::Bool(true));
        assert_eq!(cli.metadata["c"], MetaValue::String("tRUE".into()));
        let cli = parse(&["-Vx=1", "-Vx", "--variable-json=x:{\"y\":2}"]).unwrap();
        assert_eq!(cli.variables["x"], json!({ "y": 2 }));
        let cli = parse(&["--variable-json=x=1", "-Vx=2", "-Vx"]).unwrap();
        assert_eq!(cli.variables["x"], json!([1, "2", "true"]));
    }

    #[test]
    fn the_last_of_several_settings_wins() {
        let cli = parse(&[
            "-thtml",
            "-trst",
            "--mathml",
            "--katex=u",
            "--verbose",
            "--quiet",
        ])
        .unwrap();
        assert_eq!(cli.to.as_deref(), Some("rst"));
        assert_eq!(cli.math_method, Some(MathMethod::Katex { url: "u".into() }));
        assert_eq!(cli.verbosity, Verbosity::Error);
    }

    #[test]
    fn values_have_their_types() {
        let cli = parse(&[
            "--number-offset=-2,4",
            "--top-level-division=chapter",
            "--base-header-level=2",
            "--listings",
            "--eol=crlf",
            "--pdf-engine-opt=-synctex=1",
            "--indented-code-classes=a, b c",
            "--title-prefix=T",
            "--id-prefix",
            "x-",
            "--email-obfuscation=references",
            "--html-q-tags",
        ])
        .unwrap();
        assert_eq!(cli.number_offset, Some(vec![-2, 4]));
        assert!(cli.number_sections);
        assert_eq!(cli.top_level_division, Some(TopLevelDivision::Chapter));
        assert_eq!(cli.shift_heading_level_by, Some(1));
        assert_eq!(cli.syntax_highlighting.as_deref(), Some("idiomatic"));
        assert_eq!(cli.line_ending, LineEnding::CrLf);
        assert_eq!(cli.pdf_engine_options, ["-synctex=1"]);
        assert!(parse_pdf_engine_option("-synctex=1").is_ok());
        assert!(parse_pdf_engine_option("-shell-escape").is_err());
        assert_eq!(cli.indented_code_classes, ["a", "b", "c"]);
        assert_eq!(cli.identifier_prefix, "x-");
        assert_eq!(cli.email_obfuscation, EmailObfuscation::References);
        assert!(cli.html_q_tags);
        assert!(cli.standalone);
    }

    #[test]
    fn later_resource_paths_are_searched_first() {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let first = format!("--resource-path=a{separator}b");
        let cli = parse(&[&first, "--resource-path=c"]).unwrap();
        assert_eq!(
            cli.resource_paths,
            Some(["c", "a", "b"].map(PathBuf::from).to_vec())
        );
    }
}
