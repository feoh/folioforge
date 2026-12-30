//! Defaults files and metadata files.

use crate::failure::{self, Failure};
use crate::options::{Cli, Verbosity, default_data_directory};
use crate::read_local_file;
use crate::repeated_keys::without_repeated_keys;
use folio_formats::MetaValue;
use folio_formats::markdown::parse_metadata_file;
use folio_formats::md::{WholeNumbers, normalize_plain_numbers};
use folio_formats::registry::CiteMethod;
use folio_formats::registry::{FormatOptions, MathMethod};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MAX_METADATA_BYTES: u64 = 1024 * 1024;
/// Files a defaults file can lead to, counting repetitions.
const MAX_FILES: usize = 64;

fn read_bounded(path: &Path, kind: &str) -> Result<Vec<u8>, String> {
    let bytes = read_local_file(path, kind)?;
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Err(format!(
            "{kind} {} exceeds the {MAX_METADATA_BYTES} byte limit",
            path.display()
        ));
    }
    Ok(bytes)
}

/// Apply a defaults file: the settings it makes replace earlier ones, and
/// lists it gives are added to.
pub(crate) fn apply(cli: &mut Cli, name: &str) -> Result<(), Failure> {
    let data_directory = cli.data_directory();
    apply_file(cli, name, data_directory, &mut Vec::new(), &mut 0)
}

/// The file named, else the same name in the `defaults` data directory; both
/// also with the extension `.yaml` when the name has none.
fn find(name: &str, data_directory: Option<PathBuf>) -> PathBuf {
    let mut named = PathBuf::from(name);
    if named.extension().is_none() {
        named.set_extension("yaml");
    }
    let original = PathBuf::from(name);
    let in_data_directory = data_directory.map(|directory| directory.join("defaults").join(&named));
    [Some(named), in_data_directory]
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
        .unwrap_or(original)
}

fn apply_file(
    cli: &mut Cli,
    name: &str,
    data_directory: Option<PathBuf>,
    // Where each file really is, and its name as given.
    parents: &mut Vec<(PathBuf, PathBuf)>,
    files: &mut usize,
) -> Result<(), Failure> {
    let path = find(name, data_directory);
    let bytes = read_bounded(&path, "defaults file")?;
    let identity = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if parents.iter().any(|(parent, _)| *parent == identity) {
        return Err(Failure::new(
            63,
            format!(
                "Error: Circular defaults file reference in '{}'",
                parents.last().map_or(&path, |(_, name)| name).display()
            ),
        ));
    }
    *files += 1;
    if *files > MAX_FILES {
        return Err(Failure::new(63, "too many defaults files"));
    }
    let invalid =
        |message: String| Failure::new(64, format!("Error parsing {}:\n{message}", path.display()));
    let mut text = String::from_utf8(bytes).map_err(|error| invalid(error.to_string()))?;
    // Pandoc reads what starts like JSON as JSON, not as a YAML flow mapping.
    if text.trim_start().starts_with('{') {
        serde_json::from_str::<serde::de::IgnoredAny>(&text)
            .map_err(|error| invalid(error.to_string()))?;
        text = without_repeated_keys(&text);
    }
    let parse = |whole_numbers| {
        let text = normalize_plain_numbers(&text, whole_numbers)?;
        serde_yaml::from_str::<Value>(&text).map_err(|error| error.to_string())
    };
    let Value::Mapping(mut mapping) = parse(WholeNumbers::Short).map_err(invalid)? else {
        return Err(invalid("Expected a mapping".into()));
    };
    // Variables keep all digits of large numbers, metadata does not.
    if let Some(variables) = mapping.get_mut("variables")
        && let Some(values) = parse(WholeNumbers::AllDigits)
            .map_err(invalid)?
            .get_mut("variables")
    {
        *variables = std::mem::take(values);
    }
    parents.push((identity, path.clone()));
    let directory = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .filter(|parent| !parent.is_empty())
        .unwrap_or_else(|| ".".to_owned());
    // Pandoc looks for files that this one names in the data directory that this
    // one sets, whatever the command line says.
    let own_data_directory = match mapping.get("data-dir").and_then(Value::as_str) {
        Some(name) => Some(PathBuf::from(expand(cli, &directory, name))),
        None => default_data_directory(),
    };
    // Files named by this one come first, so that its own settings win.
    for (key, value) in &mapping {
        if key.as_str() == Some("defaults") {
            for name in strings(value).ok_or_else(|| invalid(expected("defaults", "a string")))? {
                let name = expand(cli, &directory, &name);
                apply_file(cli, &name, own_data_directory.clone(), parents, files)?;
            }
        }
    }
    for (key, value) in &mapping {
        let Some(key) = key.as_str() else {
            return Err(invalid("Expected a string key".into()));
        };
        set(cli, key, value, &directory).map_err(|failure| {
            // A style is only looked up once the file is read.
            let is_style = matches!(key, "highlight-style" | "syntax-highlighting")
                && failure.message.starts_with("Unknown");
            if failure.status == 6 && !is_style {
                invalid(failure.message)
            } else {
                failure
            }
        })?;
    }
    parents.pop();
    Ok(())
}

