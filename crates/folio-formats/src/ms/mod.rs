//! A native, partial writer for the groff ms macro package.
//!
//! It emits fragment requests directly from the typed document tree. Pandoc is
//! used only by the conformance tests; no roff or PDF program is invoked here.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Block, Document, Inline, ListNumberDelimiter, ListNumberStyle, MathType, MetaValue,
    QuoteType, Table,
};
use folio_core::resource::ConversionContext;

pub struct MsWriter;

impl Writer for MsWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut state = State {
            output: String::new(),
            notes: Vec::new(),
            number_sections: options.number_sections,
            pdf_links: options.pdf_engine.is_some(),
            heading_number: 0,
            has_paragraph: false,
            paragraph_prefaced: false,
        };
        if options.standalone {
            state.write_title(document);
        }
        state.write_blocks(&document.blocks);
        state.flush_notes();
        while state.output.ends_with("\n\n") {
            state.output.pop();
        }
        if !state.output.ends_with('\n') {
            state.output.push('\n');
        }
        sink.write_main(state.output.as_bytes())
            .map_err(|error| FormatError::new("ms", format!("failed writing output: {error}")))
    }
}

struct State {
    output: String,
    notes: Vec<Vec<Block>>,
    pdf_links: bool,
    number_sections: bool,
    heading_number: usize,
    has_paragraph: bool,
    paragraph_prefaced: bool,
}

impl State {
    fn write_title(&mut self, document: &Document) {
        self.output.push_str(".EQ\ndelim @@\n.EN\n");
        let title = metadata_inlines(document, "title");
        if !title.is_empty() {
            self.output.push_str(".TL\n");
            self.write_inlines(&title);
            self.output.push('\n');
        }
        for author in metadata_author_values(document) {
            self.output.push_str(".AU\n");
            self.write_inlines(&author);
            self.output.push('\n');
        }
        let date = metadata_inlines(document, "date");
        if !date.is_empty() {
            self.output.push_str(".sp 0.5\n.ft R\n");
            self.write_inlines(&date);
            self.output.push('\n');
        }
        self.output.push_str(".1C\n");
    }

    fn write_blocks(&mut self, blocks: &[Block]) {
        for block in blocks {
            self.write_block(block);
            self.flush_notes();
        }
    }

