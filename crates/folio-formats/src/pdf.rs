//! Bounded native PDF output through explicit external document engines.
//!
//! Folioforge renders a native intermediate with an already-registered writer;
//! it never invokes Pandoc. Engines run directly (without a shell) in a private
//! per-conversion directory, with bounded elapsed time and output size.

mod advice;
mod copied_strings;
mod images;
mod math_languages;
mod pdf_page;
mod svg;
mod tex_math;
mod untrusted;

use self::math_languages::{Formulas, Language};
use crate::registry::{
    ArtifactSink, BufferedOutput, ExtensionOverride, FormatError, FormatOptions, FormatRegistry,
    OutputKind, PdfEngineOption, Writer,
};
use crate::walk::{self, Part};
use crate::writer::{InlineEvent, InlineStart, walk_document_inlines};
use folio_core::model::{DiagnosticCode, Document, Inline, MathType, MetaValue};
use folio_core::resource::ConversionContext;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const ENGINE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ENGINE_OUTPUT: u64 = 128 * 1024 * 1024;
/// Most memory of `rsvg-convert`, and of the engines that draw SVG images
/// themselves or read PDF images. A filter in a small image can take any amount.
const MAX_CONVERTER_MEMORY: u64 = 2 << 30;
const MAX_ENGINE_MEMORY: u64 = 4 << 30;
/// The program of librsvg that turns SVG images into PDF.
const CONVERTER: &str = "rsvg-convert";
const MAX_DIAGNOSTIC_BYTES: usize = 32 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Intermediate {
    Latex,
    Beamer,
    Context,
    Html,
    Ms,
    Typst,
}

impl Intermediate {
    fn is_latex(self) -> bool {
        matches!(self, Self::Latex | Self::Beamer)
    }

    fn writer(self) -> &'static str {
        match self {
            Self::Latex => "latex",
            Self::Beamer => "beamer",
            Self::Context => "context",
            Self::Html => "html5",
            Self::Ms => "ms",
            Self::Typst => "typst",
        }
    }
}

/// Formats that a PDF can be made from. The first route of each has the
/// engine that is used unless another is asked for.
fn intermediate_named(format: &str) -> Option<Intermediate> {
    Some(match format {
        "latex" => Intermediate::Latex,
        "beamer" => Intermediate::Beamer,
        "context" => Intermediate::Context,
        "html" | "html5" => Intermediate::Html,
        "ms" => Intermediate::Ms,
        "typst" => Intermediate::Typst,
        _ => return None,
    })
}

