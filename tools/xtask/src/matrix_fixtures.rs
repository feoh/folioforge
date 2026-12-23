//! Crosses one representative fixture per reader with every registered writer,
//! and groups the resulting differences for the aggregated matrix report.
//!
//! A difference found here is an observation, not a broken expectation: its row
//! has status `diff` and does not fail the matrix command. `failed` is kept for
//! a hand-written case that broke and for a pair the oracle could not answer.

use super::{
    Config, Scratch, command_args, json_difference, normalize_structural, pdf_engine_ready,
    pdf_facts, run_candidate, run_reference, sha256,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const REGISTRY: &str = include_str!("../../../compat/3.14/matrix-fixtures.json");
/// Marks report rows produced by this module, as opposed to hand-written cases.
pub(super) const SOURCE: &str = "matrix_fixture";
const EXCERPT_CHARS: usize = 160;

#[derive(Debug)]
pub(super) struct MatrixFixture {
    pub(super) reader: String,
    input: PathBuf,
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
fn comparison_for(writer: &str) -> &'static str {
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

/// The `--readers`, `--writers` and `--formats` selection of a matrix run.
/// `formats` keeps a pair when either side is listed; the filters combine.
#[derive(Default)]
pub(super) struct PairFilter {
    readers: BTreeSet<String>,
    writers: BTreeSet<String>,
    formats: BTreeSet<String>,
}

impl PairFilter {
    pub(super) fn set(&mut self, option: &str, value: &str) -> Result<(), String> {
        let target = match option {
            "--readers" => &mut self.readers,
            "--writers" => &mut self.writers,
            "--formats" => &mut self.formats,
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
        !(self.readers.is_empty() && self.writers.is_empty() && self.formats.is_empty())
    }

    pub(super) fn accepts(&self, reader: &str, writer: &str) -> bool {
        (self.readers.is_empty() || self.readers.contains(reader))
            && (self.writers.is_empty() || self.writers.contains(writer))
            && (self.formats.is_empty()
                || self.formats.contains(reader)
                || self.formats.contains(writer))
    }

    /// Rejects a name that is not in the pinned inventory, so a typo cannot
    /// select nothing and look like a clean result.
    pub(super) fn check(&self, pairs: &[(String, String)]) -> Result<(), String> {
        let unknown = |names: &BTreeSet<String>, known: &dyn Fn(&str) -> bool| {
            names.iter().find(|name| !known(name)).cloned()
        };
        let is_reader = |name: &str| pairs.iter().any(|(reader, _)| reader == name);
        let is_writer = |name: &str| pairs.iter().any(|(_, writer)| writer == name);
        let found = unknown(&self.readers, &is_reader)
            .or_else(|| unknown(&self.writers, &is_writer))
            .or_else(|| unknown(&self.formats, &|name| is_reader(name) || is_writer(name)));
        match found {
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
                    side.map_or_else(|| "end of output".to_owned(), |text| {
                        format!("{:?}", excerpt(text))
                    })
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

/// Compares two successful outputs. No normalization exception is applied, so a
/// value Pandoc generates per run (a timestamp, a UUID) is reported as it is.
fn difference(
    kind: &str,
    reference: &[u8],
    candidate: &[u8],
    scratch: &Scratch,
    label: &str,
    config: &Config,
) -> Result<Option<Difference>, String> {
    if reference == candidate {
        return Ok(None);
    }
    let parsed = |bytes: &[u8], side: &str| -> Result<Value, String> {
        match kind {
            "json" | "ipynb" => {
                let mut value: Value = serde_json::from_slice(bytes)
                    .map_err(|error| format!("{side} emitted invalid JSON: {error}"))?;
                if kind == "ipynb" {
                    // The same generated-cell-id rule as `compare_ipynb`.
                    for cell in value["cells"].as_array_mut().into_iter().flatten() {
                        if let Some(cell) = cell.as_object_mut() {
                            cell.remove("id");
                        }
                    }
                }
                Ok(value)
            }
            "pdf" => {
                let tools = config
                    .pdf_tools_dir
                    .as_deref()
                    .ok_or("PDF comparison requires --pdf-tools-dir")?;
                let facts = pdf_facts(bytes, scratch, &format!("{label}-{side}"), tools)?;
                serde_json::from_slice(&facts).map_err(|error| error.to_string())
            }
            _ => normalize_structural(kind, bytes, scratch, &format!("{label}-{side}"))
                .map_err(|error| format!("{side}: {}", error.trim())),
        }
    };
    if kind == "text" {
        return Ok(Some(text_difference(reference, candidate).into()));
    }
    let left = match parsed(reference, "reference") {
        Ok(value) => value,
        // Pandoc copies raw markup through, so its own output need not parse.
        // The bytes are already known to differ.
        Err(error) => {
            return Ok(Some(
                format!(
                    "{}; compared as text: {}",
                    excerpt(error.lines().last().unwrap_or(&error)),
                    text_difference(reference, candidate)
                )
                .into(),
            ));
        }
    };
    let right = match parsed(candidate, "Folioforge") {
        Ok(value) => value,
        Err(error) => {
            return Ok(Some(
                excerpt(error.lines().last().unwrap_or(&error)).into(),
            ));
        }
    };
    let Some(detail) = json_difference(&left, &right, "") else {
        return Ok(None);
    };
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
    Ok(Some(Difference {
        detail: excerpt(&detail),
        members,
    }))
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
    if writer == "pdf" && !pdf_engine_ready(config) {
        return row;
    }
    let mut args = command_args("pair", reader, writer);
    if let ("pdf", Some(engine)) = (writer, &config.pdf_engine) {
        args.push(format!("--pdf-engine={}", engine.display()));
    }
    let extra_paths = config.execution_paths();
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
    let (status, detail, members) =
        judge(kind, &reference, &candidate, scratch, &label, config);
    row["status"] = json!(status);
    row["detail"] = json!(detail);
    if !members.is_empty() {
        row["differing_members"] = json!(members);
    }
    row
}

fn judge(
    kind: &str,
    reference: &Output,
    candidate: &Output,
    scratch: &Scratch,
    label: &str,
    config: &Config,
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
            Some(
                "Pandoc and Folioforge both emitted an empty output for this fixture".to_owned(),
            ),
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
    ) {
        Ok(None) => ("passed", None, Vec::new()),
        Ok(Some(found)) => ("diff", Some(found.detail), found.members),
        Err(error) => ("failed", Some(error), Vec::new()),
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
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(vec![Value::Null; pairs.len()]);
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, pairs.len().max(1)) {
            scope.spawn(|| {
                while let Some((fixture, writer)) = pairs.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let index = pairs
                        .iter()
                        .position(|pair| std::ptr::eq(pair.0, *fixture) && pair.1 == *writer)
                        .expect("the pair came from this slice");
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
