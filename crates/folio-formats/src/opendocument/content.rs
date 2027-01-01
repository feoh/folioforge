//! Writes model blocks as OpenDocument text content, collecting the automatic
//! styles the content refers to.
use crate::extensions::Extensions;
use crate::registry::CaptionPosition;
use crate::{
    highlight::{self, TokenKind},
    layout::{Doc, Node, cat, cr, flush, nest, space, text, vcat},
    registry::{FormatError, FormatOptions, SyntaxHighlighting},
    texmath,
    writer::WrapMode,
};
use folio_core::model::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

/// Character formatting in effect; each distinct set becomes one text style.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Mark {
    Italic,
    Bold,
    Strikeout,
    Subscript,
    Superscript,
    SmallCaps,
    Underline,
    /// A language, its country and whether its script is a complex one.
    Language(String, Option<String>, bool),
}

/// What becomes of an image in the target document.
pub(crate) enum Picture {
    /// Attributes and content of the `draw:frame`.
    Frame { attributes: String, content: String },
    /// The image is unavailable, so its description stands in for it.
    Description,
}

/// Target-specific handling of images and formulas.
pub(crate) trait Objects {
    fn picture(&mut self, attr: &Attr, target: &Target) -> Result<Picture, FormatError>;

    /// A formula object, or `None` to write the math as text.
    fn formula(&mut self, _kind: MathType, _tex: &str) -> Result<Option<String>, FormatError> {
        Ok(None)
    }

    /// Whether display formulas get a paragraph of their own.
    fn separates_display_math(&self) -> bool {
        false
    }

    /// The name to write for an element identifier.
    fn identifier(&self, identifier: &str) -> String {
        identifier.to_owned()
    }

    /// The address to write for a link target.
    fn link_target(&self, url: &str) -> String {
        url.to_owned()
    }

    fn warn(&mut self, code: DiagnosticCode, message: String, cause: Option<String>);
}

/// Images as links and math as text, for output that carries no other parts.
#[derive(Default)]
pub(super) struct LinkedObjects {
    pub warnings: Vec<(DiagnosticCode, String, Option<String>)>,
}

pub(crate) fn linked_image(url: &str) -> String {
    format!(
        "<draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" />",
        escape_attribute(url)
    )
}

impl Objects for LinkedObjects {
    fn picture(&mut self, attr: &Attr, target: &Target) -> Result<Picture, FormatError> {
        let mut attributes = String::new();
        for name in ["width", "height"] {
            if let Some((_, value)) = attr.key_values.iter().find(|(key, _)| key == name) {
                let _ = write!(attributes, " svg:{name}=\"{}\"", escape_attribute(value));
            }
        }
        Ok(Picture::Frame {
            attributes,
            content: linked_image(&target.url),
        })
    }

    fn warn(&mut self, code: DiagnosticCode, message: String, cause: Option<String>) {
        self.warnings.push((code, message, cause));
    }
}

/// Whether a character is permitted by XML 1.0's `Char` production.
fn is_xml_10_char(character: char) -> bool {
    !matches!(
        character,
        '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'
    )
}

pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if !is_xml_10_char(character) {
            continue;
        }
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            character => escaped.push(character),
        }
    }
    escaped
}

fn contains_definition_list(block: &Block) -> bool {
    match block {
        Block::DefinitionList(_) => true,
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => {
            blocks.iter().any(contains_definition_list)
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().flatten().any(contains_definition_list)
        }
        _ => false,
    }
}

fn caption_has_content(blocks: &[Block]) -> bool {
    if blocks.len() > 1 {
        return true;
    }
    blocks.iter().any(|block| match block {
        Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
            !inlines.is_empty()
        }
        Block::LineBlock(lines) => !lines.is_empty(),
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => caption_has_content(blocks),
        Block::Figure(_, caption, blocks) => {
            caption_has_content(&caption.long) || caption_has_content(blocks)
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().any(|item| caption_has_content(item))
        }
        Block::DefinitionList(items) => items.iter().any(|(term, definitions)| {
            !term.is_empty() || definitions.iter().any(|blocks| caption_has_content(blocks))
        }),
        Block::Table(_) | Block::CodeBlock(..) | Block::RawBlock(..) => true,
        Block::HorizontalRule => false,
    })
}

/// Escape an attribute value, in which a reader turns line ends into spaces.
pub(crate) fn escape_attribute(value: &str) -> String {
    escape(value).replace('\n', "&#10;")
}

/// Escape text, spelling out the spaces and tabs XML readers would collapse.
fn escape_spaces(text: &str) -> String {
    // Spaces separated only by XML-invalid characters become one run after escaping.
    let text: String = text
        .chars()
        .filter(|character| is_xml_10_char(*character))
        .collect();
    let mut escaped = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let plain = rest.find([' ', '\t']).unwrap_or(rest.len());
        escaped.push_str(&escape(&rest[..plain]));
        rest = &rest[plain..];
        if let Some(after) = rest.strip_prefix('\t') {
            escaped.push_str("<text:tab />");
            rest = after;
            continue;
        }
        let spaces = rest.len() - rest.trim_start_matches(' ').len();
        let mut hidden = spaces;
        // The first space of a run inside a line survives on its own, also after
        // a lone tab at the start.
        if spaces > 0
            && !escaped.is_empty()
            && (escaped == "<text:tab />" || !escaped.ends_with("<text:tab />"))
        {
            escaped.push(' ');
            hidden -= 1;
        }
        if hidden > 0 {
            let _ = write!(escaped, "<text:s text:c=\"{hidden}\" />");
        }
        rest = &rest[spaces..];
    }
    escaped
}

/// A user-chosen style name in the form OpenDocument allows.
fn encode_style_name(name: &str) -> String {
    let mut encoded = String::new();
    for (index, character) in name.chars().enumerate() {
        let allowed = character.is_alphabetic()
            || character == '_'
            || index > 0 && (character.is_numeric() || matches!(character, '-' | '.'));
        if allowed {
            encoded.push(character);
        } else {
            let _ = write!(encoded, "_{:x}_", character as u32);
        }
    }
    encoded
}

/// A language tag of BCP 47.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Language {
    /// The tag as Pandoc writes it, without what it cannot read at the end.
    pub(super) tag: String,
    /// The language with its extensions, such as `zh-yue`.
    pub(super) code: String,
    pub(super) country: Option<String>,
}

