use folio_formats::registry::{ArtifactSink, Direction, FormatOptions, FormatRegistry, OutputKind};
use folio_formats::{ConversionContext, ResourceOptions};
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Cli {
    input: Option<PathBuf>,
    from: Option<String>,
    to: Option<String>,
    output: Option<PathBuf>,
    standalone: bool,
    wrap: Option<folio_formats::writer::WrapMode>,
    columns: Option<usize>,
    pdf_engine: Option<String>,
    template: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    metadata: Vec<(String, folio_formats::MetaValue)>,
    variables: Vec<(String, String)>,
    include_before_body: Vec<PathBuf>,
    include_after_body: Vec<PathBuf>,
    language: Option<String>,
    list: Option<Direction>,
}

fn usage() -> String {
    format!(
        "folioforge {}\n\nUsage: folioforge [-f FORMAT] [-t FORMAT] [-o FILE] [OPTIONS] [FILE]\n\nOptions:\n  -f, --from FORMAT       Input format (overrides filename suffix)\n  -t, --to FORMAT         Output format (overrides output suffix)\n  -o, --output FILE       Output file; '-' means stdout\n  -s, --standalone        Produce standalone output where supported\n      --template FILE     Use a custom standalone template\n      --data-dir DIR      Search this Pandoc data directory\n  -M, --metadata KEY[=V] Set a metadata value (repeatable)\n  -V, --variable KEY[=V] Set a template variable (repeatable)\n  -B, --include-before-body FILE\n  -A, --include-after-body FILE\n      --lang LANG         Set the template language\n      --wrap MODE         Text wrapping: auto, none, or preserve\n      --columns N         Text output width (default: 72)\n      --pdf-engine NAME   Select a PDF engine for -t pdf (or groff/pdfroff for -t ms)\n      --list-input-formats\n      --list-output-formats\n  -h, --help              Print help\n  -v, --version           Print version",
        env!("CARGO_PKG_VERSION")
    )
}

