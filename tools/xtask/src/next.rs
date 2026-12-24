//! `xtask next` names one open parity gap for a task, with everything needed to
//! reproduce and check it. `xtask gate` runs the checks that a merge needs.
//!
//! Both print little on purpose: their readers are often language models, whose
//! context a full matrix or test log would fill.

use super::{Case, Config, ROOT, Scratch, base_format, command_args, matrix_fixtures, parity};
use super::{parse_cases, parse_config, resolve_writer_option, sha256, verify_config};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

/// Where the pinned reference may already be, relative to the home directory.
/// Every use still verifies the SHA-256.
pub(super) const CACHED_PANDOC: &[&str] = &[
    ".cache/pandoc314-odt/pandoc-3.14/bin/pandoc",
    ".cache/pandoc-3.14-unpacked/pandoc-3.14/bin/pandoc",
];
pub(super) const CACHED_ARCHIVE: &[&str] = &[".cache/pandoc-3.14-linux-amd64.tar.gz"];

/// Lines of a failed step's log that `gate` prints.
const LOG_TAIL: usize = 60;

pub(super) fn cached(candidates: &[&str]) -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME")?);
    candidates
        .iter()
        .map(|path| home.join(path))
        .find(|path| path.is_file())
}

fn root() -> Result<PathBuf, String> {
    fs::canonicalize(Path::new(ROOT).join("../.."))
        .map_err(|error| format!("cannot locate the workspace root: {error}"))
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Runs a command with all of its output in LOG and returns whether it passed.
fn logged(command: &mut Command, log: &Path) -> Result<bool, String> {
    let describe = |error| format!("cannot write {}: {error}", log.display());
    let file = fs::File::create(log).map_err(describe)?;
    let copy = file.try_clone().map_err(describe)?;
    command
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(copy)
        .status()
        .map(|status| status.success())
        .map_err(|error| format!("cannot run {command:?}: {error}"))
}

fn tail(log: &Path) -> String {
    let text = String::from_utf8_lossy(&fs::read(log).unwrap_or_default()).into_owned();
    let lines = text.lines().collect::<Vec<_>>();
    lines[lines.len().saturating_sub(LOG_TAIL)..].join("\n")
}

fn log_directory(root: &Path) -> Result<PathBuf, String> {
    let directory = root.join("target/xtask");
    fs::create_dir_all(&directory)
        .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;
    Ok(directory)
}

/// Runs the merge checks in order and stops at the first that fails.
pub(super) fn gate(args: &[OsString]) -> Result<(), String> {
    if !args.is_empty() {
        return Err("usage: xtask gate".into());
    }
    let root = root()?;
    let logs = log_directory(&root)?;
    let steps: [(&str, &[&str]); 3] = [
        ("fmt", &["fmt", "--all", "--", "--check"]),
        (
            "clippy",
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--offline",
                "--",
                "-D",
                "warnings",
            ],
        ),
        ("test", &["test", "--workspace", "--locked", "--offline"]),
    ];
    for (name, arguments) in steps {
        let log = logs.join(format!("gate-{name}.log"));
        if !logged(cargo().args(arguments).current_dir(&root), &log)? {
            println!("{}", tail(&log));
            return Err(format!(
                "gate failed at cargo {}; full log: {}",
                arguments.join(" "),
                log.display()
            ));
        }
        println!("ok {name}");
    }
    println!("GATE PASSED");
    Ok(())
}

