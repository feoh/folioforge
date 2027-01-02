mod book;
mod citations;
mod completion;
mod defaults;
mod failure;
mod fonts;
mod formats;
mod input;
mod log;
#[cfg(test)]
mod man;
mod media;
mod options;
mod repeated_keys;

use citations::{Directories, Message};
use failure::Failure;
use folio_core::named_file::{self, NamedFile, input_path};
use folio_core::resource::{MAX_INPUT_BYTES, ResourceQuotas};
use folio_formats::notices::{self, ImageFiles, Notice};
use folio_formats::registry::{
    ArtifactSink, BufferedOutput, Direction, ExtensionOverride, FormatError, FormatOptions,
    FormatRegistry, MarkupOptions, MathMethod, OutputKind, ReadingOptions,
};
use folio_formats::template::{TemplateContext, TemplateFault, TemplateOptions, TemplateValue};
use folio_formats::writer::terminal_message;
use folio_formats::{ConversionContext, MetaValue, ResourceOptions};
use log::Warning;
use options::{LineEnding, Verbosity};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The version whose templates and output Folioforge follows.
const PANDOC_VERSION: &str = "3.14";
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

/// Whether output in the format is a complete document without `--standalone`.
fn is_package(format: &str) -> bool {
    matches!(
        format,
        "docx" | "odt" | "pptx" | "epub" | "epub2" | "epub3" | "chunkedhtml"
    )
}

/// Report a template that cannot be used or an included file that is not there before anything is
/// read or written.
///
/// Returns the text of a template that is a pipe.
fn check_template_files(cli: &options::Cli, format: &str) -> Result<Option<String>, Failure> {
    let mut options = TemplateOptions {
        template: cli.template.clone(),
        data_dir: cli.data_directory(),
        in_header: cli.include_in_header.clone(),
        before_body: cli.include_before_body.clone(),
        after_body: cli.include_after_body.clone(),
        resource_paths: cli.resource_paths.clone().unwrap_or_default(),
        ..TemplateOptions::default()
    };
    options
        .read_piped_template()
        .and_then(|()| options.check(format, cli.standalone || is_package(format)))
        .map_err(|error| match error.fault {
            TemplateFault::Encoding => Failure::new(92, error.message),
            TemplateFault::Missing => Failure::new(97, error.message),
            TemplateFault::MissingInclude => Failure::new(99, error.message),
            TemplateFault::Remote => Failure::new(61, error.message),
            TemplateFault::Syntax => {
                let name = match &cli.template {
                    Some(path) => format!("\"{}\"", path.display()),
                    None => format!("of {format}"),
                };
                Failure::new(5, format!("Error compiling template {name}: {error}"))
            }
            TemplateFault::Other => Failure::new(1, error.message),
        })?;
    Ok(options.piped_template)
}

/// What Pandoc says about a file that an option names, if one was read.
fn option_file(name: &Path, directories: &Option<Vec<PathBuf>>) -> Option<Notice> {
    let NamedFile::Path(path) = NamedFile::of_option(name) else {
        return None;
    };
    let found = named_file::locate(&path, directories.as_deref().unwrap_or_default())?;
    let text = |path: &Path| path.to_string_lossy().into_owned();
    found
        .is_file()
        .then(|| Notice::File(text(&path), text(&found)))
}

fn load_syntax_definition(
    path: &Path,
) -> Result<folio_formats::highlight::CustomSyntaxDefinition, Failure> {
    const MAX_BYTES: u64 = 1024 * 1024;
    let metadata = fs::metadata(path).map_err(|error| {
        format!(
            "failed inspecting syntax definition {}: {error}",
            path.display()
        )
    })?;
    if metadata.is_dir() {
        return Err(format!("syntax definition {} is a directory", path.display()).into());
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
        return Err("syntax definition exceeds the 1048576 byte limit"
            .to_owned()
            .into());
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| "syntax definition must be valid UTF-8".to_owned())?;
    let name = path
        .file_stem()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    folio_formats::highlight::parse_custom_syntax(source, &name)
        .map_err(|error| Failure::new(67, format!("{}: {error}", path.display())))
}

