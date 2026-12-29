//! Styles, bibliographies and abbreviations for the `--citeproc` pass.

use crate::defaults::{metadata_file_value, metadata_yaml};
use crate::failure::{self, Failure};
use crate::read_local_file;
use folio_core::model::{DiagnosticCode, Document, MetaValue};
use folio_core::resource::ConversionContext;
use folio_formats::csl::{Abbreviations, citeproc};
use folio_formats::registry::{CiteMethod, FormatOptions, FormatRegistry};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct CitationOptions {
    /// How often the citations are processed: once for each time it is asked.
    pub citeproc: usize,
    pub csl: Option<PathBuf>,
    pub bibliographies: Vec<PathBuf>,
    pub abbreviations: Option<PathBuf>,
    pub method: Option<CiteMethod>,
}

/// A file named on the command line may be anywhere. One that the document
/// names has to be in a directory the conversion may read.
struct Source {
    path: PathBuf,
    trusted: bool,
}

impl CitationOptions {
    /// Record the options as metadata, as Pandoc does, and process the
    /// citations when that is asked for. `user_metadata` names the fields that
    /// were set on the command line. Returns warnings.
    pub fn apply(
        &self,
        document: &mut Document,
        user_metadata: &[String],
        registry: &FormatRegistry,
        data_dir: Option<&Path>,
        context: &mut ConversionContext,
    ) -> Result<Vec<String>, Failure> {
        let text = |path: &Path| MetaValue::String(path.to_string_lossy().into_owned());
        for (name, path) in [
            ("csl", &self.csl),
            ("citation-abbreviations", &self.abbreviations),
        ] {
            if let Some(path) = path {
                document.metadata.insert(name.into(), text(path));
            }
        }
        if !self.bibliographies.is_empty() {
            let paths = self.bibliographies.iter().map(|path| text(path)).collect();
            document
                .metadata
                .insert("bibliography".into(), MetaValue::List(paths));
        }
        if self.citeproc == 0 {
            return Ok(Vec::new());
        }
        let sources = |name: &str, set: bool| {
            let trusted = set || user_metadata.iter().any(|field| field == name);
            document
                .metadata
                .get(name)
                .map(paths)
                .unwrap_or_default()
                .into_iter()
                .map(move |path| Source { path, trusted })
                .collect::<Vec<_>>()
        };
        let one = |names: &[&str], set: bool| {
            names
                .iter()
                .find_map(|name| sources(name, set).into_iter().next())
        };
        let style = one(&["csl", "citation-style"], self.csl.is_some());
        let abbreviations = one(&["citation-abbreviations"], self.abbreviations.is_some());
        let bibliographies = sources("bibliography", !self.bibliographies.is_empty());

        let style = match style {
            Some(mut style) => {
                if style.path.extension().is_none() {
                    style.path.set_extension("csl");
                }
                let bytes = read(&style, data_dir, context, "CSL style")?;
                let text = String::from_utf8(bytes).map_err(|_| {
                    format!("CSL style {} is not valid UTF-8", style.path.display())
                })?;
                Some(text)
            }
            None => None,
        };
        let abbreviations = match abbreviations {
            Some(source) => {
                let bytes = read(&source, None, context, "abbreviations file")?;
                Abbreviations::parse(&bytes).map_err(|error| {
                    Failure::new(
                        24,
                        format!("abbreviations file {}: {error}", source.path.display()),
                    )
                })?
            }
            None => Abbreviations::default(),
        };
        let own = document.metadata.get("references").cloned();
        load_bibliographies(&bibliographies, registry, document, context)?;
        let mut result = citeproc::process(document, style.as_deref(), abbreviations.clone());
        for _ in 1..self.citeproc {
            let Ok(first) = result else { break };
            result = citeproc::process(document, style.as_deref(), abbreviations.clone()).map(
                |mut report| {
                    report.warnings.splice(..0, first.warnings);
                    report
                },
            );
        }
        match own {
            Some(own) => document.metadata.insert("references".into(), own),
            None => document.metadata.remove("references"),
        };
        let report = result.map_err(|error| format!("citeproc: {error}"))?;
        Ok(report
            .warnings
            .iter()
            .map(|warning| format!("Citeproc: {warning}"))
            .collect())
    }
}

