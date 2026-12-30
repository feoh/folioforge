//! Writer for nbformat 4.5 notebooks.
//!
//! Blocks that came out of a notebook go back into cells of their kind; what
//! lies between them becomes Markdown cells.
use super::images::for_each_image;
use super::json::{self, JsonValue};
use super::reader::invalid;
use crate::common::media::stored;
use crate::layout::blocks::is_uri;
use crate::registry::{ArtifactSink, ExtensionOverride, FormatError, FormatOptions, Writer};
use base64::Engine;
use folio_core::model::{Attr, Block, DiagnosticCode, Document, Inline, MediaAsset, MetaValue};
use folio_core::resource::{ConversionContext, ResolvedResource};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BASE64_LINE: usize = 76;

type Object = BTreeMap<String, JsonValue>;
/// The MIME type, if known, and base64 text of an image.
type Media = (Option<String>, JsonValue);

pub struct IpynbWriter;

impl Writer for IpynbWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut metadata = Object::new();
        if let Some(MetaValue::Map(jupyter)) = document.metadata.get("jupyter") {
            for (key, value) in jupyter {
                if key != "nbformat" && key != "nbformat_minor" {
                    metadata.insert(key.clone(), metadata_value(value, options, context));
                }
            }
        }
        let mut writer = CellWriter {
            document,
            options,
            context,
            cells: Vec::new(),
        };
        writer.cells(&document.blocks)?;
        let notebook = object([
            ("cells", JsonValue::Array(writer.cells)),
            ("metadata", JsonValue::Object(metadata)),
            ("nbformat", 4.into()),
            ("nbformat_minor", 5.into()),
        ]);
        let output = json::encode_pretty(&JsonValue::Object(notebook)).map_err(invalid)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| invalid(format!("failed writing output: {error}")))
    }
}

struct CellWriter<'a> {
    document: &'a Document,
    options: &'a FormatOptions,
    context: &'a mut ConversionContext,
    cells: Vec<JsonValue>,
}

