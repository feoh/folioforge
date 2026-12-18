//! Bounded reader for Jupyter's nbformat JSON representation.
use super::json::{self, JsonValue};
use crate::markdown::{MarkdownOptions, parse as parse_markdown};
use crate::md::reader::normalize_source;
use crate::registry::{FormatError, FormatOptions, IpynbOutput, Reader};
use folio_core::model::{Attr, Block, Document, Inline, MediaReference, MetaValue, Target};
use folio_core::resource::{ConversionContext, ResolvedResource};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;

const FORMAT: &str = "ipynb";
const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CELLS: usize = 100_000;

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
            return Err(FormatError::new(
                FORMAT,
                "notebook exceeds the 32 MiB limit",
            ));
        }
        let source = std::str::from_utf8(source)
            .map_err(|error| FormatError::new(FORMAT, format!("input is not UTF-8: {error}")))?;
        let notebook = json::parse(source).map_err(|error| FormatError::new(FORMAT, error))?;
        let notebook = as_object(&notebook, "notebook")?;
        let cells = notebook
            .get("cells")
            .ok_or_else(|| invalid("missing cells array"))?
            .as_array()
            .ok_or_else(|| invalid("cells must be an array"))?;
        if cells.len() > MAX_CELLS {
            return Err(invalid("notebook exceeds the 100000-cell limit"));
        }
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                FORMAT,
                "tab stop must be greater than zero",
            ));
        }
        let mut markdown_options = MarkdownOptions::for_format(FORMAT)
            .and_then(|profile| profile.apply_overrides(&options.extensions))
            .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        if let Some(tab_stop) = options.tab_stop {
            markdown_options.tab_stop = tab_stop;
        }

        let notebook_metadata = notebook
            .get("metadata")
            .map(|value| metadata_object(value, "notebook metadata"))
            .transpose()?
            .cloned()
            .unwrap_or_default();
        let mut metadata = notebook_metadata
            .iter()
            .map(|(key, value)| Ok((key.clone(), metadata_value(value)?)))
            .collect::<Result<BTreeMap<_, _>, FormatError>>()?;
        for key in ["nbformat", "nbformat_minor"] {
            if let Some(value) = notebook.get(key) {
                metadata.insert(key.to_owned(), MetaValue::String(scalar_text(value)?));
            }
        }

        let language = notebook_language(&notebook_metadata);
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        document
            .metadata
            .insert("jupyter".to_owned(), MetaValue::Map(metadata));
        for cell in cells {
            let cell = as_object(cell, "cell")?;
            let cell_type = required_string(cell, "cell_type")?;
            let source = cell
                .get("source")
                .map(source_text)
                .transpose()?
                .unwrap_or_default();
            let id = cell.get("id").and_then(JsonValue::as_str).unwrap_or("");
            let cell_metadata = cell
                .get("metadata")
                .map(|value| metadata_object(value, "cell metadata"))
                .transpose()?
                .cloned()
                .unwrap_or_default();
            let mut attributes = cell_attributes(id, cell_type, &cell_metadata)?;
            let body = match cell_type {
                "markdown" => {
                    let source = rewrite_attachments(
                        &source,
                        id,
                        cell.get("attachments"),
                        context,
                        &mut document,
                    )?;
                    // Pandoc's notebook reader preserves tabs inside Markdown/code
                    // content and lets the Markdown parser use the effective width
                    // only for indentation, regardless of `--preserve-tabs`.
                    let source = normalize_source(&source, tab_stop, true)
                        .map_err(|message| FormatError::new(FORMAT, message))?;
                    let parsed = parse_markdown(&source, &markdown_options)
                        .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
                    parsed.document.blocks
                }
                "code" => {
                    if let Some(execution_count) = cell.get("execution_count")
                        && !matches!(execution_count, JsonValue::Null)
                    {
                        attributes
                            .key_values
                            .push(("execution_count".to_owned(), scalar_text(execution_count)?));
                    }
                    let mut code_attr = Attr::empty();
                    code_attr.classes.push(language.clone());
                    let mut blocks = vec![Block::CodeBlock(code_attr, source)];
                    if let Some(outputs) = cell.get("outputs") {
                        let outputs = outputs
                            .as_array()
                            .ok_or_else(|| invalid("code cell outputs must be an array"))?;
                        for output in outputs {
                            blocks.extend(output_blocks(output, context, &mut document, options)?);
                        }
                    }
                    blocks
                }
                "raw" => vec![Block::RawBlock(FORMAT.to_owned(), source)],
                _ => return Err(invalid(format!("unsupported cell_type {cell_type:?}"))),
            };
            attributes
                .key_values
                .sort_by(|left, right| left.0.cmp(&right.0));
            document.blocks.push(Block::Div(attributes, body));
        }
        Ok(document)
    }
}

