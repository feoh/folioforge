use super::{Case, Config, native_names, sha256};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const REQUIRED_CASE_IDS: &[&str] = &["pandoc-types-1.23.1.2-all-constructors"];

fn base_format<'a>(format: &str, names: &'a BTreeSet<String>) -> Option<&'a str> {
    names
        .iter()
        .filter(|name| {
            format == name.as_str()
                || format
                    .strip_prefix(name.as_str())
                    .is_some_and(|suffix| suffix.starts_with('+') || suffix.starts_with('-'))
        })
        .max_by_key(|name| name.len())
        .map(String::as_str)
}

fn workspace_root() -> Result<&'static Path, String> {
    Path::new(super::ROOT)
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "cannot locate workspace root from xtask manifest".to_owned())
}

fn string_list(value: &Value, field: &str) -> Result<Vec<String>, String> {
    value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("manifest field {field:?} must be an array"))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("manifest field {field:?} contains a non-string"))
        })
        .collect()
}

fn require_case_references(manifest: &Value, cases: &[Case], root: &Path) -> Result<(), String> {
    let reader_names: BTreeSet<_> = string_list(&manifest["inventory"], "reader_names")?
        .into_iter()
        .collect();
    let writer_names: BTreeSet<_> = string_list(&manifest["inventory"], "writer_names")?
        .into_iter()
        .collect();
    let mut ids = BTreeSet::new();
    for case in cases {
        if !ids.insert(case.id.as_str()) {
            return Err(format!("duplicate conformance case id {:?}", case.id));
        }
        if base_format(&case.reader, &reader_names).is_none() {
            return Err(format!(
                "case {} references unknown reader {:?}",
                case.id, case.reader
            ));
        }
        if base_format(&case.writer, &writer_names).is_none() {
            return Err(format!(
                "case {} references unknown writer {:?}",
                case.id, case.writer
            ));
        }
        if case.features.is_empty() {
            return Err(format!("case {} has no feature_ids", case.id));
        }
        for path in [&case.input, &case.json_document] {
            if !path.is_file() {
                return Err(format!(
                    "case {} references missing fixture {}",
                    case.id,
                    path.display()
                ));
            }
            if !path.starts_with(root) {
                return Err(format!(
                    "case {} fixture escapes the workspace: {}",
                    case.id,
                    path.display()
                ));
            }
        }
    }
    for required in REQUIRED_CASE_IDS {
        if !ids.contains(required) {
            return Err(format!(
                "required positive-control case {required:?} is missing"
            ));
        }
    }
    Ok(())
}

fn direction_owner(entries: &[Value], name: &str) -> Result<String, String> {
    entries
        .iter()
        .find(|entry| entry["name"].as_str() == Some(name))
        .and_then(|entry| entry["owner"].as_str())
        .map(str::to_owned)
        .filter(|owner| !owner.trim().is_empty())
        .ok_or_else(|| format!("reference format {name:?} has no owner"))
}

fn aliases_for(manifest: &Value, direction: &str, name: &str) -> Vec<Value> {
    manifest["aliases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|alias| {
            alias["direction"].as_str() == Some(direction)
                && (alias["name"].as_str() == Some(name)
                    || alias["canonical"].as_str() == Some(name))
        })
        .cloned()
        .collect()
}

fn output_shape(manifest: &Value, name: &str) -> Option<String> {
    manifest["output_shapes"]
        .as_object()?
        .iter()
        .find_map(|(shape, names)| {
            names
                .as_array()?
                .iter()
                .any(|candidate| candidate.as_str() == Some(name))
                .then(|| shape.clone())
        })
}