fn hash_files(directory: &Path, digest: &mut Sha256) -> Result<(), String> {
    let describe = |error| format!("cannot read {}: {error}", directory.display());
    let mut entries = fs::read_dir(directory)
        .map_err(describe)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(describe)?;
    entries.sort();
    for path in entries {
        if path.is_dir() {
            hash_files(&path, digest)?;
        } else {
            let bytes = fs::read(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            digest.update(path.to_string_lossy().as_bytes());
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
        }
    }
    Ok(())
}

/// Names a matrix report after everything that decides its content, so a stale
/// one is never reused.
fn report_name(root: &Path, config: &Config) -> Result<String, String> {
    let mut digest = Sha256::new();
    digest.update(sha256(&config.folioforge)?);
    digest.update(sha256(
        &env::current_exe().map_err(|error| error.to_string())?,
    )?);
    for path in [&config.pdf_engine, &config.pdf_tools_dir] {
        digest.update(format!("{path:?}"));
    }
    for directory in [
        "compat/3.14",
        "tests/compat",
        "crates/folio-formats/tests/compat",
    ] {
        hash_files(&root.join(directory), &mut digest)?;
    }
    Ok(format!(
        "matrix-{:.16}.json",
        format!("{:x}", digest.finalize())
    ))
}

/// The matrix report for the current build and cases, made when missing.
fn matrix_results(root: &Path, config: &Config) -> Result<PathBuf, String> {
    let logs = log_directory(root)?;
    let report = logs.join(report_name(root, config)?);
    if report.is_file() {
        return Ok(report);
    }
    eprintln!("Running the full matrix once for this build...");
    let jobs = std::thread::available_parallelism().map_or(1, |count| count.get().div_ceil(2));
    let partial = report.with_extension("partial");
    let mut command = Command::new(env::current_exe().map_err(|error| error.to_string())?);
    command.args(["compat", "matrix", "--jobs", &jobs.to_string()]);
    for (flag, path) in [
        ("--pandoc", Some(&config.pandoc)),
        ("--archive", Some(&config.archive)),
        ("--folioforge", Some(&config.folioforge)),
        ("--pdf-engine", config.pdf_engine.as_ref()),
        ("--pdf-tools-dir", config.pdf_tools_dir.as_ref()),
        ("--report", Some(&partial)),
    ] {
        if let Some(path) = path {
            command.arg(flag).arg(path);
        }
    }
    let log = logs.join("matrix.log");
    // A failing case also fails the command, but its report is what we want.
    let _ = fs::remove_file(&partial);
    logged(&mut command, &log)?;
    if !partial.is_file() {
        println!("{}", tail(&log));
        return Err(format!("the matrix made no report; log: {}", log.display()));
    }
    fs::rename(&partial, &report)
        .map_err(|error| format!("cannot keep {}: {error}", report.display()))?;
    Ok(report)
}

/// One thing to fix. A failing case also leaves its feature, direction and
/// route rows unfinished; those are not listed again.
#[derive(Debug, PartialEq, Eq)]
struct Gap {
    label: String,
    owner: String,
    kind: &'static str,
    status: String,
    detail: String,
}

/// The order in which gaps are offered: a reproducible difference first, a
/// route that needs a PDF engine last.
fn rank(gap: &Gap) -> usize {
    match (gap.status.as_str(), gap.kind) {
        ("conditional_unmeasured", _) => 3,
        (_, "case_evidence") => 0,
        (_, "routes") => 1,
        _ => 2,
    }
}

fn gaps(ledger: &Value) -> Vec<Gap> {
    let unfinished = |kind: &str| {
        ledger[kind]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| !parity::evidence_complete(std::slice::from_ref(row)))
            .collect::<Vec<_>>()
    };
    let text = |row: &Value, field: &str| row[field].as_str().unwrap_or_default().to_owned();
    let gap = |kind, label: String, row: &Value| Gap {
        label,
        owner: row["task_slugs"][0].as_str().unwrap_or("?").to_owned(),
        kind,
        status: text(row, "status"),
        detail: text(row, "status_detail"),
    };
    let cases = unfinished("case_evidence");
    let explained = |row: &Value| {
        row["case_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|id| cases.iter().any(|case| &case["case_id"] == id))
    };
    let mut found = cases
        .iter()
        .map(|row| gap("case_evidence", text(row, "case_id"), row))
        .collect::<Vec<_>>();
    let routes = unfinished("routes");
    for row in routes.iter().filter(|row| !explained(row)) {
        let label = format!("{}:{}", text(row, "reader"), text(row, "writer"));
        found.push(gap("routes", label, row));
    }
    for row in unfinished("conversion_options") {
        // A case that passes the option may differ for another reason.
        if explained(row) && !parity::declares_limit(&text(row, "declared_status")) {
            continue;
        }
        found.push(gap("conversion_options", text(row, "option"), row));
    }
    for row in unfinished("directions") {
        let name = text(row, "name");
        let direction = text(row, "direction");
        let shown = routes
            .iter()
            .any(|route| route[&direction] == name.as_str());
        if !explained(row) && !shown {
            found.push(gap("directions", format!("{direction}:{name}"), row));
        }
    }
    found.sort_by_key(rank);
    found
}

fn quote(argument: &str) -> String {
    if !argument.is_empty()
        && argument
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=+./,:@%".contains(c))
    {
        argument.to_owned()
    } else {
        format!("'{}'", argument.replace('\'', "'\\''"))
    }
}

/// The commands that show a difference, run where the runner runs them.
fn reproduction(config: &Config, input: &Path, data_dirs: &[PathBuf], args: &[String]) -> String {
    let directory = input.parent().unwrap_or(Path::new("."));
    let mut text = format!("  cd {}\n", quote(&directory.to_string_lossy()));
    let data = if data_dirs.is_empty() {
        String::new()
    } else {
        let joined = env::join_paths(data_dirs).unwrap_or_default();
        format!("PANDOC_DATA_DIRS={} ", quote(&joined.to_string_lossy()))
    };
    let arguments = args
        .iter()
        .map(|argument| quote(argument))
        .collect::<Vec<_>>()
        .join(" ");
    let file = quote(&input.file_name().unwrap_or_default().to_string_lossy());
    for binary in [&config.pandoc, &config.folioforge] {
        text.push_str(&format!(
            "  {data}{} {arguments} {file}\n",
            quote(&binary.to_string_lossy())
        ));
    }
    text
}

/// The file in the case directory that defines a case.
fn case_file(root: &Path, id: &str) -> Option<String> {
    let needle = serde_json::to_string(id).ok()?;
    fs::read_dir(root.join(super::CASES_DIR))
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| fs::read_to_string(path).is_ok_and(|text| text.contains(&needle)))
        .and_then(|path| Some(path.strip_prefix(root).ok()?.display().to_string()))
}