fn output_blocks(
    value: &JsonValue,
    context: &mut ConversionContext,
    document: &mut Document,
    options: &FormatOptions,
) -> Result<Vec<Block>, FormatError> {
    let output = as_object(value, "cell output")?;
    let output_type = required_string(output, "output_type")?;
    match output_type {
        "stream" => {
            let name = output
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or("stdout");
            let text = output
                .get("text")
                .map(source_text)
                .transpose()?
                .unwrap_or_default();
            let mut attr = Attr::empty();
            attr.classes = vec!["output".into(), "stream".into(), name.into()];
            let body = if options.ipynb_output == IpynbOutput::None {
                Vec::new()
            } else {
                vec![Block::CodeBlock(Attr::empty(), text)]
            };
            Ok(vec![Block::Div(attr, body)])
        }
        "execute_result" | "display_data" => {
            let mut attr = Attr::empty();
            attr.classes = vec!["output".into(), output_type.into()];
            if output_type == "execute_result"
                && let Some(count) = output.get("execution_count")
                && !matches!(count, JsonValue::Null)
            {
                attr.key_values
                    .push(("execution_count".into(), scalar_text(count)?));
            }
            let body = output
                .get("data")
                .map(|data| {
                    mime_blocks(
                        data,
                        context,
                        document,
                        options.ipynb_output,
                        options.ipynb_target_format.as_deref(),
                    )
                })
                .transpose()?
                .unwrap_or_default();
            Ok(vec![Block::Div(attr, body)])
        }
        "error" => {
            let name = output
                .get("ename")
                .and_then(JsonValue::as_str)
                .unwrap_or("Error");
            let value = output
                .get("evalue")
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            let traceback = output
                .get("traceback")
                .map(source_text)
                .transpose()?
                .unwrap_or_default();
            let text = if traceback.is_empty() {
                format!("{name}: {value}")
            } else {
                format!("{}\n{name}: {value}", traceback.trim_end())
            };
            let mut attr = Attr::empty();
            attr.classes = vec!["output".into(), "error".into()];
            let body = if options.ipynb_output == IpynbOutput::None {
                Vec::new()
            } else {
                vec![Block::CodeBlock(Attr::empty(), text)]
            };
            Ok(vec![Block::Div(attr, body)])
        }
        _ => Err(invalid(format!("unsupported output_type {output_type:?}"))),
    }
}

fn mime_blocks(
    value: &JsonValue,
    context: &mut ConversionContext,
    document: &mut Document,
    selection: IpynbOutput,
    target_format: Option<&str>,
) -> Result<Vec<Block>, FormatError> {
    if selection == IpynbOutput::None {
        return Ok(Vec::new());
    }
    let data = as_object(value, "MIME bundle")?;
    // Pandoc's MIME priority is lexical; text representations follow in the
    // same lexical order, except that target-specific best selection moves
    // text/plain ahead of rich text for non-HTML/Markdown writers.
    let order: &[&str] = if selection == IpynbOutput::All {
        &[
            "image/bmp",
            "image/gif",
            "image/jpeg",
            "image/png",
            "image/svg+xml",
            "image/tiff",
            "image/webp",
            "image/x-ms-bmp",
            "text/html",
            "text/latex",
            "text/markdown",
            "text/plain",
        ]
    } else if matches!(target_format, Some("html" | "markdown")) {
        &[
            "image/bmp",
            "image/gif",
            "image/jpeg",
            "image/png",
            "image/svg+xml",
            "image/tiff",
            "image/webp",
            "image/x-ms-bmp",
            "text/html",
            "text/markdown",
            "text/latex",
            "text/plain",
        ]
    } else {
        &[
            "image/bmp",
            "image/gif",
            "image/jpeg",
            "image/png",
            "image/svg+xml",
            "image/tiff",
            "image/webp",
            "image/x-ms-bmp",
            "text/plain",
            "text/html",
            "text/markdown",
            "text/latex",
        ]
    };
    let mut blocks = Vec::new();
    for mime in order {
        let Some(value) = data.get(*mime) else {
            continue;
        };
        blocks.extend(mime_value_blocks(mime, value, context, document)?);
        if selection == IpynbOutput::Best {
            break;
        }
    }
    Ok(blocks)
}

