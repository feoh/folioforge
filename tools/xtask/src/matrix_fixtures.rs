//! Crosses one representative fixture per reader with every registered writer,
//! and groups the resulting differences for the aggregated matrix report.
//!
//! A difference found here is an observation, not a broken expectation: its row
//! has status `diff` and does not fail the matrix command. `failed` is kept for
//! a hand-written case that broke and for a pair the oracle could not answer.

use super::{
    Config, ROOT, Scratch, apply_normalization_exceptions, command_args, json_difference,
    normalize_structural, pdf_engine_ready, pdf_facts, run_candidate, run_reference, sha256,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const REGISTRY: &str = include_str!("../../../compat/3.14/matrix-fixtures.json");
/// Marks report rows produced by this module, as opposed to hand-written cases.
pub(super) const SOURCE: &str = "matrix_fixture";
const EXCERPT_CHARS: usize = 160;

#[derive(Debug)]
pub(super) struct MatrixFixture {
    pub(super) reader: String,
    pub(super) input: PathBuf,
    /// Repository-relative form of `input`, as written in the registry.
    input_name: String,
    features: Vec<String>,
    /// Recorded for fixtures built by a script rather than edited by hand.
    #[cfg_attr(not(test), allow(dead_code))]
    built_sha256: Option<String>,
}

pub(super) fn load(root: &Path) -> Result<Vec<MatrixFixture>, String> {
    let registry: Value = serde_json::from_str(REGISTRY)
        .map_err(|error| format!("invalid matrix fixture registry: {error}"))?;
    let rows = registry["fixtures"]
        .as_array()
        .ok_or("matrix fixture registry lacks a fixtures array")?;
    let mut seen = BTreeSet::new();
    rows.iter()
        .map(|row| {
            let string = |key: &str| {
                row[key]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("matrix fixture lacks string field {key:?}: {row}"))
            };
            let reader = string("reader")?;
            if !seen.insert(reader.clone()) {
                return Err(format!("reader {reader} has more than one matrix fixture"));
            }
            let input_name = string("input")?;
            let input = root.join(&input_name);
            if !input.is_file() {
                return Err(format!("matrix fixture does not exist: {input_name}"));
            }
            let features = row["features"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|feature| feature.as_str().map(str::to_owned))
                .collect();
            Ok(MatrixFixture {
                reader,
                input,
                input_name,
                features,
                built_sha256: row["sha256"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// How two outputs of `writer` are compared. Markup is compared as a tree and
/// packages member by member, as `CONFORMANCE.md` describes; the rest is exact.
/// Readers whose fixture holds raw TeX. Folioforge refuses to hand that to a
/// PDF engine, which would execute it (docs/pdf-writer.md).
const RAW_TEX_READERS: [&str; 4] = ["json", "latex", "native", "xml"];
const RAW_TEX_REFUSAL: &str =
    "pdf: raw markup is unsupported because PDF engines execute intermediate source";

/// Whether a row is a difference of a reader fixture that is not on record.
/// The other rows with a difference are cases with a `known_gap`.
pub(super) fn is_unexpected_difference(row: &Value) -> bool {
    let text = |key: &str| row[key].as_str().unwrap_or_default();
    text("case_id").starts_with("matrix-fixture-")
        && text("status") == "diff"
        && !(text("writer") == "pdf"
            && RAW_TEX_READERS.contains(&text("reader"))
            && text("detail").ends_with(RAW_TEX_REFUSAL))
}

pub(super) fn comparison_for(writer: &str) -> &'static str {
    match writer {
        "json" | "csljson" => "json",
        "ipynb" => "ipynb",
        "html" | "html4" | "html5" | "dzslides" | "revealjs" | "s5" | "slideous" | "slidy" => {
            "html"
        }
        "docbook" | "docbook4" | "docbook5" | "fb2" | "fodt" | "opendocument" | "opml" | "tei"
        | "xml" => "xml",
        writer if writer.starts_with("jats") => "xml",
        "icml" => "icml",
        "docx" | "odt" | "pptx" | "epub" | "epub2" | "epub3" | "chunkedhtml" => "zip",
        "pdf" => "pdf",
        _ => "text",
    }
}

/// What both tools style a package with, and the values that vary between runs.
pub(super) struct PackageSetup {
    /// The option that names the shared file.
    pub(super) option: &'static str,
    pub(super) path: &'static str,
    pub(super) exceptions: &'static [&'static str],
}

/// Folioforge ships its own reference documents, so without shared ones no two
/// Office packages could be equal. EPUB gets a shared stylesheet as well.
pub(super) fn package_setup(writer: &str) -> Option<PackageSetup> {
    Some(match writer {
        "docx" => PackageSetup {
            option: "--reference-doc",
            path: "tests/compat/docx/writer/reference.docx",
            exceptions: &["docx-core-created-modified-timestamps"],
        },
        "pptx" => PackageSetup {
            option: "--reference-doc",
            path: "tests/compat/pptx/writer/reference.pptx",
            exceptions: &["pptx-core-created-modified-timestamps"],
        },
        "odt" => PackageSetup {
            option: "--reference-doc",
            path: "crates/folio-formats/tests/compat/odf/writer/styles.odt",
            exceptions: &["odt-meta-timestamps"],
        },
        "fodt" => PackageSetup {
            option: "--reference-doc",
            path: "crates/folio-formats/tests/compat/odf/writer/styles.odt",
            exceptions: &["fodt-meta-timestamps"],
        },
        "epub" | "epub2" | "epub3" => PackageSetup {
            option: "--css",
            path: "crates/folio-formats/reference/epub.css",
            exceptions: &["epub-generated-identity"],
        },
        _ => return None,
    })
}

/// The `--readers` and `--writers` selection of a matrix run. A pair must be on
/// both lists, or on at least one of them when `either` is set.
#[derive(Default)]
pub(super) struct PairFilter {
    readers: BTreeSet<String>,
    writers: BTreeSet<String>,
    pub(super) either: bool,
}

impl PairFilter {
    pub(super) fn set(&mut self, option: &str, value: &str) -> Result<(), String> {
        let target = match option {
            "--readers" => &mut self.readers,
            "--writers" => &mut self.writers,
            _ => return Err(format!("unknown matrix filter {option:?}")),
        };
        for name in value.split(',').map(str::trim) {
            if name.is_empty() {
                return Err(format!("{option} contains an empty format name"));
            }
            target.insert(name.to_owned());
        }
        Ok(())
    }

    pub(super) fn is_active(&self) -> bool {
        self.either || !(self.readers.is_empty() && self.writers.is_empty())
    }

    /// Whether a sweep of single formats covers this one. Naming only formats
    /// of the other direction leaves it out.
    pub(super) fn selects_writer(&self, writer: &str) -> bool {
        !self.is_active() || self.writers.contains(writer)
    }

    pub(super) fn selects_reader(&self, reader: &str) -> bool {
        !self.is_active() || self.readers.contains(reader)
    }

    pub(super) fn accepts(&self, reader: &str, writer: &str) -> bool {
        if self.either {
            self.readers.contains(reader) || self.writers.contains(writer)
        } else {
            (self.readers.is_empty() || self.readers.contains(reader))
                && (self.writers.is_empty() || self.writers.contains(writer))
        }
    }

    /// Rejects a name that is not in the pinned inventory, so a typo cannot
    /// select nothing and look like a clean result.
    pub(super) fn check(&self, pairs: &[(String, String)]) -> Result<(), String> {
        if self.either && (self.readers.is_empty() || self.writers.is_empty()) {
            return Err("--either needs both --readers and --writers".into());
        }
        let unknown = self
            .readers
            .iter()
            .find(|name| !pairs.iter().any(|(reader, _)| reader == *name))
            .or_else(|| {
                self.writers
                    .iter()
                    .find(|name| !pairs.iter().any(|(_, writer)| writer == *name))
            });
        match unknown {
            Some(name) => Err(format!("matrix filter names an unknown format {name:?}")),
            None => Ok(()),
        }
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn excerpt(text: &str) -> String {
    let mut shortened = text.chars().take(EXCERPT_CHARS).collect::<String>();
    if text.chars().count() > EXCERPT_CHARS {
        shortened.push('…');
    }
    shortened
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    excerpt(
        text.lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim(),
    )
}

/// The first line that differs, with both versions of it.
fn text_difference(reference: &[u8], candidate: &[u8]) -> String {
    let (left, right) = (
        String::from_utf8_lossy(reference),
        String::from_utf8_lossy(candidate),
    );
    let (mut left, mut right) = (left.split('\n'), right.split('\n'));
    let mut line = 1;
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) if a == b => line += 1,
            (None, None) => return "outputs differ only in bytes that are not UTF-8".to_owned(),
            (a, b) => {
                let show = |side: Option<&str>| {
                    side.map_or_else(
                        || "end of output".to_owned(),
                        |text| format!("{:?}", excerpt(text)),
                    )
                };
                return format!("line {line}: reference {}, Folioforge {}", show(a), show(b));
            }
        }
    }
}

struct Difference {
    detail: String,
    /// Members that differ, when the output is a package.
    members: Vec<String>,
}

impl From<String> for Difference {
    fn from(detail: String) -> Self {
        Self {
            detail,
            members: Vec::new(),
        }
    }
}

/// Compares two successful outputs. Only the exceptions of `package_setup` are
/// applied, so any other value generated per run is reported as it is.
fn difference(
    kind: &str,
    reference: &[u8],
    candidate: &[u8],
    scratch: &Scratch,
    label: &str,
    config: &Config,
    exceptions: &[String],
) -> Option<Difference> {
    if reference == candidate {
        return None;
    }
    let parsed = |bytes: &[u8], side: &str| -> Result<Value, String> {
        match kind {
            "json" | "ipynb" => {
                let mut value: Value = serde_json::from_slice(bytes)
                    .map_err(|error| format!("{side} emitted invalid JSON: {error}"))?;
                if kind == "ipynb" {
                    crate::normalize_generated_cell_ids(&mut value);
                }
                Ok(value)
            }
            "pdf" => {
                let tools = config
                    .pdf_tools_dir
                    .as_deref()
                    .ok_or("PDF comparison requires --pdf-tools-dir")?;
                let facts = pdf_facts(bytes, scratch, &format!("{label}-{side}"), tools, false)?;
                serde_json::from_slice(&facts).map_err(|error| error.to_string())
            }
            _ => normalize_structural(kind, bytes, scratch, &format!("{label}-{side}"))
                .and_then(|value| apply_normalization_exceptions(kind, exceptions, value))
                .map_err(|error| format!("{side}: {}", error.trim())),
        }
    };
    if kind == "text" {
        return Some(text_difference(reference, candidate).into());
    }
    let left = match parsed(reference, "reference") {
        Ok(value) => value,
        // Pandoc copies raw markup through, so its own output need not parse.
        // The bytes are already known to differ.
        Err(error) => {
            return Some(
                format!(
                    "{}; compared as text: {}",
                    excerpt(error.lines().last().unwrap_or(&error)),
                    text_difference(reference, candidate)
                )
                .into(),
            );
        }
    };
    let right = match parsed(candidate, "Folioforge") {
        Ok(value) => value,
        Err(error) => {
            return Some(excerpt(error.lines().last().unwrap_or(&error)).into());
        }
    };
    let detail = json_difference(&left, &right, "")?;
    let mut members = Vec::new();
    if let (true, Some(a), Some(b)) = (kind == "zip", left.as_object(), right.as_object()) {
        members = a
            .keys()
            .chain(b.keys())
            .filter(|name| a.get(*name) != b.get(*name))
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    }
    Some(Difference {
        detail: excerpt(&detail),
        members,
    })
}

/// Runs both programs on one fixture with the same arguments.
fn run_pair(
    config: &Config,
    home: &Path,
    scratch: &Scratch,
    fixture: &MatrixFixture,
    writer: &str,
) -> Value {
    let reader = fixture.reader.as_str();
    let kind = comparison_for(writer);
    let mut row = json!({
        "case_id": format!("matrix-fixture-{reader}-{writer}"),
        "source": SOURCE,
        "reader": reader,
        "writer": writer,
        "features": fixture.features,
        "input": fixture.input_name,
        "compare_as": kind,
        "status": "conditional_unavailable",
        "detail": "PDF engine and inspection tools must be selected",
        "reference_output_empty": false,
        "folioforge_output_empty": false,
    });
    if writer == "pdf" && !pdf_engine_ready(config, false) {
        return row;
    }
    let mut args = command_args("pair", reader, writer);
    if let ("pdf", Some(engine)) = (writer, &config.pdf_engine) {
        args.push(format!("--pdf-engine={}", engine.display()));
    }
    let setup = package_setup(writer);
    if let Some(setup) = &setup {
        let path = Path::new(ROOT).join("../../").join(setup.path);
        args.push(format!("{}={}", setup.option, path.display()));
        row["shared_style"] = json!(setup.path);
    }
    let exceptions: Vec<String> = setup
        .map(|setup| {
            setup
                .exceptions
                .iter()
                .map(|name| (*name).to_owned())
                .collect()
        })
        .unwrap_or_default();
    let extra_paths = config.paths_for(writer);
    let reference = run_reference(
        &config.pandoc,
        home,
        &extra_paths,
        &args,
        Some(&fixture.input),
        &[],
    );
    let reference = match reference {
        Ok(output) => output,
        Err(error) => {
            row["status"] = json!("failed");
            row["detail"] = json!(error);
            return row;
        }
    };
    row["reference_exit"] = json!(reference.status.code());
    row["reference_output_sha256"] = json!(digest(&reference.stdout));
    row["reference_output_empty"] = json!(reference.stdout.is_empty());
    let candidate = run_candidate(
        &config.folioforge,
        home,
        &extra_paths,
        &args,
        &fixture.input,
        &[],
    );
    let candidate = match candidate {
        Ok(output) => output,
        Err(error) => {
            row["status"] = json!("diff");
            row["detail"] = json!(error);
            return row;
        }
    };
    row["folioforge_exit"] = json!(candidate.status.code());
    row["folioforge_output_sha256"] = json!(digest(&candidate.stdout));
    row["folioforge_output_empty"] = json!(candidate.stdout.is_empty());
    let label = format!("matrix-{reader}-{writer}");
    let (status, detail, members) = judge(
        kind,
        &reference,
        &candidate,
        scratch,
        &label,
        config,
        &exceptions,
    );
    row["status"] = json!(status);
    row["detail"] = json!(detail);
    if !members.is_empty() {
        row["differing_members"] = json!(members);
    }
    row
}

pub(super) fn judge(
    kind: &str,
    reference: &Output,
    candidate: &Output,
    scratch: &Scratch,
    label: &str,
    config: &Config,
    exceptions: &[String],
) -> (&'static str, Option<String>, Vec<String>) {
    let exit = |output: &Output| {
        output
            .status
            .code()
            .map_or_else(|| "a signal".to_owned(), |code| code.to_string())
    };
    if reference.status.code() != candidate.status.code() {
        let failed = if candidate.status.success() {
            &reference.stderr
        } else {
            &candidate.stderr
        };
        return (
            "diff",
            Some(format!(
                "exit status: reference {}, Folioforge {}: {}",
                exit(reference),
                exit(candidate),
                first_line(failed)
            )),
            Vec::new(),
        );
    }
    if !reference.status.success() {
        return (
            "observed_both_failed",
            Some(format!(
                "Pandoc and Folioforge both exited {}: {}",
                exit(reference),
                first_line(&reference.stderr)
            )),
            Vec::new(),
        );
    }
    if reference.stdout.is_empty() && candidate.stdout.is_empty() {
        return (
            "observed_empty",
            Some("Pandoc and Folioforge both emitted an empty output for this fixture".to_owned()),
            Vec::new(),
        );
    }
    match difference(
        kind,
        &reference.stdout,
        &candidate.stdout,
        scratch,
        label,
        config,
        exceptions,
    ) {
        None => ("passed", None, Vec::new()),
        Some(found) => ("diff", Some(found.detail), found.members),
    }
}

/// Runs every pair on `jobs` threads and returns rows in the order given.
pub(super) fn run_pairs(
    config: &Config,
    home: &Path,
    scratch: &Scratch,
    pairs: &[(&MatrixFixture, &str)],
    jobs: usize,
) -> Result<Vec<Value>, String> {
    // Without this a missing interpreter would look like a difference in every
    // markup and package pair.
    Command::new("python3")
        .arg("--version")
        .output()
        .map_err(|error| format!("matrix comparison requires python3: {error}"))?;
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(vec![Value::Null; pairs.len()]);
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, pairs.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((fixture, writer)) = pairs.get(index) else {
                        break;
                    };
                    let row = run_pair(config, home, scratch, fixture, writer);
                    rows.lock().expect("matrix rows")[index] = row;
                }
            });
        }
    });
    let mut digests = BTreeMap::new();
    for (fixture, _) in pairs {
        if !digests.contains_key(&fixture.input) {
            digests.insert(fixture.input.clone(), sha256(&fixture.input)?);
        }
    }
    let mut rows = rows.into_inner().expect("matrix rows");
    for (row, (fixture, _)) in rows.iter_mut().zip(pairs) {
        row["input_sha256"] = json!(digests[&fixture.input]);
    }
    Ok(rows)
}