/// The file names in a metadata value.
fn paths(value: &MetaValue) -> Vec<PathBuf> {
    match value {
        MetaValue::String(text) => vec![PathBuf::from(text)],
        MetaValue::Inlines(inlines) => {
            vec![PathBuf::from(folio_formats::layout::blocks::stringify(
                inlines,
            ))]
        }
        MetaValue::List(values) => values.iter().flat_map(paths).collect(),
        MetaValue::Map(_) | MetaValue::Bool(_) | MetaValue::Blocks(_) => Vec::new(),
    }
}

fn read(
    source: &Source,
    data_dir: Option<&Path>,
    context: &mut ConversionContext,
    kind: &str,
) -> Result<Vec<u8>, Failure> {
    if source.trusted && source.path.is_file() {
        return Ok(read_local_file(&source.path, kind)?);
    }
    let base = context.input_base().to_path_buf();
    let error = match context.read_source_file(&base, &source.path) {
        Ok((_, bytes)) => return Ok(bytes),
        Err(error) => error,
    };
    let name = source.path.file_name();
    let installed = data_dir
        .zip(name)
        .map(|(directory, name)| directory.join("csl").join(name))
        .filter(|path| path.is_file());
    match installed {
        Some(path) => Ok(read_local_file(&path, kind)?),
        None if error.code == DiagnosticCode::ResourceNotFound
            && !base.join(&source.path).exists() =>
        {
            Err(failure::not_found(&source.path.to_string_lossy()))
        }
        None => Err(format!("{kind} {}: {error}", source.path.display()).into()),
    }
}

fn bibliography_format(path: &Path) -> Result<&'static str, Failure> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("bib" | "biblatex") => Ok("biblatex"),
        Some("bibtex") => Ok("bibtex"),
        Some("json") => Ok("csljson"),
        Some("ris") => Ok("ris"),
        _ => Err(Failure::new(
            4,
            format!(
                "unsupported bibliography format for {}; expected .bib, .bibtex, .biblatex, .json, .yaml, .yml, or .ris",
                path.display()
            ),
        )),
    }
}

/// The references of a YAML file, which are metadata: a list, or a mapping
/// with the list under `references`. Only the first YAML document counts.
fn yaml_references(bytes: &[u8], path: &Path) -> Result<Vec<MetaValue>, Failure> {
    let invalid = |error: &dyn std::fmt::Display| {
        Failure::new(
            64,
            format!("bibliography {}: invalid YAML: {error}", path.display()),
        )
    };
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = metadata_yaml(bytes);
    let Some(first) = serde_yaml::Deserializer::from_slice(&text).next() else {
        return Ok(Vec::new());
    };
    let value = <serde_yaml::Value as serde::Deserialize>::deserialize(first)
        .map_err(|error| invalid(&error))?;
    let references = match &value {
        serde_yaml::Value::Mapping(fields) => fields.get("references"),
        value => Some(value),
    };
    match references {
        Some(references @ serde_yaml::Value::Sequence(_)) => {
            match metadata_file_value(references, path, 0) {
                Ok(MetaValue::List(references)) => Ok(references),
                Ok(_) => Ok(Vec::new()),
                Err(error) => Err(invalid(&error)),
            }
        }
        _ => Ok(Vec::new()),
    }
}

fn load_bibliographies(
    sources: &[Source],
    registry: &FormatRegistry,
    document: &mut Document,
    context: &mut ConversionContext,
) -> Result<(), Failure> {
    let mut external_references = Vec::new();
    // Pandoc gives a duplicate key from a later bibliography file precedence.
    // citeproc retains the first item for each id, so visit files in reverse.
    for source in sources.iter().rev() {
        let path = &source.path;
        let bytes = read(source, None, context, "bibliography")?;
        if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        ) {
            external_references.extend(yaml_references(&bytes, path)?);
            continue;
        }
        let format = bibliography_format(path)?;
        let reader = registry.reader(format).map_err(|error| error.to_string())?;
        let options = FormatOptions {
            bibliography: true,
            ..FormatOptions::default()
        };
        let parsed = reader
            .read(&bytes, &options, context)
            .map_err(|error| format!("bibliography {}: {error}", path.display()))?;
        if let Some(MetaValue::List(references)) = parsed.metadata.get("references") {
            external_references.extend(references.iter().cloned());
        }
    }
    if !external_references.is_empty() {
        let mut references = match document.metadata.get("references") {
            Some(MetaValue::List(references)) => references.clone(),
            _ => Vec::new(),
        };
        references.extend(external_references);
        document
            .metadata
            .insert("references".into(), MetaValue::List(references));
    }
    Ok(())
}
