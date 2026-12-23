mod book;
mod defaults;
mod failure;
mod formats;
mod input;
mod media;
mod options;

use failure::Failure;
use folio_core::resource::ResourceQuotas;
use folio_formats::registry::{
    ArtifactSink, BufferedOutput, Direction, FormatOptions, FormatRegistry, MarkupOptions,
    OutputKind, ReadingOptions,
};
use folio_formats::{ConversionContext, ResourceOptions};
use options::{CiteMethod, Cli, LineEnding, Verbosity};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn read_local_file(path: &Path, kind: &str) -> Result<Vec<u8>, String> {
    let mut file = File::open(path)
        .map_err(|error| format!("cannot open {kind} {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {kind} {}: {error}", path.display()))?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!(
            "{kind} {} exceeds the {MAX_INPUT_BYTES}-byte input limit",
            path.display()
        ));
    }
    Ok(bytes)
}

fn load_syntax_definition(
    path: &Path,
) -> Result<folio_formats::highlight::CustomSyntaxDefinition, String> {
    const MAX_BYTES: u64 = 1024 * 1024;
    let metadata = fs::metadata(path).map_err(|error| {
        format!(
            "failed inspecting syntax definition {}: {error}",
            path.display()
        )
    })?;
    if !metadata.is_file() {
        return Err(format!(
            "syntax definition {} is not a regular local file",
            path.display()
        ));
    }
    let file = File::open(path).map_err(|error| {
        format!(
            "failed opening syntax definition {}: {error}",
            path.display()
        )
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            format!(
                "failed reading syntax definition {}: {error}",
                path.display()
            )
        })?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("syntax definition exceeds the 1048576 byte limit".into());
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| "syntax definition must be valid UTF-8".to_owned())?;
    let name = path
        .file_stem()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    folio_formats::highlight::parse_custom_syntax(source, &name)
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn validate_stdout_kind(kind: OutputKind, is_terminal: bool) -> Result<(), String> {
    if kind == OutputKind::Binary && is_terminal {
        Err("refusing to write binary output to a terminal".into())
    } else {
        Ok(())
    }
}

fn bibliography_format(path: &Path) -> Result<&'static str, String> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("bib" | "bibtex") => Ok("bibtex"),
        Some("biblatex") => Ok("biblatex"),
        Some("json" | "yaml" | "yml") => Ok("csljson"),
        Some("ris") => Ok("ris"),
        _ => Err(format!(
            "unsupported bibliography format for {}; expected .bib, .bibtex, .biblatex, .json, .yaml, .yml, or .ris",
            path.display()
        )),
    }
}

