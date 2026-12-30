//! Styles, bibliographies and abbreviations for the `--citeproc` pass.

use crate::failure::{self, Failure};
use crate::read_local_file;
use folio_core::model::{DiagnosticCode, Document, MetaValue};
use folio_core::resource::ConversionContext;
use folio_formats::csl::Abbreviations;
use folio_formats::csl::citeproc::{self, CitationStyle, StyleError};
use folio_formats::markdown::parse_metadata_file;
use folio_formats::registry::{CiteMethod, FormatOptions, FormatRegistry};
use std::collections::HashSet;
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
            Some(style) => {
                let style = style.with_default_extension("csl");
                let bytes = read(&style, data_dir, context, "CSL style")?;
                let text = String::from_utf8(bytes).map_err(|_| {
                    let name = style.path.display();
                    Failure::new(92, format!("CSL style {name} is not valid UTF-8"))
                })?;
                Some(text)
            }
            None => None,
        };
        let style = CitationStyle::parse(style.as_deref()).map_err(|error| {
            let status = match error {
                StyleError::Invalid(_) => 4,
                StyleError::Dependent(_) => 1,
            };
            Failure::new(status, format!("citeproc: {error}"))
        })?;
        let abbreviations = match abbreviations {
            Some(source) => {
                let source = source.with_default_extension("json");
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
        let language = style
            .language(document)
            .map_err(|error| format!("citeproc: {error}"))?;
        let listed = load_bibliographies(&bibliographies, &language, registry, document, context)?;
        let mut result = citeproc::process(document, &style, abbreviations.clone(), &listed);
        for _ in 1..self.citeproc {
            let Ok(first) = result else { break };
            result = citeproc::process(document, &style, abbreviations.clone(), &listed).map(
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

impl Source {
    /// A name with a dot anywhere, also in `./name`, stays as it is.
    fn with_default_extension(mut self, extension: &str) -> Self {
        let name = self.path.to_string_lossy();
        if !name.contains('.') && !failure::is_address(&name) {
            self.path.as_mut_os_string().push(format!(".{extension}"));
        }
        self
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
    let error = match context.find_source_file(&source.path) {
        Ok((_, bytes)) => return Ok(bytes),
        Err(error) => error,
    };
    if source.trusted && source.path.exists() && !source.path.is_dir() {
        return Ok(read_local_file(&source.path, kind)?);
    }
    let name = source.path.file_name();
    let installed = data_dir
        .zip(name)
        .map(|(directory, name)| directory.join("csl").join(name))
        .filter(|path| path.is_file());
    let place = context.resource_base().join(&source.path);
    match installed {
        Some(path) => Ok(read_local_file(&path, kind)?),
        None if error.code == DiagnosticCode::ResourceNotFound
            && (place.is_dir() || !place.exists()) =>
        {
            Err(failure::not_found(&source.path.to_string_lossy()))
        }
        None => Err(format!("{kind} {}: {error}", source.path.display()).into()),
    }
}

/// Pandoc takes only `.bib` and `.json` in capitals too.
fn bibliography_format(path: &Path) -> Result<&'static str, Failure> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("biblatex") => Ok("biblatex"),
        Some(extension) if extension.eq_ignore_ascii_case("bib") => Ok("biblatex"),
        Some("bibtex") => Ok("bibtex"),
        Some(extension) if extension.eq_ignore_ascii_case("json") => Ok("csljson"),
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
    let source = std::str::from_utf8(bytes).map_err(|error| invalid(&error))?;
    let value = parse_metadata_file(source, "markdown", &FormatOptions::default())
        .map_err(|error| invalid(&error))?;
    let references = match value {
        MetaValue::Map(mut fields) => fields.remove("references"),
        value => Some(value),
    };
    Ok(match references {
        Some(MetaValue::List(references)) => references,
        _ => Vec::new(),
    })
}

/// Put the references of the files before those of the document: the last one
/// with an id counts. Returns the places of the references from RIS files, which
/// the bibliography lists even if nothing cites them, as in Pandoc.
fn load_bibliographies(
    sources: &[Source],
    language: &str,
    registry: &FormatRegistry,
    document: &mut Document,
    context: &mut ConversionContext,
) -> Result<HashSet<usize>, Failure> {
    let mut references = Vec::new();
    let mut listed = HashSet::new();
    for source in sources {
        let path = &source.path;
        let bytes = read(source, None, context, "bibliography")?;
        if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        ) {
            references.extend(yaml_references(&bytes, path)?);
            continue;
        }
        let format = bibliography_format(path)?;
        let reader = registry.reader(format).map_err(|error| error.to_string())?;
        let options = FormatOptions {
            bibliography_language: Some(language.to_owned()),
            ..FormatOptions::default()
        };
        let parsed = reader.read(&bytes, &options, context).map_err(|error| {
            let status = match format {
                "csljson" => 25,
                _ if std::str::from_utf8(&bytes).is_err() => 92,
                "ris" => 64,
                _ => 25,
            };
            Failure::new(status, format!("bibliography {}: {error}", path.display()))
        })?;
        let first = references.len();
        if let Some(MetaValue::List(own)) = parsed.metadata.get("references") {
            references.extend(own.iter().cloned());
        }
        if format == "ris" {
            listed.extend(first..references.len());
        }
    }
    if !references.is_empty() {
        if let Some(MetaValue::List(own)) = document.metadata.get("references") {
            references.extend(own.iter().cloned());
        }
        document
            .metadata
            .insert("references".into(), MetaValue::List(references));
    }
    Ok(listed)
}
