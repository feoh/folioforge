//! `xtask sweep` compares both programs on every document fixture and every
//! writer, and on every reader input of the registered cases.
//!
//! The matrix runs one fixture per pair, so a clean matrix still hides
//! differences. The sweep finds them, shrinks each document to what is needed
//! to show the difference, and groups equal results. `--pin REPORT` then turns
//! what is left in a report into cases with `known_gap`.

use super::matrix_fixtures::{self, PairFilter};
use super::{
    Case, Config, ROOT, Scratch, base_format, command_args, in_parallel, native_names, parse_cases,
    parse_config, reference_pairs, run_candidate, run_reference, verify_config, write_report,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const FIXTURE_ROOTS: [&str; 2] = ["crates/folio-formats/tests/compat", "tests/compat"];
/// Larger fixtures probe limits, not output.
const MAX_FIXTURE_BYTES: u64 = 300_000;
/// Runs of both programs that shrinking one document may take.
const MAX_SHRINK_RUNS: usize = 250;
/// Seconds that one conversion may take. Pandoc never finishes on some small
/// documents, which shrinking runs into.
const SECONDS: u64 = 10;
/// Readers that take each other's input: a construct of one dialect must also
/// be treated alike where the dialect does not have it.
const DIALECTS: [&[&str]; 2] = [
    &[
        "markdown",
        "markdown_github",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_strict",
        "commonmark",
        "commonmark_x",
        "gfm",
    ],
    &["jats", "bits"],
];

/// Where pinned differences live. They are parts of other fixtures, so a sweep
/// does not read them again.
const PINNED: &str = "crates/folio-formats/tests/compat/sweep";

/// Shapes that differ on purpose, each with its reason.
const DELIBERATE: &str = include_str!("../../../compat/3.14/sweep-deliberate.json");

/// Why a difference is not a gap: a recorded decision, or `None`.
fn deliberate(writer: &str, signature: &str) -> Result<Option<String>, String> {
    let rows: Vec<Value> = serde_json::from_str(DELIBERATE)
        .map_err(|error| format!("invalid sweep-deliberate.json: {error}"))?;
    Ok(rows
        .iter()
        .find(|row| {
            row["writer"] == writer
                && row["contains"]
                    .as_str()
                    .is_some_and(|part| !part.is_empty() && signature.contains(part))
        })
        .and_then(|row| row["reason"].as_str().map(str::to_owned)))
}

/// Documents whose difference has the cause that a case records, by writer. Two
/// documents of one shape can differ for two reasons, so a person compares the
/// whole output before a document goes in here.
const SAME_CAUSE: &str = "compat/3.14/sweep-same-cause.json";

/// The ids of the cases that together explain a whole difference, by writer and
/// by input. Most documents need one.
type SameCause = BTreeMap<String, BTreeMap<String, Vec<String>>>;

fn read_same_cause(root: &Path, cases: &[Case]) -> Result<SameCause, String> {
    let text = fs::read_to_string(root.join(SAME_CAUSE))
        .map_err(|error| format!("cannot read {SAME_CAUSE}: {error}"))?;
    let rows =
        serde_json::from_str(&text).map_err(|error| format!("invalid {SAME_CAUSE}: {error}"))?;
    check_same_cause(&rows, cases)?;
    Ok(rows)
}

/// Every entry must name a case that still records a gap.
fn check_same_cause(rows: &SameCause, cases: &[Case]) -> Result<(), String> {
    for (writer, inputs) in rows {
        for (input, ids) in inputs {
            if ids.is_empty() {
                return Err(format!("{SAME_CAUSE}: {writer} {input} names no case"));
            }
            for id in ids {
                let problem = match cases.iter().find(|case| case.id == *id) {
                    None => "does not exist",
                    Some(case) if case.known_gap.is_none() => "has no known_gap",
                    Some(_) => continue,
                };
                return Err(format!(
                    "{SAME_CAUSE}: {writer} {input}: the case {id} {problem}"
                ));
            }
        }
    }
    Ok(())
}

/// The entries for the swept writers that hold nothing: the sweep has no such
/// document, or `differs` says that it matches Pandoc now.
fn stale_same_cause(
    rows: &SameCause,
    writers: &BTreeSet<&str>,
    documents: &BTreeSet<String>,
    differs: impl Fn(&str, &str) -> bool,
) -> Vec<String> {
    rows.iter()
        .filter(|(writer, _)| writers.contains(writer.as_str()))
        .flat_map(|(writer, inputs)| inputs.keys().map(move |input| (writer, input)))
        .filter_map(|(writer, input)| {
            let problem = if !documents.contains(input) {
                "is no document of the sweep"
            } else if !differs(writer, input) {
                "does not differ any more"
            } else {
                return None;
            };
            Some(format!("{writer} {input} {problem}"))
        })
        .collect()
}

/// Whether a group is pinned, and which of its members only the shape of
/// another case holds. NAMED members are the input of a case, CONFIRMED ones
/// have an entry in `sweep-same-cause.json`.
fn judge_group(members: &[(bool, bool)], shape_is_held: bool) -> (bool, Vec<bool>) {
    let pinned = shape_is_held
        || members.iter().any(|(named, _)| *named)
        || members.iter().all(|(_, confirmed)| *confirmed);
    let by_shape = members
        .iter()
        .map(|(named, confirmed)| pinned && !named && !confirmed)
        .collect();
    (pinned, by_shape)
}

/// The format whose adapter this one shares. A shape that differs in both is
/// pinned for that format only.
fn main_name(name: &str) -> &str {
    match name {
        "html4" | "html5" | "dzslides" | "revealjs" | "s5" | "slideous" | "slidy" => "html",
        "docbook4" | "docbook5" => "docbook",
        "epub2" | "epub3" => "epub",
        "asciidoc_legacy" | "asciidoctor" => "asciidoc",
        "commonmark_x" | "gfm" => "commonmark",
        "beamer" => "latex",
        "ansi" => "plain",
        "biblatex" => "bibtex",
        "fodt" | "opendocument" => "odt",
        "bits" => "jats",
        _ if name.starts_with("jats") => "jats",
        _ if name.starts_with("bbcode") => "bbcode",
        _ if name.starts_with("markdown") => "markdown",
        _ => name,
    }
}

/// The documents that already differed, by `reader>writer`. A document that is
/// not listed matched the reference once.
const BASELINE: &str = "compat/3.14/sweep-baseline.json";

type Baseline = BTreeMap<String, BTreeSet<String>>;

fn read_baseline(root: &Path) -> Result<Baseline, String> {
    let text = fs::read_to_string(root.join(BASELINE))
        .map_err(|error| format!("cannot read {BASELINE}: {error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("invalid {BASELINE}: {error}"))
}

/// The documents of one route that differ now and did not before, and the
/// number of those that differed before and match now.
fn compare_with_baseline(
    before: Option<&BTreeSet<String>>,
    now: &BTreeSet<String>,
) -> (Vec<String>, usize) {
    let empty = BTreeSet::new();
    let before = before.unwrap_or(&empty);
    (
        now.difference(before).cloned().collect(),
        before.difference(now).count(),
    )
}

struct Job {
    reader: String,
    writer: String,
    input: PathBuf,
}

pub(super) struct Runner<'a> {
    config: &'a Config,
    home: &'a Path,
    scratch: &'a Scratch,
    standalone: bool,
    /// Extra argument for both programs.
    extra: Option<&'static str>,
    /// The options of a case, for both programs.
    options: Vec<String>,
    next: AtomicU64,
    /// Route and document of the conversions that Pandoc did not finish.
    unanswered: Mutex<Vec<(String, PathBuf)>>,
    both_failed: AtomicU64,
    /// Why Folioforge could not be started, the first time.
    not_started: Mutex<Option<String>>,
}

impl<'a> Runner<'a> {
    pub(super) fn new(
        config: &'a Config,
        home: &'a Path,
        scratch: &'a Scratch,
        standalone: bool,
    ) -> Self {
        super::PROCESS_SECONDS.store(SECONDS, Ordering::Relaxed);
        Self {
            config,
            home,
            scratch,
            standalone,
            extra: None,
            options: Vec::new(),
            next: AtomicU64::new(0),
            unanswered: Mutex::default(),
            both_failed: AtomicU64::new(0),
            not_started: Mutex::default(),
        }
    }

    pub(super) fn with_options(mut self, options: Vec<String>) -> Self {
        self.options = options;
        self
    }
}

impl Runner<'_> {
    /// The arguments of a conversion and the exceptions of its comparison.
    fn arguments(
        &self,
        reader: &str,
        writer: &str,
        standalone: bool,
    ) -> (Vec<String>, Vec<String>) {
        let mut args = command_args("pair", reader, writer);
        if standalone {
            args.push("--standalone".into());
        }
        args.extend(self.extra.map(str::to_owned));
        let mut exceptions = Vec::new();
        let setup = matrix_fixtures::package_setup(writer);
        // The reference document of the setup takes the place of the case's.
        let replaced = setup.as_ref().map(|setup| format!("{}=", setup.option));
        args.extend(
            self.options
                .iter()
                .filter(|option| {
                    replaced
                        .as_ref()
                        .is_none_or(|name| !option.starts_with(name))
                })
                .cloned(),
        );
        if let Some(setup) = setup {
            let path = Path::new(ROOT).join("../../").join(setup.path);
            args.push(format!("{}={}", setup.option, path.display()));
            exceptions.extend(setup.exceptions.iter().map(|name| (*name).to_owned()));
        }
        (args, exceptions)
    }

    /// An error if Folioforge could not be started for some conversion, which
    /// was then not compared. A build replaces the program for a moment.
    pub(super) fn check_started(&self) -> Result<(), String> {
        match &*self.not_started.lock().expect("no panic holds it") {
            None => Ok(()),
            Some(error) => Err(format!(
                "{error}\nThe results are void. Run no cargo command meanwhile, or pass a copy of the program with --folioforge."
            )),
        }
    }

    /// How the programs differ on INPUT, or `None` when they agree.
    pub(super) fn difference(&self, reader: &str, writer: &str, input: &Path) -> Option<String> {
        self.difference_as(self.standalone, reader, writer, input)
    }

    /// Whether the programs differ on the complete document only, and agree
    /// on the fragment. A case for the fragment does not hold such a gap.
    fn standalone_only(&self, reader: &str, writer: &str, input: &Path) -> bool {
        self.standalone && self.difference_as(false, reader, writer, input).is_none()
    }

    fn difference_as(
        &self,
        standalone: bool,
        reader: &str,
        writer: &str,
        input: &Path,
    ) -> Option<String> {
        let (args, exceptions) = self.arguments(reader, writer, standalone);
        let config = self.config;
        let reference = match run_reference(&config.pandoc, self.home, &[], &args, Some(input), &[])
        {
            Ok(output) => output,
            // Without an answer from Pandoc there is nothing to match.
            Err(_) => {
                let job = (format!("{reader}>{writer}"), input.to_owned());
                self.unanswered.lock().expect("no panic holds it").push(job);
                return None;
            }
        };
        let candidate = match run_candidate(&config.folioforge, self.home, &[], &args, input, &[]) {
            Ok(output) => output,
            Err(error) if error.starts_with(super::CANNOT_START) => {
                let mut first = self.not_started.lock().expect("no panic holds it");
                first.get_or_insert(error);
                return None;
            }
            Err(error) => return Some(error),
        };
        let label = format!(
            "sweep-{:p}-{}",
            self,
            self.next.fetch_add(1, Ordering::Relaxed)
        );
        let kind = matrix_fixtures::comparison_for(writer);
        let (status, detail, _) = matrix_fixtures::judge(
            kind,
            &reference,
            &candidate,
            self.scratch,
            &label,
            config,
            &exceptions,
        );
        for side in ["reference", "Folioforge"] {
            let _ = fs::remove_file(self.scratch.0.join(format!("{label}-{side}.{kind}")));
        }
        if status == "observed_both_failed" {
            self.both_failed.fetch_add(1, Ordering::Relaxed);
        }
        (status == "diff").then(|| detail.unwrap_or_default())
    }

    /// Words of the document that Pandoc writes and Folioforge does not. A
    /// difference in markup may wait; text that is gone may not.
    pub(super) fn lost_words(&self, reader: &str, writer: &str, input: &Path) -> Vec<String> {
        if reader != "json" {
            return Vec::new();
        }
        let (args, _) = self.arguments(reader, writer, self.standalone);
        let config = self.config;
        let reference = run_reference(&config.pandoc, self.home, &[], &args, Some(input), &[]);
        let candidate = run_candidate(&config.folioforge, self.home, &[], &args, input, &[]);
        let (Ok(reference), Ok(candidate)) = (reference, candidate) else {
            return Vec::new();
        };
        if !reference.status.success() || !candidate.status.success() {
            return Vec::new();
        }
        let label = format!(
            "lost-{:p}-{}",
            self,
            self.next.fetch_add(1, Ordering::Relaxed)
        );
        let text = |bytes: &[u8], side: &str| {
            if matrix_fixtures::comparison_for(writer) != "zip" {
                return Some(String::from_utf8_lossy(bytes).into_owned());
            }
            let label = format!("{label}-{side}");
            let parts = super::normalize_structural("zip", bytes, self.scratch, &label);
            let _ = fs::remove_file(self.scratch.0.join(format!("{label}.zip")));
            parts.ok().map(|parts| parts.to_string())
        };
        let (Some(reference), Some(candidate)) = (
            text(&reference.stdout, "reference"),
            text(&candidate.stdout, "Folioforge"),
        ) else {
            return Vec::new();
        };
        let document = fs::read(input).unwrap_or_default();
        let mut words = BTreeSet::new();
        collect_words(
            &serde_json::from_slice(&document).unwrap_or_default(),
            &mut words,
        );
        missing_words(&words, &reference, &candidate)
    }

    /// Whether TEXT, as a file beside the media of its fixture, shows a
    /// difference of the same kind as DETAIL. With STANDALONE_ONLY, the
    /// fragment must also still match.
    fn still(
        &self,
        job: &Job,
        directory: &Path,
        text: &[u8],
        detail: &str,
        standalone_only: bool,
    ) -> bool {
        let name = format!("shrunk-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let extension = job.input.extension().unwrap_or_default();
        let input = directory.join(name).with_extension(extension);
        if fs::write(&input, text).is_err() {
            return false;
        }
        let same = self
            .difference(&job.reader, &job.writer, &input)
            .is_some_and(|found| kind_of(&found) == kind_of(detail))
            && (!standalone_only || self.standalone_only(&job.reader, &job.writer, &input));
        let _ = fs::remove_file(&input);
        same
    }
}

/// Exit differences keep their two statuses, so that shrinking a refused
/// document cannot end at an ordinary difference.
fn kind_of(detail: &str) -> &str {
    if detail.starts_with("exit status") {
        detail.split(':').nth(1).unwrap_or_default()
    } else {
        "output"
    }
}

/// Text without the control characters that XML forbids. Folioforge leaves them
/// out of XML on purpose, which joins the text around them.
fn without_controls(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || character.is_whitespace())
        .filter(|character| !matches!(character, '\u{b}' | '\u{c}'))
        .collect()
}

fn split_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// The words of every `Str` and code text in a document.
fn collect_words(value: &Value, words: &mut BTreeSet<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect_words(item, words)),
        Value::Object(fields) => {
            let text = match value["t"].as_str() {
                Some("Str") => value["c"].as_str(),
                Some("Code" | "CodeBlock") => value["c"][1].as_str(),
                _ => None,
            };
            let text = without_controls(text.unwrap_or_default());
            words.extend(split_words(&text).map(str::to_owned));
            fields
                .values()
                .for_each(|field| collect_words(field, words));
        }
        _ => {}
    }
}

