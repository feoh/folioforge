//! Bounded native PDF output through explicit external document engines.
//!
//! Folioforge renders a native intermediate with an already-registered writer;
//! it never invokes Pandoc. Engines run directly (without a shell) in a private
//! per-conversion directory, with bounded elapsed time and output size.

use crate::registry::{
    ArtifactSink, BufferedOutput, FormatError, FormatOptions, FormatRegistry, OutputKind,
    PdfEngineOption, Writer,
};
use crate::writer::{InlineEvent, InlineStart, walk_document_inlines};
use folio_core::model::{Block, Document, Inline, MetaValue, Row};
use folio_core::resource::ConversionContext;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const ENGINE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ENGINE_OUTPUT: u64 = 128 * 1024 * 1024;
const MAX_DIAGNOSTIC_BYTES: usize = 32 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Intermediate {
    Latex,
    Context,
    Html,
    Ms,
    Typst,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct EngineRoute {
    engine: &'static str,
    intermediate: Intermediate,
    extension: &'static str,
}

const ROUTES: &[EngineRoute] = &[
    EngineRoute {
        engine: "pdflatex",
        intermediate: Intermediate::Latex,
        extension: "tex",
    },
    EngineRoute {
        engine: "xelatex",
        intermediate: Intermediate::Latex,
        extension: "tex",
    },
    EngineRoute {
        engine: "lualatex",
        intermediate: Intermediate::Latex,
        extension: "tex",
    },
    EngineRoute {
        engine: "latexmk",
        intermediate: Intermediate::Latex,
        extension: "tex",
    },
    EngineRoute {
        engine: "tectonic",
        intermediate: Intermediate::Latex,
        extension: "tex",
    },
    EngineRoute {
        engine: "context",
        intermediate: Intermediate::Context,
        extension: "tex",
    },
    EngineRoute {
        engine: "weasyprint",
        intermediate: Intermediate::Html,
        extension: "html",
    },
    EngineRoute {
        engine: "prince",
        intermediate: Intermediate::Html,
        extension: "html",
    },
    EngineRoute {
        engine: "wkhtmltopdf",
        intermediate: Intermediate::Html,
        extension: "html",
    },
    EngineRoute {
        engine: "pagedjs-cli",
        intermediate: Intermediate::Html,
        extension: "html",
    },
    EngineRoute {
        engine: "groff",
        intermediate: Intermediate::Ms,
        extension: "ms",
    },
    EngineRoute {
        engine: "pdfroff",
        intermediate: Intermediate::Ms,
        extension: "ms",
    },
    EngineRoute {
        engine: "typst",
        intermediate: Intermediate::Typst,
        extension: "typ",
    },
];

/// Document → PDF writer using the Pandoc 3.14 engine/intermediate route table.
pub struct PdfWriter;

impl Writer for PdfWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if !options.extensions.is_empty() {
            return Err(FormatError::new(
                "pdf",
                "PDF writer extensions are not supported",
            ));
        }
        if options.template.template.is_some()
            || options.template.data_dir.is_some()
            || !options.template.variables.is_empty()
            || !options.template.metadata.is_empty()
            || !options.template.before_body.is_empty()
            || !options.template.after_body.is_empty()
            || options.template.language.is_some()
        {
            return Err(FormatError::new(
                "pdf",
                "PDF template options are not supported by this writer",
            ));
        }

        let mut has_image = false;
        let mut has_raw_inline = false;
        let mut has_math = false;
        walk_document_inlines(document, &mut |event| {
            match event {
                InlineEvent::Start(InlineStart::Image(..)) => has_image = true,
                InlineEvent::Raw(..) => has_raw_inline = true,
                InlineEvent::Math(..) => has_math = true,
                _ => {}
            }
            Ok::<(), std::convert::Infallible>(())
        })
        .expect("infallible inline visitor");
        if has_image {
            return Err(FormatError::new(
                "pdf",
                "images are not supported until referenced media can be staged into the isolated engine directory",
            ));
        }
        let route = resolve_route(options.pdf_engine.as_deref())?;
        if !options.pdf_engine_options.is_empty()
            && !matches!(route.engine, "pdflatex" | "xelatex" | "lualatex")
        {
            return Err(FormatError::new(
                "pdf",
                "--pdf-engine-opt is supported only for pdflatex, xelatex, and lualatex routes",
            ));
        }
        if has_raw_inline || document_has_raw_block(document) {
            return Err(FormatError::new(
                "pdf",
                "raw markup is unsupported because PDF engines execute intermediate source",
            ));
        }
        if has_math
            && matches!(
                route.intermediate,
                Intermediate::Latex | Intermediate::Context
            )
        {
            return Err(FormatError::new(
                "pdf",
                "math is unsupported with TeX-based PDF engines until engine input is sandboxed",
            ));
        }
        let intermediate = render_intermediate(document, options, route, context)?;
        let temp = TempDir::create().map_err(|error| {
            FormatError::new(
                "pdf",
                format!("cannot create isolated engine directory: {error}"),
            )
        })?;
        let input_name = format!("document.{}", route.extension);
        let input_path = temp.path.join(&input_name);
        let output_path = temp.path.join("document.pdf");
        fs::write(&input_path, &intermediate).map_err(|error| {
            FormatError::new(
                "pdf",
                format!("cannot write intermediate document: {error}"),
            )
        })?;

        let executable = options.pdf_engine.as_deref().unwrap_or(route.engine);
        run_engine_with_options(
            executable,
            route.engine,
            &input_name,
            temp.path.as_path(),
            &options.pdf_engine_options,
        )?;
        let metadata = fs::metadata(&output_path).map_err(|error| {
            FormatError::new(
                "pdf",
                format!("{} did not produce document.pdf: {error}", route.engine),
            )
        })?;
        if metadata.len() == 0 || metadata.len() > MAX_ENGINE_OUTPUT {
            return Err(FormatError::new(
                "pdf",
                format!("{} produced an empty or oversized PDF", route.engine),
            ));
        }
        let mut pdf = Vec::with_capacity(metadata.len() as usize);
        File::open(&output_path)
            .and_then(|file| file.take(MAX_ENGINE_OUTPUT + 1).read_to_end(&mut pdf))
            .map_err(|error| FormatError::new("pdf", format!("cannot read engine PDF: {error}")))?;
        if pdf.len() as u64 > MAX_ENGINE_OUTPUT || !pdf.starts_with(b"%PDF-") {
            return Err(FormatError::new(
                "pdf",
                format!("{} produced invalid or oversized PDF output", route.engine),
            ));
        }
        sink.write_main(&pdf)
            .map_err(|error| FormatError::new("pdf", format!("failed writing PDF output: {error}")))
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

fn resolve_route(engine: Option<&str>) -> Result<EngineRoute, FormatError> {
    let executable = engine.unwrap_or("pdflatex");
    let name = Path::new(executable)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(executable)
        .to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    ROUTES
        .iter()
        .copied()
        .find(|route| route.engine == name)
        .ok_or_else(|| {
            FormatError::new(
                "pdf",
                format!("unsupported PDF engine {executable:?}; choose a documented engine"),
            )
        })
}

fn render_intermediate(
    document: &Document,
    options: &FormatOptions,
    route: EngineRoute,
    context: &mut ConversionContext,
) -> Result<Vec<u8>, FormatError> {
    let name = match route.intermediate {
        Intermediate::Latex => "latex",
        Intermediate::Context => "context",
        Intermediate::Html => "html5",
        Intermediate::Ms => "ms",
        Intermediate::Typst => "typst",
    };
    let registry = FormatRegistry::builtins();
    let mut intermediate_options = options.clone();
    // The native Typst adapter intentionally emits fragments only; Typst's
    // compiler supplies the document page context for top-level markup.
    intermediate_options.standalone = route.intermediate != Intermediate::Typst;
    intermediate_options.pdf_engine =
        (route.intermediate == Intermediate::Ms).then(|| route.engine.to_owned());
    let mut output = BufferedOutput::default();
    registry
        .writer(name)?
        .write(document, &intermediate_options, context, &mut output)?;
    if route.intermediate == Intermediate::Latex {
        let source = String::from_utf8(output.main).map_err(|error| {
            FormatError::new(
                "pdf",
                format!("LaTeX writer returned invalid UTF-8: {error}"),
            )
        })?;
        let marker = "\\begin{document}";
        if !source.contains(marker) {
            return Err(FormatError::new(
                "pdf",
                "standalone LaTeX intermediate has no document body",
            ));
        }
        output.main = source
            .replacen(
                marker,
                "\\setcounter{secnumdepth}{-\\maxdimen}\n\\begin{document}",
                1,
            )
            .into_bytes();
    }
    if route.intermediate == Intermediate::Ms {
        // groff drops these characters, so text after one could become the
        // start of a line, and a request such as `.so` would read a file.
        // Removing them here would do the same; `\&` prints nothing but keeps
        // its place.
        let mut source = Vec::with_capacity(output.main.len());
        for byte in output.main {
            if byte < b' ' && !matches!(byte, b'\n' | b'\t') {
                source.extend_from_slice(b"\\&");
            } else {
                source.push(byte);
            }
        }
        output.main = source;
    }
    if route.intermediate == Intermediate::Typst {
        let source = String::from_utf8(output.main).map_err(|error| {
            FormatError::new(
                "pdf",
                format!("Typst writer returned invalid UTF-8: {error}"),
            )
        })?;
        output.main = format!("#set page(paper: \"us-letter\")\n{source}").into_bytes();
    }
    if !output.named.is_empty() {
        return Err(FormatError::new(
            "pdf",
            "PDF route cannot yet stage named intermediate artifacts",
        ));
    }
    Ok(output.main)
}

fn document_has_raw_block(document: &Document) -> bool {
    blocks_have_raw_markup(&document.blocks) || document.metadata.values().any(meta_has_raw_block)
}

fn meta_has_raw_block(value: &MetaValue) -> bool {
    match value {
        MetaValue::Map(values) => values.values().any(meta_has_raw_block),
        MetaValue::List(values) => values.iter().any(meta_has_raw_block),
        MetaValue::Blocks(blocks) => blocks_have_raw_markup(blocks),
        MetaValue::Inlines(inlines) => inlines_have_raw_block(inlines),
        MetaValue::Bool(_) | MetaValue::String(_) => false,
    }
}

fn blocks_have_raw_markup(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
            inlines_have_raw_block(inlines)
        }
        Block::LineBlock(lines) => lines.iter().any(|line| inlines_have_raw_block(line)),
        Block::RawBlock(_, _) => true,
        Block::BlockQuote(children) | Block::Div(_, children) => blocks_have_raw_markup(children),
        Block::OrderedList(_, items) | Block::BulletList(items) => {
            items.iter().any(|item| blocks_have_raw_markup(item))
        }
        Block::DefinitionList(items) => items.iter().any(|(term, definitions)| {
            inlines_have_raw_block(term)
                || definitions
                    .iter()
                    .any(|definition| blocks_have_raw_markup(definition))
        }),
        Block::Table(table) => {
            inlines_have_raw_block(table.caption.short.as_deref().unwrap_or_default())
                || blocks_have_raw_markup(&table.caption.long)
                || rows_have_raw_markup(&table.head.rows)
                || table.bodies.iter().any(|body| {
                    rows_have_raw_markup(&body.intermediate_head)
                        || rows_have_raw_markup(&body.body_rows)
                })
                || rows_have_raw_markup(&table.foot.rows)
        }
        Block::Figure(_, caption, content) => {
            inlines_have_raw_block(caption.short.as_deref().unwrap_or_default())
                || blocks_have_raw_markup(&caption.long)
                || blocks_have_raw_markup(content)
        }
        Block::CodeBlock(_, _) | Block::HorizontalRule => false,
    })
}

