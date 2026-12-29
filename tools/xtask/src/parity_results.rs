//! Turns matrix shard reports and conformance reports into ledger statuses.
//!
//! A report counts only when it was produced by the same Folioforge binary and
//! the same Pandoc binary as the ledger run. See "Ledger statuses" in
//! `compat/3.14/CONFORMANCE.md` for what each status means.

use super::extension_cases::Evidence;
use super::{Case, base_format, declared_route, matrix_fixtures};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const EXIT_STATUS_CAUSE: &str = "exit-status difference on malformed input";

/// A ledger row's status. The order ranks repeated results for one case: any
/// difference wins, and a measurement wins over a run that could not measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Status {
    Untested,
    ConditionalUnmeasured,
    ObservedEmpty,
    ObservedBothFailed,
    ObservedLossy,
    Matched,
    ReferenceLoss,
    CandidateGap,
}

impl Status {
    /// Whether the outputs matched, so no adapter work is left. A loss that
    /// Folioforge shares with the reference and an output that both leave empty
    /// are matches; two failed programs compared nothing.
    pub(super) fn is_complete(self) -> bool {
        Self::is_complete_name(self.as_str())
    }

    pub(super) fn is_complete_name(name: &str) -> bool {
        [
            Self::Matched,
            Self::ReferenceLoss,
            Self::ObservedLossy,
            Self::ObservedEmpty,
        ]
        .iter()
        .any(|status| status.as_str() == name)
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Untested => "untested",
            Self::ConditionalUnmeasured => "conditional_unmeasured",
            Self::ObservedEmpty => "observed_empty",
            Self::ObservedBothFailed => "observed_both_failed",
            Self::ObservedLossy => "observed_lossy",
            Self::Matched => "matched",
            Self::ReferenceLoss => "reference_loss",
            Self::CandidateGap => "candidate_gap",
        }
    }
}

/// What the accepted reports say about one ledger row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Finding {
    pub(super) status: Status,
    pub(super) detail: Option<String>,
    /// Names a difference shared by many rows, so they can be closed together.
    pub(super) cause: Option<&'static str>,
}

impl Finding {
    fn new(status: Status, detail: Option<String>) -> Self {
        Self {
            status,
            detail,
            cause: None,
        }
    }

    pub(super) fn untested(detail: &str) -> Self {
        Self::new(Status::Untested, Some(detail.to_owned()))
    }
}

/// Combines the findings for every case behind one row. The row passes only
/// when every one of its cases does: a difference makes it a gap, and a single
/// unmeasured case keeps it unfinished.
pub(super) fn combine(findings: &[Finding]) -> Finding {
    if findings.is_empty() {
        return Finding::untested("no conformance case or matrix fixture covers this row");
    }
    let with = |status: Status| {
        findings
            .iter()
            .filter(move |finding| finding.status == status)
            .collect::<Vec<_>>()
    };
    for (status, what) in [
        (Status::CandidateGap, "differ from the reference"),
        (Status::Untested, "have no accepted result"),
        (
            Status::ConditionalUnmeasured,
            "need an engine that was not available",
        ),
        (
            Status::ObservedBothFailed,
            "compared no output because both programs failed",
        ),
        (
            Status::ObservedLossy,
            "probe a loss without pinned reference-loss evidence",
        ),
    ] {
        let rows = with(status);
        let Some(first) = rows.first() else {
            continue;
        };
        let example = first
            .detail
            .as_deref()
            .map(|detail| format!("; first: {detail}"))
            .unwrap_or_default();
        return Finding {
            status,
            detail: Some(format!(
                "{} of {} results {what}{example}",
                rows.len(),
                findings.len()
            )),
            cause: first
                .cause
                .filter(|cause| rows.iter().all(|row| row.cause == Some(*cause))),
        };
    }
    if !with(Status::ReferenceLoss).is_empty() {
        return Finding::new(Status::ReferenceLoss, None);
    }
    if !with(Status::Matched).is_empty() {
        return Finding::new(Status::Matched, None);
    }
    Finding::new(
        Status::ObservedEmpty,
        Some("every fixture produced empty output from both programs".to_owned()),
    )
}

/// A result for a fixture that is not a registered conformance case, such as a
/// pair the matrix runner generates by crossing a fixture with every writer.
struct RouteResult {
    reader: String,
    writer: String,
    finding: Finding,
    /// The case that pins the failure of both programs on this input.
    pinned_failure: Option<String>,
}