fn expected(key: &str, kind: &str) -> String {
    format!("{key}: expected {kind}")
}

fn mismatch(key: &str, kind: &str) -> Failure {
    failure::option(expected(key, kind))
}

/// A string or a list of strings.
fn strings(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::Sequence(values) => values
            .iter()
            .map(|value| value.as_str().map(str::to_owned))
            .collect(),
        Value::String(value) => Some(vec![value.clone()]),
        _ => None,
    }
}

/// Replace `${.}`, `${USERDATA}` and environment variables in a file name.
fn expand(cli: &mut Cli, directory: &str, name: &str) -> String {
    let mut expanded = String::new();
    let mut rest = name;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        expanded.push_str(&rest[..start]);
        match &rest[start + 2..start + length] {
            "." => expanded.push_str(directory),
            "USERDATA" => {
                if let Some(path) = cli.data_directory() {
                    expanded.push_str(&path.to_string_lossy());
                }
            }
            variable => match std::env::var(variable) {
                Ok(value) => expanded.push_str(&value),
                Err(_) => {
                    expanded.push_str(&rest[start..=start + length]);
                    cli.warnings.push(format!(
                        "Undefined environment variable {variable} in defaults file."
                    ));
                }
            },
        }
        rest = &rest[start + length + 1..];
    }
    expanded + rest
}

const SWITCHES: &[&str] = &[
    "ascii",
    "dump-args",
    "embed-resources",
    "epub-title-page",
    "fail-if-warnings",
    "file-scope",
    "html-q-tags",
    "ignore-args",
    "incremental",
    "link-images",
    "list-tables",
    "listings",
    "no-check-certificate",
    "number-sections",
    "preserve-tabs",
    "reference-links",
    "sandbox",
    "section-divs",
    "self-contained",
    "standalone",
    "strip-comments",
    "trace",
];

const NUMBERS: &[&str] = &[
    "columns",
    "dpi",
    "epub-chapter-level",
    "shift-heading-level-by",
    "slide-level",
    "split-level",
    "tab-stop",
    "toc-depth",
];

/// Keys that take the same single string as the option of the same name.
const STRINGS: &[&str] = &[
    "chunk-template",
    "default-image-extension",
    "email-obfuscation",
    "eol",
    "epub-subdirectory",
    "figure-caption-position",
    "from",
    "highlight-style",
    "id-prefix",
    "markdown-headings",
    "reference-location",
    "syntax-highlighting",
    "table-caption-position",
    "to",
    "top-level-division",
    "track-changes",
    "wrap",
];

/// Keys that take a single file name.
const FILES: &[&str] = &[
    "abbreviations",
    "citation-abbreviations",
    "csl",
    "data-dir",
    "epub-cover-image",
    "epub-metadata",
    "extract-media",
    "log",
    "output",
    "reference-doc",
    "template",
];