fn missing_words(words: &BTreeSet<String>, reference: &str, candidate: &str) -> Vec<String> {
    let (reference, candidate) = (without_controls(reference), without_controls(candidate));
    let reference = split_words(&reference).collect::<BTreeSet<_>>();
    let candidate = split_words(&candidate).collect::<BTreeSet<_>>();
    words
        .iter()
        .filter(|word| reference.contains(word.as_str()) && !candidate.contains(word.as_str()))
        .cloned()
        .collect()
}

/// One way to make a document smaller.
#[derive(Clone, Debug)]
enum Step {
    Remove(Vec<Key>, usize),
    /// Put the children of a node in its place.
    Unwrap(Vec<Key>, usize),
    ClearAttr(Vec<Key>),
    Halve(Vec<Key>, bool),
    DropMeta(String),
}

#[derive(Clone, Debug)]
enum Key {
    Field(&'static str),
    Index(usize),
}

fn at<'a>(value: &'a mut Value, path: &[Key]) -> Option<&'a mut Value> {
    path.iter().try_fold(value, |value, key| match key {
        Key::Field(name) => value.get_mut(*name),
        Key::Index(index) => value.get_mut(*index),
    })
}

fn is_node(value: &Value) -> bool {
    value["t"].is_string()
        && !value["t"].as_str().is_some_and(|tag| {
            tag.starts_with("Align") || tag.starts_with("ColWidth") || tag.starts_with("Meta")
        })
}