fn rows_have_raw_markup(rows: &[Row]) -> bool {
    rows.iter().any(|row| {
        row.cells
            .iter()
            .any(|cell| blocks_have_raw_markup(&cell.blocks))
    })
}

fn inlines_have_raw_block(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => inlines_have_raw_block(children),
        Inline::Cite(citations, children) => {
            inlines_have_raw_block(children)
                || citations.iter().any(|citation| {
                    inlines_have_raw_block(&citation.prefix)
                        || inlines_have_raw_block(&citation.suffix)
                })
        }
        Inline::Note(blocks) => blocks_have_raw_markup(blocks),
        Inline::Str(_)
        | Inline::Code(_, _)
        | Inline::Math(_, _)
        | Inline::RawInline(_, _)
        | Inline::Space
        | Inline::SoftBreak
        | Inline::LineBreak => false,
    })
}

fn run_engine_with_options(
    executable: &str,
    engine: &str,
    input: &str,
    cwd: &Path,
    options: &[PdfEngineOption],
) -> Result<(), FormatError> {
    run_engine_with_timeout_options(executable, engine, input, cwd, options, ENGINE_TIMEOUT)
}

#[cfg(all(test, unix))]
fn run_engine_with_timeout(
    executable: &str,
    engine: &str,
    input: &str,
    cwd: &Path,
    timeout: Duration,
) -> Result<(), FormatError> {
    run_engine_with_timeout_options(executable, engine, input, cwd, &[], timeout)
}

