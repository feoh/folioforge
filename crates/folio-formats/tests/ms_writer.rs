use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::template::TemplateValue;
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

const FIELD_NOTES: &[u8] = include_bytes!("compat/ms/writer/field-notes.json");
const EMPTY: &[u8] = include_bytes!("compat/ms/writer/empty.json");
const RAW_HTML: &[u8] = include_bytes!("compat/ms/writer/raw-html.json");
const LEADING_PLAIN: &[u8] = include_bytes!("compat/ms/writer/leading-plain.json");
const HIGHLIGHTED_CODE_LINE_ENDS: &[u8] =
    include_bytes!("compat/odf/writer/highlighted-code-line-ends.json");
const ZERO_COLUMN_WIDTHS: &[u8] = include_bytes!("compat/xml/writer/zero-column-widths.json");
const DEFINITION_LEADING_SOFTBREAK_SPACE: &[u8] =
    include_bytes!("compat/md/writer/definition-leading-softbreak-space.json");

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn write(bytes: &[u8], standalone: bool, pdf_engine: Option<&str>) -> String {
    let options = FormatOptions {
        standalone,
        pdf_engine: pdf_engine.map(str::to_owned),
        ..Default::default()
    };
    write_with(bytes, &options)
}

fn write_with(bytes: &[u8], options: &FormatOptions) -> String {
    let document = folio_formats::json::decode(bytes).unwrap();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("ms")
        .unwrap()
        .write(&document, options, &mut context(), &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn ms_fragment_preserves_supported_structure_and_escapes_requests() {
    let output = write(FIELD_NOTES, false, None);
    assert!(output.starts_with(".SH 1\nOverview\n.LP\n"));
    assert!(output.contains(r"\f[I]north-bank\f[R]"));
    assert!(output.contains(r"\f[B]three\f[R]"));
    assert!(output.contains("Calibration note\\**.\n.FS\n"));
    assert!(output.contains(".IP \\(bu 3\nNorth station\n.RS 3\n"));
    assert!(output.contains(".PP\nSummary of station readings.\n.na\n.TS\n"));
    assert!(output.contains("l r c.\n"));
    assert!(output.contains("The estimate follows @x sup 2 + y sup 2 = z sup 2@."));
    assert!(output.contains(".PP\n.EQ\nu sup 2 + v sup 2 = w sup 2\n.EN\n"));
    assert!(output.contains("\\&.untrusted-request"));
    assert!(output.contains("\\&.leading request in code\n\\(aqapostrophe request in code"));
    assert!(!output.contains(".pdfhref"));
    assert!(!output.contains("https://example.org"));
}

#[test]
fn ms_escapes_roff_requests_at_the_start_of_plain_lines() {
    assert_eq!(
        write(LEADING_PLAIN, false, None),
        "\\&.leading request\n\\(aqapostrophe request\n"
    );
}

#[test]
fn ms_writer_preserves_duplicate_leading_term_spaces() {
    assert_eq!(
        write(DEFINITION_LEADING_SOFTBREAK_SPACE, false, None),
        r#".IP "\f[B]  t\f[R]" 3
"#
    );
}

#[test]
fn ms_highlighted_inline_code_splits_at_line_ends() {
    let output = write(HIGHLIGHTED_CODE_LINE_ENDS, false, None);
    assert!(output.contains("\\f[CR]\\*[NormalTok \"a \"]\\f[R] then"));
    assert!(output.contains("\\f[CR]\\*[NormalTok \"a\"]\n\\*[NormalTok \" b\"]\\f[R] then"));
}

#[test]
fn ms_omits_zero_column_widths() {
    let output = write(ZERO_COLUMN_WIDTHS, false, None);
    assert!(!output.contains("lw(0.0n)"));
    assert!(output.contains(".nr LL 0.0n"));
    assert!(output.contains("l lw(35.0n)."));
}

#[test]
fn ms_pdf_engine_modes_emit_link_macros_and_match_each_other() {
    let default = write(FIELD_NOTES, false, None);
    let groff = write(FIELD_NOTES, false, Some("groff"));
    let pdfroff = write(FIELD_NOTES, false, Some("pdfroff"));
    assert!(!default.contains(".pdfhref"));
    assert_eq!(groff, pdfroff);
    assert!(groff.contains(".pdfhref O 1 \"Overview\"\n"));
    assert!(groff.contains(".pdfhref M \"overview\"\n"));
    assert!(groff.contains(".pdfhref L -D \"overview\""));
    assert!(groff.contains(".pdfhref W -D \"https://example.org/river/log\""));
}

#[test]
fn ms_standalone_shell_wraps_fragment_with_title_metadata() {
    let fragment = write(FIELD_NOTES, false, None);
    let standalone = write(FIELD_NOTES, true, None);
    assert!(fragment.starts_with(".SH 1\n"));
    assert!(standalone.contains(".EQ\ndelim @@\n.EN\n.TL\nRiver Survey Field Notes\n"));
    assert!(standalone.contains(".AU\nMorgan Lee\n.AU\nPriya Shah\n"));
    assert!(standalone.find(".1C\n").unwrap() < standalone.find(".SH 1\n").unwrap());
    assert!(standalone.ends_with(&format!("{fragment}.pdfsync\n")));
}

#[test]
fn ms_drops_raw_html_and_keeps_empty_documents_empty() {
    assert_eq!(write(EMPTY, false, None), "\n");
    assert_eq!(write(RAW_HTML, false, None), ".LP\nafter\n");
}

#[test]
fn requests_after_a_line_break_inside_text_are_escaped_everywhere() {
    for inline in [
        r#"{"t":"Str","c":"a\n.PSPIC x.eps"}"#,
        r#"{"t":"Code","c":[["",[],[]],"a\n.PSPIC x.eps"]}"#,
        r#"{"t":"SmallCaps","c":[{"t":"Str","c":"a\n.PSPIC x.eps"}]}"#,
        r#"{"t":"Strong","c":[{"t":"Str","c":"\n.PSPIC x.eps"}]}"#,
    ] {
        let source = format!(
            r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{{"t":"Para","c":[{inline}]}}]}}"#
        );
        for engine in [None, Some("groff")] {
            let text = write(source.as_bytes(), false, engine);
            assert!(
                !text.lines().any(|line| line.starts_with(".PSPIC")),
                "{text}"
            );
            assert!(text.contains("\\&.PSPIC"), "{text}");
        }
    }
}

