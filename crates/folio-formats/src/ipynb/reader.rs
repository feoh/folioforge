//! Reader for Jupyter's nbformat 3 and 4 JSON.
use super::images::for_each_image;
use super::json::{self, JsonValue};
use super::output;
use crate::markdown::{MarkdownOptions, parse as parse_markdown};
use crate::md::reader::normalize_source;
use crate::registry::{FormatError, FormatOptions, Reader};
use base64::Engine;
use folio_core::model::DiagnosticCode;
use folio_core::model::{Attr, Block, Document, Inline, MediaReference, MetaValue, Target};
use folio_core::resource::{ConversionContext, validate_media_name};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;

const FORMAT: &str = "ipynb";
const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CELLS: usize = 100_000;

type Object = BTreeMap<String, JsonValue>;

pub struct IpynbReader;

impl Reader for IpynbReader {
    fn supports_extension(&self, name: &str) -> bool {
        MarkdownOptions::for_format(FORMAT).is_ok_and(|options| options.supports_extension(name))
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(invalid("notebook exceeds the 32 MiB limit"));
        }
        let source = std::str::from_utf8(source)
            .map_err(|error| invalid(format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(invalid("tab stop must be greater than zero"));
        }
        let mut markdown = MarkdownOptions::for_format(FORMAT)
            .and_then(|profile| profile.apply_overrides(&options.extensions))
            .map_err(|error| invalid(error.to_string()))?;
        markdown.tab_stop = tab_stop;

        let notebook = json::parse(source).map_err(invalid)?;
        let notebook = object(&notebook, "notebook")?;
        let major = notebook
            .get("nbformat")
            .ok_or_else(|| invalid("missing nbformat"))
            .and_then(|value| integer(value, "nbformat"))?;
        let minor = notebook
            .get("nbformat_minor")
            .map_or(Ok(0), |value| integer(value, "nbformat_minor"))?;
        if major > 4 {
            return Err(invalid(format!("unsupported nbformat {major}")));
        }
        let mut metadata = notebook
            .get("metadata")
            .map(|value| object(value, "notebook metadata"))
            .transpose()?
            .into_iter()
            .flatten()
            .map(|(key, value)| Ok((key.clone(), metadata_value(value)?)))
            .collect::<Result<BTreeMap<_, _>, FormatError>>()?;
        let language = kernel_language(&metadata);
        for (key, value) in [("nbformat", major), ("nbformat_minor", minor)] {
            metadata.insert(key.to_owned(), MetaValue::String(value.to_string()));
        }
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        document
            .metadata
            .insert("jupyter".to_owned(), MetaValue::Map(metadata));

        let converted;
        let cells = if major == 4 {
            array(notebook.get("cells"), "cells")?
        } else {
            converted = super::v3::cells(notebook)?;
            &converted
        };
        if cells.len() > MAX_CELLS {
            return Err(invalid("notebook exceeds the 100000-cell limit"));
        }
        let mut reader = CellReader {
            markdown,
            language,
            context,
            document,
        };
        for cell in cells {
            let block = reader.cell(cell)?;
            reader.document.blocks.push(block);
        }
        let mut document = reader.document;
        output::select(
            &mut document.blocks,
            options.ipynb_output,
            options.ipynb_target_format.as_deref().unwrap_or_default(),
        );
        Ok(document)
    }
}

struct CellReader<'a> {
    markdown: MarkdownOptions,
    language: String,
    context: &'a mut ConversionContext,
    document: Document,
}

