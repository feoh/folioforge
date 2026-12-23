#![cfg(unix)]

use super::{PdfWriter, run_engine_with_timeout, run_engine_with_timeout_options};
use crate::ConversionContext;
use crate::json;
use crate::registry::{BufferedOutput, FormatOptions, PdfEngineOption, Writer};
use folio_core::model::{Attr, Block, Document, Inline, MathType, MetaValue};
use folio_core::resource::ResourceOptions;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "folioforge-pdf-test-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fake_engine(scratch: &Scratch, engine: &str, mode: &str) -> PathBuf {
    let executable = scratch.0.join(engine);
    assert!(matches!(
        mode,
        "success" | "timeout" | "failure" | "empty_pdf"
    ));
    // Link to a checked-in executable rather than writing an executable while
    // other tests spawn processes: an inherited write descriptor can make a
    // concurrently executed temporary script fail with ETXTBSY.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/compat/pdf/writer")
        .join(format!("engine-{mode}.sh"));
    symlink(fixture, &executable).unwrap();
    executable
}

fn routes() -> Vec<(&'static str, Vec<&'static str>, &'static str, &'static str)> {
    vec![
        (
            "pdflatex",
            vec![
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory=.",
                "document.tex",
            ],
            "tex",
            "\\documentclass",
        ),
        (
            "xelatex",
            vec![
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory=.",
                "document.tex",
            ],
            "tex",
            "\\documentclass",
        ),
        (
            "lualatex",
            vec![
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory=.",
                "document.tex",
            ],
            "tex",
            "\\documentclass",
        ),
        (
            "latexmk",
            vec![
                "-pdf",
                "-interaction=nonstopmode",
                "-halt-on-error",
                "document.tex",
            ],
            "tex",
            "\\documentclass",
        ),
        (
            "tectonic",
            vec!["--untrusted", "--outdir", ".", "document.tex"],
            "tex",
            "\\documentclass",
        ),
        (
            "context",
            vec!["--batchmode", "--nonstopmode", "document.tex"],
            "tex",
            "\\starttext",
        ),
        (
            "weasyprint",
            vec!["document.html", "document.pdf"],
            "html",
            "<!DOCTYPE html>",
        ),
        (
            "prince",
            vec!["document.html", "-o", "document.pdf"],
            "html",
            "<!DOCTYPE html>",
        ),
        (
            "wkhtmltopdf",
            vec!["--quiet", "document.html", "document.pdf"],
            "html",
            "<!DOCTYPE html>",
        ),
        (
            "pagedjs-cli",
            vec!["document.html", "-o", "document.pdf"],
            "html",
            "<!DOCTYPE html>",
        ),
        (
            "groff",
            vec!["-e", "-Tpdf", "-ms", "document.ms"],
            "ms",
            ".pdfhref",
        ),
        ("pdfroff", vec!["-ms", "document.ms"], "ms", ".pdfhref"),
        (
            "typst",
            vec!["compile", "document.typ", "document.pdf"],
            "typ",
            "= Release summary",
        ),
    ]
}

#[test]
fn allowlisted_tex_options_are_passed_as_exact_argv_tokens_on_each_supported_route() {
    for engine in ["pdflatex", "xelatex", "lualatex"] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "success");
        run_engine_with_timeout_options(
            executable.to_str().unwrap(),
            engine,
            "document.tex",
            &scratch.0,
            &[
                PdfEngineOption::FileLineError,
                PdfEngineOption::Synctex(true),
            ],
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(scratch.0.join("args.log")).unwrap(),
            "-interaction=nonstopmode\n-halt-on-error\n-no-shell-escape\n-output-directory=.\n-file-line-error\n-synctex=1\ndocument.tex\n",
            "argv for {engine}"
        );
    }
}

#[test]
fn tex_engine_options_are_rejected_before_unsupported_routes_spawn() {
    for engine in ["weasyprint", "groff"] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "success");
        let document = json::decode(include_bytes!("ordinary-report.json")).unwrap();
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            pdf_engine_options: vec![PdfEngineOption::FileLineError],
            ..FormatOptions::default()
        };
        let mut output = BufferedOutput::default();
        let error = PdfWriter
            .write(&document, &options, &mut context, &mut output)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("supported only for pdflatex, xelatex, and lualatex"),
            "{engine}: {error}"
        );
        assert!(output.main.is_empty());
        assert!(
            !scratch.0.join("args.log").exists(),
            "{engine} spawned before rejecting the incompatible option"
        );
    }
}

