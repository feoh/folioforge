//! Which formats a conversion reads and writes.

use crate::failure::Failure;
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
    let requested = requested.unwrap_or_else(|| deduce_or(files, default, warnings));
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
        return Err(Failure::new(
            84,
            format!("cannot use {requested:?}: Folioforge does not support Lua formats"),
        ));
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
    Ok((canonical.to_owned(), options))
}

#[cfg(test)]
mod tests {
    use super::resolve;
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