fn mime_value_blocks(
    mime: &str,
    value: &JsonValue,
    context: &mut ConversionContext,
    document: &mut Document,
) -> Result<Vec<Block>, FormatError> {
    if mime.starts_with("image/") {
        let encoded = value
            .as_str()
            .ok_or_else(|| invalid(format!("{mime} payload must be a base64 string")))?;
        let extension = mime_extension(mime)?;
        let data_uri = format!("data:{mime};base64,{encoded}");
        let asset = embedded_asset(context, &data_uri)?;
        let digest = format!("{:x}", Sha1::digest(asset.bytes.as_ref()));
        let logical_path = format!("{digest}.{extension}");
        add_media(
            context,
            document,
            asset.bytes.as_ref().to_vec(),
            mime,
            &logical_path,
        )?;
        return Ok(vec![Block::Para(vec![Inline::Image(
            Attr::empty(),
            Vec::new(),
            Target {
                url: logical_path,
                title: String::new(),
            },
        )])]);
    }
    let text = source_text(value)?;
    match mime {
        "text/html" => Ok(vec![Block::RawBlock("html".into(), text)]),
        "text/markdown" => Ok(vec![Block::RawBlock("markdown".into(), text)]),
        "text/latex" => Ok(vec![Block::RawBlock("latex".into(), text)]),
        "text/plain" => Ok(vec![Block::CodeBlock(Attr::empty(), text)]),
        _ => Ok(Vec::new()),
    }
}

fn rewrite_attachments(
    source: &str,
    cell_id: &str,
    attachments: Option<&JsonValue>,
    context: &mut ConversionContext,
    document: &mut Document,
) -> Result<String, FormatError> {
    let Some(attachments) = attachments else {
        return Ok(source.to_owned());
    };
    let attachments = as_object(attachments, "attachments")?;
    let mut rewritten = source.to_owned();
    for (name, payloads) in attachments {
        let payloads = as_object(payloads, "attachment MIME bundle")?;
        let Some((mime, value)) = ["image/png", "image/jpeg", "image/gif", "image/svg+xml"]
            .into_iter()
            .find_map(|mime| payloads.get(mime).map(|value| (mime, value)))
        else {
            continue;
        };
        let encoded = value
            .as_str()
            .ok_or_else(|| invalid(format!("{mime} attachment must be a base64 string")))?;
        let data_uri = format!("data:{mime};base64,{encoded}");
        let asset = embedded_asset(context, &data_uri)?;
        let logical_path = attachment_path(cell_id, name);
        add_media(
            context,
            document,
            asset.bytes.as_ref().to_vec(),
            mime,
            &logical_path,
        )?;
        rewritten = rewritten.replace(&format!("attachment:{name}"), &logical_path);
    }
    Ok(rewritten)
}

fn embedded_asset(
    context: &mut ConversionContext,
    data_uri: &str,
) -> Result<folio_core::model::MediaAsset, FormatError> {
    match context
        .resolve(data_uri)
        .map_err(|error| FormatError::new(FORMAT, error.to_string()))?
    {
        ResolvedResource::Embedded { asset, .. } => Ok(asset),
        ResolvedResource::Remote(_) => Err(invalid("data URI unexpectedly resolved remotely")),
    }
}