fn run_engine_with_timeout_options(
    executable: &str,
    engine: &str,
    input: &str,
    cwd: &Path,
    options: &[PdfEngineOption],
    timeout: Duration,
) -> Result<(), FormatError> {
    let output = "document.pdf";
    let path = Path::new(executable);
    // A path containing a directory is relative to the caller, not the private
    // engine directory. Bare engine names must remain subject to PATH lookup.
    let command_path = if !path.is_absolute()
        && path
            .parent()
            .is_some_and(|parent| !parent.as_os_str().is_empty())
    {
        std::path::absolute(path).map_err(|error| {
            FormatError::new(
                "pdf",
                format!("cannot resolve PDF engine path {executable:?}: {error}"),
            )
        })?
    } else {
        path.to_path_buf()
    };
    let mut command = Command::new(command_path);
    command.current_dir(cwd).stdin(Stdio::null());
    match engine {
        "pdflatex" | "xelatex" | "lualatex" => {
            command.args([
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory=.",
            ]);
            for option in options {
                command.arg(match option {
                    PdfEngineOption::FileLineError => "-file-line-error",
                    PdfEngineOption::Synctex(false) => "-synctex=0",
                    PdfEngineOption::Synctex(true) => "-synctex=1",
                });
            }
            command.arg(input);
        }
        "latexmk" => {
            command.args(["-pdf", "-interaction=nonstopmode", "-halt-on-error", input]);
        }
        "tectonic" => {
            command.args(["--untrusted", "--outdir", ".", input]);
        }
        "context" => {
            command.args(["--batchmode", "--nonstopmode", input]);
        }
        "weasyprint" => {
            command.args([input, output]);
        }
        "prince" => {
            command.args([input, "-o", output]);
        }
        "wkhtmltopdf" => {
            command.args(["--quiet", input, output]);
        }
        "pagedjs-cli" => {
            command.args([input, "-o", output]);
        }
        "groff" => {
            command.args(["-e", "-Tpdf", "-ms", input]);
        }
        "pdfroff" => {
            command.args(["-ms", input]);
        }
        "typst" => {
            command.args(["compile", input, output]);
        }
        _ => {
            return Err(FormatError::new(
                "pdf",
                "internal error: unknown engine route",
            ));
        }
    }
    let capture_stdout = !matches!(engine, "groff" | "pdfroff");
    if capture_stdout {
        command.stdout(Stdio::piped());
    } else {
        let pdf_stdout = File::create(cwd.join(output)).map_err(|error| {
            FormatError::new("pdf", format!("cannot create {engine} PDF output: {error}"))
        })?;
        command.stdout(Stdio::from(pdf_stdout));
    }
    command.stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| {
        FormatError::new(
            "pdf",
            format!("PDF engine {executable:?} is unavailable or could not start: {error}"),
        )
    })?;
    let stdout_reader = child
        .stdout
        .take()
        .map(|stdout| thread::spawn(move || read_diagnostic(stdout)));
    let stderr = child.stderr.take().expect("stderr is piped");
    let stderr_reader = thread::spawn(move || read_diagnostic(stderr));
    let started = Instant::now();
    let status = loop {
        if directory_size(cwd).map_or(true, |size| size > MAX_ENGINE_OUTPUT) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(stdout_reader) = stdout_reader {
                let _ = stdout_reader.join();
            }
            let _ = stderr_reader.join();
            return Err(FormatError::new(
                "pdf",
                format!("PDF engine {engine:?} exceeded the output size limit"),
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(stdout_reader) = stdout_reader {
                    let _ = stdout_reader.join();
                }
                let _ = stderr_reader.join();
                return Err(FormatError::new(
                    "pdf",
                    format!(
                        "PDF engine {engine:?} exceeded the {} ms time limit",
                        timeout.as_millis()
                    ),
                ));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(stdout_reader) = stdout_reader {
                    let _ = stdout_reader.join();
                }
                let _ = stderr_reader.join();
                return Err(FormatError::new(
                    "pdf",
                    format!("failed waiting for {engine}: {error}"),
                ));
            }
        }
    };
    let stdout = stdout_reader
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let diagnostic = if stderr.is_empty() { stdout } else { stderr };
        return Err(FormatError::new(
            "pdf",
            format!(
                "PDF engine {engine:?} failed ({status}): {}",
                String::from_utf8_lossy(&diagnostic).trim()
            ),
        ));
    }
    Ok(())
}

