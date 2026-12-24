//! Expands an `extension_sweep` row of a case file into ordinary cases.
//!
//! For every format the row lists and every extension `manifest.json` gives that
//! format, there is one case with the bare format name (the extension's default)
//! and one with the extension flipped (its override). Both are compared with the
//! pinned reference when they run. The override also contrasts both oracle
//! states with the same input path to distinguish behavior from invocation.

use super::matrix_fixtures::{comparison_for, package_setup};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// The manifest's conversion option that these cases measure.
pub(super) const OPTION: &str = "+EXTENSION/-EXTENSION";
pub(super) const SWEEP_KEY: &str = "extension_sweep";
/// Every expanded case carries this feature.
pub(super) const FEATURE: &str = "extension-overrides";
/// The override of an extension that the reader refuses deliberately.
pub(super) const REFUSED_FEATURE: &str = "extension-refused";
/// The exit status of a command line that names an extension Folioforge lacks.
const REFUSED_EXIT: i64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Evidence {
    InvocationOnly,
    NoEffectObserved,
    EffectVerified,
    Refused,
}

impl Evidence {
    pub(super) const ALL: [Self; 4] = [
        Self::InvocationOnly,
        Self::NoEffectObserved,
        Self::EffectVerified,
        Self::Refused,
    ];

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::InvocationOnly => "invocation_only",
            Self::NoEffectObserved => "no_effect_observed",
            Self::EffectVerified => "effect_verified",
            Self::Refused => "refused",
        }
    }
}

/// The `# Head` in each sourcepos passage has a pinned range. CommonMark
/// prefixes its range with the runner's input path; Djot nests it in a section.
pub(super) fn check_sourcepos(
    reader: &str,
    reference: &[u8],
    candidate_stderr: &[u8],
) -> Result<(), String> {
    let (adapter, pointer, range) = if super::base_format(reader) == "djot" {
        ("djot", "/blocks/0/c/1/0/c/1/2/0", "1:1-2:0")
    } else {
        ("CommonMark", "/blocks/0/c/1/2/0", "@1:1-2:1")
    };
    let diagnostic = format!("extension \"sourcepos\" is not implemented by the {adapter} reader");
    if !String::from_utf8_lossy(candidate_stderr).contains(&diagnostic) {
        return Err(format!("Folioforge did not report {diagnostic:?}"));
    }
    let document: Value = serde_json::from_slice(reference)
        .map_err(|error| format!("Pandoc emitted invalid sourcepos JSON: {error}"))?;
    let attribute = document.pointer(pointer).unwrap_or(&Value::Null);
    if attribute[0] != "data-pos"
        || !attribute[1]
            .as_str()
            .is_some_and(|position| position.ends_with(range))
    {
        return Err(format!(
            "Pandoc JSON is missing the expected data-pos range {range} at {pointer}"
        ));
    }
    Ok(())
}

fn strings(row: &Value, key: &str) -> Result<Vec<String>, String> {
    row[key]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("extension sweep field {key:?} must hold strings"))
        })
        .collect()
}

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("invalid {}: {error}", path.display()))
}

/// Puts a Markdown passage where a container format keeps Markdown. A passage
/// that is already a notebook is left alone.
fn wrap_text(wrap: Option<&str>, text: &str) -> Result<String, String> {
    Ok(match wrap {
        None => text.to_owned(),
        Some("ipynb") if text.starts_with('{') => text.to_owned(),
        Some("ipynb") => json!({
            "cells": [{"cell_type": "markdown", "metadata": {}, "source": text}],
            "metadata": {},
            "nbformat": 4,
            "nbformat_minor": 5,
        })
        .to_string(),
        Some("opml") => {
            let note = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\n', "&#10;");
            format!(
                "<?xml version=\"1.0\"?>\n<opml version=\"2.0\"><head/><body>\
                 <outline text=\"Head\" _note=\"{note}\"/></body></opml>\n"
            )
        }
        Some(other) => return Err(format!("unknown extension sweep wrap {other:?}")),
    })
}

/// The passage of a writer case: a pandoc-types document. The OPML writer keeps
/// body text only under a heading, so `wrap` adds one.
fn writer_document(wrap: Option<&str>, entry: &Value) -> Result<String, String> {
    let mut document = entry["document"].clone();
    let blocks = document["blocks"]
        .as_array_mut()
        .ok_or("a writer passage needs a document with blocks")?;
    match wrap {
        None => {}
        Some("opml") => blocks.insert(
            0,
            json!({"t": "Header", "c": [1, ["top", [], []], [{"t": "Str", "c": "Top"}]]}),
        ),
        Some(other) => return Err(format!("unknown extension sweep wrap {other:?}")),
    }
    Ok(document.to_string())
}