impl CellWriter<'_> {
    fn cells(&mut self, mut blocks: &[Block]) -> Result<(), FormatError> {
        while let Some((block, rest)) = blocks.split_first() {
            match block {
                Block::Div(attr, children) if has_class(attr, "cell") => {
                    if has_class(attr, "markdown") {
                        self.markdown_cell(attr, children)?;
                    } else if has_class(attr, "code") {
                        self.code_cell(attr, children)?;
                    } else if has_class(attr, "raw") {
                        self.raw_cell(attr, children);
                    } else {
                        blocks = self.loose_blocks(blocks)?;
                        continue;
                    }
                }
                Block::CodeBlock(attr, code) if has_class(attr, "code") => {
                    self.push_code_cell(attr, code, Vec::new());
                }
                _ => {
                    blocks = self.loose_blocks(blocks)?;
                    continue;
                }
            }
            blocks = rest;
        }
        Ok(())
    }

    /// Put the first block and those up to the next cell into a Markdown cell
    /// and return the remaining ones.
    fn loose_blocks<'b>(&mut self, blocks: &'b [Block]) -> Result<&'b [Block], FormatError> {
        let end = blocks
            .iter()
            .skip(1)
            .position(|block| match block {
                Block::Div(attr, _) => has_class(attr, "cell"),
                Block::CodeBlock(attr, _) => has_class(attr, "code"),
                _ => false,
            })
            .map_or(blocks.len(), |index| index + 1);
        self.markdown_cell(&Attr::empty(), &blocks[..end])?;
        Ok(&blocks[end..])
    }

    fn markdown_cell(&mut self, attr: &Attr, blocks: &[Block]) -> Result<(), FormatError> {
        let mut blocks = blocks.to_vec();
        let mut attachments = Object::new();
        for_each_image(&mut blocks, &mut |target| {
            if is_uri(&target.url) {
                return Ok(());
            }
            if !attachments.contains_key(&target.url) {
                let Some((mime, data)) = self.media(&target.url)? else {
                    return Ok(());
                };
                let mime = mime.unwrap_or_else(|| "application/octet-stream".to_owned());
                attachments.insert(
                    target.url.clone(),
                    JsonValue::Object(BTreeMap::from([(mime, data)])),
                );
            }
            target.url.insert_str(0, "attachment:");
            Ok::<_, FormatError>(())
        })?;
        let source = crate::md::writer::fragment_with_line_ends(
            "ipynb",
            &blocks,
            self.options,
            self.context,
        )?;
        let mut cell = object([
            ("cell_type", "markdown".into()),
            ("source", lines(source.trim_end())),
            ("metadata", JsonValue::Object(attributes(attr))),
        ]);
        if !attachments.is_empty() {
            cell.insert("attachments".to_owned(), JsonValue::Object(attachments));
        }
        self.push_cell(attr, cell);
        Ok(())
    }

    fn code_cell(&mut self, attr: &Attr, blocks: &[Block]) -> Result<(), FormatError> {
        let (code, rest) = match blocks.split_first() {
            Some((Block::CodeBlock(_, code), rest)) => (code.as_str(), rest),
            _ => ("", blocks),
        };
        let mut outputs = Vec::new();
        for block in rest {
            if let Block::Div(attr, blocks) = block
                && let Some(output) = self.output(attr, blocks)?
            {
                outputs.push(JsonValue::Object(output));
            }
        }
        self.push_code_cell(attr, code, outputs);
        Ok(())
    }

    fn push_code_cell(&mut self, attr: &Attr, code: &str, outputs: Vec<JsonValue>) {
        let cell = object([
            ("cell_type", "code".into()),
            (
                "execution_count",
                execution_count(attr).map_or(JsonValue::Null, JsonValue::from),
            ),
            ("metadata", JsonValue::Object(attributes(attr))),
            ("outputs", JsonValue::Array(outputs)),
            ("source", lines(code)),
        ]);
        self.push_cell(attr, cell);
    }

    /// A raw cell holds a single format; anything else has no notebook form.
    fn raw_cell(&mut self, attr: &Attr, blocks: &[Block]) {
        let [(format, source)] = &joined_raw_blocks(blocks)[..] else {
            return;
        };
        let Some(format) = format else {
            return;
        };
        let lower = format.to_lowercase();
        let mime = match lower.as_str() {
            "html" | "html4" | "html5" | "s5" | "slidy" | "slideous" | "dzslides" | "revealjs" => {
                "text/html"
            }
            "latex" => "text/latex",
            "markdown" => "text/markdown",
            "rst" => "text/restructuredtext",
            "asciidoc" => "text/asciidoc",
            _ => format,
        };
        let metadata = if *format == "ipynb" {
            Object::new()
        } else {
            object([("raw_mimetype", mime.into())])
        };
        let cell = object([
            ("cell_type", "raw".into()),
            ("metadata", JsonValue::Object(metadata)),
            ("source", lines(source)),
        ]);
        self.push_cell(attr, cell);
    }

    fn push_cell(&mut self, attr: &Attr, mut cell: Object) {
        let id = if attr.identifier.is_empty() {
            random_id()
        } else {
            attr.identifier.clone()
        };
        cell.insert("id".to_owned(), JsonValue::String(id));
        self.cells.push(JsonValue::Object(cell));
    }

    fn output(&mut self, attr: &Attr, blocks: &[Block]) -> Result<Option<Object>, FormatError> {
        let classes = attr.classes.iter().map(String::as_str).collect::<Vec<_>>();
        let content = match blocks {
            [Block::CodeBlock(_, content)] => Some(content),
            _ => None,
        };
        let value = |key: &str| {
            let pair = attr.key_values.iter().find(|(name, _)| name == key);
            JsonValue::from(pair.map_or("", |(_, value)| value.as_str()))
        };
        Ok(match (classes.as_slice(), content) {
            (["output", "stream", name], Some(content)) => Some(object([
                ("output_type", "stream".into()),
                ("name", (*name).into()),
                ("text", lines(content)),
            ])),
            (["output", "error"], Some(content)) => Some(object([
                ("output_type", "error".into()),
                ("ename", value("ename")),
                ("evalue", value("evalue")),
                ("traceback", lines(content)),
            ])),
            (["output", kind @ ("execute_result" | "display_data")], _) => {
                let mut metadata = attributes(attr);
                let mut data = Object::new();
                self.mime_bundle(blocks, &mut metadata, &mut data)?;
                let mut output = object([
                    ("output_type", (*kind).into()),
                    ("metadata", JsonValue::Object(metadata)),
                    ("data", JsonValue::Object(data)),
                ]);
                if *kind == "execute_result" {
                    let count = execution_count(attr).unwrap_or(0);
                    output.insert("execution_count".to_owned(), count.into());
                }
                Some(output)
            }
            _ => None,
        })
    }

    fn mime_bundle(
        &mut self,
        blocks: &[Block],
        metadata: &mut Object,
        data: &mut Object,
    ) -> Result<(), FormatError> {
        for block in blocks {
            match block {
                Block::Div(_, inner) => self.mime_bundle(inner, metadata, data)?,
                Block::Para(content) => {
                    if let [Inline::Image(attr, _, target)] = content.as_slice() {
                        if let Some((Some(mime), content)) = self.media(&target.url)? {
                            for (key, value) in attributes(attr) {
                                metadata.entry(key).or_insert(value);
                            }
                            data.insert(mime, content);
                        }
                    }
                }
                Block::CodeBlock(attr, code) if *attr == Attr::empty() => {
                    data.insert("text/plain".to_owned(), lines(code));
                }
                Block::CodeBlock(attr, code) if attr.classes == ["json"] => {
                    if let Ok(value) = json::parse(code) {
                        data.insert("application/json".to_owned(), value);
                    }
                }
                _ => {}
            }
        }
        for (format, source) in joined_raw_blocks(blocks) {
            let mime = match format {
                Some("html") => "text/html",
                Some("latex") => "text/latex",
                Some("markdown") => "text/markdown",
                _ => continue,
            };
            data.insert(mime.to_owned(), lines(&source));
        }
        Ok(())
    }

    /// The MIME type and base64 text of an image the document refers to, or
    /// `None` with a warning if the document may not use it.
    fn media(&mut self, url: &str) -> Result<Option<Media>, FormatError> {
        let asset: MediaAsset = match stored(self.document, url) {
            Some(asset) => asset.clone(),
            None => match self.context.resolve(url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => asset,
                Ok(ResolvedResource::Remote(_)) => {
                    return Err(FormatError::missing_resource("ipynb", url));
                }
                Err(error) => match error.code {
                    DiagnosticCode::ResourceNotFound => {
                        return Err(FormatError::missing_resource("ipynb", url));
                    }
                    DiagnosticCode::ResourceDenied => {
                        self.context.warn(
                            error.code,
                            format!("could not fetch resource {url}: {}", error.message),
                            None,
                        );
                        return Ok(None);
                    }
                    _ => return Err(invalid(format!("could not read image {url}: {error}"))),
                },
            },
        };
        let mut encoded = String::new();
        let digits = base64::engine::general_purpose::STANDARD.encode(&asset.bytes);
        let mut rest = digits.as_str();
        // No data are one empty line.
        while !rest.is_empty() || encoded.is_empty() {
            let (line, tail) = rest.split_at(rest.len().min(BASE64_LINE));
            encoded.push_str(line);
            encoded.push('\n');
            rest = tail;
        }
        // The same bytes may be stored under names of different types. Another
        // notebook says which type each name has.
        let named = || {
            let extension = Path::new(url).extension()?.to_str()?;
            mime_of_extension(&extension.to_ascii_lowercase())
        };
        let given = self.document.media.type_of(url);
        let mime = given
            .or_else(named)
            .map(str::to_owned)
            .or(asset.media_type);
        Ok(Some((mime, JsonValue::String(encoded))))
    }
}