fn is_attr(value: &Value) -> bool {
    value.as_array().is_some_and(|parts| {
        parts.len() == 3 && parts[0].is_string() && parts[1].is_array() && parts[2].is_array()
    })
}

/// The children of a container whose place they can take.
fn children(node: &Value) -> Option<&Vec<Value>> {
    let content = &node["c"];
    match node["t"].as_str()? {
        "Div" | "Span" | "Quoted" | "Cite" => content[1].as_array(),
        "BlockQuote" | "Emph" | "Strong" | "Underline" | "Strikeout" | "Superscript"
        | "Subscript" | "SmallCaps" => content.as_array(),
        "Link" => content[1].as_array(),
        "Figure" => content[2].as_array(),
        _ => None,
    }
}

/// The steps that keep a document well formed: whole blocks, inlines, list
/// items and table rows go, but never one of a tuple's parts or a cell, which
/// would leave a table that no reader makes.
fn steps(value: &Value, path: &mut Vec<Key>, parent: &str, out: &mut Vec<Step>) {
    match value {
        Value::Array(items) => {
            if is_attr(value) {
                if value != &json!(["", [], []]) {
                    out.push(Step::ClearAttr(path.clone()));
                }
                return;
            }
            let nodes = !items.is_empty() && items.iter().all(is_node);
            let entries = matches!(
                parent,
                "BulletList" | "DefinitionList" | "LineBlock" | "items"
            ) && items.len() > 1
                && items.iter().all(Value::is_array);
            let rows = items.len() > 1
                && items.iter().all(|row| {
                    row.as_array()
                        .is_some_and(|row| row.len() == 2 && is_attr(&row[0]) && row[1].is_array())
                });
            if (nodes && (items.len() > 1 || path.len() == 1)) || entries || rows {
                out.extend((0..items.len()).map(|index| Step::Remove(path.clone(), index)));
            }
            if nodes {
                for (index, item) in items.iter().enumerate() {
                    if children(item).is_some_and(|inner| !inner.is_empty()) {
                        out.push(Step::Unwrap(path.clone(), index));
                    }
                }
            }
            let inner = if parent == "OrderedList" { "items" } else { "" };
            for (index, item) in items.iter().enumerate() {
                path.push(Key::Index(index));
                steps(item, path, inner, out);
                path.pop();
            }
        }
        Value::Object(_) if value["c"] != Value::Null => {
            let tag = value["t"].as_str().unwrap_or_default().to_owned();
            path.push(Key::Field("c"));
            steps(&value["c"], path, &tag, out);
            path.pop();
        }
        Value::String(text) if text.chars().count() > 1 => {
            out.push(Step::Halve(path.clone(), true));
            out.push(Step::Halve(path.clone(), false));
        }
        _ => {}
    }
}

fn apply(document: &Value, step: &Step) -> Option<Value> {
    let mut document = document.clone();
    match step {
        Step::Remove(path, index) => {
            let list = at(&mut document, path)?.as_array_mut()?;
            // An emptied container is a document of its own kind, with its own
            // differences. Removing the container itself is another step.
            if *index >= list.len() || (list.len() == 1 && path.len() > 1) {
                return None;
            }
            list.remove(*index);
        }
        Step::Unwrap(path, index) => {
            let list = at(&mut document, path)?.as_array_mut()?;
            let inner = children(list.get(*index)?)?.clone();
            list.splice(*index..=*index, inner);
        }
        Step::ClearAttr(path) => *at(&mut document, path)? = json!(["", [], []]),
        Step::Halve(path, front) => {
            let text = at(&mut document, path)?;
            let characters = text.as_str()?.chars().collect::<Vec<_>>();
            let (left, right) = characters.split_at(characters.len() / 2);
            let half = if *front { left } else { right }.iter().collect::<String>();
            // So is one whose text became blank.
            if half.trim().is_empty() {
                return None;
            }
            *text = json!(half);
        }
        Step::DropMeta(name) => {
            document["meta"].as_object_mut()?.remove(name)?;
        }
    }
    Some(document)
}

/// Removes everything that KEEP does not need, within a number of trials.
fn shrink_document(mut document: Value, keep: impl Fn(&Value) -> bool) -> Value {
    let mut left = MAX_SHRINK_RUNS;
    let mut attempt = |candidate: &Value| {
        if left == 0 {
            return None;
        }
        left -= 1;
        Some(keep(candidate))
    };
    // Whole runs of top blocks first, which is where most of a fixture goes.
    let mut size = document["blocks"].as_array().map_or(0, Vec::len);
    while size > 0 {
        let mut start = 0;
        while start < document["blocks"].as_array().map_or(0, Vec::len) {
            let mut candidate = document.clone();
            let blocks = candidate["blocks"].as_array_mut().expect("blocks");
            let end = (start + size).min(blocks.len());
            blocks.drain(start..end);
            match attempt(&candidate) {
                None => return document,
                Some(true) => document = candidate,
                Some(false) => start += size,
            }
        }
        size /= 2;
    }
    loop {
        let mut candidates = document["meta"]
            .as_object()
            .into_iter()
            .flat_map(|meta| meta.keys().cloned().map(Step::DropMeta))
            .collect::<Vec<_>>();
        steps(
            &document["blocks"],
            &mut vec![Key::Field("blocks")],
            "",
            &mut candidates,
        );
        let before = document.clone();
        // Later steps first: removing an element leaves earlier paths valid.
        for step in candidates.iter().rev() {
            let Some(candidate) = apply(&document, step) else {
                continue;
            };
            if candidate == document {
                continue;
            }
            match attempt(&candidate) {
                None => return document,
                Some(true) => document = candidate,
                Some(false) => {}
            }
        }
        if document == before {
            return document;
        }
    }
}