fn add_media(
    context: &mut ConversionContext,
    document: &mut Document,
    bytes: Vec<u8>,
    mime: &str,
    logical_path: &str,
) -> Result<(), FormatError> {
    let asset = context
        .register_internal(logical_path.to_owned(), Some(mime.to_owned()), bytes)
        .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
    let digest = asset.digest;
    document
        .media
        .insert(asset)
        .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
    document.media_references.push(MediaReference {
        logical_path: logical_path.to_owned(),
        digest,
    });
    Ok(())
}

fn cell_attributes(
    id: &str,
    cell_type: &str,
    metadata: &BTreeMap<String, JsonValue>,
) -> Result<Attr, FormatError> {
    let mut attr = Attr {
        identifier: id.to_owned(),
        classes: vec!["cell".into(), cell_type.to_owned()],
        key_values: Vec::new(),
    };
    for (key, value) in metadata {
        attr.key_values
            .push((key.clone(), json::encode(value).map_err(invalid)?));
    }
    Ok(attr)
}

fn notebook_language(metadata: &BTreeMap<String, JsonValue>) -> String {
    metadata
        .get("language_info")
        .and_then(as_object_opt)
        .and_then(|value| value.get("name"))
        .and_then(JsonValue::as_str)
        .or_else(|| {
            metadata
                .get("kernelspec")
                .and_then(as_object_opt)
                .and_then(|value| value.get("language"))
                .and_then(JsonValue::as_str)
        })
        .unwrap_or("python")
        .to_owned()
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

fn metadata_object<'a>(
    value: &'a JsonValue,
    name: &str,
) -> Result<&'a BTreeMap<String, JsonValue>, FormatError> {
    as_object(value, name)
}

fn as_object<'a>(
    value: &'a JsonValue,
    name: &str,
) -> Result<&'a BTreeMap<String, JsonValue>, FormatError> {
    match value {
        JsonValue::Object(value) => Ok(value),
        _ => Err(invalid(format!("{name} must be an object"))),
    }
}

fn as_object_opt(value: &JsonValue) -> Option<&BTreeMap<String, JsonValue>> {
    match value {
        JsonValue::Object(value) => Some(value),
        _ => None,
    }
}

fn required_string<'a>(
    value: &'a BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<&'a str, FormatError> {
    value
        .get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| invalid(format!("{key} must be a string")))
}

fn source_text(value: &JsonValue) -> Result<String, FormatError> {
    match value {
        JsonValue::String(value) => Ok(value.clone()),
        JsonValue::Array(values) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid("source/output arrays must contain only strings"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|values| values.concat()),
        _ => Err(invalid(
            "source/output must be a string or an array of strings",
        )),
    }
}

fn scalar_text(value: &JsonValue) -> Result<String, FormatError> {
    match value {
        JsonValue::Null => Ok(String::new()),
        JsonValue::String(value) => Ok(value.clone()),
        JsonValue::Number(value) => {
            if let Some(integer) = value.to_i64() {
                Ok(integer.to_string())
            } else {
                value.meta_text().map_err(invalid)
            }
        }
        JsonValue::Bool(value) => Ok(value.to_string()),
        _ => Err(invalid("expected a scalar value")),
    }
}

fn attachment_path(cell_id: &str, name: &str) -> String {
    let mut path = String::new();
    for part in [cell_id, name].into_iter().filter(|part| !part.is_empty()) {
        if !path.is_empty() {
            path.push('-');
        }
        for character in part.chars() {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                path.push(character);
            } else {
                path.push('-');
            }
        }
    }
    if path.is_empty() {
        "attachment.png".into()
    } else {
        path
    }
}

fn mime_extension(mime: &str) -> Result<&'static str, FormatError> {
    match mime {
        "image/bmp" | "image/x-ms-bmp" => Ok("bmp"),
        "image/gif" => Ok("gif"),
        "image/jpeg" => Ok("jpg"),
        "image/png" => Ok("png"),
        "image/svg+xml" => Ok("svg"),
        "image/tiff" => Ok("tiff"),
        "image/webp" => Ok("webp"),
        _ => Err(invalid(format!("unsupported image MIME type {mime:?}"))),
    }
}

fn invalid(message: impl Into<String>) -> FormatError {
    FormatError::new(FORMAT, message)
}