/// eqn runs the text between two `@` as its commands, and `include` reads a file.
#[test]
fn headings_and_identifiers_cannot_start_an_equation() {
    let source = br##"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[
        {"t":"Header","c":[1,["x@include /f@",[],[]],[{"t":"Str","c":"a @include /f@ \\ \""}]]},
        {"t":"Para","c":[{"t":"Link","c":[["",[],[]],[{"t":"Str","c":"@include /f@"}],["#x@include /f@",""]]}]}]}"##;
    for engine in ["groff", "pdfroff", "/usr/bin/groff"] {
        let text = write(source, false, Some(engine));
        assert!(!text.contains('@'), "{text}");
        assert!(text.contains(".pdfhref O 1 \""), "{text}");
    }
    let text = write(source, false, Some("groff"));
    assert!(text.contains(r#".pdfhref O 1 "a \[u0040]include /f\[u0040] \[u005C] \[u0022]""#));
}

/// Pandoc 3.14 reads the engine from the variable, which the option only sets.
#[test]
fn the_variable_pdf_engine_counts_before_the_option() {
    let source = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[
        {"t":"Header","c":[1,["a",[],[]],[{"t":"Str","c":"é"}]]}]}"#;
    let write = |option: Option<&str>, variable: Option<TemplateValue>| {
        let mut options = FormatOptions {
            pdf_engine: option.map(str::to_owned),
            ..FormatOptions::default()
        };
        if let Some(value) = variable {
            options.template.variables.insert("pdf-engine", value);
        }
        write_with(source.as_bytes(), &options)
    };
    let as_text = ".pdfhref O 1 \"é\"";
    let as_postscript = ".pdfhref O 1 \"\\376\\377\\000\\351\"";
    for (option, variable, outline) in [
        (None, Some("groff".into()), Some(as_text)),
        (Some("pdfroff"), Some("groff".into()), Some(as_text)),
        (Some("groff"), Some("pdfroff".into()), Some(as_postscript)),
        (None, Some("".into()), Some(as_postscript)),
        (None, Some("false".into()), Some(as_postscript)),
        (Some("groff"), Some(TemplateValue::List(Vec::new())), None),
        (Some("groff"), Some(false.into()), None),
    ] {
        let text = write(option, variable.clone());
        assert_eq!(text.contains(".pdfhref"), outline.is_some(), "{variable:?}");
        assert!(text.contains(outline.unwrap_or_default()), "{text}");
    }
}