impl CellReader<'_> {
    fn cell(&mut self, value: &JsonValue) -> Result<Block, FormatError> {
        let cell = object(value, "cell")?;
        let kind = string(cell, "cell_type")?;
        let source = text(member(cell, "source")?)?;
        let identifier = match cell.get("id") {
            None | Some(JsonValue::Null) => String::new(),
            Some(_) => string(cell, "id")?.to_owned(),
        };
        let metadata = object(member(cell, "metadata")?, "cell metadata")?;
        let mut key_values = attribute_pairs(metadata)?;
        if let Some(attachments) = cell.get("attachments") {
            self.attachments(&identifier, attachments)?;
        }
        let blocks = match kind {
            "markdown" => self.markdown_cell(&identifier, &source)?,
            "raw" => {
                let format = ["raw_mimetype", "format"]
                    .iter()
                    .find_map(|name| key_values.iter().find(|(key, _)| key == name))
                    .map_or(FORMAT, |(_, value)| raw_format(value));
                vec![Block::RawBlock(format.to_owned(), source)]
            }
            "code" => {
                if let Some(count) = optional_integer(cell, "execution_count")? {
                    key_values.insert(0, ("execution_count".to_owned(), count.to_string()));
                }
                let mut blocks = vec![Block::CodeBlock(class_attr(&[&self.language]), source)];
                for output in array(cell.get("outputs"), "outputs")? {
                    blocks.push(self.output(object(output, "cell output")?)?);
                }
                blocks
            }
            _ => return Err(invalid(format!("unsupported cell_type {kind:?}"))),
        };
        let mut attr = class_attr(&["cell", kind]);
        attr.identifier = identifier;
        attr.key_values = key_values;
        Ok(Block::Div(attr, blocks))
    }

    fn markdown_cell(
        &mut self,
        identifier: &str,
        source: &str,
    ) -> Result<Vec<Block>, FormatError> {
        if self.markdown.extension_enabled("raw_markdown") {
            return Ok(vec![Block::RawBlock(
                "markdown".to_owned(),
                source.to_owned(),
            )]);
        }
        // Tabs inside a cell only matter for indentation, whatever
        // `--preserve-tabs` says.
        let source = normalize_source(source, self.markdown.tab_stop, true).map_err(invalid)?;
        let mut parsed = parse_markdown(&source, &self.markdown)
            .map_err(|error| invalid(error.to_string()))?
            .document;
        crate::md::media::resolve_embedded_images(&mut parsed, self.context, FORMAT)?;
        for asset in parsed.media_references.drain(..) {
            self.document.media_references.push(asset);
        }
        for_each_image(&mut parsed.blocks, &mut |target| {
            if let Some(name) = target.url.strip_prefix("attachment:") {
                target.url = attachment_path(identifier, name);
            }
            Ok::<_, FormatError>(())
        })?;
        for reference in &self.document.media_references {
            if let Some(asset) = parsed.media.get(&reference.digest) {
                self.document
                    .media
                    .insert(asset.clone())
                    .map_err(|error| invalid(error.to_string()))?;
            }
        }
        if self.markdown.extension_enabled("east_asian_line_breaks") {
            crate::common::east_asian::remove_soft_breaks(&mut parsed);
        }
        Ok(parsed.blocks)
    }

    fn attachments(&mut self, identifier: &str, value: &JsonValue) -> Result<(), FormatError> {
        for (name, bundle) in object(value, "attachments")? {
            let bundle = object(bundle, "attachment MIME bundle")?;
            let Some((mime, payload)) = bundle.first_key_value() else {
                continue;
            };
            let bytes = payload_bytes(mime, payload)?;
            self.add_media(&attachment_path(identifier, name), mime, bytes)?;
        }
        Ok(())
    }

    fn output(&mut self, output: &Object) -> Result<Block, FormatError> {
        let kind = string(output, "output_type")?;
        let mut attr = class_attr(&["output", kind]);
        let blocks = match kind {
            "stream" => {
                attr.classes.push(string(output, "name")?.to_owned());
                vec![Block::CodeBlock(
                    Attr::empty(),
                    text(member(output, "text")?)?,
                )]
            }
            "execute_result" | "display_data" => {
                if kind == "execute_result" {
                    let count = integer(member(output, "execution_count")?, "execution_count")?;
                    attr.key_values
                        .push(("execution_count".to_owned(), count.to_string()));
                }
                self.mime_bundle(output)?
            }
            "error" => {
                for key in ["ename", "evalue"] {
                    attr.key_values
                        .push((key.to_owned(), string(output, key)?.to_owned()));
                }
                let mut traceback = String::new();
                for line in array(output.get("traceback"), "traceback")? {
                    traceback.push_str(
                        line.as_str()
                            .ok_or_else(|| invalid("traceback lines must be strings"))?,
                    );
                    traceback.push('\n');
                }
                vec![Block::CodeBlock(Attr::empty(), traceback)]
            }
            _ => return Err(invalid(format!("unsupported output_type {kind:?}"))),
        };
        Ok(Block::Div(attr, blocks))
    }

    fn mime_bundle(&mut self, output: &Object) -> Result<Vec<Block>, FormatError> {
        let metadata = output
            .get("metadata")
            .map(|value| object(value, "output metadata"))
            .transpose()?;
        let mut blocks = Vec::new();
        for (mime, payload) in object(member(output, "data")?, "MIME bundle")? {
            if is_json_mime(mime) {
                blocks.push(Block::CodeBlock(
                    class_attr(&["json"]),
                    json::encode(payload).map_err(invalid)?,
                ));
                continue;
            }
            // Every other representation must be text, even one that is skipped.
            let content = text(payload)?;
            if mime.starts_with("image/") || mime == "application/pdf" {
                let mut attr = Attr::empty();
                if let Some(JsonValue::Object(pairs)) = metadata.and_then(|all| all.get(mime)) {
                    attr.key_values = attribute_pairs(pairs)?;
                }
                let bytes = payload_bytes(mime, payload)?;
                let digest = format!("{:x}", Sha1::digest(&bytes));
                let url = match mime_extension(mime) {
                    Some(extension) => format!("{digest}.{extension}"),
                    None => digest,
                };
                self.add_media(&url, mime, bytes)?;
                let target = Target {
                    url,
                    title: String::new(),
                };
                blocks.push(Block::Para(vec![Inline::Image(attr, Vec::new(), target)]));
                continue;
            }
            match mime.as_str() {
                "text/html" => blocks.push(Block::RawBlock("html".to_owned(), content)),
                "text/latex" => blocks.push(Block::RawBlock("latex".to_owned(), content)),
                "text/markdown" => blocks.push(Block::RawBlock("markdown".to_owned(), content)),
                "text/plain" => blocks.push(Block::CodeBlock(Attr::empty(), content)),
                _ => {}
            }
        }
        Ok(blocks)
    }

    fn add_media(&mut self, path: &str, mime: &str, bytes: Vec<u8>) -> Result<(), FormatError> {
        if let Err(cause) = validate_media_name(path) {
            self.context.warn(
                DiagnosticCode::InvalidMediaPath,
                format!("skipped notebook media with the unsafe name {path:?}"),
                Some(cause),
            );
            return Ok(());
        }
        let asset = self
            .context
            .register_internal(path.to_owned(), Some(mime.to_owned()), bytes)
            .map_err(|error| invalid(error.to_string()))?;
        let digest = asset.digest;
        self.document
            .media
            .insert(asset)
            .map_err(|error| invalid(error.to_string()))?;
        self.document.media_references.push(MediaReference {
            logical_path: path.to_owned(),
            digest,
        });
        Ok(())
    }
}