/// Keys that take one or more file names, and add to the ones given before.
const FILE_LISTS: &[&str] = &[
    "bibliography",
    "css",
    "include-after-body",
    "include-before-body",
    "include-in-header",
    "metadata-file",
    "syntax-definition",
];

/// Keys that can be null to restore the setting without them.
const NULLABLE: &[&str] = &[
    "abbreviations",
    "citation-abbreviations",
    "csl",
    "epub-cover-image",
    "epub-metadata",
    "extract-media",
    "from",
    "input-files",
    "log",
    "metadata",
    "output",
    "pdf-engine",
    "reference-doc",
    "slide-level",
    "template",
    "title-prefix",
    "to",
];

/// The option that a key stands for when their names differ.
fn option_for(key: &str) -> &str {
    match key {
        "reader" => "from",
        "writer" => "to",
        "output-file" => "output",
        "log-file" => "log",
        "input-file" => "input-files",
        "table-of-contents" => "toc",
        "list-of-figures" => "lof",
        "list-of-tables" => "lot",
        "metadata-files" => "metadata-file",
        "syntax-definitions" => "syntax-definition",
        "html-math-method" => "math-method",
        "identifier-prefix" => "id-prefix",
        "pdf-engine-opts" => "pdf-engine-opt",
        key => key,
    }
}

/// The value on the command line for a longer name that defaults files can use.
fn option_value<'a>(key: &str, value: &'a str) -> &'a str {
    let short = match key {
        "reference-location" => value.strip_prefix("end-of-"),
        "top-level-division" => value.strip_prefix("top-level-"),
        "track-changes" => value.strip_suffix("-changes"),
        "wrap" => value.strip_prefix("wrap-"),
        _ => None,
    };
    short.unwrap_or(value)
}