impl Language {
    pub(super) fn parse(tag: &str) -> Option<Self> {
        let tag = tag.split(char::is_whitespace).next()?;
        let is_alphabetic = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphabetic());
        let is_alphanumeric = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphanumeric());
        let mut parts = tag.split(['-', '_']).peekable();
        let primary = parts.next()?;
        if !(2..=8).contains(&primary.len()) || !is_alphabetic(primary) {
            return None;
        }
        let mut code = primary.to_ascii_lowercase();
        if primary.len() <= 3 {
            for _ in 0..3 {
                let Some(part) = parts.next_if(|part| part.len() == 3 && is_alphabetic(part))
                else {
                    break;
                };
                code = format!("{code}-{}", part.to_ascii_lowercase());
            }
        }
        let mut tag = code.clone();
        if let Some(script) = parts.next_if(|part| part.len() == 4 && is_alphabetic(part)) {
            let script = script.to_ascii_lowercase();
            tag = format!("{tag}-{}{}", script[..1].to_ascii_uppercase(), &script[1..]);
        }
        let country = parts
            .next_if(|part| {
                part.len() == 2 && is_alphabetic(part)
                    || part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_digit())
            })
            .map(str::to_ascii_uppercase);
        if let Some(country) = &country {
            tag = format!("{tag}-{country}");
        }
        while let Some(variant) = parts.next_if(|part| {
            let is_year = part.len() == 4 && part.starts_with(|ch: char| ch.is_ascii_digit());
            (is_year || (5..=8).contains(&part.len())) && is_alphanumeric(part)
        }) {
            tag = format!("{tag}-{}", variant.to_ascii_lowercase());
        }
        // Extensions and private parts, each after a single character, which
        // is in lower case wherever it stands.
        if let Some(single) = parts.next_if(|part| part.len() == 1 && is_alphanumeric(part)) {
            tag = format!("{tag}-{}", single.to_ascii_lowercase());
            while let Some(part) =
                parts.next_if(|part| (1..=8).contains(&part.len()) && is_alphanumeric(part))
            {
                tag = match part.len() {
                    1 => format!("{tag}-{}", part.to_ascii_lowercase()),
                    _ => format!("{tag}-{part}"),
                };
            }
        }
        Some(Self { tag, code, country })
    }

    /// Whether office programs take it for one of their languages with complex
    /// scripts, which are written from right to left.
    pub(super) fn is_right_to_left(&self) -> bool {
        RIGHT_TO_LEFT.contains(&self.code.as_str())
    }
}

const RIGHT_TO_LEFT: &[&str] = &["ar", "ckb", "dv", "fa", "he", "sd", "ur", "yi"];

fn attribute<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Markup whose line breaks are data and must not be indented.
fn verbatim(markup: String) -> Doc {
    Node::Text(markup).into()
}

fn paragraph(style: &str, content: Doc) -> Doc {
    cat![
        format!("<text:p text:style-name=\"{style}\">"),
        content,
        "</text:p>"
    ]
}

fn element(tag: &str, attributes: &str, content: Doc) -> Doc {
    cat![
        format!("<{tag}{attributes}>"),
        cr(),
        nest(2, content),
        cr(),
        format!("</{tag}>")
    ]
}

/// Direction of writing.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Direction {
    LeftToRight,
    RightToLeft,
}

impl Direction {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "ltr" => Some(Self::LeftToRight),
            "rtl" => Some(Self::RightToLeft),
            _ => None,
        }
    }

    fn properties(self) -> &'static str {
        match self {
            Self::LeftToRight => "style:writing-mode=\"lr-tb\" fo:text-align=\"left\"",
            Self::RightToLeft => "style:writing-mode=\"rl-tb\" fo:text-align=\"right\"",
        }
    }
}

enum ParagraphStyle {
    /// A nested quotation, by its left margin in half inches.
    Quotation(usize, Option<Direction>),
    Directed {
        parent: String,
        direction: Direction,
    },
    Aligned {
        parent: String,
        alignment: &'static str,
    },
}

struct TableStyle {
    columns: Vec<Option<f64>>,
}

/// Paragraph styles of a table's columns.
struct ColumnStyles {
    heading: Vec<String>,
    contents: Vec<String>,
}

pub(crate) struct ContentWriter<'a> {
    options: &'a FormatOptions,
    objects: &'a mut dyn Objects,
    marks: BTreeSet<Mark>,
    text_styles: Vec<BTreeSet<Mark>>,
    paragraph_styles: Vec<ParagraphStyle>,
    /// Styles of individually aligned table cells, by column style.
    cell_styles: BTreeMap<(String, &'static str), String>,
    list_styles: BTreeMap<(u8, u8), (usize, ListAttributes)>,
    tables: Vec<TableStyle>,
    quote_level: usize,
    /// Quotations in a definition are indented even if nothing surrounds it.
    in_definition: bool,
    definition_has_nested_list: bool,
    pub(crate) direction: Option<Direction>,
    /// What figures and tables are called.
    pub(crate) caption_labels: (&'static str, &'static str),
    /// The next body paragraph opens a section or follows other material.
    first_paragraph: bool,
    notes: usize,
    pictures: usize,
    captioned_figures: usize,
    captioned_tables: usize,
    empty_paragraphs: bool,
    native_numbering: bool,
    /// References to headings and captions show their number.
    xrefs_number: bool,
    /// References to headings and captions show their text.
    xrefs_name: bool,
    headings: HashSet<String>,
    captions: HashSet<String>,
}

impl<'a> ContentWriter<'a> {
    pub(crate) fn new(options: &'a FormatOptions, objects: &'a mut dyn Objects) -> Self {
        let extensions = Extensions::of_writer("odt", options);
        Self {
            options,
            objects,
            marks: BTreeSet::new(),
            text_styles: Vec::new(),
            paragraph_styles: Vec::new(),
            cell_styles: BTreeMap::new(),
            list_styles: BTreeMap::new(),
            tables: Vec::new(),
            quote_level: 0,
            in_definition: false,
            definition_has_nested_list: false,
            direction: None,
            caption_labels: ("Figure", "Table"),
            first_paragraph: false,
            notes: 0,
            pictures: 0,
            captioned_figures: 0,
            captioned_tables: 0,
            empty_paragraphs: extensions.has("empty_paragraphs"),
            native_numbering: extensions.has("native_numbering"),
            xrefs_number: extensions.has("xrefs_number"),
            xrefs_name: extensions.has("xrefs_name"),
            headings: HashSet::new(),
            captions: HashSet::new(),
        }
    }

