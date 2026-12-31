//! `xtask benchmark`: the frozen routes of `benchmarks/manifest.json`, run
//! against pinned Pandoc 3.14 and a release build of Folioforge. Every route is
//! validated with the conformance runner's comparison before anything is timed.
use crate::matrix_fixtures::{comparison_for, package_setup};
use crate::{Config, Scratch, candidate_env, reference_env, sha256};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

mod measure;
mod statistics;
mod verdict;

use measure::{CONVERSION_TIMEOUT, Invocation, Sample};
use statistics::Summary;
use verdict::{Circumstances, FINAL_SAMPLES, FINAL_WARMUPS, TargetRoute};

const MANIFEST: &str = include_str!("../../../benchmarks/manifest.json");
const WORKSPACE_MANIFEST: &str = include_str!("../../../Cargo.toml");
const GENERATE_TIMEOUT: Duration = Duration::from_secs(900);
const LARGE_SIZE: &str = "10mib";
const SMALL_SIZE: &str = "1mib";
const USAGE: &str = "usage: cargo run --locked -p xtask -- benchmark --pandoc PATH --archive TAR [--smoke] [--samples N] [--warmups N] [--folioforge BIN] [--fixtures DIR] [--results DIR]";

struct Options {
    pandoc: PathBuf,
    archive: PathBuf,
    folioforge: Option<PathBuf>,
    fixtures: Option<PathBuf>,
    results: Option<PathBuf>,
    smoke: bool,
    samples: usize,
    warmups: usize,
}

fn parse_options(args: &[OsString]) -> Result<Options, String> {
    let mut paths: BTreeMap<&str, PathBuf> = BTreeMap::new();
    let (mut smoke, mut samples, mut warmups) = (false, None, None);
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        let name = argument.to_str().ok_or("arguments must be UTF-8")?;
        if name == "--smoke" {
            smoke = true;
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("{name} requires a value\n{USAGE}"))?;
        let count = || {
            value
                .to_str()
                .and_then(|text| text.parse::<usize>().ok())
                .ok_or_else(|| format!("{name} requires a number"))
        };
        match name {
            "--samples" => samples = Some(count()?),
            "--warmups" => warmups = Some(count()?),
            "--pandoc" | "--archive" | "--folioforge" | "--fixtures" | "--results" => {
                let path = std::path::absolute(value).map_err(|error| error.to_string())?;
                if paths.insert(name, path).is_some() {
                    return Err(format!("{name} may be specified only once"));
                }
            }
            _ => return Err(format!("unknown benchmark argument {name:?}\n{USAGE}")),
        }
    }
    let samples = samples.unwrap_or(if smoke { 1 } else { FINAL_SAMPLES });
    if samples == 0 {
        return Err("--samples must be at least 1".into());
    }
    Ok(Options {
        pandoc: paths.remove("--pandoc").ok_or(USAGE)?,
        archive: paths.remove("--archive").ok_or(USAGE)?,
        folioforge: paths.remove("--folioforge"),
        fixtures: paths.remove("--fixtures"),
        results: paths.remove("--results"),
        smoke,
        samples,
        warmups: warmups.unwrap_or(if smoke { 0 } else { FINAL_WARMUPS }),
    })
}

/// One row of the report: a manifest case, or a clearly separate variant of one.
struct Route {
    id: String,
    from: String,
    to: String,
    size: String,
    input: PathBuf,
    input_bytes: u64,
    resource: PathBuf,
    extra_args: Vec<String>,
    /// Whether the targets use this row. Each manifest case has exactly one
    /// row that they do.
    counted: bool,
    /// How the argv departs from the manifest's, and why.
    deviation: Option<String>,
}

impl Route {
    fn arguments(&self, output: &Path) -> Vec<String> {
        let resources = self.resource.parent().unwrap_or(Path::new("."));
        [
            format!("--from={}", self.from),
            format!("--to={}", self.to),
            format!("--resource-path={}", resources.display()),
        ]
        .into_iter()
        .chain(self.extra_args.iter().cloned())
        .chain([
            self.input.display().to_string(),
            "-o".into(),
            output.display().to_string(),
        ])
        .collect()
    }
}

