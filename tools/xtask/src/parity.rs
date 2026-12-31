use super::extension_cases::{FEATURE as EXTENSION_FEATURE, OPTION as EXTENSION_OPTION};
use super::parity_results::{EXIT_STATUS_CAUSE, Finding, Results, Status};
use super::{Case, Config, native_names, sha256};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const REQUIRED_CASE_IDS: &[&str] = &["pandoc-types-1.23.1.2-all-constructors"];

/// The witan tasks that own the ledger's rows. Family tasks own the parity
/// gaps for their names; the others own cross-cutting options, the package and
/// slide writers, and PDF. Every one must be open while it owns an outstanding row.
const TASK_MARKDOWN_FAMILY: &str = "tk-close-the-ledger-s-parity-gaps-for-markdown-comm-ccf41c";
const TASK_LIGHTWEIGHT_FAMILY: &str = "tk-close-the-ledger-s-parity-gaps-for-restructuredt-5575ac";
const TASK_WIKI_FAMILY: &str = "tk-close-the-ledger-s-parity-gaps-for-wiki-and-foru-35342a";
const TASK_TEX_FAMILY: &str = "tk-close-the-ledger-s-parity-gaps-for-tex-roff-and--f6abae";
const TASK_XML_FAMILY: &str = "tk-close-the-ledger-s-parity-gaps-for-docbook-jats--081e88";
const TASK_BIB_FAMILY: &str = "tk-close-the-ledger-s-parity-gaps-for-bibliography--6c4dfb";
const TASK_CITATIONS: &str = "tk-match-pandoc-s-citation-processing-citeproc-on-r-c90ca5";
const TASK_CROSS_FORMAT_OPTIONS: &str =
    "tk-close-remaining-cross-format-option-gaps-for-tem-36526b";

const TASK_PACKAGE_WRITERS: &str = "tk-close-the-open-gaps-of-the-docx-pptx-opendocumen-5e8793";
const TASK_PDF: &str = "tk-close-the-pdf-route-gaps-that-a-run-with-pdflate-4167b6";
const TASK_PDF_ENGINES: &str = "tk-accept-images-and-formulas-on-the-pdf-engines-ot-385567";
const TASK_LEFT_OUT_DEFINITIONS: &str =
    "tk-highlight-the-12-programming-languages-whose-pan-fd4be1";

const TASK_OVERLAPPING_CITATIONS: &str =
    "tk-match-the-given-names-pandoc-leaves-out-when-gro-ab6cc9";

const TASK_INITIALS: &str = "tk-match-when-pandoc-adds-hidden-names-for-look-ali-dac144";
const TASK_SECTION_ELEMENTS: &str = "tk-write-the-section-elements-of-html-pages-as-pand-9cf2f4";
const TASK_FORMULA_WARNINGS: &str = "tk-convert-the-tex-formulas-that-only-pandoc-reads--817b2d";
const TASK_ORG_CODE_BELOW: &str = "tk-read-org-markup-nested-three-deep-whose-marks-al-ac9663";
const TASK_CHUNKED_ROLES: &str = "tk-warn-of-repeated-heading-roles-in-chunked-html-a-59b1f4";

/// The feature of the by-cite case that had a task of its own.
const OVERLAPPING_CITATIONS: &str = "citations-given-name-from-an-overlapping-group";

/// The feature of cases that need a syntax definition that Folioforge cannot
/// bundle, because of its license (LICENSES.md).
const LEFT_OUT_DEFINITION: &str = "left-out-syntax-definition";

/// Every task that may own a ledger row.
const OWNERS: &[&str] = &[
    TASK_MARKDOWN_FAMILY,
    TASK_LIGHTWEIGHT_FAMILY,
    TASK_WIKI_FAMILY,
    TASK_TEX_FAMILY,
    TASK_XML_FAMILY,
    TASK_BIB_FAMILY,
    TASK_CITATIONS,
    TASK_CROSS_FORMAT_OPTIONS,
    TASK_PACKAGE_WRITERS,
    TASK_PDF,
    TASK_PDF_ENGINES,
    TASK_LEFT_OUT_DEFINITIONS,
    TASK_OVERLAPPING_CITATIONS,
    TASK_INITIALS,
    TASK_SECTION_ELEMENTS,
    TASK_FORMULA_WARNINGS,
    TASK_ORG_CODE_BELOW,
    TASK_CHUNKED_ROLES,
];

pub(super) fn is_owner(task: &str) -> bool {
    OWNERS.contains(&task)
}