    /// Take note of what cross-references in the document can refer to.
    pub(crate) fn find_link_targets(&mut self, blocks: &[Block]) {
        if !(self.xrefs_number || self.xrefs_name) {
            return;
        }
        for block in blocks {
            match block {
                Block::Header(_, attr, _) => {
                    self.headings.insert(attr.identifier.clone());
                }
                Block::Table(table) => {
                    self.captions.insert(table.attr.identifier.clone());
                    for cell in crate::layout::blocks::all_rows(table).flat_map(|row| &row.cells) {
                        self.find_link_targets(&cell.blocks);
                    }
                }
                Block::Figure(attr, _, children) => {
                    self.captions.insert(attr.identifier.clone());
                    self.find_link_targets(children);
                }
                Block::BlockQuote(children) | Block::Div(_, children) => {
                    self.find_link_targets(children);
                }
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    items.iter().for_each(|item| self.find_link_targets(item));
                }
                Block::DefinitionList(items) => items
                    .iter()
                    .flat_map(|(_, definitions)| definitions)
                    .for_each(|definition| self.find_link_targets(definition)),
                _ => {}
            }
        }
    }

    /// The element that refers to a part of the document, with its formats for
    /// the number and the text of that part.
    fn cross_reference(&self, url: &str) -> Option<(&'static str, (&'static str, &'static str))> {
        let identifier = url.strip_prefix('#').filter(|name| !name.is_empty())?;
        if self.headings.contains(identifier) {
            Some(("bookmark-ref", ("number", "text")))
        } else if self.captions.contains(identifier) {
            Some(("sequence-ref", ("value", "caption")))
        } else {
            None
        }
    }

    pub(crate) fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let mut parts = Vec::with_capacity(blocks.len());
        for block in blocks {
            parts.push(self.block(block)?);
        }
        Ok(vcat(parts))
    }

    /// Blocks whose own paragraphs take `style`, set without line breaks
    /// between them.
    pub(crate) fn styled_blocks(
        &mut self,
        style: &str,
        blocks: &[Block],
    ) -> Result<Doc, FormatError> {
        let mut out = Doc::default();
        for block in blocks {
            out.push(self.styled_block(style, block)?);
            if self.in_definition {
                self.definition_has_nested_list |= contains_definition_list(block);
            }
        }
        Ok(out)
    }

    fn styled_block(&mut self, style: &str, block: &Block) -> Result<Doc, FormatError> {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                if let Some(parts) = self.separate_display_math(inlines) {
                    return self.blocks(&parts);
                }
                let content = self.inlines(inlines)?;
                Ok(self.paragraph(style, content))
            }
            other => self.block(other),
        }
    }

    fn block(&mut self, block: &Block) -> Result<Doc, FormatError> {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                if inlines.is_empty() && !(self.empty_paragraphs && matches!(block, Block::Para(_)))
                {
                    return Ok(Doc::default());
                }
                if let Some(parts) = self.separate_display_math(inlines) {
                    return self.blocks(&parts);
                }
                self.body_paragraph(inlines)
            }
            Block::LineBlock(lines) => {
                let mut joined = Vec::new();
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        joined.push(Inline::LineBreak);
                    }
                    joined.extend(line.iter().cloned());
                }
                self.block(&Block::Para(joined))
            }
            Block::CodeBlock(attr, code) => {
                self.first_paragraph = true;
                self.code_block(attr, code)
            }
            Block::RawBlock(format, source) => Ok(if format.eq_ignore_ascii_case("opendocument") {
                text(source)
            } else {
                Doc::default()
            }),
            Block::BlockQuote(blocks) => {
                self.first_paragraph = true;
                let outer = self.quote_level;
                self.quote_level = outer.max(1);
                let quote = self.quotation(blocks);
                self.quote_level = outer;
                quote
            }
            Block::OrderedList(attributes, items) => {
                self.first_paragraph = true;
                self.ordered_list(attributes, items)
            }
            Block::BulletList(items) => {
                self.first_paragraph = true;
                let style = if self.starts_tight(items) {
                    "List_20_Bullet_20_Tight"
                } else {
                    "List_20_Bullet"
                };
                // Pandoc reserves this paragraph style before items, even when a definition list starts one.
                self.directed_style(style);
                let mut parts = Vec::with_capacity(items.len());
                for item in items {
                    let content = self.styled_blocks(style, item)?;
                    parts.push(element("text:list-item", "", content));
                }
                Ok(element(
                    "text:list",
                    " text:style-name=\"List_20_1\"",
                    vcat(parts),
                ))
            }
            Block::DefinitionList(items) => {
                self.first_paragraph = true;
                self.definition_list(items)
            }
            Block::Header(level, attr, inlines) => {
                self.first_paragraph = true;
                let content = self.inlines(inlines)?;
                let style = self.directed_style(&format!("Heading_20_{level}"));
                Ok(cat![
                    format!("<text:h text:style-name=\"{style}\" text:outline-level=\"{level}\">"),
                    bookmarked(&self.objects.identifier(&attr.identifier), content, false),
                    "</text:h>"
                ])
            }
            Block::HorizontalRule => {
                self.first_paragraph = true;
                Ok(text("<text:p text:style-name=\"Horizontal_20_Line\" />"))
            }
            Block::Table(table) => {
                self.first_paragraph = true;
                self.table(table)
            }
            Block::Figure(attr, caption, blocks) => self.figure(attr, caption, blocks),
            Block::Div(attr, blocks) => self.div(attr, blocks),
        }
    }

    fn body_paragraph(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        // Notes inside the paragraph can hold material that opens a section.
        let content = self.inlines(inlines)?;
        let style = if std::mem::take(&mut self.first_paragraph) {
            "First_20_paragraph"
        } else {
            "Text_20_body"
        };
        Ok(self.paragraph(style, content))
    }

    /// A paragraph around each run of display formulas and each stretch of text
    /// between them, if the formulas share the paragraph with anything. A
    /// formula alone in a span counts, but not one inside other inlines.
    fn separate_display_math(&self, inlines: &[Inline]) -> Option<Vec<Block>> {
        let is_formula = |inline: &Inline| matches!(inline, Inline::Math(MathType::DisplayMath, _));
        let is_display = |inline: &Inline| match inline {
            Inline::Span(_, content) => matches!(content.as_slice(), [only] if is_formula(only)),
            inline => is_formula(inline),
        };
        if !self.objects.separates_display_math()
            || inlines.len() == 1
            || !inlines.iter().any(is_display)
            || inlines.iter().all(is_display)
        {
            return None;
        }
        Some(
            inlines
                .chunk_by(|left, right| is_display(left) == is_display(right))
                .map(crate::layout::blocks::trim_inlines)
                .filter(|part| !part.is_empty())
                .map(|part| Block::Para(part.to_vec()))
                .collect(),
        )
    }

    /// Whether a list is compact, going by how its first item begins.
    fn starts_tight(&self, items: &[Vec<Block>]) -> bool {
        match items.first().and_then(|item| item.first()) {
            Some(Block::Plain(inlines)) => self.separate_display_math(inlines).is_none(),
            _ => false,
        }
    }

    fn quotation(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let style = self.quotation_style();
        let mut parts = Vec::with_capacity(blocks.len());
        for block in blocks {
            parts.push(match block {
                Block::BlockQuote(inner) => {
                    self.quote_level += 1;
                    let quote = self.quotation(inner);
                    self.quote_level -= 1;
                    quote?
                }
                other => self.styled_block(&style, other)?,
            });
        }
        Ok(vcat(parts))
    }

    fn paragraph(&mut self, style: &str, content: Doc) -> Doc {
        paragraph(&self.directed_style(style), content)
    }

    /// The style for a paragraph in the current direction of writing.
    fn directed_style(&mut self, parent: &str) -> String {
        let Some(direction) = self.direction else {
            return parent.to_owned();
        };
        // A nested quotation has a style that already includes it.
        let own = |style: &ParagraphStyle| {
            matches!(style, ParagraphStyle::Directed { parent: other, direction: own }
                if other == parent && *own == direction)
        };
        let nested = parent
            .strip_prefix('P')
            .and_then(|number| number.parse::<usize>().ok())
            .and_then(|number| self.paragraph_styles.get(number.checked_sub(1)?))
            .is_some_and(|style| matches!(style, ParagraphStyle::Quotation(..)));
        if nested {
            return parent.to_owned();
        }
        let index = self
            .paragraph_styles
            .iter()
            .position(own)
            .unwrap_or_else(|| {
                self.paragraph_styles.push(ParagraphStyle::Directed {
                    parent: parent.to_owned(),
                    direction,
                });
                self.paragraph_styles.len() - 1
            });
        format!("P{}", index + 1)
    }

    fn quotation_style(&mut self) -> String {
        let level = self.quote_level;
        let direction = self.direction;
        if level <= 1 && (!self.in_definition || self.definition_has_nested_list) {
            // The paragraph adds the direction. Pandoc makes that style first,
            // also if no paragraph uses it.
            self.directed_style("Quotations");
            return "Quotations".into();
        }
        let steps = level.saturating_sub(1).max(1);
        let position = self.paragraph_styles.iter().position(|style| {
            matches!(style, ParagraphStyle::Quotation(own, other)
                if *own == steps && *other == direction)
        });
        let index = position.unwrap_or_else(|| {
            self.paragraph_styles
                .push(ParagraphStyle::Quotation(steps, direction));
            self.paragraph_styles.len() - 1
        });
        format!("P{}", index + 1)
    }

    fn ordered_list(
        &mut self,
        attributes: &ListAttributes,
        items: &[Vec<Block>],
    ) -> Result<Doc, FormatError> {
        let name = self.list_style(attributes);
        let start = if attributes.start == 1 {
            String::new()
        } else {
            format!(" text:start-value=\"{}\"", attributes.start)
        };
        let style = if self.starts_tight(items) {
            "List_20_Number_20_Tight"
        } else {
            "List_20_Number"
        };
        let mut parts = Vec::with_capacity(items.len());
        for item in items {
            let mut blocks = Vec::with_capacity(item.len());
            for block in item {
                blocks.push(self.styled_block(style, block)?);
            }
            parts.push(element("text:list-item", "", vcat(blocks)));
        }
        Ok(element(
            "text:list",
            &format!(" text:style-name=\"{name}\"{start}"),
            vcat(parts),
        ))
    }

    fn list_style(&mut self, attributes: &ListAttributes) -> String {
        use ListNumberDelimiter::{DefaultDelim, OneParen, Period, TwoParens};
        use ListNumberStyle::{
            Decimal, DefaultStyle, Example, LowerAlpha, LowerRoman, UpperAlpha, UpperRoman,
        };
        if matches!(attributes.style, Decimal | DefaultStyle)
            && matches!(attributes.delimiter, Period | DefaultDelim)
        {
            return "Numbering_20_1".into();
        }
        let style = match attributes.style {
            DefaultStyle => 0,
            Example => 1,
            Decimal => 2,
            LowerRoman => 3,
            UpperRoman => 4,
            LowerAlpha => 5,
            UpperAlpha => 6,
        };
        let delimiter = match attributes.delimiter {
            DefaultDelim => 0,
            Period => 1,
            OneParen => 2,
            TwoParens => 3,
        };
        let next = self.list_styles.len() + 1;
        let (number, _) = self
            .list_styles
            .entry((style, delimiter))
            .or_insert((next, *attributes));
        format!("Pandoc_5f_Numbering_5f_{number}")
    }

    fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
    ) -> Result<Doc, FormatError> {
        let mut parts = Vec::new();
        for (term, definitions) in items {
            let tight = if self.starts_tight(definitions) {
                "_20_Tight"
            } else {
                ""
            };
            let content = self.inlines(term)?;
            parts.push(self.paragraph(&format!("Definition_20_Term{tight}"), content));
            let outer = std::mem::replace(&mut self.in_definition, true);
            let outer_has_nested_list = self.definition_has_nested_list;
            for definition in definitions {
                self.definition_has_nested_list = false;
                let style = format!("Definition_20_Definition{tight}");
                // Pandoc makes the style first, also if no paragraph uses it.
                self.directed_style(&style);
                parts.push(self.styled_blocks(&style, definition)?);
            }
            self.in_definition = outer;
            self.definition_has_nested_list = outer_has_nested_list;
        }
        Ok(vcat(parts))
    }

    fn numbered(label: &str, sequence: &str, identifier: &str, index: usize, caption: Doc) -> Doc {
        let reference = if identifier.is_empty() {
            format!("ref{sequence}{index}")
        } else {
            escape(identifier)
        };
        cat![
            format!("{label} "),
            format!(
                "<text:sequence text:ref-name=\"{reference}\" text:name=\"{sequence}\" text:formula=\"ooow:{sequence}+1\" style:num-format=\"1\">{}</text:sequence>: ",
                index + 1
            ),
            caption
        ]
    }

    fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        blocks: &[Block],
    ) -> Result<Doc, FormatError> {
        if !caption_has_content(&caption.long) {
            return self.styled_blocks("Figure", blocks);
        }
        let content = self.styled_blocks("FigureWithCaption", blocks)?;
        let mut description = self.inlines(&crate::wiki::blocks_to_inlines(&caption.long))?;
        if self.native_numbering {
            description = Self::numbered(
                self.caption_labels.0,
                "Illustration",
                &attr.identifier,
                self.captioned_figures,
                description,
            );
            self.captioned_figures += 1;
        }
        let caption = self.paragraph("FigureCaption", description);
        Ok(match self.options.markup.figure_caption_position {
            Some(CaptionPosition::Above) => cat![caption, cr(), content],
            _ => cat![content, cr(), caption],
        })
    }

    fn div(&mut self, attr: &Attr, blocks: &[Block]) -> Result<Doc, FormatError> {
        let outer = self.marks.clone();
        self.set_language(attr);
        let outer_direction = self.direction;
        if let Some(direction) = attribute(attr, "dir").and_then(Direction::parse) {
            self.direction = Some(direction);
        }
        let content = match attribute(attr, "custom-style") {
            Some(name) => self.styled_blocks(&encode_style_name(name), blocks),
            None => self.blocks(blocks),
        };
        self.marks = outer;
        self.direction = outer_direction;
        let content = content?;
        Ok(if attr.identifier.is_empty() {
            content
        } else {
            cat![
                format!(
                    "<text:section text:name=\"{}\">",
                    escape_attribute(&self.objects.identifier(&attr.identifier))
                ),
                content,
                "</text:section>"
            ]
        })
    }

    fn set_language(&mut self, attr: &Attr) {
        let Some(tag) = attribute(attr, "lang") else {
            return;
        };
        if let Some(language) = Language::parse(tag) {
            let is_complex = language.is_right_to_left();
            self.marks
                .insert(Mark::Language(language.code, language.country, is_complex));
        }
    }

    fn aligned_style(&mut self, parent: &str, alignment: &'static str) -> String {
        self.paragraph_styles.push(ParagraphStyle::Aligned {
            parent: parent.to_owned(),
            alignment,
        });
        format!("P{}", self.paragraph_styles.len())
    }

    fn cell_style(&mut self, column_style: String, alignment: Alignment) -> String {
        let Some(alignment) = text_alignment(alignment) else {
            return column_style;
        };
        let key = (column_style, alignment);
        if let Some(name) = self.cell_styles.get(&key) {
            return name.clone();
        }
        let name = self.aligned_style(&key.0, alignment);
        self.cell_styles.insert(key, name.clone());
        name
    }

    fn table(&mut self, table: &Table) -> Result<Doc, FormatError> {
        self.tables.push(TableStyle {
            columns: table
                .columns
                .iter()
                .map(|column| column.width.filter(|width| *width != 0.0))
                .collect(),
        });
        let name = format!("Table{}", self.tables.len());
        let mut column_styles = |base: &str| -> Vec<String> {
            table
                .columns
                .iter()
                .map(|column| match text_alignment(column.alignment) {
                    Some(alignment) => self.aligned_style(base, alignment),
                    None => base.to_owned(),
                })
                .collect()
        };
        let styles = ColumnStyles {
            heading: column_styles("Table_20_Heading"),
            contents: column_styles("Table_20_Contents"),
        };
        let caption = if table.caption.long.is_empty() {
            Doc::default()
        } else {
            let mut content = self.inlines(&crate::wiki::blocks_to_inlines(&table.caption.long))?;
            if self.native_numbering {
                content = Self::numbered(
                    self.caption_labels.1,
                    "Table",
                    &table.attr.identifier,
                    self.captioned_tables,
                    content,
                );
                self.captioned_tables += 1;
            }
            self.paragraph("TableCaption", content)
        };
        let mut parts: Vec<Doc> = (0..table.columns.len())
            .map(|index| {
                text(&format!(
                    "<table:table-column table:style-name=\"{name}.{}\" />",
                    column_letters(index)
                ))
            })
            .collect();
        let width = table.columns.len();
        if !table.head.rows.is_empty() {
            let rows = self.rows(
                &table.head.rows,
                &styles,
                width,
                width,
                "TableHeaderRowCell",
            )?;
            parts.push(element("table:table-header-rows", "", rows));
        }
        for body in &table.bodies {
            parts.push(self.rows(
                &body.intermediate_head,
                &styles,
                width,
                width,
                "TableRowCell",
            )?);
            let heads = usize::try_from(body.row_head_columns).unwrap_or(0);
            parts.push(self.rows(&body.body_rows, &styles, heads, width, "TableRowCell")?);
        }
        parts.push(self.rows(&table.foot.rows, &styles, 0, width, "TableRowCell")?);
        let table = element(
            "table:table",
            &format!(" table:name=\"{name}\" table:style-name=\"{name}\""),
            vcat(parts),
        );
        Ok(vcat(match self.options.markup.table_caption_position {
            Some(CaptionPosition::Below) => [table, caption],
            _ => [caption, table],
        }))
    }

    /// Rows in which cells starting before column `heads` are headings.
    fn rows(
        &mut self,
        rows: &[Row],
        styles: &ColumnStyles,
        heads: usize,
        width: usize,
        cell_style: &str,
    ) -> Result<Doc, FormatError> {
        // A table can have millions of cells, too many to keep all their nodes.
        let wrapped = self.options.wrap != WrapMode::None;
        // Stands for the cells that a short row lacks.
        let empty = Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: Vec::new(),
        };
        let grid = crate::xml_doc::grid_rows(rows, width)
            .map_err(|message| FormatError::new("opendocument", message))?;
        let mut parts = Vec::with_capacity(rows.len());
        for (_, placed_cells) in grid {
            let mut cells = Vec::with_capacity(placed_cells.len());
            for (index, placed) in placed_cells.iter().enumerate() {
                let columns = if placed.column < heads {
                    &styles.heading
                } else {
                    &styles.contents
                };
                let base = columns
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "Table_20_Contents".into());
                let cell = placed.cell.unwrap_or(&empty);
                let style = self.cell_style(base, cell.alignment);
                let mut spans = String::new();
                if placed.column_span > 1 {
                    let columns = placed.column_span;
                    let _ = write!(spans, " table:number-columns-spanned=\"{columns}\"");
                }
                if placed.row_span > 1 {
                    let rows = placed.row_span;
                    let _ = write!(spans, " table:number-rows-spanned=\"{rows}\"");
                }
                let content = self.styled_blocks(&style, &cell.blocks)?;
                let cell_element = element(
                    "table:table-cell",
                    &format!(
                        " table:style-name=\"{cell_style}\" office:value-type=\"string\"{spans}"
                    ),
                    content,
                );
                cells.push(cell_element.laid_out(wrapped));
            }
            let row_element = element("table:table-row", "", vcat(cells));
            parts.push(row_element.laid_out(wrapped));
        }
        Ok(vcat(parts))
    }

    fn highlighted(&mut self, attr: &Attr, code: &str) -> Option<Vec<Vec<(TokenKind, String)>>> {
        if matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        ) {
            return None;
        }
        let tokens =
            highlight::tokenize_classes(&self.options.syntax_definition, &attr.classes, code);
        let Some(tokens) = tokens else {
            // Asking for line numbers formats code as source in any language.
            let numbered = crate::highlight::numbers_lines(
                &self.options.syntax_definition,
                &attr.classes,
                code,
            );
            return numbered.then(|| {
                code.split('\n')
                    .map(|line| vec![(TokenKind::Normal, line.to_owned())])
                    .collect()
            });
        };
        let mut lines = vec![Vec::new()];
        for token in tokens {
            for (index, part) in token.text.split('\n').enumerate() {
                if index > 0 {
                    lines.push(Vec::new());
                }
                if let Some(line) = lines.last_mut()
                    && !part.is_empty()
                {
                    line.push((token.kind, part.to_owned()));
                }
            }
        }
        Some(lines)
    }

    fn token_spans(tokens: &[(TokenKind, String)]) -> String {
        tokens
            .iter()
            .map(|(kind, source)| {
                format!(
                    "<text:span text:style-name=\"{}\">{}</text:span>",
                    kind.latex_macro(),
                    escape_spaces(source)
                )
            })
            .collect()
    }

    fn code_block(&mut self, attr: &Attr, code: &str) -> Result<Doc, FormatError> {
        if code.is_empty() {
            return Ok(Doc::default());
        }
        let code = code.strip_suffix('\n').unwrap_or(code);
        const STYLE: &str = "Preformatted_20_Text";
        let lines: Vec<Doc> = match self.highlighted(attr, code) {
            Some(lines) => lines
                .iter()
                .map(|line| paragraph(STYLE, cat![cr(), text(&Self::token_spans(line)), cr()]))
                .collect(),
            None => code
                .split('\n')
                .map(|line| paragraph(STYLE, text(&escape_spaces(line))))
                .collect(),
        };
        Ok(flush(vcat(lines)))
    }

    pub(crate) fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let mut out = Doc::default();
        let is_text =
            |inline: &Inline| matches!(inline, Inline::Str(_) | Inline::Space | Inline::SoftBreak);
        for run in inlines.chunk_by(|left, right| is_text(left) && is_text(right)) {
            if is_text(&run[0]) {
                let mut content = Doc::default();
                for inline in run {
                    match inline {
                        Inline::Str(source) => content.push(text(&escape_spaces(source))),
                        Inline::SoftBreak if self.options.wrap == WrapMode::Preserve => {
                            content.push(cr());
                        }
                        _ => content.push(space()),
                    }
                }
                out.push(self.marked(content));
            } else {
                out.push(self.inline(&run[0])?);
            }
        }
        Ok(out)
    }

    fn marked(&mut self, content: Doc) -> Doc {
        if self.marks.is_empty() {
            return content;
        }
        let style = self.text_style();
        cat![
            format!("<text:span text:style-name=\"{style}\">"),
            content,
            "</text:span>"
        ]
    }

    fn text_style(&mut self) -> String {
        if self.marks.len() == 1 {
            let named = match self.marks.first() {
                Some(Mark::Italic) => Some("Emphasis"),
                Some(Mark::Bold) => Some("Strong_20_Emphasis"),
                Some(Mark::Strikeout) => Some("Strikeout"),
                Some(Mark::Subscript) => Some("Subscript"),
                Some(Mark::Superscript) => Some("Superscript"),
                _ => None,
            };
            if let Some(name) = named {
                return name.into();
            }
        }
        let index = self
            .text_styles
            .iter()
            .position(|style| *style == self.marks)
            .unwrap_or_else(|| {
                self.text_styles.push(self.marks.clone());
                self.text_styles.len() - 1
            });
        format!("T{}", index + 1)
    }

    fn with_mark(&mut self, mark: Mark, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let added = self.marks.insert(mark.clone());
        let content = self.inlines(inlines);
        if added {
            self.marks.remove(&mark);
        }
        content
    }

    fn inline(&mut self, inline: &Inline) -> Result<Doc, FormatError> {
        match inline {
            Inline::Str(_) | Inline::Space | Inline::SoftBreak => {
                self.inlines(std::slice::from_ref(inline))
            }
            Inline::LineBreak => Ok(text("<text:line-break />")),
            Inline::Emph(children) => self.with_mark(Mark::Italic, children),
            Inline::Strong(children) => self.with_mark(Mark::Bold, children),
            Inline::Strikeout(children) => self.with_mark(Mark::Strikeout, children),
            Inline::Subscript(children) => self.with_mark(Mark::Subscript, children),
            Inline::Superscript(children) => self.with_mark(Mark::Superscript, children),
            Inline::SmallCaps(children) => self.with_mark(Mark::SmallCaps, children),
            Inline::Underline(children) => self.with_mark(Mark::Underline, children),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ("‘", "’"),
                    QuoteType::DoubleQuote => ("“", "”"),
                };
                Ok(cat![open, self.inlines(children)?, close])
            }
            Inline::Cite(_, children) => self.inlines(children),
            Inline::Code(attr, source) => {
                let content = match self.highlighted(attr, source) {
                    Some(lines) => lines
                        .iter()
                        .map(|line| Self::token_spans(line))
                        .collect::<Vec<_>>()
                        // Inline code drops line breaks but keeps its original spaces and tabs.
                        .join(""),
                    None => escape_spaces(source),
                };
                Ok(cat![
                    "<text:span text:style-name=\"Source_20_Text\">",
                    text(&content),
                    "</text:span>"
                ])
            }
            Inline::Math(kind, source) => self.math(*kind, source),
            Inline::RawInline(format, source) => {
                Ok(if format.eq_ignore_ascii_case("opendocument") {
                    text(source)
                } else {
                    Doc::default()
                })
            }
            Inline::Link(_, children, target)
                if let Some((element, formats)) = self.cross_reference(&target.url) =>
            {
                let name = escape_attribute(&target.url[1..]);
                let open = |format: &str| {
                    format!(
                        "<text:{element} text:reference-format=\"{format}\" text:ref-name=\"{name}\">"
                    )
                };
                let mut parts = Doc::default();
                if self.xrefs_number {
                    parts.push(format!("{}</text:{element}>", open(formats.0)));
                }
                if self.xrefs_name {
                    if self.xrefs_number {
                        parts.push("<text:s />");
                    }
                    parts.push(open(formats.1));
                    parts.push(self.inlines(children)?);
                    parts.push(format!("</text:{element}>"));
                }
                Ok(parts)
            }
            Inline::Link(_, children, target) => Ok(cat![
                format!(
                    "<text:a xlink:type=\"simple\" xlink:href=\"{}\" office:name=\"{}\"><text:span text:style-name=\"Definition\">",
                    escape_attribute(&self.objects.link_target(&target.url)),
                    escape_attribute(&target.title)
                ),
                self.inlines(children)?,
                "</text:span></text:a>"
            ]),
            Inline::Image(attr, description, target) => {
                match self.objects.picture(attr, target)? {
                    Picture::Frame {
                        attributes,
                        content,
                    } => {
                        self.pictures += 1;
                        Ok(verbatim(format!(
                            "<draw:frame draw:name=\"img{}\" text:anchor-type=\"as-char\"{attributes}>{content}</draw:frame>",
                            self.pictures
                        )))
                    }
                    Picture::Description => self.with_mark(Mark::Italic, description),
                }
            }
            Inline::Note(blocks) => self.note(blocks),
            Inline::Span(attr, children) => self.span(attr, children),
        }
    }

    fn math(&mut self, kind: MathType, source: &str) -> Result<Doc, FormatError> {
        if let Some(formula) = self.objects.formula(kind, source)? {
            return Ok(verbatim(formula));
        }
        match texmath::tex_to_inlines(source) {
            Ok(inlines) => self.inlines(&inlines),
            Err(reason) => {
                self.objects.warn(
                    DiagnosticCode::MathConversionFallback,
                    format!("Could not convert TeX math {source}, rendering as TeX"),
                    Some(reason),
                );
                let mark = match kind {
                    MathType::InlineMath => "$",
                    MathType::DisplayMath => "$$",
                };
                self.inlines(&[Inline::Str(format!("{mark}{source}{mark}"))])
            }
        }
    }

    fn note(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let number = self.notes;
        self.notes += 1;
        let outer = std::mem::take(&mut self.marks);
        let content = self.styled_blocks("Footnote", blocks);
        self.marks = outer;
        Ok(cat![
            format!(
                "<text:note text:id=\"ftn{number}\" text:note-class=\"footnote\"><text:note-citation>{}</text:note-citation><text:note-body>",
                number + 1
            ),
            content?,
            "</text:note-body></text:note>"
        ])
    }

    fn span(&mut self, attr: &Attr, children: &[Inline]) -> Result<Doc, FormatError> {
        let outer = self.marks.clone();
        self.set_language(attr);
        let content = self.inlines(children);
        self.marks = outer;
        let mut content = content?;
        let mut wrap = |style: &str| {
            content = cat![
                format!("<text:span text:style-name=\"{style}\">"),
                std::mem::take(&mut content),
                "</text:span>"
            ];
        };
        if let Some(name) = attribute(attr, "custom-style") {
            wrap(&encode_style_name(name));
        }
        // Only a span with nothing but the class `mark` is highlighted.
        if attr.classes == ["mark"] && attr.identifier.is_empty() && attr.key_values.is_empty() {
            wrap("Highlighted");
        }
        let is_point = content.is_empty();
        Ok(bookmarked(
            &self.objects.identifier(&attr.identifier),
            content,
            is_point,
        ))
    }

    /// The `style:style` and `text:list-style` elements for everything written
    /// so far, each on lines of its own.
    pub(crate) fn automatic_styles(&self) -> String {
        let mut out = String::new();
        for (index, marks) in self.text_styles.iter().enumerate() {
            let _ = writeln!(
                out,
                "    <style:style style:name=\"T{}\" style:family=\"text\"><style:text-properties{} /></style:style>",
                index + 1,
                text_properties(marks)
            );
        }
        for (name, extra) in [
            (
                "fr2",
                " style:horizontal-pos=\"center\" style:horizontal-rel=\"paragraph-content\" style:wrap=\"none\"",
            ),
            ("fr1", ""),
        ] {
            let _ = writeln!(
                out,
                "    <style:style style:name=\"{name}\" style:family=\"graphic\" style:parent-style-name=\"Formula\"><style:graphic-properties style:vertical-pos=\"middle\" style:vertical-rel=\"text\"{extra} /></style:style>"
            );
        }
        for (index, style) in self.paragraph_styles.iter().enumerate() {
            let (parent, properties) = match style {
                ParagraphStyle::Quotation(level, direction) => (
                    "Quotations",
                    format!(
                        "fo:margin-left=\"{:?}in\" fo:margin-right=\"0in\" fo:text-indent=\"0in\" style:auto-text-indent=\"false\"{}",
                        *level as f64 / 2.0,
                        direction
                            .map(|direction| format!(" {}", direction.properties()))
                            .unwrap_or_default()
                    ),
                ),
                ParagraphStyle::Directed { parent, direction } => {
                    (parent.as_str(), direction.properties().to_owned())
                }
                ParagraphStyle::Aligned { parent, alignment } => (
                    parent.as_str(),
                    format!("fo:text-align=\"{alignment}\" style:justify-single-word=\"false\""),
                ),
            };
            let _ = writeln!(
                out,
                "    <style:style style:name=\"P{}\" style:family=\"paragraph\" style:parent-style-name=\"{parent}\">\n      <style:paragraph-properties {properties} />\n    </style:style>",
                index + 1
            );
        }
        if !self.tables.is_empty() {
            for name in ["TableHeaderRowCell", "TableRowCell"] {
                let _ = writeln!(
                    out,
                    "    <style:style style:name=\"{name}\" style:family=\"table-cell\">\n      <style:table-cell-properties fo:border=\"none\" />\n    </style:style>"
                );
            }
        }
        for (index, table) in self.tables.iter().enumerate() {
            table.write(index + 1, &mut out);
        }
        for (number, attributes) in self.list_styles.values() {
            write_list_style(*number, attributes, &mut out);
        }
        out
    }
}

