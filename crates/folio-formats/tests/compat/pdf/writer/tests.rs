#![cfg(unix)]

use super::{PdfWriter, run_engine_with_timeout, run_engine_with_timeout_options, write_within};
use crate::ConversionContext;
use crate::json;
use crate::registry::{BufferedOutput, FormatOptions, PdfEngineOption, Writer};
use folio_core::model::{
    Attr, Block, Document, Inline, MathType, MediaReference, MetaValue, Target,
};
use folio_core::resource::{ResourceOptions, ResourceQuotas};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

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
        "success"
            | "timeout"
            | "failure"
            | "empty_pdf"
            | "no_pages"
            | "rerun"
            | "tex_error"
            | "missing_character"
            | "contents"
            | "descendant"
            | "leftover"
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
                "-output-directory=DIRECTORY",
                "document.tex",
            ],
            "tex",
            "\\documentclass",
        ),
        (
            "pdflatex-dev",
            vec![
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory=DIRECTORY",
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
                "-output-directory=DIRECTORY",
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
                "-output-directory=DIRECTORY",
                "document.tex",
            ],
            "tex",
            "\\documentclass",
        ),
        (
            "lualatex-dev",
            vec![
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory=DIRECTORY",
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
                "-outdir=DIRECTORY",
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
            vec!["--presentational-hints", "document.html", "document.pdf"],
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
            vec![
                "--quiet",
                "--margin-bottom",
                "1.2in",
                "--margin-top",
                "1.25in",
                "--margin-right",
                "1.25in",
                "--margin-left",
                "1.25in",
                "document.html",
                "document.pdf",
            ],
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
            vec!["-ms", "-Tpdf", "-e", "-t", "-k", "-KUTF-8", "document.ms"],
            "ms",
            ".pdfhref",
        ),
        (
            "pdfroff",
            vec![
                "-ms",
                "-mpdfmark",
                "-mspdf",
                "-e",
                "-t",
                "-k",
                "-KUTF-8",
                "document.ms",
            ],
            "ms",
            ".pdfhref",
        ),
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
    for engine in [
        "pdflatex",
        "pdflatex-dev",
        "xelatex",
        "lualatex",
        "lualatex-dev",
    ] {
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
            &[],
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(scratch.0.join("args.log")).unwrap(),
            format!(
                "-interaction=nonstopmode\n-halt-on-error\n-no-shell-escape\n-output-directory={}\n-file-line-error\n-synctex=1\ndocument.tex\n",
                scratch.0.display()
            ),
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
        let cwd = fs::read_to_string(scratch.0.join("cwd.log")).unwrap();
        // With a relative directory, TeX looks at every file beside it and
        // fails if one disappears. The names must be the same; the paths can
        // differ by a symlink.
        let args = fs::read_to_string(scratch.0.join("args.log"))
            .unwrap()
            .lines()
            .map(|arg| {
                match arg
                    .split_once("dir=")
                    .or_else(|| arg.split_once("directory="))
                {
                    Some((option, directory)) => {
                        let directory = Path::new(directory);
                        assert!(directory.is_absolute(), "{engine}: {arg}");
                        assert_eq!(
                            directory.file_name(),
                            Path::new(cwd.trim()).file_name(),
                            "{engine}"
                        );
                        let name = if option == "-out" {
                            "-outdir"
                        } else {
                            "-output-directory"
                        };
                        format!("{name}=DIRECTORY")
                    }
                    None => arg.to_owned(),
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(args, expected_args, "argv for {engine}");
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

/// Latexmk and context run TeX as a process of their own, which holds the
/// output of the engine open.
#[test]
fn processes_that_an_engine_starts_end_with_it() {
    for (mode, is_late) in [("descendant", true), ("leftover", false)] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, "latexmk", mode);
        let started = std::time::Instant::now();
        let result = run_engine_with_timeout(
            executable.to_str().unwrap(),
            "latexmk",
            "document.tex",
            &scratch.0,
            Duration::from_secs(3),
        );
        assert!(started.elapsed() < Duration::from_secs(60), "{mode}");
        assert_eq!(result.is_err(), is_late, "{mode}: {result:?}");
        if let Err(error) = result {
            assert!(error.to_string().contains("time limit"), "{error}");
        }
        let descendant = fs::read_to_string(scratch.0.join("descendant.log")).unwrap();
        let is_running = || {
            let state = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", descendant.trim()])
                .output()
                .unwrap();
            let state = String::from_utf8(state.stdout).unwrap();
            !state.trim().is_empty() && !state.trim().starts_with('Z')
        };
        while is_running() {
            assert!(started.elapsed() < Duration::from_secs(60), "{mode}");
            std::thread::sleep(Duration::from_millis(20));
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

fn converted(
    document: &Document,
    executable: &Path,
    context: &mut ConversionContext,
) -> Result<Vec<u8>, crate::registry::FormatError> {
    let options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    PdfWriter
        .write(document, &options, context, &mut output)
        .map(|()| output.main)
}

#[test]
fn only_raw_markup_that_the_intermediate_copies_is_refused() {
    for (engine, copied, dropped) in [
        ("pdflatex", &["latex", "TeX"][..], &["html", "context"][..]),
        ("context", &["context", "tex"], &["html", "latex"]),
        ("wkhtmltopdf", &["html", "html5", "latex"], &["typst", "ms"]),
        ("groff", &["ms"], &["html", "man"]),
        ("typst", &["typst"], &["html", "tex"]),
    ] {
        for (formats, is_refused) in [(copied, true), (dropped, false)] {
            for format in formats {
                for is_block in [false, true] {
                    let scratch = Scratch::new();
                    let executable = fake_engine(&scratch, engine, "success");
                    let mut document = Document::empty();
                    document.blocks.push(if is_block {
                        Block::RawBlock((*format).into(), "tide".into())
                    } else {
                        Block::Para(vec![Inline::Note(vec![Block::Para(vec![
                            Inline::RawInline((*format).into(), "tide".into()),
                        ])])])
                    });
                    let result = converted(&document, &executable, &mut empty_conversion_context());
                    assert_eq!(result.is_err(), is_refused, "{engine} {format}: {result:?}");
                    let source = fs::read_to_string(scratch.0.join("input.log"));
                    assert_eq!(source.is_err(), is_refused, "{engine} {format}");
                    assert!(source.is_err() || !source.unwrap().contains("tide"));
                }
            }
        }
    }
}

#[test]
fn metadata_that_the_template_does_not_read_is_not_judged() {
    let raw = || {
        MetaValue::Inlines(vec![
            Inline::RawInline("latex".into(), r"\input{tide}".into()),
            Inline::Math(MathType::InlineMath, r"\input{tide}".into()),
        ])
    };
    for (field, value, is_refused) in [
        ("references", raw(), false),
        ("tide-notes", raw(), false),
        ("draft", MetaValue::Bool(true), false),
        ("lang", MetaValue::String("en-GB".into()), false),
        ("title", raw(), true),
        ("header-includes", raw(), true),
        ("include-before", raw(), true),
        ("geometry", MetaValue::String("margin=1in".into()), false),
        ("lang", MetaValue::String("ru".into()), false),
        ("lang", MetaValue::String("gl".into()), true),
        ("documentclass", MetaValue::String("ltxdoc".into()), true),
    ] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, "pdflatex", "success");
        let mut document = Document::empty();
        document.metadata.insert(field.into(), value);
        document.blocks.push(Block::Para(vec![Inline::Math(
            MathType::InlineMath,
            "x^2".into(),
        )]));
        let result = converted(&document, &executable, &mut empty_conversion_context());
        assert_eq!(result.is_err(), is_refused, "{field}: {result:?}");
        let source = fs::read_to_string(scratch.0.join("input.log"));
        assert_eq!(source.is_err(), is_refused, "{field}");
        assert!(source.is_err() || !source.unwrap().contains(r"\input{tide}"));
    }
}

#[test]
fn a_document_without_pages_gives_empty_output() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "no_pages");
    let output = converted(
        &Document::empty(),
        &executable,
        &mut empty_conversion_context(),
    );
    assert_eq!(output.unwrap(), b"");
}

#[test]
fn tex_runs_again_for_a_table_of_contents_and_when_its_log_asks() {
    for (engine, mode, runs) in [
        ("pdflatex", "success", 1),
        ("pdflatex", "contents", 3),
        ("xelatex", "rerun", 4),
        ("pdflatex-dev", "contents", 3),
        ("lualatex-dev", "rerun", 4),
        ("latexmk", "rerun", 1),
    ] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, mode);
        let document = json::decode(include_bytes!("ordinary-report.json")).unwrap();
        converted(&document, &executable, &mut empty_conversion_context()).unwrap();
        let log = fs::read_to_string(scratch.0.join("runs.log")).unwrap();
        assert_eq!(log.lines().count(), runs, "{engine} {mode}");
    }
}