    fn write_block(&mut self, block: &Block) {
        match block {
            Block::Plain(inlines) => {
                self.write_inlines(inlines);
                self.output.push('\n');
            }
            Block::Para(inlines) => {
                if !self.paragraph_prefaced {
                    self.output
                        .push_str(if self.has_paragraph { ".PP\n" } else { ".LP\n" });
                }
                self.paragraph_prefaced = false;
                if let [Inline::Math(MathType::DisplayMath, text)] = inlines.as_slice() {
                    self.output.push_str(".EQ\n");
                    self.output.push_str(&eqn_text(text));
                    self.output.push_str("\n.EN\n");
                } else {
                    self.write_inlines(inlines);
                    self.output.push('\n');
                }
                self.has_paragraph = true;
            }
            Block::Header(level, attr, inlines) => {
                let unnumbered = attr.classes.iter().any(|class| class == "unnumbered");
                let request = if self.number_sections && !unnumbered {
                    ".NH"
                } else {
                    ".SH"
                };
                self.output
                    .push_str(&format!("{request} {}\n", level.max(&1)));
                self.write_inlines(inlines);
                self.output.push('\n');
                if self.pdf_links {
                    self.heading_number += 1;
                    let label = inline_text(inlines);
                    self.output.push_str(&format!(
                        ".pdfhref O {} \"{}\"\n",
                        self.heading_number,
                        roff_arg(&label)
                    ));
                    if !attr.identifier.is_empty() {
                        self.output
                            .push_str(&format!(".pdfhref M \"{}\"\n", roff_arg(&attr.identifier)));
                    }
                }
                self.has_paragraph = false;
                self.paragraph_prefaced = false;
            }
            Block::CodeBlock(_, text) => {
                self.output.push_str(".IP\n.nf\n\\f[C]\n");
                for line in text.split('\n') {
                    self.output.push_str(&roff_text(line, true));
                    self.output.push('\n');
                }
                self.output.push_str("\\f[]\n.fi\n");
                self.has_paragraph = true;
            }
            Block::RawBlock(format, text) => {
                if format.eq_ignore_ascii_case("ms") || format.eq_ignore_ascii_case("roff") {
                    self.output.push_str(text);
                    if !text.ends_with('\n') {
                        self.output.push('\n');
                    }
                }
            }
            Block::BlockQuote(children) => {
                self.output.push_str(".RS 3\n");
                self.write_blocks(children);
                self.output.push_str(".RE\n");
                self.has_paragraph = true;
            }
            Block::Div(_, children) => self.write_blocks(children),
            Block::BulletList(items) => {
                for item in items {
                    self.output.push_str(".IP \\(bu 3\n");
                    self.write_list_item(item);
                }
                self.has_paragraph = true;
            }
            Block::OrderedList(attrs, items) => {
                for (index, item) in items.iter().enumerate() {
                    let marker = list_marker(attrs, index);
                    self.output.push_str(&format!(".IP \"{marker}\" 4\n"));
                    self.write_list_item(item);
                }
                self.has_paragraph = true;
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    self.output.push_str(".TP\n");
                    self.write_inlines(term);
                    self.output.push('\n');
                    for definition in definitions {
                        self.write_list_item(definition);
                    }
                }
                self.has_paragraph = true;
            }
            Block::LineBlock(lines) => {
                self.output.push_str(".DS L\n");
                for line in lines {
                    self.write_inlines(line);
                    self.output.push_str("\\\\\n");
                }
                self.output.push_str(".DE\n");
                self.has_paragraph = true;
            }
            Block::HorizontalRule => {
                self.output.push_str(".LP\n\\l'20'\n");
                self.has_paragraph = true;
            }
            Block::Table(table) => {
                self.write_table(table);
                self.has_paragraph = false;
                self.paragraph_prefaced = true;
            }
            Block::Figure(_, caption, children) => {
                self.write_blocks(children);
                if !caption.long.is_empty() {
                    self.output.push_str(".LP\n");
                    self.write_blocks(&caption.long);
                }
                self.has_paragraph = true;
            }
        }
    }

    fn write_list_item(&mut self, blocks: &[Block]) {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    self.write_inlines(inlines);
                    self.output.push('\n');
                    self.flush_notes();
                }
                Block::BulletList(_) | Block::OrderedList(_, _) => {
                    self.output.push_str(".RS 3\n");
                    self.write_block(block);
                    self.output.push_str(".RE\n");
                }
                _ => self.write_block(block),
            }
        }
    }

    fn write_table(&mut self, table: &Table) {
        self.output.push_str(".PP\n");
        let mut caption_written = false;
        if let Some(short) = &table.caption.short {
            self.write_inlines(short);
            caption_written = !short.is_empty();
        } else {
            for block in &table.caption.long {
                if let Block::Plain(inlines) | Block::Para(inlines) = block {
                    if caption_written {
                        self.output.push(' ');
                    }
                    self.write_inlines(inlines);
                    caption_written |= !inlines.is_empty();
                }
            }
        }
        if caption_written {
            self.output.push('\n');
        }
        self.output.push_str(".na\n.TS\ndelim(@@) tab(\t);\n");
        let alignments = table
            .columns
            .iter()
            .map(|column| match column.alignment {
                Alignment::Left => "l",
                Alignment::Right => "r",
                Alignment::Center | Alignment::Default => "c",
            })
            .collect::<Vec<_>>()
            .join(" ");
        if alignments.is_empty() {
            self.output.push_str("l.\n");
        } else {
            self.output.push_str(&format!("{alignments}.\n"));
        }
        let header_rows = table.head.rows.iter().collect::<Vec<_>>();
        let body_rows = table
            .bodies
            .iter()
            .flat_map(|body| body.intermediate_head.iter().chain(body.body_rows.iter()))
            .collect::<Vec<_>>();
        let foot_rows = table.foot.rows.iter().collect::<Vec<_>>();
        self.write_table_rows(&header_rows);
        if !header_rows.is_empty() && !body_rows.is_empty() {
            self.output.push_str("_\n");
        }
        self.write_table_rows(&body_rows);
        if !body_rows.is_empty() && !foot_rows.is_empty() {
            self.output.push_str("_\n");
        }
        self.write_table_rows(&foot_rows);
        self.output.push_str(".TE\n.ad\n.LP\n");
    }

    fn write_table_rows(&mut self, rows: &[&folio_core::model::Row]) {
        for row in rows {
            for (index, cell) in row.cells.iter().enumerate() {
                if index > 0 {
                    self.output.push('\t');
                }
                self.output.push_str("T{\n");
                for block in &cell.blocks {
                    match block {
                        Block::Plain(inlines) | Block::Para(inlines) => {
                            self.write_inlines(inlines);
                            self.output.push('\n');
                        }
                        _ => self.write_block(block),
                    }
                }
                self.output.push_str("T}");
            }
            self.output.push('\n');
        }
    }

    fn write_inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Str(text) => {
                    let line_start = self.output.is_empty() || self.output.ends_with('\n');
                    self.output.push_str(&roff_text(text, line_start));
                }
                Inline::Space | Inline::SoftBreak => self.output.push(' '),
                Inline::LineBreak => self.output.push_str("\\\\\n"),
                Inline::Emph(children) | Inline::Underline(children) => {
                    self.styled(children, "\\f[I]")
                }
                Inline::Strong(children) | Inline::SmallCaps(children) => {
                    self.styled(children, "\\f[B]")
                }
                Inline::Strikeout(children) => self.write_inlines(children),
                Inline::Superscript(children) => {
                    self.output.push_str("\\*{");
                    self.write_inlines(children);
                    self.output.push_str("\\*}");
                }
                Inline::Subscript(children) => {
                    self.output.push_str("\\*<");
                    self.write_inlines(children);
                    self.output.push_str("\\*>");
                }
                Inline::Quoted(kind, children) => {
                    self.output.push(if *kind == QuoteType::SingleQuote {
                        '\''
                    } else {
                        '"'
                    });
                    self.write_inlines(children);
                    self.output.push(if *kind == QuoteType::SingleQuote {
                        '\''
                    } else {
                        '"'
                    });
                }
                Inline::Cite(_, children) | Inline::Span(_, children) => {
                    self.write_inlines(children)
                }
                Inline::Code(_, text) => {
                    self.output.push_str("\\f[C]");
                    let line_start = self.output.is_empty() || self.output.ends_with('\n');
                    self.output.push_str(&roff_text(text, line_start));
                    self.output.push_str("\\f[]");
                }
                Inline::Math(MathType::InlineMath, text) => {
                    self.output.push('@');
                    self.output.push_str(&eqn_text(text));
                    self.output.push('@');
                }
                Inline::Math(MathType::DisplayMath, text) => {
                    self.output.push_str(".EQ\n");
                    self.output.push_str(&eqn_text(text));
                    self.output.push_str("\n.EN\n");
                }
                Inline::RawInline(format, text) => {
                    if format.eq_ignore_ascii_case("ms") || format.eq_ignore_ascii_case("roff") {
                        self.output.push_str(text);
                    }
                }
                Inline::Link(_, children, target) => {
                    if self.pdf_links && !target.url.is_empty() {
                        let (kind, destination) = if let Some(anchor) = target.url.strip_prefix('#')
                        {
                            ("L", anchor)
                        } else {
                            ("W", target.url.as_str())
                        };
                        self.output.push_str("\\c\n");
                        self.output.push_str(&format!(
                            ".pdfhref {kind} -D \"{}\" -A \"\\c\" \\\n -- \"",
                            roff_arg(destination)
                        ));
                        self.write_inlines(children);
                        self.output.push_str("\"\n\\&");
                    } else {
                        self.write_inlines(children);
                    }
                }
                Inline::Image(_, children, _) => self.write_inlines(children),
                Inline::Note(blocks) => {
                    self.output.push_str("\\**");
                    self.notes.push(blocks.clone());
                }
            }
        }
    }

    fn styled(&mut self, children: &[Inline], start: &str) {
        self.output.push_str(start);
        self.write_inlines(children);
        self.output.push_str("\\f[R]");
    }

    fn flush_notes(&mut self) {
        while !self.notes.is_empty() {
            let notes = std::mem::take(&mut self.notes);
            for blocks in notes {
                self.output.push_str(".FS\n");
                for block in &blocks {
                    match block {
                        Block::Plain(inlines) | Block::Para(inlines) => {
                            self.write_inlines(inlines);
                            self.output.push('\n');
                        }
                        _ => self.write_block(block),
                    }
                }
                self.output.push_str(".FE\n");
            }
        }
    }
}