/// Removes the lines, then the halves of lines, that KEEP does not need.
fn shrink_text(text: &str, keep: impl Fn(&str) -> bool) -> String {
    let mut left = MAX_SHRINK_RUNS;
    let mut lines = text
        .split_inclusive('\n')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut size = lines.len();
    while size > 0 {
        let mut start = 0;
        while start < lines.len() {
            if left == 0 {
                return lines.concat();
            }
            left -= 1;
            let mut candidate = lines.clone();
            candidate.drain(start..(start + size).min(lines.len()));
            if keep(&candidate.concat()) {
                lines = candidate;
            } else {
                start += size;
            }
        }
        size /= 2;
    }
    lines.concat()
}

/// The shape of a document: its nodes without their text. Documents of one
/// shape that differ in one writer nearly always share a cause.
fn shape(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let inner = items
                .iter()
                .map(shape)
                .filter(|item| !item.is_empty())
                .collect::<Vec<_>>();
            inner.join(" ")
        }
        Value::Object(fields) if fields.contains_key("blocks") => {
            let meta = fields["meta"].as_object();
            let names = meta.map(|meta| meta.keys().cloned().collect::<Vec<_>>().join(","));
            format!(
                "{}{}",
                names
                    .filter(|names| !names.is_empty())
                    .map(|names| format!("meta({names}) "))
                    .unwrap_or_default(),
                shape(&fields["blocks"])
            )
        }
        Value::Object(_) => {
            let tag = value["t"].as_str().unwrap_or_default();
            let inner = shape(&value["c"]);
            if inner.is_empty() {
                tag.to_owned()
            } else {
                format!("{tag}({inner})")
            }
        }
        _ => String::new(),
    }
}

