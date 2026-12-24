use super::{CopyBudget, FormatOptions, QuotaReader, Reader};
use crate::repetition::weigh_text;
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use std::path::Path;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/compat/robustness/reader"
);
const GENERIC_LIMIT: &str =
    "definitions that are used many times take more memory than the limit allows";

fn read(
    name: &'static str,
    reader: impl Reader + 'static,
    source: &str,
    allowance: usize,
) -> Result<folio_core::model::Document, String> {
    let base = Path::new(FIXTURES);
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: base.to_owned(),
        allowed_roots: vec![base.to_owned()],
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    QuotaReader {
        name,
        inner: Box::new(reader),
    }
    .read_with_budget(
        source.as_bytes(),
        &FormatOptions::default(),
        &mut context,
        CopyBudget::new(allowance),
    )
    .map_err(|error| error.message)
}

#[test]
fn djot_charges_a_note_with_only_a_fenced_block() {
    let source = "A pier[^a].\n\n[^a]:\n  ```text\n  Oak.\n  ```\n";
    let read = |source: &str, allowance| read("djot", crate::djot::DjotReader, source, allowance);
    assert_eq!(read(source, 0), Err(GENERIC_LIMIT.into()));
    let document = read(source, 4096).unwrap();
    use folio_core::model::{Block, Inline};
    let [Block::Para(inlines)] = document.blocks.as_slice() else {
        panic!("expected a paragraph, got {:?}", document.blocks);
    };
    assert!(inlines.iter().any(|inline| matches!(inline,
        Inline::Note(blocks) if matches!(blocks.as_slice(), [Block::CodeBlock(_, code)] if code.contains("Oak."))
    )));
    assert!(read("A plain paragraph.", 0).is_ok());
}

#[test]
fn rst_charges_the_selected_excerpt_and_reports_which_file_repeated() {
    let allowance = weigh_text("West quay.\n");
    let include = ".. include:: include-excerpt.txt";
    let excerpt = format!("{include}\n   :end-line: 1\n\n");
    let read = |source: &str, allowance| read("rst", crate::rst::RstReader, source, allowance);
    assert_eq!(read(&excerpt.repeat(2), allowance).unwrap().blocks.len(), 2);
    let error = read(&excerpt.repeat(3), allowance).unwrap_err();
    assert!(
        error.contains("include-excerpt.txt is included too many times"),
        "{error}"
    );
    let full = format!("{include}\n\n");
    assert!(read(&full, 0).is_ok(), "the first full inclusion is free");
    assert!(read(&full.repeat(2), allowance).is_err());
}

#[test]
fn roff_charges_control_arguments_and_keeps_the_invocation_location() {
    let source = ".TH PORT 1\n.de GATE\n.B West quay\n..\n.GATE\n";
    let read = |source: &str, allowance| read("man", crate::roff::ManReader, source, allowance);
    assert_eq!(
        read(source, 0),
        Err("line 5, column 1: macro expansion limit exceeded".into())
    );
    assert!(read(source, 4096).is_ok());
    let source = ".TH PORT 1\n.ds gate West quay\n\\*[gate]\n";
    assert_eq!(
        read(source, 0),
        Err("line 3, column 2: string expansion limit exceeded".into())
    );
    assert!(read(source, 4096).is_ok());
}

#[test]
fn asciidoc_charges_named_notes() {
    let source = "The quayfootnote:location[West of the lock.] and the gatefootnote:location[].\n";
    let read = |source: &str, allowance| {
        read(
            "asciidoc",
            crate::asciidoc::AsciiDocReader,
            source,
            allowance,
        )
    };
    assert_eq!(
        read(source, 0),
        Err("footnotes expand to too much text".into())
    );
    assert!(read(source, 4096).is_ok());
}
