//! Reading the inputs of a conversion into one document.

use crate::MAX_INPUT_BYTES;
use crate::failure::{self, Failure};
use folio_core::model::DiagnosticCode;
use folio_core::model::{Attr, Document, Inline};
use folio_core::named_file::{NamedFile, input_path};
use folio_formats::ConversionContext;
use folio_formats::passes::name_identifier;
use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::walk::{self, Part};
use std::env;
use std::fs::File;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};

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

/// The directory that holds the first input.
pub(crate) fn directory(input: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = input.filter(|path| path.as_os_str() != "-") {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty() && parent.is_dir())
        {
            return Ok(parent.to_owned());
        }
    }
    env::current_dir().map_err(|error| format!("cannot determine current directory: {error}"))
}

/// Go on with this input.
fn set_source(context: &mut ConversionContext, name: &Path) -> Result<(), String> {
    context
        .set_source(
            &directory(Some(&input_path(name)))?,
            &name.to_string_lossy(),
        )
        .map_err(|error| error.to_string())?;
    set_include_base(context, name);
    Ok(())
}

/// Pandoc puts the names of included files after the directory in the address of
/// an input, and finds none there, because it takes that for a path.
pub(crate) fn set_include_base(context: &mut ConversionContext, name: &Path) {
    if let Some(base) = name.parent().filter(|base| !base.as_os_str().is_empty())
        && *name != *input_path(name)
    {
        context.set_include_base(base);
    }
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

/// Read a file or its `file:` address, `-` for standard input.
fn read_bytes(name: &Path) -> Result<Vec<u8>, Failure> {
    let path = match NamedFile::of_input(name) {
        NamedFile::Remote => return Err(failure::remote(&name.to_string_lossy())),
        NamedFile::Path(path) => path,
        NamedFile::Data(_) => name.to_owned(),
    };
    if path.as_os_str() != "-" {
        return Ok(File::open(&path)
            .and_then(|file| {
                if file.metadata()?.is_dir() {
                    return Err(io::Error::other("is a directory"));
                }
                Ok(file)
            })
            .map_err(|error| format!("cannot open input {}: {error}", path.display()))
            .and_then(read_bounded)?);
    }
    if io::stdin().is_terminal() {
        return Err(Failure::new(
            1,
            "stdin is a terminal; provide an input file or pipe bytes",
        ));
    }
    Ok(read_bounded(io::stdin().lock())?)
}

fn is_binary(format: &str) -> bool {
    matches!(format, "docx" | "epub" | "odt" | "pptx" | "xlsx")
}

/// Text that is not UTF-8 is read as Latin-1, with a warning.
fn decode(path: &Path, bytes: Vec<u8>, context: &mut ConversionContext) -> String {
    String::from_utf8(bytes).unwrap_or_else(|error| {
        context.warn(
            DiagnosticCode::InvalidEncoding,
            format!(
                "{} is not UTF-8 encoded: falling back to latin1.",
                path.display()
            ),
            None,
        );
        error.into_bytes().into_iter().map(char::from).collect()
    })
}

/// The options for a tab stop of zero. Only the Markdown readers count
/// indentation with it, so that it makes code of almost everything.
fn without_tab_stop(format: &str, options: &FormatOptions) -> FormatOptions {
    FormatOptions {
        preserve_tabs: true,
        tab_stop: options.tab_stop.filter(|_| format.starts_with("markdown")),
        ..options.clone()
    }
}

/// Read all inputs into one document. Text inputs form one text unless each
/// is to be parsed on its own; packages are always read one by one.
pub(crate) fn read(
    registry: &FormatRegistry,
    format: &str,
    inputs: &[PathBuf],
    file_scope: bool,
    drop_tabs: bool,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<Document, Failure> {
    let kept_tabs;
    let options = if options.tab_stop == Some(0) {
        kept_tabs = without_tab_stop(format, options);
        &kept_tabs
    } else {
        options
    };
    let standard_input = [PathBuf::from("-")];
    let inputs = if inputs.is_empty() {
        &standard_input
    } else {
        inputs
    };
    if is_binary(format) {
        let mut documents = Vec::new();
        for path in inputs {
            set_source(context, path)?;
            let bytes = read_bytes(path)?;
            documents.push(parse(registry, format, &bytes, options, context)?);
        }
        return Ok(join(documents));
    }
    let mut texts = Vec::new();
    for path in inputs {
        let bytes = read_bytes(path)?;
        let mut text = decode(path, bytes, context);
        if drop_tabs && !matches!(format, "json" | "native" | "ipynb" | "man" | "t2t" | "tsv") {
            text.retain(|ch| ch != '\t');
        }
        texts.push(text);
    }
    if file_scope && inputs.len() > 1 {
        let mut documents = Vec::new();
        for (path, text) in inputs.iter().zip(texts) {
            set_source(context, path)?;
            let mut document = parse(registry, format, text.as_bytes(), options, context)?;
            let scope_name = |path: &Path| {
                let path = path.to_string_lossy();
                let path = if cfg!(windows) {
                    path.replace('\\', "/")
                } else {
                    path.into_owned()
                };
                name_identifier(&path.replace('/', "__"), format, &options.extensions)
            };
            scope_identifiers(&mut document, path, inputs, scope_name);
            documents.push(document);
        }
        return Ok(join(documents));
    }
    let text = if texts.len() == 1 {
        texts.remove(0)
    } else {
        // Only the filter that expands tabs completes the last line of an input.
        let completes = match format {
            "man" | "t2t" | "tsv" => false,
            "asciidoc" => true,
            _ => !options.preserve_tabs,
        };
        let mut lines = 0;
        let mut starts = Vec::new();
        let text = texts
            .into_iter()
            .zip(inputs)
            .map(|(mut text, path)| {
                if completes && !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push('\n');
                starts.push((lines, path.to_string_lossy().into_owned()));
                lines += text.bytes().filter(|byte| *byte == b'\n').count();
                text
            })
            .collect();
        context.set_input_lines(starts);
        text
    };
    if text.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!("input exceeds the {MAX_INPUT_BYTES} byte limit").into());
    }
    parse(registry, format, text.as_bytes(), options, context)
}

