//! Plain text and ANSI terminal output.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Document, Inline, QuoteType};
use folio_core::resource::ConversionContext;

pub struct PlainWriter {
    ansi: bool,
}
impl PlainWriter {
    pub fn new(ansi: bool) -> Self {
        Self { ansi }
    }
}

impl Writer for PlainWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if self.ansi {
            crate::highlight::validate_style(&options.syntax_highlighting, "ansi")?;
        }
        let format = if self.ansi { "ansi" } else { "plain" };
        let output = if self.ansi {
            crate::ansi::render(document, options, context)?
        } else {
            crate::md::writer::plain::render(document, options, context)?
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new(format, format!("failed writing output: {error}")))
    }
}

pub(crate) fn quotation_marks(kind: QuoteType) -> (&'static str, &'static str) {
    match kind {
        QuoteType::SingleQuote => ("\u{2018}", "\u{2019}"),
        QuoteType::DoubleQuote => ("\u{201c}", "\u{201d}"),
    }
}

/// Script contents with every character raised or lowered, if they are only
/// text and spaces that all have such a form.
pub(crate) fn shifted(inlines: &[Inline], shift: fn(char) -> Option<char>) -> Option<Vec<Inline>> {
    inlines
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => text
                .chars()
                .map(shift)
                .collect::<Option<_>>()
                .map(Inline::Str),
            Inline::Span(attr, children) => {
                shifted(children, shift).map(|children| Inline::Span(attr.clone(), children))
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => Some(inline.clone()),
            _ => None,
        })
        .collect()
}

pub(crate) fn superscript(ch: char) -> Option<char> {
    Some(match ch {
        '1' => '\u{b9}',
        '2' => '\u{b2}',
        '3' => '\u{b3}',
        '0' | '4'..='9' => char::from_u32(0x2070 + ch.to_digit(10)?)?,
        '+' => '\u{207a}',
        '-' | '\u{2212}' => '\u{207b}',
        '=' => '\u{207c}',
        '(' => '\u{207d}',
        ')' => '\u{207e}',
        _ if ch.is_whitespace() => ch,
        _ => return None,
    })
}

