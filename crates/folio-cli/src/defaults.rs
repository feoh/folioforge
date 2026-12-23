use folio_core::model::{Block, Inline};
use folio_formats::ConversionContext;
use folio_formats::MetaValue;
use folio_formats::template::{TemplateContext, TemplateValue};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_METADATA_BYTES: u64 = 1024 * 1024;
const MAX_BYTES: u64 = MAX_METADATA_BYTES;
const MAX_DEPTH: usize = 8;

#[derive(Default)]
pub struct Defaults {
    pub from: Option<String>,
    pub to: Option<String>,
    pub output: Option<PathBuf>,
    pub input: Option<PathBuf>,
    pub standalone: Option<bool>,
    pub wrap: Option<String>,
    pub columns: Option<usize>,
    pub tab_stop: Option<usize>,
    pub preserve_tabs: Option<bool>,
    pub pdf_engine: Option<String>,
    pub template: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub metadata: BTreeMap<String, MetaValue>,
    pub metadata_files: Vec<PathBuf>,
    pub variables: TemplateContext,
    pub in_header: Vec<PathBuf>,
    pub before_body: Vec<PathBuf>,
    pub after_body: Vec<PathBuf>,
    pub resource_paths: Vec<PathBuf>,
}

impl Defaults {
    pub fn load(files: &[PathBuf]) -> Result<Self, String> {
        let mut merged = Self::default();
        let mut stack = Vec::new();
        for path in files {
            load_one(path, &mut merged, &mut stack, 0)?;
        }
        Ok(merged)
    }
}

fn load_one(
    path: &Path,
    merged: &mut Defaults,
    stack: &mut Vec<PathBuf>,
    depth: usize,
) -> Result<(), String> {
    if depth >= MAX_DEPTH {
        return Err(format!("defaults nesting exceeds {MAX_DEPTH} files"));
    }
    let absolute = std::fs::canonicalize(path)
        .map_err(|error| format!("cannot resolve defaults file {}: {error}", path.display()))?;
    if stack.contains(&absolute) {
        return Err(format!("cyclic defaults file: {}", path.display()));
    }
    let mut bytes = Vec::new();
    File::open(&absolute)
        .map_err(|error| format!("cannot open defaults file {}: {error}", path.display()))?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read defaults file {}: {error}", path.display()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("defaults file exceeds the {MAX_BYTES} byte limit"));
    }
    let value: Value = serde_yaml::from_slice(&bytes)
        .map_err(|error| format!("invalid defaults file {}: {error}", path.display()))?;
    let mapping = value.as_mapping().ok_or_else(|| {
        format!(
            "defaults file {} must contain a YAML mapping",
            path.display()
        )
    })?;
    stack.push(absolute.clone());
    let parent = absolute.parent().unwrap_or(Path::new("."));
    if let Some(nested) = mapping.get(Value::String("defaults".into())) {
        for nested_path in string_list(nested, "defaults")? {
            load_one(&resolve_path(parent, nested_path), merged, stack, depth + 1)?;
        }
    }
    apply_mapping(mapping, parent, merged, path)?;
    stack.pop();
    Ok(())
}