fn expand_row(root: &Path, manifest: &Value, row: &Value) -> Result<Vec<Value>, String> {
    let direction = row[SWEEP_KEY]
        .as_str()
        .filter(|direction| matches!(*direction, "reader" | "writer"))
        .ok_or("extension_sweep must be \"reader\" or \"writer\"")?;
    let file = row["passages"]
        .as_str()
        .or_else(|| row["input"].as_str())
        .ok_or("an extension sweep needs passages or an input")?;
    let passages = match row["passages"].as_str() {
        Some(path) => Some(read_json(&root.join(path))?),
        None => None,
    };
    let wrap = row["wrap"].as_str();
    let refused = strings(row, "refused")?;
    let mut cases = Vec::new();
    for format in strings(row, "formats")? {
        let extensions = manifest[format!("{direction}s")]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["name"] == format.as_str())
            .and_then(|entry| entry["extensions"].as_array())
            .ok_or_else(|| format!("the manifest lists no {direction} {format:?}"))?;
        for extension in extensions {
            let name = extension["name"].as_str().ok_or("unnamed extension")?;
            let enabled = extension["enabled"]
                .as_bool()
                .ok_or("extension lacks a default")?;
            let entry = match &passages {
                None => None,
                Some(passages) => {
                    let section = if direction == "writer" {
                        passages
                    } else {
                        &passages[row["section"].as_str().unwrap_or(&format)]
                    };
                    Some(
                        section
                            .get(name)
                            .or_else(|| section.get("_default"))
                            .ok_or_else(|| format!("{file} has no passage for {format} {name}"))?,
                    )
                }
            };
            let flipped = format!("{format}{}{name}", if enabled { '-' } else { '+' });
            for (state, spec) in [("default", &format), ("override", &flipped)] {
                let refused = state == "override" && refused.iter().any(|item| item == name);
                let mut features = vec![FEATURE];
                if refused {
                    features.push(REFUSED_FEATURE);
                }
                let mut case = json!({
                    "id": format!("ext-{direction}-{format}-{name}-{state}"),
                    "input": file,
                    "json_document": file,
                    "feature_ids": features,
                    "expected_exit": 0,
                    "expected_errors": [],
                    "expected_warnings": [],
                });
                if state == "override" {
                    case["extension_baseline"] = json!(format);
                }
                if refused {
                    case["candidate_exit"] = json!(REFUSED_EXIT);
                }
                if direction == "reader" {
                    case["reader"] = json!(spec);
                    case["writer"] = json!("json");
                    case["compare_as"] = json!("json");
                    if let Some(entry) = entry {
                        let text = entry
                            .as_str()
                            .ok_or_else(|| format!("{file}: {format} {name} is not text"))?;
                        case["passage"] = json!(wrap_text(wrap, text)?);
                    }
                } else {
                    let entry = entry.ok_or("a writer sweep needs passages")?;
                    case["reader"] = json!("json");
                    case["writer"] = json!(format);
                    case["writer_spec"] = json!(spec);
                    case["compare_as"] = json!(comparison_for(&format));
                    case["passage"] = json!(writer_document(wrap, entry)?);
                    let mut options = entry["options"].as_array().cloned().unwrap_or_default();
                    if let Some(setup) = package_setup(&format) {
                        let shared = root.join(setup.path);
                        options.push(json!(format!("{}={}", setup.option, shared.display())));
                        case["normalization_exceptions"] = json!(setup.exceptions);
                    }
                    case["writer_options"] = Value::Array(options);
                }
                cases.push(case);
            }
        }
    }
    Ok(cases)
}

/// Replaces every sweep row with the cases it stands for.
pub(super) fn expand(root: &Path, rows: Vec<Value>) -> Result<Vec<Value>, String> {
    if rows.iter().all(|row| row.get(SWEEP_KEY).is_none()) {
        return Ok(rows);
    }
    let manifest = read_json(&root.join("compat/3.14/manifest.json"))?;
    let mut expanded = Vec::new();
    for row in rows {
        if row.get(SWEEP_KEY).is_some() {
            expanded.extend(expand_row(root, &manifest, &row)?);
        } else {
            expanded.push(row);
        }
    }
    Ok(expanded)
}

#[cfg(test)]
mod tests {
    use super::{FEATURE, read_json};
    use crate::{base_format, parse_cases};
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn every_listed_extension_has_a_default_and_an_override_case() {
        let cases = parse_cases().expect("cases parse");
        let ids: BTreeSet<&str> = cases
            .iter()
            .filter(|case| case.features.iter().any(|feature| feature == FEATURE))
            .map(|case| case.id.as_str())
            .collect();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest = read_json(&root.join("compat/3.14/manifest.json")).expect("manifest");
        let mut expected = 0;
        for direction in ["reader", "writer"] {
            for entry in manifest[format!("{direction}s")].as_array().expect("list") {
                let format = entry["name"].as_str().expect("name");
                for extension in entry["extensions"].as_array().expect("extensions") {
                    let name = extension["name"].as_str().expect("extension name");
                    for state in ["default", "override"] {
                        let id = format!("ext-{direction}-{format}-{name}-{state}");
                        assert!(ids.contains(id.as_str()), "no case {id}");
                        expected += 1;
                    }
                }
            }
        }
        assert_eq!(ids.len(), expected);
        assert!(
            cases
                .iter()
                .filter(|case| ids.contains(case.id.as_str()))
                .all(|case| base_format(&case.writer) == "json"
                    || base_format(&case.reader) == "json")
        );
    }
}
