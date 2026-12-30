//! Which formats a conversion reads and writes.

use crate::failure::{self, Failure};
use folio_core::named_file::input_path;
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use std::path::{Path, PathBuf};

/// Formats that Pandoc 3.14 deduces from file name extensions. Some of them it
/// knows only to refuse.
const EXTENSIONS: &[(&str, &str)] = &[
    ("adoc", "asciidoc"),
    ("asciidoc", "asciidoc"),
    ("bib", "biblatex"),
    ("context", "context"),
    ("csv", "csv"),
    ("ctx", "context"),
    ("db", "docbook"),
    ("dj", "djot"),
    ("doc", "doc"),
    ("docx", "docx"),
    ("dokuwiki", "dokuwiki"),
    ("epub", "epub"),
    ("fb2", "fb2"),
    ("fodt", "fodt"),
    ("htm", "html"),
    ("html", "html"),
    ("icml", "icml"),
    ("ipynb", "ipynb"),
    ("json", "json"),
    ("latex", "latex"),
    ("lhs", "markdown+lhs"),
    ("ltx", "latex"),
    ("markdown", "markdown"),
    ("markua", "markua"),
    ("md", "markdown"),
    ("mdown", "markdown"),
    ("mdwn", "markdown"),
    ("mkd", "markdown"),
    ("mkdn", "markdown"),
    ("ms", "ms"),
    ("muse", "muse"),
    ("native", "native"),
    ("odf", "odf"),
    ("odp", "odp"),
    ("ods", "ods"),
    ("odt", "odt"),
    ("opml", "opml"),
    ("org", "org"),
    ("pdf", "pdf"),
    ("pl", "pod"),
    ("pm", "pod"),
    ("pod", "pod"),
    ("pptx", "pptx"),
    ("ris", "ris"),
    ("roff", "ms"),
    ("rst", "rst"),
    ("rtf", "rtf"),
    ("s5", "s5"),
    ("t2t", "t2t"),
    ("tei", "tei"),
    ("tex", "latex"),
    ("texi", "texinfo"),
    ("texinfo", "texinfo"),
    ("text", "markdown"),
    ("textile", "textile"),
    ("tsv", "tsv"),
    ("txt", "markdown"),
    ("typ", "typst"),
    ("wiki", "mediawiki"),
    ("xhtml", "html"),
    ("xls", "xls"),
    ("xlsx", "xlsx"),
    ("xml", "xml"),
    ("zip", "zip"),
];

fn deduce(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if matches!(extension.as_bytes(), [b'1'..=b'9']) {
        return Some("man");
    }
    EXTENSIONS
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, format)| *format)
}

fn is_file(path: &&PathBuf) -> bool {
    path.as_os_str() != "-"
}

/// The first format that a file name tells, or `default` with a warning when
/// there are file names but none tells one.
fn deduce_or(files: &[PathBuf], default: &'static str, warnings: &mut Vec<String>) -> &'static str {
    let mut names = files.iter().filter(is_file).peekable();
    let Some(first) = names.peek().copied() else {
        return default;
    };
    names.find_map(|path| deduce(path)).unwrap_or_else(|| {
        let extension = first
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()))
            .unwrap_or_default();
        warnings.push(format!(
            "Could not deduce format from file extension {extension}\n  Defaulting to {default}"
        ));
        default
    })
}

/// The format to make a PDF from, if the output is one: its name ends in
/// `.pdf`, or the format is `pdf`.
pub(crate) fn pdf_source(
    requested: Option<&str>,
    output: Option<&Path>,
    engine: Option<&str>,
) -> Result<Option<String>, Failure> {
    let has_extension = output
        .and_then(Path::extension)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if !has_extension && requested != Some("pdf") {
        return Ok(None);
    }
    let requested = requested.filter(|format| *format != "pdf");
    let (name, extensions) = requested.map_or((None, ""), |format| {
        let (name, extensions) = format.split_at(format.find(['+', '-']).unwrap_or(format.len()));
        (Some(name.to_lowercase()), extensions)
    });
    folio_formats::pdf::intermediate_format(engine, name.as_deref())
        .map(|format| Some(format!("{}{extensions}", name.as_deref().unwrap_or(format))))
        .map_err(|message| Failure::new(4, message))
}

/// Resolve the format named with `-f` or `-t`, or deduce it from file names.
pub(crate) fn resolve(
    requested: Option<&str>,
    files: &[PathBuf],
    direction: Direction,
    registry: &FormatRegistry,
    warnings: &mut Vec<String>,
) -> Result<(String, FormatOptions), Failure> {
    let default = match direction {
        Direction::Input => "markdown",
        Direction::Output => "html",
    };
    let paths = |name: &PathBuf| match direction {
        Direction::Input => input_path(name).into_owned(),
        Direction::Output => name.clone(),
    };
    let requested = requested.unwrap_or_else(|| {
        let files = files.iter().map(paths).collect::<Vec<_>>();
        deduce_or(&files, default, warnings)
    });
    match requested.split(['+', '-']).next() {
        Some("asciidoctor") => {
            warnings.push("Deprecated: asciidoctor. use asciidoc instead".into());
        }
        Some("markdown_github") => {
            warnings.push("Deprecated: markdown_github. Use gfm instead.".into());
        }
        _ => {}
    }
    parse(requested, direction, registry)
}