#[test]
fn a_missing_image_is_replaced_by_its_description() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "success");
    let mut context = image_context(&scratch, ResourceQuotas::default());
    converted(&image_document(&["missing.png"]), &executable, &mut context).unwrap();
    let source = fs::read_to_string(scratch.0.join("input.log")).unwrap();
    assert!(source.contains("Swatch"));
    assert!(!source.contains("missing.png"));
    let warnings = context.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message.contains("missing.png"));
}

#[test]
fn engine_failures_carry_the_exit_status_of_pandoc() {
    let scratch = Scratch::new();
    let failing = fake_engine(&scratch, "pdflatex", "failure");
    let missing = scratch.0.join("absent/pdflatex");
    for (executable, status) in [(failing, 43), (missing, 47)] {
        let error = converted(
            &Document::empty(),
            &executable,
            &mut empty_conversion_context(),
        )
        .unwrap_err();
        assert_eq!(error.engine_status, Some(status), "{error}");
    }
}

/// The stub prints more than is kept of it before the error, as TeX does for
/// a long document.
#[test]
fn a_tex_error_is_shown_alone_with_what_to_do() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "tex_error");
    let mut context = empty_conversion_context();
    let error = converted(&Document::empty(), &executable, &mut context).unwrap_err();
    assert_eq!(error.engine_status, Some(43));
    assert!(
        error.message.starts_with(
            "pdflatex could not make the PDF:\n! LaTeX Error: Unicode character ⠵ (U+2835)\n"
        ),
        "{error}"
    );
    assert!(error.message.contains("l.58 Prints ⠵"), "{error}");
    assert!(error.message.contains("--pdf-engine=xelatex -V mainfont="));
    assert!(!error.message.contains("noise"), "{error}");
}

#[test]
fn characters_that_tex_leaves_out_give_a_warning() {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "xelatex", "missing_character");
    let mut context = empty_conversion_context();
    converted(&Document::empty(), &executable, &mut context).unwrap();
    let warnings = context.take_warnings();
    assert_eq!(warnings.len(), 1);
    let message = &warnings[0].message;
    assert!(message.contains("the PDF lacks ⠵ (U+2835),"), "{message}");
    assert!(message.contains("\n  Try these options: -V monofont="));
}

/// What the engine gets for a document, and what the conversion says.
fn engine_input(document: &Document, engine: &str, images: &Scratch) -> (Option<String>, String) {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, engine, "success");
    let mut context = image_context(images, ResourceQuotas::default());
    // The stub writes no PDF where groff should; only its input matters.
    let result = converted(document, &executable, &mut context);
    let message = result.err().map(|error| error.to_string());
    let source = fs::read_to_string(scratch.0.join("input.log")).ok();
    (source, message.unwrap_or_default())
}

#[test]
fn supported_formulae_reach_every_tex_route() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Math(MathType::InlineMath, "x^2 + y^2".into()),
        Inline::Space,
        Inline::Math(MathType::DisplayMath, r"\frac{1}{2}".into()),
    ]));
    for (engine, ..) in routes()
        .into_iter()
        .filter(|(_, _, extension, _)| *extension == "tex")
    {
        let (source, message) = engine_input(&document, engine, &Scratch::new());
        assert_eq!(message, "", "{engine}");
        let source = source.unwrap();
        let expected = if engine == "context" {
            ["$x^2 + y^2$", r"\startformula \frac{1}{2} \stopformula"]
        } else {
            [r"\(x^2 + y^2\)", r"\[\frac{1}{2}\]"]
        };
        for formula in expected {
            assert!(source.contains(formula), "{engine}: {source}");
        }
    }
}

/// ConTeXt has no environments of LaTeX, and other commands of its own.
#[test]
fn context_gets_only_formulas_that_it_shares_with_latex() {
    let input = |kind, source: &str| {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Para(vec![Inline::Math(kind, source.to_owned())]));
        engine_input(&document, "context", &Scratch::new())
    };
    for (kind, formula, named) in [
        (MathType::InlineMath, r"\input{private}", r"\input"),
        (MathType::InlineMath, r"\ctxlua{os.exit()}", r"\ctxlua"),
        (
            MathType::InlineMath,
            r"\externalfigure[x]",
            r"\externalfigure",
        ),
        (MathType::InlineMath, r"\mathbb{\input R}", r"\input"),
        (MathType::InlineMath, r"x\text{a|b}", r"\text"),
        (MathType::InlineMath, r"x\text{\input b}", r"\input"),
        (MathType::InlineMath, r"\operatorname{a}", r"\operatorname"),
        (MathType::DisplayMath, r"x\tag{1}", r"\tag"),
        (
            MathType::DisplayMath,
            r"\begin{align}a&=b\end{align}",
            "align",
        ),
        (MathType::InlineMath, "x$ \\input y $", "'$'"),
        (MathType::DisplayMath, r"x \stopformula", r"\stopformula"),
    ] {
        let (source, message) = input(kind, formula);
        assert!(source.is_none(), "{formula}");
        assert!(message.contains(named), "{formula}: {message}");
    }
    // A bracket here would hold options, and its text would be lost.
    let (source, message) = input(MathType::DisplayMath, " [0,1] \\subset A");
    assert_eq!(message, "");
    let source = source.unwrap();
    let (_, formula) = source.split_once("\\startformula ").unwrap();
    assert!(formula.starts_with("{} [0,1]"), "{formula}");
    // The writer leaves this out, like Pandoc.
    let mut document = Document::empty();
    document.blocks.push(Block::RawBlock(
        "latex".into(),
        r"\begin{align}a&=b\end{align}".into(),
    ));
    let (source, _) = engine_input(&document, "context", &Scratch::new());
    assert!(!source.unwrap().contains("a&=b"));
}