#[test]
fn every_engine_route_uses_exact_argv_and_the_expected_intermediate() {
    for (engine, expected_args, extension, expected_content) in routes() {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "success");
        let document = json::decode(include_bytes!("ordinary-report.json")).unwrap();
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        let mut output = BufferedOutput::default();
        PdfWriter
            .write(&document, &options, &mut context, &mut output)
            .unwrap_or_else(|error| panic!("{engine}: {error}"));

        assert!(output.main.starts_with(b"%PDF-test"), "{engine}");
        assert_eq!(
            fs::read_to_string(scratch.0.join("args.log"))
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            expected_args,
            "argv for {engine}"
        );
        let intermediate = fs::read_to_string(scratch.0.join("input.log")).unwrap();
        assert!(
            intermediate.contains(expected_content),
            "intermediate for {engine}: {intermediate}"
        );
        assert!(
            intermediate.contains("Release summary"),
            "document body for {engine}"
        );
        assert_eq!(
            fs::read_to_string(scratch.0.join("input.log.name"))
                .unwrap()
                .trim(),
            format!("document.{extension}"),
            "intermediate extension for {engine}"
        );
        let cwd = fs::read_to_string(scratch.0.join("cwd.log")).unwrap();
        // The engine stub prints the physical working directory; on macOS the
        // temporary directory is a symlink into /private/var, so compare
        // against its canonical form.
        let temp = std::env::temp_dir().canonicalize().unwrap();
        assert!(cwd.trim().starts_with(temp.to_string_lossy().as_ref()));
        assert!(
            !Path::new(cwd.trim()).exists(),
            "successful cwd was not cleaned"
        );
    }
}

#[test]
fn relative_engine_path_is_resolved_before_entering_the_engine_directory() {
    // Construct a relative path to a system-temp executable without changing
    // process cwd or requiring the source checkout to be writable.
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "success");
    let cwd = std::env::current_dir().unwrap();
    let mut relative = PathBuf::from(".");
    for component in cwd.components() {
        if matches!(component, std::path::Component::Normal(_)) {
            relative.push("..");
        }
    }
    relative.push(executable.strip_prefix("/").unwrap());
    let engine_workdir = Scratch::new();
    fs::write(engine_workdir.0.join("document.tex"), "test").unwrap();
    run_engine_with_timeout(
        relative.to_str().unwrap(),
        "pdflatex",
        "document.tex",
        &engine_workdir.0,
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(engine_workdir.0.join("document.pdf").exists());
}

#[test]
fn empty_input_is_rendered_as_a_standalone_intermediate() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "success");
    let document = json::decode(include_bytes!("empty.json")).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    PdfWriter
        .write(&document, &options, &mut context, &mut output)
        .unwrap();
    let intermediate = fs::read_to_string(scratch.0.join("input.log")).unwrap();
    assert!(intermediate.contains("\\documentclass"));
    assert!(intermediate.contains("\\begin{document}"));
    assert!(!intermediate.contains("Release summary"));
    assert!(output.main.starts_with(b"%PDF-test"));
}

#[test]
fn every_engine_route_reports_missing_engine_diagnostics() {
    let scratch = Scratch::new();
    for (engine, _, _, _) in routes() {
        let missing = scratch.0.join(format!("missing-{engine}"));
        let error = run_engine_with_timeout(
            &missing.to_string_lossy(),
            engine,
            "document.tex",
            &scratch.0,
            Duration::from_millis(20),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("unavailable or could not start"),
            "{engine}: {error}"
        );
    }
}

#[test]
fn every_engine_route_obeys_the_time_limit() {
    for (engine, _, _, _) in routes() {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "timeout");
        // A busy machine may need longer than the first limit to start the stub.
        let mut limit = Duration::from_millis(20);
        loop {
            let error = run_engine_with_timeout(
                &executable.to_string_lossy(),
                engine,
                "document.tex",
                &scratch.0,
                limit,
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("time limit"), "{engine}: {error}");
            if scratch.0.join("cwd.log").is_file() {
                break;
            }
            limit *= 4;
            assert!(limit < Duration::from_secs(30), "{engine} stub never ran");
        }
    }
}

#[test]
fn raw_tex_is_rejected_before_it_can_execute_inside_an_engine() {
    let document = json::decode(include_bytes!("../../latex/writer/raw-tex-input.json")).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    let error = PdfWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("raw markup is unsupported"));
    assert!(output.main.is_empty());
}

#[test]
fn tex_math_is_rejected_until_external_engine_input_is_sandboxed() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Math(
        MathType::InlineMath,
        r"\input{private-file}".into(),
    )]));
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    let error = PdfWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("math is unsupported"));
    assert!(output.main.is_empty());
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really pixels";

fn image(url: &str, attributes: &[(&str, &str)]) -> Inline {
    let attr = Attr {
        key_values: attributes
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect(),
        ..Attr::empty()
    };
    Inline::Image(
        attr,
        vec![Inline::Str("description".into())],
        folio_core::model::Target {
            url: url.into(),
            title: String::new(),
        },
    )
}

