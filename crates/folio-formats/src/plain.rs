//! Plain-text and ANSI terminal writers.
use crate::highlight::{self, TokenKind};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, SyntaxHighlighting, Writer};
use crate::writer::{self, InlineEnd, InlineEvent, InlineStart, OrderedListCounter, WrapWriter};
use folio_core::model::{Block, Document, Inline, QuoteType};
use folio_core::resource::ConversionContext;
use unicode_width::UnicodeWidthStr;

const BOLD: &str = "\x1b[1m\x1b[23m\x1b[39m\x1b[49m\x1b[24m\x1b[29m";
const ITALIC: &str = "\x1b[22m\x1b[3m\x1b[39m\x1b[49m\x1b[24m\x1b[29m";
const UNDERLINE: &str = "\x1b[22m\x1b[23m\x1b[39m\x1b[49m\x1b[4m\x1b[29m";
const STRIKE: &str = "\x1b[22m\x1b[23m\x1b[39m\x1b[49m\x1b[24m\x1b[9m";
const CODE: &str = "\x1b[22m\x1b[23m\x1b[31m\x1b[49m\x1b[24m\x1b[29m";
const RESET: &str = "\x1b[0m";

fn ansi_token_style(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Keyword | TokenKind::ControlFlow | TokenKind::Import => "\x1b[32;1;23;24m",
        TokenKind::BuiltIn | TokenKind::Other => "\x1b[32;22;23;24m",
        TokenKind::Number
        | TokenKind::BaseN
        | TokenKind::Float
        | TokenKind::Character
        | TokenKind::SpecialChar
        | TokenKind::String
        | TokenKind::VerbatimString => "\x1b[36;22;23;24m",
        TokenKind::Operator | TokenKind::SpecialString => "\x1b[90;22;23;24m",
        TokenKind::Comment => "\x1b[90;22;3;24m",
        TokenKind::Function | TokenKind::Variable => "\x1b[34;22;23;24m",
        TokenKind::Attribute | TokenKind::Preprocessor => "\x1b[33;22;23;24m",
        TokenKind::Type => "\x1b[31;22;23;24m",
        TokenKind::Alert | TokenKind::Error => "\x1b[91;1;23;24m",
        _ => "\x1b[0m\x1b[22;23;24m",
    }
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                text.push_str(value)
            }
            Inline::Space | Inline::SoftBreak => text.push(' '),
            Inline::LineBreak => text.push('\n'),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Cite(_, children) => text.push_str(&inline_text(children)),
            Inline::Note(_) | Inline::RawInline(_, _) => {}
        }
    }
    text
}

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
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let numbered;
        let document = if self.ansi && options.number_sections {
            numbered = crate::passes::annotate_section_numbers(document, &[]);
            &numbered
        } else {
            document
        };
        let mut renderer = Renderer::new(
            options.columns,
            options.wrap,
            self.ansi,
            self.ansi && matches!(options.syntax_highlighting, SyntaxHighlighting::Default),
        );
        renderer.number_sections = options.number_sections;
        renderer.notes = writer::collect_notes(document)
            .iter()
            .map(|blocks| blocks.to_vec())
            .collect();
        renderer.blocks(&document.blocks, 0)?;
        let body = renderer.finish();
        let format = if self.ansi { "ansi" } else { "plain" };
        let output = options
            .template
            .render(document, &body, format, options.standalone, str::to_owned)
            .map_err(|error| FormatError::new(format, error.to_string()))?;
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new(
                if self.ansi { "ansi" } else { "plain" },
                format!("failed writing output: {error}"),
            )
        })
    }
}

struct Renderer {
    output: WrapWriter,
    ansi: bool,
    highlight_code: bool,
    styles: Vec<&'static str>,
    notes: Vec<Vec<Block>>,
    note_cursor: usize,
    number_sections: bool,
    note_depth: usize,
    link_targets: Vec<String>,
    quote_types: Vec<QuoteType>,
}
impl Renderer {
    fn new(
        columns: usize,
        wrap: crate::writer::WrapMode,
        ansi: bool,
        highlight_code: bool,
    ) -> Self {
        Self {
            output: WrapWriter::new(columns, wrap),
            ansi,
            highlight_code,
            styles: Vec::new(),
            notes: Vec::new(),
            note_cursor: 0,
            number_sections: false,
            note_depth: 0,
            link_targets: Vec::new(),
            quote_types: Vec::new(),
        }
    }

