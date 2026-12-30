//! Code beyond a highlighting limit is written like code of an unknown
//! language, with all its text and one warning.
use folio_core::model::{Attr, Block, Document};
use folio_formats::highlight::{parse_custom_syntax, warn_about_definitions};
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::io::{Cursor, Read};
use std::path::PathBuf;

const DEFINITION: &str = r##"<language name="Tide" extensions="*.tide"><highlighting><contexts>
<context name="Normal" attribute="Normal" lineEndContext="#stay"><DetectChar char="t" attribute="Key"/></context>
</contexts><itemDatas><itemData name="Normal" defStyleNum="dsNormal"/>
<itemData name="Key" defStyleNum="dsKeyword"/></itemDatas></highlighting></language>"##;

fn write(writer: &str, language: &str, source: &str) -> (String, Vec<String>) {
    let attr = Attr {
        classes: vec![language.to_owned()],
        ..Attr::empty()
    };
    let document = Document {
        blocks: vec![Block::CodeBlock(attr, source.to_owned())],
        ..Document::empty()
    };
    let options = FormatOptions {
        syntax_definition: vec![parse_custom_syntax(DEFINITION, "tide").unwrap()],
        ..FormatOptions::default()
    };
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    warn_about_definitions(&document, &options, writer, &mut context);
    FormatRegistry::builtins()
        .writer(writer)
        .unwrap()
        .write(&document, &options, &mut context, &mut output)
        .unwrap();
    let text = if writer == "docx" {
        let mut text = String::new();
        zip::ZipArchive::new(Cursor::new(output.main))
            .unwrap()
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    } else {
        String::from_utf8(output.main).unwrap()
    };
    let warnings = context.take_warnings();
    (text, warnings.iter().map(ToString::to_string).collect())
}

fn check(language: &str, source: &str, reason: &str) {
    for writer in ["html", "latex", "docx", "ansi"] {
        let (text, warnings) = write(writer, language, source);
        let (plain, none) = write(writer, "nosuchlanguage", source);
        // Not `assert_eq`, which would print megabytes.
        let has_same_markup =
            text.replacen(language, "nosuchlanguage", 1) == plain || text == plain;
        assert!(has_same_markup, "{writer}: {language}");
        assert!(text.contains(source.trim_end()), "{writer}: {language}");
        assert_eq!(warnings.len(), 1, "{writer}: {warnings:?}");
        assert!(warnings[0].contains(reason), "{writer}: {warnings:?}");
        assert!(none.is_empty(), "{writer}: {none:?}");
    }
}

#[test]
fn a_long_line_for_a_generic_grammar_stays_plain() {
    check(
        "scss",
        &"x".repeat(72_000),
        "byte syntax-highlighting limit",
    );
}

#[test]
fn a_long_line_for_a_definition_stays_plain() {
    check(
        "tide",
        &"t".repeat(72_000),
        "byte syntax-highlighting limit",
    );
}

#[test]
fn a_long_block_for_a_definition_stays_plain() {
    check("tide", &"tide ".repeat(110_000), "byte custom syntax limit");
}

#[test]
fn a_block_of_many_bytes_stays_plain() {
    check(
        "json",
        &"x".repeat(8 * 1024 * 1024 + 1),
        "byte syntax-highlighting limit",
    );
}

#[test]
fn a_block_of_many_tokens_stays_plain() {
    check("json", &"1,".repeat(1_000_001), "token limit");
}

#[test]
fn a_long_line_and_many_lines_are_highlighted() {
    for source in [
        format!("[{}]", "\"abcdef\",".repeat(8_000)),
        "[1]\n".repeat(40_000),
    ] {
        let (html, warnings) = write("html", "json", &source);
        assert!(html.contains("<span class=\"ot\">[</span>"));
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

#[test]
fn code_that_takes_a_bundled_definition_too_long_stays_plain() {
    // Each parenthesis makes a pattern read the rest of the line.
    check(
        "asciidoc",
        &"((a".repeat(20_000),
        "takes too long to highlight",
    );
}

/// Reading each of these words to its end from every character takes far too long.
#[test]
fn a_long_shell_word_of_many_parts_is_highlighted() {
    let source = format!("echo {}", "*".repeat(300_000));
    let (text, warnings) = write("latex", "bash", &source);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(text.contains(r"\BuiltInTok{echo}"));
    assert_eq!(text.matches('*').count(), 300_000);
}

#[test]
fn short_tokens_in_many_lines_are_highlighted() {
    for (language, unit) in [
        ("scss", "$a: 1; "),
        ("markdown", "*a* `b` "),
        ("zsh", "$(( 1 )) "),
        ("vue", "<a>x</a> "),
        ("typst", "#a(1) "),
    ] {
        let line = format!("{}\n", unit.repeat(80 / unit.len()));
        let source = line.repeat(200_000 / line.len());
        let (html, warnings) = write("html", language, &source);
        assert!(warnings.is_empty(), "{language}: {warnings:?}");
        assert!(html.matches("<span class=").count() > 20_000, "{language}");
    }
}

fn definition(rules: &str) -> String {
    DEFINITION.replace(r#"<DetectChar char="t" attribute="Key"/>"#, rules)
}

#[test]
fn hostile_patterns_of_a_definition_end_at_the_limit() {
    for (rules, source) in [
        (
            r#"<RegExpr String="(?:t|t)*x" attribute="Key"/>"#,
            "t".repeat(100),
        ),
        (
            r#"<RegExpr String="(t*)*x" attribute="Key"/>"#,
            "t".repeat(100),
        ),
        (
            r#"<RegExpr String="(?:.*?){9}x" attribute="Key"/>"#,
            "t".repeat(1_000),
        ),
        (
            r#"<RegExpr String="(?=.*x)t" attribute="Key"/>"#,
            "- ".repeat(32_000),
        ),
    ] {
        let source = source.as_str();
        let options = FormatOptions {
            syntax_definition: vec![parse_custom_syntax(&definition(rules), "tide").unwrap()],
            ..FormatOptions::default()
        };
        let tokens = folio_formats::highlight::tokenize_custom_definitions(
            &options.syntax_definition,
            "tide",
            source,
        );
        match tokens {
            Ok(Some(tokens)) => {
                let text = tokens.into_iter().map(|token| token.text);
                assert_eq!(text.collect::<String>(), source);
            }
            Ok(None) => panic!("{rules}"),
            Err(error) => assert!(error.to_string().contains("too long"), "{rules}: {error}"),
        }
    }
}