impl TableStyle {
    fn write(&self, number: usize, out: &mut String) {
        let total: f64 = self.columns.iter().flatten().sum();
        let width = if total <= 1.0 && self.columns.iter().any(Option::is_some) {
            let percentage = (total * 100.0).round_ties_even();
            format!(" style:rel-width=\"{percentage}%\"")
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "    <style:style style:name=\"Table{number}\" style:family=\"table\">\n      <style:table-properties table:align=\"center\"{width} />\n    </style:style>"
        );
        for (index, column) in self.columns.iter().enumerate() {
            let name = format!("Table{number}.{}", column_letters(index));
            let _ = match column {
                None => writeln!(
                    out,
                    "    <style:style style:name=\"{name}\" style:family=\"table-column\" />"
                ),
                Some(width) => writeln!(
                    out,
                    "    <style:style style:name=\"{name}\" style:family=\"table-column\">\n      <style:table-column-properties style:rel-column-width=\"{}*\" />\n    </style:style>",
                    (width * 65535.0).floor()
                ),
            };
        }
    }
}

fn write_list_style(number: usize, attributes: &ListAttributes, out: &mut String) {
    let format = match attributes.style {
        ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal | ListNumberStyle::Example => "1",
        ListNumberStyle::LowerRoman => "i",
        ListNumberStyle::UpperRoman => "I",
        ListNumberStyle::LowerAlpha => "a",
        ListNumberStyle::UpperAlpha => "A",
    };
    let affixes = match attributes.delimiter {
        ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => {
            " style:num-suffix=\".\""
        }
        ListNumberDelimiter::OneParen => " style:num-suffix=\")\"",
        ListNumberDelimiter::TwoParens => " style:num-prefix=\"(\" style:num-suffix=\")\"",
    };
    let _ = writeln!(
        out,
        "    <text:list-style style:name=\"Pandoc_5f_Numbering_5f_{number}\">"
    );
    for level in 1..=10 {
        let _ = writeln!(
            out,
            "      <text:list-level-style-number text:level=\"{level}\" text:style-name=\"Numbering_20_Symbols\" style:num-format=\"{format}\"{affixes}>\n        <style:list-level-properties text:space-before=\"{:.4}in\" text:min-label-width=\"0.1965in\" text:min-label-distance=\"0.1in\" />\n      </text:list-level-style-number>",
            f64::from(level - 1) * 0.1972
        );
    }
    out.push_str("    </text:list-style>\n");
}

