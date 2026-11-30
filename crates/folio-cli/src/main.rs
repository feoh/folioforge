use folio_formats::registry::{
    BufferedOutput, Direction, FormatOptions, FormatRegistry, OutputKind,
};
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
    list: Option<Direction>,
}

fn usage() -> String {
    format!(
        "folioforge {}\n\nUsage: folioforge [-f FORMAT] [-t FORMAT] [-o FILE] [OPTIONS] [FILE]\n\nOptions:\n  -f, --from FORMAT       Input format (overrides filename suffix)\n  -t, --to FORMAT         Output format (overrides output suffix)\n  -o, --output FILE       Output file; '-' means stdout\n  -s, --standalone        Produce standalone output where supported\n      --wrap MODE         Text wrapping: auto, none, or preserve\n      --columns N         Text output width (default: 72)\n      --list-input-formats\n      --list-output-formats\n  -h, --help              Print help\n  -V, --version           Print version",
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
        } else if !positional_only && (raw == "-V" || raw == "--version") {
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
            || cli.columns.is_some())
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

fn write_file_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| format!("invalid output path {}", path.display()))?;
    let mut temporary = None;
    for _ in 0..100 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = name.to_os_string();
        temp_name.push(format!(
            ".folioforge.{}.{}.tmp",
            std::process::id(),
            sequence
        ));
        let candidate = parent.join(temp_name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "cannot create output beside {}: {error}",
                    path.display()
                ));
            }
        }
    }
    let (temporary_path, mut file) =
        temporary.ok_or_else(|| "could not allocate a temporary output file".to_owned())?;
    let result = file.write_all(bytes).and_then(|()| file.flush());
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary_path);
        return Err(format!("failed writing output: {error}"));
    }
    if let Err(error) = fs::rename(&temporary_path, path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(format!("cannot install output {}: {error}", path.display()));
    }
    Ok(())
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
    let from = match from_spec {
        Some(format) => format,
        None => {
            let path = cli
                .input
                .as_deref()
                .filter(|path| path.as_os_str() != "-")
                .ok_or_else(|| "input format is required for stdin; use -f FORMAT".to_owned())?;
            let inferred = suffix_format(path, Direction::Input, &registry).ok_or_else(|| {
                format!(
                    "cannot infer input format from {}; use -f FORMAT",
                    path.display()
                )
            })?;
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
            let path = cli
                .output
                .as_deref()
                .filter(|path| path.as_os_str() != "-")
                .ok_or_else(|| "output format is required for stdout; use -t FORMAT".to_owned())?;
            let inferred = suffix_format(path, Direction::Output, &registry).ok_or_else(|| {
                format!(
                    "cannot infer output format from {}; use -t FORMAT",
                    path.display()
                )
            })?;
            (inferred, FormatOptions::default())
        }
    };
    to.1.standalone = cli.standalone;
    if let Some(wrap) = cli.wrap {
        to.1.wrap = wrap;
    }
    if let Some(columns) = cli.columns {
        to.1.columns = columns;
    }

    let input_bytes = read_input(cli.input.as_deref())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: input_base(cli.input.as_deref())?,
        allowed_roots: Vec::new(),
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
        .read(&input_bytes, &from.1, &mut context)
        .map_err(|error| error.to_string())?;
    let diagnostics = context.validate_document(&document);
    if !diagnostics.is_empty() {
        return Err(diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut output = BufferedOutput::default();
    registry
        .writer(&to.0)
        .map_err(|error| error.to_string())?
        .write(&document, &to.1, &mut context, &mut output)
        .map_err(|error| error.to_string())?;
    if !output.named.is_empty() {
        return Err("this CLI build does not yet install named artifact bundles".into());
    }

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
        io::stdout()
            .lock()
            .write_all(&output.main)
            .map_err(|error| format!("failed writing stdout: {error}"))?;
    } else if let Some(path) = cli.output.as_deref() {
        write_file_atomically(path, &output.main)?;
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
    use super::{OutputKind, parse_args, validate_stdout_kind};
    use std::ffi::OsString;

    #[test]
    fn binary_output_is_rejected_on_a_terminal() {
        assert!(validate_stdout_kind(OutputKind::Binary, true).is_err());
        assert!(validate_stdout_kind(OutputKind::Binary, false).is_ok());
        assert!(validate_stdout_kind(OutputKind::Text, true).is_ok());
    }

    #[test]
    fn text_options_parse_for_output() {
        let cli = parse_args(
            [
                "-s",
                "--wrap=preserve",
                "--columns",
                "48",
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
        assert!(parse_args(["--wrap=other"].into_iter().map(OsString::from)).is_err());
        assert!(parse_args(["--columns=0"].into_iter().map(OsString::from)).is_err());
    }
}