fn load_bibliographies(
    paths: &[PathBuf],
    registry: &FormatRegistry,
    document: &mut folio_core::model::Document,
    context: &mut ConversionContext,
) -> Result<(), String> {
    use folio_formats::MetaValue;

    let base = context.input_base().to_path_buf();
    let mut external_references = Vec::new();
    // Pandoc gives a duplicate key from a later bibliography file precedence.
    // citeproc retains the first item for each id, so visit files in reverse.
    for path in paths.iter().rev() {
        let format = bibliography_format(path)?;
        let (resolved, bytes) = context
            .read_source_file(&base, path)
            .map_err(|error| format!("bibliography {}: {error}", path.display()))?;
        let normalized_bytes = if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        ) {
            let value: serde_json::Value = serde_yaml::from_slice(&bytes).map_err(|error| {
                format!("bibliography {}: invalid YAML: {error}", resolved.display())
            })?;
            serde_json::to_vec(&value).map_err(|error| {
                format!(
                    "bibliography {}: invalid CSL YAML: {error}",
                    resolved.display()
                )
            })?
        } else {
            bytes
        };
        let reader = registry.reader(format).map_err(|error| error.to_string())?;
        let parsed = reader
            .read(&normalized_bytes, &FormatOptions::default(), context)
            .map_err(|error| format!("bibliography {}: {error}", resolved.display()))?;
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

struct StagedOutputSink {
    destination: PathBuf,
    staging_dir: PathBuf,
    main_path: PathBuf,
    main_file: Option<File>,
    named: std::collections::BTreeSet<String>,
    archive: bool,
    committed: bool,
}

impl StagedOutputSink {
    fn new(path: &Path, format: &str) -> Result<Self, String> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_name()
            .ok_or_else(|| format!("invalid output path {}", path.display()))?;
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        for _ in 0..100 {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let mut temp_name = name.to_os_string();
            temp_name.push(format!(
                ".folioforge.{}.{}.tmpdir",
                std::process::id(),
                sequence
            ));
            let staging_dir = parent.join(temp_name);
            match fs::create_dir(&staging_dir) {
                Ok(()) => {
                    let main_path = staging_dir.join(format!("index.{format}"));
                    let main_file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&main_path)
                        .map_err(|error| {
                            let _ = fs::remove_dir_all(&staging_dir);
                            format!("cannot create staged output: {error}")
                        })?;
                    return Ok(Self {
                        destination: path.to_owned(),
                        staging_dir,
                        main_path,
                        main_file: Some(main_file),
                        named: std::collections::BTreeSet::new(),
                        archive: path
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
                        committed: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot stage output beside {}: {error}",
                        path.display()
                    ));
                }
            }
        }
        Err("could not allocate a temporary output directory".to_owned())
    }

    fn commit(mut self) -> Result<(), String> {
        self.main_file
            .as_mut()
            .expect("uncommitted output owns a file")
            .flush()
            .map_err(|error| format!("failed writing output: {error}"))?;
        drop(self.main_file.take());
        if self.named.is_empty() {
            fs::rename(&self.main_path, &self.destination).map_err(|error| {
                format!(
                    "cannot install output {}: {error}",
                    self.destination.display()
                )
            })?;
            self.committed = true;
            let _ = fs::remove_dir(&self.staging_dir);
        } else if self.archive {
            let archive_path = self.staging_dir.join("bundle.zip");
            let archive = File::create(&archive_path)
                .map_err(|error| format!("cannot create staged bundle archive: {error}"))?;
            let mut zip = zip::ZipWriter::new(archive);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            let mut entries = vec![(
                format!(
                    "index.{}",
                    self.main_path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or("bin")
                ),
                self.main_path.clone(),
            )];
            entries.extend(
                self.named
                    .iter()
                    .map(|name| (name.clone(), self.staging_dir.join(name))),
            );
            for (name, path) in entries {
                zip.start_file(name, options)
                    .map_err(|error| format!("cannot package bundle entry: {error}"))?;
                let mut file = File::open(path)
                    .map_err(|error| format!("cannot read staged bundle entry: {error}"))?;
                io::copy(&mut file, &mut zip)
                    .map_err(|error| format!("cannot package bundle entry: {error}"))?;
            }
            zip.finish()
                .map_err(|error| format!("cannot finish bundle archive: {error}"))?;
            if fs::symlink_metadata(&self.destination).is_ok() {
                return Err(format!(
                    "bundle destination already exists: {}",
                    self.destination.display()
                ));
            }
            fs::hard_link(&archive_path, &self.destination).map_err(|error| {
                format!(
                    "cannot install bundle archive {}: {error}",
                    self.destination.display()
                )
            })?;
            let _ = fs::remove_dir_all(&self.staging_dir);
        } else {
            if fs::symlink_metadata(&self.destination).is_ok() {
                return Err(format!(
                    "bundle destination already exists: {}",
                    self.destination.display()
                ));
            }
            fs::rename(&self.staging_dir, &self.destination).map_err(|error| {
                format!(
                    "cannot install bundle {}: {error}",
                    self.destination.display()
                )
            })?;
        }
        self.committed = true;
        Ok(())
    }
}

impl ArtifactSink for StagedOutputSink {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.main_file
            .as_mut()
            .expect("uncommitted output owns a file")
            .write_all(bytes)
    }

    fn write_named(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let relative = Path::new(name);
        if name.is_empty()
            || name.contains('\\')
            || (name.as_bytes().get(1) == Some(&b':')
                && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
            || relative.is_absolute()
            || relative
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsafe named artifact path {name:?}"),
            ));
        }
        if !self.named.insert(name.to_owned()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("duplicate named artifact {name:?}"),
            ));
        }
        let destination = self.staging_dir.join(relative);
        let mut cursor = self.staging_dir.clone();
        for component in relative.parent().unwrap_or(Path::new("")).components() {
            cursor.push(component);
            match fs::symlink_metadata(&cursor) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("named artifact path traverses a non-directory: {name:?}"),
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&cursor)?;
                }
                Err(error) => return Err(error),
            }
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        file.write_all(bytes)
    }
}