#[test]
fn unsupported_tex_formula_in_a_note_or_metadata_never_reaches_the_engine() {
    for (engine, in_metadata) in [
        ("pdflatex", false),
        ("pdflatex", true),
        ("pdflatex-dev", false),
        ("pdflatex-dev", true),
        ("lualatex", false),
        ("lualatex", true),
        ("latexmk", false),
        ("latexmk", true),
        ("tectonic", false),
        ("tectonic", true),
        ("context", false),
        ("context", true),
    ] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, engine, "success");
        let options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        let mut document = Document::empty();
        let formula = Inline::Math(MathType::InlineMath, r"\input{private}".into());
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
        assert!(error.to_string().contains(r"\input is not"), "{error}");
        assert!(!scratch.0.join("args.log").exists());
        assert!(output.main.is_empty());
    }
}

#[test]
fn settings_go_with_formulas_unless_they_change_their_meaning() {
    let text = |text: &str| MetaValue::String(text.into());
    let formula = || Inline::Math(MathType::InlineMath, "x^2".into());
    for (field, value, is_on_command_line, problem) in [
        ("title", MetaValue::Inlines(vec![formula()]), false, None),
        ("documentclass", text("memoir"), false, None),
        (
            "documentclass",
            text("ltxdoc"),
            false,
            Some("\"documentclass\""),
        ),
        ("documentclass", text("ltxdoc"), true, None),
        (
            "babeloptions",
            text("activeacute"),
            false,
            Some("\"babeloptions\""),
        ),
    ] {
        let scratch = Scratch::new();
        let executable = fake_engine(&scratch, "pdflatex", "success");
        let mut options = FormatOptions {
            pdf_engine: Some(executable.to_string_lossy().into_owned()),
            ..FormatOptions::default()
        };
        if is_on_command_line {
            options.template.metadata = vec![(field.into(), value.clone())];
        }
        let mut document = Document::empty();
        let mut russian = Attr::empty();
        russian.key_values.push(("lang".into(), "ru".into()));
        document
            .blocks
            .push(Block::Para(vec![Inline::Span(russian, vec![formula()])]));
        document.metadata.insert(field.into(), value);
        // The Babel options are printed only with a language.
        document.metadata.insert("lang".into(), text("en"));
        let mut context = empty_conversion_context();
        let mut output = BufferedOutput::default();
        let result = PdfWriter.write(&document, &options, &mut context, &mut output);
        match problem {
            None => result.unwrap(),
            Some(problem) => {
                let error = result.unwrap_err().to_string();
                assert!(error.contains(problem), "{error}");
                assert!(!scratch.0.join("args.log").exists(), "{field}");
                assert!(output.main.is_empty());
            }
        }
    }
}

#[test]
fn a_language_that_may_change_formulas_is_refused_wherever_it_is_named() {
    for place in [
        "span", "heading", "title", "variable", "language", "metadata",
    ] {
        for has_formula in [true, false] {
            let scratch = Scratch::new();
            let executable = fake_engine(&scratch, "pdflatex", "success");
            let mut options = FormatOptions {
                pdf_engine: Some(executable.to_string_lossy().into_owned()),
                ..FormatOptions::default()
            };
            let mut document = Document::empty();
            let mut attr = Attr::empty();
            attr.key_values.push(("lang".into(), "gl".into()));
            let span = Inline::Span(attr.clone(), vec![Inline::Str("mot".into())]);
            let galician = MetaValue::String("gl".into());
            match place {
                "span" => document.blocks.push(Block::Para(vec![span])),
                "heading" => document.blocks.push(Block::Header(1, attr, vec![])),
                "title" => {
                    let title = MetaValue::Inlines(vec![span]);
                    document.metadata.insert("title".into(), title);
                }
                "variable" => options.template.variables.insert("lang", "gl"),
                "language" => options.template.language = Some("gl".into()),
                _ => {
                    document.metadata.insert("lang".into(), galician.clone());
                    options.template.metadata = vec![("lang".into(), galician)];
                }
            }
            if has_formula {
                let formula = Inline::Math(MathType::InlineMath, "x".into());
                document.blocks.push(Block::Para(vec![formula]));
            }
            let mut context = empty_conversion_context();
            let mut output = BufferedOutput::default();
            let result = PdfWriter.write(&document, &options, &mut context, &mut output);
            assert_eq!(result.is_err(), has_formula, "{place}: {result:?}");
            if let Err(error) = result {
                assert!(error.to_string().contains("language \"gl\""), "{error}");
            }
        }
    }
}

/// A document in a language with a formula, and the source that an engine gets.
fn source_in_language(
    language: &str,
    formula: &str,
    change: impl Fn(&mut Document, &mut FormatOptions),
) -> Result<String, crate::registry::FormatError> {
    let scratch = Scratch::new();
    let executable = fake_engine(&scratch, "pdflatex", "success");
    let mut options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut document = Document::empty();
    let mut attr = Attr::empty();
    attr.key_values.push(("lang".into(), language.into()));
    let formula = Inline::Math(MathType::InlineMath, formula.into());
    document.blocks.push(Block::Para(vec![formula.clone()]));
    document
        .blocks
        .push(Block::Para(vec![Inline::Span(attr, vec![formula])]));
    document
        .metadata
        .insert("lang".into(), MetaValue::String(language.into()));
    change(&mut document, &mut options);
    let mut context = empty_conversion_context();
    let mut output = BufferedOutput::default();
    let result = PdfWriter.write(&document, &options, &mut context, &mut output);
    let source = fs::read_to_string(scratch.0.join("input.log"));
    match result {
        Ok(()) => Ok(source.unwrap()),
        Err(error) => {
            assert!(source.is_err(), "{language}: an engine ran");
            Err(error)
        }
    }
}