/// The manifest's cases. Where the conformance matrix gives both tools a shared
/// stylesheet, a second row passes it to both tools, and the targets count that
/// row. The rule is from when Folioforge's default stylesheet was not Pandoc's
/// and the frozen argv could not be valid; it stays so that runs compare.
fn routes(manifest: &Value, fixtures: &Path, root: &Path) -> Result<Vec<Route>, String> {
    let cases = manifest["cases"]
        .as_array()
        .ok_or("manifest has no cases")?;
    let mut routes = Vec::new();
    let mut styled = Vec::new();
    for case in cases {
        let text = |key: &str| {
            case[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("manifest case lacks {key}"))
        };
        let setup = package_setup(&text("output_format")?).filter(|setup| setup.option == "--css");
        let route = |extra_args: Vec<String>, suffix: &str| -> Result<Route, String> {
            Ok(Route {
                id: format!("{}{suffix}", text("id")?),
                from: text("input_format")?,
                to: text("output_format")?,
                size: text("size_label")?,
                input: fixtures.join(text("input")?),
                input_bytes: case["input_bytes"]
                    .as_u64()
                    .ok_or("manifest case lacks input_bytes")?,
                resource: fixtures.join(text("resource")?),
                counted: setup.is_none() || !extra_args.is_empty(),
                deviation: (!extra_args.is_empty()).then(|| {
                    "both tools get the same stylesheet, which the frozen arguments do not name: \
                     the targets count this row, as they did when the default stylesheets differed"
                        .to_owned()
                }),
                extra_args,
            })
        };
        routes.push(route(Vec::new(), "")?);
        if let Some(setup) = &setup {
            let css = format!("{}={}", setup.option, root.join(setup.path).display());
            styled.push(route(vec![css], "+shared-css")?);
        }
    }
    routes.extend(styled);
    Ok(routes)
}

#[derive(Debug, PartialEq)]
enum Status {
    /// The outputs match under the conformance comparison.
    Valid,
    /// Folioforge produced output that differs from the oracle's.
    Invalid(String),
    /// Folioforge is registered for the route but did not complete it.
    Failed(String),
    /// Folioforge does not register the reader or the writer.
    NotMeasured(String),
}

impl Status {
    fn name(&self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Invalid(_) => "invalid",
            Self::Failed(_) => "failed",
            Self::NotMeasured(_) => "not measured",
        }
    }

    fn reason(&self) -> Option<&str> {
        match self {
            Self::Valid => None,
            Self::Invalid(reason) | Self::Failed(reason) | Self::NotMeasured(reason) => {
                Some(reason)
            }
        }
    }
}

struct Formats {
    readers: BTreeSet<String>,
    writers: BTreeSet<String>,
}

/// The two converters and the isolated places they write to.
struct Tools {
    config: Config,
    home: PathBuf,
    work: PathBuf,
}

const REFERENCE: usize = 0;
const CANDIDATE: usize = 1;
const TOOL_NAMES: [&str; 2] = ["reference", "candidate"];

impl Tools {
    fn binary(&self, tool: usize) -> &Path {
        if tool == REFERENCE {
            &self.config.pandoc
        } else {
            &self.config.folioforge
        }
    }

    fn invocation(&self, tool: usize, arguments: Vec<String>) -> Result<Invocation, String> {
        let environment = if tool == REFERENCE {
            reference_env(&self.config.pandoc, &self.home, &[])?
        } else {
            candidate_env(&self.home, &[])?
        };
        let binary = self.binary(tool).display().to_string();
        Ok(Invocation {
            argv: std::iter::once(binary).chain(arguments).collect(),
            environment,
            directory: self.work.clone(),
        })
    }

    fn output(&self, tool: usize) -> PathBuf {
        self.work.join(format!("{}-output", TOOL_NAMES[tool]))
    }

    /// Runs the exact argv that will be timed and returns what it wrote.
    fn convert(&self, tool: usize, route: &Route) -> Result<Result<Vec<u8>, String>, String> {
        let path = self.output(tool);
        let _ = fs::remove_file(&path);
        let invocation = self.invocation(tool, route.arguments(&path))?;
        let mut command = Command::new(&invocation.argv[0]);
        command
            .args(&invocation.argv[1..])
            .env_clear()
            .envs(&invocation.environment)
            .current_dir(&invocation.directory);
        let run = match crate::output_within(&mut command, CONVERSION_TIMEOUT) {
            Ok(run) => run,
            Err(error) => return Ok(Err(error.to_string())),
        };
        if !run.status.success() {
            return Ok(Err(format!(
                "{}: {}",
                run.status,
                String::from_utf8_lossy(&run.stderr).trim()
            )));
        }
        Ok(fs::read(&path).map_err(|error| format!("no output file: {error}")))
    }

    /// A reference that cannot run a frozen route is an error of the whole run.
    fn validate(&self, route: &Route, formats: &Formats) -> Result<(Status, Value), String> {
        let reference = self
            .convert(REFERENCE, route)?
            .map_err(|error| format!("reference failed {}: {error}", route.id))?;
        let kind = comparison_for(&route.to);
        let exceptions: Vec<String> = package_setup(&route.to)
            .map(|setup| setup.exceptions)
            .unwrap_or_default()
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        let mut facts = json!({
            "compare_as": kind,
            "normalization_exceptions": exceptions,
            "reference_output_bytes": reference.len(),
            "reference_output_sha256": sha256(&self.output(REFERENCE))?,
        });
        let unregistered = if !formats.readers.contains(&route.from) {
            Some(format!("no {} reader is registered", route.from))
        } else if !formats.writers.contains(&route.to) {
            Some(format!("no {} writer is registered", route.to))
        } else {
            None
        };
        if let Some(reason) = unregistered {
            return Ok((Status::NotMeasured(reason), facts));
        }
        let candidate = match self.convert(CANDIDATE, route)? {
            Ok(candidate) => candidate,
            Err(error) => return Ok((Status::Failed(error), facts)),
        };
        facts["candidate_output_bytes"] = json!(candidate.len());
        facts["candidate_output_sha256"] = json!(sha256(&self.output(CANDIDATE))?);
        let scratch = Scratch::new().map_err(|error| error.to_string())?;
        let compared = crate::compare_with_normalizations(
            kind,
            &reference,
            &candidate,
            &scratch,
            &route.id,
            &self.config,
            &exceptions,
        );
        // A difference in a binary member quotes it in full; its name is enough.
        let differs = |reason: String| Status::Invalid(reason.chars().take(300).collect());
        Ok((compared.map_or_else(differs, |()| Status::Valid), facts))
    }
}