/// The case that runs the input of a crossed fixture in the same way and
/// expects the exit status and the message with which both programs failed.
fn pinned_failure(row: &Value, reader: &str, writer: &str, cases: &[Case]) -> Option<String> {
    if row["source"] != matrix_fixtures::SOURCE || row["status"] != "observed_both_failed" {
        return None;
    }
    let input = Path::new(row["input"].as_str()?);
    let exit = row["reference_exit"].as_i64().filter(|exit| *exit != 0)?;
    cases
        .iter()
        .find(|case| {
            case.reader == reader
                && case.writer_spec() == writer
                && case.input.ends_with(input)
                && case.passage.is_none()
                && case.reader_options.is_empty()
                && case.writer_options.is_empty()
                && case.pandoc_data_dirs.is_empty()
                && case.known_gap.is_none()
                && i64::from(case.expected_exit) == exit
                && case
                    .candidate_exit
                    .is_none_or(|own| own == case.expected_exit)
                && !case.expected_errors.is_empty()
        })
        .map(|case| case.id.clone())
}

#[derive(Default)]
pub(super) struct Results {
    cases: BTreeMap<String, Finding>,
    extension_evidence: BTreeMap<String, Evidence>,
    routes: Vec<RouteResult>,
    /// Cases on which both programs succeed, so that output was compared.
    comparing: BTreeSet<String>,
    accepted: Vec<Value>,
    rejected: Vec<Value>,
    off_route: usize,
}

fn probes_loss(case: &Case) -> bool {
    !case.reference_loss_text.is_empty()
        || case
            .features
            .iter()
            .any(|feature| crate::names_loss(feature))
}

fn text<'a>(row: &'a Value, field: &str, path: &Path) -> Result<&'a str, String> {
    row[field]
        .as_str()
        .ok_or_else(|| format!("{}: a result row lacks {field:?}", path.display()))
}

/// Reads one runner result status. `Ok(None)` means nothing was measured.
fn row_finding(row: &Value, path: &Path) -> Result<Option<Finding>, String> {
    let detail = row["detail"].as_str().map(str::to_owned);
    let status = match text(row, "status", path)? {
        "passed" | "match" => Status::Matched,
        // For a crossed fixture, `failed` means Pandoc itself could not be run.
        "failed" if row["source"] == matrix_fixtures::SOURCE => Status::Untested,
        "failed" | "diff" => Status::CandidateGap,
        "observed_empty" => Status::ObservedEmpty,
        "observed_both_failed" => Status::ObservedBothFailed,
        "observed_lossy" => Status::ObservedLossy,
        "conditional_unavailable" | "other_engine_only" => Status::ConditionalUnmeasured,
        "missing_fixture" | "missing_adapter" | "not_run" => return Ok(None),
        other => {
            return Err(format!(
                "{}: unknown result status {other:?}",
                path.display()
            ));
        }
    };
    Ok(Some(Finding::new(status, detail)))
}

/// Applies what the case declares to a result the runner accepted: a waived
/// exit status is still a difference, and a loss needs its pinned evidence.
fn case_finding(case: &Case, row: &Value, path: &Path) -> Result<Option<Finding>, String> {
    let Some(mut finding) = row_finding(row, path)? else {
        return Ok(None);
    };
    if !matches!(
        finding.status,
        Status::Matched | Status::ObservedLossy | Status::ObservedEmpty
    ) {
        return Ok(Some(finding));
    }
    if let Some(exit) = case
        .candidate_exit
        .filter(|exit| *exit != case.expected_exit)
    {
        finding.status = Status::CandidateGap;
        finding.detail = Some(format!(
            "{}: Pandoc exits {}, Folioforge exits {exit}",
            case.id, case.expected_exit
        ));
        finding.cause = Some(EXIT_STATUS_CAUSE);
    } else if probes_loss(case) {
        let proven = !case.reference_loss_text.is_empty()
            && row["reference_loss_verified"].as_bool() == Some(true);
        finding.status = if proven {
            Status::ReferenceLoss
        } else {
            Status::ObservedLossy
        };
        finding.detail = Some(if proven {
            format!(
                "{}: Pandoc also drops {:?}",
                case.id, case.reference_loss_text
            )
        } else {
            format!("{}: no verified reference_loss_text", case.id)
        });
    }
    Ok(Some(finding))
}