#[test]
fn a_formula_reaches_the_engine_in_every_language_as_in_english() {
    let formula = r#"\lim_{x \to 0.5} f'(x) < 3,14 : \text{"a; b! ~c 'd}"#;
    for language in [
        "en", "de", "fr", "es", "it", "pt", "nl", "pl", "cs", "tr", "he", "xx",
    ] {
        let source = source_in_language(language, formula, |_, _| {}).unwrap();
        let (preamble, body) = source.split_once("\\begin{document}").unwrap();
        let written = r#"\(\lim_{x \to 0.5} f'(x) < 3,14 : \text{"a; b! ~c 'd}\)"#;
        assert_eq!(body.matches(written).count(), 2, "{language}: {body}");
        if language != "xx" {
            assert!(preamble.contains("shorthands=off"), "{language}");
        }
        for hostile in [
            r"\input{/etc/passwd}",
            r"\text{\input{/etc/passwd}}",
            r"\text{^^5cinput x}",
            r"\text{a}}\input x",
            r"\useshorthands{!}",
            r"\shorthandon{:}",
            r"\declare@shorthand{french}{:}{x}",
            r"\selectlanguage{galician}",
            r"\foreignlanguage{galician}{0.5}",
            r"\es@period@code",
            r"\decimalpoint",
            r"\DecimalMathComma",
        ] {
            let result = source_in_language(language, hostile, |_, _| {});
            assert!(result.is_err(), "{language}: {hostile}");
        }
    }
}

#[test]
fn a_document_cannot_turn_the_shorthands_of_a_language_on() {
    type Change = fn(&mut Document, &mut FormatOptions);
    let changes: [(Change, bool); 6] = [
        (
            |_, options| options.template.variables.insert("shorthands", true),
            true,
        ),
        (
            |document, _| {
                let on = MetaValue::Bool(true);
                document.metadata.insert("shorthands".into(), on);
            },
            true,
        ),
        (
            |document, _| {
                let options = MetaValue::String("activeacute".into());
                document.metadata.insert("babeloptions".into(), options);
            },
            true,
        ),
        (
            |document, _| {
                let options = MetaValue::String("provide+=*".into());
                document.metadata.insert("babeloptions".into(), options);
            },
            true,
        ),
        (
            |document, _| {
                let options = MetaValue::String("provide*=*".into());
                document.metadata.insert("babeloptions".into(), options);
            },
            false,
        ),
        (
            |_, options| {
                let source = r"\usepackage{babel}\begin{document}$body$\end{document}";
                options.template.template = Some(source.into());
            },
            true,
        ),
    ];
    for (case, (change, is_refused)) in changes.into_iter().enumerate() {
        let result = source_in_language("fr", "x : y", change);
        assert_eq!(result.is_err(), is_refused, "{case}: {result:?}");
    }
}

#[test]
fn raw_tex_is_accepted_only_when_it_is_one_displayed_formula() {
    for (engine, source, is_accepted) in [
        ("pdflatex", "\\begin{align}\na &= b\n\\end{align}", true),
        ("pdflatex-dev", "\\begin{align}\na &= b\n\\end{align}", true),
        ("lualatex", "\\begin{align}\na &= b\n\\end{align}", true),
        ("lualatex-dev", "\\begin{align}\na &= b\n\\end{align}", true),
        ("latexmk", "\\begin{align}\na &= b\n\\end{align}", true),
        ("tectonic", "\\begin{align}\na &= b\n\\end{align}", true),
        ("lualatex", r"\directlua{os.exit()}", false),
        ("tectonic", r"\input{tide}", false),
        ("pdflatex-dev", r"\input{tide}", false),
        ("pdflatex", r"\begin{align}\input{tide}\end{align}", false),
        ("pdflatex", r"\begin{align}a\end{align}\input{tide}", false),
        ("pdflatex", r"\input{tide}", false),
        ("pdflatex", "x", false),
    ] {
        for is_block in [true, false] {
            let scratch = Scratch::new();
            let executable = fake_engine(&scratch, engine, "success");
            let mut document = Document::empty();
            document.blocks.push(if is_block {
                Block::RawBlock("tex".into(), source.into())
            } else {
                Block::Para(vec![Inline::RawInline("LaTeX".into(), source.into())])
            });
            let result = converted(&document, &executable, &mut empty_conversion_context());
            assert_eq!(result.is_ok(), is_accepted, "{engine} {source}: {result:?}");
            assert_eq!(scratch.0.join("args.log").exists(), is_accepted);
        }
    }
}

const PNG: &[u8] = include_bytes!("raster-swatch.png");
const JPEG: &[u8] = include_bytes!("raster-swatch.jpg");

fn image_document(paths: &[&str]) -> Document {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(
        paths
            .iter()
            .map(|path| {
                Inline::Image(
                    Attr::empty(),
                    vec![Inline::Str("Swatch".to_owned())],
                    Target {
                        url: (*path).to_owned(),
                        title: String::new(),
                    },
                )
            })
            .collect(),
    ));
    document
}

fn image_context(scratch: &Scratch, quotas: ResourceQuotas) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: scratch.0.clone(),
        allowed_roots: vec![scratch.0.clone()],
        search_paths: Vec::new(),
        quotas,
        source: None,
    })
    .unwrap()
}

fn image_writer_error(
    document: &Document,
    executable: &Path,
    context: &mut ConversionContext,
) -> String {
    let options = FormatOptions {
        pdf_engine: Some(executable.to_string_lossy().into_owned()),
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    let error = PdfWriter
        .write(document, &options, context, &mut output)
        .unwrap_err();
    assert!(output.main.is_empty());
    error.to_string()
}

/// No engine gets the name that the document has for an image. groff gets no
/// file, and the engines that read HTML need not open one.
#[test]
fn every_engine_gets_images_only_under_generated_names() {
    let images = Scratch::new();
    fs::write(images.0.join("private.png"), PNG).unwrap();
    let document = image_document(&["private.png"]);
    for (engine, _, extension, _) in routes() {
        let (source, message) = engine_input(&document, engine, &images);
        let source = source.unwrap_or_else(|| panic!("{engine}: {message}"));
        let expected = match extension {
            "html" => "src=\"data:image/png;base64,iVBORw0KGgo",
            "ms" => "[IMAGE: Swatch] \\\" \"image-0\"",
            "typ" => "image(\"image-0.png\", alt: \"Swatch\")",
            _ if engine == "context" => "\\externalfigure[image-0.png]",
            _ => "{image-0.png}",
        };
        assert!(source.contains(expected), "{engine}: {source}");
        assert!(!source.contains("private"), "{engine}: {source}");
    }
}

/// A small file can declare more pixels than an engine has memory for.
#[test]
fn images_with_too_many_pixels_reach_no_engine() {
    let png = |width: u32, height: u32| {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    };
    // A comment goes first, where `ImageSize` gives up.
    let jpeg = |width: u16, height: u16| {
        let mut bytes = b"\xff\xd8\xff\xfe\x00\x04hi\xff\xff\xc2\x00\x11\x08".to_vec();
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes
    };
    let images = Scratch::new();
    for (engine, _, extension, _) in routes() {
        for (name, bytes, problem) in [
            ("most.png", png(16_384, 16_384), None),
            ("more.png", png(16_385, 16_384), Some("pixel limit")),
            ("huge.png", png(u32::MAX, u32::MAX), Some("pixel limit")),
            ("most.jpg", jpeg(16_384, 16_384), None),
            ("more.jpg", jpeg(16_384, 16_385), Some("pixel limit")),
            (
                "cut.jpg",
                b"\xff\xd8\xff\xe0\x00".to_vec(),
                Some("cannot be read"),
            ),
            (
                "none.jpg",
                b"\xff\xd8\xff\xda\x00\x02".to_vec(),
                Some("cannot be read"),
            ),
        ] {
            fs::write(images.0.join(name), bytes).unwrap();
            let (source, message) = engine_input(&image_document(&[name]), engine, &images);
            // groff opens no image, so none is too large for it.
            let problem = problem.filter(|_| extension != "ms");
            assert_eq!(
                source.is_none(),
                problem.is_some(),
                "{engine} {name}: {message}"
            );
            assert!(
                message.contains(problem.unwrap_or_default()),
                "{engine} {name}: {message}"
            );
        }
    }
}

/// groff prints the description of any other image and opens none of them.
#[test]
fn groff_opens_no_image() {
    let images = Scratch::new();
    for name in ["a.svg", "b.gif", "c.pdf", "d.ps", "e.EPS", "f.png"] {
        fs::write(images.0.join(name), format!("%PDF-1.4 {name}")).unwrap();
    }
    for engine in ["groff", "pdfroff"] {
        for name in ["a.svg", "b.gif", "f.png"] {
            let (source, _) = engine_input(&image_document(&[name]), engine, &images);
            let source = source.unwrap();
            assert!(source.contains("[IMAGE: Swatch]"), "{engine}: {source}");
        }
        for name in ["c.pdf", "d.ps", "e.EPS", "data:application/pdf,x"] {
            let (source, message) = engine_input(&image_document(&[name]), engine, &images);
            assert!(source.is_none(), "{engine} {name}");
            assert!(message.contains("PostScript images"), "{message}");
        }
    }
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut encoder, bytes).unwrap();
    encoder.finish().unwrap()
}

