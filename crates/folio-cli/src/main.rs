mod book;
mod defaults;
mod page;

use base64::Engine;
use folio_core::model::{Attr, Block, DiagnosticCode, Inline, MetaValue};
use folio_core::resource::{ResolvedResource, ResourceQuotas};
use folio_formats::registry::{
    ArtifactSink, Direction, FormatOptions, FormatRegistry, IpynbOutput, MathMethod, OutputKind,
    PdfEngineOption, SyntaxHighlighting, TopLevelDivision, TrackChanges,
};
use folio_formats::{ConversionContext, ResourceOptions};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn read_reference_document(path: &Path) -> Result<Vec<u8>, String> {
    read_local_file(path, "reference document")
}

fn read_local_file(path: &Path, kind: &str) -> Result<Vec<u8>, String> {
    let mut file = File::open(path)
        .map_err(|error| format!("cannot open {kind} {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {kind} {}: {error}", path.display()))?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!(
            "{kind} {} exceeds the {MAX_INPUT_BYTES}-byte input limit",
            path.display()
        ));
    }
    Ok(bytes)
}

fn parse_track_changes(value: &str) -> Result<TrackChanges, String> {
    match value {
        "accept" => Ok(TrackChanges::Accept),
        "reject" => Ok(TrackChanges::Reject),
        "all" => Ok(TrackChanges::All),
        _ => Err(format!(
            "invalid --track-changes value {value:?}; expected accept, reject, or all"
        )),
    }
}

struct Cli {
    input: Option<PathBuf>,
    from: Option<String>,
    to: Option<String>,
    output: Option<PathBuf>,
    standalone: bool,
    table_of_contents: bool,
    toc_depth: Option<usize>,
    slide_level: Option<u8>,
    citeproc: bool,
    csl: Option<PathBuf>,
    bibliographies: Vec<PathBuf>,
    wrap: Option<folio_formats::writer::WrapMode>,
    columns: Option<usize>,
    tab_stop: Option<usize>,
    preserve_tabs: Option<bool>,
    ipynb_output: Option<IpynbOutput>,
    math_method: Option<MathMethod>,
    deprecated_math_modes: Vec<&'static str>,
    number_sections: bool,
    number_offset: Option<Vec<i64>>,
    section_divs: bool,
    incremental: bool,
    list_of_figures: bool,
    list_of_tables: bool,
    top_level_division: Option<TopLevelDivision>,
    base_header_level: Option<i64>,
    deprecated_base_header_level: bool,
    pdf_engine: Option<String>,
    pdf_engine_options: Vec<PdfEngineOption>,
    shift_heading_level_by: Option<i64>,
    template: Option<PathBuf>,
    reference_doc: Option<PathBuf>,
    track_changes: Option<TrackChanges>,
    data_dir: Option<PathBuf>,
    metadata: Vec<(String, folio_formats::MetaValue)>,
    metadata_files: Vec<PathBuf>,
    variables: Vec<(String, String)>,
    include_before_body: Vec<PathBuf>,
    include_after_body: Vec<PathBuf>,
    language: Option<String>,
    syntax_highlighting: Option<SyntaxHighlighting>,
    deprecated_highlight_style: bool,
    syntax_definition: Vec<PathBuf>,
    defaults: Vec<PathBuf>,
    resource_paths: Vec<PathBuf>,
    extract_media: Option<PathBuf>,
    embed_resources: bool,
    self_contained: bool,
    list: Option<Direction>,
    book: book::BookArguments,
    page: page::PageArguments,
}

/// One entry per option line of `--help`, in display order. A new option adds a line here.
const OPTION_HELP: &[&str] = &[
    "  -f, --from FORMAT       Input format (overrides filename suffix)",
    "  -t, --to FORMAT         Output format (overrides output suffix)",
    "  -o, --output FILE       Output file; '-' means stdout",
    "  -s, --standalone        Produce standalone output where supported",
    "      --toc, --table-of-contents  Include a table of contents",
    "      --toc-depth N        Heading depth for the table of contents (default: 3)",
    "      --slide-level N      Slide heading level for slide-capable writers (0-6)",
    "      --template FILE     Use a custom standalone template",
    "      --reference-doc FILE Use a local reference document when writing ODT, FODT, DOCX or PPTX",
    "      --track-changes MODE DOCX readers apply accept, reject, or all; ODT readers and writers accept a no-op",
    "      --data-dir DIR      Search this Pandoc data directory",
    "      --citeproc          Resolve ordinary citations using an explicit CSL style",
    "      --csl FILE          Local CSL style XML (requires --citeproc)",
    "      --defaults FILE     Load YAML conversion defaults (repeatable)",
    "      --metadata-file FILE Load local YAML metadata (repeatable)",
    "      --resource-path DIR Add an offline resource search path (repeatable)",
    "      --extract-media DIR Extract referenced media and rewrite paths",
    "      --embed-resources    Embed referenced media as data URIs",
    "      --self-contained     Alias for --embed-resources",
    "      --bibliography FILE Load a local bibliography (repeatable; requires --citeproc)",
    "  -M, --metadata KEY[=V] Set a metadata value (repeatable)",
    "  -V, --variable KEY[=V] Set a template variable (repeatable)",
    "  -B, --include-before-body FILE",
    "  -A, --include-after-body FILE",
    "      --lang LANG         Set the template language",
    "      --wrap MODE         Text wrapping: auto, none, or preserve",
    "      --columns N         Text output width (default: 72)",
    "      --tab-stop N        Set tab expansion width for supported input readers",
    "      --preserve-tabs[=true|false] Preserve input tabs for supported readers",
    "      --ipynb-output MODE Select notebook output: best, all, or none",
    "      --math-method MODE[:URL] Select a target-specific math rendering method",
    "      --mathml, --webtex, --katex, --mathjax, --gladtex  Deprecated math method aliases",
    "  -N, --number-sections   Number sections in supported writers",
    "      --section-divs      Wrap HTML sections in section elements",
    "      --top-level-division NAME  Treat level-one headings as section, chapter or part",
    "  -i, --incremental       Reveal list items one at a time in slide output",
    "      --lof, --list-of-figures  Include a list of figures in standalone LaTeX and Beamer",
    "      --lot, --list-of-tables  Include a list of tables in standalone LaTeX and Beamer",
    "      --number-offset N[,N...] Set signed section number offset (enables numbering)",
    "      --base-header-level N Deprecated alias for a heading-level shift",
    "      --pdf-engine NAME   Select a PDF engine for -t pdf (or groff/pdfroff for -t ms)",
    "      --pdf-engine-opt OPT  Allowlisted PDF engine option (repeatable)",
    "      --shift-heading-level-by N  Shift heading levels by N after reading",
    "      --syntax-highlighting MODE|STYLE  Highlight code (default, none, idiomatic, or a built-in style)",
    "      --highlight-style STYLE Deprecated alias for --syntax-highlighting",
    "      --syntax-definition FILE Load local Skylighting XML (StringDetect/DetectChar subset)",
    "      --no-highlight      Disable code highlighting",
    "      --listings          Use idiomatic code rendering where supported",
    "      --list-input-formats",
    "      --list-output-formats",
    "  -h, --help              Print help",
    "  -v, --version           Print version",
];

fn parse_pdf_engine_option(value: &str) -> Result<PdfEngineOption, String> {
    match value {
        "-file-line-error" => Ok(PdfEngineOption::FileLineError),
        "-synctex=0" => Ok(PdfEngineOption::Synctex(false)),
        "-synctex=1" => Ok(PdfEngineOption::Synctex(true)),
        _ => Err(format!(
            "unsupported --pdf-engine-opt {value:?}; allowed options are -file-line-error, -synctex=0, and -synctex=1"
        )),
    }
}

#[derive(Clone, Copy)]
enum SectionSwitch {
    NumberSections,
    SectionDivs,
    Incremental,
    ListOfFigures,
    ListOfTables,
}

/// Match a section or slide switch and its optional `true`/`false` value.
fn section_switch(argument: &str) -> Option<(SectionSwitch, Result<bool, String>)> {
    let (name, value) = match argument.get(..2) {
        Some(short @ ("-N" | "-i")) => {
            let value = &argument[2..];
            (short, (!value.is_empty()).then_some(value))
        }
        _ => match argument.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (argument, None),
        },
    };
    let switch = match name {
        "-N" | "--number-sections" => SectionSwitch::NumberSections,
        "--section-divs" => SectionSwitch::SectionDivs,
        "-i" | "--incremental" => SectionSwitch::Incremental,
        "--lof" | "--list-of-figures" => SectionSwitch::ListOfFigures,
        "--lot" | "--list-of-tables" => SectionSwitch::ListOfTables,
        _ => return None,
    };
    let enabled = match value {
        None | Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(_) => Err(format!("Argument of {name} must be either true or false")),
    };
    Some((switch, enabled))
}

fn parse_top_level_division(value: &str) -> Result<TopLevelDivision, String> {
    match value {
        "default" => Ok(TopLevelDivision::Default),
        "part" => Ok(TopLevelDivision::Part),
        "chapter" => Ok(TopLevelDivision::Chapter),
        "section" => Ok(TopLevelDivision::Section),
        _ => Err(
            "Argument of --top-level-division must be section, chapter, part, or default".into(),
        ),
    }
}

fn parse_base_header_level(value: &str) -> Result<i64, String> {
    value
        .parse::<i64>()
        .ok()
        .filter(|level| *level > 0)
        .ok_or_else(|| "Argument of --base-header-level must be a positive integer".into())
}

fn parse_number_offset(value: &str) -> Result<Vec<i64>, String> {
    value
        .split(',')
        .map(|part| {
            part.parse::<i64>().map_err(|_| {
                format!("invalid --number-offset component {part:?}; expected integers")
            })
        })
        .collect()
}

fn parse_math_method(value: &str) -> Result<MathMethod, String> {
    let (name, url) = match value.split_once(':') {
        Some((name, url)) => (name, url.to_owned()),
        None => (
            value,
            if value == "webtex" {
                "https://latex.codecogs.com/png.latex?".to_owned()
            } else {
                String::new()
            },
        ),
    };
    match name {
        "plain" if url.is_empty() => Ok(MathMethod::Plain),
        "mathml" if url.is_empty() => Ok(MathMethod::MathML),
        "webtex" => Ok(MathMethod::WebTeX { url }),
        "katex" => Ok(MathMethod::Katex { url }),
        "mathjax" => Ok(MathMethod::MathJax { url }),
        "gladtex" => Ok(MathMethod::GladTeX { url }),
        _ => Err(format!(
            "Unknown math-method {name:?}. Expected one of: plain, mathml, webtex, mathjax, katex, gladtex."
        )),
    }
}

fn parse_ipynb_output(value: &str) -> Result<IpynbOutput, String> {
    match value {
        "best" => Ok(IpynbOutput::Best),
        "all" => Ok(IpynbOutput::All),
        "none" => Ok(IpynbOutput::None),
        _ => Err(format!(
            "invalid --ipynb-output value {value:?}; expected best, all, or none"
        )),
    }
}

fn parse_tab_stop(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| "Argument of --tab-stop must be a number greater than 0".into())
}

fn parse_preserve_tabs(value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!(
            "Argument of --preserve-tabs must be true or false, not {value:?}"
        )),
    }
}

fn normalize_tabbed_input(
    input: &[u8],
    tab_stop: Option<usize>,
    format: &str,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let source = std::str::from_utf8(input)
        .map_err(|error| format!("{format} input is not UTF-8: {error}"))?;
    let has_bom = source.starts_with('\u{feff}');
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    // Reader adapters remove a leading BOM themselves. Keep exactly that
    // marker without counting it as a tab column, so a second U+FEFF remains
    // document content.
    let mut result = if has_bom {
        String::from('\u{feff}')
    } else {
        String::new()
    };
    let retained_bom_bytes = result.len();
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        let additional = if let ('\t', Some(stop)) = (ch, tab_stop) {
            stop - column % stop
        } else {
            ch.len_utf8()
        };
        if result
            .len()
            .saturating_sub(retained_bom_bytes)
            .checked_add(additional)
            .is_none_or(|length| length > limit)
        {
            return Err(format!(
                "expanded {format} input exceeds the {limit} byte limit"
            ));
        }
        if ch == '\t' && tab_stop.is_some() {
            result.extend(std::iter::repeat_n(' ', additional));
            column = column
                .checked_add(additional)
                .ok_or("tab column exceeds supported size")?;
        } else {
            result.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column += 1;
            }
        }
    }
    Ok(result.into_bytes())
}

fn usage() -> String {
    format!(
        "folioforge {}\n\nUsage: folioforge [-f FORMAT] [-t FORMAT] [-o FILE] [OPTIONS] [FILE]\n\nOptions:\n{}",
        env!("CARGO_PKG_VERSION"),
        [OPTION_HELP, page::HELP, book::HELP].concat().join("\n")
    )
}

