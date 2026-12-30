//! Styles, bibliographies and abbreviations for the `--citeproc` pass.

use crate::failure::{self, Failure};
use crate::{option_file, read_local_file};
use folio_core::media_types;
use folio_core::model::{DiagnosticCode, Document, MetaValue};
use folio_core::named_file::{FetchError, NamedFile};
use folio_core::resource::{ConversionContext, DataUri, MAX_INPUT_BYTES, decode_data_uri};
use folio_formats::csl::Abbreviations;
use folio_formats::csl::citeproc::{self, CitationStyle, StyleError};
use folio_formats::markdown::parse_metadata_file;
use folio_formats::notices::Notice;
use folio_formats::registry::{CiteMethod, FormatOptions, FormatRegistry};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct CitationOptions {
    /// How often the citations are processed: once for each time it is asked.
    pub citeproc: usize,
    pub csl: Option<PathBuf>,
    pub bibliographies: Vec<PathBuf>,
    pub abbreviations: Option<PathBuf>,
    pub method: Option<CiteMethod>,
}

/// What the user is told while the citations are processed.
pub enum Message {
    Started,
    Read(Notice),
    Warning(String),
    Completed(Duration),
}

/// The directories of the user, as they were given.
#[derive(Clone, Copy)]
pub struct Directories<'a> {
    /// Where installed styles are.
    pub data: Option<&'a Path>,
    pub resources: &'a Option<Vec<PathBuf>>,
}

/// Where the files are looked for, and what is said of them.
struct Files<'a> {
    context: &'a mut ConversionContext,
    resource_paths: &'a Option<Vec<PathBuf>>,
    tell: &'a mut dyn FnMut(Message),
    read: Vec<Notice>,
}

impl Files<'_> {
    fn tell_read(&mut self, notice: Notice) {
        (self.tell)(Message::Read(notice.clone()));
        self.read.push(notice);
    }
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
    /// were set on the command line.
    pub fn apply(
        &self,
        document: &mut Document,
        user_metadata: &[String],
        registry: &FormatRegistry,
        directories: Directories,
        context: &mut ConversionContext,
        tell: &mut dyn FnMut(Message),
    ) -> Result<(), Failure> {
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
            return Ok(());
        }
        let mut start = Instant::now();
        tell(Message::Started);
        let mut files = Files {
            context,
            resource_paths: directories.resources,
            tell,
            read: Vec::new(),
        };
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
                let bytes = read(&style, directories.data, &mut files, "CSL style")?.bytes;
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
                let bytes = read(&source, None, &mut files, "abbreviations file")?.bytes;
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
        let listed =
            load_bibliographies(&bibliographies, &language, registry, document, &mut files)?;
        let Files { read, .. } = files;
        let mut result = Ok(());
        for pass in 0..self.citeproc {
            if pass > 0 {
                // Pandoc reads the files each time.
                start = Instant::now();
                tell(Message::Started);
                read.iter()
                    .for_each(|notice| tell(Message::Read(notice.clone())));
            }
            result =
                citeproc::process(document, &style, abbreviations.clone(), &listed).map(|report| {
                    for warning in &report.warnings {
                        tell(Message::Warning(format!("Citeproc: {warning}")));
                    }
                    tell(Message::Completed(start.elapsed()));
                });
            if result.is_err() {
                break;
            }
        }
        match own {
            Some(own) => document.metadata.insert("references".into(), own),
            None => document.metadata.remove("references"),
        };
        result.map_err(|error| format!("citeproc: {error}").into())
    }
}