fn set(cli: &mut Cli, given: &str, value: &Value, directory: &str) -> Result<(), Failure> {
    // These options have a longer name in defaults files.
    let key = match given {
        "id-prefix" | "log" | "output" => "",
        given => option_for(given),
    };
    if value.is_null() && NULLABLE.contains(&key) {
        clear(cli, key);
        return Ok(());
    }
    // Plural names take nothing but a list.
    if matches!(
        given,
        "metadata-files" | "syntax-definitions" | "pdf-engine-opts"
    ) && !value.is_sequence()
    {
        return Err(mismatch(given, "a list"));
    }
    let text = || value.as_str().ok_or_else(|| mismatch(given, "a string"));
    let list = || strings(value).ok_or_else(|| mismatch(given, "strings"));
    if SWITCHES.contains(&key) || matches!(key, "toc" | "lof" | "lot") {
        let on = value
            .as_bool()
            .ok_or_else(|| mismatch(given, "true or false"))?;
        return cli.set_switch(key, on);
    }
    if NUMBERS.contains(&key) {
        let number = whole_number(value).ok_or_else(|| mismatch(given, "a number"))?;
        // Pandoc checks the range of numbers only on the command line.
        let number = match key {
            "columns" | "dpi" => number.clamp(1, i64::from(i32::MAX)),
            "epub-chapter-level" | "split-level" => number.clamp(1, 6),
            "slide-level" => number.clamp(0, 6),
            "tab-stop" if number < 1 => {
                cli.tab_stop = Some(0);
                cli.drop_tabs = number < 0;
                return Ok(());
            }
            "toc-depth" => {
                cli.toc_depth = usize::try_from(number.clamp(0, 6)).ok();
                return Ok(());
            }
            _ => number,
        };
        return cli.set_value(key, &number.to_string());
    }
    if key == "markdown-headings" {
        // Anything but `setext` means the other style.
        let style = if text()? == "setext" { "setext" } else { "atx" };
        return cli.set_value(key, style);
    }
    if key == "pdf-engine" {
        // Only a conversion to PDF looks at the name.
        cli.pdf_engine = Some(text()?.to_owned());
        return Ok(());
    }
    if STRINGS.contains(&key) {
        let value = text()?;
        return cli.set_value(key, option_value(key, value));
    }
    if FILES.contains(&key) {
        let name = expand(cli, directory, text()?);
        return cli.set_value(key, &name);
    }
    if FILE_LISTS.contains(&key) {
        for name in list()? {
            let name = expand(cli, directory, &name);
            cli.set_value(key, &name)?;
        }
        return Ok(());
    }
    match key {
        "defaults" => {}
        "input-files" => {
            if given == "input-files" && !value.is_sequence() {
                return Err(mismatch(given, "a list"));
            }
            let mut inputs = Vec::new();
            for name in list()? {
                inputs.push(expand(cli, directory, &name).into());
            }
            cli.inputs = inputs;
        }
        "title-prefix" => cli.set_value(key, text()?)?,
        // Nothing is fetched, so these are only checked.
        "request-headers" => {
            let is_pair = |header: &Value| strings(header).is_some_and(|pair| pair.len() == 2);
            if !value
                .as_sequence()
                .is_some_and(|all| all.iter().all(is_pair))
            {
                return Err(mismatch(given, "pairs of a name and a value"));
            }
        }
        "resource-path"
        | "epub-fonts"
        | "indented-code-classes"
        | "number-offset"
        | "pdf-engine-opt" => {
            if !value.is_sequence() && key != "pdf-engine-opt" {
                return Err(mismatch(given, "a list"));
            }
            if key == "number-offset" {
                let offsets = value
                    .as_sequence()
                    .into_iter()
                    .flatten()
                    .map(whole_number)
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| mismatch(given, "numbers"))?;
                cli.number_offset = Some(offsets);
                return Ok(());
            }
            let values = list()?;
            let mut paths = Vec::<PathBuf>::new();
            if matches!(key, "resource-path" | "epub-fonts") {
                for name in &values {
                    paths.push(expand(cli, directory, name).into());
                }
            }
            match key {
                "resource-path" => {
                    paths.extend(cli.resource_paths.take().unwrap_or_default());
                    cli.resource_paths = Some(paths);
                }
                "epub-fonts" => cli.book.fonts.extend(paths),
                "indented-code-classes" => cli.indented_code_classes = values,
                "pdf-engine-opt" => {
                    for option in values {
                        cli.set_value(key, &option)?;
                    }
                }
                _ => {}
            }
        }
        "filters" => {
            let filters = value
                .as_sequence()
                .ok_or_else(|| mismatch(given, "a list"))?;
            for filter in filters {
                let name = filter
                    .as_str()
                    .or_else(|| filter.get("path").and_then(Value::as_str))
                    .or_else(|| filter.get("type").and_then(Value::as_str))
                    .ok_or_else(|| mismatch(given, "filter names"))?;
                if name != "citeproc" {
                    return Err(failure::filter(name));
                }
                cli.citations.citeproc += 1;
            }
        }
        "citeproc" => {
            let asked = value
                .as_bool()
                .ok_or_else(|| mismatch(given, "true or false"))?;
            cli.citations.citeproc += usize::from(asked);
        }
        "cite-method" => {
            cli.citations.method = match text()? {
                "citeproc" => None,
                "natbib" => Some(CiteMethod::Natbib),
                "biblatex" => Some(CiteMethod::Biblatex),
                other => {
                    return Err(failure::option(format!(
                        "{given}: Unknown citation method: {other}"
                    )));
                }
            };
        }
        "verbosity" => {
            cli.verbosity = match text()? {
                "INFO" => Verbosity::Info,
                "WARNING" => Verbosity::Warning,
                "ERROR" => Verbosity::Error,
                _ => return Err(mismatch(given, "INFO, WARNING or ERROR")),
            };
        }
        "math-method" => set_math_method(cli, value)?,
        "metadata" => {
            // Pandoc ignores anything else.
            if let Some(fields) = value.as_mapping() {
                cli.metadata.extend(metadata_fields(fields)?);
            }
        }
        "variables" => {
            let values = value
                .as_mapping()
                .ok_or_else(|| mismatch(given, "a mapping"))?;
            for (key, value) in values {
                let key = scalar_key(key).ok_or_else(|| mismatch(given, "scalar keys"))?;
                cli.variables.insert(key, variable_value(value)?);
            }
        }
        _ => {
            return Err(failure::option(format!(
                "{given}: Unknown option \"{given}\""
            )));
        }
    }
    Ok(())
}