fn arg_value(args: &[OsString], index: &mut usize, option: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .ok_or_else(|| format!("{option} requires a value"))?
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{option} value must be UTF-8"))
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Cli, String> {
    let args: Vec<_> = args.into_iter().collect();
    let mut cli = Cli {
        input: None,
        from: None,
        to: None,
        output: None,
        standalone: false,
        table_of_contents: false,
        toc_depth: None,
        slide_level: None,
        citeproc: false,
        csl: None,
        bibliographies: Vec::new(),
        wrap: None,
        columns: None,
        tab_stop: None,
        preserve_tabs: None,
        ipynb_output: None,
        math_method: None,
        deprecated_math_modes: Vec::new(),
        number_sections: false,
        number_offset: None,
        section_divs: false,
        incremental: false,
        list_of_figures: false,
        list_of_tables: false,
        top_level_division: None,
        base_header_level: None,
        deprecated_base_header_level: false,
        pdf_engine: None,
        pdf_engine_options: Vec::new(),
        shift_heading_level_by: None,
        template: None,
        reference_doc: None,
        track_changes: None,
        data_dir: None,
        metadata: Vec::new(),
        metadata_files: Vec::new(),
        variables: Vec::new(),
        include_before_body: Vec::new(),
        include_after_body: Vec::new(),
        language: None,
        syntax_highlighting: None,
        deprecated_highlight_style: false,
        syntax_definition: Vec::new(),
        defaults: Vec::new(),
        resource_paths: Vec::new(),
        extract_media: None,
        embed_resources: false,
        self_contained: false,
        list: None,
        book: book::BookArguments::default(),
        page: page::PageArguments::default(),
    };
    let mut index = 0;
    let mut positional_only = false;
    while index < args.len() {
        let raw = &args[index];
        if !positional_only && raw == "--" {
            positional_only = true;
        } else if !positional_only && (raw == "-h" || raw == "--help") {
            println!("{}", usage());
            std::process::exit(0);
        } else if !positional_only && (raw == "-v" || raw == "--version") {
            println!("folioforge {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        } else if !positional_only && raw == "--list-input-formats" {
            cli.list = Some(Direction::Input);
        } else if !positional_only && raw == "--list-output-formats" {
            cli.list = Some(Direction::Output);
        } else if !positional_only && (raw == "-f" || raw == "--from") {
            if cli
                .from
                .replace(arg_value(&args, &mut index, "-f")?)
                .is_some()
            {
                return Err("-f/--from may be specified only once".into());
            }
        } else if !positional_only && (raw == "-t" || raw == "--to") {
            if cli
                .to
                .replace(arg_value(&args, &mut index, "-t")?)
                .is_some()
            {
                return Err("-t/--to may be specified only once".into());
            }
        } else if !positional_only && (raw == "-o" || raw == "--output") {
            if cli
                .output
                .replace(PathBuf::from(arg_value(&args, &mut index, "-o")?))
                .is_some()
            {
                return Err("-o/--output may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--from="))
        {
            if cli.from.replace(value.to_owned()).is_some() {
                return Err("-f/--from may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--to="))
        {
            if cli.to.replace(value.to_owned()).is_some() {
                return Err("-t/--to may be specified only once".into());
            }
        } else if !positional_only && (raw == "-s" || raw == "--standalone") {
            cli.standalone = true;
        } else if !positional_only && (raw == "--toc" || raw == "--table-of-contents") {
            cli.table_of_contents = true;
        } else if !positional_only && raw == "--toc-depth" {
            cli.toc_depth = Some(parse_toc_depth(&arg_value(
                &args,
                &mut index,
                "--toc-depth",
            )?)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--toc-depth="))
        {
            cli.toc_depth = Some(parse_toc_depth(value)?);
        } else if !positional_only && raw == "--slide-level" {
            if cli
                .slide_level
                .replace(parse_slide_level(&arg_value(
                    &args,
                    &mut index,
                    "--slide-level",
                )?)?)
                .is_some()
            {
                return Err("--slide-level may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--slide-level="))
        {
            if cli.slide_level.replace(parse_slide_level(value)?).is_some() {
                return Err("--slide-level may be specified only once".into());
            }
        } else if !positional_only && raw == "--citeproc" {
            cli.citeproc = true;
        } else if !positional_only && raw == "--csl" {
            if cli
                .csl
                .replace(PathBuf::from(arg_value(&args, &mut index, "--csl")?))
                .is_some()
            {
                return Err("--csl may be specified only once".into());
            }
        } else if !positional_only && raw == "--bibliography" {
            cli.bibliographies.push(PathBuf::from(arg_value(
                &args,
                &mut index,
                "--bibliography",
            )?));
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--bibliography="))
        {
            cli.bibliographies.push(PathBuf::from(value));
        } else if !positional_only && raw == "--wrap" {
            cli.wrap = Some(parse_wrap_mode(&arg_value(&args, &mut index, "--wrap")?)?);
        } else if !positional_only && raw == "--columns" {
            cli.columns = Some(parse_columns(&arg_value(&args, &mut index, "--columns")?)?);
        } else if !positional_only && raw == "--tab-stop" {
            cli.tab_stop = Some(parse_tab_stop(&arg_value(
                &args,
                &mut index,
                "--tab-stop",
            )?)?);
        } else if !positional_only && (raw == "--preserve-tabs" || raw == "-p") {
            cli.preserve_tabs = Some(true);
        } else if !positional_only && raw == "--ipynb-output" {
            if cli
                .ipynb_output
                .replace(parse_ipynb_output(&arg_value(
                    &args,
                    &mut index,
                    "--ipynb-output",
                )?)?)
                .is_some()
            {
                return Err("--ipynb-output may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--ipynb-output="))
        {
            if cli
                .ipynb_output
                .replace(parse_ipynb_output(value)?)
                .is_some()
            {
                return Err("--ipynb-output may be specified only once".into());
            }
        } else if !positional_only
            && let Some((option, enabled)) = raw.to_str().and_then(section_switch)
        {
            let enabled = enabled?;
            match option {
                SectionSwitch::NumberSections => cli.number_sections = enabled,
                SectionSwitch::SectionDivs => cli.section_divs = enabled,
                SectionSwitch::Incremental => cli.incremental = enabled,
                SectionSwitch::ListOfFigures => cli.list_of_figures = enabled,
                SectionSwitch::ListOfTables => cli.list_of_tables = enabled,
            }
        } else if !positional_only && raw == "--top-level-division" {
            let division =
                parse_top_level_division(&arg_value(&args, &mut index, "--top-level-division")?)?;
            if cli.top_level_division.replace(division).is_some() {
                return Err("--top-level-division may be specified only once".into());
            }
        } else if !positional_only && raw == "--base-header-level" {
            let level =
                parse_base_header_level(&arg_value(&args, &mut index, "--base-header-level")?)?;
            if cli.base_header_level.replace(level).is_some() {
                return Err("--base-header-level may be specified only once".into());
            }
            cli.deprecated_base_header_level = true;
        } else if !positional_only && raw == "--number-offset" {
            if cli
                .number_offset
                .replace(parse_number_offset(&arg_value(
                    &args,
                    &mut index,
                    "--number-offset",
                )?)?)
                .is_some()
            {
                return Err("--number-offset may be specified only once".into());
            }
        } else if !positional_only && raw == "--mathml" {
            cli.math_method = Some(MathMethod::MathML);
            cli.deprecated_math_modes.push("--mathml");
        } else if !positional_only && raw == "--math-method" {
            cli.math_method = Some(parse_math_method(&arg_value(
                &args,
                &mut index,
                "--math-method",
            )?)?);
        } else if !positional_only
            && matches!(
                raw.to_str(),
                Some("--webtex" | "--katex" | "--mathjax" | "--gladtex")
            )
        {
            let option = raw.to_string_lossy().into_owned();
            let method = option.trim_start_matches("--");
            let value = match method {
                "webtex" => "webtex:https://latex.codecogs.com/png.latex?".to_owned(),
                "katex" => "katex".to_owned(),
                "mathjax" => "mathjax".to_owned(),
                _ => "gladtex".to_owned(),
            };
            cli.math_method = Some(parse_math_method(&value)?);
            cli.deprecated_math_modes.push(if method == "webtex" {
                "--webtex"
            } else if method == "katex" {
                "--katex"
            } else if method == "mathjax" {
                "--mathjax"
            } else {
                "--gladtex"
            });
        } else if !positional_only && raw == "--pdf-engine" {
            let value = arg_value(&args, &mut index, "--pdf-engine")?;
            if cli.pdf_engine.replace(value).is_some() {
                return Err("--pdf-engine may be specified only once".into());
            }
        } else if !positional_only && raw == "--pdf-engine-opt" {
            let value = arg_value(&args, &mut index, "--pdf-engine-opt")?;
            cli.pdf_engine_options
                .push(parse_pdf_engine_option(&value)?);
        } else if !positional_only && raw == "--shift-heading-level-by" {
            if cli
                .shift_heading_level_by
                .replace(parse_heading_shift(&arg_value(
                    &args,
                    &mut index,
                    "--shift-heading-level-by",
                )?)?)
                .is_some()
            {
                return Err("--shift-heading-level-by may be specified only once".into());
            }
        } else if !positional_only && (raw == "--syntax-highlighting" || raw == "--highlight-style")
        {
            let option = raw.to_string_lossy();
            let value = arg_value(&args, &mut index, &option)?;
            let mode = if option == "--highlight-style" {
                cli.deprecated_highlight_style = true;
                parse_highlight_style(&value)?
            } else {
                parse_syntax_highlighting(&value)?
            };
            if cli.syntax_highlighting.replace(mode).is_some() {
                return Err(
                    "--highlight-style/--syntax-highlighting may be specified only once".into(),
                );
            }
        } else if !positional_only && raw == "--syntax-definition" {
            push_syntax_definition(
                &mut cli.syntax_definition,
                PathBuf::from(arg_value(&args, &mut index, "--syntax-definition")?),
            )?;
        } else if !positional_only && raw == "--no-highlight" {
            if cli
                .syntax_highlighting
                .replace(SyntaxHighlighting::None)
                .is_some()
            {
                return Err(
                    "--syntax-highlighting/--no-highlight may be specified only once".into(),
                );
            }
        } else if !positional_only && raw == "--listings" {
            if cli
                .syntax_highlighting
                .replace(SyntaxHighlighting::Idiomatic)
                .is_some()
            {
                return Err("--listings/--syntax-highlighting may be specified only once".into());
            }
        } else if !positional_only && raw == "--defaults" {
            cli.defaults
                .push(PathBuf::from(arg_value(&args, &mut index, "--defaults")?));
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--defaults="))
        {
            cli.defaults.push(PathBuf::from(value));
        } else if !positional_only && raw == "--resource-path" {
            let value = arg_value(&args, &mut index, "--resource-path")?;
            cli.resource_paths.extend(parse_resource_paths(&value)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--resource-path="))
        {
            cli.resource_paths.extend(parse_resource_paths(value)?);
        } else if !positional_only && raw == "--extract-media" {
            if cli
                .extract_media
                .replace(PathBuf::from(arg_value(
                    &args,
                    &mut index,
                    "--extract-media",
                )?))
                .is_some()
            {
                return Err("--extract-media may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--extract-media="))
        {
            if cli.extract_media.replace(PathBuf::from(value)).is_some() {
                return Err("--extract-media may be specified only once".into());
            }
        } else if !positional_only && raw == "--embed-resources" {
            cli.embed_resources = true;
        } else if !positional_only && raw == "--self-contained" {
            cli.embed_resources = true;
            cli.standalone = true;
            cli.self_contained = true;
        } else if !positional_only && raw == "--track-changes" {
            let value = parse_track_changes(&arg_value(&args, &mut index, "--track-changes")?)?;
            if cli.track_changes.replace(value).is_some() {
                return Err("--track-changes may be specified only once".into());
            }
        } else if !positional_only
            && (cli.book.parse(&args, &mut index)? || cli.page.parse(&args, &mut index)?)
        {
        } else if !positional_only && raw == "--reference-doc" {
            if cli
                .reference_doc
                .replace(PathBuf::from(arg_value(
                    &args,
                    &mut index,
                    "--reference-doc",
                )?))
                .is_some()
            {
                return Err("--reference-doc may be specified only once".into());
            }
        } else if !positional_only && raw == "--template" {
            if cli
                .template
                .replace(PathBuf::from(arg_value(&args, &mut index, "--template")?))
                .is_some()
            {
                return Err("--template may be specified only once".into());
            }
        } else if !positional_only && raw == "--data-dir" {
            if cli
                .data_dir
                .replace(PathBuf::from(arg_value(&args, &mut index, "--data-dir")?))
                .is_some()
            {
                return Err("--data-dir may be specified only once".into());
            }
        } else if !positional_only && (raw == "-V" || raw == "--variable") {
            cli.variables.push(parse_variable(&arg_value(
                &args,
                &mut index,
                "--variable",
            )?)?);
        } else if !positional_only && (raw == "-M" || raw == "--metadata") {
            cli.metadata.push(parse_metadata(&arg_value(
                &args,
                &mut index,
                "--metadata",
            )?)?);
        } else if !positional_only && raw == "--metadata-file" {
            cli.metadata_files.push(PathBuf::from(arg_value(
                &args,
                &mut index,
                "--metadata-file",
            )?));
        } else if !positional_only && (raw == "-B" || raw == "--include-before-body") {
            cli.include_before_body.push(PathBuf::from(arg_value(
                &args,
                &mut index,
                "--include-before-body",
            )?));
        } else if !positional_only && (raw == "-A" || raw == "--include-after-body") {
            cli.include_after_body.push(PathBuf::from(arg_value(
                &args,
                &mut index,
                "--include-after-body",
            )?));
        } else if !positional_only && raw == "--lang" {
            if cli
                .language
                .replace(arg_value(&args, &mut index, "--lang")?)
                .is_some()
            {
                return Err("--lang may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--output="))
        {
            if cli.output.replace(PathBuf::from(value)).is_some() {
                return Err("-o/--output may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--wrap="))
        {
            cli.wrap = Some(parse_wrap_mode(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--columns="))
        {
            cli.columns = Some(parse_columns(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--tab-stop="))
        {
            cli.tab_stop = Some(parse_tab_stop(value)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--preserve-tabs="))
        {
            cli.preserve_tabs = Some(parse_preserve_tabs(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("-p"))
        {
            let value = value.strip_prefix('=').unwrap_or(value);
            cli.preserve_tabs = Some(parse_preserve_tabs(value)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--top-level-division="))
        {
            if cli
                .top_level_division
                .replace(parse_top_level_division(value)?)
                .is_some()
            {
                return Err("--top-level-division may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--base-header-level="))
        {
            if cli
                .base_header_level
                .replace(parse_base_header_level(value)?)
                .is_some()
            {
                return Err("--base-header-level may be specified only once".into());
            }
            cli.deprecated_base_header_level = true;
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--number-offset="))
        {
            if cli
                .number_offset
                .replace(parse_number_offset(value)?)
                .is_some()
            {
                return Err("--number-offset may be specified only once".into());
            }
        } else if !positional_only
            && let Some((method, url)) = raw.to_str().and_then(|arg| {
                ["--webtex=", "--katex=", "--mathjax=", "--gladtex="]
                    .iter()
                    .find_map(|prefix| {
                        arg.strip_prefix(prefix)
                            .map(|url| (prefix.trim_end_matches('='), url))
                    })
            })
        {
            let name = method.trim_start_matches("--");
            cli.math_method = Some(parse_math_method(&format!("{name}:{url}"))?);
            cli.deprecated_math_modes.push(if name == "webtex" {
                "--webtex"
            } else if name == "katex" {
                "--katex"
            } else if name == "mathjax" {
                "--mathjax"
            } else {
                "--gladtex"
            });
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--math-method="))
        {
            cli.math_method = Some(parse_math_method(value)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--pdf-engine="))
        {
            if cli.pdf_engine.replace(value.to_owned()).is_some() {
                return Err("--pdf-engine may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--pdf-engine-opt="))
        {
            cli.pdf_engine_options.push(parse_pdf_engine_option(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--csl="))
        {
            if cli.csl.replace(PathBuf::from(value)).is_some() {
                return Err("--csl may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--shift-heading-level-by="))
        {
            if cli
                .shift_heading_level_by
                .replace(parse_heading_shift(value)?)
                .is_some()
            {
                return Err("--shift-heading-level-by may be specified only once".into());
            }
        } else if !positional_only
            && let Some((style_option, value)) = raw.to_str().and_then(|arg| {
                arg.strip_prefix("--highlight-style=")
                    .map(|value| (true, value))
                    .or_else(|| {
                        arg.strip_prefix("--syntax-highlighting=")
                            .map(|value| (false, value))
                    })
            })
        {
            let mode = if style_option {
                cli.deprecated_highlight_style = true;
                parse_highlight_style(value)?
            } else {
                parse_syntax_highlighting(value)?
            };
            if cli.syntax_highlighting.replace(mode).is_some() {
                return Err(
                    "--highlight-style/--syntax-highlighting may be specified only once".into(),
                );
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--syntax-definition="))
        {
            push_syntax_definition(&mut cli.syntax_definition, PathBuf::from(value))?;
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--track-changes="))
        {
            let value = parse_track_changes(value)?;
            if cli.track_changes.replace(value).is_some() {
                return Err("--track-changes may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--reference-doc="))
        {
            if cli.reference_doc.replace(PathBuf::from(value)).is_some() {
                return Err("--reference-doc may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--template="))
        {
            if cli.template.replace(PathBuf::from(value)).is_some() {
                return Err("--template may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--data-dir="))
        {
            if cli.data_dir.replace(PathBuf::from(value)).is_some() {
                return Err("--data-dir may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--variable="))
        {
            cli.variables.push(parse_variable(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--metadata="))
        {
            cli.metadata.push(parse_metadata(value)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--metadata-file="))
        {
            cli.metadata_files.push(PathBuf::from(value));
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--lang="))
        {
            if cli.language.replace(value.to_owned()).is_some() {
                return Err("--lang may be specified only once".into());
            }
        } else if !positional_only && raw.to_string_lossy().starts_with('-') && raw != "-" {
            return Err(format!("unknown option {:?}", raw));
        } else if cli.input.replace(PathBuf::from(raw)).is_some() {
            return Err("only one input file may be specified".into());
        }
        index += 1;
    }
    if cli.list.is_some()
        && (cli.input.is_some()
            || cli.from.is_some()
            || cli.to.is_some()
            || cli.output.is_some()
            || cli.standalone
            || cli.table_of_contents
            || cli.toc_depth.is_some()
            || cli.slide_level.is_some()
            || cli.citeproc
            || cli.csl.is_some()
            || !cli.bibliographies.is_empty()
            || cli.wrap.is_some()
            || cli.columns.is_some()
            || cli.math_method.is_some()
            || cli.pdf_engine.is_some()
            || !cli.pdf_engine_options.is_empty()
            || cli.shift_heading_level_by.is_some()
            || cli.template.is_some()
            || cli.data_dir.is_some()
            || !cli.metadata.is_empty()
            || !cli.metadata_files.is_empty()
            || !cli.variables.is_empty()
            || !cli.include_before_body.is_empty()
            || !cli.include_after_body.is_empty()
            || cli.language.is_some()
            || cli.syntax_highlighting.is_some()
            || !cli.syntax_definition.is_empty()
            || !cli.resource_paths.is_empty()
            || cli.extract_media.is_some()
            || cli.embed_resources
            || cli.self_contained)
    {
        return Err("--list-* cannot be combined with a conversion".into());
    }
    if cli.citeproc != cli.csl.is_some() {
        return Err("--citeproc and --csl FILE must be used together".into());
    }
    if !cli.bibliographies.is_empty() && !cli.citeproc {
        return Err("--bibliography requires --citeproc and --csl FILE".into());
    }
    Ok(cli)
}

fn push_syntax_definition(paths: &mut Vec<PathBuf>, path: PathBuf) -> Result<(), String> {
    if paths.len() >= folio_formats::highlight::MAX_SYNTAX_DEFINITIONS {
        return Err(format!(
            "--syntax-definition supports at most {} files",
            folio_formats::highlight::MAX_SYNTAX_DEFINITIONS
        ));
    }
    paths.push(path);
    Ok(())
}

fn supports_highlighting_options(writer: &str) -> bool {
    matches!(
        writer,
        "html"
            | "html4"
            | "html5"
            | "latex"
            | "dzslides"
            | "revealjs"
            | "s5"
            | "slideous"
            | "slidy"
            | "docx"
            | "pptx"
            | "opendocument"
            | "odt"
            | "fodt"
            | "epub"
            | "epub2"
            | "epub3"
            | "chunkedhtml"
    )
}

fn load_syntax_definition(
    path: &Path,
) -> Result<folio_formats::highlight::CustomSyntaxDefinition, String> {
    const MAX_BYTES: u64 = 256 * 1024;
    let metadata = fs::metadata(path).map_err(|error| {
        format!(
            "failed inspecting syntax definition {}: {error}",
            path.display()
        )
    })?;
    if !metadata.is_file() {
        return Err(format!(
            "syntax definition {} is not a regular local file",
            path.display()
        ));
    }
    let file = File::open(path).map_err(|error| {
        format!(
            "failed opening syntax definition {}: {error}",
            path.display()
        )
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            format!(
                "failed reading syntax definition {}: {error}",
                path.display()
            )
        })?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("syntax definition exceeds the 262144 byte limit".into());
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| "syntax definition must be valid UTF-8".to_owned())?;
    folio_formats::highlight::parse_custom_syntax(source)
}

fn parse_resource_paths(value: &str) -> Result<Vec<PathBuf>, String> {
    if value.is_empty() {
        return Err("--resource-path requires at least one path".into());
    }
    let paths = env::split_paths(std::ffi::OsStr::new(value)).collect::<Vec<_>>();
    if paths.is_empty() || paths.iter().any(|path| path.as_os_str().is_empty()) {
        return Err("--resource-path contains an empty path".into());
    }
    Ok(paths)
}

fn parse_wrap_mode(value: &str) -> Result<folio_formats::writer::WrapMode, String> {
    match value {
        "auto" => Ok(folio_formats::writer::WrapMode::Auto),
        "none" => Ok(folio_formats::writer::WrapMode::None),
        "preserve" => Ok(folio_formats::writer::WrapMode::Preserve),
        _ => Err(format!(
            "invalid --wrap mode {value:?}; expected auto, none, or preserve"
        )),
    }
}

fn parse_highlight_style(value: &str) -> Result<SyntaxHighlighting, String> {
    match parse_syntax_highlighting(value)? {
        mode @ (SyntaxHighlighting::Default
        | SyntaxHighlighting::None
        | SyntaxHighlighting::Style(_)) => Ok(mode),
        _ => Err(format!(
            "unsupported --highlight-style {value:?}; expected default or a built-in style"
        )),
    }
}

fn parse_syntax_highlighting(value: &str) -> Result<SyntaxHighlighting, String> {
    match value.to_ascii_lowercase().as_str() {
        "default" => Ok(SyntaxHighlighting::Default),
        "none" => Ok(SyntaxHighlighting::None),
        "idiomatic" => Ok(SyntaxHighlighting::Idiomatic),
        style if folio_formats::highlight::is_supported_style(style) => {
            Ok(SyntaxHighlighting::Style(style.to_owned()))
        }
        _ => Err(format!(
            "unsupported syntax-highlighting mode or built-in style {value:?}"
        )),
    }
}

fn parse_columns(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|columns| *columns > 0)
        .ok_or_else(|| "--columns must be a positive integer".to_owned())
}

fn parse_slide_level(value: &str) -> Result<u8, String> {
    let level = value
        .parse::<u8>()
        .map_err(|_| "Argument of --slide-level must be a number between 0 and 6".to_owned())?;
    if level > 6 {
        return Err("Argument of --slide-level must be a number between 0 and 6".into());
    }
    Ok(level)
}

fn parse_toc_depth(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|depth| *depth > 0)
        .ok_or_else(|| "--toc-depth must be a positive integer".to_owned())
}

fn parse_heading_shift(value: &str) -> Result<i64, String> {
    value
        .parse::<i64>()
        .map_err(|_| "--shift-heading-level-by must be a signed 64-bit integer".to_owned())
}

fn parse_assignment<'a>(
    value: &'a str,
    option: &str,
) -> Result<(&'a str, Option<&'a str>), String> {
    let (key, value) = value
        .split_once('=')
        .map_or((value, None), |(key, value)| (key, Some(value)));
    if key.is_empty() {
        return Err(format!("{option} requires a non-empty key"));
    }
    Ok((key, value))
}

fn parse_variable(value: &str) -> Result<(String, String), String> {
    let (key, value) = parse_assignment(value, "--variable")?;
    Ok((key.to_owned(), value.unwrap_or_default().to_owned()))
}

fn parse_metadata(value: &str) -> Result<(String, folio_formats::MetaValue), String> {
    use folio_formats::MetaValue;
    let (key, value) = parse_assignment(value, "--metadata")?;
    let value = match value {
        None => MetaValue::Bool(true),
        Some(value) if value.eq_ignore_ascii_case("true") => MetaValue::Bool(true),
        Some(value) if value.eq_ignore_ascii_case("false") => MetaValue::Bool(false),
        Some(value) => MetaValue::String(value.to_owned()),
    };
    Ok((key.to_owned(), value))
}

fn parse_format_spec(
    requested: &str,
    direction: Direction,
    registry: &FormatRegistry,
) -> Result<(String, FormatOptions), String> {
    let mut pieces = requested.split(['+', '-']);
    let base = pieces.next().unwrap_or_default();
    if base.is_empty() {
        return Err(format!(
            "invalid {direction} format specification {requested:?}"
        ));
    }
    let canonical = registry
        .canonical_name(direction, base)
        .ok_or_else(|| format!("no {direction} adapter is registered for {base:?}"))?;
    let mut options = FormatOptions::default();
    let mut previous = base.len();
    for extension in pieces {
        if extension.is_empty() {
            return Err(format!(
                "empty extension in format specification {requested:?}"
            ));
        }
        let delimiter = requested.as_bytes()[previous];
        options
            .extensions
            .push(folio_formats::registry::ExtensionOverride {
                name: extension.to_owned(),
                enabled: delimiter == b'+',
            });
        previous += 1 + extension.len();
    }
    registry
        .validate_options(direction, canonical, &options)
        .map_err(|error| error.to_string())?;
    Ok((canonical.to_owned(), options))
}

fn suffix_format(path: &Path, direction: Direction, registry: &FormatRegistry) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    registry
        .canonical_name(direction, &extension)
        .map(str::to_owned)
}

fn input_base(input: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = input.filter(|path| path.as_os_str() != "-") {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            return Ok(parent.to_owned());
        }
    }
    env::current_dir().map_err(|error| format!("cannot determine current directory: {error}"))
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed reading input: {error}"))?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!("input exceeds the {} byte limit", MAX_INPUT_BYTES));
    }
    Ok(bytes)
}

fn validate_stdout_kind(kind: OutputKind, is_terminal: bool) -> Result<(), String> {
    if kind == OutputKind::Binary && is_terminal {
        Err("refusing to write binary output to a terminal".into())
    } else {
        Ok(())
    }
}

fn read_input(input: Option<&Path>) -> Result<Vec<u8>, String> {
    match input {
        Some(path) if path.as_os_str() != "-" => File::open(path)
            .map_err(|error| format!("cannot open input {}: {error}", path.display()))
            .and_then(read_bounded),
        Some(_) | None if !io::stdin().is_terminal() => read_bounded(io::stdin().lock()),
        Some(_) | None => Err("stdin is a terminal; provide an input file or pipe bytes".into()),
    }
}

fn bibliography_format(path: &Path) -> Result<&'static str, String> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("bib" | "bibtex") => Ok("bibtex"),
        Some("biblatex") => Ok("biblatex"),
        Some("json" | "yaml" | "yml") => Ok("csljson"),
        Some("ris") => Ok("ris"),
        _ => Err(format!(
            "unsupported bibliography format for {}; expected .bib, .bibtex, .biblatex, .json, .yaml, .yml, or .ris",
            path.display()
        )),
    }
}

fn load_bibliographies(
    paths: &[PathBuf],
    registry: &FormatRegistry,
    document: &mut folio_core::model::Document,
    context: &mut ConversionContext,
) -> Result<(), String> {
    use folio_formats::MetaValue;

    let base = context.input_base().to_path_buf();
    let mut external_references = Vec::new();
    // Pandoc gives a duplicate key from a later bibliography file precedence.
    // citeproc retains the first item for each id, so visit files in reverse.
    for path in paths.iter().rev() {
        let format = bibliography_format(path)?;
        let (resolved, bytes) = context
            .read_source_file(&base, path)
            .map_err(|error| format!("bibliography {}: {error}", path.display()))?;
        let normalized_bytes = if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        ) {
            let value: serde_json::Value = serde_yaml::from_slice(&bytes).map_err(|error| {
                format!("bibliography {}: invalid YAML: {error}", resolved.display())
            })?;
            serde_json::to_vec(&value).map_err(|error| {
                format!(
                    "bibliography {}: invalid CSL YAML: {error}",
                    resolved.display()
                )
            })?
        } else {
            bytes
        };
        let reader = registry.reader(format).map_err(|error| error.to_string())?;
        let parsed = reader
            .read(&normalized_bytes, &FormatOptions::default(), context)
            .map_err(|error| format!("bibliography {}: {error}", resolved.display()))?;
        if let Some(MetaValue::List(references)) = parsed.metadata.get("references") {
            external_references.extend(references.iter().cloned());
        }
    }
    if !external_references.is_empty() {
        let mut references = match document.metadata.get("references") {
            Some(MetaValue::List(references)) => references.clone(),
            _ => Vec::new(),
        };
        references.extend(external_references);
        document
            .metadata
            .insert("references".into(), MetaValue::List(references));
    }
    Ok(())
}

struct StagedOutputSink {
    destination: PathBuf,
    staging_dir: PathBuf,
    main_path: PathBuf,
    main_file: Option<File>,
    named: std::collections::BTreeSet<String>,
    archive: bool,
    committed: bool,
}

impl StagedOutputSink {
    fn new(path: &Path, format: &str) -> Result<Self, String> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_name()
            .ok_or_else(|| format!("invalid output path {}", path.display()))?;
        for _ in 0..100 {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let mut temp_name = name.to_os_string();
            temp_name.push(format!(
                ".folioforge.{}.{}.tmpdir",
                std::process::id(),
                sequence
            ));
            let staging_dir = parent.join(temp_name);
            match fs::create_dir(&staging_dir) {
                Ok(()) => {
                    let main_path = staging_dir.join(format!("index.{format}"));
                    let main_file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&main_path)
                        .map_err(|error| {
                            let _ = fs::remove_dir_all(&staging_dir);
                            format!("cannot create staged output: {error}")
                        })?;
                    return Ok(Self {
                        destination: path.to_owned(),
                        staging_dir,
                        main_path,
                        main_file: Some(main_file),
                        named: std::collections::BTreeSet::new(),
                        archive: path
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
                        committed: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot stage output beside {}: {error}",
                        path.display()
                    ));
                }
            }
        }
        Err("could not allocate a temporary output directory".to_owned())
    }

    fn commit(mut self) -> Result<(), String> {
        self.main_file
            .as_mut()
            .expect("uncommitted output owns a file")
            .flush()
            .map_err(|error| format!("failed writing output: {error}"))?;
        drop(self.main_file.take());
        if self.named.is_empty() {
            fs::rename(&self.main_path, &self.destination).map_err(|error| {
                format!(
                    "cannot install output {}: {error}",
                    self.destination.display()
                )
            })?;
            self.committed = true;
            let _ = fs::remove_dir(&self.staging_dir);
        } else if self.archive {
            let archive_path = self.staging_dir.join("bundle.zip");
            let archive = File::create(&archive_path)
                .map_err(|error| format!("cannot create staged bundle archive: {error}"))?;
            let mut zip = zip::ZipWriter::new(archive);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            let mut entries = vec![(
                format!(
                    "index.{}",
                    self.main_path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or("bin")
                ),
                self.main_path.clone(),
            )];
            entries.extend(
                self.named
                    .iter()
                    .map(|name| (name.clone(), self.staging_dir.join(name))),
            );
            for (name, path) in entries {
                zip.start_file(name, options)
                    .map_err(|error| format!("cannot package bundle entry: {error}"))?;
                let mut file = File::open(path)
                    .map_err(|error| format!("cannot read staged bundle entry: {error}"))?;
                io::copy(&mut file, &mut zip)
                    .map_err(|error| format!("cannot package bundle entry: {error}"))?;
            }
            zip.finish()
                .map_err(|error| format!("cannot finish bundle archive: {error}"))?;
            if fs::symlink_metadata(&self.destination).is_ok() {
                return Err(format!(
                    "bundle destination already exists: {}",
                    self.destination.display()
                ));
            }
            fs::hard_link(&archive_path, &self.destination).map_err(|error| {
                format!(
                    "cannot install bundle archive {}: {error}",
                    self.destination.display()
                )
            })?;
            let _ = fs::remove_dir_all(&self.staging_dir);
        } else {
            if fs::symlink_metadata(&self.destination).is_ok() {
                return Err(format!(
                    "bundle destination already exists: {}",
                    self.destination.display()
                ));
            }
            fs::rename(&self.staging_dir, &self.destination).map_err(|error| {
                format!(
                    "cannot install bundle {}: {error}",
                    self.destination.display()
                )
            })?;
        }
        self.committed = true;
        Ok(())
    }
}

impl ArtifactSink for StagedOutputSink {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.main_file
            .as_mut()
            .expect("uncommitted output owns a file")
            .write_all(bytes)
    }

    fn write_named(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let relative = Path::new(name);
        if name.is_empty()
            || name.contains('\\')
            || (name.as_bytes().get(1) == Some(&b':')
                && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
            || relative.is_absolute()
            || relative
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsafe named artifact path {name:?}"),
            ));
        }
        if !self.named.insert(name.to_owned()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("duplicate named artifact {name:?}"),
            ));
        }
        let destination = self.staging_dir.join(relative);
        let mut cursor = self.staging_dir.clone();
        for component in relative.parent().unwrap_or(Path::new("")).components() {
            cursor.push(component);
            match fs::symlink_metadata(&cursor) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("named artifact path traverses a non-directory: {name:?}"),
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&cursor)?;
                }
                Err(error) => return Err(error),
            }
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        file.write_all(bytes)
    }
}

impl Drop for StagedOutputSink {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_dir_all(&self.staging_dir);
        }
    }
}

/// Keeps an archive that is unpacked instead of written.
#[derive(Default)]
struct ArchiveSink(Vec<u8>);

impl ArtifactSink for ArchiveSink {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn write_named(&mut self, name: &str, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("named artifact {name:?} is not part of an archive"),
        ))
    }
}

fn is_zip(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

/// Unpack an archive into a new directory that appears when it is complete.
fn install_archive(archive: &[u8], path: &Path) -> Result<(), String> {
    let unreadable = |error: zip::result::ZipError| format!("cannot unpack pages: {error}");
    let mut archive = zip::ZipArchive::new(io::Cursor::new(archive)).map_err(unreadable)?;
    let mut sink = StagedOutputSink::new(path, "html")?;
    for index in 0..archive.len() {
        let mut member = archive.by_index(index).map_err(unreadable)?;
        let name = member.name().to_owned();
        let mut bytes = Vec::new();
        member
            .read_to_end(&mut bytes)
            .and_then(|_| match name.as_str() {
                "index.html" => sink.write_main(&bytes),
                _ => sink.write_named(&name, &bytes),
            })
            .map_err(|error| format!("cannot write {name}: {error}"))?;
    }
    sink.commit()
}

struct StdoutSink<W>(W);

impl<W: Write> ArtifactSink for StdoutSink<W> {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    fn write_named(&mut self, name: &str, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("named artifact {name:?} cannot be written to stdout"),
        ))
    }
}

fn apply_defaults(cli: &mut Cli) -> Result<(), String> {
    let defaults = defaults::Defaults::load(&cli.defaults)?;
    let cli_resource_paths = std::mem::take(&mut cli.resource_paths);
    if cli.from.is_none() {
        cli.from = defaults.from;
    }
    if cli.to.is_none() {
        cli.to = defaults.to;
    }
    if cli.output.is_none() {
        cli.output = defaults.output;
    }
    if cli.input.is_none() {
        cli.input = defaults.input;
    }
    if !cli.standalone {
        cli.standalone = defaults.standalone.unwrap_or(false);
    }
    if cli.wrap.is_none() {
        cli.wrap = defaults
            .wrap
            .map(|value| parse_wrap_mode(&value))
            .transpose()?;
    }
    if cli.columns.is_none() {
        cli.columns = defaults.columns;
    }
    if cli.tab_stop.is_none() {
        cli.tab_stop = defaults.tab_stop;
    }
    cli.preserve_tabs = cli.preserve_tabs.or(defaults.preserve_tabs);
    if cli.pdf_engine.is_none() {
        cli.pdf_engine = defaults.pdf_engine;
    }
    if cli.template.is_none() {
        cli.template = defaults.template;
    }
    if cli.data_dir.is_none() {
        cli.data_dir = defaults.data_dir;
    }
    let metadata_paths = defaults
        .metadata_files
        .iter()
        .chain(cli.metadata_files.iter())
        .cloned()
        .collect::<Vec<_>>();
    let mut metadata = std::collections::BTreeMap::new();
    if !metadata_paths.is_empty() {
        let current_dir = env::current_dir().map_err(|error| error.to_string())?;
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: current_dir,
            allowed_roots: metadata_paths
                .iter()
                .map(|path| {
                    path.parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .unwrap_or(Path::new("."))
                        .to_owned()
                })
                .collect(),
            search_paths: Vec::new(),
            quotas: ResourceQuotas {
                max_resource_bytes: defaults::MAX_METADATA_BYTES,
                ..ResourceQuotas::default()
            },
            source: None,
        })
        .map_err(|error| error.to_string())?;
        for path in metadata_paths {
            for (key, value) in defaults::load_metadata_file(&path, &mut context)? {
                metadata.insert(key, value);
            }
        }
    }
    let default_metadata_keys = defaults
        .metadata
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    metadata.extend(defaults.metadata);
    for (key, value) in std::mem::take(&mut cli.metadata) {
        if default_metadata_keys.contains(&key) {
            let existing = metadata
                .remove(&key)
                .expect("defaults metadata key is present");
            let mut values = match existing {
                folio_formats::MetaValue::List(values) => values,
                value => vec![value],
            };
            values.push(value);
            metadata.insert(key, folio_formats::MetaValue::List(values));
        } else {
            metadata.insert(key, value);
        }
    }
    cli.metadata = metadata.into_iter().collect();
    let mut variables = defaults.variables;
    for (key, value) in std::mem::take(&mut cli.variables) {
        variables
            .entry(key)
            .and_modify(|existing| existing.push_str(&value))
            .or_insert(value);
    }
    cli.variables = variables.into_iter().collect();
    cli.resource_paths = defaults.resource_paths;
    cli.resource_paths.extend(cli_resource_paths);
    cli.include_before_body.splice(0..0, defaults.before_body);
    cli.include_after_body.splice(0..0, defaults.after_body);
    Ok(())
}

/// Exit status for command-line and other failures without a more specific one.
const USAGE_FAILURE: i32 = 2;

/// Pandoc 3.14's exit status when a reader rejects its input.
fn reader_failure_status(format: &str) -> i32 {
    match format {
        // These readers fail only through a Haskell runtime error.
        "haddock" | "tikiwiki" => 1,
        "bits" | "docbook" | "endnotexml" | "fb2" | "jats" | "opml" | "xml" => 44,
        "docx" => 63,
        "ipynb" => 93,
        _ => 64,
    }
}

/// Convert as the arguments ask. `failure_status` is set when a failure has a
/// more specific exit status than [`USAGE_FAILURE`].
fn run(args: impl IntoIterator<Item = OsString>, failure_status: &mut i32) -> Result<(), String> {
    let mut cli = parse_args(args)?;
    let registry = FormatRegistry::builtins();
    if let Some(direction) = cli.list {
        for name in registry.names(direction) {
            println!("{name}");
        }
        return Ok(());
    }
    let defaults_exist = cli.defaults.iter().all(|path| path.exists());
    apply_defaults(&mut cli)
        .inspect_err(|_| *failure_status = if defaults_exist { 64 } else { 1 })?;
    let from_spec = cli
        .from
        .as_deref()
        .map(|name| parse_format_spec(name, Direction::Input, &registry))
        .transpose()?;
    let mut from = match from_spec {
        Some(format) => format,
        None => {
            let inferred = match cli.input.as_deref().filter(|path| path.as_os_str() != "-") {
                Some(path) => {
                    suffix_format(path, Direction::Input, &registry).ok_or_else(|| {
                        format!(
                            "cannot infer input format from {}; use -f FORMAT",
                            path.display()
                        )
                    })?
                }
                None => "markdown".to_owned(),
            };
            (inferred, FormatOptions::default())
        }
    };
    if cli.reference_doc.is_some() {
        let requested = cli
            .to
            .as_deref()
            .map(|format| format.split(['+', '-']).next().unwrap_or(format))
            .or_else(|| {
                cli.output
                    .as_deref()
                    .filter(|path| path.as_os_str() != "-")
                    .and_then(|path| path.extension().and_then(|extension| extension.to_str()))
            });
        if requested.is_some_and(|format| {
            !["odt", "fodt", "docx", "pptx"]
                .iter()
                .any(|supported| format.eq_ignore_ascii_case(supported))
        }) {
            return Err(format!(
                "--reference-doc is only supported when writing odt, fodt, docx or pptx (requested output {:?} is unavailable or unsupported)",
                requested.unwrap()
            ));
        }
    }
    let to_spec = cli
        .to
        .as_deref()
        .map(|name| parse_format_spec(name, Direction::Output, &registry))
        .transpose()?;
    let mut to = match to_spec {
        Some(format) => format,
        None => {
            let inferred = cli
                .output
                .as_deref()
                .filter(|path| path.as_os_str() != "-")
                .and_then(|path| suffix_format(path, Direction::Output, &registry))
                .unwrap_or_else(|| "html".to_owned());
            (inferred, FormatOptions::default())
        }
    };
    // Pandoc's readerStandalone also follows -s (txt2tags reads its header).
    // Packages are complete documents, so readers treat the input as one too.
    from.1.standalone = cli.standalone
        || matches!(
            to.0.as_str(),
            "docx" | "odt" | "pptx" | "pdf" | "epub" | "epub2" | "epub3" | "chunkedhtml"
        );
    from.1.preserve_tabs = cli.preserve_tabs.unwrap_or(false);
    from.1.tab_stop = cli.tab_stop;
    to.1.standalone = cli.standalone;
    to.1.slide_level = cli.slide_level;
    if !cli.syntax_definition.is_empty() && !supports_highlighting_options(&to.0) {
        return Err(format!(
            "--syntax-definition is not supported by the {} writer",
            to.0
        ));
    }
    if !cli.syntax_definition.is_empty()
        && matches!(cli.syntax_highlighting, Some(SyntaxHighlighting::Idiomatic))
    {
        return Err(
            "--syntax-definition cannot be combined with --listings/idiomatic highlighting".into(),
        );
    }
    if cli.syntax_highlighting.is_some() && !supports_highlighting_options(&to.0) {
        return Err(format!(
            "syntax-highlighting options are not supported by the {} writer",
            to.0
        ));
    }
    to.1.math_method = cli.math_method.clone();
    if let Some(highlighting) = cli.syntax_highlighting {
        to.1.syntax_highlighting = highlighting;
    }
    to.1.syntax_definition = cli
        .syntax_definition
        .iter()
        .map(|path| load_syntax_definition(path))
        .collect::<Result<Vec<_>, _>>()?;
    to.1.table_of_contents = cli.table_of_contents;
    if let Some(depth) = cli.toc_depth {
        to.1.toc_depth = depth;
    }
    if !cli.pdf_engine_options.is_empty() && to.0 != "pdf" {
        return Err("--pdf-engine-opt is currently supported only for PDF output".into());
    }
    if let Some(engine) = cli.pdf_engine {
        let engine_name = std::path::Path::new(&engine)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_ascii_lowercase);
        let engine_name = engine_name
            .as_deref()
            .map(|name| name.strip_suffix(".exe").unwrap_or(name));
        let valid = match to.0.as_str() {
            "pdf" => engine_name.is_some_and(|name| {
                matches!(
                    name,
                    "pdflatex"
                        | "xelatex"
                        | "lualatex"
                        | "latexmk"
                        | "tectonic"
                        | "context"
                        | "weasyprint"
                        | "prince"
                        | "wkhtmltopdf"
                        | "pagedjs-cli"
                        | "groff"
                        | "pdfroff"
                        | "typst"
                )
            }),
            "ms" => engine_name.is_some_and(|name| matches!(name, "groff" | "pdfroff")),
            _ => false,
        };
        if !valid {
            return Err(format!(
                "unsupported --pdf-engine {engine:?} for -t {}",
                to.0
            ));
        }
        to.1.pdf_engine = Some(engine);
    }
    if let Some(wrap) = cli.wrap {
        to.1.wrap = wrap;
    }
    if let Some(columns) = cli.columns {
        to.1.columns = columns;
    }
    let template_requested = cli.standalone
        || cli.template.is_some()
        || cli.data_dir.is_some()
        || !cli.variables.is_empty()
        || !cli.include_before_body.is_empty()
        || !cli.include_after_body.is_empty()
        || cli.language.is_some();
    let no_custom_template_inputs = cli.template.is_none()
        && cli.data_dir.is_none()
        && cli.variables.is_empty()
        && cli.include_before_body.is_empty()
        && cli.include_after_body.is_empty()
        && cli.language.is_none();
    let xwiki_standalone = to.0 == "xwiki" && cli.standalone && no_custom_template_inputs;
    let opml_standalone = to.0 == "opml" && cli.standalone && no_custom_template_inputs;
    let docbook_standalone = matches!(to.0.as_str(), "docbook" | "docbook4" | "docbook5")
        && cli.standalone
        && no_custom_template_inputs;
    let html_standalone = matches!(to.0.as_str(), "html" | "html4" | "html5")
        && cli.standalone
        && no_custom_template_inputs;
    let ms_standalone = to.0 == "ms" && cli.standalone && no_custom_template_inputs;
    let csljson_standalone = to.0 == "csljson" && cli.standalone && no_custom_template_inputs;
    let bibliography_standalone = matches!(to.0.as_str(), "bibtex" | "biblatex")
        && cli.standalone
        && no_custom_template_inputs;
    let rtf_standalone = to.0 == "rtf" && cli.standalone && no_custom_template_inputs;
    let muse_standalone = to.0 == "muse" && cli.standalone && no_custom_template_inputs;
    let t2t_standalone = to.0 == "t2t" && cli.standalone && no_custom_template_inputs;
    let json_standalone = to.0 == "json" && cli.standalone && no_custom_template_inputs;
    let native_standalone = to.0 == "native" && cli.standalone && no_custom_template_inputs;
    let xml_standalone = to.0 == "xml" && cli.standalone && no_custom_template_inputs;
    let icml_standalone = to.0 == "icml" && cli.standalone && no_custom_template_inputs;
    let latex_standalone = to.0 == "latex" && cli.standalone && no_custom_template_inputs;
    let jats_standalone = matches!(
        to.0.as_str(),
        "jats" | "jats_archiving" | "jats_articleauthoring" | "jats_publishing"
    ) && cli.standalone
        && no_custom_template_inputs;
    let markdown_standalone = matches!(to.0.as_str(), "markdown" | "markdown_mmd")
        && cli.standalone
        && cli.template.is_none()
        && cli.data_dir.is_none()
        && cli.variables.is_empty()
        && cli.include_before_body.is_empty()
        && cli.include_after_body.is_empty()
        && cli.language.is_none();
    // These accept text to include but build the surrounding document
    // themselves instead of from a template.
    let assembled_package = matches!(
        to.0.as_str(),
        "opendocument" | "odt" | "fodt" | "epub" | "epub2" | "epub3"
    ) && cli.template.is_none()
        && cli.data_dir.is_none()
        && (cli.variables.is_empty() || to.0.starts_with("epub"))
        && cli.language.is_none();
    if template_requested
        && !assembled_package
        && !matches!(
            to.0.as_str(),
            "plain"
                | "ansi"
                | "man"
                | "texinfo"
                | "rst"
                | "haddock"
                | "asciidoc"
                | "asciidoc_legacy"
                | "asciidoctor"
                | "chunkedhtml"
        )
        && !xwiki_standalone
        && !opml_standalone
        && !docbook_standalone
        && !html_standalone
        && !ms_standalone
        && !csljson_standalone
        && !bibliography_standalone
        && !rtf_standalone
        && !muse_standalone
        && !t2t_standalone
        && !json_standalone
        && !native_standalone
        && !xml_standalone
        && !icml_standalone
        && !latex_standalone
        && !jats_standalone
        && !markdown_standalone
    {
        return Err(format!(
            "template options are not supported by output format {:?}",
            to.0
        ));
    }
    let document_metadata = cli.metadata.clone();
    to.1.template.template = cli.template;
    to.1.template.data_dir = cli.data_dir;
    to.1.template.metadata = cli.metadata;
    to.1.template.variables = cli.variables;
    to.1.template.before_body = cli.include_before_body;
    to.1.template.after_body = cli.include_after_body;
    to.1.template.language = cli.language;

    // Project the CLI's shared format syntax onto direction-specific adapter
    // settings, while keeping template context in its own pass-owned type.
    if cli.reference_doc.is_some() && !matches!(to.0.as_str(), "odt" | "fodt" | "docx" | "pptx") {
        return Err(format!(
            "--reference-doc is only supported when writing odt, fodt, docx or pptx (requested output {:?} is unavailable or unsupported)",
            to.0
        ));
    }
    if cli.track_changes.is_some() && !matches!(from.0.as_str(), "docx" | "odt") && to.0 != "odt" {
        return Err(format!(
            "--track-changes is supported when reading docx or odt, or writing odt, not {:?} to {:?}",
            from.0, to.0
        ));
    }
    let reference_doc = cli
        .reference_doc
        .as_deref()
        .map(read_reference_document)
        .transpose()?;
    let reader_options = from.1.reader_options();
    let writer_options = to.1.writer_options();
    let mut pass_options = to.1.pass_options();
    pass_options.shift_heading_level_by = cli
        .shift_heading_level_by
        .or_else(|| cli.base_header_level.map(|level| level.saturating_sub(1)))
        .unwrap_or_default();
    let mut reader_adapter_options = FormatOptions::from(reader_options);
    reader_adapter_options.track_changes = cli.track_changes;
    reader_adapter_options.ipynb_output = cli.ipynb_output.unwrap_or_default();
    reader_adapter_options.ipynb_target_format = Some(to.0.clone());
    let mut writer_adapter_options = FormatOptions::from(writer_options);
    writer_adapter_options.pdf_engine_options = cli.pdf_engine_options.clone();
    writer_adapter_options.number_sections = cli.number_sections || cli.number_offset.is_some();
    writer_adapter_options.number_offset = cli.number_offset.clone().unwrap_or_default();
    writer_adapter_options.section_divs = cli.section_divs;
    writer_adapter_options.top_level_division = cli.top_level_division;
    writer_adapter_options.incremental = cli.incremental.then_some(true);
    writer_adapter_options.list_of_figures = cli.list_of_figures;
    writer_adapter_options.list_of_tables = cli.list_of_tables;
    writer_adapter_options
        .project_section_options(&to.0)
        .map_err(|option| format!("{option} is not implemented for {} output yet", to.0))?;
    writer_adapter_options.template = pass_options.template;
    writer_adapter_options.reference_doc = reference_doc;
    writer_adapter_options.book = cli.book.load(&to.0)?;
    cli.page.apply(&mut writer_adapter_options);

    if cli.embed_resources && cli.extract_media.is_some() {
        return Err(
            "--extract-media cannot be combined with --embed-resources/--self-contained".into(),
        );
    }
    let tab_options_requested = cli.tab_stop.is_some() || cli.preserve_tabs.is_some();
    let markdown_reader = matches!(
        from.0.as_str(),
        "markdown" | "markdown_strict" | "markdown_mmd" | "markdown_phpextra" | "markdown_github"
    );
    let commonmark_reader = matches!(from.0.as_str(), "commonmark" | "commonmark_x" | "gfm");
    let asciidoc_reader = from.0 == "asciidoc";
    let rst_reader = from.0 == "rst";
    let html_reader = from.0 == "html";
    let org_reader = from.0 == "org";
    let tikiwiki_reader = from.0 == "tikiwiki";
    let haddock_reader = from.0 == "haddock";
    let textile_reader = from.0 == "textile";
    let creole_reader = from.0 == "creole";
    let twiki_reader = from.0 == "twiki";
    let muse_reader = from.0 == "muse";
    let vimwiki_reader = from.0 == "vimwiki";
    let jira_reader = from.0 == "jira";
    let latex_reader = from.0 == "latex";
    let ipynb_reader = from.0 == "ipynb";
    let pod_reader = from.0 == "pod";
    let djot_reader = from.0 == "djot";
    let mdoc_reader = from.0 == "mdoc";
    let man_reader = from.0 == "man";
    let t2t_reader = from.0 == "t2t";
    let typst_reader = from.0 == "typst";
    let xml_tab_reader = matches!(from.0.as_str(), "docbook" | "jats" | "bits");
    let fb2_tab_reader = from.0 == "fb2";
    let xmlast_tab_reader = from.0 == "xml";
    let native_tab_reader = from.0 == "native";
    let docx_tab_noop_reader = from.0 == "docx";
    let structured_data_tab_noop_reader = matches!(
        from.0.as_str(),
        "json" | "csljson" | "ris" | "fodt" | "odt" | "xlsx" | "pptx"
    );
    let rtf_tab_noop_reader = from.0 == "rtf";
    let bibliography_tab_noop_reader =
        matches!(from.0.as_str(), "bibtex" | "biblatex" | "endnotexml");
    let delimited_tab_noop_reader = matches!(from.0.as_str(), "csv" | "tsv");
    let opml_tab_noop_reader = from.0 == "opml";
    if tab_options_requested
        && !markdown_reader
        && !commonmark_reader
        && !asciidoc_reader
        && !rst_reader
        && !html_reader
        && !org_reader
        && !tikiwiki_reader
        && !haddock_reader
        && !textile_reader
        && !creole_reader
        && !twiki_reader
        && !muse_reader
        && !vimwiki_reader
        && !jira_reader
        && !latex_reader
        && !ipynb_reader
        && !pod_reader
        && !djot_reader
        && !mdoc_reader
        && !man_reader
        && !t2t_reader
        && !typst_reader
        && !xml_tab_reader
        && !fb2_tab_reader
        && !xmlast_tab_reader
        && !native_tab_reader
        && !docx_tab_noop_reader
        && !structured_data_tab_noop_reader
        && !rtf_tab_noop_reader
        && !bibliography_tab_noop_reader
        && !delimited_tab_noop_reader
        && !opml_tab_noop_reader
        && from.0 != "mediawiki"
        && from.0 != "dokuwiki"
    {
        return Err(format!(
            "--tab-stop and --preserve-tabs are not supported for input format {}",
            from.0
        ));
    }
    let mut input_bytes = read_input(cli.input.as_deref())?;
    if asciidoc_reader && input_bytes.len() > folio_formats::asciidoc::MAX_SOURCE_BYTES {
        return Err("asciidoc: source exceeds the 1 MiB reader limit".into());
    }
    if org_reader && input_bytes.len() > folio_formats::org::MAX_INPUT_BYTES {
        return Err("org: input exceeds 8 MiB limit".into());
    }
    let starts_with_bom = input_bytes.starts_with(b"\xef\xbb\xbf");
    if (markdown_reader
        || ipynb_reader
        || pod_reader
        || djot_reader
        || mdoc_reader
        || typst_reader
        || xml_tab_reader
        || fb2_tab_reader
        || xmlast_tab_reader
        || native_tab_reader
        || asciidoc_reader
        || (rst_reader && cli.tab_stop.is_some())
        || from.0 == "mediawiki"
        || from.0 == "dokuwiki"
        || commonmark_reader
        || org_reader
        || tikiwiki_reader
        || jira_reader
        || latex_reader)
        && (starts_with_bom || input_bytes.iter().any(|byte| matches!(byte, b'\t' | b'\r')))
    {
        // AsciiDoc interprets leading tabs structurally before applying its
        // reader-specific tab-stop and preserve-tabs behavior. Leave tabs for
        // that adapter; still normalize CRs and the BOM here.
        let reader_normalizes_tabs = ipynb_reader
            || pod_reader
            || djot_reader
            || mdoc_reader
            || typst_reader
            || xml_tab_reader
            || fb2_tab_reader
            || xmlast_tab_reader
            || native_tab_reader
            || asciidoc_reader
            || latex_reader
            || from.0 == "mediawiki"
            || from.0 == "dokuwiki";
        let tab_stop = (!reader_normalizes_tabs && !cli.preserve_tabs.unwrap_or(false))
            .then_some(cli.tab_stop.unwrap_or(4));
        let limit = if asciidoc_reader {
            folio_formats::asciidoc::MAX_SOURCE_BYTES
        } else if org_reader {
            folio_formats::org::MAX_INPUT_BYTES
        } else if rst_reader {
            folio_formats::rst::MAX_EXPANDED_BYTES
        } else {
            MAX_INPUT_BYTES as usize
        };
        input_bytes = normalize_tabbed_input(&input_bytes, tab_stop, &from.0, limit)?;
    }
    let input_base = input_base(cli.input.as_deref())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: input_base.clone(),
        // The source's directory is the default capability root for local
        // resources and bounded source expansion.
        allowed_roots: std::iter::once(input_base.clone())
            .chain(cli.resource_paths.iter().cloned())
            .collect(),
        search_paths: cli.resource_paths.clone(),
        quotas: Default::default(),
        source: cli
            .input
            .as_deref()
            .map(|path| path.to_string_lossy().into_owned()),
    })
    .map_err(|error| error.to_string())?;
    if cli.self_contained {
        eprintln!(
            "folioforge: warning: Deprecated: --self-contained. Use --embed-resources --standalone instead."
        );
    }
    if cli.deprecated_highlight_style {
        eprintln!(
            "folioforge: warning: Deprecated: --highlight-style. Use --syntax-highlighting instead."
        );
    }
    for option in &cli.deprecated_math_modes {
        let method = option.trim_start_matches("--");
        let replacement = if *option == "--mathml" {
            "--math-method=mathml"
        } else {
            match method {
                "webtex" => "--math-method=webtex[:URL]",
                "katex" => "--math-method=katex[:URL]",
                "mathjax" => "--math-method=mathjax[:URL]",
                _ => "--math-method=gladtex[:URL]",
            }
        };
        eprintln!("folioforge: warning: Deprecated: {option}. Use {replacement} instead.");
    }
    if cli.deprecated_base_header_level {
        eprintln!(
            "folioforge: warning: Deprecated: --base-header-level. Use --shift-heading-level-by instead."
        );
    }
    let mut document = registry
        .reader(&from.0)
        .map_err(|error| error.to_string())?
        .read(&input_bytes, &reader_adapter_options, &mut context)
        .map_err(|error| {
            *failure_status = reader_failure_status(&from.0);
            error.to_string()
        })?;
    for (key, value) in document_metadata {
        document.metadata.insert(key, value);
    }
    if let Some(style_path) = cli.csl.as_deref() {
        load_bibliographies(&cli.bibliographies, &registry, &mut document, &mut context)?;
        let style = fs::read_to_string(style_path).map_err(|error| {
            format!("failed reading CSL style {}: {error}", style_path.display())
        })?;
        let report = folio_formats::csl::citeproc::process(&mut document, &style)
            .map_err(|error| format!("citeproc: {error}"))?;
        for warning in report.warnings {
            eprintln!("folioforge: warning: {warning}");
        }
    }
    if pass_options.shift_heading_level_by != 0 {
        document = folio_formats::passes::shift_header_levels(
            &document,
            pass_options.shift_heading_level_by,
        );
    }
    let mut extracted_media = Vec::new();
    if cli.embed_resources {
        rewrite_media(
            &mut document,
            &mut context,
            MediaMode::Embed,
            &mut extracted_media,
        )?;
    } else if let Some(directory) = cli.extract_media.as_deref() {
        rewrite_media(
            &mut document,
            &mut context,
            MediaMode::Extract(directory),
            &mut extracted_media,
        )?;
        for (name, _, asset) in &extracted_media {
            let logical_path = directory.join(name).to_string_lossy().replace('\\', "/");
            let digest = asset.digest;
            let mut stored_asset = asset.clone();
            stored_asset.logical_paths.push(logical_path.clone());
            document
                .media
                .insert(stored_asset)
                .map_err(|e| e.to_string())?;
            document
                .media_references
                .push(folio_core::model::MediaReference {
                    logical_path,
                    digest,
                });
        }
    }
    let diagnostics = context.validate_document(&document);
    if !diagnostics.is_empty() {
        return Err(diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let writer = registry.writer(&to.0).map_err(|error| error.to_string())?;
    if cli
        .output
        .as_deref()
        .is_none_or(|path| path == Path::new("-"))
    {
        validate_stdout_kind(
            registry
                .output_kind(&to.0)
                .map_err(|error| error.to_string())?,
            io::stdout().is_terminal(),
        )
        .map_err(|error| format!("{error}: {}", to.0))?;
        let mut sink = StdoutSink(io::stdout().lock());
        with_extracted_media(cli.extract_media.as_deref(), &extracted_media, || {
            writer
                .write(&document, &writer_adapter_options, &mut context, &mut sink)
                .map_err(|error| format!("failed writing stdout: {error}"))
        })?;
    } else if let Some(path) = cli
        .output
        .as_deref()
        .filter(|path| to.0 == "chunkedhtml" && !is_zip(path))
    {
        let mut archive = ArchiveSink::default();
        writer
            .write(
                &document,
                &writer_adapter_options,
                &mut context,
                &mut archive,
            )
            .map_err(|error| error.to_string())?;
        with_extracted_media(cli.extract_media.as_deref(), &extracted_media, || {
            install_archive(&archive.0, path)
        })?;
    } else if let Some(path) = cli.output.as_deref() {
        let mut sink = StagedOutputSink::new(path, &to.0)?;
        writer
            .write(&document, &writer_adapter_options, &mut context, &mut sink)
            .map_err(|error| error.to_string())?;
        with_extracted_media(cli.extract_media.as_deref(), &extracted_media, || {
            sink.commit()
        })?;
    }
    for warning in context.take_warnings() {
        eprintln!("folioforge: warning: {warning}");
    }
    Ok(())
}

enum MediaMode<'a> {
    Embed,
    Extract(&'a Path),
}

struct MediaRewrite<'a> {
    mode: MediaMode<'a>,
    /// Media that the reader took out of the input, by the name images use.
    bag: BTreeMap<String, folio_core::model::MediaAsset>,
}

fn rewrite_media(
    document: &mut folio_core::model::Document,
    context: &mut ConversionContext,
    mode: MediaMode<'_>,
    extracted: &mut Vec<(String, Vec<u8>, folio_core::model::MediaAsset)>,
) -> Result<(), String> {
    let bag = document
        .media_references
        .iter()
        .filter_map(|reference| {
            let mut asset = document.media.get(&reference.digest)?.clone();
            asset.logical_paths = vec![reference.logical_path.clone()];
            Some((reference.logical_path.clone(), asset))
        })
        .collect();
    let mode = MediaRewrite { mode, bag };
    let mut blocks = std::mem::take(&mut document.blocks);
    rewrite_blocks(&mut blocks, context, &mode, extracted)?;
    document.blocks = blocks;
    for value in document.metadata.values_mut() {
        rewrite_metadata(value, context, &mode, extracted)?;
    }
    Ok(())
}

fn rewrite_metadata(
    value: &mut MetaValue,
    context: &mut ConversionContext,
    mode: &MediaRewrite<'_>,
    extracted: &mut Vec<(String, Vec<u8>, folio_core::model::MediaAsset)>,
) -> Result<(), String> {
    match value {
        MetaValue::Map(values) => {
            for value in values.values_mut() {
                rewrite_metadata(value, context, mode, extracted)?;
            }
        }
        MetaValue::List(values) => {
            for value in values {
                rewrite_metadata(value, context, mode, extracted)?;
            }
        }
        MetaValue::Inlines(inlines) => rewrite_inlines(inlines, context, mode, extracted)?,
        MetaValue::Blocks(blocks) => rewrite_blocks(blocks, context, mode, extracted)?,
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
    Ok(())
}

fn rewrite_blocks(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    mode: &MediaRewrite<'_>,
    extracted: &mut Vec<(String, Vec<u8>, folio_core::model::MediaAsset)>,
) -> Result<(), String> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                rewrite_inlines(inlines, context, mode, extracted)?
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    rewrite_inlines(line, context, mode, extracted)?;
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => {
                rewrite_blocks(inner, context, mode, extracted)?
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    rewrite_blocks(item, context, mode, extracted)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    rewrite_inlines(term, context, mode, extracted)?;
                    for def in defs {
                        rewrite_blocks(def, context, mode, extracted)?;
                    }
                }
            }
            Block::Table(table) => {
                rewrite_caption(&mut table.caption, context, mode, extracted)?;
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        rewrite_blocks(&mut cell.blocks, context, mode, extracted)?;
                    }
                }
            }
            Block::Figure(_, caption, inner) => {
                rewrite_caption(caption, context, mode, extracted)?;
                rewrite_blocks(inner, context, mode, extracted)?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn rewrite_caption(
    caption: &mut folio_core::model::Caption,
    context: &mut ConversionContext,
    mode: &MediaRewrite<'_>,
    extracted: &mut Vec<(String, Vec<u8>, folio_core::model::MediaAsset)>,
) -> Result<(), String> {
    if let Some(short) = &mut caption.short {
        rewrite_inlines(short, context, mode, extracted)?;
    }
    rewrite_blocks(&mut caption.long, context, mode, extracted)
}

fn rewrite_inlines(
    inlines: &mut [Inline],
    context: &mut ConversionContext,
    mode: &MediaRewrite<'_>,
    extracted: &mut Vec<(String, Vec<u8>, folio_core::model::MediaAsset)>,
) -> Result<(), String> {
    for inline in inlines {
        match inline {
            Inline::Image(_, children, target) => {
                rewrite_inlines(children, context, mode, extracted)?;
                let resolved = match mode.bag.get(&target.url) {
                    Some(asset) => Ok(ResolvedResource::Embedded {
                        asset: asset.clone(),
                        fragment: None,
                    }),
                    None => context.resolve(&target.url),
                };
                let asset = match resolved {
                    Ok(ResolvedResource::Embedded { asset, .. }) => asset,
                    Ok(ResolvedResource::Remote(_)) => continue,
                    Err(error) if error.code == DiagnosticCode::ResourceNotFound => {
                        let message = match mode.mode {
                            MediaMode::Embed => format!("Could not fetch resource {}", target.url),
                            MediaMode::Extract(_) => format!(
                                "Could not fetch resource {}: replacing image with description",
                                target.url
                            ),
                        };
                        context.warn(DiagnosticCode::ResourceNotFound, message, error.cause);
                        if matches!(mode.mode, MediaMode::Extract(_)) {
                            *inline = Inline::Span(
                                Attr {
                                    identifier: String::new(),
                                    classes: vec!["image".into(), "placeholder".into()],
                                    key_values: vec![
                                        ("original-image-src".into(), target.url.clone()),
                                        ("original-image-title".into(), target.title.clone()),
                                    ],
                                },
                                children.clone(),
                            );
                        }
                        continue;
                    }
                    Err(error) => return Err(error.to_string()),
                };
                let name = asset
                    .logical_paths
                    .first()
                    .cloned()
                    .ok_or("resolved media has no logical path")?;
                match mode.mode {
                    MediaMode::Embed => {
                        let mime = asset
                            .media_type
                            .as_deref()
                            .unwrap_or("application/octet-stream");
                        target.url = format!(
                            "data:{mime};base64,{}",
                            base64::engine::general_purpose::STANDARD.encode(&asset.bytes)
                        );
                    }
                    MediaMode::Extract(directory) => {
                        if let Some((_, _, existing)) =
                            extracted.iter().find(|(path, _, _)| path == &name)
                        {
                            if existing.digest != asset.digest {
                                return Err(format!(
                                    "media extraction name collision for {name:?}: distinct assets resolve to the same path"
                                ));
                            }
                        } else {
                            extracted.push((name.clone(), asset.bytes.to_vec(), asset.clone()));
                        }
                        target.url = directory.join(&name).to_string_lossy().replace('\\', "/");
                    }
                }
            }
            Inline::Emph(v)
            | Inline::Underline(v)
            | Inline::Strong(v)
            | Inline::Strikeout(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::SmallCaps(v)
            | Inline::Quoted(_, v)
            | Inline::Link(_, v, _) => rewrite_inlines(v, context, mode, extracted)?,
            Inline::Cite(citations, children) => {
                rewrite_inlines(children, context, mode, extracted)?;
                for c in citations {
                    rewrite_inlines(&mut c.prefix, context, mode, extracted)?;
                    rewrite_inlines(&mut c.suffix, context, mode, extracted)?;
                }
            }
            Inline::Note(blocks) => rewrite_blocks(blocks, context, mode, extracted)?,
            _ => {}
        }
    }
    Ok(())
}

/// Installs extracted media, runs `write`, and removes the newly installed
/// directory again when `write` fails, so a failed conversion leaves nothing behind.
fn with_extracted_media(
    directory: Option<&Path>,
    assets: &[(String, Vec<u8>, folio_core::model::MediaAsset)],
    write: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let installed_directory = match directory {
        Some(directory) if !assets.is_empty() => {
            install_media_directory(directory, assets)?;
            Some(directory)
        }
        _ => None,
    };
    let result = write();
    if result.is_err()
        && let Some(directory) = installed_directory
    {
        let _ = fs::remove_dir_all(directory);
    }
    result
}

fn install_media_directory(
    directory: &Path,
    assets: &[(String, Vec<u8>, folio_core::model::MediaAsset)],
) -> Result<(), String> {
    match fs::symlink_metadata(directory) {
        Ok(_) => {
            return Err(format!(
                "media extraction directory already exists: {}",
                directory.display()
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot inspect media extraction directory {}: {error}",
                directory.display()
            ));
        }
    }
    let parent = directory
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("cannot create media extraction parent: {e}"))?;
    let staging = parent.join(format!(
        ".folioforge-media-{}-{}",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&staging).map_err(|e| format!("cannot stage extracted media: {e}"))?;
    let result = (|| {
        for (name, bytes, _) in assets {
            let path = staging.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create media directory: {e}"))?;
            }
            fs::write(path, bytes).map_err(|e| format!("cannot stage media {name}: {e}"))?;
        }
        fs::rename(&staging, directory).map_err(|e| format!("cannot install extracted media: {e}"))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Readers and writers recurse once per nesting level, up to the 512-level quota, and
/// an unoptimized build uses several kilobytes of stack per level. Linux and macOS give
/// the main thread 8 MiB but Windows gives it 1 MiB, so every conversion runs on a thread
/// of this size instead of whatever the platform happens to provide.
const CONVERSION_STACK_BYTES: usize = 8 * 1024 * 1024;

fn main() {
    let conversion = std::thread::Builder::new()
        .name("conversion".into())
        .stack_size(CONVERSION_STACK_BYTES)
        .spawn(|| {
            let mut failure_status = USAGE_FAILURE;
            run(env::args_os().skip(1), &mut failure_status)
                .map_err(|error| (error, failure_status))
        })
        .expect("the conversion thread starts");
    match conversion.join() {
        Ok(Ok(())) => {}
        Ok(Err((error, failure_status))) => {
            if let Some(path) = error.strip_prefix("pandoc-yaml-root:") {
                eprintln!("Error at \"{path}\" (line 1, column 1):\nexpected YAML object");
                std::process::exit(64);
            }
            if let Some((path, kind)) = error
                .strip_prefix("pandoc-yaml-key:")
                .and_then(|details| details.rsplit_once(':'))
            {
                let kind = match kind {
                    "list" => "a list",
                    "mapping" => "a mapping",
                    _ => unreachable!("complex YAML key kind is controlled locally"),
                };
                eprintln!(
                    "Error parsing YAML metadata at \"{path}\" (line 1, column 1):\n{path}:1:1: expected a scalar key, but got {kind}"
                );
                std::process::exit(64);
            }
            if failure_status == USAGE_FAILURE {
                eprintln!("folioforge: {error}\n\n{}", usage());
            } else {
                eprintln!("folioforge: {error}");
            }
            std::process::exit(failure_status);
        }
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        File, OutputKind, PdfEngineOption, StagedOutputSink, SyntaxHighlighting, TEMP_SEQUENCE,
        TopLevelDivision, normalize_tabbed_input, parse_args, parse_metadata, parse_number_offset,
        parse_pdf_engine_option, parse_resource_paths, validate_stdout_kind, with_extracted_media,
    };
    use folio_core::model::{ContentDigest, MediaAsset};
    use folio_formats::registry::ArtifactSink;
    use std::ffi::OsString;
    use std::fs;
    use std::io::{self, Read, Write};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn tab_normalization_excludes_reader_bom_from_limit() {
        let input = "\u{feff}\t\r".as_bytes();
        for format in ["rst", "markdown", "commonmark", "asciidoc"] {
            assert!(
                normalize_tabbed_input(input, Some(4), format, 4).is_ok(),
                "{format}"
            );
            assert!(
                normalize_tabbed_input(input, Some(4), format, 3).is_err(),
                "{format}"
            );
        }
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed output"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn failed_stdout_write_removes_newly_installed_media() {
        let directory = std::env::temp_dir().join(format!(
            "folioforge-cli-stdout-media-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let asset = MediaAsset {
            logical_paths: vec!["image.png".into()],
            digest: ContentDigest([0; 32]),
            media_type: Some("image/png".into()),
            bytes: Arc::from(&b"image bytes"[..]),
        };
        let assets = [("image.png".into(), b"image bytes".to_vec(), asset)];
        let result = with_extracted_media(Some(&directory), &assets, || {
            FailingWriter
                .write_all(b"html")
                .map_err(|error| format!("failed writing stdout: {error}"))
        });

        assert!(result.unwrap_err().contains("failed writing stdout"));
        assert!(!directory.exists());
    }

    static OUTPUT_TEST_ID: AtomicU64 = AtomicU64::new(0);

    fn output_test_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "folioforge-atomic-output-{}-{}",
            std::process::id(),
            OUTPUT_TEST_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn atomic_file_sink_streams_chunks_and_installs_on_commit() {
        let destination = output_test_path();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        let first = vec![b'a'; 1024 * 1024];
        let second = vec![b'b'; 1024 * 1024];
        sink.write_main(&first).unwrap();
        sink.write_main(&second).unwrap();
        assert!(!destination.exists());
        sink.commit().unwrap();
        let installed = fs::read(&destination).unwrap();
        assert_eq!(installed.len(), 2 * 1024 * 1024);
        assert!(installed[..1024 * 1024].iter().all(|byte| *byte == b'a'));
        assert!(installed[1024 * 1024..].iter().all(|byte| *byte == b'b'));
        fs::remove_file(destination).unwrap();
    }

    #[test]
    fn dropping_staged_output_sink_removes_uncommitted_output() {
        let destination = output_test_path();
        let staging_dir = {
            let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
            sink.write_main(b"partial").unwrap();
            sink.staging_dir.clone()
        };
        assert!(!destination.exists());
        assert!(!staging_dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn named_artifacts_cannot_escape_staging_through_a_symlink() {
        let destination = output_test_path();
        let outside = destination.with_extension("outside");
        fs::create_dir_all(&outside).unwrap();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        std::os::unix::fs::symlink(&outside, sink.staging_dir.join("media")).unwrap();
        assert!(
            sink.write_named("media/escape.txt", b"must not escape")
                .is_err()
        );
        assert!(!outside.join("escape.txt").exists());
        drop(sink);
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn named_artifacts_install_as_one_directory_bundle() {
        let destination = output_test_path();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        sink.write_main(b"<p>main</p>").unwrap();
        sink.write_named("media/image.png", b"image bytes").unwrap();
        assert!(sink.write_named("../escape", b"bad").is_err());
        assert!(sink.write_named("C:/outside.txt", b"bad").is_err());
        assert!(sink.write_named("media/image.png", b"duplicate").is_err());
        assert!(!destination.exists());
        sink.commit().unwrap();
        assert_eq!(
            fs::read(destination.join("index.html")).unwrap(),
            b"<p>main</p>"
        );
        assert_eq!(
            fs::read(destination.join("media/image.png")).unwrap(),
            b"image bytes"
        );
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn named_artifacts_install_as_zip_archive_with_bundle_entries() {
        let destination = output_test_path().with_extension("ZIP");
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        sink.write_main(b"<p>main</p>").unwrap();
        sink.write_named("media/image.png", b"image bytes").unwrap();
        sink.commit().unwrap();
        let file = File::open(&destination).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut main = String::new();
        archive
            .by_name("index.html")
            .unwrap()
            .read_to_string(&mut main)
            .unwrap();
        assert_eq!(main, "<p>main</p>");
        let mut image = Vec::new();
        archive
            .by_name("media/image.png")
            .unwrap()
            .read_to_end(&mut image)
            .unwrap();
        assert_eq!(image, b"image bytes");
        fs::remove_file(destination).unwrap();
    }

    #[test]
    fn failed_archive_install_preserves_existing_destination() {
        let destination = output_test_path().with_extension("zip");
        fs::write(&destination, b"existing").unwrap();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        sink.write_main(b"main").unwrap();
        sink.write_named("media/image.png", b"image").unwrap();
        assert!(sink.commit().is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"existing");
        fs::remove_file(destination).unwrap();
    }

    #[test]
    fn binary_output_is_rejected_on_a_terminal() {
        assert!(validate_stdout_kind(OutputKind::Binary, true).is_err());
        assert!(validate_stdout_kind(OutputKind::Binary, false).is_ok());
        assert!(validate_stdout_kind(OutputKind::Text, true).is_ok());
    }

    #[test]
    fn metadata_boolean_values_are_case_insensitive() {
        assert_eq!(
            parse_metadata("enabled=TrUe").unwrap(),
            ("enabled".into(), folio_formats::MetaValue::Bool(true))
        );
        assert_eq!(
            parse_metadata("disabled=FaLsE").unwrap(),
            ("disabled".into(), folio_formats::MetaValue::Bool(false))
        );
    }

    #[test]
    fn metadata_null_and_tilde_values_remain_strings() {
        assert_eq!(
            parse_metadata("empty=null").unwrap(),
            (
                "empty".into(),
                folio_formats::MetaValue::String("null".into())
            )
        );
        assert_eq!(
            parse_metadata("tilde=~").unwrap(),
            ("tilde".into(), folio_formats::MetaValue::String("~".into()))
        );
    }

    #[test]
    fn pdf_engine_option_parser_accepts_only_explicit_safe_values() {
        assert_eq!(
            parse_pdf_engine_option("-file-line-error").unwrap(),
            PdfEngineOption::FileLineError
        );
        assert_eq!(
            parse_pdf_engine_option("-synctex=1").unwrap(),
            PdfEngineOption::Synctex(true)
        );
        assert!(parse_pdf_engine_option("-shell-escape").is_err());
        assert!(parse_pdf_engine_option("--output-directory=/tmp").is_err());
    }

    #[test]
    fn top_level_division_accepts_only_pandoc_values() {
        let cli = parse_args(
            ["--top-level-division=chapter"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(cli.top_level_division, Some(TopLevelDivision::Chapter));
        assert!(
            parse_args(
                ["--top-level-division=invalid"]
                    .into_iter()
                    .map(OsString::from)
            )
            .is_err()
        );
    }

    #[test]
    fn base_header_level_parses_and_requires_a_positive_value() {
        let cli = parse_args(["--base-header-level=2"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(cli.base_header_level, Some(2));
        assert!(cli.deprecated_base_header_level);
        assert!(parse_args(["--base-header-level=0"].into_iter().map(OsString::from)).is_err());
    }

    #[test]
    fn number_offset_parses_signed_comma_separated_components() {
        assert_eq!(parse_number_offset("-2,4").unwrap(), [-2, 4]);
        assert!(parse_number_offset("").is_err());
        assert!(parse_number_offset("1,nope").is_err());
    }

    #[test]
    fn math_method_options_parse_aliases_and_precedence() {
        let method = parse_args(["--math-method=mathml"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(method.math_method, Some(super::MathMethod::MathML));
        let legacy = parse_args(["--mathml"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(legacy.math_method, Some(super::MathMethod::MathML));
        assert_eq!(legacy.deprecated_math_modes, vec!["--mathml"]);
        let modes = parse_args(
            [
                "--math-method=mathjax:https://example.test/math.js",
                "--katex",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            modes.math_method,
            Some(super::MathMethod::Katex { url: String::new() })
        );
        assert_eq!(modes.deprecated_math_modes, vec!["--katex"]);
        for (alias, expected) in [
            ("--webtex", "--webtex"),
            ("--katex", "--katex"),
            ("--mathjax", "--mathjax"),
            ("--gladtex", "--gladtex"),
        ] {
            let parsed = parse_args([alias].into_iter().map(OsString::from)).unwrap();
            assert_eq!(parsed.deprecated_math_modes, vec![expected]);
        }
        let webtex = parse_args(
            ["--webtex=https://example.test/render?"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            webtex.math_method,
            Some(super::MathMethod::WebTeX {
                url: "https://example.test/render?".into()
            })
        );
        let duplicate = parse_args(
            ["--math-method=webtex", "--math-method=katex"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            duplicate.math_method,
            Some(super::MathMethod::Katex { url: String::new() })
        );
        let legacy_conflict = parse_args(
            ["--mathml", "--math-method=mathjax"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert!(matches!(
            legacy_conflict.math_method,
            Some(super::MathMethod::MathJax { .. })
        ));
        assert!(parse_args(["--math-method=not-a-mode"].into_iter().map(OsString::from)).is_err());
    }

    #[test]
    fn ipynb_output_options_parse_and_reject_unknown_modes() {
        let all = parse_args(["--ipynb-output=all"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(
            all.ipynb_output,
            Some(folio_formats::registry::IpynbOutput::All)
        );
        let none = parse_args(["--ipynb-output", "none"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(
            none.ipynb_output,
            Some(folio_formats::registry::IpynbOutput::None)
        );
        assert!(parse_args(["--ipynb-output=invalid"].into_iter().map(OsString::from)).is_err());
    }

    #[test]
    fn syntax_highlighting_options_parse_and_reject_unknown_styles() {
        let style = parse_args(
            ["--syntax-highlighting=zenburn"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            style.syntax_highlighting,
            Some(SyntaxHighlighting::Style("zenburn".into()))
        );
        let alias = parse_args(
            ["--highlight-style=zenburn"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            alias.syntax_highlighting,
            Some(SyntaxHighlighting::Style("zenburn".into()))
        );
        assert!(alias.deprecated_highlight_style);
        let syntax_definition = parse_args(
            ["--syntax-definition", "custom.xml"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            syntax_definition.syntax_definition,
            vec![PathBuf::from("custom.xml")]
        );
        let repeated_syntax_definitions = parse_args(
            ["--syntax-definition=one.xml", "--syntax-definition=two.xml"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert_eq!(
            repeated_syntax_definitions.syntax_definition,
            vec![PathBuf::from("one.xml"), PathBuf::from("two.xml")]
        );
        let mut too_many = Vec::new();
        for index in 0..=folio_formats::highlight::MAX_SYNTAX_DEFINITIONS {
            too_many.push(OsString::from("--syntax-definition"));
            too_many.push(OsString::from(format!("{index}.xml")));
        }
        assert!(parse_args(too_many).is_err());
        let disabled_alias =
            parse_args(["--highlight-style=none"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(
            disabled_alias.syntax_highlighting,
            Some(SyntaxHighlighting::None)
        );
        let disabled = parse_args(["--no-highlight"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(disabled.syntax_highlighting, Some(SyntaxHighlighting::None));
        let listings = parse_args(["--listings"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(
            listings.syntax_highlighting,
            Some(SyntaxHighlighting::Idiomatic)
        );
        assert!(
            parse_args(
                ["--syntax-highlighting=custom"]
                    .into_iter()
                    .map(OsString::from)
            )
            .is_err()
        );
        let invalid_alias =
            parse_args(["--highlight-style=custom"].into_iter().map(OsString::from))
                .err()
                .unwrap();
        assert!(invalid_alias.contains("unsupported syntax-highlighting mode"));
        assert!(
            parse_args(
                ["--listings", "--no-highlight"]
                    .into_iter()
                    .map(OsString::from)
            )
            .is_err()
        );
    }

    #[test]
    fn resource_paths_are_split_by_the_platform_path_separator() {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let value = format!("first{separator}second");
        assert_eq!(
            parse_resource_paths(&value).unwrap(),
            [PathBuf::from("first"), PathBuf::from("second")]
        );
        assert!(parse_resource_paths("").is_err());
        assert!(parse_resource_paths(&format!("first{separator}")).is_err());
    }

    #[test]
    fn pandoc_toc_options_parse_with_alias_and_depth_forms() {
        let cli = parse_args(
            ["--table-of-contents", "--toc-depth=2"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert!(cli.table_of_contents);
        assert_eq!(cli.toc_depth, Some(2));
        let depth = parse_args(
            ["--toc", "--toc-depth", "3"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert!(depth.table_of_contents);
        assert_eq!(depth.toc_depth, Some(3));
        assert!(parse_args(["--toc-depth=0"].into_iter().map(OsString::from)).is_err());
    }

    #[test]
    fn slide_level_accepts_pandocs_range_and_rejects_invalid_or_duplicate_values() {
        let zero = parse_args(["--slide-level=0"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(zero.slide_level, Some(0));
        let six = parse_args(["--slide-level", "6"].into_iter().map(OsString::from)).unwrap();
        assert_eq!(six.slide_level, Some(6));
        assert!(parse_args(["--slide-level=7"].into_iter().map(OsString::from)).is_err());
        assert!(parse_args(["--slide-level=-1"].into_iter().map(OsString::from)).is_err());
        assert!(
            parse_args(
                ["--slide-level=2", "--slide-level=3"]
                    .into_iter()
                    .map(OsString::from)
            )
            .is_err()
        );
        assert!(
            parse_args(
                ["--list-output-formats", "--slide-level=2"]
                    .into_iter()
                    .map(OsString::from)
            )
            .is_err()
        );
    }

    #[test]
    fn text_options_parse_for_output() {
        let cli = parse_args(
            [
                "-s",
                "--wrap=preserve",
                "--columns",
                "48",
                "-V",
                "title=Local",
                "-M",
                "draft=true",
                "-f",
                "json",
                "-t",
                "plain",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        assert!(cli.standalone);
        assert_eq!(cli.wrap, Some(folio_formats::writer::WrapMode::Preserve));
        assert_eq!(cli.columns, Some(48));
        assert_eq!(cli.variables, [("title".into(), "Local".into())]);
        assert!(matches!(
            cli.metadata.as_slice(),
            [(key, folio_formats::MetaValue::Bool(true))] if key == "draft"
        ));
        assert!(parse_args(["--wrap=other"].into_iter().map(OsString::from)).is_err());
        assert!(parse_args(["--columns=0"].into_iter().map(OsString::from)).is_err());
    }
}