fn report_files(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut files = BTreeSet::new();
    for path in paths {
        if !path.is_dir() {
            files.insert(path.clone());
            continue;
        }
        let before = files.len();
        let entries = fs::read_dir(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        for entry in entries {
            let file = entry
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?
                .path();
            if file
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                files.insert(file);
            }
        }
        if files.len() == before {
            return Err(format!("no JSON result reports in {}", path.display()));
        }
    }
    Ok(files.into_iter().collect())
}

fn sha_mismatch(report: &Value, candidate_sha: &str, reference_sha: &str) -> Option<String> {
    let mismatches = [("candidate", candidate_sha), ("reference", reference_sha)]
        .into_iter()
        .filter_map(
            |(side, expected)| match report[side]["binary_sha256"].as_str() {
                Some(actual) if actual == expected => None,
                Some(actual) => Some(format!(
                    "{side} SHA-256 is {actual}, this ledger run uses {expected}"
                )),
                None => Some(format!("{side} SHA-256 is missing")),
            },
        )
        .collect::<Vec<_>>();
    (!mismatches.is_empty()).then(|| mismatches.join("; "))
}

impl Results {
    /// Loads report files, or every `*.json` file in a directory. A report from
    /// another binary is recorded as rejected; a malformed one is an error.
    pub(super) fn load(
        paths: &[PathBuf],
        cases: &[Case],
        candidate_sha: &str,
        reference_sha: &str,
    ) -> Result<Self, String> {
        let mut results = Self::default();
        for path in report_files(paths)? {
            let bytes = fs::read(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            let report: Value = serde_json::from_slice(&bytes)
                .map_err(|error| format!("invalid result report {}: {error}", path.display()))?;
            results.add(&path, &report, cases, candidate_sha, reference_sha)?;
        }
        Ok(results)
    }

    fn add(
        &mut self,
        path: &Path,
        report: &Value,
        cases: &[Case],
        candidate_sha: &str,
        reference_sha: &str,
    ) -> Result<(), String> {
        if report["schema_version"] != 1 {
            return Err(format!(
                "unsupported result report schema in {}",
                path.display()
            ));
        }
        let rows = report["cases"]
            .as_array()
            .ok_or_else(|| format!("{} lacks case rows", path.display()))?;
        if let Some(reason) = sha_mismatch(report, candidate_sha, reference_sha) {
            self.rejected.push(json!({
                "path": path.to_string_lossy(),
                "reason": reason,
                "case_count": rows.len(),
            }));
            return Ok(());
        }
        let mut pairs_with_rows = BTreeSet::new();
        for row in rows {
            let id = text(row, "case_id", path)?;
            let reader = text(row, "reader", path)?;
            let writer = text(row, "writer", path)?;
            pairs_with_rows.insert((reader, writer));
            let Some(case) = cases.iter().find(|case| case.id == id) else {
                let pinned = pinned_failure(row, reader, writer, cases);
                self.add_route(reader, writer, row_finding(row, path)?, pinned);
                continue;
            };
            if base_format(&case.reader) != reader || base_format(&case.writer) != writer {
                return Err(format!(
                    "{}: case {id} ran as {reader}→{writer}, but it is registered as {}→{}",
                    path.display(),
                    case.reader,
                    case.writer
                ));
            }
            // `compat reader json` can project any JSON→X writer case onto
            // bare JSON, including X = json+EXT. Neither outcome describes it.
            let route = row["route"].as_str().unwrap_or("matrix");
            if !declared_route(case, route) {
                self.off_route += 1;
                continue;
            }
            let Some(finding) = case_finding(case, row, path)? else {
                continue;
            };
            if let Some(evidence) = Evidence::ALL
                .into_iter()
                .find(|evidence| row["extension_evidence"] == evidence.as_str())
            {
                self.extension_evidence
                    .entry(id.to_owned())
                    .and_modify(|known| *known = (*known).max(evidence))
                    .or_insert(evidence);
            }
            if case.expected_exit == 0 {
                self.comparing.insert(id.to_owned());
            }
            match self.cases.get(id) {
                Some(known) if known.status >= finding.status => {}
                _ => {
                    self.cases.insert(id.to_owned(), finding);
                }
            }
        }
        for pair in report["pairs"].as_array().into_iter().flatten() {
            let reader = text(pair, "reader", path)?;
            let writer = text(pair, "writer", path)?;
            if !pairs_with_rows.contains(&(reader, writer)) {
                self.add_route(reader, writer, row_finding(pair, path)?, None);
            }
        }
        self.accepted.push(json!({
            "path": path.to_string_lossy(),
            "case_count": rows.len(),
        }));
        Ok(())
    }

    fn add_route(
        &mut self,
        reader: &str,
        writer: &str,
        finding: Option<Finding>,
        pinned_failure: Option<String>,
    ) {
        if let Some(finding) = finding {
            self.routes.push(RouteResult {
                reader: reader.to_owned(),
                writer: writer.to_owned(),
                finding,
                pinned_failure,
            });
        }
    }

    pub(super) fn case(&self, id: &str) -> Finding {
        self.cases
            .get(id)
            .cloned()
            .unwrap_or_else(|| Finding::untested("no accepted result for this case"))
    }

    fn case_findings<'a>(&'a self, ids: &'a [&str]) -> impl Iterator<Item = Finding> + 'a {
        ids.iter().map(|id| self.case(id))
    }

    pub(super) fn cases<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Finding {
        combine(&ids.into_iter().map(|id| self.case(id)).collect::<Vec<_>>())
    }

    /// An override counts once Pandoc ran in both states and Folioforge agreed.
    /// Whether the probe made the states differ is in the report's
    /// `extension_evidence`: many extensions change nothing in some formats, so
    /// a row that asked for a difference could never finish.
    pub(super) fn extension_case(&self, case: &Case) -> Finding {
        let finding = self.case(&case.id);
        if case.extension_baseline.is_some()
            && matches!(finding.status, Status::Matched | Status::ObservedEmpty)
        {
            match self.extension_evidence.get(&case.id) {
                Some(Evidence::EffectVerified | Evidence::NoEffectObserved) => {}
                _ => return Finding::untested("no accepted extension contrast"),
            }
        }
        finding
    }

    /// A direction's own cases, plus generated results whose other side is JSON.
    /// A generated pair of two real formats cannot say which side is at fault,
    /// so it counts only on its route row.
    pub(super) fn direction(&self, direction: &str, name: &str, ids: &[&str]) -> Finding {
        let generated = self.routes.iter().filter(|route| {
            let (own, other) = if direction == "reader" {
                (&route.reader, &route.writer)
            } else {
                (&route.writer, &route.reader)
            };
            own == name && other == "json"
        });
        combine(
            &self
                .case_findings(ids)
                .chain(generated.map(|route| route.finding.clone()))
                .collect::<Vec<_>>(),
        )
    }

    /// A route's own cases and its crossed fixture. If both programs fail on
    /// the fixture, that settles nothing, unless a passing case pins this very
    /// failure and another case compared the output of the route.
    pub(super) fn route(&self, reader: &str, writer: &str, ids: &[&str]) -> Finding {
        let matched = |id: &str| self.case(id).status == Status::Matched;
        let is_compared = ids
            .iter()
            .any(|id| self.comparing.contains(*id) && matched(id));
        let generated = self
            .routes
            .iter()
            .filter(|route| route.reader == reader && route.writer == writer)
            .filter(|route| {
                let is_pinned = route
                    .pinned_failure
                    .as_deref()
                    .is_some_and(|id| ids.contains(&id) && matched(id));
                !(is_compared && is_pinned)
            });
        combine(
            &self
                .case_findings(ids)
                .chain(generated.map(|route| route.finding.clone()))
                .collect::<Vec<_>>(),
        )
    }

    pub(super) fn has_accepted(&self) -> bool {
        !self.accepted.is_empty()
    }

    /// The report's record of which result files were used.
    pub(super) fn sources(&self) -> Value {
        let extension_evidence_counts: BTreeMap<_, _> = Evidence::ALL
            .into_iter()
            .map(|evidence| {
                (
                    evidence.as_str(),
                    self.extension_evidence
                        .values()
                        .filter(|known| **known == evidence)
                        .count(),
                )
            })
            .collect();
        json!({
            "accepted_count": self.accepted.len(),
            "rejected_count": self.rejected.len(),
            "cases_with_results": self.cases.len(),
            "generated_route_results": self.routes.len(),
            "off_route_results_ignored": self.off_route,
            "extension_evidence_counts": extension_evidence_counts,
            "accepted": self.accepted,
            "rejected": self.rejected,
        })
    }

    pub(super) fn print_sources(&self) {
        for report in &self.rejected {
            eprintln!(
                "REJECTED {}: {} ({} case results ignored)",
                report["path"].as_str().unwrap_or_default(),
                report["reason"].as_str().unwrap_or_default(),
                report["case_count"]
            );
        }
        eprintln!(
            "Result reports: {} accepted, {} rejected; {} registered cases have results; {} off-route results ignored",
            self.accepted.len(),
            self.rejected.len(),
            self.cases.len(),
            self.off_route
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{EXIT_STATUS_CAUSE, Results, Status};
    use crate::{Case, parse_cases};
    use serde_json::{Value, json};
    use std::path::Path;

    const CANDIDATE: &str = "aaaa";
    const REFERENCE: &str = "bbbb";

    // Registered cases: a plain one, an expected failure and two losses with
    // pinned evidence, one of which `parse_unproven_cases` removes.
    const PLAIN_CASE: &str = "pandoc-types-1.23.1.2-all-constructors";
    const EXIT_CASE: &str = "csv-reader-unclosed-quote";
    const UNPROVEN_LOSS_CASE: &str = "ms-writer-unsupported-raw-html";
    const PROVEN_LOSS_CASE: &str = "html5-writer-raw-tex-loss";

    fn parse_unproven_cases() -> Vec<Case> {
        let mut cases = parse_cases().unwrap();
        cases
            .iter_mut()
            .find(|case| case.id == UNPROVEN_LOSS_CASE)
            .unwrap()
            .reference_loss_text
            .clear();
        cases
    }

    fn row(cases: &[Case], id: &str, status: &str) -> Value {
        let case = cases.iter().find(|case| case.id == id).unwrap();
        json!({
            "case_id": id,
            "reader": crate::base_format(&case.reader),
            "writer": crate::base_format(&case.writer),
            "status": status,
            "detail": (status == "failed").then_some("/blocks/0 differs"),
        })
    }

    fn report(rows: Vec<Value>) -> Value {
        json!({
            "schema_version": 1,
            "candidate": {"binary_sha256": CANDIDATE},
            "reference": {"binary_sha256": REFERENCE},
            "cases": rows,
        })
    }

    fn load(cases: &[Case], reports: &[Value]) -> Results {
        let mut results = Results::default();
        for report in reports {
            results
                .add(Path::new("r.json"), report, cases, CANDIDATE, REFERENCE)
                .unwrap();
        }
        results
    }

    #[test]
    fn a_passing_case_is_matched() {
        let cases = parse_cases().unwrap();
        let results = load(&cases, &[report(vec![row(&cases, PLAIN_CASE, "passed")])]);
        assert_eq!(results.case(PLAIN_CASE).status, Status::Matched);
        assert_eq!(
            results.direction("reader", "json", &[PLAIN_CASE]).status,
            Status::Matched
        );
        assert_eq!(
            results.route("json", "json", &[PLAIN_CASE]).status,
            Status::Matched
        );
    }

    #[test]
    fn a_diff_is_a_candidate_gap_even_when_another_report_passes() {
        let cases = parse_cases().unwrap();
        let failed = report(vec![row(&cases, PLAIN_CASE, "failed")]);
        let passed = report(vec![row(&cases, PLAIN_CASE, "passed")]);
        for reports in [[failed.clone(), passed.clone()], [passed, failed]] {
            let finding = load(&cases, &reports).case(PLAIN_CASE);
            assert_eq!(finding.status, Status::CandidateGap);
            assert_eq!(finding.detail.as_deref(), Some("/blocks/0 differs"));
        }
    }

    #[test]
    fn a_row_is_not_matched_while_any_case_is_untested_or_diffing() {
        let cases = parse_cases().unwrap();
        let ids = [PLAIN_CASE, UNPROVEN_LOSS_CASE];
        let results = load(&cases, &[report(vec![row(&cases, PLAIN_CASE, "passed")])]);
        assert_eq!(results.cases(ids).status, Status::Untested);
        let results = load(
            &cases,
            &[report(vec![
                row(&cases, PLAIN_CASE, "passed"),
                row(&cases, ids[1], "failed"),
            ])],
        );
        assert_eq!(results.cases(ids).status, Status::CandidateGap);
    }

    #[test]
    fn a_missing_fixture_stays_untested() {
        let cases = parse_cases().unwrap();
        let mut matrix = report(Vec::new());
        matrix["pairs"] = json!([
            {"reader": "rst", "writer": "man", "status": "missing_fixture", "detail": "none"}
        ]);
        let results = load(&cases, &[matrix]);
        assert_eq!(results.route("rst", "man", &[]).status, Status::Untested);
        assert_eq!(
            results.direction("reader", "rst", &[]).status,
            Status::Untested
        );
    }

    #[test]
    fn a_report_from_either_other_binary_is_rejected_and_counted() {
        let cases = parse_cases().unwrap();
        for (side, sha) in [
            ("candidate", json!("cccc")),
            ("reference", json!("cccc")),
            ("reference", Value::Null),
        ] {
            let mut other = report(vec![row(&cases, PLAIN_CASE, "passed")]);
            other[side]["binary_sha256"] = sha;
            let results = load(&cases, &[other]);
            assert_eq!(results.case(PLAIN_CASE).status, Status::Untested);
            let sources = results.sources();
            assert_eq!(sources["accepted_count"], 0);
            assert_eq!(sources["rejected_count"], 1);
            assert!(
                sources["rejected"][0]["reason"]
                    .as_str()
                    .unwrap()
                    .starts_with(side)
            );
        }
    }

    #[test]
    fn a_waived_exit_status_is_a_gap_with_a_shared_cause() {
        let mut cases = parse_cases().unwrap();
        let case = cases.iter_mut().find(|case| case.id == EXIT_CASE).unwrap();
        case.candidate_exit = Some(2);
        let results = load(&cases, &[report(vec![row(&cases, EXIT_CASE, "passed")])]);
        let finding = results.direction("reader", "csv", &[EXIT_CASE]);
        assert_eq!(finding.status, Status::CandidateGap);
        assert_eq!(finding.cause, Some(EXIT_STATUS_CAUSE));
        assert!(
            finding
                .detail
                .unwrap()
                .contains("Pandoc exits 64, Folioforge exits 2")
        );
    }

    #[test]
    fn a_loss_needs_verified_pinned_evidence() {
        let cases = parse_unproven_cases();
        let claimed = |id: &str| {
            let mut claimed = row(&cases, id, "observed_lossy");
            claimed["reference_loss_verified"] = json!(true);
            load(&cases, &[report(vec![claimed])]).case(id).status
        };
        assert_eq!(claimed(PROVEN_LOSS_CASE), Status::ReferenceLoss);
        // A flag in the report cannot replace evidence pinned in the case.
        assert_eq!(claimed(UNPROVEN_LOSS_CASE), Status::ObservedLossy);
        let unverified = report(vec![row(&cases, PROVEN_LOSS_CASE, "passed")]);
        assert_eq!(
            load(&cases, &[unverified]).case(PROVEN_LOSS_CASE).status,
            Status::ObservedLossy
        );
    }

    #[test]
    fn a_reader_only_result_does_not_settle_a_pair_case() {
        let cases = parse_cases().unwrap();
        let pair = cases
            .iter()
            .find(|case| case.reader != "json" && case.writer != "json")
            .unwrap();
        for status in ["passed", "failed"] {
            let mut off_route = row(&cases, &pair.id, status);
            off_route["route"] = json!("reader");
            let results = load(&cases, &[report(vec![off_route])]);
            assert_eq!(results.case(&pair.id).status, Status::Untested);
            assert_eq!(results.sources()["off_route_results_ignored"], 1);
        }
    }

    #[test]
    fn projecting_a_signed_json_writer_to_bare_json_does_not_count() {
        let cases = parse_cases().unwrap();
        let id = "ext-writer-json-east_asian_line_breaks-override";
        let mut off_route = row(&cases, id, "passed");
        off_route["route"] = json!("reader");
        let results = load(&cases, &[report(vec![off_route])]);
        assert_eq!(results.case(id).status, Status::Untested);
        assert_eq!(results.sources()["off_route_results_ignored"], 1);
    }

    #[test]
    fn passing_override_needs_both_extension_states_to_run() {
        let cases = parse_cases().unwrap();
        let id = "ext-writer-json-east_asian_line_breaks-override";
        let case = cases.iter().find(|case| case.id == id).unwrap();
        for (evidence, expected) in [
            (Value::Null, Status::Untested),
            (json!("no_effect_observed"), Status::Matched),
            (json!("effect_verified"), Status::Matched),
        ] {
            let mut result = row(&cases, id, "passed");
            result["route"] = json!("writer");
            result["extension_evidence"] = evidence;
            let results = load(&cases, &[report(vec![result])]);
            assert_eq!(results.case(id).status, Status::Matched);
            assert_eq!(results.extension_case(case).status, expected);
        }
    }

    #[test]
    fn a_generated_pair_settles_its_route_but_not_either_direction() {
        let cases = parse_cases().unwrap();
        let generated = json!({
            "case_id": "generated-rst-to-man", "reader": "rst", "writer": "man",
            "status": "passed", "detail": null,
        });
        let results = load(&cases, &[report(vec![generated])]);
        assert_eq!(results.route("rst", "man", &[]).status, Status::Matched);
        assert_eq!(
            results.direction("reader", "rst", &[]).status,
            Status::Untested
        );
        assert_eq!(
            results.direction("writer", "man", &[]).status,
            Status::Untested
        );
    }

    #[test]
    fn a_failure_of_both_programs_counts_only_when_pinned_beside_a_comparison() {
        const FAILING: &str = "pdf-writer-gfm-emoji-pdflatex-cannot-set";
        const COMPARED: &str = "pdf-writer-gfm-math-html-and-references";
        let cases = parse_cases().unwrap();
        let fixture = |input: &str, exit: i64| {
            json!({
                "case_id": "matrix-fixture-gfm-pdf", "source": "matrix_fixture",
                "reader": "gfm", "writer": "pdf", "input": input,
                "status": "observed_both_failed", "detail": "both exited",
                "reference_exit": exit, "folioforge_exit": exit,
            })
        };
        let pinned = fixture("tests/compat/matrix/gfm.md", 43);
        let ids = [FAILING, COMPARED];
        let status = |cases: &[Case], fixture: &Value, failing: &str, compared: &str| {
            let rows = vec![
                row(cases, FAILING, failing),
                row(cases, COMPARED, compared),
                fixture.clone(),
            ];
            load(cases, &[report(rows)])
                .route("gfm", "pdf", &ids)
                .status
        };
        assert_eq!(status(&cases, &pinned, "passed", "passed"), Status::Matched);
        // Another failure, or one on another input, is not the pinned one.
        for other in [
            fixture("tests/compat/matrix/gfm.md", 47),
            fixture("tests/compat/matrix/commonmark_x.md", 43),
        ] {
            assert_eq!(
                status(&cases, &other, "passed", "passed"),
                Status::ObservedBothFailed
            );
        }
        // Neither the pin nor the comparison may be missing or fail.
        assert_eq!(
            status(&cases, &pinned, "failed", "passed"),
            Status::CandidateGap
        );
        assert_eq!(
            status(&cases, &pinned, "passed", "failed"),
            Status::CandidateGap
        );
        let results = load(
            &cases,
            &[report(vec![row(&cases, FAILING, "passed"), pinned.clone()])],
        );
        assert_eq!(
            results.route("gfm", "pdf", &[FAILING]).status,
            Status::ObservedBothFailed
        );
        // The case has to say with which message the programs fail.
        let mut vague = parse_cases().unwrap();
        let case = vague.iter_mut().find(|case| case.id == FAILING).unwrap();
        case.expected_errors.clear();
        assert_eq!(
            status(&vague, &pinned, "passed", "passed"),
            Status::ObservedBothFailed
        );
    }

    #[test]
    fn crossed_fixture_rows_reach_routes_and_json_facing_directions() {
        let cases = parse_cases().unwrap();
        let fixture = |writer: &str, status: &str| {
            json!({
                "case_id": format!("matrix-fixture-rst-{writer}"),
                "source": "matrix_fixture",
                "reader": "rst", "writer": writer, "status": status, "detail": "line 1",
            })
        };
        let results = load(
            &cases,
            &[report(vec![
                fixture("json", "diff"),
                fixture("man", "observed_both_failed"),
                fixture("org", "failed"),
                fixture("plain", "passed"),
            ])],
        );
        let route = |writer: &str| results.route("rst", writer, &[]).status;
        assert_eq!(route("json"), Status::CandidateGap);
        assert_eq!(route("man"), Status::ObservedBothFailed);
        assert_eq!(route("org"), Status::Untested);
        assert_eq!(route("plain"), Status::Matched);
        assert_eq!(
            results.direction("reader", "rst", &[]).status,
            Status::CandidateGap
        );
    }
}