/// The witan task that owns this cross-cutting feature's parity rows, on top
/// of the format-family tasks every row already carries through its cases.
fn feature_task(feature: &str) -> Option<&'static str> {
    if feature.starts_with("syntax-highlighting") {
        return Some(TASK_CROSS_FORMAT_OPTIONS);
    }
    match feature {
        LEFT_OUT_DEFINITION => Some(TASK_LEFT_OUT_DEFINITIONS),
        OVERLAPPING_CITATIONS => Some(TASK_OVERLAPPING_CITATIONS),
        "embedded-media" => Some(TASK_CROSS_FORMAT_OPTIONS),
        "citations" | "citeproc" | "repeated-and-missing-citations" | "nocite-wildcard" => {
            Some(TASK_CITATIONS)
        }
        _ => None,
    }
}

/// The witan task that owns one manifest `conversion_options` row.
fn option_task(option: &str) -> Option<&'static str> {
    Some(match option {
        "--reference-doc/--track-changes" => TASK_PACKAGE_WRITERS,
        "--citeproc/--csl" | "--citation-abbreviations/--natbib/--biblatex" | "--bibliography" => {
            TASK_CITATIONS
        }
        "--ipynb-output" => TASK_BIB_FAMILY,
        "--pdf-engine" | "--pdf-engine-opt" => TASK_PDF_ENGINES,
        "--toc/--table-of-contents/--toc-depth"
        | "--math-method/--mathml/--webtex/--katex/--mathjax/--gladtex" => TASK_MARKDOWN_FAMILY,
        "--tab-stop/--preserve-tabs" => TASK_LIGHTWEIGHT_FAMILY,
        // What is left of them needs the definitions that cannot be bundled.
        "--syntax-highlighting/--no-highlight/--listings"
        | "--highlight-style/--syntax-definition" => TASK_LEFT_OUT_DEFINITIONS,
        "-f/--from"
        | "-t/--to"
        | "+EXTENSION/-EXTENSION"
        | "-s/--standalone"
        | "--template/--data-dir"
        | "-D/--print-default-template"
        | "--defaults"
        | "--metadata-file"
        | "-M/--metadata"
        | "-V/--variable/--lang/-B/-A"
        | "--resource-path/--extract-media/--embed-resources"
        | "--self-contained"
        | "--wrap/--columns"
        | "--slide-level/--incremental/--lof/--lot"
        | "--number-sections/--number-offset/--top-level-division/--section-divs"
        | "--base-header-level"
        | "--shift-heading-level-by" => TASK_CROSS_FORMAT_OPTIONS,
        _ => return None,
    })
}

/// The witan task that owns one reference name's parity rows: the name's
/// format-family task, or the task for its own writer. The direction decides for
/// the Office, epub and slide names, whose reader and writer rows have
/// different owners.
fn name_task(direction: &str, name: &str) -> Option<&'static str> {
    Some(match (direction, name) {
        (
            _,
            "markdown" | "markdown_github" | "markdown_mmd" | "markdown_phpextra"
            | "markdown_strict" | "commonmark" | "commonmark_x" | "gfm" | "html" | "html4"
            | "html5" | "markua",
        ) => TASK_MARKDOWN_FAMILY,
        (
            _,
            "rst" | "org" | "asciidoc" | "asciidoc_legacy" | "asciidoctor" | "textile" | "djot"
            | "muse" | "t2t" | "haddock" | "pod" | "creole",
        ) => TASK_LIGHTWEIGHT_FAMILY,
        (
            _,
            "mediawiki" | "dokuwiki" | "jira" | "tikiwiki" | "twiki" | "vimwiki" | "xwiki"
            | "zimwiki" | "bbcode" | "bbcode_fluxbb" | "bbcode_hubzilla" | "bbcode_phpbb"
            | "bbcode_steam" | "bbcode_xenforo",
        ) => TASK_WIKI_FAMILY,
        (
            _,
            "latex" | "typst" | "man" | "mdoc" | "rtf" | "context" | "texinfo" | "ms" | "plain"
            | "ansi" | "vimdoc",
        ) => TASK_TEX_FAMILY,
        (
            _,
            "docbook"
            | "docbook4"
            | "docbook5"
            | "jats"
            | "jats_archiving"
            | "jats_articleauthoring"
            | "jats_publishing"
            | "bits"
            | "fb2"
            | "opml"
            | "xml"
            | "native"
            | "json"
            | "tei"
            | "icml",
        ) => TASK_XML_FAMILY,
        (
            _,
            "bibtex" | "biblatex" | "csljson" | "endnotexml" | "ris" | "csv" | "tsv" | "ipynb"
            | "xlsx",
        ) => TASK_BIB_FAMILY,
        ("writer", "pdf") => TASK_PDF,
        ("reader", "docx" | "odt" | "fodt" | "pptx") => TASK_BIB_FAMILY,
        ("reader", "epub")
        | (
            "writer",
            "docx" | "odt" | "fodt" | "opendocument" | "epub" | "epub2" | "epub3" | "chunkedhtml"
            | "pptx" | "beamer" | "dzslides" | "revealjs" | "s5" | "slideous" | "slidy",
        ) => TASK_PACKAGE_WRITERS,
        _ => return None,
    })
}