fn mime_of_extension(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "avif" => "image/avif",
        "bmp" => "image/x-ms-bmp",
        "gif" => "image/gif",
        "jpeg" | "jpg" => "image/jpeg",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "emf" => "image/x-emf",
        "eps" | "ps" => "application/postscript",
        "ico" => "image/vnd.microsoft.icon",
        "json" => "application/json",
        "mp4" => "video/mp4",
        "tif" | "tiff" => "image/tiff",
        "txt" => "text/plain",
        "wmf" => "image/x-wmf",
        _ => return None,
    })
}

/// Raw blocks of one format that follow each other count as one block. Other
/// blocks are reported without a format.
fn joined_raw_blocks(blocks: &[Block]) -> Vec<(Option<&str>, String)> {
    let mut joined: Vec<(Option<&str>, String)> = Vec::new();
    for block in blocks {
        match block {
            Block::RawBlock(format, source) => match joined.last_mut() {
                Some((Some(last), text)) if *last == format => {
                    text.push('\n');
                    text.push_str(source);
                }
                _ => joined.push((Some(format), source.clone())),
            },
            _ => joined.push((None, String::new())),
        }
    }
    joined
}

fn has_class(attr: &Attr, name: &str) -> bool {
    attr.classes.iter().any(|class| class == name)
}