/// Convert `images` with a fake `engine` whose input directory is `scratch`, and
/// return the intermediate document the engine was given.
fn engine_input(
    scratch: &Scratch,
    engine: &str,
    images: Vec<Inline>,
) -> Result<(String, Vec<String>), String> {
    let executable = fake_engine(scratch, engine, "success");
    let inputs = scratch.0.join("inputs");
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: inputs.clone(),
        allowed_roots: vec![inputs],
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut document = Document::empty();
    document.blocks.push(Block::Para(images));
    PdfWriter
        .write(
            &document,
            &options,
            &mut context,
            &mut BufferedOutput::default(),
        )
        .map_err(|error| error.to_string())?;
    let warnings = context
        .take_warnings()
        .iter()
        .map(ToString::to_string)
        .collect();
    let input = fs::read_to_string(scratch.0.join("input.log")).unwrap();
    Ok((input, warnings))
}

#[test]
fn an_engine_sees_chosen_names_for_the_images_it_is_given() {
    let scratch = Scratch::new();
    fs::create_dir(scratch.0.join("inputs")).unwrap();
    fs::write(scratch.0.join("inputs/tide-map.dat"), PNG).unwrap();
    let images = vec![image("tide-map.dat", &[]), image("tide-map.dat", &[])];
    let (input, _) = engine_input(&scratch, "pdflatex", images).unwrap();
    assert_eq!(input.matches("{image0.png}").count(), 2, "{input}");
    assert!(!input.contains("tide-map"), "{input}");
}

#[test]
fn an_image_that_may_not_be_read_is_replaced_by_its_description() {
    for url in [
        "../private.png",
        "/etc/hostname",
        "file:///etc/hostname",
        "https://example.test/remote.png",
        "missing.png",
    ] {
        let scratch = Scratch::new();
        fs::create_dir(scratch.0.join("inputs")).unwrap();
        fs::write(scratch.0.join("private.png"), PNG).unwrap();
        let (input, warnings) = engine_input(&scratch, "pdflatex", vec![image(url, &[])]).unwrap();
        assert!(input.contains("description"), "{url}: {input}");
        assert!(!input.contains("includegraphics{"), "{url}: {input}");
        assert!(
            !input.contains("private") && !input.contains("hostname"),
            "{url}"
        );
        assert_eq!(warnings.len(), 1, "{url}: {warnings:?}");
    }
}

#[test]
fn an_image_is_typed_by_its_content_and_nothing_is_converted() {
    for (engine, content) in [
        ("pdflatex", "<svg xmlns='http://www.w3.org/2000/svg'/>"),
        ("wkhtmltopdf", "<svg xmlns='http://www.w3.org/2000/svg'/>"),
        ("pdflatex", "%!PS-Adobe-3.0 EPSF-3.0"),
        ("groff", "%!PS-Adobe-3.0 EPSF-3.0"),
        ("pdflatex", "GIF89a"),
        ("wkhtmltopdf", "%PDF-1.5"),
    ] {
        let scratch = Scratch::new();
        fs::create_dir(scratch.0.join("inputs")).unwrap();
        fs::write(scratch.0.join("inputs/picture.png"), content).unwrap();
        let error = engine_input(&scratch, engine, vec![image("picture.png", &[])]).unwrap_err();
        assert!(error.contains("cannot put image"), "{engine}: {error}");
    }
}

#[test]
fn an_html_engine_is_given_image_bytes_and_no_attribute_that_can_fetch() {
    let scratch = Scratch::new();
    fs::create_dir(scratch.0.join("inputs")).unwrap();
    fs::write(scratch.0.join("inputs/map.png"), PNG).unwrap();
    let images = vec![image(
        "map.png",
        &[
            ("srcset", "file:///etc/hostname 2x"),
            ("onerror", "location='file:///etc/hostname'"),
            ("width", "40px"),
        ],
    )];
    let (input, _) = engine_input(&scratch, "wkhtmltopdf", images).unwrap();
    assert!(input.contains("src=\"data:image/png;base64,"), "{input}");
    assert!(
        !input.contains("hostname") && input.contains("width"),
        "{input}"
    );
}

#[test]
fn an_image_dimension_cannot_carry_source_to_an_engine() {
    let scratch = Scratch::new();
    fs::create_dir(scratch.0.join("inputs")).unwrap();
    fs::write(scratch.0.join("inputs/map.png"), PNG).unwrap();
    let images = vec![image(
        "map.png",
        &[("width", "1in]{x}\\input{private}["), ("height", "2in")],
    )];
    let (input, _) = engine_input(&scratch, "pdflatex", images).unwrap();
    assert!(!input.contains("private"), "{input}");
    assert!(input.contains("height=2in"), "{input}");
}