/// The format to make a PDF from with this engine, or with the default one if
/// a format is requested. The message says what does not go together.
pub fn intermediate_format(
    engine: Option<&str>,
    requested: Option<&str>,
) -> Result<&'static str, String> {
    let Some(format) = requested else {
        let route = resolve_route(engine, None).map_err(|error| error.message)?;
        return Ok(route.intermediate.writer());
    };
    if let Some(engine) = engine {
        let route = resolve_route(Some(engine), None).map_err(|error| error.message)?;
        if intermediate_named(format).is_none_or(|wanted| !route.can_read(wanted)) {
            return Err(format!(
                "pdf-engine {engine} is not compatible with output format {format}"
            ));
        }
    }
    intermediate_named(format)
        .map(Intermediate::writer)
        .ok_or_else(|| format!("cannot produce pdf output from {format}"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct EngineRoute {
    engine: &'static str,
    intermediate: Intermediate,
    extension: &'static str,
    /// Whether the user named a directory together with the engine.
    is_given_as_path: bool,
}

impl EngineRoute {
    /// Whether Folioforge itself runs TeX, with the same arguments for each of
    /// these engines. The `-dev` engines are the same programs with the next
    /// release of LaTeX.
    fn runs_tex(&self) -> bool {
        matches!(
            self.engine,
            "pdflatex" | "pdflatex-dev" | "xelatex" | "lualatex" | "lualatex-dev"
        )
    }

    /// The formula as it may go to an engine that reads TeX, or what in it is
    /// not supported.
    fn serialized_math(&self, kind: MathType, source: &str) -> Result<String, String> {
        if self.intermediate == Intermediate::Context {
            tex_math::serialized_for_context(kind, source)
        } else {
            tex_math::serialized(kind, source)
        }
    }

    /// Whether the source for the engine has formulas in TeX.
    fn has_tex_formulas(&self) -> bool {
        self.intermediate.is_latex() || self.intermediate == Intermediate::Context
    }

    fn can_read(&self, format: Intermediate) -> bool {
        self.intermediate == format || self.intermediate.is_latex() && format.is_latex()
    }
}

const ROUTES: &[EngineRoute] = &[
    EngineRoute {
        engine: "pdflatex",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "pdflatex-dev",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "xelatex",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "lualatex",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "lualatex-dev",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "latexmk",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "tectonic",
        intermediate: Intermediate::Latex,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "context",
        intermediate: Intermediate::Context,
        extension: "tex",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "weasyprint",
        intermediate: Intermediate::Html,
        extension: "html",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "prince",
        intermediate: Intermediate::Html,
        extension: "html",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "wkhtmltopdf",
        intermediate: Intermediate::Html,
        extension: "html",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "pagedjs-cli",
        intermediate: Intermediate::Html,
        extension: "html",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "groff",
        intermediate: Intermediate::Ms,
        extension: "ms",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "pdfroff",
        intermediate: Intermediate::Ms,
        extension: "ms",
        is_given_as_path: false,
    },
    EngineRoute {
        engine: "typst",
        intermediate: Intermediate::Typst,
        extension: "typ",
        is_given_as_path: false,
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
        write_within(document, options, context, sink, MAX_ENGINE_OUTPUT)
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

/// Write a PDF. The engine gets at most `max_input` bytes, images included.
fn write_within(
    document: &Document,
    options: &FormatOptions,
    context: &mut ConversionContext,
    sink: &mut dyn ArtifactSink,
    max_input: u64,
) -> Result<(), FormatError> {
    if !options.extensions.is_empty() && options.pdf_intermediate.is_none() {
        return Err(FormatError::new(
            "pdf",
            "PDF writer extensions are not supported",
        ));
    }
    let mut image_count = 0;
    let route = resolve_route(
        options.pdf_engine.as_deref(),
        options.pdf_intermediate.as_deref(),
    )?;
    walk_document_inlines(document, &mut |event| {
        if matches!(event, InlineEvent::Start(InlineStart::Image(..))) {
            image_count += 1;
        }
        Ok::<(), FormatError>(())
    })?;
    if !options.pdf_engine_options.is_empty() && !route.runs_tex() {
        return Err(FormatError::new(
            "pdf",
            "--pdf-engine-opt is supported only for pdflatex, xelatex, and lualatex routes and their -dev variants",
        ));
    }
    images::check_references(image_count, context)?;
    let mut engine_document = untrusted::without_outside_references(
        document,
        &options.template.metadata,
        route.intermediate,
        context,
    );
    let images = if image_count == 0 {
        Vec::new()
    } else {
        images::stage(&mut engine_document, document, route, context)?
    };
    if route.has_tex_formulas() {
        serialize_math(&mut engine_document, route);
    }
    let intermediate = render_intermediate(&engine_document, options, route, context)?;
    check_input_size(&intermediate, &images, max_input)?;
    check_engine_source(engine_document, &intermediate, options, route, context)?;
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

    let deadline = Instant::now() + ENGINE_TIMEOUT;
    for image in images {
        if let Some(original) = &image.to_convert {
            convert_drawing(CONVERTER, &image, original, route, &temp.path, deadline)?;
            continue;
        }
        fs::write(temp.path.join(&image.name), &image.bytes)
            .map_err(|error| FormatError::new("pdf", format!("cannot stage PDF image: {error}")))?;
    }

    let executable = options.pdf_engine.as_deref().unwrap_or(route.engine);
    let page_arguments = page_arguments(route, document, options);
    for runs in 1.. {
        run_engine_with_timeout_options(
            executable,
            route.engine,
            &input_name,
            temp.path.as_path(),
            &options.pdf_engine_options,
            &page_arguments,
            deadline.saturating_duration_since(Instant::now()),
        )
        .map_err(|error| with_advice(error, route, &temp.path, &intermediate))?;
        if runs >= tex_runs(route, &temp.path) {
            break;
        }
    }
    // For a document without pages, pdfTeX leaves an empty file, which
    // Pandoc passes on. XeTeX leaves none, and Pandoc fails.
    if route.intermediate.is_latex()
        && fs::metadata(&output_path).is_ok_and(|metadata| metadata.len() == 0)
        && tex_log(&temp.path)
            .lines()
            .any(|line| line == "No pages of output.")
    {
        return sink.write_main(&[]).map_err(|error| {
            FormatError::new("pdf", format!("failed writing PDF output: {error}"))
        });
    }
    let metadata = fs::metadata(&output_path).map_err(|error| FormatError {
        engine_status: Some(43),
        ..FormatError::new(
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
    if route.intermediate.is_latex()
        && let Some(warning) = advice::for_missing_characters(
            &tex_log(&temp.path),
            route,
            &intermediate,
            &advice::installed_fonts,
        )
    {
        context.warn(DiagnosticCode::SourceMistake, warning, None);
    }
    sink.write_main(&pdf)
        .map_err(|error| FormatError::new("pdf", format!("failed writing PDF output: {error}")))
}

/// Say what the user can do about an engine that failed or is missing. Of the
/// log of TeX only the error is shown.
fn with_advice(
    mut error: FormatError,
    route: EngineRoute,
    directory: &Path,
    intermediate: &[u8],
) -> FormatError {
    let advice = match error.engine_status {
        Some(47) => Some(advice::for_missing_engine(route)),
        Some(43) if route.intermediate.is_latex() => {
            // What the engine prints is kept only in part, so that the error
            // may be missing there.
            let Some(problem) = advice::tex_error(&tex_log(directory)) else {
                return error;
            };
            error.message = format!("{} could not make the PDF:\n{problem}", route.engine);
            advice::for_tex_error(&problem, route, intermediate, &advice::installed_fonts)
        }
        _ => None,
    };
    if let Some(advice) = advice {
        error.message.push_str("\n\n");
        error.message.push_str(&advice);
    }
    error
}

fn resolve_route(engine: Option<&str>, format: Option<&str>) -> Result<EngineRoute, FormatError> {
    let format = format
        .map(|name| {
            intermediate_named(name).ok_or_else(|| {
                FormatError::new("pdf", format!("cannot produce pdf output from {name}"))
            })
        })
        .transpose()?;
    let Some(executable) = engine else {
        let format = format.unwrap_or(Intermediate::Latex);
        let mut route = *ROUTES
            .iter()
            .find(|route| route.can_read(format))
            .expect("every intermediate has an engine");
        route.intermediate = format;
        return Ok(route);
    };
    let name = Path::new(executable)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(executable);
    let name = match name
        .len()
        .checked_sub(4)
        .and_then(|at| name.split_at_checked(at))
    {
        Some((stem, extension)) if extension.eq_ignore_ascii_case(".exe") => stem,
        _ => name,
    };
    let mut route = ROUTES
        .iter()
        .copied()
        .find(|route| route.engine == name)
        .ok_or_else(|| {
            FormatError::new(
                "pdf",
                format!("unsupported PDF engine {executable:?}; choose a documented engine"),
            )
        })?;
    route.is_given_as_path = Path::new(executable)
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty());
    if let Some(format) = format {
        if !route.can_read(format) {
            return Err(FormatError::new(
                "pdf",
                format!("{} cannot read {}", route.engine, format.writer()),
            ));
        }
        route.intermediate = format;
    }
    Ok(route)
}

/// Replace every supported formula by what `tex_math` makes of it, also one
/// that is raw TeX, such as `align` in Markdown. The others stay, and
/// `check_raw_and_math` refuses those that the engine would get.
fn serialize_math(document: &mut Document, route: EngineRoute) {
    walk::document(document, &mut |part| {
        let (source, serialized) = match part {
            Part::Inline(Inline::Math(kind, source)) => {
                let serialized = route.serialized_math(*kind, source);
                (source, serialized)
            }
            Part::RawBlock(format, source) | Part::Inline(Inline::RawInline(format, source))
                if route.intermediate.is_latex() && is_tex(format) =>
            {
                let serialized = tex_math::serialized_environment(source);
                (source, serialized)
            }
            _ => return,
        };
        if let Ok(serialized) = serialized {
            *source = serialized;
        }
    });
}

fn is_tex(format: &str) -> bool {
    ["latex", "tex"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

fn validate_engine_math(
    route: EngineRoute,
    kind: MathType,
    source: &str,
) -> Result<(), FormatError> {
    if !route.has_tex_formulas() {
        return Ok(());
    }
    let problem = match route.serialized_math(kind, source) {
        // Only a formula that the serializer wrote is the same after it.
        Ok(serialized) if serialized == source => return Ok(()),
        Ok(_) => "the formula was not serialized".to_owned(),
        Err(problem) => problem,
    };
    Err(FormatError::new(
        "pdf",
        format!("math is unsupported outside the PDF formula subset: {problem}"),
    ))
}

fn render_intermediate(
    document: &Document,
    options: &FormatOptions,
    route: EngineRoute,
    context: &mut ConversionContext,
) -> Result<Vec<u8>, FormatError> {
    let name = route.intermediate.writer();
    let document = &copied_strings::guarded(document, options, route, context)?;
    let registry = FormatRegistry::builtins();
    let mut intermediate_options = options.clone();
    intermediate_options.standalone = true;
    intermediate_options.project_section_options(name);
    // As in Pandoc, TeX gets quotes and dashes as characters, whatever the
    // format asks for, unless the engine is named with its path. Babel takes
    // the backticks of TeX quotes for commands in some languages.
    let is_path = |engine: &String| engine.contains(std::path::is_separator);
    if (route.intermediate.is_latex() || route.intermediate == Intermediate::Context)
        && !options.pdf_engine.as_ref().is_some_and(is_path)
    {
        intermediate_options.extensions.push(ExtensionOverride {
            name: "smart".to_owned(),
            enabled: false,
        });
    }
    intermediate_options.pdf_engine =
        (route.intermediate == Intermediate::Ms).then(|| route.engine.to_owned());
    let mut output = BufferedOutput::default();
    registry
        .writer(name)?
        .write(document, &intermediate_options, context, &mut output)?;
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
    if !output.named.is_empty() {
        return Err(FormatError::new(
            "pdf",
            "PDF route cannot yet stage named intermediate artifacts",
        ));
    }
    Ok(output.main)
}

/// Refuse input for the engine that is too large. Escaping can make the text
/// of a small document many times longer.
fn check_input_size(
    intermediate: &[u8],
    images: &[images::StagedImage],
    limit: u64,
) -> Result<(), FormatError> {
    let bytes = images
        .iter()
        .map(|image| image.bytes.len() as u64)
        .fold(intermediate.len() as u64, u64::saturating_add);
    if bytes > limit {
        return Err(FormatError::new(
            "pdf",
            "PDF engine input byte limit exceeded",
        ));
    }
    Ok(())
}

/// Refuse a document whose own source the engine would execute.
fn check_engine_source(
    mut document: Document,
    intermediate: &[u8],
    options: &FormatOptions,
    route: EngineRoute,
    context: &mut ConversionContext,
) -> Result<(), FormatError> {
    let formulas = formulas(&document, intermediate, route);
    let mut problem = None;
    document.metadata.retain(|name, value| {
        let checked = check_field(name, value, &formulas, options, route);
        let is_safe = checked.is_ok();
        if let Err(error) = checked {
            problem.get_or_insert(error);
        }
        is_safe
    });
    check_raw_and_math(&document, route)?;
    if formulas.exist {
        let template = &options.template;
        // The writer reads these also without the field of the document.
        let languages = LANGUAGE_FIELDS.iter().flat_map(|name| {
            let from_variables = template.variables.texts(name);
            let from_metadata = template
                .metadata
                .iter()
                .filter(move |(field, _)| field == name);
            from_variables
                .into_iter()
                .map(|language| language.render(None))
                .chain(from_metadata.flat_map(|(_, value)| tex_math::words(value)))
                .map(|language| named_language(name, language))
        });
        let language = template.language.clone().map(Language::Tag);
        check_languages(
            &formulas,
            languages
                .chain(language)
                .chain(attribute_languages(&document)),
        )?;
    }
    let Some(error) = problem else {
        return Ok(());
    };
    // Most metadata, such as `references`, is not for the template. If the
    // engine is given the same source without it, it cannot do harm.
    let warnings = context.take_warnings();
    let without_fields = render_intermediate(&document, options, route, context);
    context.take_warnings();
    for warning in warnings {
        context.warn(warning.code, warning.message, warning.cause);
    }
    if without_fields? == intermediate {
        Ok(())
    } else {
        Err(error)
    }
}

/// Check one field of the metadata.
fn check_field(
    name: &str,
    value: &MetaValue,
    formulas: &Formulas,
    options: &FormatOptions,
    route: EngineRoute,
) -> Result<(), FormatError> {
    let mut field = Document::empty();
    field.metadata.insert(name.to_owned(), value.clone());
    check_raw_and_math(&field, route)?;
    check_languages(formulas, attribute_languages(&field).into_iter())?;
    if LANGUAGE_FIELDS.contains(&name) {
        let languages = tex_math::words(value).into_iter();
        check_languages(
            formulas,
            languages.map(|language| named_language(name, language)),
        )?;
    }
    let is_trusted = options
        .template
        .metadata
        .iter()
        .any(|(field, _)| field == name);
    if formulas.exist && !is_trusted && !tex_math::is_safe_setting(name, value) {
        return Err(FormatError::new(
            "pdf",
            format!(
                "math is unsupported with this value of the metadata field {name:?}, which could change what a formula means; -V {name}=VALUE on the command line is accepted"
            ),
        ));
    }
    Ok(())
}

/// Settings of the template that hold languages.
const LANGUAGE_FIELDS: &[&str] = &["lang", "babel-lang", "babel-otherlangs"];

/// Only `lang` has a tag. The others go to `babel` as they are.
fn named_language(field: &str, language: String) -> Language {
    if field == "lang" {
        Language::Tag(language)
    } else {
        Language::BabelName(language)
    }
}

/// The languages that parts of the document name.
fn attribute_languages(document: &Document) -> Vec<Language> {
    let mut languages = Vec::new();
    walk::document(&mut document.clone(), &mut |part| {
        let (Part::Inline(Inline::Span(attr, _)) | Part::BlockAttributes(attr)) = part else {
            return;
        };
        languages.extend(
            attr.key_values
                .iter()
                .filter(|(name, _)| name == "lang")
                .map(|(_, language)| Language::Tag(language.clone())),
        );
    });
    languages
}

fn check_languages(
    formulas: &Formulas,
    mut languages: impl Iterator<Item = Language>,
) -> Result<(), FormatError> {
    match languages.find_map(|language| formulas.problem_with(&language)) {
        None => Ok(()),
        Some(problem) => Err(FormatError::new("pdf", problem)),
    }
}

/// The formulas that `babel` could change. Only LaTeX engines load it.
fn formulas(document: &Document, intermediate: &[u8], route: EngineRoute) -> Formulas {
    let mut formulas = Formulas::new(route.engine, intermediate);
    if route.intermediate.is_latex() {
        walk::document(&mut document.clone(), &mut |part| match part {
            Part::Inline(Inline::Math(_, source)) => formulas.add(source),
            Part::RawBlock(format, source) | Part::Inline(Inline::RawInline(format, source))
                if is_serialized_environment(route, format, source) =>
            {
                formulas.add(source);
            }
            _ => {}
        });
    }
    formulas
}

fn check_raw_and_math(document: &Document, route: EngineRoute) -> Result<(), FormatError> {
    if has_raw_markup(document, route) {
        return Err(FormatError::new(
            "pdf",
            "raw markup is unsupported because PDF engines execute intermediate source",
        ));
    }
    walk_document_inlines(document, &mut |event| {
        if let InlineEvent::Math(kind, source) = event {
            validate_engine_math(route, kind, source)?;
        }
        Ok::<(), FormatError>(())
    })
}

/// Whether raw TeX is a formula that `serialize_math` wrote.
fn is_serialized_environment(route: EngineRoute, format: &str, source: &str) -> bool {
    route.intermediate.is_latex()
        && is_tex(format)
        && tex_math::serialized_environment(source).is_ok_and(|serialized| serialized == source)
}

/// Whether the document has raw markup that the writer of the intermediate
/// copies, other than formulas written anew. It leaves out raw markup of every
/// other format.
fn has_raw_markup(document: &Document, route: EngineRoute) -> bool {
    let is_copied = |format: &str| {
        let format = format.to_ascii_lowercase();
        match route.intermediate {
            Intermediate::Latex => is_tex(&format),
            Intermediate::Beamer => is_tex(&format) || format == "beamer",
            Intermediate::Context => matches!(format.as_str(), "context" | "tex"),
            // The HTML writer takes TeX environments for math.
            Intermediate::Html => {
                format.starts_with("html")
                    || matches!(
                        format.as_str(),
                        "slidy" | "s5" | "slideous" | "dzslides" | "revealjs" | "latex" | "tex"
                    )
            }
            Intermediate::Ms => format == "ms",
            Intermediate::Typst => format == "typst",
        }
    };
    let mut found = false;
    walk::document(&mut document.clone(), &mut |part| match part {
        Part::RawBlock(format, source) | Part::Inline(Inline::RawInline(format, source)) => {
            found |= is_copied(format) && !is_serialized_environment(route, format, source);
        }
        _ => {}
    });
    found
}

fn tex_log(directory: &Path) -> String {
    let mut bytes = Vec::new();
    // Without a log there is nothing to say about the run.
    let _ = File::open(directory.join("document.log"))
        .and_then(|file| file.take(MAX_ENGINE_OUTPUT).read_to_end(&mut bytes));
    String::from_utf8_lossy(&bytes).into_owned()
}

/// How often Pandoc runs TeX on a document, judged by what the last run left.
/// A table of contents, references and widths of long tables are only right
/// when TeX reads what an earlier run wrote. Latexmk and Tectonic see to that
/// themselves.
fn tex_runs(route: EngineRoute, directory: &Path) -> usize {
    if !route.runs_tex() {
        return 1;
    }
    let log = tex_log(directory);
    let mut warnings = log.lines().filter(|line| line.contains("Warning:"));
    if warnings.clone().any(|line| line.contains("Rerun")) {
        4
    } else if directory.join("document.toc").exists() {
        3
    } else if warnings.any(|line| line.contains("There were undefined references")) {
        2
    } else {
        1
    }
}

#[cfg(all(test, unix))]
fn run_engine_with_timeout(
    executable: &str,
    engine: &str,
    input: &str,
    cwd: &Path,
    timeout: Duration,
) -> Result<(), FormatError> {
    run_engine_with_timeout_options(executable, engine, input, cwd, &[], &[], timeout)
}

fn run_engine_with_timeout_options(
    executable: &str,
    engine: &str,
    input: &str,
    cwd: &Path,
    options: &[PdfEngineOption],
    page_arguments: &[String],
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
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if matches!(
        engine,
        "pdflatex"
            | "pdflatex-dev"
            | "xelatex"
            | "lualatex"
            | "lualatex-dev"
            | "latexmk"
            | "tectonic"
            | "context"
    ) {
        // A second layer: TeX writes only below its directory, and also a TeX
        // that latexmk starts runs no commands.
        command.env("openout_any", "p").env("shell_escape", "f");
    }
    match engine {
        "pdflatex" | "pdflatex-dev" | "xelatex" | "lualatex" | "lualatex-dev" => {
            command.args([
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
            ]);
            command.arg(output_directory(cwd).map_err(|error| {
                FormatError::new(
                    "pdf",
                    format!("cannot resolve the PDF engine directory: {error}"),
                )
            })?);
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
            command.args(["-pdf", "-interaction=nonstopmode", "-halt-on-error"]);
            // It passes the directory on to TeX, for the same reason.
            let mut argument = OsString::from("-outdir=");
            argument.push(std::path::absolute(cwd).map_err(|error| {
                FormatError::new(
                    "pdf",
                    format!("cannot resolve the PDF engine directory: {error}"),
                )
            })?);
            command.arg(argument).arg(input);
        }
        "tectonic" => {
            command.args(["--untrusted", "--outdir", ".", input]);
        }
        "context" => {
            command.args(["--batchmode", "--nonstopmode", input]);
        }
        "weasyprint" => {
            command.args(["--presentational-hints", input, output]);
        }
        "prince" => {
            command.args([input, "-o", output]);
        }
        "wkhtmltopdf" => {
            command.arg("--quiet").args(page_arguments);
            command.args([input, output]);
        }
        "pagedjs-cli" => {
            command.args([input, "-o", output]);
        }
        "groff" => {
            command.args(["-ms", "-Tpdf", "-e", "-t", "-k", "-KUTF-8", input]);
        }
        "pdfroff" => {
            command.args([
                "-ms",
                "-mpdfmark",
                "-mspdf",
                "-e",
                "-t",
                "-k",
                "-KUTF-8",
                input,
            ]);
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
    // groff opens no image.
    let memory_limit = (!matches!(engine, "groff" | "pdfroff")).then_some(MAX_ENGINE_MEMORY);
    run_bounded(command, executable, engine, cwd, timeout, memory_limit)
}

/// Run a program that writes into `cwd`, within limits of time, size and
/// memory. Its output to a pipe is only for the message about a failure.
fn run_bounded(
    mut command: Command,
    executable: &str,
    engine: &str,
    cwd: &Path,
    timeout: Duration,
    memory_limit: Option<u64>,
) -> Result<(), FormatError> {
    command.stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| FormatError {
        engine_status: (error.kind() == io::ErrorKind::NotFound).then_some(47),
        ..FormatError::new(
            "pdf",
            format!("PDF engine {executable:?} is unavailable or could not start: {error}"),
        )
    })?;
    let stdout_reader = child.stdout.take().map(DiagnosticReader::start);
    let stderr_reader = child.stderr.take().map(DiagnosticReader::start);
    let started = Instant::now();
    let outcome = loop {
        if directory_size(cwd).map_or(true, |size| size > MAX_ENGINE_OUTPUT) {
            break Err(format!(
                "PDF engine {engine:?} exceeded the output size limit"
            ));
        }
        if memory_limit.is_some_and(|limit| resident_memory(child.id()) > limit) {
            break Err(format!("PDF engine {engine:?} exceeded the memory limit"));
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                break Err(format!(
                    "PDF engine {engine:?} exceeded the {} ms time limit",
                    timeout.as_millis()
                ));
            }
            Err(error) => break Err(format!("failed waiting for {engine}: {error}")),
        }
    };
    let status = outcome.map_err(|message| {
        stop_engine(&mut child);
        FormatError::new("pdf", message)
    })?;
    // A process that the engine left behind can hold its output open.
    let is_finished = [&stdout_reader, &stderr_reader]
        .into_iter()
        .flatten()
        .all(|reader| reader.wait(timeout.saturating_sub(started.elapsed())));
    if !is_finished {
        stop_engine(&mut child);
    }
    let [stdout, stderr] = [stdout_reader, stderr_reader]
        .map(|reader| reader.map(DiagnosticReader::text).unwrap_or_default());
    if !status.success() {
        let diagnostic = if stderr.is_empty() { stdout } else { stderr };
        return Err(FormatError {
            engine_status: Some(43),
            ..FormatError::new(
                "pdf",
                format!(
                    "PDF engine {engine:?} failed ({status}): {}",
                    String::from_utf8_lossy(&diagnostic).trim()
                ),
            )
        });
    }
    Ok(())
}

/// The memory that a program holds together with those it started: some
/// engines draw in a browser of their own. Only Linux tells it without another
/// program; elsewhere the limits on what an engine gets have to do.
fn resident_memory(program: u32) -> u64 {
    if !cfg!(target_os = "linux") {
        return 0;
    }
    let mut total = 0u64;
    let mut open = vec![program];
    // No engine starts this many, so that the search ends in any case.
    for _ in 0..1000 {
        let Some(process) = open.pop() else { break };
        let directory = PathBuf::from(format!("/proc/{process}"));
        // A process can end at any time, and then holds nothing.
        let status = fs::read_to_string(directory.join("status")).unwrap_or_default();
        let kilobytes = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .and_then(|size| size.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
        total = total.saturating_add(kilobytes.unwrap_or(0).saturating_mul(1024));
        // Each thread lists the processes that it started.
        for thread in fs::read_dir(directory.join("task"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let children = fs::read_to_string(thread.path().join("children")).unwrap_or_default();
            open.extend(
                children
                    .split_whitespace()
                    .filter_map(|id| id.parse::<u32>().ok()),
            );
        }
    }
    total
}

/// Turn an SVG image into the PDF image that the engine reads, with the
/// arguments that Pandoc uses. The program gets only what `svg` wrote, under
/// generated names in the private directory.
fn convert_drawing(
    converter: &str,
    image: &images::StagedImage,
    original: &str,
    route: EngineRoute,
    cwd: &Path,
    deadline: Instant,
) -> Result<(), FormatError> {
    let fail = |problem: String| images::drawing_error(route, original, &problem);
    let source = Path::new(&image.name).with_extension("svg");
    fs::write(cwd.join(&source), &image.bytes)
        .map_err(|error| fail(format!("cannot stage it: {error}")))?;
    let mut command = Command::new(converter);
    command
        .current_dir(cwd)
        .args(["-f", "pdf", "-a", "--dpi-x", "96", "--dpi-y", "96", "-o"])
        .arg(&image.name)
        .arg(&source)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    run_bounded(
        command,
        converter,
        CONVERTER,
        cwd,
        deadline.saturating_duration_since(Instant::now()),
        Some(MAX_CONVERTER_MEMORY),
    )
    .map_err(|error| {
        fail(if error.engine_status == Some(47) {
            format!("SVG images need {CONVERTER}, which is not installed; use PNG or JPEG")
        } else {
            error.message
        })
    })?;
    let mut start = [0; 5];
    File::open(cwd.join(&image.name))
        .and_then(|mut file| file.read_exact(&mut start))
        .map_err(|error| fail(format!("{CONVERTER} made no PDF image: {error}")))?;
    if start != *b"%PDF-" {
        return Err(fail(format!("{CONVERTER} made no PDF image")));
    }
    Ok(())
}

/// The size of the page and its margins for wkhtmltopdf, which does not take
/// them from the stylesheet. Pandoc passes any text on; a value that is not
/// plain could be an option of its own, so the default stands in for it.
fn page_arguments(route: EngineRoute, document: &Document, options: &FormatOptions) -> Vec<String> {
    if route.engine != "wkhtmltopdf" {
        return Vec::new();
    }
    let setting = |name: &str| {
        options
            .template
            .variables
            .texts(name)
            .first()
            .map(|text| text.render(None))
            .or_else(|| untrusted::style_text(document.metadata.get(name)?))
    };
    let is_length = |value: &String| {
        let number = value.trim_end_matches(|ch: char| ch.is_ascii_lowercase());
        value.len() <= 16
            && number.starts_with(|ch: char| ch.is_ascii_digit())
            && number
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
    };
    let mut arguments = Vec::new();
    let is_size = |size: &String| {
        (1..=16).contains(&size.len()) && size.bytes().all(|byte| byte.is_ascii_alphanumeric())
    };
    if let Some(size) = setting("papersize").filter(is_size) {
        arguments.extend(["--page-size".to_owned(), size]);
    }
    for (name, default) in [
        ("margin-bottom", "1.2in"),
        ("margin-top", "1.25in"),
        ("margin-right", "1.25in"),
        ("margin-left", "1.25in"),
    ] {
        let value = setting(name).filter(is_length);
        arguments.extend([
            format!("--{name}"),
            value.unwrap_or_else(|| default.to_owned()),
        ]);
    }
    arguments
}

/// The argument that says where TeX writes. It names the directory in full, as
/// Pandoc does: for a relative one, kpathsea finds out where it is by looking
/// at every file in the directories above, and TeX ends with `No such file or
/// directory` if another program removes one of those files meanwhile.
fn output_directory(cwd: &Path) -> io::Result<OsString> {
    let mut argument = OsString::from("-output-directory=");
    argument.push(std::path::absolute(cwd)?);
    Ok(argument)
}

/// The size of all files below a directory. An engine may remove its temporary
/// files at any time, so one that is gone counts for nothing.
fn directory_size(path: &Path) -> io::Result<u64> {
    let mut total = 0u64;
    for entry in fs::read_dir(path)? {
        let size = entry.and_then(|entry| {
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                directory_size(&entry.path())
            } else if file_type.is_file() {
                Ok(entry.metadata()?.len())
            } else {
                Ok(0)
            }
        });
        match size {
            Ok(size) => total = total.saturating_add(size),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(total)
}

/// End the engine and the processes it started, such as the TeX that latexmk
/// and context run. The engine leads a process group of its own.
fn stop_engine(child: &mut Child) {
    #[cfg(unix)]
    {
        // The standard library can only signal the child itself.
        let _ = Command::new("/bin/sh")
            .args(["-c", "kill -KILL \"-$1\"", "sh", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads what an engine prints in a thread of its own, which nobody has to
/// wait for: a process that outlives the engine can keep the pipe open.
struct DiagnosticReader {
    retained: Arc<Mutex<Vec<u8>>>,
    finished: Receiver<()>,
}

impl DiagnosticReader {
    fn start(mut source: impl Read + Send + 'static) -> Self {
        let retained = Arc::new(Mutex::new(Vec::new()));
        let (finish, finished) = mpsc::channel();
        let output = Arc::clone(&retained);
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count) = source.read(&mut buffer)
                && count > 0
            {
                let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
                let remaining = MAX_DIAGNOSTIC_BYTES.saturating_sub(output.len());
                output.extend_from_slice(&buffer[..count.min(remaining)]);
            }
            let _ = finish.send(());
        });
        Self { retained, finished }
    }

    /// Whether the output ends within the time.
    fn wait(&self, limit: Duration) -> bool {
        // What the engine itself wrote is in the pipe already.
        self.finished
            .recv_timeout(limit.max(Duration::from_millis(100)))
            .is_ok()
    }

    fn text(self) -> Vec<u8> {
        self.retained
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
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
    use super::{Intermediate, ROUTES, intermediate_format, resolve_route};

    #[test]
    fn every_documented_engine_has_a_route() {
        let names = [
            "pdflatex",
            "pdflatex-dev",
            "xelatex",
            "lualatex",
            "lualatex-dev",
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
            assert_eq!(resolve_route(Some(name), None).unwrap().engine, name);
        }
    }

    #[test]
    fn absolute_engine_paths_select_by_basename() {
        assert_eq!(
            resolve_route(Some("/opt/tools/pdflatex"), None)
                .unwrap()
                .intermediate,
            Intermediate::Latex
        );
        assert!(resolve_route(Some("unlisted-engine"), None).is_err());
    }

    #[test]
    fn a_requested_format_chooses_or_refuses_the_engine() {
        for (format, engine) in [
            ("latex", "pdflatex"),
            ("beamer", "pdflatex"),
            ("context", "context"),
            ("html5", "weasyprint"),
            ("ms", "groff"),
            ("typst", "typst"),
        ] {
            assert_eq!(resolve_route(None, Some(format)).unwrap().engine, engine);
            assert_eq!(intermediate_format(None, Some(format)), Ok(format));
            assert_eq!(intermediate_format(Some(engine), Some(format)), Ok(format));
        }
        assert_eq!(intermediate_format(Some("groff"), None), Ok("ms"));
        assert!(intermediate_format(None, Some("html4")).is_err());
        assert!(intermediate_format(Some("groff"), Some("latex")).is_err());
        assert!(resolve_route(Some("groff"), Some("beamer")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_executable_suffix_is_accepted() {
        assert_eq!(
            resolve_route(Some(r"C:\tools\pdflatex.EXE"), None)
                .unwrap()
                .intermediate,
            Intermediate::Latex
        );
        // The name itself counts as it is written, as in Pandoc.
        assert!(resolve_route(Some(r"C:\tools\PDFlatex.EXE"), None).is_err());
    }
}

#[cfg(all(test, unix))]
#[path = "../tests/compat/pdf/writer/tests.rs"]
mod process_tests;