fn check_command(reader: &str, writer: &str) -> String {
    let selection = match (reader, writer) {
        ("json", _) => format!("writer {writer}"),
        (_, "json") => format!("reader {reader}"),
        _ => format!("pair {reader} {writer}"),
    };
    format!(
        "cargo build -q --locked --offline -p folio-cli && cargo run -q --locked --offline -p xtask -- compat {selection}"
    )
}

fn describe(
    root: &Path,
    config: &Config,
    cases: &[Case],
    manifest: &Value,
    gap: &Gap,
) -> Result<String, String> {
    let mut text = format!(
        "GAP {}\nstatus: {}\n{}\n",
        gap.label,
        gap.status,
        gap.detail.chars().take(1500).collect::<String>()
    );
    let engine = config
        .pdf_engine
        .as_ref()
        .map(|engine| format!("--pdf-engine={}", engine.display()));
    let mut adapters = |reader: &str, writer: &str| {
        text.push_str(&format!(
            "adapter: search for \"{reader}\" and \"{writer}\" in crates/folio-formats/src/registry/registration_entries.rs and registry.rs\n"
        ));
    };
    match gap.kind {
        "case_evidence" => {
            let case = cases
                .iter()
                .find(|case| case.id == gap.label)
                .ok_or_else(|| format!("no case {:?}", gap.label))?;
            let (reader, writer) = (base_format(&case.reader), base_format(&case.writer));
            adapters(reader, writer);
            let directory = case.json_document.parent().unwrap_or(root);
            let spec = case.writer_spec.as_deref().unwrap_or(&case.writer);
            let mut args = command_args("pair", &case.reader, spec);
            args.extend(case.reader_options.iter().cloned());
            args.extend(
                case.writer_options
                    .iter()
                    .map(|option| resolve_writer_option(option, directory)),
            );
            args.extend(engine.filter(|_| writer == "pdf"));
            if let Some(file) = case_file(root, &case.id) {
                text.push_str(&format!("case: {file}\n"));
            }
            text.push_str(&format!(
                "reproduce:\n{}check:\n  {}\n",
                reproduction(config, &case.input, &case.pandoc_data_dirs, &args),
                check_command(reader, writer)
            ));
            if case.known_gap.is_some() {
                text.push_str("When it matches, delete known_gap from the case.\n");
            }
        }
        "routes" => {
            let (reader, writer) = gap.label.split_once(':').unwrap_or_default();
            adapters(reader, writer);
            let fixtures = matrix_fixtures::load(root)?;
            if let Some(fixture) = fixtures.iter().find(|fixture| fixture.reader == reader) {
                let mut args = command_args("pair", reader, writer);
                if let Some(setup) = matrix_fixtures::package_setup(writer) {
                    let path = root.join(setup.path);
                    args.push(format!("{}={}", setup.option, path.display()));
                }
                args.extend(engine.filter(|_| writer == "pdf"));
                text.push_str(&format!(
                    "reproduce:\n{}",
                    reproduction(config, &fixture.input, &[], &args)
                ));
            }
            text.push_str(&format!(
                "check:\n  cargo build -q --locked --offline -p folio-cli && cargo run -q --locked --offline -p xtask -- compat matrix --readers {reader} --writers {writer} | tail -5\n"
            ));
        }
        "conversion_options" => {
            let row = manifest["conversion_options"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["option"] == gap.label.as_str());
            if let Some(row) = row {
                text.push_str(&format!(
                    "declared in compat/3.14/manifest.json: {}\ncode: {}\n",
                    row["status"].as_str().unwrap_or_default(),
                    row["owner"].as_str().unwrap_or_default()
                ));
            }
            text.push_str(
                "The declaration is prose and may be stale. Run Pandoc and Folioforge on each limit it names. For a real difference, add a case with known_gap, then fix it. Remove a limit that no longer holds; drop the words partial, subset, remain, incomplete, unsupported and not implemented once none is left.\n",
            );
        }
        _ => text.push_str("Add a pinned case for this row in compat/3.14/cases.\n"),
    }
    Ok(text)
}

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let mut task = None;
    let mut skipped = Vec::new();
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        let name = argument.to_str().unwrap_or_default();
        if !matches!(name, "--task" | "--skip") {
            rest.push(argument.clone());
            continue;
        }
        let value = args
            .next()
            .and_then(|value| value.to_str())
            .ok_or_else(|| format!("{name} requires a value"))?
            .to_owned();
        if name == "--skip" {
            skipped.push(value);
        } else if task.replace(value).is_some() {
            return Err("--task may be specified only once".into());
        }
    }
    let (config, positionals) = parse_config(&rest)?;
    if !positionals.is_empty() {
        return Err("usage: xtask next [--task SLUG] [--skip GAP]...".into());
    }
    let root = root()?;
    if !cargo()
        .args(["build", "-q", "--locked", "--offline", "-p", "folio-cli"])
        .current_dir(&root)
        .status()
        .map_err(|error| format!("cannot run cargo: {error}"))?
        .success()
    {
        return Err("Folioforge does not build; fix that first".into());
    }
    let cases = parse_cases()?;
    let scratch =
        Scratch::new().map_err(|error| format!("cannot create scratch directory: {error}"))?;
    let home = scratch.0.join("home");
    verify_config(&config, &home)?;
    let report = matrix_results(&root, &config)?;
    let ledger = parity::build(&config, &home, &cases, &[report])?;
    let all = gaps(&ledger);

    let Some(task) = task else {
        let mut counts = BTreeMap::<&str, usize>::new();
        for gap in &all {
            *counts.entry(&gap.owner).or_default() += 1;
        }
        for (owner, count) in counts {
            println!("{count:4} {owner}");
        }
        println!("Pick one with --task SLUG.");
        return Ok(());
    };
    if !parity::is_owner(&task) {
        return Err(format!(
            "{task} owns no ledger rows; run xtask next without --task to list the owners"
        ));
    }
    let own = all
        .iter()
        .filter(|gap| gap.owner == task)
        .collect::<Vec<_>>();
    if own.is_empty() {
        println!(
            "NO OPEN GAP for {task} in the ledger. Read its Done text in Witan (task_get), check the rest of it on the release line and the rows marked open in compat/3.14/*.md, then close it."
        );
        return Ok(());
    }
    for label in &skipped {
        if !own.iter().any(|gap| &gap.label == label) {
            eprintln!("--skip {label}: not an open gap of this task");
        }
    }
    let open = own
        .iter()
        .filter(|gap| !skipped.contains(&gap.label))
        .collect::<Vec<_>>();
    let Some(gap) = open.first() else {
        println!(
            "Every one of the {} open gaps was skipped. The task is not done.",
            own.len()
        );
        return Ok(());
    };
    println!("{} open gaps for {task}\n", own.len());
    let manifest: Value = serde_json::from_str(super::REFERENCE_INVENTORY)
        .map_err(|error| format!("invalid reference inventory: {error}"))?;
    print!("{}", describe(&root, &config, &cases, &manifest, gap)?);
    println!(
        "Two failed attempts: record what you learned in the case's known_gap, then rerun with --skip {}.",
        quote(&gap.label)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{check_command, gaps, quote};
    use serde_json::json;

    #[test]
    fn a_failing_case_is_one_gap_and_comes_before_engine_routes() {
        let row = |status: &str, ids: &[&str]| json!({"status": status, "case_ids": ids, "task_slugs": ["tk-a"]});
        let with = |mut row: serde_json::Value, fields: serde_json::Value| {
            for (key, value) in fields.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let found = gaps(&json!({
            "case_evidence": [with(row("candidate_gap", &[]), json!({"case_id": "c1"}))],
            "routes": [
                with(row("conditional_unmeasured", &[]), json!({"reader": "rst", "writer": "pdf"})),
                with(row("candidate_gap", &["c1"]), json!({"reader": "rst", "writer": "json"})),
                with(row("candidate_gap", &[]), json!({"reader": "rst", "writer": "man"})),
                with(row("observed_empty", &[]), json!({"reader": "rst", "writer": "bibtex"})),
            ],
            "conversion_options": [
                with(row("candidate_gap", &["c1"]), json!({"option": "--to", "declared_status": "implemented"})),
                with(row("candidate_gap", &["c1"]), json!({"option": "--toc", "declared_status": "partial"})),
            ],
            "directions": [
                with(row("candidate_gap", &["c1"]), json!({"direction": "reader", "name": "rst"})),
            ],
        }));
        let labels = found.iter().map(|gap| gap.label.as_str());
        assert_eq!(
            labels.collect::<Vec<_>>(),
            ["c1", "rst:man", "--toc", "rst:pdf"]
        );
    }

    #[test]
    fn commands_are_quoted_and_select_the_declared_route() {
        assert_eq!(quote("--from=rst+a"), "--from=rst+a");
        assert_eq!(quote("a b's"), "'a b'\\''s'");
        assert!(check_command("json", "rst").ends_with("compat writer rst"));
        assert!(check_command("rst", "json").ends_with("compat reader rst"));
        assert!(check_command("rst", "man").ends_with("compat pair rst man"));
    }
}