/// Neither the name nor the compression of an SVG image leads past the filter.
#[test]
fn compressed_svg_images_reach_no_engine_as_they_are() {
    let hostile = include_bytes!("hostile.svg");
    let packed = gzip(hostile);
    let (start, end) = hostile.split_at(hostile.len() / 2);
    let members = [gzip(start), gzip(end)].concat();
    let images = Scratch::new();
    fs::write(images.0.join("plain.svg"), hostile).unwrap();
    for (name, bytes, problem) in [
        ("packed.svgz", packed.clone(), None),
        ("PACKED.SVGZ", packed.clone(), None),
        ("packed.svg", packed.clone(), None),
        ("plain.svgz", hostile.to_vec(), None),
        ("members.svgz", members, None),
        ("nested.svgz", gzip(&packed), Some("more than once")),
        ("nested.svg", gzip(&packed), Some("more than once")),
        (
            "cut.svgz",
            packed[..packed.len() - 9].to_vec(),
            Some("damaged"),
        ),
        (
            "more.svgz",
            [&packed[..], hostile].concat(),
            Some("other data"),
        ),
        // The name says that it is no SVG image.
        ("packed.png", packed.clone(), Some("only PNG, JPEG")),
    ] {
        fs::write(images.0.join(name), bytes).unwrap();
        for (engine, _, extension, _) in routes() {
            // groff opens no image.
            if extension == "ms" {
                continue;
            }
            let route = super::resolve_route(Some(engine), None).unwrap();
            let stage = |name: &str| {
                let document = image_document(&[name]);
                let mut staged = document.clone();
                let mut context = image_context(&images, ResourceQuotas::default());
                let files = super::images::stage(&mut staged, &document, route, &mut context)?;
                let files: Vec<_> = files.into_iter().map(|file| file.bytes).collect();
                Ok::<_, crate::registry::FormatError>((staged, files))
            };
            match (stage(name), problem) {
                // The engine gets just what it gets for the plain image, whose
                // content another test checks.
                (Ok(staged), None) => {
                    assert!(staged == stage("plain.svg").unwrap(), "{engine} {name}");
                }
                (Err(error), Some(problem)) => {
                    assert!(error.to_string().contains(problem), "{name}: {error}");
                    if extension == "tex" && engine != "context" && name != "packed.png" {
                        assert_eq!(error.engine_status, Some(43), "{engine} {name}");
                    }
                }
                (result, _) => panic!("{engine} {name}: {:?}", result.err()),
            }
        }
    }
}

/// An SVG image can name files and hosts and hold scripts. What an engine gets
/// is written anew without them.
#[test]
fn svg_images_reach_engines_only_when_written_anew() {
    let images = Scratch::new();
    fs::write(images.0.join("private.svg"), include_bytes!("hostile.svg")).unwrap();
    let document = image_document(&["private.svg"]);
    for (engine, _, extension, _) in routes() {
        let scratch = Scratch::new();
        let mut context = image_context(&images, ResourceQuotas::default());
        let route = super::resolve_route(Some(engine), None).unwrap();
        let mut staged_document = document.clone();
        let staged =
            super::images::stage(&mut staged_document, &document, route, &mut context).unwrap();
        let warnings = context.take_warnings().len();
        if extension == "ms" {
            assert!(staged.is_empty() && warnings == 0, "{engine}");
            continue;
        }
        assert_eq!(warnings, 1, "{engine}");
        let (name, markup) = match staged.first() {
            Some(image) => (
                image.name.clone(),
                String::from_utf8(image.bytes.to_vec()).unwrap(),
            ),
            None => {
                let executable = fake_engine(&scratch, engine, "success");
                let mut context = image_context(&images, ResourceQuotas::default());
                converted(&document, &executable, &mut context).unwrap();
                let source = fs::read_to_string(scratch.0.join("input.log")).unwrap();
                let (_, data) = source
                    .split_once("src=\"data:image/svg+xml;base64,")
                    .unwrap_or_else(|| panic!("{engine}: {source}"));
                let (data, _) = data.split_once('"').unwrap();
                let markup = base64::Engine::decode(
                    &base64::engine::general_purpose::STANDARD,
                    data.as_bytes(),
                )
                .unwrap();
                (String::new(), String::from_utf8(markup).unwrap())
            }
        };
        let expected = match extension {
            "html" => "",
            "typ" => "image-0.svg",
            _ => "image-0.pdf",
        };
        assert_eq!(name, expected, "{engine}");
        assert_eq!(
            staged.first().and_then(|image| image.to_convert.as_deref()),
            (extension == "tex").then_some("private.svg"),
            "{engine}"
        );
        assert!(
            markup.contains("Tide") && markup.contains("teal"),
            "{markup}"
        );
        for named in ["host.example", "script", "DOCTYPE", "stylesheet", "onload"] {
            assert!(!markup.contains(named), "{engine}: {markup}");
        }
    }
}