impl Drop for StagedOutputSink {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_dir_all(&self.staging_dir);
        }
    }
}

fn is_zip(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

/// Unpack an archive into a new directory that appears when it is complete.
fn install_archive(archive: &[u8], path: &Path) -> Result<(), String> {
    let unreadable = |error: zip::result::ZipError| format!("cannot unpack pages: {error}");
    let mut archive = zip::ZipArchive::new(io::Cursor::new(archive)).map_err(unreadable)?;
    let mut sink = StagedOutputSink::new(path, "html")?;
    for index in 0..archive.len() {
        let mut member = archive.by_index(index).map_err(unreadable)?;
        let name = member.name().to_owned();
        let mut bytes = Vec::new();
        member
            .read_to_end(&mut bytes)
            .and_then(|_| match name.as_str() {
                "index.html" => sink.write_main(&bytes),
                _ => sink.write_named(&name, &bytes),
            })
            .map_err(|error| format!("cannot write {name}: {error}"))?;
    }
    sink.commit()
}

struct StdoutSink<W>(W);

impl<W: Write> ArtifactSink for StdoutSink<W> {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    fn write_named(&mut self, name: &str, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("named artifact {name:?} cannot be written to stdout"),
        ))
    }
}

/// Print a warning unless `--quiet` was given.
fn report(verbosity: Verbosity, warning: &str) {
    if verbosity >= Verbosity::Warning {
        eprintln!("folioforge: warning: {warning}");
    }
}

/// What to do with the warnings of a conversion.
struct MessageOptions {
    verbosity: Verbosity,
    fail_if_warnings: bool,
    log: Option<PathBuf>,
}