/// The names of the inputs, also of those that `--ignore-args` leaves out, as
/// templates and titles have them.
fn source_names(cli: &options::Cli) -> Vec<String> {
    let names = cli.inputs.iter().chain(&cli.ignored_inputs);
    let mut names: Vec<_> = names
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    if names.is_empty() {
        names.push("-".to_owned());
    }
    names
}

fn validate_stdout_kind(kind: OutputKind, is_terminal: bool) -> Result<(), String> {
    if kind == OutputKind::Binary && is_terminal {
        Err("refusing to write binary output to a terminal".into())
    } else {
        Ok(())
    }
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

/// Whether chunked HTML goes into one archive: any name with a dot in its last
/// part does, other names become directories.
fn is_archive_name(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().contains(&b'.'))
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
        match self.0.write_all(bytes) {
            // Who reads it, such as `head`, has seen enough. That is no failure.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            result => result,
        }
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
        eprintln!("folioforge: warning: {}", terminal_message(warning));
    }
}

/// Print what Pandoc says at the level INFO if `--verbose` was given.
fn report_notice(verbosity: Verbosity, notice: &str) {
    if verbosity >= Verbosity::Info {
        eprintln!("folioforge: info: {}", terminal_message(notice));
    }
}

/// What to do with the warnings of a conversion.
struct MessageOptions {
    verbosity: Verbosity,
    fail_if_warnings: bool,
    log: Option<PathBuf>,
}

impl MessageOptions {
    /// Whether anything shows what is of the level INFO.
    fn wants_notices(&self) -> bool {
        self.log.is_some() || self.verbosity >= Verbosity::Info
    }
}

/// Write what an option prints. Unlike a conversion, this makes no directories.
fn print_content(output: Option<&Path>, kind: &str, content: &[u8]) -> Result<(), Failure> {
    let directory = output.and_then(Path::parent);
    if let (Some(path), Some(directory)) = (output, directory)
        && !directory.as_os_str().is_empty()
        && !directory.is_dir()
    {
        return Err(format!(
            "cannot create {}: there is no such directory",
            path.display()
        )
        .into());
    }
    if output.is_none() && std::str::from_utf8(content).is_err() {
        validate_stdout_kind(OutputKind::Binary, io::stdout().is_terminal())
            .map_err(|error| format!("{error}: {kind}"))?;
    }
    deliver(output, kind, |sink| sink.write_main(content))
}