/// What `engine` gets for images with these addresses and page attributes: the
/// addresses in its source, and the files.
fn staged_images(
    images: &Scratch,
    engine: &str,
    wanted: &[(&str, Option<&str>)],
    quotas: ResourceQuotas,
) -> Result<(Vec<String>, Vec<super::images::StagedImage>), crate::registry::FormatError> {
    let names: Vec<_> = wanted.iter().map(|(name, _)| *name).collect();
    let mut document = image_document(&names);
    let Block::Para(inlines) = &mut document.blocks[0] else {
        unreachable!()
    };
    for (inline, (_, page)) in inlines.iter_mut().zip(wanted) {
        let Inline::Image(attr, ..) = inline else {
            unreachable!()
        };
        let page = page.map(|page| ("page".to_owned(), page.to_owned()));
        attr.key_values.extend(page);
    }
    let route = super::resolve_route(Some(engine), None).unwrap();
    let mut staged = document.clone();
    let mut context = image_context(images, quotas);
    let files = super::images::stage(&mut staged, &document, route, &mut context)?;
    let Block::Para(inlines) = &staged.blocks[0] else {
        unreachable!()
    };
    let addresses = inlines.iter().map(|inline| match inline {
        Inline::Image(attr, _, target) => {
            assert!(attr.key_values.is_empty(), "{attr:?}");
            target.url.clone()
        }
        other => panic!("{other:?}"),
    });
    Ok((addresses.collect(), files))
}

const SHEETS: &[u8] = include_bytes!("survey-sheets.pdf");

/// Engines that show a PDF image get one page of it, written anew. Whatever its
/// name is, no engine gets the file of the document.
#[test]
fn pdf_images_reach_engines_only_when_written_anew() {
    let images = Scratch::new();
    fs::write(images.0.join("private.pdf"), SHEETS).unwrap();
    fs::write(images.0.join("private.png"), SHEETS).unwrap();
    fs::write(images.0.join("private"), SHEETS).unwrap();
    assert!(SHEETS.windows(10).any(|part| part == b"JavaScript"));
    for (engine, _, extension, _) in routes() {
        for name in ["private.pdf", "private.png", "private"] {
            let staged = staged_images(&images, engine, &[(name, None)], Default::default());
            if extension == "html" || extension == "ms" && name == "private.pdf" {
                let error = staged.err().unwrap();
                assert!(error.message.contains("not supported with the"), "{error}");
                assert_eq!(error.engine_status, None);
                continue;
            }
            let (addresses, files) = staged.unwrap();
            if extension == "ms" {
                assert!(files.is_empty() && addresses == ["image-0"], "{engine}");
                continue;
            }
            assert_eq!(addresses, ["image-0.pdf"], "{engine}");
            assert_eq!(files[0].name, "image-0.pdf");
            assert_eq!(files[0].to_convert, None);
            let text = String::from_utf8_lossy(&files[0].bytes);
            assert!(text.contains("/CropBox[0 0 180 60]"), "{text}");
            for left_out in ["JavaScript", "OpenAction", "Annot", "example.test"] {
                assert!(!text.contains(left_out), "{engine}: {text}");
            }
        }
    }
}

/// Only the LaTeX writer of Pandoc passes the number of a page on.
#[test]
fn a_page_of_a_pdf_image_is_chosen_for_latex_only() {
    let images = Scratch::new();
    fs::write(images.0.join("a.pdf"), SHEETS).unwrap();
    let wanted = [
        ("a.pdf", None),
        ("a.pdf", Some("2")),
        ("./a.pdf", Some("02")),
        ("a.pdf", Some("1")),
    ];
    let (addresses, files) =
        staged_images(&images, "xelatex", &wanted, Default::default()).unwrap();
    let [first, second] = ["image-0.pdf", "image-1.pdf"];
    assert_eq!(addresses, [first, second, second, first]);
    assert_ne!(files[0].bytes, files[1].bytes);
    let (addresses, files) =
        staged_images(&images, "context", &wanted, Default::default()).unwrap();
    assert_eq!((addresses, files.len()), (vec![first.to_owned(); 4], 1));
    for page in ["4", "0", "-1", "x", "2,angle=90", "2}", ""] {
        let wanted = [("a.pdf", Some(page))];
        let error = staged_images(&images, "pdflatex", &wanted, Default::default())
            .err()
            .unwrap();
        assert_eq!(error.engine_status, Some(43), "{page}: {error}");
        assert!(error.message.contains("image a.pdf"), "{error}");
        assert!(error.message.contains("page"), "{error}");
    }
}

/// Reading, unpacking and writing count like the bytes of another image, for
/// each page once.
#[test]
fn work_on_pdf_images_counts_towards_the_limit_of_the_document() {
    let images = Scratch::new();
    fs::write(images.0.join("a.pdf"), SHEETS).unwrap();
    let stage = |pages: &[&str], max_total_bytes| {
        let quotas = ResourceQuotas {
            max_total_bytes,
            ..ResourceQuotas::default()
        };
        let wanted: Vec<_> = pages.iter().map(|page| ("a.pdf", Some(*page))).collect();
        staged_images(&images, "pdflatex", &wanted, quotas)
            .map(|(_, files)| files.len())
            .map_err(|error| error.message)
    };
    let enough = (SHEETS.len() as u64..)
        .step_by(1_000)
        .find(|limit| stage(&["2"], *limit).is_ok())
        .unwrap();
    assert!(enough > 2 * SHEETS.len() as u64);
    assert_eq!(stage(&["2"; 50], enough), Ok(1));
    let error = stage(&["2", "3"], enough).unwrap_err();
    assert!(error.contains("limit") || error.contains("too much work"));
}

/// An engine that draws in processes of its own cannot hide their memory.
#[cfg(target_os = "linux")]
#[test]
fn memory_is_that_of_a_program_and_all_it_started() {
    use std::os::unix::process::CommandExt as _;
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "sh -c 'sleep 100; :' & sleep 100"])
        .process_group(0)
        .spawn()
        .unwrap();
    let alone = |id: u32| {
        let status = fs::read_to_string(format!("/proc/{id}/status")).unwrap();
        let line = status
            .lines()
            .find(|line| line.starts_with("VmRSS:"))
            .unwrap();
        line.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u64>()
            .unwrap()
            * 1024
    };
    let started = Instant::now();
    // Three more processes, of which one is not started by the first.
    let mut is_counted = false;
    while !is_counted && started.elapsed() < Duration::from_secs(60) {
        is_counted = super::resident_memory(child.id()) > alone(child.id()) * 2;
        std::thread::sleep(Duration::from_millis(5));
    }
    super::stop_engine(&mut child);
    assert!(is_counted);
    assert_eq!(super::resident_memory(child.id()), 0);
}

/// pdfroff makes and removes files all the time, also while they are counted.
#[test]
fn files_that_vanish_do_not_count_as_too_large() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("kept"), b"12345").unwrap();
    let is_done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !is_done.load(Ordering::Relaxed) {
                let directory = scratch.0.join("temporary");
                fs::create_dir(&directory).unwrap();
                for name in ["a", "b", "c"] {
                    fs::write(directory.join(name), b"").unwrap();
                    fs::write(scratch.0.join(name), b"").unwrap();
                }
                fs::remove_dir_all(&directory).unwrap();
                for name in ["a", "b", "c"] {
                    fs::remove_file(scratch.0.join(name)).unwrap();
                }
            }
        });
        let sizes: Vec<_> = (0..5_000)
            .map(|_| super::directory_size(&scratch.0).map_err(|error| error.to_string()))
            .collect();
        is_done.store(true, Ordering::Relaxed);
        assert!(sizes.iter().all(|size| *size == Ok(5)), "{sizes:?}");
    });
    assert!(super::directory_size(&scratch.0.join("missing")).is_err());
}