/// Convert as the arguments ask.
fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Failure> {
    let mut cli = options::parse_args(args)?;
    let registry = FormatRegistry::builtins();
    if let Some(direction) = cli.list {
        for name in registry.names(direction) {
            println!("{name}");
        }
        return Ok(());
    }
    if cli.dump_args {
        println!(
            "{}",
            cli.output.as_deref().unwrap_or(Path::new("-")).display()
        );
        if cli.inputs.is_empty() {
            println!("-");
        }
        for input in &cli.inputs {
            println!("{}", input.display());
        }
        return Ok(());
    }
    for warning in std::mem::take(&mut cli.warnings) {
        report(cli.verbosity, &warning);
    }
    let mut warnings = Vec::new();
    let mut from = formats::resolve(
        cli.from.as_deref(),
        &cli.inputs,
        Direction::Input,
        &registry,
        &mut warnings,
    )?;
    let mut to = formats::resolve(
        cli.to.as_deref(),
        cli.output.as_slice(),
        Direction::Output,
        &registry,
        &mut warnings,
    )?;
    for warning in &warnings {
        report(cli.verbosity, warning);
    }
    // Pandoc's readerStandalone also follows -s (txt2tags reads its header).
    // Packages are complete documents, so readers treat the input as one too.
    from.1.standalone = cli.standalone
        || matches!(
            to.0.as_str(),
            "docx" | "odt" | "pptx" | "pdf" | "epub" | "epub2" | "epub3" | "chunkedhtml"
        );
    from.1.preserve_tabs = cli.preserve_tabs;
    from.1.tab_stop = cli.tab_stop;
    to.1.standalone = cli.standalone;
    to.1.slide_level = cli.slide_level;
    to.1.math_method = cli.math_method.clone();
    if let Some(highlighting) = cli.syntax_highlighting.take() {
        to.1.syntax_highlighting = highlighting;
    }
    to.1.syntax_definition = cli
        .syntax_definition
        .iter()
        .map(|path| load_syntax_definition(path))
        .collect::<Result<Vec<_>, _>>()?;
    to.1.table_of_contents = cli.table_of_contents;
    if let Some(depth) = cli.toc_depth {
        to.1.toc_depth = depth;
    }
    to.1.pdf_engine = cli.pdf_engine.take();
    if let Some(wrap) = cli.wrap {
        to.1.wrap = wrap;
    }
    if let Some(columns) = cli.columns {
        to.1.columns = columns;
    }
    let messages = MessageOptions {
        verbosity: cli.verbosity,
        fail_if_warnings: cli.fail_if_warnings,
        log: cli.log.take(),
    };
    if let Some(option) = unimplemented_option(&cli, &to.0) {
        return Err(format!("{option} is not implemented for {} output yet", to.0).into());
    }
    if cli.citeproc && cli.csl.is_none() {
        return Err("--citeproc requires --csl FILE".to_owned().into());
    }
    let mut metadata = BTreeMap::new();
    for path in &cli.metadata_files {
        metadata.extend(defaults::load_metadata_file(&cli, path)?);
    }
    let template_requested = cli.standalone
        || cli.template.is_some()
        || cli.data_dir.is_some()
        || !cli.variables.is_empty()
        || !cli.include_before_body.is_empty()
        || !cli.include_after_body.is_empty()
        || cli.language.is_some();
    let no_custom_template_inputs = cli.template.is_none()
        && cli.data_dir.is_none()
        && cli.variables.is_empty()
        && cli.include_before_body.is_empty()
        && cli.include_after_body.is_empty()
        && cli.language.is_none();
    let xwiki_standalone = to.0 == "xwiki" && cli.standalone && no_custom_template_inputs;
    let opml_standalone = to.0 == "opml" && cli.standalone && no_custom_template_inputs;
    let docbook_standalone = matches!(to.0.as_str(), "docbook" | "docbook4" | "docbook5")
        && cli.standalone
        && no_custom_template_inputs;
    let html_standalone = matches!(to.0.as_str(), "html" | "html4" | "html5")
        && cli.standalone
        && no_custom_template_inputs;
    let ms_standalone = to.0 == "ms" && cli.standalone && no_custom_template_inputs;
    let csljson_standalone = to.0 == "csljson" && cli.standalone && no_custom_template_inputs;
    let bibliography_standalone = matches!(to.0.as_str(), "bibtex" | "biblatex")
        && cli.standalone
        && no_custom_template_inputs;
    let rtf_standalone = to.0 == "rtf" && cli.standalone && no_custom_template_inputs;
    let muse_standalone = to.0 == "muse" && cli.standalone && no_custom_template_inputs;
    let t2t_standalone = to.0 == "t2t" && cli.standalone && no_custom_template_inputs;
    let json_standalone = to.0 == "json" && cli.standalone && no_custom_template_inputs;
    let native_standalone = to.0 == "native" && cli.standalone && no_custom_template_inputs;
    let xml_standalone = to.0 == "xml" && cli.standalone && no_custom_template_inputs;
    let icml_standalone = to.0 == "icml" && cli.standalone && no_custom_template_inputs;
    let latex_standalone = to.0 == "latex" && cli.standalone && no_custom_template_inputs;
    let jats_standalone = matches!(
        to.0.as_str(),
        "jats" | "jats_archiving" | "jats_articleauthoring" | "jats_publishing"
    ) && cli.standalone
        && no_custom_template_inputs;
    let markdown_standalone = matches!(to.0.as_str(), "markdown" | "markdown_mmd")
        && cli.standalone
        && cli.template.is_none()
        && cli.data_dir.is_none()
        && cli.variables.is_empty()
        && cli.include_before_body.is_empty()
        && cli.include_after_body.is_empty()
        && cli.language.is_none();
    // These accept text to include but build the surrounding document
    // themselves instead of from a template.
    let assembled_package = matches!(
        to.0.as_str(),
        "opendocument" | "odt" | "fodt" | "epub" | "epub2" | "epub3"
    ) && cli.template.is_none()
        && cli.data_dir.is_none()
        && (cli.variables.is_empty() || to.0.starts_with("epub"))
        && cli.language.is_none();
    if template_requested
        && !assembled_package
        && !matches!(
            to.0.as_str(),
            "plain"
                | "ansi"
                | "man"
                | "texinfo"
                | "rst"
                | "haddock"
                | "asciidoc"
                | "asciidoc_legacy"
                | "asciidoctor"
                | "chunkedhtml"
        )
        && !xwiki_standalone
        && !opml_standalone
        && !docbook_standalone
        && !html_standalone
        && !ms_standalone
        && !csljson_standalone
        && !bibliography_standalone
        && !rtf_standalone
        && !muse_standalone
        && !t2t_standalone
        && !json_standalone
        && !native_standalone
        && !xml_standalone
        && !icml_standalone
        && !latex_standalone
        && !jats_standalone
        && !markdown_standalone
    {
        return Err(format!(
            "template options are not supported by output format {:?}",
            to.0
        )
        .into());
    }
    to.1.template.template = cli.template;
    to.1.template.data_dir = cli.data_dir;
    to.1.template.metadata = cli
        .metadata
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    to.1.template.variables = cli
        .variables
        .iter()
        .map(|(key, value)| (key.clone(), variable_text(value)))
        .collect();
    to.1.template.before_body = cli.include_before_body;
    to.1.template.after_body = cli.include_after_body;
    to.1.template.language = cli.language;

    // Project the CLI's shared format syntax onto direction-specific adapter
    // settings, while keeping template context in its own pass-owned type.
    let reference_doc = cli
        .reference_doc
        .as_deref()
        .filter(|_| matches!(to.0.as_str(), "odt" | "fodt" | "docx" | "pptx"))
        .map(|path| {
            if !path.is_file() {
                return Err(failure::not_found(&path.to_string_lossy()));
            }
            Ok(read_local_file(path, "reference document")?)
        })
        .transpose()?;
    let reader_options = from.1.reader_options();
    let writer_options = to.1.writer_options();
    let mut pass_options = to.1.pass_options();
    pass_options.shift_heading_level_by = cli.shift_heading_level_by.unwrap_or_default();
    let mut reader_adapter_options = FormatOptions::from(reader_options);
    reader_adapter_options.track_changes = cli.track_changes;
    reader_adapter_options.ipynb_output = cli.ipynb_output.unwrap_or_default();
    reader_adapter_options.ipynb_target_format = Some(to.0.clone());
    reader_adapter_options.reading = ReadingOptions {
        default_image_extension: cli.default_image_extension,
        indented_code_classes: cli.indented_code_classes,
        abbreviations: cli
            .abbreviations
            .as_deref()
            .map(|path| {
                let bytes = read_local_file(path, "abbreviations")?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| format!("abbreviations {} are not UTF-8", path.display()))?;
                Ok::<_, String>(
                    text.lines()
                        .map(str::trim_end)
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .transpose()?,
        strip_comments: cli.strip_comments,
    };
    let mut writer_adapter_options = FormatOptions::from(writer_options);
    writer_adapter_options.pdf_engine_options = cli.pdf_engine_options.clone();
    writer_adapter_options.number_sections = cli.number_sections;
    writer_adapter_options.number_offset = cli.number_offset.clone().unwrap_or_default();
    writer_adapter_options.section_divs = cli.section_divs;
    writer_adapter_options.top_level_division = cli.top_level_division;
    writer_adapter_options.incremental = cli.incremental.then_some(true);
    writer_adapter_options.list_of_figures = cli.list_of_figures;
    writer_adapter_options.list_of_tables = cli.list_of_tables;
    writer_adapter_options.markup = MarkupOptions {
        ascii: cli.ascii,
        reference_links: cli.reference_links,
        reference_location: cli.reference_location,
        figure_caption_position: cli.figure_caption_position,
        table_caption_position: cli.table_caption_position,
        setext_headings: cli.setext_headings,
        list_tables: cli.list_tables,
        dpi: cli.dpi.unwrap_or(96),
        link_images: cli.link_images,
    };
    writer_adapter_options.project_highlighting(&to.0);
    writer_adapter_options
        .project_section_options(&to.0)
        .map_err(|option| format!("{option} is not implemented for {} output yet", to.0))?;
    writer_adapter_options.template = pass_options.template;
    writer_adapter_options.reference_doc = reference_doc;
    writer_adapter_options.book = cli.book.load(&to.0)?;

    let source_base = input::directory(cli.inputs.first().map(PathBuf::as_path))?;
    let current_directory = env::current_dir()
        .map_err(|error| format!("cannot determine current directory: {error}"))?;
    let search_paths = cli
        .resource_paths
        .unwrap_or_default()
        .into_iter()
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: source_base.clone(),
        allowed_roots: [source_base, current_directory.clone()]
            .into_iter()
            .chain(search_paths.iter().cloned())
            .collect(),
        search_paths,
        quotas: ResourceQuotas::default(),
        source: cli
            .inputs
            .first()
            .map(|path| path.to_string_lossy().into_owned()),
    })
    .and_then(|context| context.with_resource_base(&current_directory))
    .map_err(|error| error.to_string())?;
    if cli.sandbox {
        context.deny_local_files();
    }
    let mut document = input::read(
        &registry,
        &from.0,
        &cli.inputs,
        cli.file_scope,
        &reader_adapter_options,
        &mut context,
    )?;
    for (key, value) in metadata {
        document.metadata.entry(key).or_insert(value);
    }
    document.metadata.extend(cli.metadata);
    if let Some(style_path) = cli.csl.as_deref().filter(|_| cli.citeproc) {
        load_bibliographies(&cli.bibliographies, &registry, &mut document, &mut context)?;
        let style = fs::read_to_string(style_path).map_err(|error| {
            format!("failed reading CSL style {}: {error}", style_path.display())
        })?;
        let report = folio_formats::csl::citeproc::process(&mut document, &style)
            .map_err(|error| format!("citeproc: {error}"))?;
        warnings.extend(report.warnings.iter().map(ToString::to_string));
        for warning in report.warnings {
            eprintln!("folioforge: warning: {warning}");
        }
    }
    if pass_options.shift_heading_level_by != 0 {
        document = folio_formats::passes::shift_header_levels(
            &document,
            pass_options.shift_heading_level_by,
        );
    }
    if let Some(dpi) = cli.dpi {
        folio_formats::walk::apply_dpi(&mut document, &to.0, dpi);
    }
    let extracted = cli
        .extract_media
        .as_deref()
        .map(|target| media::extract(&mut document, &mut context, target, has_media(&from.0)))
        .transpose()?;
    let diagnostics = context.validate_document(&document);
    if !diagnostics.is_empty() {
        return Err(diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            .into());
    }
    let writer = registry.writer(&to.0).map_err(|error| error.to_string())?;
    let output_kind = registry
        .output_kind(&to.0)
        .map_err(|error| error.to_string())?;
    let destination = cli.output.as_deref().filter(|path| path.as_os_str() != "-");
    if destination.is_none() {
        validate_stdout_kind(output_kind, io::stdout().is_terminal())
            .map_err(|error| format!("{error}: {}", to.0))?;
    }
    let embed_resources = cli.embed_resources && html_page(&to.0);
    let escape_characters = cli.ascii && folio_formats::ascii::has_character_references(&to.0);
    let rewrite_text = escape_characters
        || embed_resources
        || (cli.line_ending == LineEnding::CrLf && output_kind == OutputKind::Text);
    let unpack = destination.filter(|path| to.0 == "chunkedhtml" && !is_zip(path));
    if rewrite_text || unpack.is_some() || messages.fail_if_warnings {
        let mut buffer = BufferedOutput::default();
        writer
            .write(
                &document,
                &writer_adapter_options,
                &mut context,
                &mut buffer,
            )
            .map_err(|error| error.to_string())?;
        if rewrite_text {
            let mut text = String::from_utf8(buffer.main)
                .map_err(|_| format!("{} output is not UTF-8", to.0))?;
            if escape_characters {
                text = folio_formats::ascii::character_references(&text);
            }
            if embed_resources {
                text = folio_formats::html::embed_resources(&text, &document, &mut context)?;
            }
            if cli.line_ending == LineEnding::CrLf {
                text = text.replace('\n', "\r\n");
            }
            buffer.main = text.into_bytes();
        }
        finish_warnings(&mut context, &mut warnings, &messages)?;
        if let Some(path) = unpack {
            install_archive(&buffer.main, path)?;
        } else {
            deliver(destination, &to.0, |sink| {
                sink.write_main(&buffer.main)?;
                buffer
                    .named
                    .iter()
                    .try_for_each(|(name, bytes)| sink.write_named(name, bytes))
            })?;
        }
    } else {
        deliver(destination, &to.0, |sink| {
            writer
                .write(&document, &writer_adapter_options, &mut context, sink)
                .map_err(io::Error::other)
        })?;
        finish_warnings(&mut context, &mut warnings, &messages)?;
    }
    if let Some(extracted) = extracted {
        extracted.keep();
    }
    Ok(())
}