fn arg_value(args: &[OsString], index: &mut usize, option: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .ok_or_else(|| format!("{option} requires a value"))?
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{option} value must be UTF-8"))
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Cli, String> {
    let args: Vec<_> = args.into_iter().collect();
    let mut cli = Cli {
        input: None,
        from: None,
        to: None,
        output: None,
        standalone: false,
        wrap: None,
        columns: None,
        pdf_engine: None,
        template: None,
        data_dir: None,
        metadata: Vec::new(),
        variables: Vec::new(),
        include_before_body: Vec::new(),
        include_after_body: Vec::new(),
        language: None,
        list: None,
    };
    let mut index = 0;
    let mut positional_only = false;
    while index < args.len() {
        let raw = &args[index];
        if !positional_only && raw == "--" {
            positional_only = true;
        } else if !positional_only && (raw == "-h" || raw == "--help") {
            println!("{}", usage());
            std::process::exit(0);
        } else if !positional_only && (raw == "-v" || raw == "--version") {
            println!("folioforge {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        } else if !positional_only && raw == "--list-input-formats" {
            cli.list = Some(Direction::Input);
        } else if !positional_only && raw == "--list-output-formats" {
            cli.list = Some(Direction::Output);
        } else if !positional_only && (raw == "-f" || raw == "--from") {
            if cli
                .from
                .replace(arg_value(&args, &mut index, "-f")?)
                .is_some()
            {
                return Err("-f/--from may be specified only once".into());
            }
        } else if !positional_only && (raw == "-t" || raw == "--to") {
            if cli
                .to
                .replace(arg_value(&args, &mut index, "-t")?)
                .is_some()
            {
                return Err("-t/--to may be specified only once".into());
            }
        } else if !positional_only && (raw == "-o" || raw == "--output") {
            if cli
                .output
                .replace(PathBuf::from(arg_value(&args, &mut index, "-o")?))
                .is_some()
            {
                return Err("-o/--output may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--from="))
        {
            if cli.from.replace(value.to_owned()).is_some() {
                return Err("-f/--from may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--to="))
        {
            if cli.to.replace(value.to_owned()).is_some() {
                return Err("-t/--to may be specified only once".into());
            }
        } else if !positional_only && (raw == "-s" || raw == "--standalone") {
            cli.standalone = true;
        } else if !positional_only && raw == "--wrap" {
            cli.wrap = Some(parse_wrap_mode(&arg_value(&args, &mut index, "--wrap")?)?);
        } else if !positional_only && raw == "--columns" {
            cli.columns = Some(parse_columns(&arg_value(&args, &mut index, "--columns")?)?);
        } else if !positional_only && raw == "--pdf-engine" {
            let value = arg_value(&args, &mut index, "--pdf-engine")?;
            if cli.pdf_engine.replace(value).is_some() {
                return Err("--pdf-engine may be specified only once".into());
            }
        } else if !positional_only && raw == "--template" {
            if cli
                .template
                .replace(PathBuf::from(arg_value(&args, &mut index, "--template")?))
                .is_some()
            {
                return Err("--template may be specified only once".into());
            }
        } else if !positional_only && raw == "--data-dir" {
            if cli
                .data_dir
                .replace(PathBuf::from(arg_value(&args, &mut index, "--data-dir")?))
                .is_some()
            {
                return Err("--data-dir may be specified only once".into());
            }
        } else if !positional_only && (raw == "-V" || raw == "--variable") {
            cli.variables.push(parse_variable(&arg_value(
                &args,
                &mut index,
                "--variable",
            )?)?);
        } else if !positional_only && (raw == "-M" || raw == "--metadata") {
            cli.metadata.push(parse_metadata(&arg_value(
                &args,
                &mut index,
                "--metadata",
            )?)?);
        } else if !positional_only && (raw == "-B" || raw == "--include-before-body") {
            cli.include_before_body.push(PathBuf::from(arg_value(
                &args,
                &mut index,
                "--include-before-body",
            )?));
        } else if !positional_only && (raw == "-A" || raw == "--include-after-body") {
            cli.include_after_body.push(PathBuf::from(arg_value(
                &args,
                &mut index,
                "--include-after-body",
            )?));
        } else if !positional_only && raw == "--lang" {
            if cli
                .language
                .replace(arg_value(&args, &mut index, "--lang")?)
                .is_some()
            {
                return Err("--lang may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--output="))
        {
            if cli.output.replace(PathBuf::from(value)).is_some() {
                return Err("-o/--output may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--wrap="))
        {
            cli.wrap = Some(parse_wrap_mode(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--columns="))
        {
            cli.columns = Some(parse_columns(value)?);
        } else if !positional_only
            && let Some(value) = raw
                .to_str()
                .and_then(|arg| arg.strip_prefix("--pdf-engine="))
        {
            if cli.pdf_engine.replace(value.to_owned()).is_some() {
                return Err("--pdf-engine may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--template="))
        {
            if cli.template.replace(PathBuf::from(value)).is_some() {
                return Err("--template may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--data-dir="))
        {
            if cli.data_dir.replace(PathBuf::from(value)).is_some() {
                return Err("--data-dir may be specified only once".into());
            }
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--variable="))
        {
            cli.variables.push(parse_variable(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--metadata="))
        {
            cli.metadata.push(parse_metadata(value)?);
        } else if !positional_only
            && let Some(value) = raw.to_str().and_then(|arg| arg.strip_prefix("--lang="))
        {
            if cli.language.replace(value.to_owned()).is_some() {
                return Err("--lang may be specified only once".into());
            }
        } else if !positional_only && raw.to_string_lossy().starts_with('-') && raw != "-" {
            return Err(format!("unknown option {:?}", raw));
        } else if cli.input.replace(PathBuf::from(raw)).is_some() {
            return Err("only one input file may be specified".into());
        }
        index += 1;
    }
    if cli.list.is_some()
        && (cli.input.is_some()
            || cli.from.is_some()
            || cli.to.is_some()
            || cli.output.is_some()
            || cli.standalone
            || cli.wrap.is_some()
            || cli.columns.is_some()
            || cli.pdf_engine.is_some()
            || cli.template.is_some()
            || cli.data_dir.is_some()
            || !cli.metadata.is_empty()
            || !cli.variables.is_empty()
            || !cli.include_before_body.is_empty()
            || !cli.include_after_body.is_empty()
            || cli.language.is_some())
    {
        return Err("--list-* cannot be combined with a conversion".into());
    }
    Ok(cli)
}

fn parse_wrap_mode(value: &str) -> Result<folio_formats::writer::WrapMode, String> {
    match value {
        "auto" => Ok(folio_formats::writer::WrapMode::Auto),
        "none" => Ok(folio_formats::writer::WrapMode::None),
        "preserve" => Ok(folio_formats::writer::WrapMode::Preserve),
        _ => Err(format!(
            "invalid --wrap mode {value:?}; expected auto, none, or preserve"
        )),
    }
}

fn parse_columns(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|columns| *columns > 0)
        .ok_or_else(|| "--columns must be a positive integer".to_owned())
}

fn parse_assignment<'a>(
    value: &'a str,
    option: &str,
) -> Result<(&'a str, Option<&'a str>), String> {
    let (key, value) = value
        .split_once('=')
        .map_or((value, None), |(key, value)| (key, Some(value)));
    if key.is_empty() {
        return Err(format!("{option} requires a non-empty key"));
    }
    Ok((key, value))
}

fn parse_variable(value: &str) -> Result<(String, String), String> {
    let (key, value) = parse_assignment(value, "--variable")?;
    Ok((key.to_owned(), value.unwrap_or_default().to_owned()))
}

fn parse_metadata(value: &str) -> Result<(String, folio_formats::MetaValue), String> {
    use folio_formats::MetaValue;
    let (key, value) = parse_assignment(value, "--metadata")?;
    let value = match value {
        None => MetaValue::Bool(true),
        Some(value) if value.eq_ignore_ascii_case("true") => MetaValue::Bool(true),
        Some(value) if value.eq_ignore_ascii_case("false") => MetaValue::Bool(false),
        Some(value) => MetaValue::String(value.to_owned()),
    };
    Ok((key.to_owned(), value))
}

fn parse_format_spec(
    requested: &str,
    direction: Direction,
    registry: &FormatRegistry,
) -> Result<(String, FormatOptions), String> {
    let mut pieces = requested.split(['+', '-']);
    let base = pieces.next().unwrap_or_default();
    if base.is_empty() {
        return Err(format!(
            "invalid {direction} format specification {requested:?}"
        ));
    }
    let canonical = registry
        .canonical_name(direction, base)
        .ok_or_else(|| format!("no {direction} adapter is registered for {base:?}"))?;
    let mut options = FormatOptions::default();
    let mut previous = base.len();
    for extension in pieces {
        if extension.is_empty() {
            return Err(format!(
                "empty extension in format specification {requested:?}"
            ));
        }
        let delimiter = requested.as_bytes()[previous];
        options
            .extensions
            .push(folio_formats::registry::ExtensionOverride {
                name: extension.to_owned(),
                enabled: delimiter == b'+',
            });
        previous += 1 + extension.len();
    }
    registry
        .validate_options(direction, canonical, &options)
        .map_err(|error| error.to_string())?;
    Ok((canonical.to_owned(), options))
}

fn suffix_format(path: &Path, direction: Direction, registry: &FormatRegistry) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    registry
        .canonical_name(direction, &extension)
        .map(str::to_owned)
}

fn input_base(input: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = input.filter(|path| path.as_os_str() != "-") {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            return Ok(parent.to_owned());
        }
    }
    env::current_dir().map_err(|error| format!("cannot determine current directory: {error}"))
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed reading input: {error}"))?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!("input exceeds the {} byte limit", MAX_INPUT_BYTES));
    }
    Ok(bytes)
}

fn validate_stdout_kind(kind: OutputKind, is_terminal: bool) -> Result<(), String> {
    if kind == OutputKind::Binary && is_terminal {
        Err("refusing to write binary output to a terminal".into())
    } else {
        Ok(())
    }
}

fn read_input(input: Option<&Path>) -> Result<Vec<u8>, String> {
    match input {
        Some(path) if path.as_os_str() != "-" => File::open(path)
            .map_err(|error| format!("cannot open input {}: {error}", path.display()))
            .and_then(read_bounded),
        Some(_) | None if !io::stdin().is_terminal() => read_bounded(io::stdin().lock()),
        Some(_) | None => Err("stdin is a terminal; provide an input file or pipe bytes".into()),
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

fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), String> {
    let cli = parse_args(args)?;
    let registry = FormatRegistry::builtins();
    if let Some(direction) = cli.list {
        for name in registry.names(direction) {
            println!("{name}");
        }
        return Ok(());
    }
    let from_spec = cli
        .from
        .as_deref()
        .map(|name| parse_format_spec(name, Direction::Input, &registry))
        .transpose()?;
    let mut from = match from_spec {
        Some(format) => format,
        None => {
            let inferred = match cli.input.as_deref().filter(|path| path.as_os_str() != "-") {
                Some(path) => {
                    suffix_format(path, Direction::Input, &registry).ok_or_else(|| {
                        format!(
                            "cannot infer input format from {}; use -f FORMAT",
                            path.display()
                        )
                    })?
                }
                None => "markdown".to_owned(),
            };
            (inferred, FormatOptions::default())
        }
    };
    let to_spec = cli
        .to
        .as_deref()
        .map(|name| parse_format_spec(name, Direction::Output, &registry))
        .transpose()?;
    let mut to = match to_spec {
        Some(format) => format,
        None => {
            let inferred = cli
                .output
                .as_deref()
                .filter(|path| path.as_os_str() != "-")
                .and_then(|path| suffix_format(path, Direction::Output, &registry))
                .unwrap_or_else(|| "html".to_owned());
            (inferred, FormatOptions::default())
        }
    };
    // Pandoc's readerStandalone also follows -s (txt2tags reads its header).
    from.1.standalone = cli.standalone;
    to.1.standalone = cli.standalone;
    if let Some(engine) = cli.pdf_engine {
        let engine_name = std::path::Path::new(&engine)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_ascii_lowercase);
        let engine_name = engine_name
            .as_deref()
            .map(|name| name.strip_suffix(".exe").unwrap_or(name));
        let valid = match to.0.as_str() {
            "pdf" => engine_name.is_some_and(|name| {
                matches!(
                    name,
                    "pdflatex"
                        | "xelatex"
                        | "lualatex"
                        | "latexmk"
                        | "tectonic"
                        | "context"
                        | "weasyprint"
                        | "prince"
                        | "wkhtmltopdf"
                        | "pagedjs-cli"
                        | "groff"
                        | "pdfroff"
                        | "typst"
                )
            }),
            "ms" => engine_name.is_some_and(|name| matches!(name, "groff" | "pdfroff")),
            _ => false,
        };
        if !valid {
            return Err(format!(
                "unsupported --pdf-engine {engine:?} for -t {}",
                to.0
            ));
        }
        to.1.pdf_engine = Some(engine);
    }
    if let Some(wrap) = cli.wrap {
        to.1.wrap = wrap;
    }
    if let Some(columns) = cli.columns {
        to.1.columns = columns;
    }
    let template_requested = cli.standalone
        || cli.template.is_some()
        || cli.data_dir.is_some()
        || !cli.metadata.is_empty()
        || !cli.variables.is_empty()
        || !cli.include_before_body.is_empty()
        || !cli.include_after_body.is_empty()
        || cli.language.is_some();
    let no_custom_template_inputs = cli.template.is_none()
        && cli.data_dir.is_none()
        && cli.metadata.is_empty()
        && cli.variables.is_empty()
        && cli.include_before_body.is_empty()
        && cli.include_after_body.is_empty()
        && cli.language.is_none();
    let xwiki_standalone = to.0 == "xwiki" && cli.standalone && no_custom_template_inputs;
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
    let latex_standalone = to.0 == "latex" && cli.standalone && no_custom_template_inputs;
    let markdown_standalone = matches!(to.0.as_str(), "markdown" | "markdown_mmd")
        && cli.standalone
        && cli.template.is_none()
        && cli.data_dir.is_none()
        && cli.variables.is_empty()
        && cli.include_before_body.is_empty()
        && cli.include_after_body.is_empty()
        && cli.language.is_none();
    if template_requested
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
        )
        && !xwiki_standalone
        && !html_standalone
        && !ms_standalone
        && !csljson_standalone
        && !bibliography_standalone
        && !rtf_standalone
        && !muse_standalone
        && !t2t_standalone
        && !json_standalone
        && !native_standalone
        && !latex_standalone
        && !markdown_standalone
    {
        return Err(format!(
            "template options are not supported by output format {:?}",
            to.0
        ));
    }
    to.1.template.template = cli.template;
    to.1.template.data_dir = cli.data_dir;
    to.1.template.metadata = cli.metadata;
    to.1.template.variables = cli.variables;
    to.1.template.before_body = cli.include_before_body;
    to.1.template.after_body = cli.include_after_body;
    to.1.template.language = cli.language;

    // Project the CLI's shared format syntax onto direction-specific adapter
    // settings, while keeping template context in its own pass-owned type.
    let reader_options = from.1.reader_options();
    let writer_options = to.1.writer_options();
    let pass_options = to.1.pass_options();
    let reader_adapter_options = FormatOptions::from(reader_options);
    let mut writer_adapter_options = FormatOptions::from(writer_options);
    writer_adapter_options.template = pass_options.template;

    let input_bytes = read_input(cli.input.as_deref())?;
    let input_base = input_base(cli.input.as_deref())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: input_base.clone(),
        // The source's directory is the default capability root for local
        // resources and bounded source expansion.
        allowed_roots: vec![input_base],
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: cli
            .input
            .as_deref()
            .map(|path| path.to_string_lossy().into_owned()),
    })
    .map_err(|error| error.to_string())?;
    let document = registry
        .reader(&from.0)
        .map_err(|error| error.to_string())?
        .read(&input_bytes, &reader_adapter_options, &mut context)
        .map_err(|error| error.to_string())?;
    let diagnostics = context.validate_document(&document);
    if !diagnostics.is_empty() {
        return Err(diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let writer = registry.writer(&to.0).map_err(|error| error.to_string())?;
    if cli
        .output
        .as_deref()
        .is_none_or(|path| path == Path::new("-"))
    {
        validate_stdout_kind(
            registry
                .output_kind(&to.0)
                .map_err(|error| error.to_string())?,
            io::stdout().is_terminal(),
        )
        .map_err(|error| format!("{error}: {}", to.0))?;
        let mut sink = StdoutSink(io::stdout().lock());
        writer
            .write(&document, &writer_adapter_options, &mut context, &mut sink)
            .map_err(|error| format!("failed writing stdout: {error}"))?;
    } else if let Some(path) = cli.output.as_deref() {
        let mut sink = StagedOutputSink::new(path, &to.0)?;
        writer
            .write(&document, &writer_adapter_options, &mut context, &mut sink)
            .map_err(|error| error.to_string())?;
        sink.commit()?;
    }
    for warning in context.take_warnings() {
        eprintln!("folioforge: warning: {warning}");
    }
    Ok(())
}

fn main() {
    if let Err(error) = run(env::args_os().skip(1)) {
        eprintln!("folioforge: {error}\n\n{}", usage());
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        File, OutputKind, StagedOutputSink, parse_args, parse_metadata, validate_stdout_kind,
    };
    use folio_formats::registry::ArtifactSink;
    use std::ffi::OsString;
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

    #[test]
    fn metadata_boolean_values_are_case_insensitive() {
        assert_eq!(
            parse_metadata("enabled=TrUe").unwrap(),
            ("enabled".into(), folio_formats::MetaValue::Bool(true))
        );
        assert_eq!(
            parse_metadata("disabled=FaLsE").unwrap(),
            ("disabled".into(), folio_formats::MetaValue::Bool(false))
        );
    }

    #[test]
    fn metadata_null_and_tilde_values_remain_strings() {
        assert_eq!(
            parse_metadata("empty=null").unwrap(),
            (
                "empty".into(),
                folio_formats::MetaValue::String("null".into())
            )
        );
        assert_eq!(
            parse_metadata("tilde=~").unwrap(),
            ("tilde".into(), folio_formats::MetaValue::String("~".into()))
        );
    }

    #[test]
    fn text_options_parse_for_output() {
        let cli = parse_args(
            [
                "-s",
                "--wrap=preserve",
                "--columns",
                "48",
                "-V",
                "title=Local",
                "-M",
                "draft=true",
                "-f",
                "json",
                "-t",
                "plain",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        assert!(cli.standalone);
        assert_eq!(cli.wrap, Some(folio_formats::writer::WrapMode::Preserve));
        assert_eq!(cli.columns, Some(48));
        assert_eq!(cli.variables, [("title".into(), "Local".into())]);
        assert!(matches!(
            cli.metadata.as_slice(),
            [(key, folio_formats::MetaValue::Bool(true))] if key == "draft"
        ));
        assert!(parse_args(["--wrap=other"].into_iter().map(OsString::from)).is_err());
        assert!(parse_args(["--columns=0"].into_iter().map(OsString::from)).is_err());
    }
}
