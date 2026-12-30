//! Org markup that is ambiguous or hostile has to be read, or refused, in
//! bounded time and stack.

use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::sync::mpsc;
use std::time::Duration;

fn read(source: String) -> Result<(), String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let mut context = ConversionContext::new(ResourceOptions {
                input_base: std::env::temp_dir(),
                allowed_roots: Vec::new(),
                search_paths: Vec::new(),
                quotas: folio_core::resource::ResourceQuotas::default(),
                source: None,
            })
            .unwrap();
            let registry = FormatRegistry::builtins();
            let reader = registry.reader("org").unwrap();
            let result = reader.read(source.as_bytes(), &FormatOptions::default(), &mut context);
            let _ = sender.send(result.map(drop).map_err(|error| error.to_string()));
        })
        .unwrap();
    receiver
        .recv_timeout(Duration::from_secs(60))
        .expect("the reader stops")
}

#[test]
fn repeated_openings_are_bounded() {
    for piece in [
        "/a *b _c +d ",
        "*",
        "=a ",
        "[[",
        "[[a][",
        "[fn::",
        "{{{",
        "$a ",
        "\\a{",
        "\\url{%",
        "\\foo<",
        "<<a",
        "[cite:",
        "@@a:",
        "a:",
        "src_a{",
        "a_{",
        "*/_+",
        "\\begin{a}\n",
        "#+begin_quote\n",
        "- a\n",
        "* a\n",
        "** a\n*** b\n",
        "| a |\n",
        "[fn:1] a\n",
        ":a:\n",
        "a\n#+begin_src a\n",
        "  - a\n    - b\n",
    ] {
        read(piece.repeat(60_000 / piece.len())).ok();
    }
}

#[test]
fn unusual_white_space_does_not_stop_the_reader() {
    for space in [
        '\u{a0}', '\u{85}', '\u{b}', '\u{c}', '\u{2028}', '\u{2029}', '\u{3000}',
    ] {
        for template in [
            "@",
            "*@a@* =@=",
            "- @\n- a\n",
            "|@|\n",
            "* @\n@",
            "[fn:1]@\n@\n",
            "#+@:@\n",
            "@\n@\n",
        ] {
            read(template.replace('@', &space.to_string())).unwrap();
        }
    }
}

#[test]
fn macros_that_use_themselves_end() {
    read("#+macro: m {{{m}}}{{{m}}}\n{{{m}}}\n".to_owned()).ok();
}