fn apply_mapping(
    mapping: &Mapping,
    parent: &Path,
    merged: &mut Defaults,
    source: &Path,
) -> Result<(), String> {
    let supported = [
        "defaults",
        "from",
        "to",
        "output-file",
        "input-files",
        "standalone",
        "wrap",
        "columns",
        "tab-stop",
        "preserve-tabs",
        "pdf-engine",
        "template",
        "data-dir",
        "metadata",
        "metadata-files",
        "variables",
        "include-in-header",
        "include-before-body",
        "include-after-body",
        "resource-path",
    ];
    for key in mapping.keys() {
        let Some(key) = key.as_str() else {
            return Err(format!(
                "defaults file {} has a non-string key",
                source.display()
            ));
        };
        if !supported.contains(&key) {
            return Err(format!(
                "unsupported defaults key {key:?} in {}",
                source.display()
            ));
        }
    }
    assign_string(mapping, "from", &mut merged.from, source)?;
    assign_string(mapping, "to", &mut merged.to, source)?;
    assign_string(mapping, "pdf-engine", &mut merged.pdf_engine, source)?;
    if let Some(value) = mapping.get(Value::String("standalone".into())) {
        merged.standalone = Some(
            value
                .as_bool()
                .ok_or_else(|| invalid(source, "standalone", "a boolean"))?,
        );
    }
    if let Some(value) = mapping.get(Value::String("wrap".into())) {
        merged.wrap = Some(
            value
                .as_str()
                .ok_or_else(|| invalid(source, "wrap", "a string"))?
                .to_owned(),
        );
    }
    if let Some(value) = mapping.get(Value::String("columns".into())) {
        merged.columns = Some(
            value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid(source, "columns", "a positive integer"))?,
        );
    }
    if let Some(value) = mapping.get(Value::String("tab-stop".into())) {
        merged.tab_stop = Some(
            value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid(source, "tab-stop", "a positive integer"))?,
        );
    }
    if let Some(value) = mapping.get(Value::String("preserve-tabs".into())) {
        merged.preserve_tabs = Some(
            value
                .as_bool()
                .ok_or_else(|| invalid(source, "preserve-tabs", "a boolean"))?,
        );
    }
    for (key, field) in [
        ("template", &mut merged.template),
        ("data-dir", &mut merged.data_dir),
    ] {
        if let Some(value) = mapping.get(Value::String(key.into())) {
            let name = value
                .as_str()
                .ok_or_else(|| invalid(source, key, "a path string"))?;
            *field = Some(PathBuf::from(name));
        }
    }
    if let Some(value) = mapping.get(Value::String("output-file".into())) {
        let name = value
            .as_str()
            .ok_or_else(|| invalid(source, "output-file", "a path string"))?;
        merged.output = Some(resolve_path(parent, name));
    }
    if let Some(value) = mapping.get(Value::String("input-files".into())) {
        let files = string_list(value, "input-files")?;
        if files.len() > 1 {
            return Err(format!(
                "multiple input-files are not supported in {}",
                source.display()
            ));
        }
        if let Some(file) = files.first() {
            merged.input = Some(resolve_path(parent, file));
        }
    }
    if let Some(value) = mapping.get(Value::String("resource-path".into())) {
        merged.resource_paths.extend(
            string_list(value, "resource-path")?
                .into_iter()
                .map(|name| resolve_path(parent, name)),
        );
    }
    for (key, target) in [
        ("include-in-header", &mut merged.in_header),
        ("include-before-body", &mut merged.before_body),
        ("include-after-body", &mut merged.after_body),
    ] {
        if let Some(value) = mapping.get(Value::String(key.into())) {
            target.extend(string_list(value, key)?.into_iter().map(PathBuf::from));
        }
    }
    if let Some(value) = mapping.get(Value::String("metadata".into())) {
        let values = value
            .as_mapping()
            .ok_or_else(|| invalid(source, "metadata", "a mapping"))?;
        for (key, value) in values {
            let key = key
                .as_str()
                .ok_or_else(|| invalid(source, "metadata", "string keys"))?;
            merged
                .metadata
                .insert(key.to_owned(), metadata_value(value, source)?);
        }
    }
    if let Some(value) = mapping.get(Value::String("metadata-files".into())) {
        if !value.is_sequence() {
            return Err(invalid(source, "metadata-files", "a list of path strings"));
        }
        merged.metadata_files.extend(
            string_list(value, "metadata-files")?
                .into_iter()
                .map(|name| resolve_path(parent, name)),
        );
    }
    if let Some(value) = mapping.get(Value::String("variables".into())) {
        let values = value
            .as_mapping()
            .ok_or_else(|| invalid(source, "variables", "a mapping"))?;
        for (key, value) in values {
            let key = key
                .as_str()
                .ok_or_else(|| invalid(source, "variables", "string keys"))?;
            merged
                .variables
                .insert(key, variable_value(value, source, 0)?);
        }
    }
    Ok(())
}