#[derive(Default)]
struct Series {
    cold: Vec<Sample>,
    repeated: Vec<Sample>,
}

fn summary(samples: &[Sample], value: fn(&Sample) -> u64) -> Option<Summary> {
    let values: Vec<f64> = samples.iter().map(|sample| value(sample) as f64).collect();
    Summary::of(&values)
}

fn elapsed(sample: &Sample) -> u64 {
    sample.elapsed_ns
}

fn peak_rss(sample: &Sample) -> u64 {
    sample.max_rss_bytes
}

impl Series {
    fn to_json(&self, input_bytes: Option<u64>) -> Value {
        let timing = |samples: &[Sample]| {
            let time = summary(samples, elapsed);
            json!({
                "elapsed_ns": time.map(Summary::to_json),
                "input_bytes_per_second": time
                    .zip(input_bytes)
                    .map(|(time, bytes)| bytes as f64 * 1e9 / time.median),
                "peak_rss_bytes": summary(samples, peak_rss).map(Summary::to_json),
                "samples": samples.iter().map(|sample| json!({
                    "elapsed_ns": sample.elapsed_ns,
                    "max_rss_bytes": sample.max_rss_bytes,
                    "user_cpu_seconds": sample.user_cpu_seconds,
                    "system_cpu_seconds": sample.system_cpu_seconds,
                })).collect::<Vec<_>>(),
            })
        };
        json!({"cold": timing(&self.cold), "repeated": timing(&self.repeated)})
    }
}

/// Throughput of the candidate over the reference, and its peak RSS over the
/// reference's, from the repeated runs. Only a valid route has them.
fn ratios(status: &Status, series: &[Series; 2]) -> Option<(f64, f64)> {
    if *status != Status::Valid {
        return None;
    }
    let median = |tool: usize, value| summary(&series[tool].repeated, value).map(|one| one.median);
    Some((
        median(REFERENCE, elapsed)? / median(CANDIDATE, elapsed)?,
        median(CANDIDATE, peak_rss)? / median(REFERENCE, peak_rss)?,
    ))
}

/// Something to time: a route, or the startup of each tool.
struct Workload {
    arguments: Vec<Vec<String>>,
    inputs: Vec<PathBuf>,
    series: [Series; 2],
    candidate: bool,
    candidate_failure: Option<String>,
}

/// Rounds over every workload. Odd rounds reverse both the workload order and
/// the tool order. Each turn is a cold run (binary, input and resource dropped
/// from the page cache) followed by a repeated run of the same argv.
fn measure_rounds(
    tools: &Tools,
    workloads: &mut [Workload],
    warmups: usize,
    samples: usize,
) -> Result<(), String> {
    let errors = tools.work.join("measure-stderr");
    for round in 0..warmups + samples {
        eprintln!("round {}/{}", round + 1, warmups + samples);
        let mut order: Vec<usize> = (0..workloads.len()).collect();
        let mut tool_order = [REFERENCE, CANDIDATE];
        if round % 2 == 1 {
            order.reverse();
            tool_order.reverse();
        }
        for index in order {
            let workload = &mut workloads[index];
            for tool in tool_order {
                if tool == CANDIDATE && !workload.candidate {
                    continue;
                }
                let invocation = tools.invocation(tool, workload.arguments[tool].clone())?;
                let mut evict = vec![tools.binary(tool)];
                evict.extend(workload.inputs.iter().map(PathBuf::as_path));
                let pair = invocation
                    .sample(&errors, &evict)
                    .and_then(|cold| Ok((cold, invocation.sample(&errors, &[])?)));
                match pair {
                    Ok((cold, repeated)) if round >= warmups => {
                        workload.series[tool].cold.push(cold);
                        workload.series[tool].repeated.push(repeated);
                    }
                    Ok(_) => {}
                    Err(error) if tool == CANDIDATE => {
                        workload.candidate = false;
                        workload.candidate_failure = Some(error);
                        workload.series[CANDIDATE] = Series::default();
                    }
                    Err(error) => return Err(format!("reference failed: {error}")),
                }
            }
        }
    }
    Ok(())
}