pub(crate) fn subscript(ch: char) -> Option<char> {
    Some(match ch {
        '0'..='9' => char::from_u32(0x2080 + ch.to_digit(10)?)?,
        '+' => '\u{208a}',
        '-' | '\u{2212}' => '\u{208b}',
        '=' => '\u{208c}',
        '(' => '\u{208d}',
        ')' => '\u{208e}',
        _ if ch.is_whitespace() => ch,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::SyntaxHighlighting;
    use folio_core::model::{Block, MathType, MetaValue};

    const CODE: &str = "\x1b[22m\x1b[23m\x1b[31m\x1b[49m\x1b[24m\x1b[29m";
    use crate::registry::BufferedOutput;
    use folio_core::model::{
        Alignment, Attr, Caption, Cell, ColumnSpec, Document, Row, Table, TableBody, TableFoot,
        TableHead, Target,
    };
    use folio_core::resource::ResourceOptions;

    fn convert(name: &str, document: &Document, options: FormatOptions) -> String {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut sink = BufferedOutput::default();
        PlainWriter::new(name == "ansi")
            .write(document, &options, &mut context, &mut sink)
            .unwrap();
        String::from_utf8(sink.main).unwrap()
    }
    #[test]
    fn empty_and_minimal_documents_have_stable_output() {
        assert_eq!(
            convert("plain", &Document::empty(), FormatOptions::default()),
            "\n"
        );
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Plain(vec![Inline::Str("hello".into())]));
        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "hello\n"
        );
        document
            .blocks
            .push(Block::RawBlock("plain".into(), "fallback".into()));
        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "hello\nfallback\n"
        );
    }

    #[test]
    fn plain_strips_style_and_keeps_unicode_width_for_layout() {
        let mut doc = Document::empty();
        doc.blocks.push(Block::Para(vec![
            Inline::Strong(vec![Inline::Str("bold".into())]),
            Inline::Space,
            Inline::Emph(vec![Inline::Str("東京".into())]),
        ]));
        assert_eq!(
            convert(
                "plain",
                &doc,
                FormatOptions {
                    columns: 12,
                    ..Default::default()
                }
            ),
            "bold 東京\n"
        );
    }
    #[test]
    fn links_notes_and_cjk_tables_render_under_each_wrap_mode() {
        let cell = |text: &str| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![Block::Plain(vec![Inline::Str(text.into())])],
        };
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: vec![],
            },
            columns: vec![
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: None
                };
                2
            ],
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![cell("City"), cell("東京")],
                }],
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![],
                body_rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![cell("Osaka"), cell("京都")],
                }],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
        };
        let mut document = Document::empty();
        document.blocks.extend([
            Block::Para(vec![
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("Read the report".into())],
                    Target {
                        url: "https://example.org/a/very/long/report".into(),
                        title: String::new(),
                    },
                ),
                Inline::Space,
                Inline::Note(vec![Block::Para(vec![Inline::Str("Details".into())])]),
            ]),
            Block::Table(Box::new(table)),
        ]);
        for mode in [
            crate::writer::WrapMode::Auto,
            crate::writer::WrapMode::None,
            crate::writer::WrapMode::Preserve,
        ] {
            let output = convert(
                "plain",
                &document,
                FormatOptions {
                    wrap: mode,
                    columns: 14,
                    ..Default::default()
                },
            );
            assert!(output.contains("[1]"));
            assert!(output.contains("[1] Details"));
            assert!(!output.contains("https://example.org/a/very/long/report"));
            assert!(output.contains("東京"));
            assert!(output.contains("京都"));
        }
    }

    #[test]
    fn ansi_first_visible_wide_paragraph_keeps_leading_blank_line() {
        let mut document = Document::empty();
        document.blocks.extend([
            Block::Para(vec![]),
            Block::Para(vec![Inline::Space, Inline::Str("w".repeat(72))]),
        ]);
        assert!(convert("ansi", &document, FormatOptions::default()).starts_with('\n'));

        let mut space_only_paragraph = Document::empty();
        space_only_paragraph.blocks.extend([
            Block::Para(vec![Inline::Space]),
            Block::Para(vec![Inline::Space, Inline::Str("w".repeat(72))]),
        ]);
        assert!(
            !convert("ansi", &space_only_paragraph, FormatOptions::default()).starts_with('\n')
        );

        let mut later_paragraph = Document::empty();
        later_paragraph.blocks.extend([
            Block::Para(vec![Inline::Str("x".into())]),
            Block::Para(vec![Inline::Space, Inline::Str("w".repeat(72))]),
        ]);
        assert!(convert("ansi", &later_paragraph, FormatOptions::default()).starts_with("x\n\n"));
    }

    #[test]
    fn ansi_definition_list_terms_keep_leading_spaces_and_wrap_wide_words() {
        let mut document = Document::empty();
        document.blocks.push(Block::DefinitionList(vec![(
            vec![Inline::SoftBreak, Inline::Space, Inline::Str("t".into())],
            vec![],
        )]));
        let output = convert("ansi", &document, FormatOptions::default());
        assert!(output.starts_with("  \x1b[1m"), "{output:?}");

        let mut wide_term = Document::empty();
        wide_term.blocks.push(Block::DefinitionList(vec![(
            vec![
                Inline::SoftBreak,
                Inline::Space,
                Inline::Str("w".repeat(72)),
            ],
            vec![],
        )]));
        let output = convert("ansi", &wide_term, FormatOptions::default());
        assert!(output.starts_with("\n\x1b[1m"), "{output:?}");

        let mut whitespace_term = Document::empty();
        whitespace_term.blocks.push(Block::DefinitionList(vec![(
            vec![Inline::Space],
            vec![vec![Block::Para(vec![
                Inline::Space,
                Inline::Str("a".into()),
            ])]],
        )]));
        let output = convert("ansi", &whitespace_term, FormatOptions::default());
        assert!(output.starts_with("  a"), "{output:?}");
    }

    #[test]
    fn plain_and_ansi_blockquotes_use_target_prefixes() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::BlockQuote(vec![Block::Para(vec![
                Inline::Str("Quoted".into()),
                Inline::Space,
                Inline::Str("text.".into()),
            ])]));

        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "  Quoted text.\n"
        );
        assert!(convert("ansi", &document, FormatOptions::default()).starts_with("│ Quoted text."));
    }

    #[test]
    fn plain_blockquote_preserves_quote_indent_before_leading_code_blank() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::BlockQuote(vec![Block::CodeBlock(
                Attr::empty(),
                "\nc".into(),
            )]));

        assert_eq!(
            convert("plain", &document, FormatOptions::default()),
            "  \n      c\n"
        );
    }

    #[test]
    fn plain_leading_space_before_wide_word_keeps_blank_line() {
        let mut document = Document::empty();
        document.blocks.push(Block::Para(vec![
            Inline::Space,
            Inline::Str("w".repeat(80)),
        ]));

        let output = convert("plain", &document, FormatOptions::default());
        let word = "w".repeat(80);
        assert!(output.starts_with('\n'));
        assert_eq!(output.lines().nth(1), Some(word.as_str()));
    }

    #[test]
    fn plain_dashed_table_preserves_trailing_space_in_cell() {
        let cell = |inlines| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![Block::Plain(inlines)],
        };
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: vec![],
            },
            columns: vec![
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: Some(0.08536585365853659),
                },
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: Some(0.5121951219512195),
                },
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: Some(0.3902439024390244),
                },
            ],
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![],
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![],
                body_rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![
                        cell(vec![Inline::Str("o".into())]),
                        cell(vec![Inline::Str("A".into())]),
                        cell(vec![Inline::Str(" ".into()), Inline::Space]),
                    ],
                }],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
        };
        let mut document = Document::empty();
        document.blocks.push(Block::Table(Box::new(table)));
        let output = convert("plain", &document, FormatOptions::default());
        let row = output.lines().nth(1).unwrap();

        assert_eq!(row.strip_prefix("  o      A").unwrap().len(), 37);
    }

    #[test]
    fn ansi_highlights_supported_code_blocks_and_respects_disabled_mode() {
        let mut document = Document::empty();
        document.blocks.push(Block::CodeBlock(
            Attr {
                classes: vec!["rust".into()],
                ..Attr::empty()
            },
            "// note\nfn answer() { 42 }".into(),
        ));

        let default_output = convert("ansi", &document, FormatOptions::default());
        assert!(default_output.contains("\x1b[90;22;3;24m// note"));
        assert!(default_output.contains("\x1b[32;1;23;24mfn"));
        assert!(default_output.contains("\x1b[36;22;23;24m42"));

        let disabled_output = convert(
            "ansi",
            &document,
            FormatOptions {
                syntax_highlighting: SyntaxHighlighting::None,
                ..Default::default()
            },
        );
        assert!(disabled_output.contains(&format!("{CODE}fn answer() {{ 42 }}")));
        assert!(!disabled_output.contains("\x1b[32;1;23;24m"));
        assert!(!disabled_output.contains("\x1b[36;22;23;24m"));

        let plain_output = convert("plain", &document, FormatOptions::default());
        assert!(!plain_output.contains('\u{001b}'));
        assert!(plain_output.contains("fn answer() { 42 }"));
    }

    #[test]
    fn plain_writer_renders_tex_spacing_math_as_unicode() {
        let mut document = Document::empty();
        document.blocks.push(Block::Para(vec![Inline::Math(
            MathType::InlineMath,
            "\\quad".into(),
        )]));
        assert_eq!(
            convert("plain", &document, Default::default()),
            "\u{200a}\u{2001}\n"
        );
    }

    #[test]
    fn standalone_plain_writer_preserves_an_empty_paragraph_line_end() {
        let mut document = Document::empty();
        document.metadata.insert(
            "identifier".into(),
            MetaValue::Inlines(vec![Inline::Str("urn:test:percent".into())]),
        );
        document
            .blocks
            .push(Block::Para(vec![Inline::Span(Attr::empty(), Vec::new())]));
        let options = FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        };
        assert_eq!(convert("plain", &document, options), "\n");
    }

    #[test]
    fn ansi_resets_style_and_keeps_content_controls_inert() {
        let mut doc = Document::empty();
        doc.blocks.extend([
            Block::Para(vec![
                Inline::Strong(vec![Inline::Str("bold".into())]),
                Inline::Space,
                Inline::Str("plain".into()),
            ]),
            Block::Para(vec![
                Inline::Quoted(QuoteType::DoubleQuote, vec![Inline::Str("quoted".into())]),
                Inline::Space,
                Inline::Str("\u{001b}[31mred".into()),
            ]),
            Block::CodeBlock(Attr::empty(), "line\u{001b}[0m".into()),
        ]);
        let output = convert("ansi", &doc, Default::default());
        assert!(
            output.contains("\x1b[1m\x1b[23m\x1b[39m\x1b[49m\x1b[24m\x1b[29mbold\x1b[0m plain")
        );
        assert!(output.contains("\x1b[22m\x1b[23m\x1b[31m\x1b[49m\x1b[24m\x1b[29mline␛[0m\x1b[0m"));
        assert!(output.contains("\x1b[0m plain"));
        assert!(output.contains("“quoted” ␛[31mred"));
        assert!(output.contains("line␛[0m\x1b[0m"));
    }
}