/// Binary representations are base64. A payload that does not decode, such as
/// SVG markup, stands for itself.
fn payload_bytes(mime: &str, payload: &JsonValue) -> Result<Vec<u8>, FormatError> {
    if is_json_mime(mime) {
        return json::encode(payload)
            .map(String::into_bytes)
            .map_err(invalid);
    }
    let content = text(payload)?;
    if mime.starts_with("text/") {
        return Ok(content.into_bytes());
    }
    let digits = content.replace(['\n', '\r'], "");
    Ok(base64::engine::general_purpose::STANDARD
        .decode(digits)
        .unwrap_or_else(|_| content.into_bytes()))
}

fn is_json_mime(mime: &str) -> bool {
    mime == "application/json" || mime.ends_with("+json")
}

fn attachment_path(identifier: &str, name: &str) -> String {
    if identifier.is_empty() {
        name.to_owned()
    } else {
        format!("{identifier}-{name}")
    }
}

fn raw_format(mime: &str) -> &str {
    match mime {
        "text/html" | "slides" => "html",
        "text/latex" | "application/pdf" | "pdf" => "latex",
        "text/markdown" => "markdown",
        "text/x-rst" | "text/restructuredtext" => "rst",
        "text/asciidoc" => "asciidoc",
        _ => mime,
    }
}

fn class_attr(classes: &[&str]) -> Attr {
    let mut attr = Attr::empty();
    attr.classes = classes.iter().map(|class| (*class).to_owned()).collect();
    attr
}