/// Per-feature bookkeeping for the ledger's rows: the cases that exercise the
/// feature and the manifest's code-module owners.
#[derive(Default)]
struct FeatureRows {
    case_ids: BTreeSet<String>,
    owners: BTreeSet<String>,
}

/// The one task that owns a reader-to-writer row. JSON is the neutral side: a
/// row from or to it belongs to the other format. Between two real formats the
/// writer owns it, because a reader's own faults already show in its JSON row.
fn route_task(reader: &str, writer: &str) -> Result<&'static str, String> {
    let (direction, name) = if writer == "json" && reader != "json" {
        ("reader", reader)
    } else {
        ("writer", writer)
    };
    name_task(direction, name)
        .ok_or_else(|| format!("reference {direction} format {name:?} has no owning task"))
}

/// The task that the text of an open gap names as the one to close it.
fn named_task(known_gap: &str) -> Option<&'static str> {
    if known_gap.starts_with("deliberate: ") {
        return None;
    }
    OWNERS.iter().copied().find(|task| known_gap.contains(task))
}

/// The one task that owns a case's row: the task that its open gap names, a
/// cross-cutting feature's task, or the task for the case's route.
fn case_task(case: &Case, reader: &str, writer: &str) -> Result<&'static str, String> {
    if let Some(task) = case.known_gap.as_deref().and_then(named_task) {
        return Ok(task);
    }
    let cites = |option: &String| {
        ["--citeproc", "--csl=", "--citation-abbreviations="]
            .iter()
            .any(|name| option.starts_with(name))
    };
    // Such a case is about highlighting too, but only a definition closes it.
    if case.features.iter().any(|id| id == LEFT_OUT_DEFINITION) {
        return Ok(TASK_LEFT_OUT_DEFINITIONS);
    }
    // It is about citations too, which come first in its features.
    if case.features.iter().any(|id| id == OVERLAPPING_CITATIONS) {
        return Ok(TASK_OVERLAPPING_CITATIONS);
    }
    case.features
        .iter()
        .find_map(|feature| feature_task(feature))
        .or_else(|| {
            case.writer_options
                .iter()
                .any(cites)
                .then_some(TASK_CITATIONS)
        })
        .map_or_else(|| route_task(reader, writer), Ok)
}

/// The task that owns a case, for a caller without a ledger.
pub(super) fn owner_of(case: &Case) -> Result<&'static str, String> {
    let [reader, writer] = [&case.reader, &case.writer].map(|name| super::base_format(name));
    case_task(case, reader, writer)
}

/// The owner of the first unfinished case, so a row that summarizes many cases
/// goes to the task that can finish it.
fn unfinished_owner<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    case_owners: &BTreeMap<&str, &'static str>,
    results: &Results,
) -> Option<&'static str> {
    ids.into_iter()
        .find(|id| !results.case(id).status.is_complete())
        .and_then(|id| case_owners.get(id).copied())
}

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

fn option_status(declared: &str) -> Status {
    let normalized = declared.to_ascii_lowercase();
    if normalized.contains("unsupported") || normalized.contains("not implemented") {
        Status::CandidateGap
    } else if normalized.contains("conditional") || normalized.contains("route-specific") {
        Status::ConditionalUnmeasured
    } else {
        Status::Untested
    }
}

/// Whether the manifest's text says that an option is not finished.
pub(super) fn declares_limit(declared: &str) -> bool {
    let normalized = declared.to_ascii_lowercase();
    option_status(declared) == Status::CandidateGap
        || ["partial", "subset", "remain", "incomplete", "only for"]
            .iter()
            .any(|word| normalized.contains(word))
}

/// The option spellings a row needs evidence for. A short flag followed by a
/// long one is the same option written twice, so either spelling will do.
fn option_spellings(option: &str) -> Vec<Vec<&str>> {
    let mut spellings: Vec<Vec<&str>> = Vec::new();
    for flag in option.split('/') {
        match spellings.last_mut() {
            Some(last)
                if flag.starts_with("--") && last.len() == 1 && !last[0].starts_with("--") =>
            {
                last.push(flag);
            }
            _ => spellings.push(vec![flag]),
        }
    }
    spellings
}

