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

fn empty_conversion_context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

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
fn supported_formulae_reach_only_the_validated_tex_routes() {
    for engine in [
        "pdflatex", "xelatex", "lualatex", "context", "latexmk", "tectonic",
    ] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "success");
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        let mut document = Document::empty();
        document.blocks.push(Block::Para(vec![
            Inline::Math(MathType::InlineMath, "x^2 + y^2".into()),
            Inline::Space,
            Inline::Math(MathType::DisplayMath, r"\frac{1}{2}".into()),
        ]));
        let mut context = empty_conversion_context();
        let mut output = BufferedOutput::default();
        let result = PdfWriter.write(&document, &options, &mut context, &mut output);
        if matches!(engine, "pdflatex" | "xelatex") {
            result.unwrap();
            let source = fs::read_to_string(scratch.0.join("input.log")).unwrap();
            assert!(source.contains(r"\(x^2 + y^2\)"), "{engine}");
            assert!(source.contains(r"\[\frac{1}{2}\]"), "{engine}");
        } else {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("math is unsupported")
            );
            assert!(!scratch.0.join("args.log").exists(), "{engine}");
            assert!(output.main.is_empty());
        }
    }
}

#[test]
fn unsupported_tex_formula_in_a_note_or_metadata_never_reaches_the_engine() {
    for in_metadata in [false, true] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, "pdflatex", "success");
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        let mut document = Document::empty();
        let formula = Inline::Math(MathType::InlineMath, r"\sqrt[3]{8}".into());
        if in_metadata {
            document
                .metadata
                .insert("title".into(), MetaValue::Inlines(vec![formula]));
        } else {
            document
                .blocks
                .push(Block::Para(vec![Inline::Note(vec![Block::Para(vec![
                    formula,
                ])])]));
        }
        let mut context = empty_conversion_context();
        let mut output = BufferedOutput::default();
        let error = PdfWriter
            .write(&document, &options, &mut context, &mut output)
            .unwrap_err();
        assert!(error.to_string().contains("math is unsupported"));
        assert!(!scratch.0.join("args.log").exists());
        assert!(output.main.is_empty());
    }
}

#[test]
fn accepted_tex_formulae_require_the_reviewed_document_configuration() {
    for field in [
        "title",
        "documentclass",
        "metadata formula",
        "local language",
    ] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, "pdflatex", "success");
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        let mut document = Document::empty();
        let formula = Inline::Math(MathType::InlineMath, "x^2".into());
        document.blocks.push(Block::Para(vec![formula.clone()]));
        match field {
            "title" => {
                document
                    .metadata
                    .insert(field.into(), MetaValue::String("Formula".into()));
            }
            "documentclass" => {
                document
                    .metadata
                    .insert(field.into(), MetaValue::String("article".into()));
            }
            "metadata formula" => {
                document
                    .metadata
                    .insert("title".into(), MetaValue::Inlines(vec![formula]));
            }
            "local language" => {
                let mut attr = Attr::empty();
                attr.key_values.push(("lang".into(), "en".into()));
                document
                    .blocks
                    .push(Block::Para(vec![Inline::Span(attr, vec![formula])]));
            }
            _ => unreachable!(),
        }
        let mut context = empty_conversion_context();
        let mut output = BufferedOutput::default();
        let result = PdfWriter.write(&document, &options, &mut context, &mut output);
        if field == "title" {
            result.unwrap();
            assert!(scratch.0.join("args.log").exists());
        } else {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("math is unsupported with customized TeX")
            );
            assert!(!scratch.0.join("args.log").exists(), "{field}");
            assert!(output.main.is_empty());
        }
    }
}

#[test]
fn image_documents_fail_before_an_engine_can_silently_drop_the_asset() {
    let document = json::decode(include_bytes!("../../asciidoc/writer/figure-probe.json")).unwrap();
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
    assert!(error.to_string().contains("images are not supported"));
    assert!(output.main.is_empty());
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