/// Readers of formats that contain their images.
fn has_media(reader: &str) -> bool {
    matches!(
        reader,
        "docx" | "epub" | "fb2" | "fodt" | "ipynb" | "odt" | "pptx" | "rtf"
    )
}

/// Writers whose output is one HTML page.
fn html_page(writer: &str) -> bool {
    matches!(
        writer,
        "html" | "html4" | "html5" | "dzslides" | "revealjs" | "s5" | "slideous" | "slidy"
    )
}

/// The first option given that Pandoc honors for this writer and Folioforge
/// does not yet.
fn unimplemented_option(cli: &Cli, writer: &str) -> Option<&'static str> {
    let html = html_page(writer) || matches!(writer, "chunkedhtml");
    let epub = matches!(writer, "epub" | "epub2" | "epub3");
    let latex = matches!(writer, "latex" | "beamer" | "pdf");
    let markdown = writer.starts_with("markdown")
        || matches!(writer, "commonmark" | "commonmark_x" | "gfm" | "markua");
    let xml = writer.starts_with("docbook") || writer.starts_with("jats") || writer == "tei";
    [
        (
            "--natbib/--biblatex",
            latex && cli.cite_method != CiteMethod::Citeproc,
        ),
        (
            "--id-prefix",
            !cli.identifier_prefix.is_empty() && (html || epub || xml || markdown),
        ),
        ("--html-q-tags", cli.html_q_tags && (html || epub)),
        (
            "--email-obfuscation",
            html && cli
                .email_obfuscation
                .as_deref()
                .is_some_and(|method| method != "none"),
        ),
        (
            "--title-prefix",
            cli.title_prefix.is_some() && (html || epub),
        ),
        ("--include-in-header", !cli.include_in_header.is_empty()),
        (
            "--css",
            html_page(writer) && cli.standalone && !cli.book.stylesheets.is_empty(),
        ),
    ]
    .into_iter()
    .find(|(_, requested)| *requested)
    .map(|(option, _)| option)
}