fn metadata_inlines(document: &Document, name: &str) -> Vec<Inline> {
    match document.metadata.get(name) {
        Some(MetaValue::Inlines(inlines)) => inlines.clone(),
        Some(MetaValue::String(text)) => vec![Inline::Str(text.clone())],
        Some(MetaValue::Blocks(blocks)) => blocks
            .iter()
            .flat_map(|block| match block {
                Block::Plain(inlines) | Block::Para(inlines) => inlines.clone(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn metadata_author_values(document: &Document) -> Vec<Vec<Inline>> {
    match document.metadata.get("author") {
        Some(MetaValue::List(authors)) => authors
            .iter()
            .filter_map(|author| match author {
                MetaValue::Inlines(inlines) => Some(inlines.clone()),
                MetaValue::String(text) => Some(vec![Inline::Str(text.clone())]),
                _ => None,
            })
            .collect(),
        Some(MetaValue::Inlines(inlines)) => vec![inlines.clone()],
        Some(MetaValue::String(text)) => vec![vec![Inline::Str(text.clone())]],
        _ => Vec::new(),
    }
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
                text.push_str(value)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => text.push_str(&inline_text(children)),
            Inline::Note(_) | Inline::RawInline(_, _) => {}
        }
    }
    text
}

fn list_marker(attrs: &folio_core::model::ListAttributes, index: usize) -> String {
    let number = attrs.start.saturating_add(index as i64);
    let numeral = match attrs.style {
        ListNumberStyle::LowerRoman => roman(number).to_lowercase(),
        ListNumberStyle::UpperRoman => roman(number),
        ListNumberStyle::LowerAlpha => alpha(number).to_lowercase(),
        ListNumberStyle::UpperAlpha => alpha(number),
        _ => number.to_string(),
    };
    let marker = match attrs.delimiter {
        ListNumberDelimiter::OneParen => format!("{numeral})"),
        ListNumberDelimiter::TwoParens => format!("({numeral})"),
        _ => format!("{numeral}."),
    };
    format!(" {marker}")
}

fn roman(mut number: i64) -> String {
    if number <= 0 || number > 3999 {
        return number.to_string();
    }
    let mut output = String::new();
    for (value, numeral) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while number >= value {
            output.push_str(numeral);
            number -= value;
        }
    }
    output
}

fn alpha(mut number: i64) -> String {
    if number <= 0 {
        return number.to_string();
    }
    let mut output = Vec::new();
    while number > 0 {
        number -= 1;
        output.push((b'A' + (number % 26) as u8) as char);
        number /= 26;
    }
    output.iter().rev().collect()
}

fn eqn_text(source: &str) -> String {
    let mut output = String::new();
    let chars = source.chars().collect::<Vec<_>>();
    let mut index = 0;
    while index < chars.len() {
        if matches!(chars[index], '^' | '_') && index + 1 < chars.len() {
            output.push_str(if chars[index] == '^' {
                " sup "
            } else {
                " sub "
            });
            index += 1;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

fn roff_arg(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    for ch in source.chars() {
        match ch {
            '\\' => output.push_str("\\e"),
            '"' => output.push_str("\\(dq"),
            '\n' | '\r' => output.push(' '),
            _ => output.push(ch),
        }
    }
    output
}

fn roff_text(source: &str, mut line_start: bool) -> String {
    let mut output = String::with_capacity(source.len());
    for ch in source.chars() {
        match ch {
            '\\' => output.push_str("\\(rs"),
            '.' if line_start => output.push_str("\\&."),
            '\'' if line_start => output.push_str("\\(aq"),
            '\u{2019}' if line_start => output.push_str("\\(cq"),
            '\n' => {
                output.push('\n');
                line_start = true;
                continue;
            }
            _ => output.push(ch),
        }
        line_start = false;
    }
    output
}
