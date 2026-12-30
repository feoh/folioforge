//! Writers for the BBCode dialects of common forum packages.
//!
//! The shared renderer asks [`Dialect`] wherever the forums disagree.

use crate::layout::{Doc, Node};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::wiki::grid::{unspanned_body, unspanned_head};
use crate::wiki::layout::Layout;
use crate::wiki::{blocks_to_inlines, is_autolink, stringify};
use crate::writer::{InlineEvent, walk_inlines};
use folio_core::model::{
    Attr, Block, Cell, Document, Inline, ListAttributes, ListNumberStyle, MathType, QuoteType,
    Table, Target,
};
use folio_core::resource::ConversionContext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Dialect {
    /// The common subset plus the widespread `spoiler`, `size` and alignment tags.
    Generic,
    FluxBb,
    Hubzilla,
    PhpBb,
    Steam,
    XenForo,
}

impl Dialect {
    fn name(self) -> &'static str {
        match self {
            Self::Generic => "bbcode",
            Self::FluxBb => "bbcode_fluxbb",
            Self::Hubzilla => "bbcode_hubzilla",
            Self::PhpBb => "bbcode_phpbb",
            Self::Steam => "bbcode_steam",
            Self::XenForo => "bbcode_xenforo",
        }
    }

    fn has_tables(self) -> bool {
        !matches!(self, Self::FluxBb | Self::PhpBb)
    }

    fn has_email_tag(self) -> bool {
        !matches!(self, Self::Hubzilla | Self::Steam)
    }

    fn rule(self) -> &'static str {
        match self {
            Self::Generic | Self::FluxBb | Self::PhpBb => "* * *",
            Self::Hubzilla | Self::Steam | Self::XenForo => "[hr]",
        }
    }

    fn heading(self, level: i64) -> (String, String) {
        let level = level.max(1);
        let tag = |open: String, close: &str| (format!("[{open}]"), format!("[/{close}]"));
        match self {
            Self::Hubzilla => {
                let name = format!("h{}", level.min(6));
                tag(name.clone(), &name)
            }
            Self::Steam => {
                let name = format!("h{}", level.min(3));
                tag(name.clone(), &name)
            }
            Self::XenForo => tag(format!("heading={level}"), "heading"),
            Self::Generic | Self::FluxBb | Self::PhpBb => match level {
                1 => ("[u][b]".to_owned(), "[/b][/u]".to_owned()),
                2 => tag("b".to_owned(), "b"),
                3 => tag("u".to_owned(), "u"),
                _ => (String::new(), String::new()),
            },
        }
    }

    fn inline_code(self) -> (&'static str, &'static str) {
        match self {
            Self::Generic | Self::FluxBb | Self::PhpBb => ("", ""),
            Self::Hubzilla => ("[code]", "[/code]"),
            Self::Steam => ("[noparse]", "[/noparse]"),
            Self::XenForo => ("[icode]", "[/icode]"),
        }
    }

    /// Opening tag of an ordered list and the name that closes it.
    fn ordered_list(self, style: ListNumberStyle) -> (&'static str, &'static str) {
        use ListNumberStyle::{
            Decimal, DefaultStyle, Example, LowerAlpha, LowerRoman, UpperAlpha, UpperRoman,
        };
        let open = match (self, style) {
            (Self::Steam, _) => return ("[olist]", "[/olist]"),
            (Self::Hubzilla, DefaultStyle | Example) => return ("[ol]", "[/ol]"),
            (Self::XenForo, _) => "[list=1]",
            (Self::FluxBb, LowerAlpha | UpperAlpha) => "[list=a]",
            (Self::FluxBb, _) => "[list=1]",
            (_, Example) => "[list]",
            (_, DefaultStyle | Decimal) => "[list=1]",
            (_, LowerAlpha) => "[list=a]",
            (_, UpperAlpha) => "[list=A]",
            (_, LowerRoman) => "[list=i]",
            (_, UpperRoman) => "[list=I]",
        };
        (open, "[/list]")
    }

    /// Tags, outermost first, that stand for the attributes of a division.
    fn division_tags(self, attr: &Attr) -> Vec<(String, &'static str)> {
        let mut tags = Vec::new();
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        let aligned = |name: &'static str, tags: &mut Vec<_>| {
            if has_class(name) {
                tags.push((format!("[{name}]"), name));
            }
        };
        if matches!(self, Self::Generic | Self::Hubzilla | Self::XenForo) {
            aligned("center", &mut tags);
        }
        self.font_tags(
            attr,
            |dialect, tags| {
                if matches!(dialect, Self::Generic | Self::XenForo) {
                    aligned("left", tags);
                    aligned("right", tags);
                }
            },
            &mut tags,
        );
        let spoiler = value(attr, "spoiler");
        if spoiler.is_some() || has_class("spoiler") {
            match (self, spoiler) {
                (Self::FluxBb | Self::PhpBb, _) => {}
                (Self::Steam, _) | (_, None) => tags.push(("[spoiler]".to_owned(), "spoiler")),
                (_, Some(title)) => {
                    let title = title.replace(['[', ']'], "");
                    tags.push((format!("[spoiler={title}]"), "spoiler"));
                }
            }
        }
        tags
    }

    fn span_tags(self, attr: &Attr) -> Vec<(String, &'static str)> {
        let mut tags = Vec::new();
        self.font_tags(attr, |_, _| {}, &mut tags);
        let is_spoiler =
            value(attr, "spoiler").is_some() || attr.classes.iter().any(|class| class == "spoiler");
        if self == Self::XenForo && is_spoiler {
            tags.push(("[ispoiler]".to_owned(), "ispoiler"));
        }
        tags
    }

    /// Color, font and size; `before_size` adds the tags that belong between.
    fn font_tags(
        self,
        attr: &Attr,
        before_size: impl Fn(Self, &mut Vec<(String, &'static str)>),
        tags: &mut Vec<(String, &'static str)>,
    ) {
        if self != Self::Steam
            && let Some(color) = value(attr, "color")
        {
            tags.push((format!("[color={color}]"), "color"));
        }
        if matches!(self, Self::Hubzilla | Self::XenForo)
            && let Some(font) = value(attr, "font")
        {
            tags.push((format!("[font={font}]"), "font"));
        }
        before_size(self, tags);
        if matches!(self, Self::Generic | Self::Hubzilla | Self::XenForo)
            && let Some(size) = value(attr, "size")
            && size.bytes().all(|byte| byte.is_ascii_digit())
            && size.parse::<i64>().is_ok_and(|size| size > 0)
        {
            tags.push((format!("[size={size}]"), "size"));
        }
    }
}

/// Of several attributes with one name, the last counts.
fn value<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .rfind(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

pub struct BbcodeWriter(Dialect);

impl BbcodeWriter {
    pub fn for_name(name: &'static str) -> Self {
        let dialect = [
            Dialect::Generic,
            Dialect::FluxBb,
            Dialect::Hubzilla,
            Dialect::PhpBb,
            Dialect::Steam,
            Dialect::XenForo,
        ]
        .into_iter()
        .find(|dialect| dialect.name() == name)
        .expect("BBCode writer name has a dialect");
        Self(dialect)
    }
}

impl Writer for BbcodeWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            dialect: self.0,
            out: Layout::default(),
            notes: Vec::new(),
            written_notes: 0,
            in_list: false,
        };
        renderer.blocks(&document.blocks);
        renderer.write_notes();
        let mut body = std::mem::take(&mut renderer.out).finish_doc();
        // Notes in metadata only take the next numbers.
        let output = match template::begin(document, options, &mut renderer)? {
            Some(variables) => {
                // A line end at the start can merge with the breaks there.
                if let Some(first @ Node::NewLine) = body.nodes_mut().first_mut() {
                    *first = Node::Blank(1);
                }
                template::fill(self.0.name(), options, variables, body)?
            }
            None => body.render(None) + "\n",
        };
        sink.write_main(output.as_bytes()).map_err(|error| {
            FormatError::new(self.0.name(), format!("failed writing output: {error}"))
        })
    }
}