fn parse(
    registry: &FormatRegistry,
    format: &str,
    bytes: &[u8],
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<Document, Failure> {
    let normalized = if is_binary(format) {
        None
    } else {
        normalize_text(bytes, format, options)?
    };
    registry
        .reader(format)
        .map_err(|error| error.to_string())?
        .read(normalized.as_deref().unwrap_or(bytes), options, context)
        .map_err(|error| {
            let status = if error.resource_missing {
                99
            } else if error.file_access_denied {
                1
            } else {
                reader_failure_status(format)
            };
            Failure::new(status, error.to_string())
        })
}

/// Remove carriage returns, and expand tabs for the readers that do not
/// handle them themselves.
fn normalize_text(
    bytes: &[u8],
    format: &str,
    options: &FormatOptions,
) -> Result<Option<Vec<u8>>, String> {
    let limit = match format {
        "asciidoc" => folio_formats::asciidoc::MAX_SOURCE_BYTES,
        "org" => folio_formats::org::MAX_INPUT_BYTES,
        "rst" => folio_formats::rst::MAX_EXPANDED_BYTES,
        _ => MAX_INPUT_BYTES as usize,
    };
    if matches!(format, "asciidoc" | "org") && bytes.len() > limit {
        return Err(format!("{format}: input exceeds the {limit} byte limit"));
    }
    let handles_tabs = match format {
        "asciidoc" | "bits" | "djot" | "docbook" | "dokuwiki" | "fb2" | "ipynb" | "jats"
        | "latex" | "mdoc" | "mediawiki" | "native" | "pod" | "typst" | "xml" => true,
        "commonmark" | "commonmark_x" | "gfm" | "jira" | "markdown" | "markdown_github"
        | "markdown_mmd" | "markdown_phpextra" | "markdown_strict" | "org" | "tikiwiki" => false,
        "rst" if options.tab_stop.is_some() => false,
        _ => return Ok(None),
    };
    if !bytes.starts_with(b"\xef\xbb\xbf")
        && !bytes.iter().any(|byte| matches!(byte, b'\t' | b'\r'))
    {
        return Ok(None);
    }
    let tab_stop = (!handles_tabs && !options.preserve_tabs).then(|| options.tab_stop.unwrap_or(4));
    normalize_tabbed_input(bytes, tab_stop, format, limit).map(Some)
}

/// One document with the contents of all of them. Metadata of later ones wins.
fn join(documents: Vec<Document>) -> Document {
    let mut documents = documents.into_iter();
    let mut joined = documents.next().unwrap_or_else(Document::empty);
    for document in documents {
        joined.blocks.extend(document.blocks);
        joined.metadata.extend(document.metadata);
        for reference in document.media_references {
            if let Some(asset) = document.media.get(&reference.digest)
                && joined.media.insert(asset.clone()).is_ok()
            {
                let name = &reference.logical_path;
                if let Some(media_type) = document.media.type_of(name) {
                    joined.media.set_type(name.clone(), media_type.to_owned());
                }
                joined.media_references.push(reference);
            }
        }
    }
    joined
}

/// Prefix identifiers with the name of their file, and make links between
/// the inputs links within the joined document.
fn scope_identifiers(
    document: &mut Document,
    path: &Path,
    inputs: &[PathBuf],
    scope_name: impl Fn(&Path) -> String,
) {
    let own = scope_name(path);
    let others = inputs
        .iter()
        .map(|path| (path.to_string_lossy().into_owned(), scope_name(path)))
        .collect::<Vec<_>>();
    let prefix = |attr: &mut Attr| {
        if !attr.identifier.is_empty() {
            attr.identifier = scoped(&own, &attr.identifier);
        }
    };
    walk::blocks(&mut document.blocks, &mut |part| match part {
        Part::BlockAttributes(attr) => prefix(attr),
        Part::Inline(Inline::Code(attr, _) | Inline::Span(attr, _) | Inline::Image(attr, _, _)) => {
            prefix(attr);
        }
        Part::Inline(Inline::Link(attr, _, target)) => {
            prefix(attr);
            let (file, fragment) = target
                .url
                .split_once('#')
                .map_or((target.url.as_str(), None), |(file, fragment)| {
                    (file, Some(fragment))
                });
            let name = percent_decode(file);
            let scope = if file.is_empty() {
                Some(&own)
            } else {
                others
                    .iter()
                    .find(|(input, _)| *input == name)
                    .map(|(_, scope)| scope)
            };
            if let Some(scope) = scope {
                target.url = format!("#{}", scoped(scope, fragment.unwrap_or_default()));
            }
        }
        Part::Inline(_) | Part::FigureAttributes(_) | Part::RawBlock(_, _) => {}
    });
}

fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let escaped = (first == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(escaped.unwrap_or(first));
        rest = if escaped.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Join the name of a file and an identifier in it. A name without letters
/// adds nothing.
fn scoped(scope: &str, identifier: &str) -> String {
    match (scope, identifier) {
        ("", name) | (name, "") => name.to_owned(),
        _ => format!("{scope}__{identifier}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_tabbed_input, percent_decode, scoped};

    #[test]
    fn scoped_identifiers_follow_the_name_of_the_file() {
        assert_eq!(scoped("sub__a.md", "one"), "sub__a.md__one");
        assert_eq!(scoped("sub__a.md", ""), "sub__a.md");
        assert_eq!(scoped("", "one"), "one");
        assert_eq!(percent_decode("s%20p%zz%"), "s p%zz%");
    }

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
}