/// The attributes as cell or output metadata. Values are JSON if they parse as
/// such and strings otherwise; the execution count has its own field.
fn attributes(attr: &Attr) -> Object {
    let mut pairs = Object::new();
    for (key, text) in &attr.key_values {
        let value = json::parse(text).unwrap_or_else(|_| text.as_str().into());
        pairs.entry(key.clone()).or_insert(value);
    }
    pairs.remove("execution_count");
    pairs
}

fn execution_count(attr: &Attr) -> Option<i64> {
    let (_, value) = attr
        .key_values
        .iter()
        .find(|(key, _)| key == "execution_count")?;
    let digits = value.trim();
    (!digits.starts_with('+')).then(|| digits.parse().ok())?
}

fn lines(text: &str) -> JsonValue {
    JsonValue::Array(text.split_inclusive('\n').map(JsonValue::from).collect())
}

fn object<const N: usize>(members: [(&str, JsonValue); N]) -> Object {
    members
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// Notebook metadata has no markup, so that inlines and blocks are written as
/// plain text.
fn metadata_value(
    value: &MetaValue,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> JsonValue {
    match value {
        MetaValue::Map(values) => JsonValue::Object(
            values
                .iter()
                .map(|(key, value)| (key.clone(), metadata_value(value, options, context)))
                .collect(),
        ),
        MetaValue::List(values) => JsonValue::Array(
            values
                .iter()
                .map(|value| metadata_value(value, options, context))
                .collect(),
        ),
        MetaValue::Bool(value) => JsonValue::Bool(*value),
        MetaValue::String(text) => {
            let mut inlines = Vec::new();
            for (index, word) in text.split([' ', '\t', '\n', '\r']).enumerate() {
                if index > 0 && inlines.last() != Some(&Inline::Space) {
                    inlines.push(Inline::Space);
                }
                if !word.is_empty() {
                    inlines.push(Inline::Str(word.to_owned()));
                }
            }
            plain_inlines(inlines, options, context)
        }
        MetaValue::Inlines(inlines) => plain_inlines(inlines.clone(), options, context),
        MetaValue::Blocks(blocks) if blocks.is_empty() => "".into(),
        MetaValue::Blocks(blocks) => plain_text(blocks.clone(), options, context).as_str().into(),
    }
}

fn plain_inlines(
    inlines: Vec<Inline>,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> JsonValue {
    let text = plain_text(vec![Block::Plain(inlines)], options, context);
    text.trim_end().into()
}

fn plain_text(
    blocks: Vec<Block>,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> String {
    let fragment_options = FormatOptions {
        wrap: options.wrap,
        columns: options.columns,
        extensions: vec![ExtensionOverride {
            name: "strikeout".into(),
            enabled: false,
        }],
        ..FormatOptions::default()
    };
    let mut document = Document::empty();
    document.blocks = blocks;
    crate::md::writer::plain::render(&document, &fragment_options, context).unwrap_or_default()
}

/// A version 4 UUID for a cell without an identifier.
fn random_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let count = NEXT.fetch_add(1, Ordering::Relaxed);
    let digest = Sha1::digest(format!("{time}-{}-{count}", std::process::id()));
    let mut hex = String::with_capacity(36);
    for (index, byte) in digest[..16].iter().enumerate() {
        let byte = match index {
            6 => 0x40 | (byte & 0x0f),
            8 => 0x80 | (byte & 0x3f),
            _ => *byte,
        };
        if matches!(index, 4 | 6 | 8 | 10) {
            hex.push('-');
        }
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