impl template::FragmentWriter for Renderer {
    fn keeps_last_space(&self) -> bool {
        true
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let outer = std::mem::take(&mut self.out);
        Renderer::inlines(self, inlines);
        Ok(std::mem::replace(&mut self.out, outer).finish_inlines())
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let outer = std::mem::take(&mut self.out);
        Renderer::blocks(self, blocks);
        Ok(std::mem::replace(&mut self.out, outer).finish_doc())
    }
}

struct Renderer {
    dialect: Dialect,
    out: Layout,
    /// Finished notes, each with the number it was announced under.
    notes: Vec<Layout>,
    /// How many notes came before those.
    written_notes: usize,
    in_list: bool,
}

impl Renderer {
    /// Run `contents` on an empty output and return what it wrote.
    fn separately(&mut self, contents: impl FnOnce(&mut Self)) -> Layout {
        let outer = std::mem::take(&mut self.out);
        contents(self);
        std::mem::replace(&mut self.out, outer)
    }

    fn write_notes(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        self.out.blank();
        self.out.text(self.dialect.rule());
        self.written_notes += self.notes.len();
        for note in std::mem::take(&mut self.notes) {
            self.out.blank();
            self.out.append(note);
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        let start = self.out.mark();
        for block in blocks {
            self.block(block);
            if self.out.has_text_since(start) {
                self.out.blank();
            } else {
                self.out.drop_leading_breaks(start);
            }
        }
    }

    fn enclosed(&mut self, blocks: &[Block]) {
        let start = self.out.mark();
        self.blocks(blocks);
        self.out.chomp(start);
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => self.inlines(inlines),
            Block::LineBlock(lines) => {
                for line in lines {
                    self.inlines(line);
                    self.out.line();
                }
            }
            Block::Header(level, _, inlines) => {
                let (open, close) = self.dialect.heading(*level);
                self.wrapped(&open, inlines, &close);
            }
            Block::CodeBlock(attr, code) => {
                match attr.classes.first() {
                    Some(class) if self.dialect != Dialect::FluxBb => {
                        self.out.text(&format!("[code={class}]"));
                    }
                    _ => self.out.text("[code]"),
                }
                self.out.text(code);
                self.out.line();
                self.out.text("[/code]");
            }
            Block::RawBlock(format, text) => {
                if format.eq_ignore_ascii_case("bbcode") {
                    self.out.text(text);
                }
            }
            // FluxBB does not accept a quote inside a list.
            Block::BlockQuote(_) if self.in_list && self.dialect == Dialect::FluxBb => {}
            Block::BlockQuote(children) => {
                self.out.text("[quote]");
                self.out.line();
                self.enclosed(children);
                self.out.line();
                self.out.text("[/quote]");
            }
            Block::BulletList(items) => self.bullet_list(items),
            Block::OrderedList(ListAttributes { style, .. }, items) => {
                let (open, close) = self.dialect.ordered_list(*style);
                self.list(open, items, close);
            }
            Block::DefinitionList(items) => self.definition_list(items),
            Block::HorizontalRule => self.out.text(self.dialect.rule()),
            Block::Table(table) => self.table(table),
            Block::Div(attr, children) => {
                let tags = self.dialect.division_tags(attr);
                self.open_tags(&tags);
                self.enclosed(children);
                self.close_tags(&tags);
            }
            Block::Figure(_, caption, children) => {
                // Pandoc assigns note numbers in the caption before the figure body,
                // even though it writes the body first.
                let caption = self.separately(|this| this.blocks(&caption.long));
                let start = self.out.mark();
                self.enclosed(children);
                // Steam leaves the image out, so there may be no body.
                if self.out.has_text_since(start) {
                    self.out.line();
                }
                self.out.append(caption);
            }
        }
    }