/// Convert as the arguments ask.
fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Failure> {
    let mut cli = options::parse_args(args)?;
    if let Some(printout) = &cli.printout {
        let output = printout.output.as_deref();
        return print_content(output, printout.kind, &printout.content);
    }
    cli.embed_resources |= cli.self_contained;
    cli.standalone |= cli.self_contained;
    let registry = FormatRegistry::builtins();
    if let Some(direction) = cli.list {
        let names = registry.names(direction).into_iter();
        let list: String = names.map(|name| format!("{name}\n")).collect();
        return print_content(None, "list", list.as_bytes());
    }
    if let Some(format) = &cli.print_template {
        let file = format.rsplit('/').next().unwrap_or_default();
        if file.contains('.') {
            // For Pandoc this is a script that may contain a template.
            return Err(failure::lua_format(format));
        }
        let is_writer = registry.names(Direction::Output).contains(&format.as_str());
        let template = folio_formats::template::default_template(format, is_writer)
            .map_err(|error| Failure::new(97, error.message))?;
        let output = cli.output.as_deref().filter(|path| path.as_os_str() != "-");
        return print_content(output, "template", template.as_bytes());
    }
    if cli.dump_args {
        let output = cli.output.as_deref().unwrap_or(Path::new("-"));
        let mut names = format!("{}\n", output.display());
        for input in source_names(&cli) {
            names.push_str(&format!("{input}\n"));
        }
        return print_content(None, "list", names.as_bytes());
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
    let pdf_source = formats::pdf_source(
        cli.to.as_deref(),
        cli.output.as_deref(),
        cli.pdf_engine.as_deref(),
    )?;
    let makes_pdf = pdf_source.is_some();
    let pdf_engine_options = cli
        .pdf_engine_options
        .iter()
        .filter(|_| makes_pdf)
        .map(|option| options::parse_pdf_engine_option(option))
        .collect::<Result<Vec<_>, _>>()?;
    let mut to = formats::resolve(
        pdf_source.as_deref().or(cli.to.as_deref()),
        cli.output.as_slice(),
        Direction::Output,
        &registry,
        &mut warnings,
    )?;
    warnings.extend(cli.metadata.get("lang").and_then(notices::invalid_language));
    for warning in &warnings {
        report(cli.verbosity, warning);
    }
    let mut warnings: Vec<Warning> = warnings.into_iter().map(Warning::from).collect();
    cli.standalone |= makes_pdf
        || cli.template.is_some()
        || !cli.include_in_header.is_empty()
        || !cli.include_before_body.is_empty()
        || !cli.include_after_body.is_empty();
    let piped_template = check_template_files(&cli, &to.0)?;
    // Pandoc's readerStandalone also follows -s (txt2tags reads its header).
    // Packages are complete documents, so readers treat the input as one too.
    from.1.standalone = cli.standalone || is_package(&to.0);
    from.1.preserve_tabs = cli.preserve_tabs;
    from.1.tab_stop = cli.tab_stop;
    to.1.standalone = cli.standalone;
    to.1.tab_stop = cli.tab_stop;
    to.1.slide_level = cli.slide_level;
    to.1.math_method = cli.math_method.clone();
    to.1.syntax_definition = cli
        .syntax_definition
        .iter()
        .map(|path| load_syntax_definition(path))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(highlighting) = &cli.syntax_highlighting {
        to.1.syntax_highlighting = options::parse_syntax_highlighting(highlighting)?;
    }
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
    if messages.wants_notices() {
        let files = cli
            .template
            .iter()
            .chain(&cli.include_before_body)
            .chain(&cli.include_after_body)
            .chain(&cli.include_in_header);
        for name in files {
            if let Some(file) = option_file(name, &cli.resource_paths) {
                notice(file.into(), &mut warnings, &messages);
            }
        }
    }
    let mut metadata = BTreeMap::new();
    for path in &cli.metadata_files {
        metadata.extend(defaults::load_metadata_file(&cli, path, &from.0, &from.1)?);
    }
    let user_addresses = user_addresses(&cli);
    let mut variables = TemplateContext::new();
    for (name, value) in std::mem::take(&mut cli.variables) {
        variables.insert(name, template_value(value));
    }
    variables.extend("sourcefile", source_names(&cli));
    let target = cli.output.as_deref().unwrap_or(Path::new("-"));
    let directory = env::current_dir().map_err(|error| error.to_string())?;
    for (name, value) in [
        ("outputfile", target.to_string_lossy()),
        ("curdir", directory.to_string_lossy()),
        ("pandoc-version", PANDOC_VERSION.into()),
    ] {
        variables.define(name, value.as_ref());
    }
    if !to.0.starts_with("epub") {
        for stylesheet in &cli.book.stylesheets {
            variables.append("css", stylesheet.to_string_lossy().as_ref());
        }
    }
    if let Some(prefix) = cli.title_prefix.take() {
        variables.define("title-prefix", prefix);
    }
    let template_data_dir = cli.data_directory();
    let reference_doc = cli.reference_document(&to.0)?;
    to.1.template.template = cli.template.take();
    to.1.template.piped_template = piped_template;
    to.1.template.data_dir = template_data_dir.clone();
    to.1.template.metadata = cli
        .metadata
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    to.1.template.variables = variables;
    to.1.template.in_header = cli.include_in_header;
    to.1.template.before_body = cli.include_before_body;
    to.1.template.after_body = cli.include_after_body;
    to.1.template.resource_paths = cli.resource_paths.clone().unwrap_or_default();
    to.1.template.language = cli.language;

    // Project the CLI's shared format syntax onto direction-specific adapter
    // settings, while keeping template context in its own pass-owned type.
    let reader_options = from.1.reader_options();
    let writer_options = to.1.writer_options();
    let mut pass_options = to.1.pass_options();
    pass_options.shift_heading_level_by = cli.shift_heading_level_by.unwrap_or_default();
    let mut reader_adapter_options = FormatOptions::from(reader_options);
    // Tables measure their columns against the line width.
    if let Some(columns) = cli.columns {
        reader_adapter_options.columns = columns;
    }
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
    writer_adapter_options.pdf_intermediate = makes_pdf.then(|| to.0.clone());
    writer_adapter_options.pdf_engine_options = pdf_engine_options;
    writer_adapter_options.number_sections = cli.number_sections;
    writer_adapter_options.number_offset = cli.number_offset.clone().unwrap_or_default();
    writer_adapter_options.section_divs = cli.section_divs;
    writer_adapter_options.cite_method = cli.citations.method;
    if cli.citations.citeproc > 0
        && folio_formats::extensions::accepts(Direction::Output, &to.0, "citations")
    {
        // The citations are text by now, not markup for the target to process.
        writer_adapter_options.extensions.push(ExtensionOverride {
            name: "citations".into(),
            enabled: false,
        });
    }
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
    writer_adapter_options.project_section_options(&to.0);
    writer_adapter_options.template = pass_options.template;
    writer_adapter_options.reference_doc = reference_doc;
    writer_adapter_options.book = cli.book.load(&to.0, cli.sandbox)?;
    writer_adapter_options.identifier_prefix = cli.identifier_prefix;
    writer_adapter_options.email_obfuscation = cli.email_obfuscation;
    writer_adapter_options.html_q_tags = cli.html_q_tags;

    let source_base = input::directory(cli.inputs.first().map(|name| input_path(name)).as_deref())?;
    let current_directory = env::current_dir()
        .map_err(|error| format!("cannot determine current directory: {error}"))?;
    let mut image_files = ImageFiles {
        directories: cli
            .resource_paths
            .clone()
            .unwrap_or_else(|| vec![PathBuf::from(".")]),
        ..ImageFiles::default()
    };
    let resource_paths = cli.resource_paths;
    let search_paths = resource_paths
        .clone()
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
    if let Some(first) = cli.inputs.first() {
        input::set_include_base(&mut context, first);
    }
    if cli.sandbox {
        context.deny_local_files();
        image_files.directories.clear();
    }
    if messages.wants_notices() {
        context.request_information();
    }
    for address in &user_addresses {
        context.grant_address(address);
    }
    let mut document = input::read(
        &registry,
        &from.0,
        &cli.inputs,
        cli.file_scope,
        cli.drop_tabs && !cli.preserve_tabs,
        &reader_adapter_options,
        &mut context,
    )?;
    for (key, value) in metadata {
        document.metadata.entry(key).or_insert(value);
    }
    if let Some(first) = cli.ignored_inputs.first() {
        // A page without a title has the name of the file that was not read.
        context
            .set_source(&current_directory, &first.to_string_lossy())
            .map_err(|error| error.to_string())?;
    }
    let user_metadata = cli.metadata.keys().cloned().collect::<Vec<_>>();
    document.metadata.extend(cli.metadata);
    if cli.citations.citeproc > 0 {
        // What the reader found comes before what is said of the citations.
        take_warnings(&mut context, &mut warnings, &messages);
    }
    let mut tell = |message: Message| match message {
        Message::Started => report_notice(messages.verbosity, "Running filter citeproc"),
        Message::Read(file) if messages.wants_notices() => {
            notice(file.into(), &mut warnings, &messages);
        }
        Message::Read(_) => {}
        Message::Warning(warning) => warn(warning.into(), &mut warnings, &messages),
        Message::Completed(time) => {
            let text = format!("Completed filter citeproc in {} ms", time.as_millis());
            report_notice(messages.verbosity, &text);
        }
    };
    cli.citations.apply(
        &mut document,
        &user_metadata,
        &registry,
        Directories {
            data: template_data_dir.as_deref(),
            resources: &resource_paths,
        },
        &mut context,
        &mut tell,
    )?;
    if pass_options.shift_heading_level_by != 0 {
        document = folio_formats::passes::shift_header_levels(
            &document,
            pass_options.shift_heading_level_by,
        );
        // A heading that became the title replaces one given as an option.
        for (key, value) in &mut writer_adapter_options.template.metadata {
            if let Some(current) = document.metadata.get(key) {
                value.clone_from(current);
            }
        }
    }
    if let Some(dpi) = cli.dpi {
        folio_formats::walk::apply_dpi(&mut document, &to.0, dpi);
    }
    if messages.wants_notices() {
        let carried = document.media_references.iter();
        image_files
            .carried
            .extend(carried.map(|reference| reference.logical_path.clone()));
    }
    let looked_for = if messages.wants_notices() && cli.extract_media.is_some() {
        take_warnings(&mut context, &mut warnings, &messages);
        notices::of_kept_images(&document, &image_files)
    } else {
        Vec::new()
    };
    let extracted = cli
        .extract_media
        .as_deref()
        .map(|target| media::extract(&mut document, &mut context, target, has_media(&from.0)))
        .transpose()?;
    if let Some(extracted) = extracted.as_ref().filter(|_| messages.wants_notices()) {
        add_notices(
            &mut context,
            looked_for,
            &image_files,
            &mut warnings,
            &messages,
        );
        for address in &extracted.addresses {
            let written = Notice::Extracted(address.clone());
            notice(written.into(), &mut warnings, &messages);
        }
        let carried = document.media_references.iter();
        image_files
            .carried
            .extend(carried.map(|reference| reference.logical_path.clone()));
        // An archive is not read again; its files are still at hand.
        let mut addresses = extracted.addresses.clone();
        addresses.retain(|address| image_files.carried.contains(address));
        image_files.extracted.extend(addresses);
    }
    let diagnostics = context.validate_document(&document);
    if !diagnostics.is_empty() {
        return Err(diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            .into());
    }
    let output_format = if makes_pdf { "pdf" } else { to.0.as_str() };
    let writer = registry
        .writer(output_format)
        .map_err(|error| error.to_string())?;
    let output_kind = registry
        .output_kind(output_format)
        .map_err(|error| error.to_string())?;
    let destination = cli.output.as_deref().filter(|path| path.as_os_str() != "-");
    if destination.is_none() {
        validate_stdout_kind(output_kind, io::stdout().is_terminal())
            .map_err(|error| format!("{error}: {output_format}"))?;
    }
    folio_formats::highlight::warn_about_definitions(
        &document,
        &writer_adapter_options,
        &to.0,
        &mut context,
    );
    let embed_resources = cli.embed_resources && html_page(output_format);
    let escape_characters =
        cli.ascii && folio_formats::ascii::has_character_references(output_format);
    let rewrite_text = escape_characters
        || embed_resources
        || (cli.line_ending == LineEnding::CrLf && output_kind == OutputKind::Text);
    let unpack = destination.filter(|path| to.0 == "chunkedhtml" && !is_archive_name(path));
    // What the reader found comes before what the writer says.
    let languages = notices::language_warnings(&document, &to.0, &writer_adapter_options);
    if messages.wants_notices() || !languages.is_empty() {
        take_warnings(&mut context, &mut warnings, &messages);
    }
    for warning in languages {
        report(messages.verbosity, &warning);
        warnings.push(warning.into());
    }
    let mut notices = if messages.wants_notices() {
        let mut notices = notices::of_writer(
            &document,
            &to.0,
            &writer_adapter_options,
            &context,
            &image_files,
        );
        if let Some(path) = &cli.reference_doc
            && writer_adapter_options.reference_doc.is_some()
            && let Some(file) = option_file(path, &resource_paths)
        {
            let is_image = |notice: &&Notice| matches!(notice, Notice::Image(_));
            let images = notices.iter().take_while(is_image).count();
            notices.insert(images, file);
        }
        notices
    } else {
        Vec::new()
    };
    let finish = |context: &mut ConversionContext, written: Result<(), Failure>| {
        if written.is_err() {
            // The writer came as far as the image that is missing.
            let is_missing = |notice: &Notice| matches!(notice, Notice::Image(address) if image_files.file(address).is_none());
            let end = notices.iter().position(is_missing);
            notices.truncate(end.unwrap_or(notices.len()));
        }
        add_notices(context, notices, &image_files, &mut warnings, &messages);
        written?;
        finish_warnings(context, &mut warnings, &messages)
    };
    if rewrite_text || unpack.is_some() || messages.fail_if_warnings {
        let mut buffer = BufferedOutput::default();
        let written = writer
            .write(
                &document,
                &writer_adapter_options,
                &mut context,
                &mut buffer,
            )
            .map_err(|error| delivery_failure(io::Error::other(error), ""));
        if written.is_err() {
            return finish(&mut context, written);
        }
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
        finish(&mut context, Ok(()))?;
        if let Some(path) = unpack {
            install_archive(&buffer.main, path)?;
        } else {
            deliver(destination, output_format, |sink| {
                sink.write_main(&buffer.main)?;
                buffer
                    .named
                    .iter()
                    .try_for_each(|(name, bytes)| sink.write_named(name, bytes))
            })?;
        }
    } else {
        let written = deliver(destination, output_format, |sink| {
            writer
                .write_owned(document, &writer_adapter_options, &mut context, sink)
                .map_err(io::Error::other)
        });
        finish(&mut context, written)?;
    }
    if let Some(extracted) = extracted {
        extracted
            .keep()
            .map_err(|error| format!("cannot extract media: {error}"))?;
    }
    Ok(())
}

/// What the user gave as a stylesheet, a script or the value of a variable or
/// a metadata field. If it names a file, a page may include it.
fn user_addresses(cli: &options::Cli) -> Vec<String> {
    fn add_variable(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => found.push(text.clone()),
            serde_json::Value::Array(values) => {
                values.iter().for_each(|value| add_variable(value, found));
            }
            serde_json::Value::Object(fields) => {
                fields.values().for_each(|value| add_variable(value, found));
            }
            _ => {}
        }
    }
    fn add_metadata(value: &MetaValue, found: &mut Vec<String>) {
        match value {
            MetaValue::String(text) => found.push(text.clone()),
            MetaValue::List(values) => values.iter().for_each(|value| add_metadata(value, found)),
            MetaValue::Map(fields) => fields.values().for_each(|value| add_metadata(value, found)),
            _ => {}
        }
    }
    let mut found = cli
        .book
        .stylesheets
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if let Some(
        MathMethod::Katex { url } | MathMethod::MathJax { url } | MathMethod::GladTeX { url },
    ) = &cli.math_method
    {
        found.push(url.clone());
    }
    cli.variables
        .values()
        .for_each(|value| add_variable(value, &mut found));
    cli.metadata
        .values()
        .for_each(|value| add_metadata(value, &mut found));
    found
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

/// Send what `write` produces to a file that appears when it is complete, or
/// to standard output.
fn deliver(
    destination: Option<&Path>,
    format: &str,
    write: impl FnOnce(&mut dyn ArtifactSink) -> io::Result<()>,
) -> Result<(), Failure> {
    let Some(path) = destination else {
        return write(&mut StdoutSink(io::stdout().lock()))
            .map_err(|error| delivery_failure(error, "failed writing stdout: "));
    };
    if is_stream(path) {
        let mut output = BufferedOutput::default();
        write(&mut output).map_err(|error| delivery_failure(error, ""))?;
        if !output.named.is_empty() {
            return Err(format!(
                "{format} output has several files, which {} cannot hold",
                path.display()
            )
            .into());
        }
        return OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(path)
            .and_then(|mut file| file.write_all(&output.main))
            .map_err(|error| format!("failed writing output {}: {error}", path.display()).into());
    }
    let mut sink = StagedOutputSink::new(path, format)?;
    write(&mut sink).map_err(|error| delivery_failure(error, ""))?;
    Ok(sink.commit()?)
}

/// The failure of a writer, or of writing down what it made.
fn delivery_failure(error: io::Error, context: &str) -> Failure {
    let format_error = error
        .get_ref()
        .and_then(|error| error.downcast_ref::<FormatError>());
    match format_error {
        Some(cause) if cause.resource_missing => Failure::new(99, error.to_string()),
        Some(cause) if cause.fetch_failed => Failure::new(61, error.to_string()),
        Some(FormatError {
            engine_status: Some(status),
            ..
        }) => Failure::new(*status, error.to_string()),
        _ => Failure::new(1, format!("{context}{error}")),
    }
}

/// Whether the path names a device or a pipe, which no other file may replace.
fn is_stream(path: &Path) -> bool {
    path.starts_with("/dev/fd")
        || path == Path::new("/dev/stdout")
        || fs::metadata(path).is_ok_and(|metadata| !metadata.is_file() && !metadata.is_dir())
}

fn take_warnings(
    context: &mut ConversionContext,
    warnings: &mut Vec<Warning>,
    options: &MessageOptions,
) {
    for warning in context.take_warnings() {
        warn(Warning::from(warning), warnings, options);
    }
}

fn warn(warning: Warning, warnings: &mut Vec<Warning>, options: &MessageOptions) {
    if warning.is_notice {
        notice(warning, warnings, options);
    } else {
        report(options.verbosity, &warning.text);
        warnings.push(warning);
    }
}

fn notice(notice: Warning, warnings: &mut Vec<Warning>, options: &MessageOptions) {
    report_notice(options.verbosity, &notice.text);
    warnings.push(notice);
}

/// Warnings that wait for the notice of the image that they are about.
struct Waiting {
    warnings: Vec<Option<Warning>>,
    /// The places of the warnings about each address.
    of_image: HashMap<String, VecDeque<usize>>,
    /// The addresses for which there is no file that may be read.
    missing: HashSet<String>,
}

impl Waiting {
    fn new(warnings: Vec<Warning>) -> Self {
        let mut of_image = HashMap::<String, VecDeque<usize>>::new();
        let mut missing = HashSet::new();
        for (place, warning) in warnings.iter().enumerate() {
            let text = warning.text.get(1..).unwrap_or_default();
            let failure = text.strip_prefix("ould not fetch resource ");
            let about = failure
                .or_else(|| text.strip_prefix("ould not determine image size for "))
                .or_else(|| text.strip_prefix("ould not determine mime type for "));
            let Some(about) = about else {
                continue;
            };
            let address = about.split_once(": ").map_or(about, |(address, _)| address);
            of_image
                .entry(address.to_owned())
                .or_default()
                .push_back(place);
            // These are read, but of no use to the writer.
            if failure.is_some() && !text.ends_with(": image is not a jpeg or png") {
                missing.insert(address.to_owned());
            }
        }
        Self {
            warnings: warnings.into_iter().map(Some).collect(),
            of_image,
            missing,
        }
    }

    fn take(&mut self, address: &str) -> Option<Warning> {
        let place = self.of_image.get_mut(address)?.pop_front()?;
        self.warnings.get_mut(place)?.take()
    }

    /// The warnings that are left, except those about the addresses.
    fn take_others(&mut self, addresses: &[String]) -> Vec<Warning> {
        let kept: HashSet<usize> = addresses
            .iter()
            .filter_map(|address| self.of_image.get(address))
            .flatten()
            .copied()
            .collect();
        let places = self.warnings.iter_mut().enumerate();
        places
            .filter(|(place, _)| !kept.contains(place))
            .filter_map(|(_, warning)| warning.take())
            .collect()
    }
}

/// Put the notices of the writer and its warnings in Pandoc's order.
fn add_notices(
    context: &mut ConversionContext,
    mut notices: Vec<Notice>,
    files: &ImageFiles,
    warnings: &mut Vec<Warning>,
    options: &MessageOptions,
) {
    let loads = context.take_loads();
    let waiting = context.take_warnings().into_iter().map(Warning::from);
    let mut waiting = Waiting::new(waiting.collect());
    let image = |address: &str, waiting: &mut Waiting, warnings: &mut Vec<Warning>| {
        if !waiting.missing.contains(address)
            && let Some((name, path)) = files.file(address)
        {
            notice(Warning::loaded(&name, &path), warnings, options);
        }
        if let Some(warning) = waiting.take(address) {
            warn(warning, warnings, options);
        }
    };
    // What a page lacks is said at its end, after the warnings.
    let is_of_page = |entry: &Notice| matches!(entry, Notice::NoLanguage | Notice::NoTitle(_));
    let end = notices
        .iter()
        .rposition(|entry| !is_of_page(entry))
        .map_or(0, |last| last + 1);
    let last = notices.split_off(end);
    for entry in notices {
        match entry {
            Notice::Image(address) => image(&address, &mut waiting, warnings),
            entry => notice(entry.into(), warnings, options),
        }
    }
    for warning in waiting.take_others(&loads) {
        warn(warning, warnings, options);
    }
    for entry in last {
        notice(entry.into(), warnings, options);
    }
    // These files are read when the text is done.
    for address in &loads {
        image(address, &mut waiting, warnings);
    }
    for warning in waiting.take_others(&[]) {
        warn(warning, warnings, options);
    }
}

/// Print the warnings of the conversion, log them, and stop if they are to
/// count as failures.
fn finish_warnings(
    context: &mut ConversionContext,
    warnings: &mut Vec<Warning>,
    options: &MessageOptions,
) -> Result<(), Failure> {
    take_warnings(context, warnings, options);
    if let Some(path) = &options.log {
        log::render(warnings)
            .map_err(io::Error::other)
            .and_then(|text| fs::write(path, text))
            .map_err(|error| format!("cannot write log {}: {error}", path.display()))?;
    }
    if options.fail_if_warnings && warnings.iter().any(|warning| !warning.is_notice) {
        return Err(Failure::new(3, "Failing because there were warnings."));
    }
    Ok(())
}

/// The text of a number from `--variable-json`: whole numbers have no fraction,
/// and small ones an exponent, as in Haskell.
fn number_text(number: &serde_json::Number) -> String {
    let Some(value) = number.as_f64().filter(|_| number.is_f64()) else {
        return number.to_string();
    };
    if value.fract() == 0.0 {
        return format!("{}", if value == 0.0 { 0.0 } else { value });
    }
    if value.abs() >= 0.1 {
        return value.to_string();
    }
    let text = format!("{value:e}");
    match text.split_once('e') {
        Some((digits, exponent)) if !digits.contains('.') => format!("{digits}.0e{exponent}"),
        _ => text,
    }
}

/// A variable from the command line or a defaults file.
fn template_value(value: serde_json::Value) -> TemplateValue {
    use serde_json::Value;
    match value {
        Value::Null => TemplateValue::Null,
        Value::Bool(value) => value.into(),
        Value::Number(value) => number_text(&value).into(),
        Value::String(value) => value.into(),
        Value::Array(values) => {
            TemplateValue::List(values.into_iter().map(template_value).collect())
        }
        Value::Object(fields) => TemplateValue::Map(
            fields
                .into_iter()
                .map(|(name, value)| (name, template_value(value)))
                .collect(),
        ),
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
            eprintln!("folioforge: {}", terminal_message(&failure.message));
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