/// Maps each pinned format name to the module that owns its adapter, so formats
/// served by one adapter are grouped together.
fn owners(manifest: &Value, direction: &str) -> BTreeMap<String, String> {
    manifest[direction]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let owner = row["owner"].as_str()?;
            Some((
                row["name"].as_str()?.to_owned(),
                owner
                    .strip_prefix("folio-formats::")
                    .unwrap_or(owner)
                    .to_owned(),
            ))
        })
        .collect()
}

/// Whether a reader's own document matched, judged by its fixture's JSON pair.
fn reader_documents(cases: &[Value]) -> BTreeMap<&str, bool> {
    cases
        .iter()
        .filter(|row| row["source"] == SOURCE && row["writer"] == "json")
        .filter_map(|row| Some((row["reader"].as_str()?, row["status"] == "passed")))
        .collect()
}

/// Groups differing pairs by reader, writer and likely shared cause. Causes are
/// inferred from two facts only: how the pair failed, and whether the reader's
/// document already differed in the JSON pair.
pub(super) fn failure_groups(manifest: &Value, pairs: &[Value], cases: &[Value]) -> Value {
    let reader_owners = owners(manifest, "readers");
    let writer_owners = owners(manifest, "writers");
    let documents = reader_documents(cases);
    let fixture_rows = cases
        .iter()
        .filter(|row| row["source"] == SOURCE)
        .filter_map(|row| Some(((row["reader"].as_str()?, row["writer"].as_str()?), row)))
        .collect::<BTreeMap<_, _>>();
    let mut by_reader = BTreeMap::<&str, Vec<&str>>::new();
    let mut by_writer = BTreeMap::<&str, Vec<&str>>::new();
    let mut same_document = BTreeMap::<&str, usize>::new();
    let mut causes = BTreeMap::<String, Vec<(String, String)>>::new();
    for pair in pairs.iter().filter(|pair| pair["status"] == "diff") {
        let (Some(reader), Some(writer)) = (pair["reader"].as_str(), pair["writer"].as_str())
        else {
            continue;
        };
        by_reader.entry(reader).or_default().push(writer);
        by_writer.entry(writer).or_default().push(reader);
        let document = documents.get(reader).copied();
        if document == Some(true) {
            *same_document.entry(writer).or_default() += 1;
        }
        let owner = |owners: &BTreeMap<String, String>, name: &str| {
            owners.get(name).cloned().unwrap_or_else(|| name.to_owned())
        };
        let row = fixture_rows
            .get(&(reader, writer))
            .filter(|row| row["status"] == "diff");
        let detail = row.map_or("", |row| row["detail"].as_str().unwrap_or(""));
        let cause = if row.is_none() {
            "only a hand-written case differs; the matrix fixture matches".to_owned()
        } else if row.is_some_and(|row| row["folioforge_exit"].is_null()) {
            format!(
                "Folioforge did not finish: {}",
                owner(&writer_owners, writer)
            )
        } else if let Some(message) = detail.strip_prefix("exit status: ") {
            format!("exit status differs: {message}")
        } else if document == Some(false) {
            format!(
                "{} builds a different document",
                owner(&reader_owners, reader)
            )
        } else if document == Some(true) {
            format!(
                "{} renders the same document differently",
                owner(&writer_owners, writer)
            )
        } else {
            "unattributed: the reader's JSON pair was not run".to_owned()
        };
        causes
            .entry(cause)
            .or_default()
            .push((format!("{reader}→{writer}"), detail.to_owned()));
    }
    let mut causes = causes.into_iter().collect::<Vec<_>>();
    causes.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    json!({
        "total": by_reader.values().map(Vec::len).sum::<usize>(),
        "by_reader": by_reader.iter().map(|(reader, writers)| json!({
            "reader": reader,
            "count": writers.len(),
            "reader_document_matches": documents.get(reader),
            "writers": writers,
        })).collect::<Vec<_>>(),
        "by_writer": by_writer.iter().map(|(writer, readers)| json!({
            "writer": writer,
            "count": readers.len(),
            "count_with_matching_reader_document": same_document.get(writer).copied().unwrap_or(0),
            "readers": readers,
        })).collect::<Vec<_>>(),
        "likely_causes": causes.iter().map(|(cause, found)| {
            // The JSON pair points straight at the document node that differs.
            let example = found
                .iter()
                .find(|(pair, _)| pair.ends_with("→json"))
                .unwrap_or(&found[0]);
            json!({
                "cause": cause,
                "basis": "inferred",
                "count": found.len(),
                "example": {"pair": example.0, "detail": example.1},
                "pairs": found.iter().map(|(pair, _)| pair).collect::<Vec<_>>(),
            })
        }).collect::<Vec<_>>(),
    })
}