#[test]
fn engine_failure_reports_diagnostics_and_cleans_up_its_working_directory() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "failure");
    let document = json::decode(include_bytes!("ordinary-report.json")).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    let error = PdfWriter
        .write(&document, &options, &mut context, &mut output)
        .unwrap_err()
        .to_string();
    assert!(error.contains("engine-failed"), "{error}");
    let cwd = fs::read_to_string(scratch.0.join("cwd.log")).unwrap();
    assert!(
        !Path::new(cwd.trim()).exists(),
        "failed cwd was not cleaned"
    );
}

#[test]
fn empty_engine_output_is_rejected() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "empty_pdf");
    let document = json::decode(include_bytes!("ordinary-report.json")).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    let error = PdfWriter
        .write(&document, &options, &mut context, &mut output)
        .unwrap_err();
    assert!(error.to_string().contains("empty or oversized PDF"));
    assert!(output.main.is_empty());
}

/// groff drops control characters, so one before `.so` would leave the request
/// at the start of a line.
#[test]
fn control_characters_cannot_expose_a_request_to_groff() {
    for control in ['\0', '\u{1}', '\u{b}', '\u{c}', '\r', '\u{e}', '\u{1f}'] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, "groff", "success");
        let mut document = Document::empty();
        let text = format!("{control}.so private-file");
        document
            .blocks
            .push(Block::Para(vec![Inline::Str(text.clone())]));
        document
            .blocks
            .push(Block::CodeBlock(folio_core::model::Attr::empty(), text));
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        // The stub writes no PDF to standard output; only its input matters.
        let _ = PdfWriter.write(
            &document,
            &options,
            &mut context,
            &mut BufferedOutput::default(),
        );
        let source = fs::read(scratch.0.join("input.log")).unwrap();
        let seen: Vec<u8> = source
            .into_iter()
            .filter(|byte| *byte >= b' ' || *byte == b'\n')
            .collect();
        let seen = String::from_utf8(seen).unwrap();
        assert!(seen.contains(".so private-file"), "{control:?}");
        assert!(
            !seen.lines().any(|line| line.starts_with(".so")),
            "{control:?}: {seen}"
        );
    }
}

/// Engines read and fetch what a stylesheet or a script names.
#[test]
fn a_document_cannot_name_files_for_the_engine() {
    let text = |value: &str| MetaValue::Inlines(vec![Inline::Str(value.to_owned())]);
    let styled = |style: &str| Attr {
        key_values: vec![("style".to_owned(), style.to_owned())],
        ..Attr::empty()
    };
    let intermediate = |engine: &str, trusted: Vec<(String, MetaValue)>| {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "success");
        let mut document = Document::empty();
        for (name, value) in [
            ("css", "http://host.example/a.css"),
            (
                "backgroundcolor",
                "red; background: url(http://host.example/b)",
            ),
            ("highlighting-css", "@import 'http://host.example/c'"),
            ("fontcolor", "rgb(1, 2, 3)"),
            ("mainfontfallback", "host.example"),
            ("template", "host.example"),
        ] {
            document.metadata.insert(name.to_owned(), text(value));
        }
        document.metadata.extend(trusted.iter().cloned());
        let mut content = vec![Inline::Span(
            styled("background: url(http://host.example/d)"),
            vec![Inline::Str("kept".to_owned())],
        )];
        content.push(Inline::Span(styled("color: blue"), Vec::new()));
        document.blocks.push(Block::Para(content));
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        options.template.metadata = trusted;
        // The stub may not write a PDF where this engine should; only its
        // input matters.
        let _ = PdfWriter.write(
            &document,
            &options,
            &mut context,
            &mut BufferedOutput::default(),
        );
        let warnings = context.take_warnings().len();
        let source = fs::read_to_string(scratch.0.join("input.log")).unwrap();
        (source, warnings)
    };
    let (html, warnings) = intermediate("wkhtmltopdf", Vec::new());
    assert!(!html.contains("host.example"), "{html}");
    assert!(html.contains("kept") && html.contains("color: blue"));
    assert!(html.contains("rgb(1, 2, 3)"));
    assert_eq!(warnings, 4);
    for engine in ["lualatex", "typst"] {
        let (source, _) = intermediate(engine, Vec::new());
        let named = match engine {
            "typst" => "#import \"host.example\"",
            _ => "add_fallback",
        };
        assert!(!source.contains(named), "{engine}: {source}");
    }
    let given = vec![("css".to_owned(), text("http://user.example/a.css"))];
    let (html, _) = intermediate("wkhtmltopdf", given);
    assert!(html.contains("http://user.example/a.css"));
}