/// A message does not repeat an image that is in the document itself, and an
/// embedded font counts only where it would be used.
#[test]
fn a_warning_about_an_svg_image_is_short() {
    let svg = format!(
        "<svg><style>@font-face{{font-family:a;src:url(a)}}</style><text>{}</text></svg>",
        "a ".repeat(50_000)
    );
    let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, svg);
    let document = image_document(&[&format!("data:image/svg+xml;base64,{data}")]);
    for (engine, count) in [("xelatex", 0), ("typst", 0), ("weasyprint", 1)] {
        let route = super::resolve_route(Some(engine), None).unwrap();
        let mut context = empty_conversion_context();
        super::images::stage(&mut document.clone(), &document, route, &mut context).unwrap();
        let warnings = context.take_warnings();
        assert_eq!(warnings.len(), count, "{engine}");
        assert!(warnings.iter().all(|warning| warning.message.len() < 1000));
    }
}

/// The converter gets generated names, no shell, and no more time than is left.
#[test]
fn svg_images_are_converted_within_limits() {
    let image = |name: &str| super::images::StagedImage {
        name: name.to_owned(),
        bytes: b"<svg/>".to_vec().into(),
        to_convert: Some("$(touch private).svg".to_owned()),
    };
    let route = super::resolve_route(Some("pdflatex"), None).unwrap();
    let convert = |mode: &str, limit: Duration| {
        let scratch = Scratch::new();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/compat/pdf/writer")
            .join(format!("converter-{mode}.sh"));
        let result = super::convert_drawing(
            fixture.to_str().unwrap(),
            &image("image-0.pdf"),
            "$(touch private).svg",
            route,
            &scratch.0,
            Instant::now() + limit,
        );
        let output = fs::read_to_string(scratch.0.join("image-0.pdf")).unwrap_or_default();
        assert_eq!(fs::read(scratch.0.join("image-0.svg")).unwrap(), b"<svg/>");
        (result, output)
    };
    let (result, output) = convert("success", Duration::from_secs(60));
    result.unwrap();
    assert_eq!(
        output,
        "%PDF-test\n-f\npdf\n-a\n--dpi-x\n96\n--dpi-y\n96\n-o\nimage-0.pdf\nimage-0.svg\n"
    );
    for (mode, limit, problem) in [
        ("failure", 60_000, "Error reading SVG"),
        ("nothing", 60_000, "made no PDF image"),
        ("timeout", 50, "time limit"),
        ("missing", 60_000, "which is not installed"),
    ] {
        let (result, _) = convert(mode, Duration::from_millis(limit));
        let error = result.unwrap_err();
        assert_eq!(error.engine_status, Some(43), "{mode}");
        let message = error.to_string();
        assert!(message.contains(problem), "{mode}: {message}");
        assert!(message.contains("$(touch private).svg"), "{message}");
    }
}

/// An option of its own must not come from a margin of the document.
#[test]
fn wkhtmltopdf_gets_only_plain_page_settings_of_a_document() {
    let text = |value: &str| MetaValue::Inlines(vec![Inline::Str(value.to_owned())]);
    let route = super::resolve_route(Some("wkhtmltopdf"), None).unwrap();
    let arguments = |fields: &[(&str, &str)]| {
        let mut document = Document::empty();
        for (name, value) in fields {
            document.metadata.insert((*name).to_owned(), text(value));
        }
        super::page_arguments(route, &document, &FormatOptions::default())
    };
    let default = arguments(&[]);
    assert_eq!(default.len(), 8);
    let given = arguments(&[
        ("margin-top", "2.5cm"),
        ("papersize", "a5"),
        ("margin-left", "30"),
    ]);
    assert_eq!(given[..2], ["--page-size", "a5"]);
    assert_eq!(given[4..6], ["--margin-top", "2.5cm"]);
    assert_eq!(given[8..], ["--margin-left", "30"]);
    for hostile in [
        "--post-file",
        "-1",
        "1 --script",
        "",
        "1in;",
        "éin",
        "11111111111111111in",
    ] {
        assert_eq!(
            arguments(&[("margin-top", hostile), ("margin-bottom", hostile)]),
            default,
            "{hostile}"
        );
    }
    assert_eq!(arguments(&[("papersize", "--post-file")]), default);
}

/// An image in the text of the source counts each time it is used.
#[test]
fn repeated_images_cannot_make_the_source_of_an_html_engine_huge() {
    let images = Scratch::new();
    let mut large = PNG.to_vec();
    large.resize(8 * 1024 * 1024, 0);
    fs::write(images.0.join("large.png"), large).unwrap();
    let document = image_document(&["large.png"; 20]);
    let (source, message) = engine_input(&document, "weasyprint", &images);
    assert!(source.is_none());
    assert!(
        message.contains("image reference byte limit exceeded"),
        "{message}"
    );
}

#[test]
fn pdf_image_reference_budget_counts_repeats_and_aliases_before_resolution() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("swatch.png"), PNG).unwrap();
    let document = image_document(&["swatch.png", "swatch.png", "./swatch.png"]);
    let executable = fake_engine(&scratch, "pdflatex", "success");
    let mut context = image_context(
        &scratch,
        ResourceQuotas {
            max_input_bytes: 64,
            ..ResourceQuotas::default()
        },
    );
    let error = image_writer_error(&document, &executable, &mut context);
    assert!(
        error.contains("image reference byte limit exceeded"),
        "{error}"
    );
    assert_eq!(context.total_bytes(), 0);
    assert!(!scratch.0.join("cwd.log").exists());
}

#[test]
fn an_unpacked_svg_image_counts_towards_the_limits() {
    let source = |fill: &str| format!("<svg><rect fill='{fill}'/>{}</svg>", " ".repeat(50_000));
    let sources = [source("red"), source("tan")];
    let size = sources[0].len() as u64;
    let scratch = Scratch::new();
    let mut packed = 0;
    for (name, source) in ["a.svgz", "b.svgz"].iter().zip(&sources) {
        let bytes = gzip(source.as_bytes());
        packed += bytes.len() as u64;
        fs::write(scratch.0.join(name), bytes).unwrap();
    }
    // The third use needs nothing more.
    let document = image_document(&["a.svgz", "b.svgz", "a.svgz"]);
    let stage = |max_resource_bytes, max_total_bytes| {
        let quotas = ResourceQuotas {
            max_resource_bytes,
            max_total_bytes,
            ..ResourceQuotas::default()
        };
        let route = super::resolve_route(Some("pdflatex"), None).unwrap();
        let mut context = image_context(&scratch, quotas);
        super::images::stage(&mut document.clone(), &document, route, &mut context)
            .map(|staged| staged.len())
            .map_err(|error| error.to_string())
    };
    let total = 2 * size + packed;
    assert_eq!(stage(size, total), Ok(2));
    let error = stage(size - 1, total).unwrap_err();
    assert!(error.contains("a.svgz") && error.contains("unpacks to more"));
    let error = stage(size, total - 1).unwrap_err();
    assert!(error.contains("b.svgz") && error.contains("unpacks to more"));
}