/// Metadata as attributes: strings stand for themselves unless they would
/// read back as a number or a boolean, everything else is JSON.
fn attribute_pairs(metadata: &Object) -> Result<Vec<(String, String)>, FormatError> {
    metadata
        .iter()
        .map(|(key, value)| {
            let text = match value {
                JsonValue::String(text)
                    if !text.bytes().all(|byte| byte.is_ascii_digit())
                        && !matches!(text.as_str(), "true" | "false") =>
                {
                    text.clone()
                }
                _ => json::encode(value).map_err(invalid)?,
            };
            Ok((key.clone(), text))
        })
        .collect()
}

fn kernel_language(metadata: &BTreeMap<String, MetaValue>) -> String {
    match metadata.get("kernelspec") {
        Some(MetaValue::Map(kernel)) => match kernel.get("language") {
            Some(MetaValue::String(language)) => language.clone(),
            _ => "python".to_owned(),
        },
        _ => "python".to_owned(),
    }
}

fn metadata_value(value: &JsonValue) -> Result<MetaValue, FormatError> {
    match value {
        JsonValue::Null => Ok(MetaValue::String(String::new())),
        JsonValue::Bool(value) => Ok(MetaValue::Bool(*value)),
        JsonValue::Number(value) => value.meta_text().map(MetaValue::String).map_err(invalid),
        JsonValue::String(value) => Ok(MetaValue::String(value.clone())),
        JsonValue::Array(values) => values
            .iter()
            .map(metadata_value)
            .collect::<Result<Vec<_>, _>>()
            .map(MetaValue::List),
        JsonValue::Object(values) => values
            .iter()
            .map(|(key, value)| Ok((key.clone(), metadata_value(value)?)))
            .collect::<Result<BTreeMap<_, _>, FormatError>>()
            .map(MetaValue::Map),
    }
}

pub(super) fn object<'a>(value: &'a JsonValue, name: &str) -> Result<&'a Object, FormatError> {
    match value {
        JsonValue::Object(value) => Ok(value),
        _ => Err(invalid(format!("{name} must be an object"))),
    }
}

pub(super) fn array<'a>(
    value: Option<&'a JsonValue>,
    name: &str,
) -> Result<&'a [JsonValue], FormatError> {
    value
        .ok_or_else(|| invalid(format!("missing {name} array")))?
        .as_array()
        .ok_or_else(|| invalid(format!("{name} must be an array")))
}

fn member<'a>(object: &'a Object, key: &str) -> Result<&'a JsonValue, FormatError> {
    object
        .get(key)
        .ok_or_else(|| invalid(format!("missing {key}")))
}

pub(super) fn string<'a>(object: &'a Object, key: &str) -> Result<&'a str, FormatError> {
    member(object, key)?
        .as_str()
        .ok_or_else(|| invalid(format!("{key} must be a string")))
}

fn integer(value: &JsonValue, name: &str) -> Result<i64, FormatError> {
    match value {
        JsonValue::Number(number) => number.to_i64(),
        _ => None,
    }
    .ok_or_else(|| invalid(format!("{name} must be an integer")))
}

fn optional_integer(object: &Object, key: &str) -> Result<Option<i64>, FormatError> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(value) => integer(value, key).map(Some),
    }
}

fn text(value: &JsonValue) -> Result<String, FormatError> {
    match value {
        JsonValue::String(value) => Ok(value.clone()),
        JsonValue::Array(values) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .ok_or_else(|| invalid("source/output arrays must contain only strings"))
            })
            .collect(),
        _ => Err(invalid(
            "source/output must be a string or an array of strings",
        )),
    }
}

fn mime_extension(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "application/pdf" => "pdf",
        "image/avif" => "avif",
        "image/bmp" | "image/x-ms-bmp" => "bmp",
        "image/gif" => "gif",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/svg+xml" => "svg",
        "image/tiff" => "tiff",
        "image/vnd.microsoft.icon" => "ico",
        "image/webp" => "webp",
        "image/x-emf" => "emf",
        "image/x-tga" => "tga",
        "image/x-wmf" => "wmf",
        "image/x-xbitmap" => "xbm",
        _ => return None,
    })
}

pub(super) fn invalid(message: impl Into<String>) -> FormatError {
    FormatError::new(FORMAT, message)
}