fn command_line(program: &str, args: &[&str], directory: &Path) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(args).current_dir(directory);
    let output = crate::output_within(&mut command, CONVERSION_TIMEOUT)
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{program} {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The commit and whether anything differs from it.
fn tree_state(root: &Path) -> Result<(String, bool), String> {
    Ok((
        command_line("git", &["rev-parse", "HEAD"], root)?,
        !command_line("git", &["status", "--porcelain"], root)?.is_empty(),
    ))
}

fn load_average() -> Result<f64, String> {
    fs::read_to_string("/proc/loadavg")
        .map_err(|error| format!("cannot read the load average: {error}"))?
        .split_whitespace()
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| "unreadable /proc/loadavg".to_owned())
}

fn field(path: &str, key: &str, separator: char) -> Option<String> {
    fs::read_to_string(path)
        .ok()?
        .lines()
        .find(|line| line.starts_with(key))
        .and_then(|line| line.split_once(separator))
        .map(|(_, value)| value.trim().trim_matches('"').to_owned())
}

fn file_text(path: &str) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

fn host(root: &Path, work: &Path) -> Value {
    let tool = |program: &str, args: &[&str]| command_line(program, args, root).ok();
    let work = work.display().to_string();
    json!({
        "cpu_model": field("/proc/cpuinfo", "model name", ':'),
        "logical_cpus": std::thread::available_parallelism().ok().map(std::num::NonZero::get),
        "cpus_allowed": field("/proc/self/status", "Cpus_allowed_list", ':'),
        "frequency_governor": file_text("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
        "memory_total": field("/proc/meminfo", "MemTotal", ':'),
        "kernel": file_text("/proc/sys/kernel/osrelease"),
        "os": field("/etc/os-release", "PRETTY_NAME", '='),
        "rustc": tool("rustc", &["-vV"]),
        "cargo": tool("cargo", &["-V"]),
        "python": tool("python3", &["-V"]),
        "work_filesystem": tool("stat", &["-f", "-c", "%T", &work]),
    })
}

/// Variables and files that make cargo build something other than the
/// repository's release profile.
fn build_overrides(
    variables: impl IntoIterator<Item = String>,
    config_files: impl IntoIterator<Item = PathBuf>,
) -> Vec<String> {
    let mut overrides: Vec<String> = variables
        .into_iter()
        .filter(|name| {
            matches!(
                name.as_str(),
                "RUSTFLAGS" | "CARGO_ENCODED_RUSTFLAGS" | "CARGO_BUILD_RUSTFLAGS" | "RUSTC"
            ) || name.starts_with("CARGO_PROFILE_RELEASE_")
                || (name.starts_with("CARGO_TARGET_") && name.ends_with("_RUSTFLAGS"))
        })
        .collect();
    overrides.extend(
        config_files
            .into_iter()
            .filter(|path| path.is_file())
            .map(|path| path.display().to_string()),
    );
    overrides.sort();
    overrides
}

fn cargo_config_files(root: &Path) -> Vec<PathBuf> {
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cargo")));
    // The repository's own configuration is part of the commit under test.
    root.ancestors()
        .skip(1)
        .map(|directory| directory.join(".cargo"))
        .chain(cargo_home)
        .flat_map(|directory| [directory.join("config"), directory.join("config.toml")])
        .collect()
}

fn release_profile(workspace_manifest: &str) -> Vec<&str> {
    workspace_manifest
        .lines()
        .skip_while(|line| line.trim() != "[profile.release]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.trim().is_empty())
        .collect()
}

fn build_candidate(root: &Path, target: &Path) -> Result<PathBuf, String> {
    let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "-j4",
            "-p",
            "folio-cli",
        ])
        .arg("--target-dir")
        .arg(target)
        .current_dir(root)
        .status()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if !status.success() {
        return Err("the release build failed".into());
    }
    Ok(target.join("release/folioforge"))
}