fn text_properties(marks: &BTreeSet<Mark>) -> String {
    let mut properties = BTreeMap::new();
    for mark in marks {
        let entries: &[(&str, &str)] = match mark {
            Mark::Italic => &[
                ("fo:font-style", "italic"),
                ("style:font-style-asian", "italic"),
                ("style:font-style-complex", "italic"),
            ],
            Mark::Bold => &[
                ("fo:font-weight", "bold"),
                ("style:font-weight-asian", "bold"),
                ("style:font-weight-complex", "bold"),
            ],
            Mark::Strikeout => &[("style:text-line-through-style", "solid")],
            Mark::Subscript => &[("style:text-position", "sub 58%")],
            Mark::Superscript => &[("style:text-position", "super 58%")],
            Mark::SmallCaps => &[("fo:font-variant", "small-caps")],
            Mark::Underline => &[
                ("style:text-underline-color", "font-color"),
                ("style:text-underline-style", "solid"),
                ("style:text-underline-width", "auto"),
            ],
            Mark::Language(language, country, is_complex) => {
                let (language_name, country_name) = if *is_complex {
                    ("style:language-complex", "style:country-complex")
                } else {
                    ("fo:language", "fo:country")
                };
                properties.insert(language_name, language.clone());
                if let Some(country) = country {
                    properties.insert(country_name, country.clone());
                }
                &[]
            }
        };
        for (name, value) in entries {
            properties.insert(name, (*value).to_owned());
        }
    }
    properties
        .iter()
        .map(|(name, value)| format!(" {name}=\"{}\"", escape_attribute(value)))
        .collect()
}