impl Source {
    /// A name with a dot anywhere, also in `./name`, stays as it is.
    fn with_default_extension(mut self, extension: &str) -> Self {
        let name = self.path.to_string_lossy();
        let is_path = matches!(NamedFile::of_option(&self.path), NamedFile::Path(_));
        if !name.contains('.') && is_path {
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

/// The content of a file, and its type by its address or its name.
struct Content {
    bytes: Vec<u8>,
    media_type: Option<String>,
}

fn read(
    source: &Source,
    data_dir: Option<&Path>,
    files: &mut Files,
    kind: &str,
) -> Result<Content, Failure> {
    let path = match NamedFile::of_option(&source.path) {
        NamedFile::Remote => return Err(failure::remote(&source.path.to_string_lossy())),
        NamedFile::Data(address) => {
            let limit = if source.trusted {
                MAX_INPUT_BYTES
            } else {
                files.context.resource_quotas().max_resource_bytes
            };
            let DataUri { media_type, bytes } = decode_data_uri(&address, limit)
                .map_err(|_| failure::fetch(&source.path, kind, FetchError::TooLarge))?;
            return Ok(Content { bytes, media_type });
        }
        NamedFile::Path(path) => path,
    };
    let local = |bytes| Content {
        bytes,
        media_type: media_types::of_path(&source.path.to_string_lossy()),
    };
    let found = match files.context.find_source_file(&path) {
        Err(_) if source.trusted && path.exists() && !path.is_dir() => {
            Ok(read_local_file(&path, kind)?)
        }
        found => found.map(|(_, bytes)| bytes),
    };
    let error = match found {
        Ok(bytes) => {
            if let Some(notice) = option_file(&source.path, files.resource_paths) {
                files.tell_read(notice);
            }
            return Ok(local(bytes));
        }
        Err(error) => error,
    };
    let installed = data_dir
        .filter(|_| !path.is_absolute())
        .zip(path.file_name())
        .map(|(directory, name)| directory.join("csl").join(name))
        .filter(|path| path.is_file());
    let place = files.context.resource_base().join(&path);
    match installed {
        Some(installed) => {
            let bytes = read_local_file(&installed, kind)?;
            let text = |path: &Path| path.to_string_lossy().into_owned();
            files.tell_read(Notice::File(text(&path), text(&installed)));
            Ok(local(bytes))
        }
        None if error.code == DiagnosticCode::ResourceNotFound
            && (place.is_dir() || !place.exists()) =>
        {
            Err(failure::not_found(&path))
        }
        None => Err(format!("{kind} {}: {error}", source.path.display()).into()),
    }
}

/// The reader for a bibliography, by the suffix of its name or else by its
/// type.
fn bibliography_format(name: &Path, media_type: Option<&str>) -> Result<&'static str, Failure> {
    let extension = name.extension().and_then(|extension| extension.to_str());
    match extension {
        Some("bib" | "biblatex") => return Ok("biblatex"),
        Some("bibtex") => return Ok("bibtex"),
        Some("json") => return Ok("csljson"),
        Some("yaml" | "yml") => return Ok("yaml"),
        Some("ris") => return Ok("ris"),
        _ => {}
    }
    match media_type {
        Some("application/json" | "application/vnd.citationstyles.csl+json") => Ok("csljson"),
        Some("application/x-bibtex") => Ok("biblatex"),
        Some("text/yaml" | "text/x-yaml" | "application/x-yaml") => Ok("yaml"),
        _ => Err(Failure::new(
            4,
            format!(
                "unsupported bibliography format for {}; expected .bib, .bibtex, .biblatex, .json, .yaml, .yml, or .ris",
                name.display()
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
    files: &mut Files,
) -> Result<HashSet<usize>, Failure> {
    let mut references = Vec::new();
    let mut listed = HashSet::new();
    for source in sources {
        let path = &source.path;
        let Content { bytes, media_type } = read(source, None, files, "bibliography")?;
        let format = bibliography_format(path, media_type.as_deref())?;
        if format == "yaml" {
            references.extend(yaml_references(&bytes, path)?);
            continue;
        }
        let reader = registry.reader(format).map_err(|error| error.to_string())?;
        let options = FormatOptions {
            bibliography_language: Some(language.to_owned()),
            ..FormatOptions::default()
        };
        let parsed = reader
            .read(&bytes, &options, files.context)
            .map_err(|error| {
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