/// Send what `write` produces to a file that appears when it is complete, or
/// to standard output.
fn deliver(
    destination: Option<&Path>,
    format: &str,
    write: impl FnOnce(&mut dyn ArtifactSink) -> io::Result<()>,
) -> Result<(), String> {
    let Some(path) = destination else {
        return write(&mut StdoutSink(io::stdout().lock()))
            .map_err(|error| format!("failed writing stdout: {error}"));
    };
    let mut sink = StagedOutputSink::new(path, format)?;
    write(&mut sink).map_err(|error| error.to_string())?;
    sink.commit()
}

/// Print the warnings of the conversion, log them, and stop if they are to
/// count as failures.
fn finish_warnings(
    context: &mut ConversionContext,
    warnings: &mut Vec<String>,
    options: &MessageOptions,
) -> Result<(), Failure> {
    for warning in context.take_warnings() {
        let warning = warning.to_string();
        report(options.verbosity, &warning);
        warnings.push(warning);
    }
    if let Some(path) = &options.log {
        let messages = warnings
            .iter()
            .map(|warning| serde_json::json!({ "verbosity": "WARNING", "pretty": warning }))
            .collect::<Vec<_>>();
        fs::write(path, serde_json::Value::from(messages).to_string())
            .map_err(|error| format!("cannot write log {}: {error}", path.display()))?;
    }
    if options.fail_if_warnings && !warnings.is_empty() {
        return Err(Failure::new(3, "Failing because there were warnings."));
    }
    Ok(())
}