fn feature_owner(feature: &str, case: &Case, manifest: &Value) -> Result<String, String> {
    if feature.starts_with("syntax-highlighting") {
        return Ok("folio-formats::highlight + writer adapter".to_owned());
    }
    let readers = manifest["readers"]
        .as_array()
        .expect("validated reader manifest");
    let writers = manifest["writers"]
        .as_array()
        .expect("validated writer manifest");
    let reader_names: BTreeSet<String> = manifest["inventory"]["reader_names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let writer_names: BTreeSet<String> = manifest["inventory"]["writer_names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let reader = base_format(&case.reader, &reader_names).expect("validated reader case");
    let writer = base_format(&case.writer, &writer_names).expect("validated writer case");
    match (reader, writer) {
        ("json", writer) => direction_owner(writers, writer),
        (reader, "json") => direction_owner(readers, reader),
        (reader, writer) => Ok(format!(
            "{} + {}",
            direction_owner(readers, reader)?,
            direction_owner(writers, writer)?
        )),
    }
}

fn feature_task(feature: &str) -> Option<&'static str> {
    match feature {
        "embedded-media" => Some("tk-wire-offline-resource-search-media-extraction-an-1f9a07"),
        _ => None,
    }
}

fn option_status(declared: &str) -> &'static str {
    let normalized = declared.to_ascii_lowercase();
    if normalized.contains("unsupported") || normalized.contains("not implemented") {
        "candidate_gap"
    } else if normalized.contains("conditional") || normalized.contains("route-specific") {
        "conditional_unmeasured"
    } else {
        "untested"
    }
}

fn evidence_complete(entries: &[Value]) -> bool {
    entries.iter().all(|entry| {
        matches!(
            entry["status"].as_str(),
            Some("matched" | "reference_loss" | "inapplicable")
        )
    })
}

/// Everything the ledger must account for before a report may call itself complete.
struct Completeness<'a> {
    routes: &'a [Value],
    directions: &'a [Value],
    features: &'a [Value],
    options: &'a [Value],
    case_evidence: &'a [Value],
    ast_constructor_evidence: &'a Value,
    unmapped_candidate_readers: &'a [String],
    unmapped_candidate_writers: &'a [String],
}

impl Completeness<'_> {
    fn is_complete(&self) -> bool {
        evidence_complete(self.routes)
            && evidence_complete(self.directions)
            && evidence_complete(self.features)
            && evidence_complete(self.options)
            && evidence_complete(self.case_evidence)
            && evidence_complete(std::slice::from_ref(self.ast_constructor_evidence))
            && self.unmapped_candidate_readers.is_empty()
            && self.unmapped_candidate_writers.is_empty()
    }
}