#[test]
fn pdf_image_staging_deduplicates_distinct_filenames_by_digest() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("swatch.png"), PNG).unwrap();
    fs::write(scratch.0.join("same-bytes.bin"), PNG).unwrap();
    let document = image_document(&["swatch.png", "swatch.png", "same-bytes.bin"]);
    let mut staged_document = document.clone();
    let mut context = image_context(
        &scratch,
        ResourceQuotas {
            max_total_bytes: PNG.len() as u64,
            max_resources: 1,
            ..ResourceQuotas::default()
        },
    );
    let images = super::images::stage(
        &mut staged_document,
        &document,
        super::resolve_route(Some("pdflatex"), None).unwrap(),
        &mut context,
    )
    .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(&*images[0].bytes, PNG);
    assert_eq!(images[0].name, "image-0.png");
    assert_eq!(staged_document, image_document(&["image-0.png"; 3]));
}

#[test]
fn pdf_image_staging_applies_quotas_to_carried_assets() {
    let scratch = Scratch::new();
    let mut document = image_document(&["swatch.png", "swatch.jpg"]);
    let mut packaging = image_context(&scratch, ResourceQuotas::default());
    for (name, bytes) in [("swatch.png", PNG), ("swatch.jpg", JPEG)] {
        let asset = packaging
            .register_internal(name.to_owned(), None, bytes.to_vec())
            .unwrap();
        document.media_references.push(MediaReference {
            logical_path: name.to_owned(),
            digest: asset.digest,
        });
        document.media.insert(asset).unwrap();
    }
    for (quotas, limit) in [
        (
            ResourceQuotas {
                max_resource_bytes: PNG.len() as u64 - 1,
                ..Default::default()
            },
            "image resource byte limit",
        ),
        (
            ResourceQuotas {
                max_total_bytes: (PNG.len() + JPEG.len()) as u64 - 1,
                ..Default::default()
            },
            "image staging byte limit",
        ),
        (
            ResourceQuotas {
                max_resources: 1,
                ..Default::default()
            },
            "image resource count limit",
        ),
    ] {
        let mut context = image_context(&scratch, quotas);
        let staged = super::images::stage(
            &mut document.clone(),
            &document,
            super::resolve_route(Some("pdflatex"), None).unwrap(),
            &mut context,
        );
        let Err(error) = staged else {
            panic!("expected {limit}")
        };
        assert!(error.to_string().contains(limit), "{error}");
    }
}

#[test]
fn unavailable_or_unsupported_pdf_images_fail_before_launch() {
    let scratch = Scratch::new();
    let inaccessible = Scratch::new();
    fs::write(inaccessible.0.join("swatch.png"), PNG).unwrap();
    symlink(
        inaccessible.0.join("swatch.png"),
        scratch.0.join("outside.png"),
    )
    .unwrap();
    fs::write(scratch.0.join("not-an-image.png"), b"Swatch description").unwrap();
    let executable = fake_engine(&scratch, "pdflatex", "success");
    for (path, message) in [
        ("outside.png", "outside explicitly allowed roots"),
        (
            "https://example.invalid/raster.png",
            "remote images are not supported",
        ),
        ("not-an-image.png", "only PNG, JPEG"),
    ] {
        let mut context = image_context(&scratch, ResourceQuotas::default());
        let error = image_writer_error(&image_document(&[path]), &executable, &mut context);
        assert!(error.contains(message), "{path}: {error}");
    }
    assert!(!scratch.0.join("cwd.log").exists());
}

/// Pandoc converts the image only for the bare name of an engine. With a path,
/// as here, the engine fails with status 43.
#[test]
fn an_svg_image_fails_with_the_exit_status_of_pandoc() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("swatch.svg"), include_bytes!("swatch.svg")).unwrap();
    let executable = fake_engine(&scratch, "pdflatex", "success");
    let mut context = image_context(&scratch, ResourceQuotas::default());
    let error = converted(&image_document(&["swatch.svg"]), &executable, &mut context).unwrap_err();
    assert_eq!(error.engine_status, Some(43));
    assert!(
        error
            .to_string()
            .contains("could not convert image swatch.svg"),
        "{error}"
    );
    assert!(!scratch.0.join("cwd.log").exists());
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

#[test]
fn tex_is_told_its_directory_in_full_also_when_it_is_known_by_a_relative_path() {
    let argument = super::output_directory(Path::new("temporary/engine")).unwrap();
    let directory = argument
        .to_str()
        .unwrap()
        .strip_prefix("-output-directory=")
        .unwrap();
    assert_eq!(
        Path::new(directory),
        std::env::current_dir().unwrap().join("temporary/engine")
    );
}

/// Text can grow when it is escaped, so the size of a document says little.
#[test]
fn the_input_of_every_engine_is_limited_also_without_images() {
    let text = "~".repeat(1000);
    let mut document = Document::empty();
    document
        .blocks
        .push(Block::Para(vec![Inline::Str(text.clone())]));
    let slides = routes()
        .into_iter()
        .filter(|(_, _, extension, start)| *extension == "tex" && *start == "\\documentclass")
        .map(|(engine, ..)| (engine, Some("beamer")));
    for (engine, format) in routes()
        .into_iter()
        .map(|(engine, ..)| (engine, None))
        .chain(slides)
    {
        let scratch = Scratch::new();
        let options = FormatOptions {
            pdf_engine: Some(
                fake_engine(&scratch, engine, "success")
                    .to_string_lossy()
                    .into_owned(),
            ),
            pdf_intermediate: format.map(str::to_owned),
            ..FormatOptions::default()
        };
        let error = write_within(
            &document,
            &options,
            &mut empty_conversion_context(),
            &mut BufferedOutput::default(),
            text.len() as u64,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("input byte limit exceeded"),
            "{engine}: {error}"
        );
        assert!(!scratch.0.join("args.log").exists(), "{engine}");
    }
}

#[test]
fn escaping_and_images_count_towards_the_input_limit() {
    let image = |bytes: &[u8]| super::images::StagedImage {
        name: "image-0.png".into(),
        bytes: bytes.into(),
        to_convert: None,
    };
    let check = super::check_input_size;
    assert!(check(b"1234", &[], 4).is_ok());
    assert!(check(b"12345", &[], 4).is_err());
    assert!(check(b"12", &[image(b"3"), image(b"4")], 4).is_ok());
    assert!(check(b"12", &[image(b"3"), image(b"45")], 4).is_err());
    // An image alone may not pass because the text is short, or the reverse.
    assert!(check(b"", &[image(b"12345")], 4).is_err());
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
    for engine in ["lualatex", "lualatex-dev", "typst"] {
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