/// Fixtures the frozen manifest names, checked against its SHA-256 values.
fn verify_fixtures(manifest: &Value, fixtures: &Path) -> Result<(), String> {
    for case in manifest["cases"]
        .as_array()
        .ok_or("manifest has no cases")?
    {
        for (file, digest) in [("input", "input_sha256"), ("resource", "resource_sha256")] {
            let path = fixtures.join(case[file].as_str().ok_or("manifest case lacks a file")?);
            let found = sha256(&path)?;
            if case[digest].as_str() != Some(found.as_str()) {
                return Err(format!(
                    "fixture {} has SHA-256 {found}, not the manifest's",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

/// Builds the fixtures under `directory` with the frozen generator, which also
/// writes a manifest two levels above them, away from the checked-in one.
fn generate_fixtures(root: &Path, options: &Options, directory: &Path) -> Result<PathBuf, String> {
    let fixtures = directory.join("benchmarks/fixtures/generated");
    let manifest: Value = serde_json::from_str(MANIFEST).map_err(|error| error.to_string())?;
    if verify_fixtures(&manifest, &fixtures).is_ok() {
        return Ok(fixtures);
    }
    eprintln!("generating fixtures in {}", fixtures.display());
    fs::create_dir_all(&fixtures).map_err(|error| error.to_string())?;
    let mut command = Command::new("uv");
    command
        .args([
            "run",
            "--locked",
            "python",
            "-I",
            "bin/benchmark",
            "generate",
        ])
        .arg("--reference")
        .arg(&options.pandoc)
        .arg("--archive")
        .arg(&options.archive)
        .arg("--fixtures")
        .arg(&fixtures)
        .env("UV_PROJECT_ENVIRONMENT", directory.join("venv"))
        .current_dir(root);
    let output = crate::output_within(&mut command, GENERATE_TIMEOUT)
        .map_err(|error| format!("cannot generate fixtures with uv: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "fixture generation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(fixtures)
}

/// Sum of the regular files in a `tar -tv` listing. Links add nothing.
fn listed_file_bytes(listing: &str) -> Result<u64, String> {
    listing
        .lines()
        .filter(|line| line.starts_with('-'))
        .map(|line| {
            line.split_whitespace()
                .nth(2)
                .and_then(|size| size.parse::<u64>().ok())
                .ok_or_else(|| format!("unreadable archive listing line {line:?}"))
        })
        .sum()
}

fn registered(tools: &Tools, option: &str) -> Result<BTreeSet<String>, String> {
    let binary = tools.config.folioforge.display().to_string();
    Ok(command_line(&binary, &[option], &tools.work)?
        .lines()
        .map(str::to_owned)
        .collect())
}

fn shell_quote(argument: &str) -> String {
    if !argument.is_empty()
        && argument
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_./=+:".contains(character))
    {
        argument.to_owned()
    } else {
        format!("'{}'", argument.replace('\'', r"'\''"))
    }
}

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let options = parse_options(args)?;
    if !cfg!(target_os = "linux") {
        return Err("the benchmark requires Linux (wait4 and posix_fadvise)".into());
    }
    let root = Path::new(crate::ROOT)
        .ancestors()
        .nth(2)
        .ok_or("no workspace root")?;
    let load_at_start = load_average()?;
    let (commit, dirty_at_start) = tree_state(root)?;

    let base = root.join("target/benchmarks");
    let results = options.results.clone().unwrap_or_else(|| base.clone());
    let work = results.join("work");
    let home = work.join("home");
    fs::create_dir_all(&home).map_err(|error| error.to_string())?;
    let candidate = match &options.folioforge {
        Some(binary) => binary.clone(),
        None => build_candidate(root, &base.join("build"))?,
    };
    let tools = Tools {
        config: Config {
            pandoc: options.pandoc.clone(),
            archive: options.archive.clone(),
            folioforge: candidate,
            pdf_engine: None,
            pdf_tools_dir: None,
        },
        home,
        work,
    };
    crate::verify_config(&tools.config, &tools.home)?;
    let manifest: Value = serde_json::from_str(MANIFEST).map_err(|error| error.to_string())?;
    let fixtures = match &options.fixtures {
        Some(directory) => directory.clone(),
        None => generate_fixtures(root, &options, &base.join("generate"))?,
    };
    verify_fixtures(&manifest, &fixtures)?;

    let formats = Formats {
        readers: registered(&tools, "--list-input-formats")?,
        writers: registered(&tools, "--list-output-formats")?,
    };
    let mut routes = routes(&manifest, &fixtures, root)?;
    if options.smoke {
        routes.retain(|route| route.size == SMALL_SIZE);
    }
    let mut validated = Vec::new();
    for route in &routes {
        let (status, facts) = tools.validate(route, &formats)?;
        eprintln!("validated {}: {}", route.id, status.name());
        validated.push((status, facts));
    }

    let version = vec!["--version".to_owned()];
    let mut workloads = vec![Workload {
        arguments: vec![version.clone(), version],
        inputs: Vec::new(),
        series: Default::default(),
        candidate: true,
        candidate_failure: None,
    }];
    workloads.extend(routes.iter().zip(&validated).map(|(route, (status, _))| {
        Workload {
            arguments: [REFERENCE, CANDIDATE]
                .map(|tool| route.arguments(&tools.output(tool)))
                .into(),
            inputs: vec![route.input.clone(), route.resource.clone()],
            series: Default::default(),
            // A candidate that cannot run the route leaves nothing to time.
            candidate: matches!(status, Status::Valid | Status::Invalid(_)),
            candidate_failure: None,
        }
    }));
    measure_rounds(&tools, &mut workloads, options.warmups, options.samples)?;

    let floor = Invocation {
        argv: vec!["/bin/true".into()],
        environment: BTreeMap::new(),
        directory: tools.work.clone(),
    }
    .sample(&tools.work.join("measure-stderr"), &[])?
    .max_rss_bytes;

    let startup = workloads.remove(0);
    let mut rows = Vec::new();
    let mut target_routes = Vec::new();
    for ((route, (mut status, facts)), workload) in routes.iter().zip(validated).zip(&workloads) {
        if let Some(error) = &workload.candidate_failure {
            status = Status::Failed(error.clone());
        }
        let ratios = ratios(&status, &workload.series);
        if route.counted {
            target_routes.push(TargetRoute {
                id: route.id.clone(),
                large: route.size == LARGE_SIZE,
                ratios,
            });
        }
        let mut row = Map::new();
        row.insert("id".into(), json!(route.id));
        row.insert("counted_by_targets".into(), json!(route.counted));
        row.insert("deviation".into(), json!(route.deviation));
        row.insert("status".into(), json!(status.name()));
        row.insert("reason".into(), json!(status.reason()));
        row.insert("input_bytes".into(), json!(route.input_bytes));
        row.insert("input_sha256".into(), json!(sha256(&route.input)?));
        row.insert("arguments".into(), json!(workload.arguments[CANDIDATE]));
        row.insert("validation".into(), facts);
        row.insert("throughput_speedup".into(), json!(ratios.map(|one| one.0)));
        row.insert("peak_rss_ratio".into(), json!(ratios.map(|one| one.1)));
        for (tool, name) in TOOL_NAMES.iter().enumerate() {
            row.insert(
                (*name).into(),
                workload.series[tool].to_json(Some(route.input_bytes)),
            );
        }
        rows.push(Value::Object(row));
    }

    let listing = command_line(
        "tar",
        &["-tvzf", &options.archive.display().to_string()],
        &tools.work,
    )?;
    let reference_installed = listed_file_bytes(&listing)?;
    let length = |path: &Path| {
        fs::metadata(path)
            .map(|metadata| metadata.len())
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))
    };
    let candidate_bytes = length(&tools.config.folioforge)?;
    let targets = verdict::targets(&target_routes, candidate_bytes, reference_installed);

    let (final_commit, dirty_at_end) = tree_state(root)?;
    let load_at_end = load_average()?;
    let reasons = verdict::provisional_reasons(&Circumstances {
        smoke: options.smoke,
        dirty_at_start,
        dirty_at_end,
        commit_changed: final_commit != commit,
        load_at_start,
        load_at_end,
        samples: options.samples,
        warmups: options.warmups,
        external_binary: options.folioforge.is_some(),
        build_overrides: build_overrides(
            std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()),
            cargo_config_files(root),
        ),
    });
    let status = if reasons.is_empty() {
        "final"
    } else {
        "provisional"
    };
    let argv: Vec<String> = std::iter::once("cargo run --locked -p xtask -- benchmark".to_owned())
        .chain(
            args.iter()
                .map(|argument| shell_quote(&argument.to_string_lossy())),
        )
        .collect();
    let report = json!({
        "schema_version": 2,
        "status": status,
        "provisional_reasons": reasons,
        "mode": if options.smoke { "smoke" } else { "full" },
        "commit": commit,
        "tree_dirty": dirty_at_start || dirty_at_end,
        "load_average_1m": {"start": load_at_start, "end": load_at_end},
        "reproduction": {"command": argv.join(" "), "working_directory": root},
        "host": host(root, &tools.work),
        "build": {
            "built_by_this_run": options.folioforge.is_none(),
            "command": "cargo build --locked --offline --release -j4 -p folio-cli",
            "release_profile": release_profile(WORKSPACE_MANIFEST),
        },
        "artifacts": {
            "reference_binary_sha256": sha256(&options.pandoc)?,
            "reference_archive_sha256": sha256(&options.archive)?,
            "candidate_binary_sha256": sha256(&tools.config.folioforge)?,
            "manifest_sha256": sha256(&root.join("benchmarks/manifest.json"))?,
        },
        "size": {
            "reference": {
                "binary_bytes": length(&options.pandoc)?,
                "installed_bytes": reference_installed,
                "installed_from": "regular files of the pinned archive",
            },
            "candidate": {
                "binary_bytes": candidate_bytes,
                "mandatory_data_bytes": 0,
                "installed_bytes": candidate_bytes,
                "installed_from": "the release binary; its data is compiled in",
            },
        },
        "settings": {
            "samples": options.samples,
            "warmups": options.warmups,
            "order": "tool and workload order reverse on every other round",
            "cold": "binary, input and resource dropped from the page cache first (posix_fadvise); shared libraries stay cached",
            "repeated": "the same argv again, immediately after the cold run",
            "median_ci95": "order statistics; null below 6 samples",
            "conversion_timeout_seconds": CONVERSION_TIMEOUT.as_secs(),
            "rss": "wait4 ru_maxrss",
            "rss_floor_bytes": floor,
        },
        "startup": {
            "arguments": ["--version"],
            "reference": startup.series[REFERENCE].to_json(None),
            "candidate": startup.series[CANDIDATE].to_json(None),
        },
        "pdf": "not measured: the frozen manifest has no PDF route",
        "routes": rows,
        "targets": targets,
    });
    let path = results.join(format!("{status}.json"));
    let bytes = serde_json::to_vec_pretty(&report).map_err(|error| error.to_string())?;
    fs::write(&path, bytes).map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    print!("{}", render(&report));
    println!("results: {}", path.display());
    Ok(())
}

/// The report's verdicts and one line per route.
fn render(report: &Value) -> String {
    let status = report["status"].as_str().unwrap_or_default();
    let mut text = format!("{} run\n", status.to_uppercase());
    for reason in report["provisional_reasons"]
        .as_array()
        .into_iter()
        .flatten()
    {
        text += &format!("  because {}\n", reason.as_str().unwrap_or_default());
    }
    let number = |value: &Value, scale: f64| {
        value
            .as_f64()
            .map_or_else(|| "-".to_owned(), |one| format!("{:.2}", one / scale))
    };
    text += "route | status | repeated ms (pandoc / folioforge) | cold ms | peak MiB | speedup | RSS ratio\n";
    for row in report["routes"].as_array().into_iter().flatten() {
        let pair = |run: &str, key: &str, scale: f64| {
            TOOL_NAMES
                .map(|tool| number(&row[tool][run][key]["median"], scale))
                .join(" / ")
        };
        text += &format!(
            "{} | {} | {} | {} | {} | {} | {}\n",
            row["id"].as_str().unwrap_or_default(),
            row["status"].as_str().unwrap_or_default(),
            pair("repeated", "elapsed_ns", 1e6),
            pair("cold", "elapsed_ns", 1e6),
            pair("repeated", "peak_rss_bytes", 1024.0 * 1024.0),
            number(&row["throughput_speedup"], 1.0),
            number(&row["peak_rss_ratio"], 1.0),
        );
        if let Some(reason) = row["reason"].as_str() {
            text += &format!("    {reason}\n");
        }
        if let Some(deviation) = row["deviation"].as_str() {
            text += &format!("    deviation: {deviation}\n");
        }
        if row["counted_by_targets"] == false {
            text += "    not counted by the targets; see the +shared-css row\n";
        }
    }
    text += &format!(
        "a peak RSS near the measuring process's {} MiB is only an upper bound\n",
        number(&report["settings"]["rss_floor_bytes"], 1024.0 * 1024.0)
    );
    let label = if report["mode"] == "smoke" {
        "not evaluated by a smoke run; "
    } else {
        ""
    };
    for (name, target) in report["targets"].as_object().into_iter().flatten() {
        text += &format!("target {name}: {label}{target}\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{
        MANIFEST, Route, Series, Status, build_overrides, listed_file_bytes, parse_options, ratios,
        release_profile, routes, verify_fixtures,
    };
    use crate::Scratch;
    use serde_json::{Value, json};
    use std::ffi::OsString;
    use std::path::Path;

    #[test]
    fn the_targets_count_each_of_the_eight_cases_once() {
        let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
        let routes = routes(&manifest, Path::new("/f"), Path::new("/r")).unwrap();
        let ids = |keep: &dyn Fn(&Route) -> bool| -> Vec<&str> {
            routes
                .iter()
                .filter(|route| keep(route))
                .map(|route| route.id.as_str())
                .collect()
        };
        let styled = ["json-epub-1mib+shared-css", "json-epub-10mib+shared-css"];
        assert_eq!(ids(&|route| route.deviation.is_some()), styled);
        assert_eq!(ids(&|route| !route.extra_args.is_empty()), styled);
        assert_eq!(
            ids(&|route| !route.counted),
            ["json-epub-1mib", "json-epub-10mib"]
        );
        let mut counted: Vec<&str> = ids(&|route| route.counted)
            .into_iter()
            .map(|id| id.trim_end_matches("+shared-css"))
            .collect();
        let mut cases: Vec<&str> = manifest["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| case["id"].as_str().unwrap())
            .collect();
        counted.sort_unstable();
        cases.sort_unstable();
        assert_eq!(cases.len(), 8);
        assert_eq!(counted, cases);
        let input = Path::new("/f").join("markdown-1mib.md");
        assert_eq!(
            routes[0].arguments(Path::new("/o")),
            [
                "--from=markdown",
                "--to=html",
                "--resource-path=/f",
                input.to_str().unwrap(),
                "-o",
                "/o"
            ]
        );
    }

    #[test]
    fn a_changed_fixture_is_refused() {
        let scratch = Scratch::new().unwrap();
        std::fs::write(scratch.0.join("input"), "changed").unwrap();
        std::fs::write(scratch.0.join("media"), "").unwrap();
        let manifest = json!({"cases": [{
            "input": "input", "input_sha256": "0", "resource": "media", "resource_sha256": "0",
        }]});
        let error = verify_fixtures(&manifest, &scratch.0).unwrap_err();
        assert!(error.contains("not the manifest's"), "{error}");
    }

    #[cfg(target_os = "linux")]
    mod validation {
        use super::super::{Formats, Route, Status, Tools};
        use crate::{Config, Scratch};
        use std::collections::BTreeSet;
        use std::path::{Path, PathBuf};

        /// A converter that writes `body` to the path after `-o`.
        fn converter(path: &Path, body: &str) -> PathBuf {
            let script =
                format!("#!/bin/sh\nwhile [ \"$1\" != -o ]; do shift; done\nout=$2\n{body}\n");
            // A child writes the script: a descriptor opened here could be inherited
            // by another test's spawn and make running the script fail as busy.
            let status = std::process::Command::new("/bin/sh")
                .args(["-c", "printf %s \"$1\" > \"$2\" && chmod 700 \"$2\"", "sh"])
                .arg(script)
                .arg(path)
                .status()
                .unwrap();
            assert!(status.success());
            path.to_owned()
        }

        #[test]
        fn validation_separates_matching_differing_failing_and_unregistered_routes() {
            let scratch = Scratch::new().unwrap();
            let formats = Formats {
                readers: BTreeSet::from(["markdown".to_owned()]),
                writers: BTreeSet::from(["markdown".to_owned()]),
            };
            let route = |to: &str| Route {
                id: "route".into(),
                from: "markdown".into(),
                to: to.into(),
                size: "1mib".into(),
                input: scratch.0.join("input"),
                input_bytes: 1,
                resource: scratch.0.join("media"),
                extra_args: Vec::new(),
                counted: true,
                deviation: None,
            };
            let reference = converter(&scratch.0.join("reference"), "printf same > \"$out\"");
            let validate = |name: &str, body: &str, to: &str| {
                let tools = Tools {
                    config: Config {
                        pandoc: reference.clone(),
                        archive: PathBuf::new(),
                        folioforge: converter(&scratch.0.join(name), body),
                        pdf_engine: None,
                        pdf_tools_dir: None,
                    },
                    home: scratch.0.clone(),
                    work: scratch.0.clone(),
                };
                tools.validate(&route(to), &formats).unwrap().0
            };
            assert_eq!(
                validate("matching", "printf same > \"$out\"", "markdown"),
                Status::Valid
            );
            let differing = validate("differing", "printf other > \"$out\"", "markdown");
            assert!(matches!(differing, Status::Invalid(_)), "{differing:?}");
            // The reference's output is still on disk; it must not count as the
            // candidate's when the candidate writes nothing.
            let silent = validate("silent", "exit 0", "markdown");
            assert!(matches!(silent, Status::Failed(_)), "{silent:?}");
            let failing = validate("failing", "echo quota >&2; exit 1", "markdown");
            assert!(
                matches!(&failing, Status::Failed(reason) if reason.contains("quota")),
                "{failing:?}"
            );
            let unregistered = validate("unregistered", "exit 1", "html");
            assert!(
                matches!(unregistered, Status::NotMeasured(_)),
                "{unregistered:?}"
            );
        }
    }

    #[test]
    fn only_a_valid_route_has_a_ratio() {
        let series = || {
            [200, 100].map(|elapsed_ns| Series {
                cold: Vec::new(),
                repeated: vec![super::Sample {
                    elapsed_ns,
                    max_rss_bytes: elapsed_ns,
                    user_cpu_seconds: 0.0,
                    system_cpu_seconds: 0.0,
                }],
            })
        };
        assert_eq!(ratios(&Status::Valid, &series()), Some((2.0, 0.5)));
        for status in [
            Status::Invalid(String::new()),
            Status::Failed(String::new()),
            Status::NotMeasured(String::new()),
        ] {
            assert_eq!(ratios(&status, &series()), None);
        }
    }

    #[test]
    fn installed_size_counts_archive_files_once_and_ignores_links() {
        let listing = "drwxr-xr-x a/a 0 2026-01-01 00:00 d/\n\
                       -rwxr-xr-x a/a 100 2026-01-01 00:00 d/pandoc\n\
                       lrwxrwxrwx a/a 0 2026-01-01 00:00 d/pandoc-lua -> pandoc\n\
                       -rw-r--r-- a/a 7 2026-01-01 00:00 d/man";
        assert_eq!(listed_file_bytes(listing), Ok(107));
    }

    #[test]
    fn build_settings_that_change_the_candidate_are_named() {
        let variables = [
            "PATH",
            "RUSTFLAGS",
            "CARGO_PROFILE_DEV_DEBUG",
            "CARGO_PROFILE_RELEASE_LTO",
        ];
        assert_eq!(
            build_overrides(variables.map(str::to_owned), []),
            ["CARGO_PROFILE_RELEASE_LTO", "RUSTFLAGS"]
        );
        assert!(
            release_profile(super::WORKSPACE_MANIFEST).contains(&"strip = \"symbols\""),
            "the measured release build must be stripped"
        );
    }

    #[test]
    fn smoke_mode_lowers_the_sample_defaults_only() {
        let parse = |extra: &[&str]| {
            let args: Vec<OsString> = ["--pandoc", "p", "--archive", "a"]
                .iter()
                .chain(extra)
                .map(OsString::from)
                .collect();
            parse_options(&args).map(|options| (options.samples, options.warmups))
        };
        assert_eq!(parse(&[]), Ok((10, 2)));
        assert_eq!(parse(&["--smoke"]), Ok((1, 0)));
        assert!(parse(&["--samples", "0"]).is_err());
        assert!(parse(&["--max-load", "99"]).is_err());
    }
}