/// A template variable as the text it prints as.
fn variable_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(values) => values.iter().map(variable_text).collect(),
        serde_json::Value::Object(_) => "true".to_owned(),
        value => value.to_string(),
    }
}

/// Readers and writers recurse once per nesting level, up to the 512-level quota, and
/// an unoptimized build uses several kilobytes of stack per level. Linux and macOS give
/// the main thread 8 MiB but Windows gives it 1 MiB, so every conversion runs on a thread
/// of this size instead of whatever the platform happens to provide.
const CONVERSION_STACK_BYTES: usize = 8 * 1024 * 1024;

fn main() {
    let conversion = std::thread::Builder::new()
        .name("conversion".into())
        .stack_size(CONVERSION_STACK_BYTES)
        .spawn(|| run(env::args_os().skip(1)))
        .expect("the conversion thread starts");
    match conversion.join() {
        Ok(Ok(())) => {}
        Ok(Err(failure)) => {
            eprintln!("folioforge: {}", failure.message);
            if failure.suggest_help {
                eprintln!("Try folioforge --help for more information.");
            }
            std::process::exit(failure.status);
        }
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

#[cfg(test)]
mod tests {
    use super::{ArtifactSink, File, OutputKind, StagedOutputSink, validate_stdout_kind};
    use std::fs;
    use std::io::Read;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static OUTPUT_TEST_ID: AtomicU64 = AtomicU64::new(0);

    fn output_test_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "folioforge-atomic-output-{}-{}",
            std::process::id(),
            OUTPUT_TEST_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn atomic_file_sink_streams_chunks_and_installs_on_commit() {
        let destination = output_test_path();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        let first = vec![b'a'; 1024 * 1024];
        let second = vec![b'b'; 1024 * 1024];
        sink.write_main(&first).unwrap();
        sink.write_main(&second).unwrap();
        assert!(!destination.exists());
        sink.commit().unwrap();
        let installed = fs::read(&destination).unwrap();
        assert_eq!(installed.len(), 2 * 1024 * 1024);
        assert!(installed[..1024 * 1024].iter().all(|byte| *byte == b'a'));
        assert!(installed[1024 * 1024..].iter().all(|byte| *byte == b'b'));
        fs::remove_file(destination).unwrap();
    }

    #[test]
    fn dropping_staged_output_sink_removes_uncommitted_output() {
        let destination = output_test_path();
        let staging_dir = {
            let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
            sink.write_main(b"partial").unwrap();
            sink.staging_dir.clone()
        };
        assert!(!destination.exists());
        assert!(!staging_dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn named_artifacts_cannot_escape_staging_through_a_symlink() {
        let destination = output_test_path();
        let outside = destination.with_extension("outside");
        fs::create_dir_all(&outside).unwrap();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        std::os::unix::fs::symlink(&outside, sink.staging_dir.join("media")).unwrap();
        assert!(
            sink.write_named("media/escape.txt", b"must not escape")
                .is_err()
        );
        assert!(!outside.join("escape.txt").exists());
        drop(sink);
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn named_artifacts_install_as_one_directory_bundle() {
        let destination = output_test_path();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        sink.write_main(b"<p>main</p>").unwrap();
        sink.write_named("media/image.png", b"image bytes").unwrap();
        assert!(sink.write_named("../escape", b"bad").is_err());
        assert!(sink.write_named("C:/outside.txt", b"bad").is_err());
        assert!(sink.write_named("media/image.png", b"duplicate").is_err());
        assert!(!destination.exists());
        sink.commit().unwrap();
        assert_eq!(
            fs::read(destination.join("index.html")).unwrap(),
            b"<p>main</p>"
        );
        assert_eq!(
            fs::read(destination.join("media/image.png")).unwrap(),
            b"image bytes"
        );
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn named_artifacts_install_as_zip_archive_with_bundle_entries() {
        let destination = output_test_path().with_extension("ZIP");
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        sink.write_main(b"<p>main</p>").unwrap();
        sink.write_named("media/image.png", b"image bytes").unwrap();
        sink.commit().unwrap();
        let file = File::open(&destination).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut main = String::new();
        archive
            .by_name("index.html")
            .unwrap()
            .read_to_string(&mut main)
            .unwrap();
        assert_eq!(main, "<p>main</p>");
        let mut image = Vec::new();
        archive
            .by_name("media/image.png")
            .unwrap()
            .read_to_end(&mut image)
            .unwrap();
        assert_eq!(image, b"image bytes");
        fs::remove_file(destination).unwrap();
    }

    #[test]
    fn failed_archive_install_preserves_existing_destination() {
        let destination = output_test_path().with_extension("zip");
        fs::write(&destination, b"existing").unwrap();
        let mut sink = StagedOutputSink::new(&destination, "html").unwrap();
        sink.write_main(b"main").unwrap();
        sink.write_named("media/image.png", b"image").unwrap();
        assert!(sink.commit().is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"existing");
        fs::remove_file(destination).unwrap();
    }

    #[test]
    fn binary_output_is_rejected_on_a_terminal() {
        assert!(validate_stdout_kind(OutputKind::Binary, true).is_err());
        assert!(validate_stdout_kind(OutputKind::Binary, false).is_ok());
        assert!(validate_stdout_kind(OutputKind::Text, true).is_ok());
    }
}