    fn open_tags(&mut self, tags: &[(String, &str)]) {
        for (open, _) in tags {
            self.out.text(open);
        }
    }

    fn close_tags(&mut self, tags: &[(String, &str)]) {
        for (_, name) in tags.iter().rev() {
            self.out.text(&format!("[/{name}]"));
        }
    }

    fn bullet_list(&mut self, items: &[Vec<Block>]) {
        if self.dialect == Dialect::Hubzilla {
            self.list("[ul]", items, "[/ul]");
        } else {
            self.list("[list]", items, "[/list]");
        }
    }

    fn list(&mut self, open: &str, items: &[Vec<Block>], close: &str) {
        let outer = std::mem::replace(&mut self.in_list, true);
        self.out.text(open);
        self.out.line();
        for item in items {
            self.out.text("[*]");
            self.enclosed(item);
            self.out.line();
        }
        self.out.text(close);
        self.in_list = outer;
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) {
        if self.dialect != Dialect::Hubzilla {
            for (term, definitions) in items {
                self.inlines(term);
                self.out.line();
                self.bullet_list(definitions);
                self.out.line();
            }
            return;
        }
        self.out.text("[dl terms=\"b\"]");
        for (term, definitions) in items {
            self.out.line();
            self.wrapped("[*= ", term, "]");
            for definition in definitions {
                self.out.line();
                self.enclosed(definition);
            }
        }
        self.out.line();
        self.out.text("[/dl]");
    }

