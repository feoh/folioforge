//! Markup that is ambiguous, malformed or hostile has to be read, or refused,
//! in bounded time.

use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::sync::mpsc;
use std::time::Duration;

fn read(source: String) -> Result<String, String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let registry = FormatRegistry::builtins();
            let reader = registry.reader("asciidoc").unwrap();
            let mut context = ConversionContext::new(ResourceOptions {
                input_base: std::env::temp_dir(),
                allowed_roots: Vec::new(),
                search_paths: Vec::new(),
                quotas: folio_core::resource::ResourceQuotas::default(),
                source: None,
            })
            .unwrap();
            let result = reader
                .read(source.as_bytes(), &FormatOptions::default(), &mut context)
                .map(|document| {
                    let json = folio_formats::json::encode(&document).unwrap();
                    String::from_utf8(json).unwrap()
                })
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
        })
        .unwrap();
    receiver
        .recv_timeout(Duration::from_secs(60))
        .expect("the reader stops")
}

#[test]
fn a_term_with_marks_of_two_levels_is_read_once() {
    let json = read("a::: b:: c\n".to_owned()).unwrap();
    assert_eq!(json.matches("DefinitionList").count(), 1);
    let nested = "t2::: I (see) link:f.html[:: [#i9 .c]*x* *b*,role=q] ::: y:: z\n";
    assert!(read(nested.to_owned()).is_ok());
}

#[test]
fn unusual_white_space_does_not_stop_the_reader() {
    for space in [
        '\u{a0}', '\u{85}', '\u{b}', '\u{c}', '\u{2028}', '\u{2029}', '\u{3000}',
    ] {
        for template in [
            "@",
            "@\n@\n",
            "a\n@\nb\n",
            "* @\n* a\n",
            "* a\n+\n@\nb\n",
            "a::@b\n",
            "a::\n@\nb\n",
            "[.r]@\nx\n",
            "[.r]\n@\nx\n",
            ".T\n@\n",
            "|===\n@|a@\n@\n|b\n|===\n",
            "====\n@\n====\n",
            ",===\n@\na,@\n,===\n",
            "= A\n@\n:a: b\n",
            ":a:@\n@{a}\n",
            "[verse]\na@\n@b\n",
            " @\n@a\n",
            "*@a@* `@` [@]#@# http://@ {@} <<@>> ((@))\n",
        ] {
            read(template.replace('@', &space.to_string())).ok();
        }
    }
}

#[test]
fn repeated_openings_are_bounded() {
    for piece in [
        "[",
        "[[",
        "<<",
        "((",
        "{",
        "*",
        "_a ",
        "**a",
        "`a",
        "^a",
        "\"`",
        "++",
        "+++",
        "footnote:[",
        "link:",
        "link:a[",
        "http://a[",
        "pass:[",
        "xref:a[",
        "\\",
        "[a]#",
        "::",
        "a:: ",
        "a::: ",
        "* ",
        "** a\n",
        "====\n",
        "====\n\n",
        "--\n\n",
        "____\n\n",
        "|===\n",
        "|===\n|",
        "a|\n",
        "+\n",
        "[a]\n",
        ".a\n",
        "[[a]]\n",
        "a::\n",
        "* a\n+\n",
        "* a\n+\n====\n",
        ":a: {a}{a}\n",
        "////\n\n",
        "// ",
        "'",
        "<1> a\n",
        "[a,",
        "a\"",
        "&",
        "{counter:a} ",
    ] {
        read(piece.repeat(60_000 / piece.len())).ok();
    }
}

#[test]
fn table_repeats_and_spans_are_bounded() {
    for table in [
        "|===\n4000000000*|a\n|===\n".to_owned(),
        "|===\n|a |b\n.4000000000+|a .4000000000+|b\n|c |d\n|===\n".to_owned(),
        "|===\n4000000000+|a\n|===\n".to_owned(),
        format!("|===\n900000*|{}\n|===\n", "a".repeat(100_000)),
        format!("[cols=\"1000*\"]\n,===\n{},===\n", "a\n".repeat(100_000)),
    ] {
        read(table).ok();
    }
}

#[test]
fn attribute_values_do_not_multiply_without_bound() {
    let source = format!(
        ":a: {}\n\n{}\n",
        "x".repeat(100_000),
        "{a} ".repeat(100_000)
    );
    assert!(read(source).unwrap_err().contains("16 MiB"));
}