fn variable_value(value: &Value, source: &Path, depth: usize) -> Result<TemplateValue, String> {
    if depth > MAX_DEPTH {
        return Err(invalid(source, "variables", "less deeply nested values"));
    }
    Ok(match value {
        Value::Null => TemplateValue::Null,
        Value::Bool(value) => TemplateValue::Bool(*value),
        Value::Sequence(values) => TemplateValue::List(
            values
                .iter()
                .map(|value| variable_value(value, source, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        Value::Mapping(fields) => TemplateValue::Map(
            fields
                .iter()
                .map(|(name, value)| {
                    let name = scalar_string(name)
                        .ok_or_else(|| invalid(source, "variables", "string keys"))?;
                    Ok((name, variable_value(value, source, depth + 1)?))
                })
                .collect::<Result<_, String>>()?,
        ),
        value => scalar_string(value)
            .ok_or_else(|| invalid(source, "variables", "plain values"))?
            .into(),
    })
}

pub fn load_metadata_file(
    path: &Path,
    context: &mut ConversionContext,
) -> Result<BTreeMap<String, MetaValue>, String> {
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| format!("metadata file path has no filename: {}", path.display()))?;
    let (_, bytes) = context
        .read_source_file(base, Path::new(name))
        .map_err(|error| format!("metadata file {}: {error}", path.display()))?;
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Err(format!(
            "metadata file exceeds the {MAX_METADATA_BYTES} byte limit"
        ));
    }
    let value: Value = serde_yaml::from_slice(&bytes)
        .map_err(|error| format!("invalid metadata file {}: {error}", path.display()))?;
    let Some(mapping) = value.as_mapping() else {
        if value.is_null() {
            return Ok(BTreeMap::new());
        }
        return Err(format!("pandoc-yaml-root:{}", path.display()));
    };
    let mut metadata = BTreeMap::new();
    for (key, value) in mapping {
        let key = metadata_map_key(key, path)?;
        metadata.insert(key, metadata_file_value(value, path, 0)?);
    }
    Ok(metadata)
}

fn metadata_file_value(value: &Value, source: &Path, depth: usize) -> Result<MetaValue, String> {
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

fn metadata_map_key(value: &Value, source: &Path) -> Result<String, String> {
    match value {
        Value::String(value) => Ok(value.clone()),
        Value::Bool(value) => Ok(value.to_string()),
        Value::Null => Ok("null".into()),
        Value::Number(value) => Ok(value.to_string()),
        Value::Sequence(_) => Err(format!("pandoc-yaml-key:{}:list", source.display())),
        Value::Mapping(_) => Err(format!("pandoc-yaml-key:{}:mapping", source.display())),
        _ => Err(format!(
            "metadata file {} has an unsupported mapping key",
            source.display()
        )),
    }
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

fn assign_string(
    mapping: &Mapping,
    key: &str,
    target: &mut Option<String>,
    source: &Path,
) -> Result<(), String> {
    if let Some(value) = mapping.get(Value::String(key.into())) {
        *target = Some(
            value
                .as_str()
                .ok_or_else(|| invalid(source, key, "a string"))?
                .to_owned(),
        );
    }
    Ok(())
}

fn string_list(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let values = value
        .as_sequence()
        .map_or_else(|| vec![value], |seq| seq.iter().collect());
    values
        .into_iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("defaults key {key:?} must contain string paths"))
        })
        .collect()
}

fn resolve_path(parent: &Path, path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if path.is_absolute() {
        path.to_owned()
    } else {
        parent.join(path)
    }
}

fn scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(value) => Some(value.to_string()),
        Value::Null => Some(String::new()),
        _ => None,
    }
}

fn metadata_value(value: &Value, source: &Path) -> Result<MetaValue, String> {
    match value {
        Value::Bool(value) => Ok(MetaValue::Bool(*value)),
        Value::Null => Ok(MetaValue::String(String::new())),
        Value::String(value) => Ok(MetaValue::String(value.clone())),
        Value::Number(value) => Ok(MetaValue::String(value.to_string())),
        Value::Sequence(values) => values
            .iter()
            .map(|value| metadata_value(value, source))
            .collect::<Result<Vec<_>, _>>()
            .map(MetaValue::List),
        Value::Mapping(values) => {
            let mut result = BTreeMap::new();
            for (key, value) in values {
                let key = key
                    .as_str()
                    .ok_or_else(|| invalid(source, "metadata", "string mapping keys"))?;
                result.insert(key.to_owned(), metadata_value(value, source)?);
            }
            Ok(MetaValue::Map(result))
        }
        _ => Err(format!(
            "unsupported metadata value in defaults file {}",
            source.display()
        )),
    }
}

fn invalid(source: &Path, key: &str, expected: &str) -> String {
    format!(
        "defaults key {key:?} in {} must be {expected}",
        source.display()
    )
}