    fn blocks(&mut self, blocks: &[Block], depth: usize) -> Result<(), FormatError> {
        let mut first = true;
        let target_format = if self.ansi { "ansi" } else { "plain" };
        for block in blocks {
            if matches!(block, Block::RawBlock(format, _) if format != target_format) {
                continue;
            }
            if !first {
                self.paragraph_break();
            }
            first = false;
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => self.inlines(inlines)?,
                Block::Header(level, attr, inlines) => {
                    if self.ansi {
                        let style = if *level <= 2 { BOLD } else { ITALIC };
                        if self.number_sections
                            && let Some(number) = crate::passes::section_number(attr)
                        {
                            self.style_start(style);
                            self.output.text(number);
                            self.style_end(style);
                            self.output.space();
                        }
                        let mut title = inline_text(inlines);
                        if *level <= 1 {
                            title = title.to_uppercase();
                        }
                        self.style_start(style);
                        self.output.text(&title);
                        self.style_end(style);
                    } else {
                        self.inlines(inlines)?;
                    }
                }
                Block::LineBlock(lines) => {
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            self.output.hard_break();
                        }
                        self.inlines(line)?;
                    }
                }
                Block::CodeBlock(attr, code) => {
                    let tokens = if self.highlight_code {
                        attr.classes
                            .first()
                            .map(|language| highlight::tokenize(language, code))
                            .transpose()
                            .map_err(|error| FormatError::new(target_format, error))?
                            .flatten()
                    } else {
                        None
                    };
                    if let Some(tokens) = tokens {
                        self.highlighted_code(&tokens);
                    } else {
                        for (line_index, line) in code.lines().enumerate() {
                            if line_index > 0 {
                                self.output.hard_break();
                            }
                            self.output.raw("    ");
                            self.style_start(CODE);
                            self.output.raw_text(line);
                            self.style_end(CODE);
                        }
                    }
                }
                Block::RawBlock(format, text)
                    if (self.ansi && format == "ansi") || (!self.ansi && format == "plain") =>
                {
                    self.output.text(text)
                }
                Block::RawBlock(_, _) => {}
                Block::BlockQuote(inner) => {
                    if self.ansi {
                        self.output.text("> ");
                    } else {
                        self.output.raw("  ");
                    }
                    self.blocks(inner, depth + 1)?;
                }
                Block::BulletList(items) => {
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            if self.ansi {
                                self.paragraph_break();
                            } else {
                                self.output.hard_break();
                            }
                        }
                        self.output.text(if self.ansi { "• " } else { "- " });
                        self.blocks(item, depth + 1)?;
                    }
                }
                Block::OrderedList(attributes, items) => {
                    let mut counter = OrderedListCounter::new(*attributes);
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            self.output.hard_break();
                        }
                        self.output.text(&format!("{} ", counter.next_marker()));
                        self.blocks(item, depth + 1)?;
                    }
                }
                Block::DefinitionList(items) => {
                    for (index, (term, definitions)) in items.iter().enumerate() {
                        if index > 0 {
                            self.paragraph_break();
                        }
                        self.style_start(BOLD);
                        self.inlines(term)?;
                        self.style_end(BOLD);
                        for definition in definitions {
                            self.output.hard_break();
                            self.output.text("  ");
                            self.blocks(definition, depth + 1)?;
                        }
                    }
                }
                Block::HorizontalRule => self.output.text(
                    "------------------------------------------------------------------------",
                ),
                Block::Table(table) => self.table(table)?,
                Block::Figure(_, caption, content) => {
                    self.blocks(content, depth)?;
                    if !caption.long.is_empty() {
                        self.paragraph_break();
                        self.blocks(&caption.long, depth)?;
                    }
                }
                Block::Div(_, inner) => self.blocks(inner, depth)?,
            }
        }
        let _ = depth;
        Ok(())
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<(), FormatError> {
        let mut visitor = |event: InlineEvent<'_>| {
            if self.note_depth > 0
                && !matches!(
                    event,
                    InlineEvent::Start(InlineStart::Note) | InlineEvent::End(InlineEnd::Note)
                )
            {
                return Ok::<(), std::convert::Infallible>(());
            }
            match event {
                InlineEvent::Text(text) => self.output.text(text),
                InlineEvent::Space => self.output.space(),
                InlineEvent::SoftBreak => self.output.soft_break(),
                InlineEvent::HardBreak => self.output.hard_break(),
                InlineEvent::Code(_, text) => {
                    self.style_start(CODE);
                    self.output.text(text);
                    self.style_end(CODE);
                }
                InlineEvent::Math(kind, text) => {
                    let _ = kind;
                    self.output.text(text);
                }
                InlineEvent::Raw(format, text)
                    if (self.ansi && format == "ansi") || (!self.ansi && format == "plain") =>
                {
                    self.output.text(text)
                }
                InlineEvent::Raw(_, _) => {}
                InlineEvent::Start(start) => match start {
                    InlineStart::Emph => self.style_start(ITALIC),
                    InlineStart::Strong => self.style_start(BOLD),
                    InlineStart::Underline => self.style_start(UNDERLINE),
                    InlineStart::Strikeout => self.style_start(STRIKE),
                    InlineStart::Link(_, target) => {
                        self.styles.push("");
                        self.link_targets.push(target.url.clone());
                    }
                    InlineStart::Image(_, target) => {
                        self.output.text(if self.ansi { "[image: " } else { "[" });
                        self.styles.push("");
                        self.link_targets.push(target.url.clone());
                    }
                    InlineStart::Note => {
                        self.note_cursor += 1;
                        self.output.text(&format!("[{}]", self.note_cursor));
                        self.styles.push("");
                        self.note_depth += 1;
                    }
                    InlineStart::Quoted(kind) => {
                        self.output.text(if kind == QuoteType::SingleQuote {
                            "‘"
                        } else {
                            "“"
                        });
                        self.quote_types.push(kind);
                        self.styles.push("");
                    }
                    InlineStart::Superscript
                    | InlineStart::Subscript
                    | InlineStart::SmallCaps
                    | InlineStart::Span(_)
                    | InlineStart::Cite(_) => self.styles.push(""),
                },
                InlineEvent::End(end) => match end {
                    InlineEnd::Emph => self.style_end(ITALIC),
                    InlineEnd::Strong => self.style_end(BOLD),
                    InlineEnd::Underline => self.style_end(UNDERLINE),
                    InlineEnd::Strikeout => self.style_end(STRIKE),
                    InlineEnd::Link => {
                        if let Some(target) = self.link_targets.pop()
                            && self.ansi
                        {
                            self.output.text(&format!(" <{target}>"));
                        }
                        self.styles.pop();
                    }
                    InlineEnd::Image => {
                        self.link_targets.pop();
                        self.output.text("]");
                        self.styles.pop();
                    }
                    InlineEnd::Quoted => {
                        if let Some(kind) = self.quote_types.pop() {
                            self.output.text(if kind == QuoteType::SingleQuote {
                                "’"
                            } else {
                                "”"
                            });
                        }
                        self.styles.pop();
                    }
                    InlineEnd::Note => {
                        self.note_depth = self.note_depth.saturating_sub(1);
                        self.styles.pop();
                    }
                    InlineEnd::Superscript
                    | InlineEnd::Subscript
                    | InlineEnd::SmallCaps
                    | InlineEnd::Span
                    | InlineEnd::Cite => {
                        self.styles.pop();
                    }
                },
                InlineEvent::CitationStart(_) | InlineEvent::CitationEnd => {}
            }
            Ok::<(), std::convert::Infallible>(())
        };
        writer::walk_inlines(inlines, &mut visitor).expect("infallible inline rendering");
        Ok(())
    }

    fn style_start(&mut self, style: &'static str) {
        if self.ansi {
            self.output.control(style);
        }
        self.styles.push(style);
    }
    fn style_end(&mut self, style: &'static str) {
        if self.styles.pop().is_some() && self.ansi {
            self.output.control(RESET);
            for active in self.styles.iter().copied().filter(|s| !s.is_empty()) {
                self.output.control(active);
            }
        }
        let _ = style;
    }
    fn highlighted_code(&mut self, tokens: &[crate::highlight::Token]) {
        self.output.raw("    ");
        self.output.control("\x1b[0m\x1b[0m\x1b[22;23;24m");
        let mut at_line_start = false;
        let trailing_newline = tokens
            .last()
            .is_some_and(|token| token.text.ends_with('\n'));
        for (token_index, token) in tokens.iter().enumerate() {
            let mut parts = token.text.split_inclusive('\n').peekable();
            while let Some(part) = parts.next() {
                let (text, newline) = part
                    .strip_suffix('\n')
                    .map_or((part, false), |text| (text, true));
                if !text.is_empty() {
                    if at_line_start {
                        self.output.raw("    ");
                        at_line_start = false;
                    }
                    self.output.control(ansi_token_style(token.kind));
                    self.output.raw_text(text);
                    self.output.control("\x1b[0m\x1b[22;23;24m");
                }
                if newline {
                    let final_source_newline = trailing_newline
                        && token_index + 1 == tokens.len()
                        && parts.peek().is_none();
                    if !final_source_newline {
                        self.output.hard_break();
                        at_line_start = true;
                    }
                }
            }
        }
        self.output.control(RESET);
        self.output.control(RESET);
    }

    fn paragraph_break(&mut self) {
        self.output.hard_break();
        self.output.hard_break();
    }
    fn finish(mut self) -> String {
        for (index, blocks) in self.notes.clone().into_iter().enumerate() {
            self.paragraph_break();
            self.output.text(&format!("[{}] ", index + 1));
            let mut nested = Renderer::new(
                usize::MAX,
                crate::writer::WrapMode::None,
                self.ansi,
                self.highlight_code,
            );
            nested.note_cursor = index + 1;
            let _ = nested.blocks(&blocks, 0);
            self.output.text(&nested.output.finish());
        }
        let mut output = self.output.finish();
        if self.ansi {
            let has_newline = output.ends_with('\n');
            if has_newline {
                output.pop();
            }
            if !output.ends_with(RESET) {
                output.push_str(RESET);
            }
            output.push_str("\x1b]8;;\x1b\\");
            output.push('\n');
        } else if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output
    }
    fn table(&mut self, table: &folio_core::model::Table) -> Result<(), FormatError> {
        let mut rows = Vec::<Vec<String>>::new();
        for row in table
            .head
            .rows
            .iter()
            .chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|b| b.intermediate_head.iter().chain(b.body_rows.iter())),
            )
            .chain(table.foot.rows.iter())
        {
            let mut cells = Vec::new();
            for cell in &row.cells {
                let mut nested =
                    Renderer::new(usize::MAX, crate::writer::WrapMode::None, false, false);
                nested.blocks(&cell.blocks, 0)?;
                cells.push(nested.output.finish().replace('\n', " "));
            }
            rows.push(cells);
        }
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0; count];
        for row in &rows {
            for (i, cell) in row.iter().enumerate() {
                widths[i] = widths[i].max(UnicodeWidthStr::width(cell.as_str()));
            }
        }
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                self.output.hard_break();
            }
            for (col, width) in widths.iter().enumerate() {
                if col > 0 {
                    self.output.text(" | ");
                }
                let cell = row.get(col).map(String::as_str).unwrap_or("");
                self.output.text(cell);
                self.output
                    .text(&" ".repeat(width.saturating_sub(UnicodeWidthStr::width(cell))));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            ""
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
            "hello\n\nfallback\n"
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
        assert!(convert("ansi", &document, FormatOptions::default()).starts_with("> Quoted text."));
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