fn directory_size(path: &Path) -> io::Result<u64> {
    let mut total = 0u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            total = total
                .checked_add(directory_size(&entry.path())?)
                .ok_or_else(|| io::Error::other("engine output size overflow"))?;
        } else if file_type.is_file() {
            total = total
                .checked_add(entry.metadata()?.len())
                .ok_or_else(|| io::Error::other("engine output size overflow"))?;
        }
    }
    Ok(total)
}

fn read_diagnostic(mut reader: impl Read) -> Vec<u8> {
    let mut retained = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let remaining = MAX_DIAGNOSTIC_BYTES.saturating_sub(retained.len());
                retained.extend_from_slice(&buffer[..count.min(remaining)]);
            }
        }
    }
    retained
}

struct TempDir {
    path: PathBuf,
}
impl TempDir {
    fn create() -> io::Result<Self> {
        let root = std::env::temp_dir();
        for _ in 0..100 {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("folioforge-pdf-{}-{sequence}", std::process::id()));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = fs::DirBuilder::new();
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate private directory",
        ))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::{Intermediate, ROUTES, resolve_route};

    #[test]
    fn every_documented_engine_has_a_route() {
        let names = [
            "pdflatex",
            "xelatex",
            "lualatex",
            "latexmk",
            "tectonic",
            "context",
            "weasyprint",
            "prince",
            "wkhtmltopdf",
            "pagedjs-cli",
            "groff",
            "pdfroff",
            "typst",
        ];
        assert_eq!(ROUTES.len(), names.len());
        for name in names {
            assert_eq!(resolve_route(Some(name)).unwrap().engine, name);
        }
    }

    #[test]
    fn absolute_engine_paths_select_by_basename() {
        assert_eq!(
            resolve_route(Some("/opt/tools/pdflatex"))
                .unwrap()
                .intermediate,
            Intermediate::Latex
        );
        assert!(resolve_route(Some("unlisted-engine")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_executable_suffix_is_accepted() {
        assert_eq!(
            resolve_route(Some(r"C:\tools\PDFlatex.EXE"))
                .unwrap()
                .intermediate,
            Intermediate::Latex
        );
    }
}

#[cfg(all(test, unix))]
#[path = "../tests/compat/pdf/writer/tests.rs"]
mod process_tests;