fn clear(cli: &mut Cli, key: &str) {
    match key {
        "abbreviations" => cli.abbreviations = None,
        "citation-abbreviations" => cli.citations.abbreviations = None,
        "csl" => cli.citations.csl = None,
        "epub-cover-image" => cli.book.cover_image = None,
        "epub-metadata" => cli.book.metadata = None,
        "extract-media" => cli.extract_media = None,
        "from" => cli.from = None,
        "input-files" => cli.inputs.clear(),
        "log" => cli.log = None,
        "output" => cli.output = None,
        "pdf-engine" => cli.pdf_engine = None,
        "reference-doc" => cli.reference_doc = None,
        "slide-level" => cli.slide_level = None,
        "template" => cli.template = None,
        "title-prefix" => {
            cli.title_prefix = None;
            cli.standalone = true;
        }
        "to" => cli.to = None,
        _ => {}
    }
}

fn set_math_method(cli: &mut Cli, value: &Value) -> Result<(), Failure> {
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    let method = value
        .as_str()
        .or_else(|| field("method"))
        .ok_or_else(|| mismatch("math-method", "a method"))?;
    if value.get("url").is_some_and(|url| !url.is_string()) {
        return Err(mismatch("math-method", "an address"));
    }
    let url = field("url").unwrap_or_default();
    if method == "plain" {
        cli.math_method = Some(MathMethod::Plain);
        return Ok(());
    }
    cli.set_value("math-method", &format!("{method}:{url}"))
}

/// A whole number, which can be written with an exponent.
fn whole_number(value: &Value) -> Option<i64> {
    let whole =
        |number: f64| (number.fract() == 0.0 && number.abs() < 1e15).then_some(number as i64);
    value.as_i64().or_else(|| value.as_f64().and_then(whole))
}

/// The text of a number. Those that Pandoc writes with an exponent are text
/// already, see [`normalize_plain_numbers`].
fn number_text(number: &serde_yaml::Number) -> String {
    match number.as_f64() {
        Some(value) if number.is_f64() && value.fract() == 0.0 && value.abs() < 1e15 => {
            format!("{}", value as i64)
        }
        _ => number.to_string(),
    }
}

/// A template variable, with numbers as their text.
fn variable_value(value: &Value) -> Result<serde_json::Value, Failure> {
    Ok(match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => number_text(number).into(),
        Value::String(value) => value.as_str().into(),
        Value::Sequence(values) => values
            .iter()
            .map(variable_value)
            .collect::<Result<Vec<_>, _>>()?
            .into(),
        Value::Mapping(values) => values
            .iter()
            .map(|(key, value)| {
                let key = scalar_key(key).ok_or_else(|| mismatch("variables", "scalar keys"))?;
                Ok((key, variable_value(value)?))
            })
            .collect::<Result<serde_json::Map<_, _>, Failure>>()?
            .into(),
        Value::Tagged(tagged) => variable_value(&tagged.value)?,
    })
}

/// A string in the metadata of a defaults file as Pandoc takes it: a line end
/// at its end, also with spaces after it, brings two more, and without one the
/// space at its start is dropped. Carriage returns are dropped.
fn metadata_text(text: &str) -> String {
    let ends_line = text.trim_end_matches([' ', '\t']).ends_with('\n');
    let (text, end) = if ends_line {
        (text, "\n\n")
    } else {
        (text.trim_start_matches([' ', '\t', '\n', '\r']), "")
    };
    text.replace('\r', "") + end
}

