use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, Target,
};
use folio_formats::writer::{
    EscapeContext, Indentation, InlineEvent, OrderedListCounter, WrapMode, WrapWriter,
    collect_notes, escape_into, walk_document_inlines,
};

#[test]
fn escaping_is_context_aware_and_raw_spans_stay_raw() {
    let mut output = String::new();
    let policy = |context, ch, out: &mut String| {
        let escaped = match (context, ch) {
            (EscapeContext::Text, '*') => Some("\\*"),
            (EscapeContext::Title, '"') => Some("&quot;"),
            (EscapeContext::LinkTarget, ')') => Some("%29"),
            (EscapeContext::Code, '`') => Some("&#96;"),
            _ => None,
        };
        if let Some(replacement) = escaped {
            out.push_str(replacement);
            true
        } else {
            false
        }
    };
    escape_into(&mut output, "*bold*", EscapeContext::Text, policy);
    output.push('|');
    escape_into(&mut output, "a\"b", EscapeContext::Title, policy);
    output.push('|');
    escape_into(&mut output, "a)b", EscapeContext::LinkTarget, policy);
    output.push('|');
    escape_into(&mut output, "`x`", EscapeContext::Code, policy);
    output.push('|');
    escape_into(&mut output, "<b>raw</b>", EscapeContext::Raw, policy);
    assert_eq!(output, "\\*bold\\*|a&quot;b|a%29b|&#96;x&#96;|<b>raw</b>");
}

#[test]
fn walker_preserves_nesting_breaks_code_links_raw_and_notes() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Strong(vec![
            Inline::Str("bold".into()),
            Inline::SoftBreak,
            Inline::Str("next".into()),
        ]),
        Inline::Code(Attr::empty(), "`code`".into()),
        Inline::Link(
            Attr::empty(),
            vec![Inline::Str("link".into())],
            Target {
                url: "https://example.test/a)b".into(),
                title: "a title".into(),
            },
        ),
        Inline::RawInline("html".into(), "<em>raw</em>".into()),
        Inline::Note(vec![Block::Para(vec![Inline::Str("note".into())])]),
    ]));
    let mut saw_start = false;
    let mut saw_soft_break = false;
    let mut saw_code = false;
    let mut saw_link = false;
    let mut saw_raw = false;
    walk_document_inlines(&document, &mut |event| {
        match event {
            InlineEvent::Start(start) => {
                saw_start = true;
                if let folio_formats::writer::InlineStart::Link(_, target) = start {
                    saw_link = target.url == "https://example.test/a)b";
                }
            }
            InlineEvent::SoftBreak => saw_soft_break = true,
            InlineEvent::Code(_, "`code`") => saw_code = true,
            InlineEvent::Raw("html", "<em>raw</em>") => saw_raw = true,
            _ => {}
        }
        Ok::<_, ()>(())
    })
    .unwrap();
    assert!(saw_start && saw_soft_break && saw_code && saw_link && saw_raw);
    assert_eq!(collect_notes(&document).len(), 1);
}

#[test]
fn unicode_cell_width_drives_auto_wrapping() {
    let mut writer = WrapWriter::new(5, WrapMode::Auto);
    writer.text("é e\u{301} 界");
    assert_eq!(writer.finish(), "é e\u{301}\n界");
}

#[test]
fn wrap_modes_distinguish_disabled_preserved_and_automatic_breaks() {
    let mut auto = WrapWriter::new(7, WrapMode::Auto);
    auto.text("one two");
    auto.soft_break();
    auto.text("three");
    assert_eq!(auto.finish(), "one two\nthree");

    let mut none = WrapWriter::new(5, WrapMode::None);
    none.text("one two");
    none.soft_break();
    none.text("three");
    assert_eq!(none.finish(), "one two three");

    let mut preserve = WrapWriter::new(80, WrapMode::Preserve);
    preserve.text("one two");
    preserve.soft_break();
    preserve.text("three");
    assert_eq!(preserve.finish(), "one two\nthree");
}

#[test]
fn nested_indentation_and_ordered_counters_are_independent() {
    let mut writer = WrapWriter::new(80, WrapMode::Auto);
    *writer.indentation() = Indentation::with_step(4);
    writer.text("outer");
    writer.hard_break();
    writer.indentation().push();
    writer.text("nested item");
    writer.hard_break();
    writer.indentation().push();
    writer.text("deeper item");
    assert_eq!(
        writer.finish(),
        "outer\n    nested item\n        deeper item"
    );

    let attributes = ListAttributes {
        start: 26,
        style: ListNumberStyle::UpperAlpha,
        delimiter: ListNumberDelimiter::TwoParens,
    };
    let mut counter = OrderedListCounter::new(attributes);
    assert_eq!(counter.next_marker(), "(Z)");
    assert_eq!(counter.next_marker(), "(A)");

    let mut roman = OrderedListCounter::new(ListAttributes {
        start: 4,
        style: ListNumberStyle::LowerRoman,
        delimiter: ListNumberDelimiter::OneParen,
    });
    assert_eq!(roman.next_marker(), "iv)");

    for (start, style, expected) in [
        (-1, ListNumberStyle::UpperAlpha, ["A.", "B."]),
        (0, ListNumberStyle::LowerRoman, [".", "i."]),
        (-1, ListNumberStyle::UpperRoman, ["?.", "."]),
        (3999, ListNumberStyle::UpperRoman, ["MMMCMXCIX.", "?."]),
    ] {
        let mut counter = OrderedListCounter::new(ListAttributes {
            start,
            style,
            delimiter: ListNumberDelimiter::Period,
        });
        assert_eq!([counter.next_marker(), counter.next_marker()], expected);
    }
}

#[test]
fn large_paragraph_processing_is_linear_and_does_not_split_a_word() {
    let source = "x".repeat(1024 * 1024);
    let mut writer = WrapWriter::new(72, WrapMode::Auto);
    writer.text(&source);
    let result = writer.finish();
    assert_eq!(result.len(), source.len());
    assert_eq!(result, source);
}

#[test]
fn text_content_cannot_inject_terminal_control_sequences() {
    let mut writer = WrapWriter::new(80, WrapMode::None);
    writer.text("safe\u{001b}[31mred\u{007f}");
    assert_eq!(writer.finish(), "safe␛[31mred␡");

    let mut writer = WrapWriter::new(80, WrapMode::None);
    writer.raw_text("code\u{001b}[0m");
    assert_eq!(writer.finish(), "code␛[0m");
}

#[test]
fn indentation_cannot_underflow() {
    let mut indentation = Indentation::with_step(2);
    indentation.pop();
    assert_eq!(indentation.width(), 0);
    indentation.push();
    assert_eq!(indentation.width(), 2);
}