fn case_uses_flag(case: &Case, flag: &str) -> bool {
    // The runner passes both formats to every case.
    if matches!(flag, "--from" | "--to") {
        return true;
    }
    if let Some(sign) = flag.strip_suffix("EXTENSION") {
        let writer = case.writer_spec.as_deref().unwrap_or(&case.writer);
        return case.reader.contains(sign) || writer.contains(sign);
    }
    case.reader_options
        .iter()
        .chain(&case.writer_options)
        .any(|argument| {
            argument
                .strip_prefix(flag)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        })
}

/// An option row's cases (those its `check` names plus those that pass one of
/// its flags) and what their results prove. Passing cases cannot overrule the
/// manifest: a declared limitation stays a gap, and a flag no case passes
/// keeps the row untested.
fn option_evidence<'a>(
    option: &str,
    declared: &str,
    check: &str,
    cases: &'a [Case],
    results: &Results,
) -> (BTreeSet<&'a str>, Finding) {
    let named: BTreeSet<&str> = check.split(';').map(str::trim).collect();
    let spellings = option_spellings(option);
    let ids: BTreeSet<&str> = cases
        .iter()
        .filter(|case| {
            named.contains(case.id.as_str())
                // Extension overrides are part of a format name, not a flag.
                || (option == EXTENSION_OPTION
                    && case.features.iter().any(|feature| feature == EXTENSION_FEATURE))
                || spellings
                    .iter()
                    .flatten()
                    .any(|flag| case_uses_flag(case, flag))
        })
        .map(|case| case.id.as_str())
        .collect();
    let declared_status = option_status(declared);
    let mut finding = if option == EXTENSION_OPTION {
        super::parity_results::combine(
            &cases
                .iter()
                .filter(|case| ids.contains(case.id.as_str()))
                .map(|case| results.extension_case(case))
                .collect::<Vec<_>>(),
        )
    } else {
        results.cases(ids.iter().copied())
    };
    if declared_status == Status::CandidateGap {
        if finding.status != Status::CandidateGap {
            finding.detail = Some("the manifest declares unsupported behavior".to_owned());
            finding.cause = None;
        }
        finding.status = Status::CandidateGap;
        return (ids, finding);
    }
    if !finding.status.is_complete() {
        if finding.status == Status::Untested {
            finding.status = declared_status;
        }
        return (ids, finding);
    }
    // The sweep expands every listed extension, so its row needs no flag.
    let unexercised = spellings
        .iter()
        .filter(|_| option != EXTENSION_OPTION || ids.is_empty())
        .filter(|flags| {
            !cases
                .iter()
                .any(|case| flags.iter().any(|flag| case_uses_flag(case, flag)))
        })
        .map(|flags| flags.join("/"))
        .collect::<Vec<_>>();
    if declares_limit(declared) {
        finding.status = Status::CandidateGap;
        finding.detail =
            Some("its cases pass, but the manifest declares a remaining limitation".to_owned());
    } else if declared_status == Status::ConditionalUnmeasured {
        finding.status = declared_status;
    } else if !unexercised.is_empty() {
        finding.status = Status::Untested;
        finding.detail = Some(format!("no case passes {}", unexercised.join(", ")));
    }
    (ids, finding)
}