/// Escapes text for a Markdown table cell.
pub(super) fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

pub(super) fn failures_markdown(groups: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or("").to_owned();
    let names = |value: &Value| {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let rows = |key: &str| groups[key].as_array().cloned().unwrap_or_default();
    let mut out = format!(
        "\n## Differing pairs\n\n{} pairs differ from pinned Pandoc.\n\n### By likely shared cause (inferred)\n\nEvery cause here is inferred, not diagnosed. A pair is put down to its reader when that reader's fixture already gives different Pandoc JSON, and to its writer when the JSON matches. A pair in the first group can hide a writer difference as well.\n\n| Likely cause | Pairs | Example | First difference |\n|---|---:|---|---|\n",
        groups["total"]
    );
    for row in rows("likely_causes") {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            cell(&text(&row["cause"])),
            row["count"],
            text(&row["example"]["pair"]),
            cell(&text(&row["example"]["detail"]))
        ));
    }
    out.push_str("\n### By reader\n\n| Reader | Pairs | JSON document matches | Writers |\n|---|---:|---|---|\n");
    for row in rows("by_reader") {
        let document = match row["reader_document_matches"].as_bool() {
            Some(true) => "yes",
            Some(false) => "no",
            None => "not run",
        };
        out.push_str(&format!(
            "| {} | {} | {document} | {} |\n",
            text(&row["reader"]),
            row["count"],
            names(&row["writers"])
        ));
    }
    out.push_str("\n### By writer\n\n| Writer | Pairs | With a matching reader document | Readers |\n|---|---:|---:|---|\n");
    for row in rows("by_writer") {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            text(&row["writer"]),
            row["count"],
            row["count_with_matching_reader_document"],
            names(&row["readers"])
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ROOT, reference_pairs};

    fn root() -> PathBuf {
        Path::new(ROOT).join("../..")
    }

    #[test]
    fn every_pinned_reader_has_one_matrix_fixture() {
        let fixtures = load(&root()).unwrap();
        let covered = fixtures
            .iter()
            .map(|fixture| fixture.reader.clone())
            .collect::<BTreeSet<_>>();
        let readers = reference_pairs()
            .unwrap()
            .into_iter()
            .map(|(reader, _)| reader)
            .collect::<BTreeSet<_>>();
        assert_eq!(covered, readers);
        assert!(fixtures.iter().all(|fixture| !fixture.features.is_empty()));
    }

    #[test]
    fn built_package_fixtures_match_their_recorded_digests() {
        let built = load(&root())
            .unwrap()
            .into_iter()
            .filter_map(|fixture| Some((fixture.built_sha256.clone()?, fixture)))
            .collect::<Vec<_>>();
        assert_eq!(
            built
                .iter()
                .map(|(_, f)| f.reader.as_str())
                .collect::<Vec<_>>(),
            ["docx", "epub", "fodt", "odt", "pptx", "xlsx"]
        );
        for (expected, fixture) in built {
            assert_eq!(
                sha256(&fixture.input).unwrap(),
                expected,
                "{}",
                fixture.reader
            );
        }
    }

    #[test]
    fn filters_combine_and_reject_unknown_names() {
        let pairs = reference_pairs().unwrap();
        let mut filter = PairFilter::default();
        assert!(!filter.is_active() && filter.accepts("rst", "html"));
        filter.set("--readers", "rst, org").unwrap();
        assert!(filter.is_active());
        assert!(filter.accepts("rst", "html") && !filter.accepts("html", "org"));
        filter.either = true;
        assert!(filter.check(&pairs).unwrap_err().contains("--either"));
        filter.set("--writers", "html").unwrap();
        assert!(filter.check(&pairs).is_ok());
        assert!(filter.accepts("rst", "man") && filter.accepts("man", "html"));
        assert!(!filter.accepts("man", "man"));
        filter.either = false;
        assert!(filter.accepts("rst", "html") && !filter.accepts("rst", "man"));
        // `pod` is only a reader, so it cannot select a writer.
        filter.set("--writers", "pod").unwrap();
        assert!(filter.check(&pairs).unwrap_err().contains("\"pod\""));
        assert!(filter.set("--readers", "rst,,org").is_err());
    }

    #[test]
    fn text_difference_names_the_first_differing_line() {
        assert_eq!(
            text_difference(b"same\nleft\n", b"same\nright\n"),
            "line 2: reference \"left\", Folioforge \"right\""
        );
        assert_eq!(
            text_difference(b"same", b"same\nmore"),
            "line 2: reference end of output, Folioforge \"more\""
        );
    }

    #[test]
    fn failures_are_attributed_by_the_readers_json_pair() {
        let manifest = json!({
            "readers": [
                {"name": "org", "owner": "folio-formats::reader::org"},
                {"name": "rst", "owner": "folio-formats::reader::rst"},
            ],
            "writers": [{"name": "man", "owner": "folio-formats::writer::man"}],
        });
        let row = |reader: &str, writer: &str, status: &str, detail: &str| {
            json!({"source": SOURCE, "reader": reader, "writer": writer, "status": status,
                "detail": detail, "folioforge_exit": 0})
        };
        let cases = [
            row("org", "json", "diff", "/blocks/0"),
            row("org", "man", "diff", "line 1"),
            row("rst", "json", "passed", ""),
            row("rst", "man", "diff", "line 9"),
        ];
        let pairs = cases
            .iter()
            .map(|row| {
                let status = if row["status"] == "passed" {
                    "match"
                } else {
                    "diff"
                };
                json!({"reader": row["reader"], "writer": row["writer"], "status": status})
            })
            .collect::<Vec<_>>();
        let groups = failure_groups(&manifest, &pairs, &cases);
        assert_eq!(groups["total"], 3);
        let causes = groups["likely_causes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["cause"].as_str().unwrap(),
                    row["count"].as_u64().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            causes,
            [
                ("reader::org builds a different document", 2),
                ("writer::man renders the same document differently", 1),
            ]
        );
        assert_eq!(
            groups["by_writer"][1]["count_with_matching_reader_document"],
            1
        );
        assert!(failures_markdown(&groups).contains("| rst | 1 | yes | man |"));
    }
}