    fn table(&mut self, table: &Table) {
        if !table.caption.long.is_empty() {
            self.inlines(&blocks_to_inlines(&table.caption.long));
            self.out.line();
        }
        if !self.dialect.has_tables() {
            self.out.text("(TABLE)");
            return;
        }
        // A cell that has no place in the columns of the table does not count.
        let mut cells = unspanned_head(table)
            .chain(unspanned_body(table))
            .flatten()
            .flatten();
        if !cells.all(is_single_line) {
            return;
        }
        self.out.text("[table]");
        self.out.line();
        let mut head = unspanned_head(table);
        if let Some(row) = head.next()
            && !row.is_empty()
        {
            self.table_row(&row, "th");
        }
        for row in head.chain(unspanned_body(table)) {
            self.table_row(&row, "td");
        }
        self.out.text("[/table]");
    }

    fn table_row(&mut self, cells: &[Option<&Cell>], tag: &str) {
        self.out.text("[tr]");
        for cell in cells {
            self.out.text(&format!("[{tag}]"));
            if let Some(cell) = cell {
                self.enclosed(&cell.blocks);
            }
            self.out.text(&format!("[/{tag}]"));
        }
        self.out.text("[/tr]");
        self.out.line();
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            self.inline(inline);
        }
    }

    fn wrapped(&mut self, open: &str, inlines: &[Inline], close: &str) {
        self.out.text(open);
        self.inlines(inlines);
        self.out.text(close);
    }

    fn code(&mut self, code: &str) {
        let (open, close) = self.dialect.inline_code();
        self.out.text(open);
        self.out.text(code);
        self.out.text(close);
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Str(text) => self.out.text(&ascii_punctuation(text)),
            Inline::Space | Inline::SoftBreak => self.out.space(),
            Inline::LineBreak => self.out.line(),
            Inline::Emph(children) => self.wrapped("[i]", children, "[/i]"),
            Inline::Strong(children) => self.wrapped("[b]", children, "[/b]"),
            Inline::Underline(children) => self.wrapped("[u]", children, "[/u]"),
            Inline::Strikeout(children) if self.dialect == Dialect::Steam => {
                self.wrapped("[strike]", children, "[/strike]");
            }
            Inline::Strikeout(children) => self.wrapped("[s]", children, "[/s]"),
            Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children) => self.inlines(children),
            Inline::Span(attr, children) => {
                let tags = self.dialect.span_tags(attr);
                self.open_tags(&tags);
                self.inlines(children);
                self.close_tags(&tags);
            }
            Inline::Quoted(kind, children) => {
                let mark = match kind {
                    QuoteType::SingleQuote => "'",
                    QuoteType::DoubleQuote => "\"",
                };
                self.wrapped(mark, children, mark);
            }
            Inline::Code(_, code) => self.code(code),
            Inline::Math(MathType::InlineMath, formula) => self.code(&format!("${formula}$")),
            Inline::Math(MathType::DisplayMath, formula) => {
                self.out.text(if self.dialect == Dialect::FluxBb {
                    "[code]"
                } else {
                    "[code=latex]"
                });
                self.out.text(&format!("$${formula}$$"));
                self.out.line();
                self.out.text("[/code]");
            }
            Inline::RawInline(format, text) => {
                if format == "bbcode" {
                    self.out.text(text);
                }
            }
            Inline::Link(_, label, target) => self.link(label, &target.url),
            Inline::Image(attr, label, target) => self.image(attr, label, target),
            Inline::Note(blocks) => {
                let number = self.written_notes + self.notes.len() + 1;
                let note = self.separately(|this| this.blocks(blocks));
                let mut numbered = Layout::default();
                numbered.text(&format!("({number})"));
                if note.starts_with_break() {
                    numbered.text("\n");
                } else {
                    numbered.space();
                }
                numbered.append(note);
                self.notes.push(numbered);
                self.out.text(&format!("({number})"));
            }
        }
    }

    fn link(&mut self, label: &[Inline], url: &str) {
        let (tag, address) = match url.strip_prefix("mailto:") {
            Some(address) if self.dialect.has_email_tag() => ("email", address),
            _ => ("url", url),
        };
        match label {
            _ if url.is_empty() => {
                self.wrapped(&format!("[{tag}]"), label, &format!("[/{tag}]"));
            }
            // A mail address counts as written, any other after encoding.
            [Inline::Str(text)]
                if (tag == "email" && text == address)
                    || (tag == "url" && is_autolink(label, address)) =>
            {
                self.out.text(&format!("[{tag}]{text}[/{tag}]"));
            }
            label => self.wrapped(&format!("[{tag}={address}]"), label, &format!("[/{tag}]")),
        }
    }

    fn image(&mut self, attr: &Attr, label: &[Inline], target: &Target) {
        let mut open = "[img".to_owned();
        match self.dialect {
            Dialect::Steam => return,
            Dialect::PhpBb => {}
            Dialect::FluxBb => {
                let alt = self.separately(|this| this.inlines(label)).finish_line();
                if !alt.is_empty() {
                    open.push_str(&format!("={}", alt.replace(['[', ']'], "")));
                }
            }
            Dialect::Generic | Dialect::Hubzilla | Dialect::XenForo => {
                let label = ascii_punctuation(&stringify(label));
                let alt = label.trim();
                if !alt.is_empty() {
                    open.push_str(&format!(" alt=\"{alt}\""));
                }
                if !target.title.is_empty() {
                    open.push_str(&format!(" title=\"{}\"", target.title));
                }
                self.image_dimensions(attr, &mut open);
            }
        }
        self.out.text(&format!("{open}]{}[/img]", target.url));
    }

    /// XenForo takes a width in percent, the others whole pixels without unit.
    fn image_dimensions(&self, attr: &Attr, open: &mut String) {
        if self.dialect == Dialect::XenForo {
            if let Some(width) = value(attr, "width")
                && width.strip_suffix('%').is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
                })
            {
                open.push_str(&format!(" width={width}"));
            }
            return;
        }
        for name in ["width", "height"] {
            if let Some(size) = value(attr, name)
                && size.trim().parse::<i64>().is_ok()
                && !size.contains('+')
            {
                open.push_str(&format!(" {name}=\"{size}\""));
            }
        }
    }
}

/// Whether a cell is one paragraph without line breaks, notes included.
fn is_single_line(cell: &Cell) -> bool {
    match cell.blocks.as_slice() {
        [] => true,
        [Block::Plain(inlines) | Block::Para(inlines)] => {
            walk_inlines(inlines, &mut |event| match event {
                InlineEvent::HardBreak => Err(()),
                _ => Ok(()),
            })
            .is_ok()
        }
        _ => false,
    }
}

fn ascii_punctuation(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201c}' | '\u{201d}' => out.push('"'),
            '\u{2013}' => out.push_str("--"),
            '\u{2014}' => out.push_str("---"),
            '\u{2026}' => out.push_str("..."),
            _ => out.push(character),
        }
    }
    out
}