/// A malformed-input exit status is the reader's to fix, so the writer that
/// would have received the document does not own the row.
fn owner_for_cause(finding: &Finding, reader: &str, owner: &'static str) -> &'static str {
    match name_task("reader", reader) {
        Some(task) if finding.cause == Some(EXIT_STATUS_CAUSE) => task,
        _ => owner,
    }
}

fn insert_finding(row: &mut Value, finding: Finding) {
    row["status"] = json!(finding.status.as_str());
    row["status_detail"] = json!(finding.detail);
    row["cause"] = json!(finding.cause);
}

pub(super) fn evidence_complete(entries: &[Value]) -> bool {
    entries.iter().all(|entry| {
        entry["status"]
            .as_str()
            .is_some_and(|status| status == "inapplicable" || Status::is_complete_name(status))
    })
}

fn unregistered() -> Finding {
    Finding {
        status: Status::CandidateGap,
        detail: Some("not registered in the live candidate registry".to_owned()),
        cause: None,
    }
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

pub(super) fn build(
    config: &Config,
    home: &Path,
    cases: &[Case],
    result_paths: &[PathBuf],
) -> Result<Value, String> {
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
    let binary_sha = sha256(&config.pandoc)?;
    let results = Results::load(result_paths, cases, &candidate_sha, &binary_sha)?;
    results.print_sources();
    if !results.has_accepted() {
        return Err(
            "no result report was made by this Folioforge and Pandoc; rerun compat matrix --report"
                .into(),
        );
    }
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
    let mut feature_cases: BTreeMap<String, FeatureRows> = BTreeMap::new();
    let mut case_owners: BTreeMap<&str, &'static str> = BTreeMap::new();
    for case in cases {
        let reader = base_format(&case.reader, &reader_name_set).expect("validated reader case");
        let writer = base_format(&case.writer, &writer_name_set).expect("validated writer case");
        reader_cases
            .entry(reader)
            .or_default()
            .push(case.id.as_str());
        writer_cases
            .entry(writer)
            .or_default()
            .push(case.id.as_str());
        pair_cases
            .entry((reader, writer))
            .or_default()
            .push(case.id.as_str());
        let task = case_task(case, reader, writer)?;
        case_owners.insert(
            case.id.as_str(),
            owner_for_cause(&results.case(&case.id), reader, task),
        );
        for feature in &case.features {
            let rows = feature_cases.entry(feature.clone()).or_default();
            rows.case_ids.insert(case.id.clone());
            rows.owners.insert(feature_owner(feature, case, &manifest)?);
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
            let task = name_task(direction, name).ok_or_else(|| {
                format!("reference {direction} format {name:?} has no owning task")
            })?;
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
            let case_ids = cases_by_name
                .get(name.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            // Every format has JSON cases, so an unfinished JSON row is named
            // after the format that keeps it unfinished.
            let task = (name == "json")
                .then(|| unfinished_owner(case_ids.iter().copied(), &case_owners, &results))
                .flatten()
                .unwrap_or(task);
            record.insert("task_slugs".into(), json!([task]));
            let finding = if registered {
                results.direction(direction, name, case_ids)
            } else {
                unregistered()
            };
            record.insert("case_ids".into(), json!(case_ids));
            if direction == "writer" {
                record.insert(
                    "output_shape".into(),
                    output_shape(&manifest, name).map_or(Value::Null, Value::String),
                );
            }
            let mut record = Value::Object(record);
            insert_finding(&mut record, finding);
            directions.push(record);
        }
    }

    let mut routes = Vec::with_capacity(reference_readers.len() * reference_writers.len());
    let mut status_counts = BTreeMap::<String, usize>::new();
    for reader in &reference_readers {
        for writer in &reference_writers {
            let case_ids = pair_cases
                .get(&(reader.as_str(), writer.as_str()))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let finding =
                if !candidate_readers.contains(reader) || !candidate_writers.contains(writer) {
                    unregistered()
                } else {
                    let mut finding = results.route(reader, writer, case_ids);
                    if writer == "pdf" && finding.status == Status::Untested {
                        finding.status = Status::ConditionalUnmeasured;
                        finding.detail = Some(
                            "PDF needs an explicitly selected engine; no engine result is attached"
                                .to_owned(),
                        );
                    }
                    finding
                };
            *status_counts
                .entry(finding.status.as_str().to_owned())
                .or_default() += 1;
            let task = owner_for_cause(&finding, reader, route_task(reader, writer)?);
            let mut route = json!({
                "candidate_sha256": candidate_sha,
                "reader": reader,
                "writer": writer,
                "task_slugs": [task],
                "case_ids": case_ids,
            });
            insert_finding(&mut route, finding);
            routes.push(route);
        }
    }

    let features: Vec<Value> = feature_cases
        .into_iter()
        .map(|(feature, rows)| {
            let finding = results.cases(rows.case_ids.iter().map(String::as_str));
            let ids = || rows.case_ids.iter().map(String::as_str);
            let task = feature_task(&feature)
                .or_else(|| unfinished_owner(ids(), &case_owners, &results))
                .or_else(|| ids().next().and_then(|id| case_owners.get(id).copied()));
            let mut row = json!({
                "id": feature,
                "candidate_sha256": candidate_sha,
                "owners": rows.owners,
                "task_slugs": task.into_iter().collect::<Vec<_>>(),
                "case_ids": rows.case_ids,
            });
            insert_finding(&mut row, finding);
            row
        })
        .collect();
    let options = manifest["conversion_options"]
        .as_array()
        .ok_or_else(|| "manifest conversion_options must be an array".to_owned())?
        .iter()
        .map(|option| {
            let declared = option["status"].as_str().unwrap_or("unclassified");
            let name = option["option"].as_str().unwrap_or_default();
            let task = option_task(name)
                .ok_or_else(|| format!("conversion option {name:?} has no owning task"))?;
            let (case_ids, finding) = option_evidence(
                name,
                declared,
                option["check"].as_str().unwrap_or_default(),
                cases,
                &results,
            );
            let mut row = json!({
                "candidate_sha256": candidate_sha,
                "option": option["option"],
                "default": option["default"],
                "owner": option["owner"],
                "task_slugs": [task],
                "declared_status": declared,
                "check": option["check"],
                "case_ids": case_ids,
            });
            insert_finding(&mut row, finding);
            Ok(row)
        })
        .collect::<Result<Vec<_>, String>>()?;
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
            let reader =
                base_format(&case.reader, &reader_name_set).expect("validated reader case");
            let writer =
                base_format(&case.writer, &writer_name_set).expect("validated writer case");
            let finding = results.case(&case.id);
            let mut row = json!({
                "candidate_sha256": candidate_sha,
                "case_id": case.id,
                "reader": reader,
                "reader_spec": case.reader,
                "writer": writer,
                "writer_spec": case.writer,
                "features": &case.features,
                "task_slugs": [case_owners[case.id.as_str()]],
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
                "reference_loss_text": case.reference_loss_text,
            });
            insert_finding(&mut row, finding);
            Ok(row)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let archive_sha = sha256(&config.archive)?;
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
    let mut ast_constructor_evidence = json!({
        "candidate_sha256": candidate_sha,
        "case_id": REQUIRED_CASE_IDS[0],
        "check": "every_pandoc_12312_constructor_round_trips",
        "task_slugs": [case_owners[REQUIRED_CASE_IDS[0]]],
    });
    insert_finding(
        &mut ast_constructor_evidence,
        results.case(REQUIRED_CASE_IDS[0]),
    );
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
        "partial_reason": if complete { Value::Null } else { json!("candidate gaps, untested rows, or conditional routes remain") },
        "results": results.sources(),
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

/// One line per status and row kind for each owning task, listing every row
/// that keeps the ledger incomplete.
fn outstanding_summary(report: &Value) -> String {
    let mut owners = BTreeMap::<&str, BTreeMap<(&str, &str, &str), Vec<String>>>::new();
    let label = |kind: &str, row: &Value| {
        let field = |name: &str| row[name].as_str().unwrap_or("?").to_owned();
        match kind {
            "directions" => format!("{} {}", field("direction"), field("name")),
            "features" => field("id"),
            "case_evidence" => field("case_id"),
            "conversion_options" => field("option"),
            _ => format!("{}→{}", field("reader"), field("writer")),
        }
    };
    for kind in [
        "directions",
        "conversion_options",
        "case_evidence",
        "features",
        "routes",
    ] {
        for row in report[kind].as_array().into_iter().flatten() {
            if evidence_complete(std::slice::from_ref(row)) {
                continue;
            }
            for owner in row["task_slugs"].as_array().into_iter().flatten() {
                owners
                    .entry(owner.as_str().unwrap_or("?"))
                    .or_default()
                    .entry((
                        kind,
                        row["status"].as_str().unwrap_or("?"),
                        row["cause"].as_str().unwrap_or_default(),
                    ))
                    .or_default()
                    .push(label(kind, row));
            }
        }
    }
    let mut summary = String::from("Outstanding rows per owning task:\n");
    for (owner, groups) in owners {
        let total: usize = groups.values().map(Vec::len).sum();
        summary.push_str(&format!("\n{owner}: {total} outstanding\n"));
        for ((kind, status, cause), rows) in groups {
            let cause = if cause.is_empty() {
                String::new()
            } else {
                format!(" [{cause}]")
            };
            summary.push_str(&format!(
                "  {kind} {status}{cause} ({}): {}\n",
                rows.len(),
                rows.join(", ")
            ));
        }
    }
    summary
}

pub(super) fn run(
    config: &Config,
    home: &Path,
    cases: &[Case],
    result_paths: &[PathBuf],
) -> Result<(), String> {
    let report = build(config, home, cases, result_paths)?;
    eprint!("{}", outstanding_summary(&report));
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    serde_json::to_writer_pretty(&mut stdout, &report)
        .map_err(|error| format!("cannot serialize parity ledger: {error}"))?;
    use std::io::Write;
    writeln!(stdout).map_err(|error| format!("cannot write parity ledger: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{
        Completeness, EXIT_STATUS_CAUSE, Finding, REQUIRED_CASE_IDS, Results, Status,
        TASK_BIB_FAMILY, TASK_CITATIONS, TASK_CROSS_FORMAT_OPTIONS, TASK_LEFT_OUT_DEFINITIONS,
        TASK_PACKAGE_WRITERS, TASK_PDF, TASK_WIKI_FAMILY, TASK_XML_FAMILY, direction_owner,
        feature_task, is_owner, name_task, option_evidence, option_spellings, option_status,
        option_task, outstanding_summary, owner_for_cause, owner_of, require_case_references,
        route_task,
    };
    use crate::parse_cases;
    use serde_json::Value;
    use std::collections::BTreeSet;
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
    fn cross_cutting_features_map_to_their_owning_tasks() {
        assert_eq!(
            feature_task("embedded-media"),
            Some(TASK_CROSS_FORMAT_OPTIONS)
        );
        assert_eq!(
            feature_task("syntax-highlighting-python"),
            Some(TASK_CROSS_FORMAT_OPTIONS)
        );
        assert_eq!(feature_task("citations"), Some(TASK_CITATIONS));
        assert_eq!(feature_task("citeproc"), Some(TASK_CITATIONS));
        assert_eq!(feature_task("unmapped-feature"), None);
    }

    #[test]
    fn an_open_gap_belongs_to_the_task_that_its_text_names() {
        let task = super::TASK_ORG_CODE_BELOW;
        assert_eq!(
            super::named_task(&format!("It differs. Task: {task}.")),
            Some(task)
        );
        assert_eq!(super::named_task("It differs."), None);
        let deliberate = format!("deliberate: broken XML, see {task}");
        assert_eq!(super::named_task(&deliberate), None);
        for case in parse_cases().expect("cases parse") {
            if let Some(task) = case.known_gap.as_deref().and_then(super::named_task) {
                assert_eq!(owner_of(&case), Ok(task), "{}", case.id);
            }
        }
    }

    #[test]
    fn only_the_overlapping_citations_case_belongs_to_its_task() {
        let owned: Vec<_> = parse_cases()
            .expect("cases parse")
            .into_iter()
            .filter(|case| owner_of(case) == Ok(super::TASK_OVERLAPPING_CITATIONS))
            .map(|case| case.id)
            .collect();
        assert_eq!(owned, [super::OVERLAPPING_CITATIONS]);
        assert!(is_owner(super::TASK_OVERLAPPING_CITATIONS));
    }

    #[test]
    fn cases_that_need_a_left_out_definition_belong_to_its_task() {
        let owned: Vec<_> = parse_cases()
            .expect("cases parse")
            .into_iter()
            .filter(|case| owner_of(case) == Ok(TASK_LEFT_OUT_DEFINITIONS))
            .map(|case| case.id)
            .collect();
        for id in [
            "options-html-syntax-definition-built-in-rules",
            "options-latex-syntax-definition-built-in-rules",
            "html-writer-highlighted-left-out-definitions",
            "docx-writer-highlighted-left-out-definitions",
        ] {
            assert!(owned.iter().any(|owned| owned == id), "{id}");
        }
        assert!(
            !owned
                .iter()
                .any(|id| id == "options-html-syntax-definition-borrowed-rules")
        );
        assert!(is_owner(TASK_LEFT_OUT_DEFINITIONS));
        for option in [
            "--syntax-highlighting/--no-highlight/--listings",
            "--highlight-style/--syntax-definition",
        ] {
            assert_eq!(option_task(option), Some(TASK_LEFT_OUT_DEFINITIONS));
        }
    }

    #[test]
    fn every_manifest_name_and_option_maps_to_an_owning_task() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let manifest: Value =
            serde_json::from_slice(&fs::read(root.join("compat/3.14/manifest.json")).unwrap())
                .unwrap();
        for (direction, field) in [("reader", "readers"), ("writer", "writers")] {
            for entry in manifest[field].as_array().expect("manifest entries") {
                let name = entry["name"].as_str().expect("manifest entry name");
                assert!(
                    name_task(direction, name).is_some(),
                    "{direction} {name:?} has no owning task"
                );
            }
        }
        for entry in manifest["conversion_options"].as_array().unwrap() {
            let option = entry["option"].as_str().unwrap();
            assert!(
                option_task(option).is_some(),
                "option {option:?} has no owning task"
            );
        }
    }

    #[test]
    fn office_reader_and_writer_rows_have_different_owners() {
        assert_eq!(name_task("reader", "docx"), Some(TASK_BIB_FAMILY));
        assert_eq!(name_task("writer", "docx"), Some(TASK_PACKAGE_WRITERS));
    }

    #[test]
    fn rejected_in_scope_flags_are_candidate_gaps_not_passes() {
        assert_eq!(
            option_status("unsupported flag rejected"),
            Status::CandidateGap
        );
        assert_eq!(
            option_status("implemented for template writers"),
            Status::Untested
        );
        assert_eq!(
            option_status("conditional on external engine"),
            Status::ConditionalUnmeasured
        );
    }

    #[test]
    fn short_and_long_spellings_are_one_option() {
        assert_eq!(
            option_spellings("-V/--variable/--lang/-B/-A"),
            [
                vec!["-V", "--variable"],
                vec!["--lang"],
                vec!["-B"],
                vec!["-A"]
            ]
        );
    }

    #[test]
    fn passing_cases_cannot_overrule_a_declared_option_limitation() {
        let cases = parse_cases().unwrap();
        let rows: Vec<Value> = cases
            .iter()
            .map(|case| {
                serde_json::json!({
                    "case_id": case.id,
                    "reader": crate::base_format(&case.reader),
                    "writer": crate::base_format(&case.writer),
                    "status": "passed",
                })
            })
            .collect();
        let path = std::env::temp_dir().join(format!("ledger-options-{}.json", std::process::id()));
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "candidate": {"binary_sha256": "a"},
                "reference": {"binary_sha256": "b"},
                "cases": rows,
            }))
            .unwrap(),
        )
        .unwrap();
        let results = Results::load(std::slice::from_ref(&path), &cases, "a", "b").unwrap();
        fs::remove_file(&path).unwrap();
        let status = |option: &str, declared: &str| {
            option_evidence(option, declared, "", &cases, &results)
                .1
                .status
        };
        assert_eq!(
            status("--base-header-level", "implemented"),
            Status::Matched
        );
        assert_eq!(
            status("--base-header-level", "partial: HTML"),
            Status::CandidateGap
        );
        assert_eq!(
            status("--base-header-level/--used-by-no-case", "implemented"),
            Status::Untested
        );
        assert_eq!(status("--used-by-no-case", "implemented"), Status::Untested);
    }

    #[test]
    fn exit_status_gaps_belong_to_the_reader_family() {
        let mut finding = Finding::untested("not run");
        assert_eq!(
            owner_for_cause(&finding, "csv", TASK_PACKAGE_WRITERS),
            TASK_PACKAGE_WRITERS
        );
        finding.cause = Some(EXIT_STATUS_CAUSE);
        assert_eq!(
            owner_for_cause(&finding, "csv", TASK_PACKAGE_WRITERS),
            TASK_BIB_FAMILY
        );
    }

    #[test]
    fn json_never_makes_the_xml_family_own_another_formats_route() {
        assert_eq!(route_task("json", "bbcode"), Ok(TASK_WIKI_FAMILY));
        assert_eq!(route_task("bibtex", "json"), Ok(TASK_BIB_FAMILY));
        assert_eq!(route_task("json", "json"), Ok(TASK_XML_FAMILY));
        assert_eq!(route_task("docbook", "pdf"), Ok(TASK_PDF));
        assert!(route_task("json", "unknown").is_err());
    }

    #[test]
    fn rows_that_match_the_reference_are_finished() {
        for status in [
            "matched",
            "reference_loss",
            "observed_lossy",
            "observed_empty",
        ] {
            assert!(super::evidence_complete(&[
                serde_json::json!({"status": status})
            ]));
        }
        for status in [
            "candidate_gap",
            "untested",
            "conditional_unmeasured",
            "observed_both_failed",
        ] {
            assert!(!super::evidence_complete(&[
                serde_json::json!({"status": status})
            ]));
        }
    }

    #[test]
    fn outstanding_rows_are_listed_under_every_owner() {
        let row = |name: &str, status: &str, owners: &[&str]| {
            serde_json::json!({
                "direction": "reader", "name": name, "status": status,
                "cause": null, "task_slugs": owners,
            })
        };
        let summary = outstanding_summary(&serde_json::json!({"directions": [
            row("rst", "untested", &["tk-a", "tk-b"]),
            row("org", "candidate_gap", &["tk-a"]),
            row("csv", "matched", &["tk-b"]),
        ]}));
        assert!(summary.contains("tk-a: 2 outstanding"), "{summary}");
        assert!(summary.contains("tk-b: 1 outstanding"), "{summary}");
        assert!(summary.contains("directions untested (1): reader rst"));
        assert!(!summary.contains("csv"));
    }

    /// Every task slug the pinned records name must be a current ledger owner,
    /// so repointing an owner here cannot leave a closed one behind there.
    #[test]
    fn recorded_gaps_name_only_ledger_owners() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let owners: BTreeSet<&str> = include_str!("parity.rs")
            .split('"')
            .filter(|text| text.starts_with("tk-") && !text.contains(' '))
            .collect();
        for entry in fs::read_dir(root.join("compat/3.14")).unwrap() {
            let path = entry.unwrap().path();
            if !path.is_file() {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            for slug in text
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .filter(|word| word.starts_with("tk-"))
            {
                assert!(
                    owners.contains(slug),
                    "{} names {slug}, which owns no ledger row",
                    path.display()
                );
            }
        }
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
