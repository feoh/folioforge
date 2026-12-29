//! Defaults files and metadata files.

use crate::failure::{self, Failure};
use crate::options::{Cli, Verbosity};
use crate::read_local_file;
use folio_core::model::{Block, Inline};
use folio_formats::MetaValue;
use folio_formats::md::normalize_plain_numbers;
use folio_formats::registry::CiteMethod;
use folio_formats::registry::MathMethod;
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MAX_METADATA_BYTES: u64 = 1024 * 1024;
/// Files a defaults file can lead to, counting repetitions.
const MAX_FILES: usize = 64;
const MAX_DEPTH: usize = 64;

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
    apply_file(cli, name, &mut Vec::new(), &mut 0)
}

/// The file named, else the same name in the `defaults` data directory; both
/// also with the extension `.yaml` when the name has none.
fn find(cli: &Cli, name: &str) -> PathBuf {
    let mut named = PathBuf::from(name);
    if named.extension().is_none() {
        named.set_extension("yaml");
    }
    let original = PathBuf::from(name);
    let in_data_directory = cli
        .data_directory()
        .map(|directory| directory.join("defaults").join(&named));
    [Some(named), in_data_directory]
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
        .unwrap_or(original)
}

fn apply_file(
    cli: &mut Cli,
    name: &str,
    parents: &mut Vec<PathBuf>,
    files: &mut usize,
) -> Result<(), Failure> {
    let path = find(cli, name);
    let bytes = read_bounded(&path, "defaults file")?;
    let identity = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if parents.contains(&identity) {
        return Err(Failure::new(
            63,
            format!("Error: Circular defaults file reference in '{name}'"),
        ));
    }
    *files += 1;
    if *files > MAX_FILES {
        return Err(Failure::new(63, "too many defaults files"));
    }
    let invalid =
        |message: String| Failure::new(64, format!("Error parsing {}:\n{message}", path.display()));
    let text = String::from_utf8(bytes).map_err(|error| invalid(error.to_string()))?;
    let value: Value = serde_yaml::from_str(&normalize_plain_numbers(&text))
        .map_err(|error| invalid(error.to_string()))?;
    let Value::Mapping(mapping) = value else {
        return Err(invalid("Expected a mapping".into()));
    };
    parents.push(identity);
    let directory = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .filter(|parent| !parent.is_empty())
        .unwrap_or_else(|| ".".to_owned());
    // Files named by this one come first, so that its own settings win.
    for (key, value) in &mapping {
        if key.as_str() == Some("defaults") {
            for name in strings(value).ok_or_else(|| invalid(expected("defaults", "a string")))? {
                let name = expand(cli, &directory, &name);
                apply_file(cli, &name, parents, files)?;
            }
        }
    }
    for (key, value) in &mapping {
        let Some(key) = key.as_str() else {
            return Err(invalid("Expected a string key".into()));
        };
        // Deprecated names draw a warning only on the command line.
        let warnings = cli.warnings.len();
        let applied = set(cli, key, value, &directory);
        cli.warnings.truncate(warnings);
        applied.map_err(|failure| {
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
fn expand(cli: &Cli, directory: &str, name: &str) -> String {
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
                Err(_) => expanded.push_str(&rest[start..=start + length]),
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
    "pdf-engine",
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
        // Pandoc checks the range of numbers only on the command line. A tab
        // stop below one breaks its readers, so that is still refused.
        let number = match key {
            "columns" | "dpi" => number.clamp(1, i64::from(i32::MAX)),
            "epub-chapter-level" | "split-level" => number.clamp(1, 6),
            "slide-level" => number.clamp(0, 6),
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
            cli.inputs = list()?
                .iter()
                .map(|name| expand(cli, directory, name).into())
                .collect();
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
            let expand_all = || {
                values
                    .iter()
                    .map(|name| expand(cli, directory, name).into())
            };
            match key {
                "resource-path" => {
                    let mut paths = expand_all().collect::<Vec<PathBuf>>();
                    paths.extend(cli.resource_paths.take().unwrap_or_default());
                    cli.resource_paths = Some(paths);
                }
                "epub-fonts" => {
                    let fonts = expand_all().collect::<Vec<PathBuf>>();
                    cli.book.fonts.extend(fonts);
                }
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
            for (key, value) in value.as_mapping().into_iter().flatten() {
                let key = scalar_key(key).ok_or_else(|| mismatch(given, "scalar keys"))?;
                cli.metadata.insert(key, metadata_value(value)?);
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

#[derive(Clone, Copy, PartialEq)]
enum NumberUse {
    Metadata,
    Variable,
}

/// The text that Pandoc makes of a number. In metadata, whole numbers beyond
/// 64 bits are written like fractions.
fn number_text(number: &serde_yaml::Number, usage: NumberUse) -> String {
    if let Some(number) = number.as_i64() {
        return number.to_string();
    }
    if let Some(number) = number.as_u64()
        && usage == NumberUse::Variable
    {
        return number.to_string();
    }
    let number = number.as_f64().unwrap_or(f64::NAN);
    if number.is_nan() {
        return String::new();
    }
    let sign = if number < 0.0 { "-" } else { "" };
    if number.is_infinite() {
        return format!("{}inf", if number < 0.0 { "-" } else { "+" });
    }
    // The shortest digits that give this number: `1.25e-7`.
    let scientific = format!("{:e}", number.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits = mantissa.replace('.', "");
    let exponent = exponent.parse::<i32>().unwrap_or_default();
    if number == 0.0 {
        return "0".into();
    }
    let is_integer = number.fract() == 0.0;
    if is_integer && (usage == NumberUse::Variable || number.abs() < i64::MAX as f64) {
        let length = usize::try_from(exponent).unwrap_or_default() + 1;
        return format!("{sign}{digits:0<length$}");
    }
    if (0.1..1e7).contains(&number.abs()) {
        return number.to_string();
    }
    let point = if mantissa.contains('.') { "" } else { ".0" };
    format!("{sign}{mantissa}{point}e{exponent}")
}

/// A template variable, with numbers as their text.
fn variable_value(value: &Value) -> Result<serde_json::Value, Failure> {
    Ok(match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => number_text(number, NumberUse::Variable).into(),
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

/// Metadata of a defaults file, whose strings are not Markdown.
fn metadata_value(value: &Value) -> Result<MetaValue, Failure> {
    Ok(match value {
        Value::Bool(value) => MetaValue::Bool(*value),
        Value::Null => MetaValue::String(String::new()),
        Value::String(value) => MetaValue::String(value.clone()),
        Value::Number(value) => MetaValue::String(number_text(value, NumberUse::Metadata)),
        Value::Sequence(values) => MetaValue::List(
            values
                .iter()
                .map(metadata_value)
                .collect::<Result<_, _>>()?,
        ),
        Value::Mapping(values) => MetaValue::Map(
            values
                .iter()
                .map(|(key, value)| {
                    let key = scalar_key(key).ok_or_else(|| mismatch("metadata", "scalar keys"))?;
                    Ok((key, metadata_value(value)?))
                })
                .collect::<Result<_, Failure>>()?,
        ),
        Value::Tagged(tagged) => metadata_value(&tagged.value)?,
    })
}

/// Read a metadata file: its own path, else in the `metadata` data directory.
pub(crate) fn load_metadata_file(
    cli: &Cli,
    path: &Path,
) -> Result<BTreeMap<String, MetaValue>, Failure> {
    let found = std::iter::once(path.to_owned())
        .chain(
            cli.data_directory()
                .map(|directory| directory.join("metadata").join(path)),
        )
        .find(|path| path.is_file())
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
    let stays_inside = std::fs::canonicalize(&found)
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
    let value: Value = serde_yaml::from_slice(&bytes).map_err(|error| {
        Failure::new(
            64,
            format!(
                "Error parsing YAML metadata at \"{}\":\n{error}",
                path.display()
            ),
        )
    })?;
    let Some(mapping) = value.as_mapping() else {
        if value.is_null() {
            return Ok(BTreeMap::new());
        }
        return Err(Failure::new(
            64,
            format!(
                "Error at \"{}\" (line 1, column 1):\nexpected YAML object",
                path.display()
            ),
        ));
    };
    let convert = || -> Result<_, String> {
        mapping
            .iter()
            .map(|(key, value)| {
                Ok((
                    metadata_map_key(key, path)?,
                    metadata_file_value(value, path, 0)?,
                ))
            })
            .collect()
    };
    convert().map_err(|message| Failure::new(64, message))
}

pub(crate) fn metadata_file_value(
    value: &Value,
    source: &Path,
    depth: usize,
) -> Result<MetaValue, String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "metadata file nesting exceeds {MAX_DEPTH} levels in {}",
            source.display()
        ));
    }
    match value {
        Value::Bool(value) => Ok(MetaValue::Bool(*value)),
        Value::Null => Ok(MetaValue::String(String::new())),
        Value::String(value) if value.ends_with('\n') => {
            Ok(MetaValue::Blocks(metadata_blocks(value, source)?))
        }
        Value::String(value) => Ok(MetaValue::Inlines(metadata_inlines(value, source)?)),
        Value::Number(value) => Ok(MetaValue::Inlines(metadata_inlines(
            &value.to_string(),
            source,
        )?)),
        Value::Sequence(values) => values
            .iter()
            .map(|value| metadata_file_value(value, source, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(MetaValue::List),
        Value::Mapping(values) => {
            let mut result = BTreeMap::new();
            for (key, value) in values {
                let key = metadata_map_key(key, source)?;
                result.insert(key, metadata_file_value(value, source, depth + 1)?);
            }
            Ok(MetaValue::Map(result))
        }
        Value::Tagged(_) => Err(format!(
            "tagged YAML values are not supported in metadata file {}",
            source.display()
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

fn metadata_map_key(value: &Value, source: &Path) -> Result<String, String> {
    if let Some(key) = scalar_key(value) {
        return Ok(key);
    }
    match value {
        Value::Sequence(_) => Err(complex_key(source, "a list")),
        Value::Mapping(_) => Err(complex_key(source, "a mapping")),
        _ => Err(format!(
            "metadata file {} has an unsupported mapping key",
            source.display()
        )),
    }
}

fn complex_key(source: &Path, kind: &str) -> String {
    let path = source.display();
    format!(
        "Error parsing YAML metadata at \"{path}\" (line 1, column 1):\n{path}:1:1: expected a scalar key, but got {kind}"
    )
}

fn metadata_blocks(value: &str, source: &Path) -> Result<Vec<Block>, String> {
    let options = folio_formats::markdown::MarkdownOptions::default();
    folio_formats::markdown::parse(value, &options)
        .map(|parsed| parsed.document.blocks)
        .map_err(|error| format!("invalid block metadata in {}: {error}", source.display()))
}

fn metadata_inlines(value: &str, source: &Path) -> Result<Vec<Inline>, String> {
    // Prevent paragraph-leading Markdown constructs (for example `---` or
    // `- item`) from being parsed as blocks rather than as metadata inlines.
    const SENTINEL: &str = "FOLIOFORGE-METADATA-SENTINEL";
    let source_text = format!("{SENTINEL} {value}");
    let options = folio_formats::markdown::MarkdownOptions::default();
    let parsed = folio_formats::markdown::parse(&source_text, &options)
        .map_err(|error| format!("invalid inline metadata in {}: {error}", source.display()))?;
    let mut inlines = match parsed.document.blocks.as_slice() {
        [Block::Para(inlines) | Block::Plain(inlines)] => inlines.clone(),
        _ => {
            return Err(format!(
                "metadata scalar must contain inline content in {}",
                source.display()
            ));
        }
    };
    if !matches!(inlines.first(), Some(Inline::Str(text)) if text == SENTINEL) {
        return Err(format!(
            "metadata scalar could not be parsed as inline content in {}",
            source.display()
        ));
    }
    inlines.remove(0);
    if matches!(inlines.first(), Some(Inline::Space)) {
        inlines.remove(0);
    }
    Ok(inlines)
}