fn text_alignment(alignment: Alignment) -> Option<&'static str> {
    match alignment {
        Alignment::Center => Some("center"),
        Alignment::Right => Some("end"),
        Alignment::Left | Alignment::Default => None,
    }
}

fn bookmarked(identifier: &str, content: Doc, is_point: bool) -> Doc {
    if identifier.is_empty() {
        return content;
    }
    let name = escape_attribute(identifier);
    if is_point {
        return text(&format!("<text:bookmark text:name=\"{name}\" />"));
    }
    cat![
        format!("<text:bookmark-start text:name=\"{name}\" />"),
        content,
        format!("<text:bookmark-end text:name=\"{name}\" />")
    ]
}

/// Spreadsheet-style column names: A to Z, then AA and so on.
fn column_letters(index: usize) -> String {
    let mut letters = Vec::new();
    let mut remaining = index + 1;
    while remaining > 0 {
        remaining -= 1;
        letters.push(char::from(b'A' + (remaining % 26) as u8));
        remaining /= 26;
    }
    letters.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_tags_are_read_as_far_as_they_are_valid() {
        for (given, tag, code, country) in [
            ("de", "de", "de", None),
            ("zh_HANT_tw", "zh-Hant-TW", "zh", Some("TW")),
            ("zh-YUE-hk", "zh-yue-HK", "zh-yue", Some("HK")),
            ("de-1901-AT", "de-1901", "de", None),
            ("de-AT-x-CH-D", "de-AT-x-CH-d", "de", Some("AT")),
            ("de-x-CH", "de-x-CH", "de", None),
            ("es-419", "es-419", "es", Some("419")),
            ("de-AT!", "de", "de", None),
            ("de-é", "de", "de", None),
            ("de-AT foo", "de-AT", "de", Some("AT")),
        ] {
            let language = Language::parse(given).unwrap();
            assert_eq!(language.tag, tag, "{given}");
            assert_eq!(language.code, code, "{given}");
            assert_eq!(language.country.as_deref(), country, "{given}");
        }
        for given in ["", "a-b", "de!", " de", "i-klingon", "abcdefghi"] {
            assert_eq!(Language::parse(given), None, "{given}");
        }
    }
}