/// Metadata fields of a defaults file. Pandoc leaves those whose name ends in
/// `_` to other programs.
fn metadata_fields(fields: &serde_yaml::Mapping) -> Result<BTreeMap<String, MetaValue>, Failure> {
    fields
        .iter()
        .filter(|(key, _)| !key.as_str().is_some_and(|key| key.ends_with('_')))
        .map(|(key, value)| {
            let key = scalar_key(key).ok_or_else(|| mismatch("metadata", "scalar keys"))?;
            Ok((key, metadata_value(value)?))
        })
        .collect()
}

/// Metadata of a defaults file, whose strings are not Markdown.
fn metadata_value(value: &Value) -> Result<MetaValue, Failure> {
    Ok(match value {
        Value::Bool(value) => MetaValue::Bool(*value),
        Value::Null => MetaValue::String(String::new()),
        Value::String(value) => MetaValue::String(metadata_text(value)),
        Value::Number(value) => MetaValue::String(number_text(value)),
        Value::Sequence(values) => MetaValue::List(
            values
                .iter()
                .map(metadata_value)
                .collect::<Result<_, _>>()?,
        ),
        Value::Mapping(values) => MetaValue::Map(metadata_fields(values)?),
        Value::Tagged(tagged) => metadata_value(&tagged.value)?,
    })
}

/// Read a metadata file: its own path, else in the `metadata` data directory.
pub(crate) fn load_metadata_file(
    cli: &Cli,
    path: &Path,
    format: &str,
    options: &FormatOptions,
) -> Result<BTreeMap<String, MetaValue>, Failure> {
    let found = std::iter::once(path.to_owned())
        .chain(
            cli.data_directory()
                .map(|directory| directory.join("metadata").join(path)),
        )
        .find(|path| path.exists() && !path.is_dir())
        .ok_or_else(|| {
            Failure::new(
                98,
                format!("Could not find metadata file '{}'", path.display()),
            )
        })?;
    let directory = found
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // A pipe, as in `--metadata-file <(COMMAND)`, is in no directory, and what
    // the shell opened as `/dev/stdin` is no link of the user's.
    let is_open = found == Path::new("/dev/stdin") || found.starts_with("/dev/fd");
    let stays_inside = is_open
        || !found.is_file()
        || std::fs::canonicalize(&found)
            .and_then(|target| Ok(target.starts_with(std::fs::canonicalize(directory)?)))
            .map_err(|error| format!("metadata file {}: {error}", path.display()))?;
    if !stays_inside {
        return Err(format!(
            "metadata file {} resolves outside explicitly allowed roots",
            path.display()
        )
        .into());
    }
    let bytes = read_bounded(&found, "metadata file")?;
    let invalid = |message: String| {
        Failure::new(
            64,
            format!(
                "Error parsing YAML metadata at \"{}\":\n{message}",
                path.display()
            ),
        )
    };
    let source = std::str::from_utf8(&bytes).map_err(|error| invalid(error.to_string()))?;
    let value = parse_metadata_file(source, format, options).map_err(|error| {
        // Pandoc names the place of the key, which is known for the first only.
        let place = if error.message.starts_with("expected a scalar key") {
            format!(" (line 1, column 1):\n{}:1:1: ", path.display())
        } else {
            ":\n".to_owned()
        };
        Failure::new(
            64,
            format!(
                "Error parsing YAML metadata at \"{}\"{place}{error}",
                path.display()
            ),
        )
    })?;
    match value {
        MetaValue::Map(values) => Ok(values),
        MetaValue::String(_) => Ok(BTreeMap::new()),
        _ => Err(Failure::new(
            64,
            format!(
                "Error at \"{}\" (line 1, column 1):\nexpected YAML object",
                path.display()
            ),
        )),
    }
}

/// The text of a mapping key that is not a list or a mapping.
fn scalar_key(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Null => Some("null".into()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}