pub(super) fn build(config: &Config, home: &Path, cases: &[Case]) -> Result<Value, String> {
    let root = workspace_root()?;
    let manifest_path = root.join("compat/3.14/manifest.json");
    let manifest: Value = serde_json::from_slice(
        &fs::read(&manifest_path)
            .map_err(|error| format!("cannot read {}: {error}", manifest_path.display()))?,
    )
    .map_err(|error| format!("invalid {}: {error}", manifest_path.display()))?;
    require_case_references(&manifest, cases, root)?;

    let reference_readers = string_list(&manifest["inventory"], "reader_names")?;
    let reference_writers = string_list(&manifest["inventory"], "writer_names")?;
    let expected_readers = manifest["inventory"]["reader_count"]
        .as_u64()
        .ok_or_else(|| "manifest reader_count is missing".to_owned())?
        as usize;
    let expected_writers = manifest["inventory"]["writer_count"]
        .as_u64()
        .ok_or_else(|| "manifest writer_count is missing".to_owned())?
        as usize;
    if reference_readers.len() != expected_readers || reference_writers.len() != expected_writers {
        return Err(format!(
            "pinned inventory count mismatch: {} readers/{} writers, expected {expected_readers}/{expected_writers}",
            reference_readers.len(),
            reference_writers.len()
        ));
    }

    let candidate_readers: BTreeSet<_> =
        native_names(&config.folioforge, home, &[], "--list-input-formats")?
            .into_iter()
            .collect();
    let candidate_writers: BTreeSet<_> =
        native_names(&config.folioforge, home, &[], "--list-output-formats")?
            .into_iter()
            .collect();
    let candidate_sha = sha256(&config.folioforge)?;
    let readers = manifest["readers"]
        .as_array()
        .ok_or_else(|| "manifest readers must be an array".to_owned())?;
    let writers = manifest["writers"]
        .as_array()
        .ok_or_else(|| "manifest writers must be an array".to_owned())?;
    let mut all_writer_shapes = BTreeMap::<String, usize>::new();
    let output_shape_groups = manifest["output_shapes"]
        .as_object()
        .ok_or_else(|| "manifest output_shapes must be an object".to_owned())?;
    for shape in [
        "text_stdout_default",
        "binary_package",
        "binary_engine_conditional",
        "multi_file_bundle",
    ] {
        for name in output_shape_groups[shape]
            .as_array()
            .ok_or_else(|| format!("manifest output shape {shape:?} must be an array"))?
            .iter()
            .filter_map(Value::as_str)
        {
            *all_writer_shapes.entry(name.to_owned()).or_default() += 1;
        }
    }
    for name in &reference_writers {
        if all_writer_shapes.get(name) != Some(&1) {
            return Err(format!(
                "writer {name:?} must have exactly one declared output shape"
            ));
        }
    }
    for (direction, names, entries) in [
        ("reader", &reference_readers, readers),
        ("writer", &reference_writers, writers),
    ] {
        let declared: BTreeSet<_> = entries
            .iter()
            .filter_map(|entry| entry["name"].as_str())
            .collect();
        if declared.len() != entries.len() || declared.len() != names.len() {
            return Err(format!(
                "manifest {direction} entries do not cover each pinned name exactly once"
            ));
        }
        for name in names {
            direction_owner(entries, name)?;
            let entry = entries
                .iter()
                .find(|entry| entry["name"].as_str() == Some(name.as_str()))
                .expect("declared name was found");
            if entry["extension_query"].as_str().is_none_or(str::is_empty)
                || entry["extensions"].as_array().is_none()
            {
                return Err(format!(
                    "{direction} {name:?} lacks extension query or extensions"
                ));
            }
        }
    }
    for alias in manifest["aliases"].as_array().into_iter().flatten() {
        let direction = alias["direction"].as_str().unwrap_or_default();
        let (names, canonical) = if direction == "reader" {
            (&reference_readers, "readers")
        } else if direction == "writer" {
            (&reference_writers, "writers")
        } else {
            return Err(format!("alias has invalid direction {direction:?}"));
        };
        for field in ["name", "canonical"] {
            let value = alias[field]
                .as_str()
                .ok_or_else(|| format!("alias lacks {field}"))?;
            if !names.contains(&value.to_owned()) {
                return Err(format!(
                    "alias {field} {value:?} is absent from {canonical} inventory"
                ));
            }
        }
        if alias["evidence"].as_str().is_none_or(str::is_empty) {
            return Err(format!("alias {:?} lacks evidence", alias["name"]));
        }
    }

    let reader_name_set: BTreeSet<String> = reference_readers.iter().cloned().collect();
    let writer_name_set: BTreeSet<String> = reference_writers.iter().cloned().collect();
    let mut reader_cases: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut writer_cases: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut pair_cases: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    let mut feature_cases: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    for case in cases {
        reader_cases
            .entry(base_format(&case.reader, &reader_name_set).expect("validated reader case"))
            .or_default()
            .push(case.id.as_str());
        writer_cases
            .entry(base_format(&case.writer, &writer_name_set).expect("validated writer case"))
            .or_default()
            .push(case.id.as_str());
        pair_cases
            .entry((
                base_format(&case.reader, &reader_name_set).expect("validated reader case"),
                base_format(&case.writer, &writer_name_set).expect("validated writer case"),
            ))
            .or_default()
            .push(case.id.as_str());
        for feature in &case.features {
            let owners = feature_cases.entry(feature.clone()).or_default();
            owners.0.insert(case.id.clone());
            owners.1.insert(feature_owner(feature, case, &manifest)?);
        }
    }

    let mut directions = Vec::new();
    let mut reader_gaps = Vec::new();
    let mut writer_gaps = Vec::new();
    for (direction, names, entries, live, cases_by_name) in [
        (
            "reader",
            &reference_readers,
            readers,
            &candidate_readers,
            &reader_cases,
        ),
        (
            "writer",
            &reference_writers,
            writers,
            &candidate_writers,
            &writer_cases,
        ),
    ] {
        for name in names {
            let owner = direction_owner(entries, name)?;
            let registered = live.contains(name);
            if !registered {
                if direction == "reader" {
                    reader_gaps.push(name.clone());
                } else {
                    writer_gaps.push(name.clone());
                }
            }
            let entry = entries
                .iter()
                .find(|entry| entry["name"].as_str() == Some(name.as_str()))
                .expect("owner lookup validated this entry");
            let mut record = Map::new();
            record.insert("direction".into(), json!(direction));
            record.insert("name".into(), json!(name));
            record.insert("owner".into(), json!(owner));
            record.insert("candidate_sha256".into(), json!(candidate_sha));
            record.insert("registered".into(), json!(registered));
            record.insert(
                "status".into(),
                json!(if registered {
                    "untested"
                } else {
                    "candidate_gap"
                }),
            );
            record.insert(
                "aliases".into(),
                Value::Array(aliases_for(&manifest, direction, name)),
            );
            record.insert(
                "extension_query".into(),
                entry.get("extension_query").cloned().unwrap_or(Value::Null),
            );
            record.insert(
                "extensions".into(),
                entry
                    .get("extensions")
                    .cloned()
                    .unwrap_or(Value::Array(Vec::new())),
            );
            record.insert(
                "case_ids".into(),
                json!(
                    cases_by_name
                        .get(name.as_str())
                        .cloned()
                        .unwrap_or_default()
                ),
            );
            if direction == "writer" {
                record.insert(
                    "output_shape".into(),
                    output_shape(&manifest, name).map_or(Value::Null, Value::String),
                );
            }
            directions.push(Value::Object(record));
        }
    }

    let mut routes = Vec::with_capacity(reference_readers.len() * reference_writers.len());
    let mut status_counts = BTreeMap::<String, usize>::new();
    for reader in &reference_readers {
        for writer in &reference_writers {
            let (status, reason) = if !candidate_readers.contains(reader)
                || !candidate_writers.contains(writer)
            {
                (
                    "candidate_gap",
                    "one or both directions are not registered in the live candidate registry",
                )
            } else if writer == "pdf" {
                (
                    "conditional_unmeasured",
                    "PDF requires an explicitly selected external engine; no engine result is included in this ledger run",
                )
            } else {
                (
                    "untested",
                    "candidate route is registered but no same-SHA live pair result is attached",
                )
            };
            *status_counts.entry(status.to_owned()).or_default() += 1;
            routes.push(json!({
                "candidate_sha256": candidate_sha,
                "reader": reader,
                "writer": writer,
                "status": status,
                "reason": reason,
                "case_ids": pair_cases.get(&(reader.as_str(), writer.as_str())).cloned().unwrap_or_default(),
            }));
        }
    }

    let features: Vec<Value> = feature_cases
        .into_iter()
        .map(|(feature, (case_ids, owners))| {
            json!({
                "id": feature,
                "candidate_sha256": candidate_sha,
                "owners": owners,
                "task_slugs": feature_task(&feature).into_iter().collect::<Vec<_>>(),
                "case_ids": case_ids,
                "status": "untested",
            })
        })
        .collect();
    let options = manifest["conversion_options"]
        .as_array()
        .ok_or_else(|| "manifest conversion_options must be an array".to_owned())?
        .iter()
        .map(|option| {
            let declared = option["status"].as_str().unwrap_or("unclassified");
            json!({
                "candidate_sha256": candidate_sha,
                "option": option["option"],
                "default": option["default"],
                "owner": option["owner"],
                "declared_status": declared,
                "status": option_status(declared),
                "check": option["check"],
            })
        })
        .collect::<Vec<_>>();
    let excluded_cli = manifest["non_conversion_cli_features"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|feature| {
            json!({
                "candidate_sha256": candidate_sha,
                "feature": feature,
                "status": "inapplicable",
                "reason": "manifest classifies this as a non-conversion CLI feature",
            })
        })
        .collect::<Vec<_>>();
    let case_evidence = cases
        .iter()
        .map(|case| {
            let relative = |path: &Path| {
                path.strip_prefix(root)
                    .map(|path| path.to_string_lossy().into_owned())
                    .map_err(|_| format!("case {} fixture escapes the workspace", case.id))
            };
            Ok(json!({
                "candidate_sha256": candidate_sha,
                "case_id": case.id,
                "reader": base_format(&case.reader, &reader_name_set),
                "reader_spec": case.reader,
                "writer": base_format(&case.writer, &writer_name_set),
                "features": &case.features,
                "task_slugs": case.features.iter().filter_map(|feature| feature_task(feature)).collect::<BTreeSet<_>>(),
                "source_fixture": relative(&case.input)?,
                "document_fixture": relative(&case.json_document)?,
                "fixture_readme": case
                    .input
                    .parent()
                    .map(|parent| parent.join("README.md"))
                    .filter(|path| path.is_file())
                    .map(|path| relative(&path))
                    .transpose()?,
                "compare_as": case.compare_as,
                "writer_spec": case.writer_spec,
                "writer_options": case.writer_options,
                "expected_exit": case.expected_exit,
                "expected_errors": case.expected_errors,
                "expected_warnings": case.expected_warnings,
                "status": "untested",
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let archive_sha = sha256(&config.archive)?;
    let binary_sha = sha256(&config.pandoc)?;
    let expected_pairs = reference_readers.len() * reference_writers.len();
    let known_readers: BTreeSet<_> = reference_readers.iter().cloned().collect();
    let known_writers: BTreeSet<_> = reference_writers.iter().cloned().collect();
    let unmapped_candidate_readers: Vec<_> = candidate_readers
        .difference(&known_readers)
        .cloned()
        .collect();
    let unmapped_candidate_writers: Vec<_> = candidate_writers
        .difference(&known_writers)
        .cloned()
        .collect();
    let ast_constructor_evidence = json!({
        "candidate_sha256": candidate_sha,
        "case_id": REQUIRED_CASE_IDS[0],
        "status": "untested",
        "check": "every_pandoc_12312_constructor_round_trips",
    });
    let complete = Completeness {
        routes: &routes,
        directions: &directions,
        features: &features,
        options: &options,
        case_evidence: &case_evidence,
        ast_constructor_evidence: &ast_constructor_evidence,
        unmapped_candidate_readers: &unmapped_candidate_readers,
        unmapped_candidate_writers: &unmapped_candidate_writers,
    }
    .is_complete();

    Ok(json!({
        "schema_version": 1,
        "reference": {
            "version": manifest["reference"]["version"],
            "manifest": "compat/3.14/manifest.json",
            "archive_sha256": archive_sha,
            "binary_sha256": binary_sha,
        },
        "candidate": {
            "sha256": candidate_sha,
            "input_names": candidate_readers,
            "output_names": candidate_writers,
        },
        "complete": complete,
        "partial_reason": if complete { Value::Null } else { json!("unmatched candidate gaps, untested routes, or conditional routes remain") },
        "inventory": {
            "reader_count": reference_readers.len(),
            "writer_count": reference_writers.len(),
            "directed_pair_count": expected_pairs,
            "case_count": cases.len(),
            "route_status_counts": status_counts,
            "candidate_reader_gaps": reader_gaps,
            "candidate_writer_gaps": writer_gaps,
            "unmapped_candidate_readers": unmapped_candidate_readers,
            "unmapped_candidate_writers": unmapped_candidate_writers,
        },
        "directions": directions,
        "features": features,
        "case_evidence": case_evidence,
        "conversion_options": options,
        "non_conversion_cli_features": excluded_cli,
        "output_shapes": manifest["output_shapes"],
        "pdf_engine_routes": manifest["pdf_engine_routes"],
        "ast_constructor_evidence": ast_constructor_evidence,
        "routes": routes,
    }))
}

pub(super) fn run(config: &Config, home: &Path, cases: &[Case]) -> Result<(), String> {
    let report = build(config, home, cases)?;
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    serde_json::to_writer_pretty(&mut stdout, &report)
        .map_err(|error| format!("cannot serialize parity ledger: {error}"))?;
    use std::io::Write;
    writeln!(stdout).map_err(|error| format!("cannot write parity ledger: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{
        Completeness, REQUIRED_CASE_IDS, direction_owner, feature_task, option_status,
        require_case_references,
    };
    use crate::parse_cases;
    use serde_json::Value;
    use std::fs;
    use std::path::Path;

    #[test]
    fn untested_case_or_constructor_evidence_prevents_complete() {
        let matched = vec![serde_json::json!({"status": "matched"})];
        let constructor = serde_json::json!({"status": "matched"});
        let complete_with_tested_evidence =
            |case_evidence: &[Value], constructor_evidence: &Value| {
                Completeness {
                    routes: &matched,
                    directions: &matched,
                    features: &matched,
                    options: &matched,
                    case_evidence,
                    ast_constructor_evidence: constructor_evidence,
                    unmapped_candidate_readers: &[],
                    unmapped_candidate_writers: &[],
                }
                .is_complete()
            };

        assert!(complete_with_tested_evidence(&matched, &constructor));

        let untested_case = vec![serde_json::json!({"status": "untested"})];
        assert!(!complete_with_tested_evidence(&untested_case, &constructor));
        assert!(!complete_with_tested_evidence(
            &matched,
            &serde_json::json!({"status": "untested"})
        ));
    }

    #[test]
    fn embedded_media_gap_is_assigned_to_the_resource_cli_task() {
        assert_eq!(
            feature_task("embedded-media"),
            Some("tk-wire-offline-resource-search-media-extraction-an-1f9a07")
        );
        assert_eq!(feature_task("unmapped-feature"), None);
    }

    #[test]
    fn rejected_in_scope_flags_are_candidate_gaps_not_passes() {
        assert_eq!(option_status("unsupported flag rejected"), "candidate_gap");
        assert_eq!(
            option_status("implemented for template writers"),
            "untested"
        );
        assert_eq!(
            option_status("conditional on external engine"),
            "conditional_unmeasured"
        );
    }

    #[test]
    fn missing_owner_is_rejected() {
        let entries = vec![serde_json::json!({"name": "markdown", "owner": " "})];
        assert!(direction_owner(&entries, "markdown").is_err());
    }

    #[test]
    fn unknown_case_format_is_rejected() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let manifest: Value =
            serde_json::from_slice(&fs::read(root.join("compat/3.14/manifest.json")).unwrap())
                .unwrap();
        let mut cases = parse_cases().unwrap();
        cases[0].reader = "unknown-format".to_owned();
        assert!(
            require_case_references(&manifest, &cases, root)
                .unwrap_err()
                .contains("unknown reader")
        );
    }

    #[test]
    fn removing_required_case_fails_the_ledger_negative_control() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let manifest: Value =
            serde_json::from_slice(&fs::read(root.join("compat/3.14/manifest.json")).unwrap())
                .unwrap();
        let mut without_control = parse_cases().unwrap();
        without_control.retain(|case| case.id != REQUIRED_CASE_IDS[0]);
        let error = require_case_references(&manifest, &without_control, root).unwrap_err();
        assert!(
            error.contains(REQUIRED_CASE_IDS[0]),
            "unexpected validation error: {error}"
        );
    }
}
