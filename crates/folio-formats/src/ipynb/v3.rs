//! nbformat 3 notebooks, rewritten as version 4 cells.
use super::json::JsonValue;
use super::reader::{array, invalid, object, string};
use crate::registry::FormatError;
use std::collections::BTreeMap;

type Object = BTreeMap<String, JsonValue>;

pub(super) fn cells(notebook: &Object) -> Result<Vec<JsonValue>, FormatError> {
    let mut cells = Vec::new();
    for worksheet in array(notebook.get("worksheets"), "worksheets")? {
        for value in array(object(worksheet, "worksheet")?.get("cells"), "cells")? {
            cells.push(JsonValue::Object(cell(object(value, "cell")?)?));
        }
    }
    Ok(cells)
}

fn cell(old: &Object) -> Result<Object, FormatError> {
    let mut cell = old.clone();
    let mut metadata = match old.get("metadata") {
        None => Object::new(),
        Some(value) => object(value, "cell metadata")?.clone(),
    };
    match string(old, "cell_type")? {
        "heading" => {
            let level = match old.get("level") {
                Some(JsonValue::Number(level)) => level.to_i64(),
                _ => None,
            }
            .filter(|level| (0..=1000).contains(level))
            .ok_or_else(|| invalid("heading cell needs an integer level"))?;
            let marker = JsonValue::String(format!("{} ", "#".repeat(level as usize)));
            let source = match old.get("source") {
                Some(JsonValue::Array(lines)) => std::iter::once(marker)
                    .chain(lines.iter().cloned())
                    .collect(),
                Some(line) => vec![marker, line.clone()],
                None => return Err(invalid("missing source")),
            };
            cell.insert("cell_type".to_owned(), "markdown".into());
            cell.insert("source".to_owned(), JsonValue::Array(source));
        }
        "code" => {
            rename(&mut cell, "input", "source");
            rename(&mut cell, "prompt_number", "execution_count");
            for key in ["collapsed", "language"] {
                if let Some(value) = old.get(key) {
                    metadata.insert(key.to_owned(), value.clone());
                }
            }
            let outputs = array(old.get("outputs"), "outputs")?
                .iter()
                .map(|value| output(object(value, "cell output")?).map(JsonValue::Object))
                .collect::<Result<_, _>>()?;
            cell.insert("outputs".to_owned(), JsonValue::Array(outputs));
        }
        _ => {}
    }
    cell.insert("metadata".to_owned(), JsonValue::Object(metadata));
    Ok(cell)
}

fn output(old: &Object) -> Result<Object, FormatError> {
    let mut output = old.clone();
    let kind = match string(old, "output_type")? {
        "pyerr" => "error",
        "pyout" => "execute_result",
        kind => kind,
    };
    output.insert("output_type".to_owned(), kind.into());
    rename(&mut output, "prompt_number", "execution_count");
    if kind == "stream" {
        rename(&mut output, "stream", "name");
        return Ok(output);
    }
    let data = [
        ("text", "text/plain"),
        ("html", "text/html"),
        ("latex", "text/latex"),
        ("markdown", "text/markdown"),
        ("png", "image/png"),
        ("jpeg", "image/jpeg"),
        ("svg", "image/svg+xml"),
        ("pdf", "application/pdf"),
        ("json", "application/json"),
        ("javascript", "application/javascript"),
    ]
    .into_iter()
    .filter_map(|(key, mime)| Some((mime.to_owned(), old.get(key)?.clone())))
    .collect();
    output.insert("data".to_owned(), JsonValue::Object(data));
    Ok(output)
}

fn rename(object: &mut Object, from: &str, to: &str) {
    if let Some(value) = object.remove(from) {
        object.insert(to.to_owned(), value);
    }
}