fn files(directory: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let describe = |error| format!("cannot read {}: {error}", directory.display());
    for entry in fs::read_dir(directory).map_err(describe)? {
        let path = entry.map_err(describe)?.path();
        if path.is_dir() {
            files(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// Every distinct document fixture, in path order.
fn documents(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for directory in FIXTURE_ROOTS {
        files(&root.join(directory), &mut paths)?;
    }
    paths.sort();
    let mut seen = BTreeSet::new();
    Ok(paths
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter(|path| !path.starts_with(root.join(PINNED)))
        .filter(|path| fs::metadata(path).is_ok_and(|data| data.len() <= MAX_FIXTURE_BYTES))
        .filter(|path| {
            let Ok(value) = serde_json::from_slice::<Value>(&fs::read(path).unwrap_or_default())
            else {
                return false;
            };
            // Pandoc writes an infinite column width as null and reads it as NaN,
            // on which many of its writers hang or fail. Folioforge refuses it.
            let has_null_width = |text: &str| {
                text.contains(r#"{"c":null,"t":"ColWidth"}"#)
                    || text.contains(r#"{"t":"ColWidth","c":null}"#)
            };
            value["pandoc-api-version"].is_array()
                && !has_null_width(&value.to_string())
                && value["blocks"].is_array()
                && seen.insert(Sha256::digest(value.to_string()))
        })
        .collect())
}

/// Every reader and input that the cases name, spread over a reader's dialects.
fn reader_inputs(root: &Path, cases: &[Case]) -> BTreeSet<(String, PathBuf)> {
    let mut inputs = BTreeSet::new();
    // What a sweep pinned is a part of another input.
    let pinned = root.join(PINNED);
    for case in cases {
        let reader = base_format(&case.reader);
        let small = fs::metadata(&case.input).is_ok_and(|data| data.len() <= MAX_FIXTURE_BYTES);
        if reader == "json" || !small {
            continue;
        }
        let input = fs::canonicalize(&case.input).unwrap_or_else(|_| case.input.clone());
        if input.starts_with(&pinned) {
            continue;
        }
        let group = DIALECTS.iter().find(|group| group.contains(&reader));
        for reader in group.map_or(&[reader][..], |group| group) {
            inputs.insert(((*reader).to_owned(), input.clone()));
        }
    }
    inputs
}

/// A directory with copies of the media beside a fixture, so that a shrunk
/// document finds the same files.
fn media_directory(scratch: &Scratch, fixture: &Path, number: usize) -> PathBuf {
    let directory = scratch.0.join(format!("media-{number}"));
    let _ = fs::create_dir_all(&directory);
    for entry in fixture
        .parent()
        .and_then(|parent| fs::read_dir(parent).ok())
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        if path.is_file() && path.extension().is_none_or(|extension| extension != "json") {
            let _ = fs::copy(&path, directory.join(entry.file_name()));
        }
    }
    directory
}

/// Whether a case can hold a difference that a sweep found. A complete document
/// can differ where its fragment does not, so a fragment case holds only what
/// the fragment also shows, and a fragment sweep counts fragment cases alone.
fn can_hold(case: &Case, standalone: bool, standalone_only: bool) -> bool {
    let complete = case
        .writer_options
        .iter()
        .any(|option| option == "--standalone" || option == "-s");
    case.known_gap.is_some()
        && if complete {
            standalone
        } else {
            !standalone_only
        }
}

/// The shapes that cases with `known_gap` already hold, by reader and writer,
/// each with the id of such a case.
fn pinned_shapes(
    cases: &[Case],
    standalone: bool,
    standalone_only: bool,
) -> BTreeMap<(String, String, String), String> {
    cases
        .iter()
        .filter(|case| can_hold(case, standalone, standalone_only))
        .filter_map(|case| {
            let text = fs::read_to_string(&case.input).ok()?;
            let signature = if case.reader == "json" {
                shape(&serde_json::from_str(&text).ok()?)
            } else {
                text
            };
            let names = [&case.reader, &case.writer].map(|name| base_format(name).to_owned());
            let [reader, writer] = names;
            Some(((reader, writer, signature), case.id.clone()))
        })
        .collect()
}

/// Appends rows to a case file without reformatting what is there.
fn append_cases(path: &Path, rows: &[Value]) -> Result<(), String> {
    let old = fs::read_to_string(path).unwrap_or_else(|_| "[]".into());
    let body = old
        .trim_end()
        .strip_suffix(']')
        .ok_or_else(|| format!("{} is no JSON array", path.display()))?
        .trim_end();
    let mut text = body.to_owned();
    for row in rows {
        text.push_str(if text == "[" { "\n" } else { ",\n" });
        let row = serde_json::to_string_pretty(row).map_err(|error| error.to_string())?;
        text.push_str(&format!("  {}", row.replace('\n', "\n  ")));
    }
    text.push_str("\n]\n");
    fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Pins every group of a report that no case holds yet, most frequent first.
fn pin(root: &Path, runner: &mut Runner<'_>, cases: &[Case], report: &Path) -> Result<(), String> {
    let report: Value = serde_json::from_slice(
        &fs::read(report).map_err(|error| format!("cannot read {}: {error}", report.display()))?,
    )
    .map_err(|error| format!("invalid sweep report: {error}"))?;
    runner.standalone = report["standalone"] == true;
    let field = |row: &Value, name: &str| row[name].as_str().unwrap_or_default().to_owned();
    let mut groups = report["groups"]
        .as_array()
        .ok_or("a sweep report has groups")?
        .iter()
        .collect::<Vec<_>>();
    groups.sort_by_key(|group| std::cmp::Reverse(group["members"].as_array().map_or(0, Vec::len)));
    let held = [false, true]
        .map(|standalone_only| pinned_shapes(cases, runner.standalone, standalone_only));
    let taken = cases
        .iter()
        .map(|case| case.id.clone())
        .collect::<BTreeSet<_>>();
    let in_report = groups
        .iter()
        .map(|group| {
            (
                field(group, "reader"),
                field(group, "writer"),
                field(group, "shape"),
                group["standalone_only"] == true,
            )
        })
        .collect::<BTreeSet<_>>();
    let directory = root.join(PINNED);
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let mut files = BTreeMap::<String, Vec<Value>>::new();
    let mut skipped = 0;
    let mut decided = 0;
    for group in groups {
        let (reader, writer) = (field(group, "reader"), field(group, "writer"));
        let signature = field(group, "shape");
        let key =
            |reader: &str, writer: &str| (reader.to_owned(), writer.to_owned(), signature.clone());
        let shared = key(main_name(&reader), main_name(&writer));
        let own = key(&reader, &writer);
        let standalone_only = group["standalone_only"] == true;
        let held = &held[usize::from(standalone_only)];
        if group["pinned"] == true
            || held.contains_key(&own)
            || held.contains_key(&shared)
            || (shared != own
                && in_report.contains(&(
                    shared.0.clone(),
                    shared.1.clone(),
                    shared.2.clone(),
                    standalone_only,
                )))
        {
            continue;
        }
        if deliberate(&writer, &signature)?.is_some() {
            decided += 1;
            continue;
        }
        let members = group["members"].as_array().ok_or("a group has members")?;
        let smallest = members
            .iter()
            .filter(|member| !member["smallest"].is_null())
            .min_by_key(|member| member["smallest"].to_string().len());
        let (direction, name) = if reader == "json" {
            ("writer", &writer)
        } else {
            ("reader", &reader)
        };
        let source = root.join(field(&members[0], "input"));
        let text = smallest.map(|member| match &member["smallest"] {
            Value::String(text) => text.clone(),
            document => format!("{document}\n"),
        });
        let digest = format!(
            "{:x}",
            Sha256::digest(format!(
                "{signature}{}{}",
                runner.standalone,
                if standalone_only { " only" } else { "" }
            ))
        );
        let base = format!("{}-{direction}-sweep-{digest:.8}", name.replace('_', "-"));
        // A closed case may have had the same shape. Its files stay.
        let id = (1..)
            .map(|count| match count {
                1 => base.clone(),
                count => format!("{base}-{count}"),
            })
            .find(|id| !taken.contains(id))
            .expect("there is always another number");
        let mut input = directory.join(&id).with_extension(
            source
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("txt"),
        );
        let written = text.is_some_and(|text| fs::write(&input, text).is_ok());
        // Without the media beside its fixture, a part may not differ.
        if !written || runner.difference(&reader, &writer, &input).is_none() {
            let _ = fs::remove_file(&input);
            input = source;
            if runner.difference(&reader, &writer, &input).is_none() {
                skipped += 1;
                continue;
            }
        }
        // Where a token of highlighted code ends is the highlighter's own
        // choice. The rest of the output must still match.
        if signature.contains("Code") {
            runner.extra = Some("--syntax-highlighting=none");
            let differs = runner.difference(&reader, &writer, &input).is_some();
            runner.extra = None;
            if !differs {
                if input.starts_with(&directory) {
                    let _ = fs::remove_file(&input);
                }
                decided += 1;
                continue;
            }
        }
        let document = if reader == "json" {
            input.clone()
        } else {
            let path = directory.join(format!("{id}.expected.json"));
            let args = command_args("reader", &reader, "json");
            let output = run_reference(
                &runner.config.pandoc,
                runner.home,
                &[],
                &args,
                Some(&input),
                &[],
            )?;
            let text = if output.status.success() {
                output.stdout
            } else {
                b"{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":[]}\n".to_vec()
            };
            fs::write(&path, text).map_err(|error| error.to_string())?;
            path
        };
        let relative = |path: &Path| {
            path.strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string()
        };
        let reference = run_reference(
            &runner.config.pandoc,
            runner.home,
            &[],
            &runner.arguments(&reader, &writer, runner.standalone).0,
            Some(&input),
            &[],
        )?;
        let mut options = Vec::new();
        if runner.standalone {
            options.push("--standalone".to_owned());
        }
        let mut row = json!({
            "id": id,
            "reader": reader,
            "writer": writer,
            "input": relative(&input),
            "json_document": relative(&document),
            "compare_as": matrix_fixtures::comparison_for(&writer),
            "feature_ids": ["known-gap", id],
            "known_gap": format!(
                "found by xtask sweep in {} fixture(s); cause not named yet",
                members.len()
            ),
            "expected_exit": reference.status.code().unwrap_or(1),
            "expected_errors": [],
            "expected_warnings": [],
        });
        if let Some(setup) = matrix_fixtures::package_setup(&writer) {
            // The stylesheet path of a case is relative to its input.
            options.push(if setup.option == "--css" {
                format!("--css={}", relative_css(&input, root, setup.path))
            } else {
                format!("{}={}", setup.option, setup.path)
            });
            row["normalization_exceptions"] = json!(setup.exceptions);
        }
        if !options.is_empty() {
            row["writer_options"] = json!(options);
        }
        files
            .entry(format!("{name}.{direction}.json"))
            .or_default()
            .push(row);
    }
    runner.check_started()?;
    let mut total = 0;
    for (file, rows) in &files {
        println!("{file}: {} pinned", rows.len());
        total += rows.len();
        append_cases(&root.join(super::CASES_DIR).join(file), rows)?;
    }
    println!("PINNED {total}; {skipped} no longer differ; {decided} differ by design");
    Ok(())
}

/// PATH from the directory of INPUT, both below ROOT.
fn relative_css(input: &Path, root: &Path, path: &str) -> String {
    let depth = input
        .parent()
        .and_then(|parent| parent.strip_prefix(root).ok())
        .map_or(0, |parent| parent.components().count());
    format!("{}{path}", "../".repeat(depth))
}

/// Whether the release line has the document as it is here. Without a release
/// line to ask, it counts as such.
fn on_release_line(root: &Path, input: &str) -> bool {
    const LINE: &str = "origin/task/bootstrap-rust-workspace";
    let git = |arguments: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(arguments)
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    let has = |object: &str| git(&["cat-file", "-e", object]);
    !has(LINE) || has(&format!("{LINE}:{input}")) && git(&["diff", "--quiet", LINE, "--", input])
}

/// Names every document that a change made different, without shrinking it.
/// UPDATE removes those that match now from the baseline; it never adds any.
/// A document in SAME_CAUSE differs for a recorded reason, so it is only
/// counted. Lost text is always shown, with the cases that explain it.
fn report_regressions(
    root: &Path,
    cases: &[Case],
    work: &[Job],
    differing: &[(usize, (&Job, String))],
    lost: &[Vec<String>],
    unanswered: &[(String, PathBuf)],
    update: bool,
) -> Result<(), String> {
    let name = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    let recorded = cases
        .iter()
        .filter(|case| case.known_gap.is_some())
        .map(|case| {
            let input = fs::canonicalize(&case.input).unwrap_or_else(|_| case.input.clone());
            (route(case), name(&input))
        })
        .collect::<BTreeSet<_>>();
    let mut routes = work
        .iter()
        .map(|job| (format!("{}>{}", job.reader, job.writer), BTreeSet::new()))
        .collect::<Baseline>();
    let mut details = BTreeMap::new();
    for (_, (job, detail)) in differing {
        let route = format!("{}>{}", job.reader, job.writer);
        let input = name(&job.input);
        details.insert((route.clone(), input.clone()), detail);
        routes.entry(route).or_default().insert(input);
    }
    let same_cause = read_same_cause(root, cases)?;
    let explained = |writer: &str, input: &str| same_cause.get(writer)?.get(input);
    let mut losses = 0;
    for ((_, (job, _)), words) in differing.iter().zip(lost) {
        if !words.is_empty() {
            losses += 1;
            let shown = words.iter().take(8).collect::<Vec<_>>();
            let input = name(&job.input);
            let note = explained(&job.writer, &input)
                .map(|ids| format!(" (recorded: {})", ids.join(", ")))
                .unwrap_or_default();
            println!(
                "TEXT LOST {}>{} {input} {shown:?}{note}",
                job.reader, job.writer
            );
        }
    }
    let mut baseline = read_baseline(root)?;
    // What Pandoc did not answer this time has not been shown to match.
    for (route, input) in unanswered {
        let input = name(input);
        if baseline
            .get(route)
            .is_some_and(|before| before.contains(&input))
        {
            routes.entry(route.clone()).or_default().insert(input);
        }
    }
    let mut matching = 0;
    let mut regressions = Vec::new();
    let mut known = 0;
    let mut released = BTreeMap::new();
    for (route, now) in &routes {
        let (new, fixed) = compare_with_baseline(baseline.get(route), now);
        matching += fixed;
        for input in new {
            if recorded.contains(&(route.clone(), input.clone())) {
                continue;
            }
            let writer = route.split_once('>').map_or("", |(_, writer)| writer);
            if explained(writer, &input).is_some() {
                known += 1;
                continue;
            }
            let is_released = *released
                .entry(input.clone())
                .or_insert_with(|| on_release_line(root, &input));
            regressions.push((!is_released, route.clone(), input));
        }
        if update && let Some(before) = baseline.get_mut(route) {
            before.retain(|input| now.contains(input));
        }
    }
    // Those on the release line come first, so that no limit hides them.
    regressions.sort();
    for (is_new, route, input) in regressions.iter().take(100) {
        let detail = details[&(route.clone(), input.clone())];
        // Every document goes through every writer, so a new one can show a
        // difference that is older than the change.
        let note = if *is_new {
            "\n  NEW DOCUMENT: not on the release line in this form, so your change may not be the cause. Fix this writer or record a case with known_gap."
        } else {
            ""
        };
        println!("REGRESSION {route} {input}\n  {detail}{note}");
    }
    if known > 0 {
        println!("{known} more differ for a reason that {SAME_CAUSE} records");
    }
    let new_documents = regressions.iter().filter(|(is_new, ..)| *is_new).count();
    let regressions = regressions.len();
    if update {
        baseline.retain(|_, inputs| !inputs.is_empty());
        let text = serde_json::to_string_pretty(&baseline).map_err(|error| error.to_string())?;
        fs::write(root.join(BASELINE), text + "\n")
            .map_err(|error| format!("cannot write {BASELINE}: {error}"))?;
    }
    println!(
        "CHECK {} conversions: {regressions} matched Pandoc before and differ now, {matching} differed before and match now, {losses} lose text",
        work.len()
    );
    println!(
        "{} of the {regressions} are on documents of the release line, {new_documents} on new ones",
        regressions - new_documents
    );
    if regressions == 0 {
        Ok(())
    } else {
        Err(format!("{regressions} documents got worse"))
    }
}

fn route(case: &Case) -> String {
    format!(
        "{}>{}",
        base_format(&case.reader),
        base_format(&case.writer)
    )
}

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let mut pin_report = None;
    let mut check = false;
    let mut update = false;
    let mut filter = PairFilter::default();
    let mut report_path = None;
    let mut jobs = std::thread::available_parallelism().map_or(1, |count| count.get().div_ceil(2));
    let mut standalone = false;
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        let name = argument.to_str().unwrap_or_default();
        if name == "--standalone" {
            standalone = true;
        } else if name == "--check" {
            check = true;
        } else if name == "--update-baseline" {
            (check, update) = (true, true);
        } else if matches!(
            name,
            "--readers" | "--writers" | "--jobs" | "--report" | "--pin"
        ) {
            let value = args
                .next()
                .and_then(|value| value.to_str())
                .ok_or_else(|| format!("{name} requires a value"))?;
            match name {
                "--jobs" => {
                    jobs = value
                        .parse()
                        .ok()
                        .filter(|jobs| *jobs > 0)
                        .ok_or("--jobs must be a positive integer")?;
                }
                "--pin" => pin_report = Some(PathBuf::from(value)),
                "--report" => report_path = Some(PathBuf::from(value)),
                _ => filter.set(name, value)?,
            }
        } else {
            rest.push(argument.clone());
        }
    }
    let (config, positionals) = parse_config(&rest)?;
    if !positionals.is_empty() {
        return Err(
            "usage: xtask sweep [--writers A,B] [--readers A,B] [--standalone] [--jobs N] [--report PATH]\n       xtask sweep --check [--writers A,B] [--readers A,B]\n       xtask sweep --pin REPORT"
                .into(),
        );
    }
    if check && standalone {
        return Err("the baseline of --check holds fragments, not --standalone output".into());
    }
    filter.check(&reference_pairs()?)?;
    let root = fs::canonicalize(Path::new(ROOT).join("../.."))
        .map_err(|error| format!("cannot locate the workspace root: {error}"))?;
    let scratch =
        Scratch::new().map_err(|error| format!("cannot create scratch directory: {error}"))?;
    let home = scratch.0.join("home");
    verify_config(&config, &home)?;
    let cases = parse_cases()?;
    let same_cause = read_same_cause(&root, &cases)?;
    let mut runner = Runner::new(&config, &home, &scratch, standalone);
    if let Some(report) = pin_report {
        return pin(&root, &mut runner, &cases, &report);
    }

    // `--writers` alone sweeps documents over those writers, `--readers` alone
    // sweeps those readers' inputs, and neither sweeps everything.
    let documents = documents(&root)?;
    let mut work = Vec::new();
    for writer in native_names(&config.folioforge, &home, &[], "--list-output-formats")? {
        if writer == "pdf" || !filter.selects_writer(&writer) {
            continue;
        }
        work.extend(documents.iter().map(|input| Job {
            reader: "json".into(),
            writer: writer.clone(),
            input: input.clone(),
        }));
    }
    work.extend(
        reader_inputs(&root, &cases)
            .into_iter()
            .filter(|(reader, _)| filter.selects_reader(reader))
            .map(|(reader, input)| Job {
                reader,
                writer: "json".into(),
                input,
            }),
    );
    if work.is_empty() {
        return Err("the filters select no fixture".into());
    }
    eprintln!("Comparing {} conversions...", work.len());
    let found = in_parallel(&work, jobs, |job| {
        runner.difference(&job.reader, &job.writer, &job.input)
    });
    let differing = work
        .iter()
        .zip(found)
        .filter_map(|(job, detail)| Some((job, detail?)))
        .enumerate()
        .collect::<Vec<_>>();
    runner.check_started()?;
    let unanswered = runner.unanswered.lock().expect("no panic holds it").clone();
    if !unanswered.is_empty() {
        println!(
            "Pandoc gave no answer within {SECONDS} s for {} conversions",
            unanswered.len()
        );
    }
    let both_failed = runner.both_failed.load(Ordering::Relaxed);
    if both_failed > 0 {
        println!("Both programs failed on {both_failed} conversions, which compare nothing");
    }
    if check {
        let lost = in_parallel(&differing, jobs, |(_, (job, _))| {
            runner.lost_words(&job.reader, &job.writer, &job.input)
        });
        return report_regressions(&root, &cases, &work, &differing, &lost, &unanswered, update);
    }
    eprintln!("Shrinking {} differing documents...", differing.len());
    let shrunk = in_parallel(&differing, jobs, |(number, (job, detail))| {
        let bytes = fs::read(&job.input).unwrap_or_default();
        let directory = media_directory(&scratch, &job.input, *number);
        let standalone_only = runner.standalone_only(&job.reader, &job.writer, &job.input);
        let still = |text: &[u8]| runner.still(job, &directory, text, detail, standalone_only);
        let (signature, smallest) = if !still(&bytes) {
            // The difference depends on where the fixture is.
            (None, None)
        } else if job.reader == "json" {
            let document = serde_json::from_slice(&bytes).unwrap_or_default();
            let document = shrink_document(document, |value| still(value.to_string().as_bytes()));
            (Some(shape(&document)), Some(document))
        } else if let Ok(text) = std::str::from_utf8(&bytes) {
            let text = shrink_text(text, |text| still(text.as_bytes()));
            (Some(text.clone()), Some(json!(text)))
        } else {
            (None, None)
        };
        let _ = fs::remove_dir_all(&directory);
        (signature, smallest, standalone_only)
    });

    let name = |path: &Path| {
        path.strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    let swept = work
        .iter()
        .filter(|job| job.reader == "json")
        .map(|job| job.writer.as_str())
        .collect::<BTreeSet<_>>();
    let differs = |writer: &str, input: &str| {
        let is_it = |job: &Job| job.writer == writer && name(&job.input) == input;
        // An entry holds for both modes, and one of them can match alone.
        differing
            .iter()
            .any(|(_, (job, _))| job.reader == "json" && is_it(job))
            || unanswered
                .iter()
                .any(|(route, path)| *route == format!("json>{writer}") && name(path) == input)
            || runner
                .difference_as(!standalone, "json", writer, &root.join(input))
                .is_some()
    };
    let names = documents.iter().map(|path| name(path)).collect();
    let stale = stale_same_cause(&same_cause, &swept, &names, differs);
    runner.check_started()?;

    let known = [false, true].map(|standalone_only| {
        cases
            .iter()
            .filter(|case| can_hold(case, standalone, standalone_only))
            .flat_map(|case| {
                let writer = base_format(&case.writer).to_owned();
                [&case.input, &case.json_document].map(|path| {
                    (
                        (
                            writer.clone(),
                            fs::canonicalize(path).unwrap_or_else(|_| path.clone()),
                        ),
                        case.id.clone(),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>()
    });
    let held =
        [false, true].map(|standalone_only| pinned_shapes(&cases, standalone, standalone_only));
    let mut groups = BTreeMap::<(String, String, String, bool), Vec<Value>>::new();
    for ((_, (job, detail)), (signature, smallest, standalone_only)) in differing.iter().zip(shrunk)
    {
        let input = name(&job.input);
        let signature = signature.unwrap_or_else(|| input.clone());
        let case =
            known[usize::from(standalone_only)].get(&(job.writer.clone(), job.input.clone()));
        let confirmed = same_cause
            .get(&job.writer)
            .filter(|_| job.reader == "json")
            .and_then(|inputs| inputs.get(&input));
        groups
            .entry((
                job.reader.clone(),
                job.writer.clone(),
                signature,
                standalone_only,
            ))
            .or_default()
            .push(json!({
                "input": input,
                "detail": detail,
                "smallest": smallest,
                "pinned": case.is_some(),
                "case": case,
                "same_cause": confirmed,
            }));
    }
    let mut rows = Vec::new();
    let mut counts = BTreeMap::<(String, String), [usize; 4]>::new();
    for ((reader, writer, signature, standalone_only), mut members) in groups {
        let holds = |reader: &str, writer: &str| {
            held[usize::from(standalone_only)].get(&(
                reader.to_owned(),
                writer.to_owned(),
                signature.clone(),
            ))
        };
        let holder =
            holds(&reader, &writer).or_else(|| holds(main_name(&reader), main_name(&writer)));
        let states = members
            .iter()
            .map(|member| (member["pinned"] == true, !member["same_cause"].is_null()))
            .collect::<Vec<_>>();
        let (pinned, by_shape) = judge_group(&states, holder.is_some());
        let shape_case = holder.map(|id| json!(id)).or_else(|| {
            let named = members.iter().find(|member| member["pinned"] == true)?;
            Some(named["case"].clone())
        });
        for (member, by_shape) in members.iter_mut().zip(&by_shape) {
            member["held_only_by_shape"] = json!(by_shape);
        }
        let count = counts.entry((reader.clone(), writer.clone())).or_default();
        count[0] += members.len();
        count[1] += 1;
        count[2] += usize::from(!pinned);
        count[3] += by_shape.iter().filter(|by_shape| **by_shape).count();
        rows.push(json!({
            "reader": reader, "writer": writer, "shape": signature,
            "standalone_only": standalone_only, "pinned": pinned,
            "shape_case": shape_case, "members": members,
        }));
    }
    let open = rows.iter().filter(|row| row["pinned"] == false).count();
    let held_by_shape = counts.values().map(|count| count[3]).sum::<usize>();
    for ((reader, writer), [documents, shapes, new, by_shape]) in &counts {
        println!(
            "{reader}→{writer}: {documents} differ, {shapes} shapes, {new} not pinned, {by_shape} held only by the shape of another case"
        );
        let example = rows.iter().find(|row| {
            row["reader"] == reader.as_str()
                && row["writer"] == writer.as_str()
                && row["pinned"] == false
        });
        if let Some(example) = example {
            let member = &example["members"][0];
            println!(
                "  {}\n  {}",
                member["input"].as_str().unwrap_or_default(),
                member["detail"].as_str().unwrap_or_default()
            );
        }
        let of_route =
            |row: &&Value| row["reader"] == reader.as_str() && row["writer"] == writer.as_str();
        for row in rows.iter().filter(of_route) {
            for member in row["members"].as_array().into_iter().flatten() {
                if member["held_only_by_shape"] == true {
                    println!(
                        "  SHAPE ONLY {} (shape of {})",
                        member["input"].as_str().unwrap_or_default(),
                        row["shape_case"].as_str().unwrap_or_default()
                    );
                }
            }
        }
    }
    println!(
        "SWEEP {} conversions: {} differ, {} shapes, {open} not pinned, {held_by_shape} documents held only by the shape of another case",
        work.len(),
        differing.len(),
        rows.len()
    );
    if let Some(path) = report_path {
        write_report(
            &path,
            &json!({"schema_version": 1, "standalone": standalone, "conversions": work.len(), "groups": rows}),
        )?;
    }
    if !stale.is_empty() {
        return Err(format!(
            "remove these entries from {SAME_CAUSE}:\n  {}",
            stale.join("\n  ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        collect_words, compare_with_baseline, missing_words, shape, shrink_document, shrink_text,
    };
    use serde_json::{Value, json};
    use std::collections::BTreeSet;

    fn document(blocks: Value) -> Value {
        json!({"pandoc-api-version": [1, 23, 1, 2], "meta": {"title": {"t": "MetaString", "c": "x"}}, "blocks": blocks})
    }

    #[test]
    fn a_fragment_case_does_not_hold_what_only_the_complete_document_shows() {
        let mut case = super::parse_cases().unwrap().remove(0);
        case.known_gap = Some("gap".into());
        case.writer_options = Vec::new();
        assert!(super::can_hold(&case, false, false));
        assert!(super::can_hold(&case, true, false));
        assert!(!super::can_hold(&case, true, true));
        case.writer_options = vec!["--standalone".into()];
        assert!(!super::can_hold(&case, false, false));
        assert!(super::can_hold(&case, true, false));
        assert!(super::can_hold(&case, true, true));
        case.known_gap = None;
        assert!(!super::can_hold(&case, true, true));
    }

    #[test]
    fn a_program_that_cannot_be_started_is_an_error() {
        let scratch = super::Scratch::new().unwrap();
        let input = scratch.0.join("input.json");
        std::fs::write(&input, "{}").unwrap();
        let run = |name: &str| {
            let missing = scratch.0.join(name);
            super::run_candidate(&missing, &scratch.0, &[], &[], &input, &[])
        };
        let error = run("no-such-program").unwrap_err();
        assert!(error.starts_with(super::super::CANNOT_START), "{error}");
    }

    /// The shell stands in for Pandoc: it starts and refuses the options. Linux
    /// and macOS both have it at this path, which is not so for "true".
    #[cfg(unix)]
    #[test]
    fn a_program_that_cannot_be_started_is_no_difference() {
        let scratch = super::Scratch::new().unwrap();
        let input = scratch.0.join("input.json");
        std::fs::write(&input, "{}").unwrap();
        let config = super::Config {
            pandoc: "/bin/sh".into(),
            archive: "/bin/sh".into(),
            folioforge: scratch.0.join("no-such-program"),
            pdf_engine: None,
            pdf_tools_dir: None,
        };
        let runner = super::Runner::new(&config, &scratch.0, &scratch, false);
        assert!(runner.check_started().is_ok());
        assert_eq!(runner.difference("json", "rst", &input), None);
        let error = runner.check_started().unwrap_err();
        assert!(error.contains("The results are void"), "{error}");
    }

    fn same_cause(id: &str) -> super::SameCause {
        serde_json::from_value(json!({"rst": {"a.json": [id]}})).unwrap()
    }

    #[test]
    fn a_document_that_only_a_shape_holds_is_not_pinned_silently() {
        let (named, confirmed, neither) = ((true, false), (false, true), (false, false));
        assert_eq!(
            super::judge_group(&[named, confirmed, neither], false),
            (true, vec![false, false, true])
        );
        assert_eq!(super::judge_group(&[neither], true), (true, vec![true]));
        assert_eq!(super::judge_group(&[neither], false), (false, vec![false]));
        assert_eq!(super::judge_group(&[confirmed], false), (true, vec![false]));
        // A confirmation is for one document, not for its shape.
        assert_eq!(
            super::judge_group(&[confirmed, neither], false),
            (false, vec![false, false])
        );
    }

    #[test]
    fn a_same_cause_entry_names_a_case_with_a_gap() {
        let mut case = super::parse_cases().unwrap().remove(0);
        case.id = "gap".into();
        case.known_gap = Some("cause".into());
        let mut cases = vec![case];
        assert!(super::check_same_cause(&same_cause("gap"), &cases).is_ok());
        let error = super::check_same_cause(&same_cause("other"), &cases).unwrap_err();
        assert!(error.contains("other does not exist"), "{error}");
        cases[0].known_gap = None;
        let error = super::check_same_cause(&same_cause("gap"), &cases).unwrap_err();
        assert!(error.contains("gap has no known_gap"), "{error}");
        let rows = serde_json::from_value(json!({"rst": {"a.json": []}})).unwrap();
        assert!(super::check_same_cause(&rows, &cases).is_err());
    }

    #[test]
    fn a_same_cause_entry_that_holds_nothing_is_stale() {
        let rows = same_cause("gap");
        let documents = ["a.json".to_owned()].into();
        let no_documents = BTreeSet::new();
        let stale = |writer, documents, differs: bool| {
            super::stale_same_cause(&rows, &[writer].into(), documents, |_, _| differs)
        };
        assert!(stale("rst", &documents, true).is_empty());
        assert_eq!(
            stale("rst", &documents, false),
            ["rst a.json does not differ any more"]
        );
        assert_eq!(
            stale("rst", &no_documents, true),
            ["rst a.json is no document of the sweep"]
        );
        assert!(stale("org", &documents, false).is_empty());
    }

    #[test]
    fn the_same_cause_file_names_documents_and_open_gaps() {
        let root = std::fs::canonicalize(std::path::Path::new(super::ROOT).join("../..")).unwrap();
        let rows = super::read_same_cause(&root, &super::parse_cases().unwrap()).unwrap();
        for input in rows.values().flat_map(|inputs| inputs.keys()) {
            assert!(root.join(input).is_file(), "{input}");
        }
    }

    #[test]
    fn a_document_shrinks_to_the_node_that_matters() {
        let text = |text: &str| json!({"t": "Str", "c": text});
        let source = document(json!([
            {"t": "Para", "c": [text("before")]},
            {"t": "Div", "c": [["id", ["a"], []], [
                {"t": "BulletList", "c": [
                    [{"t": "Plain", "c": [text("one")]}],
                    [{"t": "Plain", "c": [{"t": "Emph", "c": [{"t": "Code", "c": [["", ["b"], []], "code"]}]}, text("two")]}],
                ]},
            ]]},
            {"t": "HorizontalRule"},
        ]));
        let shrunk = shrink_document(source, |value| value.to_string().contains("\"Code\""));
        assert_eq!(shrunk["meta"], json!({}));
        assert_eq!(shape(&shrunk), "BulletList(Plain(Code))");
    }

    #[test]
    fn cases_are_appended_to_what_a_file_holds() {
        let scratch = super::Scratch::new().unwrap();
        let path = scratch.0.join("cases.json");
        for id in ["a", "b"] {
            super::append_cases(&path, &[json!({"id": id})]).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let rows: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(rows, json!([{"id": "a"}, {"id": "b"}]));
    }

    #[test]
    fn only_text_that_the_reference_keeps_can_be_lost() {
        let mut words = std::collections::BTreeSet::new();
        let blocks = json!([{"t": "Para", "c": [
            {"t": "Str", "c": "tide-table"}, {"t": "Code", "c": [["", [], []], "quay"]}, {"t": "Str", "c": "gone"},
        ]}]);
        collect_words(&blocks, &mut words);
        assert_eq!(words.len(), 4);
        assert_eq!(
            missing_words(&words, "*tide* table quay", "table `quay`"),
            ["tide"]
        );
        assert!(missing_words(&words, "tide", "tide table").is_empty());
        let mut words = std::collections::BTreeSet::new();
        collect_words(&json!({"t": "Str", "c": "te\u{1}xt"}), &mut words);
        assert!(missing_words(&words, "te\u{1}xt", "text").is_empty());
    }

    #[test]
    fn only_documents_that_matched_before_are_regressions() {
        let set = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let (new, fixed) = compare_with_baseline(Some(&set(&["a", "b"])), &set(&["b", "c"]));
        assert_eq!((new, fixed), (vec!["c".to_owned()], 1));
        assert_eq!(compare_with_baseline(None, &set(&["a"])).0, ["a"]);
    }

    #[test]
    fn a_table_keeps_its_cells() {
        let cell = json!([["", [], []], {"t": "AlignDefault"}, 1, 1, [{"t": "Plain", "c": [{"t": "Str", "c": "a"}]}]]);
        let row = json!([["", [], []], [cell, cell]]);
        let table = json!({"t": "Table", "c": [["", [], []], [null, []],
            [[{"t": "AlignDefault"}, {"t": "ColWidthDefault"}], [{"t": "AlignDefault"}, {"t": "ColWidthDefault"}]],
            [["", [], []], []], [[["", [], []], 0, [], [row, row]]], [["", [], []], []]]});
        let shrunk = shrink_document(document(json!([table])), |value| {
            value.to_string().contains("\"Table\"")
        });
        let rows = &shrunk["blocks"][0]["c"][4][0][3];
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0][1].as_array().unwrap().len(), 2);
    }

    #[test]
    fn text_shrinks_to_the_lines_that_matter() {
        assert_eq!(
            shrink_text("a\nb\nneedle\nc\n", |text| text.contains("needle")),
            "needle\n"
        );
    }
}
