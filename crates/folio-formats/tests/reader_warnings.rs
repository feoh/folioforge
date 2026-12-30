//! What a reader leaves out, it names in a warning.
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::package::write_deterministic;
use folio_formats::registry::{FormatOptions, FormatRegistry};
use std::collections::BTreeMap;

fn warnings(format: &str, source: &[u8]) -> Vec<String> {
    let mut context = context();
    read(format, source, &mut context)
}

/// The warnings, and the markup that the reader passes over.
fn findings(format: &str, source: &str) -> Vec<String> {
    let mut context = context();
    context.request_information();
    read(format, source.as_bytes(), &mut context)
}

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap()
}

fn read(format: &str, source: &[u8], context: &mut ConversionContext) -> Vec<String> {
    FormatRegistry::builtins()
        .reader(format)
        .unwrap()
        .read(source, &FormatOptions::default(), context)
        .unwrap();
    context
        .take_warnings()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn each_reference_to_a_missing_note_is_reported_at_the_first_place() {
    let link = r##"<a role="doc-noteref" href="#gone">1</a>"##;
    let found = warnings(
        "html",
        format!("<p>Ebb{link} and flood{link}</p>").as_bytes(),
    );
    // Pandoc 3.14 gives the place of the first one twice as well.
    let warning = "Reference not found for 'gone' at input line 1 column 7";
    assert_eq!(found, [warning, warning]);
}

#[test]
fn a_reference_outside_the_main_part_is_reported_but_not_one_inside_an_end_note() {
    let link = |id: &str| format!(r##"<a role="doc-noteref" href="#{id}">1</a>"##);
    let page = format!(
        "<p>{}</p><main><p>{}{}</p></main>\
         <section role=\"doc-endnotes\"><ol><li id=\"n\">{}</li></ol></section>",
        link("gone"),
        link("n"),
        link("lost"),
        link("other")
    );
    let found = warnings("html", page.as_bytes());
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("'gone' at input line 1 column 4"));
    assert!(found[1].contains("'lost'"));
}

#[test]
fn a_word_field_without_its_text_is_reported() {
    let relationships = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Sheet </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>7</w:t></w:r></w:fldSimple></w:p></w:body></w:document>"#;
    let members = BTreeMap::from([
        ("_rels/.rels".to_owned(), relationships.as_bytes().to_vec()),
        ("word/document.xml".to_owned(), document.as_bytes().to_vec()),
    ]);
    let found = warnings("docx", &write_deterministic(&members).unwrap());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("field \"PAGE\" is left out"));
}

#[test]
fn skipped_html_tags_are_named_on_request_only() {
    let page = "<foo a=\"1\">x</foo>\n<p>y<!-- c --></p>\n\
                <p>z<div></div>\n<script>s</script><table></table>\n\
                <iframe src=\"lost\"></iframe><main>é<bar/></main>";
    let place = |markup: &str, line: usize, column: usize| {
        format!("Skipped '{markup}' at input line {line} column {column}")
    };
    let expected = [
        place("<foo a=\"1\">", 1, 1),
        place("</foo>", 1, 13),
        place("<!-- c -->", 2, 5),
        // A script has the place of its end tag.
        place("<script>s</script>", 4, 10),
        place("<table>", 4, 19),
        place("</table>", 4, 26),
        "Could not fetch resource lost: Could not fetch lost\n  \
         InvalidUrlException \"lost\" \"Invalid URL\""
            .to_owned(),
        place("<iframe src=\"lost\"></iframe>", 5, 20),
        place("<bar>", 5, 36),
        place("</bar>", 5, 36),
    ];
    assert_eq!(findings("html", page), expected);
    assert_eq!(warnings("html", page.as_bytes()).len(), 1);
}

#[test]
fn skipped_directives_and_missing_references_of_restructured_text_are_named() {
    let source = "a_ |b| [1]_\n\n\
                  .. foo:: x\n\n   .. bar:: y\n\n\
                  .. role:: r\n   :class: c\n\n\
                  .. include:: lost\n\n\
                  .. _c: d_\n.. _d: c_\n\nc_\n";
    let expected = [
        "Could not load include file lost at line 12 column 1",
        "Skipped '.. foo' at line 7 column 1",
        "Skipped '.. bar' at _chunk line 6 column 1",
        "Skipped ':class:' at line 10 column 1",
        "Reference not found for 'a' at line 17 column 1",
        "Reference not found for '\"b\"' at line 17 column 1",
        "Reference not found for '1' at line 17 column 1",
        "Circular reference 'c' at line 17 column 1",
    ];
    assert_eq!(findings("rst", source), expected);
    let is_warning = |finding: &&str| !finding.starts_with("Skipped");
    let found = warnings("rst", source.as_bytes());
    assert!(
        found.iter().eq(expected
            .iter()
            .copied()
            .filter(|finding| is_warning(finding)))
    );
}

#[test]
fn skipped_latex_commands_are_named_as_often_as_pandoc_reads_them() {
    let source = "\\usepackage{lost}\n\\begin{document}\n\
                  \\foo[a]{b}\\bar@ x \\foo y\n\n\
                  \\foo{c}\n\\noindent z\n\n\
                  \\newcommand{\\q}{\\foo}a \\q{}\n\n\
                  \\begin{lamp}[o]\nb\\foo\n\\end{lamp}\n\
                  \\end{document}\n";
    let expected = [
        "Could not load include file lost.sty at line 1 column 18",
        "Skipped '\\foo[a]{b}' at line 3 column 11",
        "Skipped '\\foo[a]{b}' at line 3 column 11",
        "Skipped '\\foo ' at line 3 column 24",
        "Skipped '\\foo{c}' at line 5 column 8",
        "Skipped '\\noindent ' at line 6 column 11",
        "Skipped '\\foo{}' at line 8 column 28",
        "Skipped '\\foo' at line 11 column 6",
        "Skipped '\\begin{lamp}[o]' at line 11 column 1",
        "Skipped '\\end{lamp}' at line 12 column 11",
    ];
    assert_eq!(findings("latex", source), expected);
    assert_eq!(warnings("latex", source.as_bytes()), [""; 0]);
}

#[test]
fn ampersands_in_latex_text_are_named_as_often_as_pandoc_reads_them() {
    let source = include_str!("compat/options/unescaped-ampersands.tex");
    let expected = [
        "Parsing unescaped '&' at line 2 column 7",
        "Parsing unescaped '&' at line 2 column 7",
        "Parsing unescaped '&' at line 4 column 22",
        "Parsing unescaped '&' at line 4 column 22",
        "Skipped '\\foo{a & b}' at line 4 column 41",
        "Parsing unescaped '&' at line 6 column 7",
        "Parsing unescaped '&' at line 6 column 7",
        "Skipped '\\shoal ' at line 8 column 8",
        "Skipped '\\shoal ' at line 8 column 8",
        "Parsing unescaped '&' at line 10 column 15",
        "Skipped '\\begin{e}cape & bay { \\end{e}' at line 10 column 10",
    ];
    assert_eq!(findings("latex", source), expected);
    assert_eq!(warnings("latex", source.as_bytes()), [""; 0]);
}

#[test]
fn a_command_before_a_group_without_end_is_no_endless_search() {
    let mut context = context();
    context.request_information();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("latex").unwrap();
    let source = "\\hspace{1cm}{".as_bytes();
    let result = reader.read(source, &FormatOptions::default(), &mut context);
    assert!(result.is_err());
}