fn parse(
    requested: &str,
    direction: Direction,
    registry: &FormatRegistry,
) -> Result<(String, FormatOptions), Failure> {
    if requested.to_ascii_lowercase().ends_with(".lua") {
        return Err(failure::lua_format(requested));
    }
    // The names of formats and extensions are read without regard to case.
    let requested = requested.to_lowercase();
    let requested = requested.as_str();
    let base = requested.split(['+', '-']).next().unwrap_or_default();
    if base.is_empty() {
        let message = format!("Error parsing format '{requested}': no name");
        return Err(Failure::new(20, message));
    }
    let (status, kind) = match direction {
        Direction::Input => (21, "input"),
        Direction::Output => (22, "output"),
    };
    let canonical = registry
        .canonical_name(direction, base)
        // See `pdf_source`.
        .filter(|name| *name != "pdf")
        .ok_or_else(|| {
            let hint = match (direction, base) {
                (Direction::Input, "doc") => {
                    "\nFolioforge can convert from DOCX, but not from DOC.\nTry using Word to save your DOC file as DOCX, and convert that."
                }
                (Direction::Output, "doc") => {
                    "\nFolioforge can convert to DOCX, but not to DOC."
                }
                (Direction::Input, "pdf") => {
                    "\nFolioforge can convert to PDF, but not from PDF."
                }
                (Direction::Output, "pdf") => {
                    "\nTo create a PDF, use -t latex, beamer, context, ms, html5 or typst\nand an output file whose name ends in .pdf."
                }
                _ => "",
            };
            Failure::new(status, format!("Unknown {kind} format '{base}'{hint}"))
        })?;
    let mut options = FormatOptions::default();
    let mut rest = &requested[base.len()..];
    while let Some(sign) = rest.chars().next() {
        let name = rest[1..].split(['+', '-']).next().unwrap_or_default();
        options.extensions.push(ExtensionOverride {
            name: match name {
                "lhs" => "literate_haskell",
                name => name,
            }
            .to_owned(),
            enabled: sign == '+',
        });
        rest = &rest[1 + name.len()..];
    }
    registry
        .validate_options(direction, base, &options)
        .map_err(|error| Failure::new(23, error.to_string()))?;
    // Of an extension with both signs, the plus counts, in whatever order.
    options.extensions.sort_by_key(|change| change.enabled);
    Ok((canonical.to_owned(), options))
}

#[cfg(test)]
mod tests {
    use super::{pdf_source, resolve};
    use folio_formats::extensions::Extensions;
    use folio_formats::registry::{Direction, FormatRegistry};

    fn output(requested: Option<&str>, files: &[&str]) -> (Result<String, i32>, usize) {
        let mut warnings = Vec::new();
        let files = files.iter().map(Into::into).collect::<Vec<_>>();
        let format = resolve(
            requested,
            &files,
            Direction::Output,
            &FormatRegistry::builtins(),
            &mut warnings,
        );
        (
            format.map(|(name, _)| name).map_err(|error| error.status),
            warnings.len(),
        )
    }

    #[test]
    fn a_pdf_is_made_from_the_requested_format_or_the_one_of_the_engine() {
        let source = |requested, output: &str, engine| {
            pdf_source(requested, Some(output.as_ref()), engine).map_err(|error| error.status)
        };
        let from = |name: &str| Ok(Some(name.to_owned()));
        assert_eq!(source(None, "a.PDF", None), from("latex"));
        assert_eq!(source(None, "a.pdf", Some("groff")), from("ms"));
        assert_eq!(source(Some("pdf"), "-", Some("typst")), from("typst"));
        assert_eq!(
            source(Some("Beamer-smart"), "a.pdf", None),
            from("beamer-smart")
        );
        assert_eq!(source(Some("html"), "a.pdf", None), from("html"));
        assert_eq!(source(Some("latex"), "a.tex", Some("groff")), Ok(None));
        for format in ["rst", "html4+nonesuch", "nonesuch", "epub", "pdf+smart"] {
            assert_eq!(source(Some(format), "a.pdf", None), Err(4), "{format}");
        }
        assert_eq!(source(Some("html"), "a.pdf", Some("xelatex")), Err(4));
        assert_eq!(output(Some("PDF"), &["a.txt"]), (Err(22), 0));
    }

    #[test]
    fn an_extension_with_both_signs_is_on() {
        for changes in ["+smart-smart", "-smart+smart", "-smart+smart-smart"] {
            let format = format!("rst{changes}-east_asian_line_breaks");
            let registry = FormatRegistry::builtins();
            let (_, options) = resolve(
                Some(&format),
                &[],
                Direction::Input,
                &registry,
                &mut Vec::new(),
            )
            .unwrap();
            let extensions = Extensions::of_reader("rst", &options).unwrap();
            assert!(extensions.has("smart"), "{changes}");
            assert!(!extensions.has("east_asian_line_breaks"));
        }
    }

    #[test]
    fn formats_come_from_the_request_or_a_file_name() {
        assert_eq!(output(None, &["a.TEX"]), (Ok("latex".into()), 0));
        assert_eq!(output(None, &["a.3"]), (Ok("man".into()), 0));
        assert_eq!(output(None, &["a.markua"]), (Ok("markua".into()), 0));
        assert_eq!(output(None, &["a.xls"]), (Err(22), 0));
        assert_eq!(output(None, &["a.zip"]), (Err(22), 0));
        assert_eq!(output(None, &["-"]), (Ok("html".into()), 0));
        assert_eq!(output(None, &["a.unknown"]), (Ok("html".into()), 1));
        assert_eq!(output(Some("rst"), &["a.tex"]), (Ok("rst".into()), 0));
        assert_eq!(output(Some("nonesuch"), &[]), (Err(22), 0));
        assert_eq!(output(Some("html+nonesuch"), &[]), (Err(23), 0));
        assert_eq!(output(Some("html+"), &[]), (Err(23), 0));
    }
}
