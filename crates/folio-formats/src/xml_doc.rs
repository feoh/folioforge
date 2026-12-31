//! Document layout and structure shared by the XML writers.
//!
//! [`XmlDoc`] collects markup as layout tokens and fills lines when rendered,
//! so markup itself never breaks and only spaces of the source text do.

use crate::layout::blocks::escape_uri;
use crate::layout::{Doc, Node};
use crate::registry::{FormatOptions, MathMethod, TopLevelDivision};
use crate::writer::WrapMode;
use crate::xml_tree::Inlines;
use folio_core::model::{
    Alignment, Attr, Block, Cell, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    MathType, MetaValue, QuoteType, Row, Table, TableBody, Target,
};
use std::collections::{HashSet, VecDeque};
use unicode_width::UnicodeWidthStr;

/// Attributes in output order.
pub(crate) type Attributes = Vec<(String, String)>;

/// Deepest nesting of container sections.
const MAX_SECTION_DEPTH: usize = 512;

/// Most cells a table may have after short rows are filled up.
const MAX_GRID_CELLS: usize = 4_000_000;

/// Columns that text takes on a line. Tabs and other control characters take
/// none, as in Pandoc.
fn columns(text: &str) -> usize {
    text.split(char::is_control)
        .map(UnicodeWidthStr::width)
        .sum()
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// So many more bytes of the text.
    Text(usize),
    /// A place where a line may break; otherwise one space.
    Space,
    /// Start a new line unless already at the start of one.
    FreshLine,
    Newline,
    Indent,
    Dedent,
    /// Lines between these markers start at the left margin.
    FlushStart,
    FlushEnd,
}

#[derive(Clone)]
pub(crate) struct XmlDoc {
    /// The characters of all tokens. A large table has millions of tags, too
    /// many for a string each.
    text: String,
    tokens: Vec<Token>,
    columns: Option<usize>,
    preserve_breaks: bool,
    unwrapped: usize,
}

impl XmlDoc {
    pub(crate) fn new(options: &FormatOptions) -> Self {
        Self {
            text: String::new(),
            tokens: Vec::new(),
            columns: (options.wrap == WrapMode::Auto).then_some(options.columns),
            preserve_breaks: options.wrap == WrapMode::Preserve,
            unwrapped: 0,
        }
    }

    /// Verbatim markup; line breaks in it stay.
    pub(crate) fn raw(&mut self, markup: &str) {
        let mut lines = markup.split('\n');
        if let Some(first) = lines.next() {
            self.push_text(first);
        }
        for line in lines {
            self.tokens.push(Token::Newline);
            self.push_text(line);
        }
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        if let Some(Token::Text(length)) = self.tokens.last_mut() {
            *length += text.len();
        } else {
            self.tokens.push(Token::Text(text.len()));
        }
    }

    pub(crate) fn text(&mut self, text: &str) {
        self.raw(&escape(text));
    }

    pub(crate) fn space(&mut self) {
        if self.unwrapped > 0 {
            self.push_text(" ");
        } else {
            self.tokens.push(Token::Space);
        }
    }

    /// A line break of the source text that has no meaning in the output.
    pub(crate) fn soft_break(&mut self) {
        if self.preserve_breaks {
            self.fresh_line();
        } else {
            self.space();
        }
    }

    pub(crate) fn newline(&mut self) {
        self.tokens.push(Token::Newline);
    }

    pub(crate) fn fresh_line(&mut self) {
        self.tokens.push(Token::FreshLine);
    }

    pub(crate) fn open(&mut self, tag: &str, attributes: &[(String, String)]) {
        let markup = start_tag(tag, attributes);
        self.raw(&format!("{markup}>"));
    }

    pub(crate) fn close(&mut self, tag: &str) {
        self.push_text(&format!("</{tag}>"));
    }

    pub(crate) fn empty(&mut self, tag: &str, attributes: &[(String, String)]) {
        let markup = start_tag(tag, attributes);
        self.raw(&format!("{markup} />"));
    }

    /// An element that holds only text.
    pub(crate) fn element_text(&mut self, tag: &str, attributes: &[(String, String)], text: &str) {
        self.open(tag, attributes);
        self.text(text);
        self.close(tag);
    }

    /// Open an element whose content is indented on its own lines.
    pub(crate) fn open_block(&mut self, tag: &str, attributes: &[(String, String)]) {
        self.open(tag, attributes);
        self.tokens.push(Token::Indent);
        self.fresh_line();
    }

    pub(crate) fn close_block(&mut self, tag: &str) {
        self.fresh_line();
        self.tokens.push(Token::Dedent);
        self.close(tag);
    }

    pub(crate) fn flush_start(&mut self) {
        self.tokens.push(Token::FlushStart);
    }

    pub(crate) fn flush_end(&mut self) {
        self.tokens.push(Token::FlushEnd);
    }

    /// Text whose lines start at the left margin. Of several final line ends
    /// one is lost, as in Pandoc's output.
    pub(crate) fn verbatim(&mut self, markup: &str) {
        let markup = match markup.strip_suffix('\n') {
            Some(shorter) if shorter.ends_with('\n') => shorter,
            _ => markup,
        };
        self.flush_start();
        self.raw(markup);
        self.flush_end();
    }

    pub(crate) fn unwrapped_start(&mut self) {
        self.unwrapped += 1;
    }

    pub(crate) fn unwrapped_end(&mut self) {
        self.unwrapped -= 1;
    }

    /// An empty document with the same layout settings.
    pub(crate) fn nested(&self) -> Self {
        Self {
            text: String::new(),
            tokens: Vec::new(),
            ..*self
        }
    }

    /// Add another document without its outer line starts.
    pub(crate) fn append(&mut self, other: Self) {
        let is_edge = |token: &Token| matches!(token, Token::FreshLine);
        let end = other
            .tokens
            .iter()
            .rposition(|token| !is_edge(token))
            .map_or(0, |last| last + 1);
        self.text.push_str(&other.text);
        self.tokens.extend(
            other
                .tokens
                .into_iter()
                .take(end)
                .skip_while(|token| is_edge(token)),
        );
    }

    pub(crate) fn token_count(&self) -> usize {
        self.tokens.len()
    }

    /// The same markup as a layout document, to be placed in others.
    pub(crate) fn into_doc(self) -> Doc {
        type Close = fn(Doc) -> Node;
        let mut closed: Vec<(Close, Doc)> = Vec::new();
        let mut current = Doc::default();
        let mut flush_depth: usize = 0;
        let mut tokens = self.tokens;
        let mut rest = self.text.as_str();
        while tokens.last() == Some(&Token::FreshLine) {
            tokens.pop();
        }
        let mut tokens = tokens
            .into_iter()
            .skip_while(|token| *token == Token::FreshLine)
            .peekable();
        while let Some(token) = tokens.next() {
            match token {
                Token::Text(length) => {
                    let (text, after) = rest.split_at(length);
                    rest = after;
                    current.push(Node::Text(text.to_owned()));
                }
                Token::Space => current.push(Node::Space),
                Token::FreshLine => current.push(Node::Cr),
                Token::Newline if flush_depth > 0 => {
                    current.push(Node::Lines("\n".into()));
                }
                Token::Newline => current.push(Node::NewLine),
                Token::Indent => {
                    // A break beside nested content belongs to the text around
                    // it, which ends there when lines are filled.
                    // Inside, it would swallow a space that starts the content.
                    if tokens.next_if_eq(&Token::FreshLine).is_some() {
                        current.push(Node::Cr);
                    }
                    closed.push((
                        |doc| Node::Prefixed("  ".into(), doc),
                        std::mem::take(&mut current),
                    ));
                }
                Token::FlushStart => {
                    flush_depth += 1;
                    closed.push((Node::Flush, std::mem::take(&mut current)));
                }
                Token::Dedent => {
                    if let Some((close, outer)) = closed.pop() {
                        let inner = std::mem::replace(&mut current, outer);
                        let ends_line = inner.nodes().last() == Some(&Node::Cr);
                        current.push(close(inner));
                        if ends_line {
                            current.push(Node::Cr);
                        }
                    }
                }
                Token::FlushEnd => {
                    flush_depth = flush_depth.saturating_sub(1);
                    if let Some((close, outer)) = closed.pop() {
                        let inner = std::mem::replace(&mut current, outer);
                        let ends_line = inner.nodes().last() == Some(&Node::Cr);
                        current.push(close(inner));
                        if ends_line {
                            current.push(Node::Cr);
                        }
                    }
                }
            }
        }
        while let Some((close, outer)) = closed.pop() {
            let inner = std::mem::replace(&mut current, outer);
            current.push(close(inner));
        }
        current
    }

    /// Lay out the document with exactly one final newline.
    pub(crate) fn render(&self) -> String {
        let mut output = String::new();
        let mut column = 0usize;
        let mut indent = 0usize;
        let mut flush = 0usize;
        let mut index = 0;
        // Whether the line was started by a line end of the text itself.
        let mut after_newline = false;
        let mut line_has_text = false;
        let mut rest = self.text.as_str();
        while let Some(token) = self.tokens.get(index) {
            index += 1;
            match token {
                Token::Text(length) => {
                    let (text, after) = rest.split_at(*length);
                    rest = after;
                    if column == 0 && flush == 0 {
                        output.extend(std::iter::repeat_n(' ', indent));
                        column = indent;
                    }
                    output.push_str(text);
                    column += columns(text);
                    after_newline = false;
                    // Text of no width also has a space after it.
                    line_has_text |= crate::layout::holds_line(text);
                }
                Token::Space => {
                    let next = self.tokens[index..].iter().find(|token| {
                        !matches!(
                            token,
                            Token::Space
                                | Token::Indent
                                | Token::Dedent
                                | Token::FlushStart
                                | Token::FlushEnd
                        )
                    });
                    if matches!(next, None | Some(Token::FreshLine | Token::Newline)) {
                        continue;
                    }
                    if matches!(self.tokens.get(index), Some(Token::Space)) {
                        continue;
                    }
                    if column == 0 && !line_has_text {
                        // A space that starts a line is dropped, but it still
                        // breaks the line before a word that is too wide.
                        if !after_newline
                            && self.columns.is_some_and(|columns| {
                                1 + self.width_to_break(index, rest) > columns
                            })
                        {
                            output.push('\n');
                        }
                        continue;
                    }
                    if self.columns.is_some_and(|columns| {
                        column + 1 + self.width_to_break(index, rest) > columns
                    }) {
                        output.push('\n');
                        column = 0;
                        line_has_text = false;
                    } else {
                        output.push(' ');
                        column += 1;
                    }
                }
                Token::FreshLine => {
                    if column > 0 {
                        output.push('\n');
                        column = 0;
                        line_has_text = false;
                    }
                }
                // Of the line ends that end nested content, one is lost.
                Token::Newline if self.ends_content(index) => {}
                Token::Newline => {
                    output.push('\n');
                    column = 0;
                    line_has_text = false;
                    after_newline = true;
                }
                Token::Indent => indent += 2,
                Token::Dedent => indent = indent.saturating_sub(2),
                Token::FlushStart => flush += 1,
                Token::FlushEnd => flush = flush.saturating_sub(1),
            }
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        output
    }

    /// Whether nothing but line starts follows before the nested content or the
    /// document ends.
    fn ends_content(&self, from: usize) -> bool {
        let next = self.tokens[from..]
            .iter()
            .find(|token| !matches!(token, Token::FreshLine));
        matches!(next, None | Some(Token::Dedent))
    }

    /// Width of the tokens after `from`, whose text `rest` starts with.
    fn width_to_break(&self, from: usize, mut rest: &str) -> usize {
        self.tokens[from..]
            .iter()
            .take_while(|token| !matches!(token, Token::Space | Token::FreshLine | Token::Newline))
            .map(|token| match token {
                Token::Text(length) => {
                    let (text, after) = rest.split_at(*length);
                    rest = after;
                    columns(text)
                }
                _ => 0,
            })
            .sum()
    }
}

fn start_tag(tag: &str, attributes: &[(String, String)]) -> String {
    let mut markup = format!("<{tag}");
    for (name, value) in attributes {
        markup.push(' ');
        markup.push_str(name);
        markup.push_str("=\"");
        markup.push_str(&escape_attribute(value));
        markup.push('"');
    }
    markup
}

/// Escape text or an attribute value, dropping characters XML 1.0 forbids.
pub(crate) fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\u{9}'
            | '\u{a}'
            | '\u{d}'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => output.push(character),
            _ => {}
        }
    }
    output
}

/// Escape an attribute value, in which a reader turns line ends into spaces.
pub(crate) fn escape_attribute(value: &str) -> String {
    escape(value).replace('\n', "&#10;")
}

pub(crate) fn attribute(name: &str, value: impl Into<String>) -> (String, String) {
    (name.to_owned(), value.into())
}

/// The address of an image. One that points into the document names an
/// identifier, which is written as [`xml_id`] writes it.
pub(crate) fn image_address(url: &str) -> String {
    match url.strip_prefix('#') {
        Some(fragment) => format!("#{}", xml_id(fragment)),
        None => url.to_owned(),
    }
}

/// An identifier in a form that XML accepts at its start.
pub(crate) fn xml_id(identifier: &str) -> String {
    if identifier.chars().next().is_none_or(char::is_alphabetic) {
        identifier.to_owned()
    } else {
        format!("id_{identifier}")
    }
}

/// Whether math is written as MathML, which the templates have to know.
pub(crate) fn uses_mathml(options: &FormatOptions) -> bool {
    matches!(options.math_method, None | Some(MathMethod::MathML))
}

pub(crate) fn key_value<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Language of a code block or code span: a class that is the full name of a
/// language is kept as written, and a file extension, alone or at the end of a
/// file name, becomes the name of its language. A short name such as `php`
/// counts for neither, although code of that class is highlighted.
pub(crate) fn code_language(
    attr: &Attr,
    definitions: &[crate::highlight::CustomSyntaxDefinition],
) -> Option<String> {
    use crate::highlight::{file_name_language, reference_language, short_name_language};
    attr.classes.iter().find_map(|class| {
        let defined = definitions
            .iter()
            .find_map(|definition| definition.name_for_class(class));
        if defined.is_some() {
            return defined;
        }
        let is_full_name = !class.eq_ignore_ascii_case("php")
            && reference_language(class)
                // Of the names in this table, only those with a space are full.
                .or_else(|| short_name_language(class).filter(|_| class.contains(' ')))
                .is_some_and(|language| language.eq_ignore_ascii_case(class));
        if is_full_name {
            Some(class.clone())
        } else if class.contains('.') {
            file_name_language(class).map(str::to_owned)
        } else {
            // Only the extension of a file name is taken as it is spelled.
            file_name_language(&class.to_ascii_lowercase()).map(str::to_owned)
        }
    })
}

/// The content of a MathML `math` element with the `mml:` prefix on elements,
/// or the reason why the TeX source has no conversion. DocBook output has the
/// prefix on attributes as well.
pub(crate) fn prefixed_mathml(
    source: &str,
    kind: MathType,
    prefix_attributes: bool,
) -> Result<String, String> {
    let mathml = crate::texmath::tex_to_mathml(source, kind)?;
    with_mathml_prefix(&mathml, prefix_attributes).ok_or_else(|| "malformed MathML".to_owned())
}

fn with_mathml_prefix(mathml: &str, prefix_attributes: bool) -> Option<String> {
    let (_, content) = mathml.split_once('>')?;
    let mut rest = content.strip_suffix("</math>")?;
    let mut output = String::with_capacity(rest.len() * 2);
    // `<` only starts tags, since text is escaped.
    while let Some(start) = rest.find('<') {
        let (text, markup) = rest.split_at(start);
        let end = markup.find('>')? + 1;
        let (tag, after) = markup.split_at(end);
        output.push_str(&text.replace('\u{2061}', "&#8289;"));
        let (bracket, name) = match tag.strip_prefix("</") {
            Some(name) => ("</mml:", name),
            None => ("<mml:", &tag[1..]),
        };
        output.push_str(bracket);
        if prefix_attributes {
            let mut quoted = false;
            for character in name.chars() {
                output.push(character);
                match character {
                    '"' => quoted = !quoted,
                    ' ' if !quoted => output.push_str("mml:"),
                    _ => {}
                }
            }
        } else {
            output.push_str(name);
        }
        rest = after;
    }
    output.push_str(rest);
    Some(output)
}

/// The address of a `mailto:` link, and whether the label is that address
/// before percent-encoding.
pub(crate) fn email_link<'a>(label: &[Inline], url: &'a str) -> Option<(&'a str, bool)> {
    let address = url.strip_prefix("mailto:")?;
    let labelled = matches!(label, [Inline::Str(text)] if escape_uri(text) == address);
    Some((address, labelled))
}

/// An image dimension in its canonical spelling.
pub(crate) fn dimension(attr: &Attr, name: &str) -> Option<String> {
    let (number, unit) = parse_dimension(key_value(attr, name)?)?;
    Some(match unit {
        "" | "px" => format!("{}px", number.trunc()),
        "%" => format!("{}%", haskell_double(number)),
        _ => format!("{}{unit}", short_decimal(number)),
    })
}

/// Split a dimension into its number and unit; no unit means pixels.
pub(crate) fn parse_dimension(value: &str) -> Option<(f64, &str)> {
    let end = value
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(end);
    let (whole, fraction) = number.split_once('.').unwrap_or((number, "0"));
    if whole.is_empty() || fraction.is_empty() || fraction.contains('.') {
        return None;
    }
    let number: f64 = number.parse().ok()?;
    let unit = unit.trim_start();
    matches!(
        unit,
        "" | "px" | "%" | "cm" | "mm" | "in" | "inch" | "em" | "pt" | "pc"
    )
    .then_some((number, if unit == "inch" { "in" } else { unit }))
}

/// At most five decimals, without trailing zeros.
pub(crate) fn short_decimal(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number == f64::INFINITY {
        return "Infinity".to_owned();
    }
    if number == f64::NEG_INFINITY {
        return "-Infinity".to_owned();
    }
    let text = format!("{number:.5}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The shortest spelling of a double in Haskell's notation.
pub(crate) fn haskell_double(number: f64) -> String {
    if number == 0.0 || (0.1..1e7).contains(&number.abs()) {
        return format!("{number:?}");
    }
    let text = format!("{number:e}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if !mantissa.contains('.') => {
            format!("{mantissa}.0e{exponent}")
        }
        _ => text,
    }
}

/// Text without markup, on one line; quotation marks are kept.
pub(crate) fn text_of(inlines: &[Inline]) -> String {
    fn collect(inlines: &[Inline], output: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                    output.push_str(text);
                }
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
                Inline::Quoted(kind, children) => {
                    let (open, close) = quotation_marks(*kind);
                    output.push(open);
                    collect(children, output);
                    output.push(close);
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Cite(_, children)
                | Inline::Link(_, children, _)
                | Inline::Image(_, children, _)
                | Inline::Span(_, children) => collect(children, output),
                Inline::RawInline(format, source)
                    if format == "html" && source.starts_with("<br") =>
                {
                    output.push(' ');
                }
                Inline::Note(_) | Inline::RawInline(..) => {}
            }
        }
    }
    let mut output = String::new();
    collect(inlines, &mut output);
    output
}

pub(crate) fn quotation_marks(kind: QuoteType) -> (char, char) {
    match kind {
        QuoteType::DoubleQuote => ('“', '”'),
        QuoteType::SingleQuote => ('‘', '’'),
    }
}

/// The inlines of several blocks with a line break between blocks.
pub(crate) fn blocks_to_inlines(blocks: &[Block]) -> Vec<Inline> {
    let mut output = Inlines::default();
    collect_inlines(blocks, &mut output);
    output.0
}

fn collect_inlines(blocks: &[Block], output: &mut Inlines) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            output.push(Inline::LineBreak);
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                output.extend(inlines.clone());
            }
            Block::LineBlock(lines) => output.extend(lines.join(&Inline::LineBreak)),
            Block::CodeBlock(attr, text) => output.push(Inline::Code(attr.clone(), text.clone())),
            Block::RawBlock(format, text) => {
                output.push(Inline::RawInline(format.clone(), text.clone()));
            }
            Block::BlockQuote(children)
            | Block::Div(_, children)
            | Block::Figure(_, _, children) => collect_inlines(children, output),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    collect_inlines(item, output);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    output.extend(term.clone());
                    output.extend(vec![Inline::Str(":".into()), Inline::Space]);
                    for definition in definitions {
                        collect_inlines(definition, output);
                    }
                }
            }
            Block::Table(table) => {
                for (index, row) in table_rows(table).enumerate() {
                    if index > 0 {
                        output.push(Inline::LineBreak);
                    }
                    for cell in &row.cells {
                        collect_inlines(&cell.blocks, output);
                    }
                }
            }
            Block::HorizontalRule => {}
        }
    }
}

/// Number of a list item with its punctuation. Letters start over after `z`,
/// and numbers that Roman numerals cannot write become a question mark.
pub(crate) fn list_marker(attributes: &ListAttributes, index: usize) -> String {
    let number = attributes
        .start
        .saturating_add(i64::try_from(index).unwrap_or(i64::MAX));
    let letter = |first: u8| {
        let place = attributes.start.max(1) - 1 + i64::try_from(index).unwrap_or(0);
        let offset = u8::try_from(place % 26).unwrap_or(0);
        char::from(first + offset).to_string()
    };
    let label = match attributes.style {
        ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal | ListNumberStyle::Example => {
            number.to_string()
        }
        ListNumberStyle::LowerAlpha => letter(b'a'),
        ListNumberStyle::UpperAlpha => letter(b'A'),
        ListNumberStyle::LowerRoman => roman(number).to_lowercase(),
        ListNumberStyle::UpperRoman => roman(number),
    };
    match attributes.delimiter {
        ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => format!("{label}."),
        ListNumberDelimiter::OneParen => format!("{label})"),
        ListNumberDelimiter::TwoParens => format!("({label})"),
    }
}

fn roman(mut number: i64) -> String {
    if !(0..4000).contains(&number) {
        return "?".into();
    }
    let mut output = String::new();
    for (value, digits) in [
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
            output.push_str(digits);
            number -= value;
        }
    }
    output
}

pub(crate) fn table_rows(table: &Table) -> impl Iterator<Item = &Row> {
    table
        .head
        .rows
        .iter()
        .chain(
            table
                .bodies
                .iter()
                .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
        )
        .chain(&table.foot.rows)
}

/// Turn headings into nested containers.
///
/// A section becomes a `Div` whose first block is its heading; no other `Div`
/// in the result starts with a heading. An existing `Div` that holds just one
/// section takes that section's place and keeps its own identifier.
pub(crate) fn sections(blocks: &[Block]) -> Result<Vec<Block>, String> {
    into_sections(blocks.to_vec())
}

/// Like [`sections`], but without a copy of the blocks.
pub(crate) fn into_sections(blocks: Vec<Block>) -> Result<Vec<Block>, String> {
    collect_sections(&mut blocks.into(), None, 0)
}

/// A section's own attributes, then the level, attributes and text of its
/// heading, then its content.
type SectionParts<'a> = (&'a Attr, i64, &'a Attr, &'a [Inline], &'a [Block]);

/// The parts of a section made by [`sections`].
pub(crate) fn section_parts(block: &Block) -> Option<SectionParts<'_>> {
    let Block::Div(section, children) = block else {
        return None;
    };
    // A division that only happens to start with a heading is not one.
    if section
        .classes
        .first()
        .is_none_or(|class| class != "section")
    {
        return None;
    }
    let (Block::Header(level, attr, title), content) = children.split_first()? else {
        return None;
    };
    Some((section, *level, attr, title, content))
}

fn collect_sections(
    blocks: &mut VecDeque<Block>,
    inside: Option<i64>,
    depth: usize,
) -> Result<Vec<Block>, String> {
    if depth > MAX_SECTION_DEPTH {
        return Err(format!(
            "section nesting exceeds {MAX_SECTION_DEPTH} levels"
        ));
    }
    let mut output = Vec::new();
    while let Some(block) = blocks.pop_front() {
        if inside.is_some_and(|level| ends_section(&block, level)) {
            blocks.push_front(block);
            break;
        }
        match block {
            Block::Header(level, attr, title) => {
                let mut section = attr.clone();
                section.classes.insert(0, "section".into());
                let attr = Attr {
                    identifier: String::new(),
                    ..attr
                };
                let mut content = vec![Block::Header(level, attr, title)];
                content.append(&mut collect_sections(blocks, Some(level), depth + 1)?);
                output.push(Block::Div(section, content));
            }
            Block::Div(attr, children) => {
                let becomes_section = is_single_section(&children)
                    && !attr.classes.iter().any(|class| {
                        matches!(class.as_str(), "cell" | "column" | "columns" | "fragment")
                    });
                let mut children = collect_sections(&mut children.into(), None, depth + 1)?;
                if becomes_section && let Some(Block::Div(section, _)) = children.first_mut() {
                    if !attr.identifier.is_empty() {
                        section.identifier = attr.identifier;
                    }
                    for class in attr.classes {
                        if !section.classes.contains(&class) {
                            section.classes.push(class);
                        }
                    }
                    add_division_values(&mut section.key_values, attr.key_values);
                    output.append(&mut children);
                } else {
                    output.push(Block::Div(attr, children));
                }
            }
            other => output.push(other),
        }
    }
    Ok(output)
}

/// Put the attributes of a division before those of the heading whose section
/// it becomes. The heading's win, and of two with one name the last does.
fn add_division_values(heading: &mut Attributes, mut division: Attributes) {
    let mut names = heading
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<HashSet<_>>();
    division.reverse();
    division.retain(|(name, _)| names.insert(name.clone()));
    division.reverse();
    division.append(heading);
    *heading = division;
}

fn is_single_section(blocks: &[Block]) -> bool {
    let Some((Block::Header(level, _, _), rest)) = blocks.split_first() else {
        return false;
    };
    !rest.iter().any(|block| ends_section(block, *level))
}

/// Whether `block` starts a section at `level` or shallower.
fn ends_section(mut block: &Block, level: i64) -> bool {
    loop {
        match block {
            Block::Header(other, _, _) => return *other <= level,
            Block::Div(_, children) => match children.first() {
                Some(first) => block = first,
                None => return false,
            },
            _ => return false,
        }
    }
}

/// The level of the shallowest heading anywhere in the blocks.
pub(crate) fn shallowest_heading(blocks: &[Block]) -> i64 {
    let mut shallowest = i64::MAX;
    visit_blocks(blocks, &mut |block| {
        if let Block::Header(level, _, _) = block {
            shallowest = shallowest.min(*level);
        }
    });
    if shallowest == i64::MAX {
        1
    } else {
        shallowest
    }
}

/// Like [`into_sections`], with levels that count from the shallowest heading
/// and the top-level division. Sections inside lists, quotations and tables
/// keep their own level.
pub(crate) fn numbered_sections(
    blocks: Vec<Block>,
    division: TopLevelDivision,
) -> Result<Vec<Block>, String> {
    fn renumber(blocks: &mut [Block], shallowest: i64, division: TopLevelDivision) {
        for block in blocks {
            match block {
                Block::Header(level, _, _) => {
                    *level = division.depth(level.saturating_sub(shallowest).saturating_add(1));
                }
                Block::Div(_, children) => renumber(children, shallowest, division),
                _ => {}
            }
        }
    }
    let shallowest = shallowest_heading(&blocks);
    let mut sections = into_sections(blocks)?;
    renumber(&mut sections, shallowest, division);
    Ok(sections)
}

/// Visit every block, including those in notes, captions and table cells.
pub(crate) fn visit_blocks<'a>(blocks: &'a [Block], visit: &mut dyn FnMut(&'a Block)) {
    walk_blocks(blocks, visit, &mut |_| {});
}

/// Visit the target of every image.
pub(crate) fn visit_images<'a>(blocks: &'a [Block], visit: &mut dyn FnMut(&'a Target)) {
    walk_blocks(blocks, &mut |_| {}, &mut |inline| {
        if let Inline::Image(_, _, target) = inline {
            visit(target);
        }
    });
}

pub(crate) fn walk_blocks<'a>(
    blocks: &'a [Block],
    on_block: &mut dyn FnMut(&'a Block),
    on_inline: &mut dyn FnMut(&'a Inline),
) {
    for block in blocks {
        on_block(block);
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                walk_inlines(inlines, on_block, on_inline);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    walk_inlines(line, on_block, on_inline);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                walk_blocks(children, on_block, on_inline);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    walk_blocks(item, on_block, on_inline);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    walk_inlines(term, on_block, on_inline);
                    for definition in definitions {
                        walk_blocks(definition, on_block, on_inline);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                walk_blocks(&caption.long, on_block, on_inline);
                walk_blocks(children, on_block, on_inline);
            }
            Block::Table(table) => {
                walk_blocks(&table.caption.long, on_block, on_inline);
                for cell in table_rows(table).flat_map(|row| &row.cells) {
                    walk_blocks(&cell.blocks, on_block, on_inline);
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

fn walk_inlines<'a>(
    inlines: &'a [Inline],
    on_block: &mut dyn FnMut(&'a Block),
    on_inline: &mut dyn FnMut(&'a Inline),
) {
    for inline in inlines {
        on_inline(inline);
        match inline {
            Inline::Note(blocks) => walk_blocks(blocks, on_block, on_inline),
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
            | Inline::Span(_, children) => walk_inlines(children, on_block, on_inline),
            Inline::Str(_)
            | Inline::Code(..)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(..)
            | Inline::RawInline(..) => {}
        }
    }
}

/// A cell at its place in the table grid; `cell` is absent where the source
/// row was too short.
pub(crate) struct GridCell<'a> {
    pub(crate) cell: Option<&'a Cell>,
    pub(crate) column: usize,
    pub(crate) column_span: usize,
    pub(crate) row_span: usize,
}

/// A row's attributes and its cells.
type GridRow<'a> = (&'a Attr, Vec<GridCell<'a>>);

/// Fit the rows of one table section to the table's columns: spans are cut to
/// the space there is, extra cells are dropped and short rows filled up.
pub(crate) fn grid_rows(rows: &[Row], columns: usize) -> Result<Vec<GridRow<'_>>, String> {
    if rows.len().saturating_mul(columns) > MAX_GRID_CELLS {
        return Err(format!("table grid exceeds {MAX_GRID_CELLS} cells"));
    }
    let mut occupied = vec![0usize; columns];
    let mut grid = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let mut cells = row.cells.iter();
        let mut placed = Vec::new();
        let mut column = 0;
        while column < columns {
            if occupied[column] > 0 {
                occupied[column] -= 1;
                column += 1;
                continue;
            }
            let cell = cells.next();
            let span = |span: Option<i64>, limit: usize| {
                span.and_then(|span| usize::try_from(span).ok())
                    .unwrap_or(1)
                    .clamp(1, limit)
            };
            let wanted = span(cell.map(|cell| cell.column_span), columns - column);
            let column_span = occupied[column..column + wanted]
                .iter()
                .take_while(|rows| **rows == 0)
                .count();
            let row_span = span(cell.map(|cell| cell.row_span), rows.len() - index);
            occupied[column..column + column_span].fill(row_span - 1);
            placed.push(GridCell {
                cell,
                column,
                column_span,
                row_span,
            });
            column += column_span;
        }
        grid.push((&row.attr, placed));
    }
    Ok(grid)
}

/// A table without spans, for formats that only have plain rows and cells.
pub(crate) struct SimpleTable<'a> {
    pub(crate) header: Option<Vec<&'a [Block]>>,
    pub(crate) rows: Vec<Vec<&'a [Block]>>,
}

/// Spread spanned cells over the grid, leaving the covered places empty. Only
/// the first header row stays a header.
pub(crate) fn simple_table(table: &Table) -> Result<SimpleTable<'_>, String> {
    let columns = table.columns.len();
    let mut rows = Vec::new();
    let mut head = simple_rows(&table.head.rows, columns)?.into_iter();
    let header = head.next();
    rows.extend(head);
    for TableBody {
        intermediate_head,
        body_rows,
        ..
    } in &table.bodies
    {
        rows.extend(simple_rows(intermediate_head, columns)?);
        rows.extend(simple_rows(body_rows, columns)?);
    }
    rows.extend(simple_rows(&table.foot.rows, columns)?);
    Ok(SimpleTable { header, rows })
}

fn simple_rows(rows: &[Row], columns: usize) -> Result<Vec<Vec<&[Block]>>, String> {
    Ok(grid_rows(rows, columns)?
        .into_iter()
        .map(|(_, cells)| {
            let mut row: Vec<&[Block]> = vec![&[]; columns];
            for placed in cells {
                row[placed.column] = placed.cell.map_or(&[], |cell| &cell.blocks);
            }
            row
        })
        .collect())
}

/// Whether a table head or foot has only blank cells and can be left out.
pub(crate) fn rows_are_empty(rows: &[Row]) -> bool {
    let is_blank = |cell: &Cell| {
        cell.blocks.is_empty()
            && cell.attr == Attr::empty()
            && cell.alignment == Alignment::Default
            && (cell.row_span, cell.column_span) == (1, 1)
    };
    rows.iter().flat_map(|row| &row.cells).all(is_blank)
}

/// Whether list items are set without space between them: they start with plain
/// text, or hold nothing but a bullet or ordered list that does.
pub(crate) fn is_tight<'a>(items: impl IntoIterator<Item = &'a Vec<Block>>) -> bool {
    items.into_iter().all(|item| starts_tight(item))
}

fn starts_tight(item: &[Block]) -> bool {
    match item {
        [] | [Block::Plain(_), ..] => true,
        [Block::BulletList(items) | Block::OrderedList(_, items)] => {
            items.iter().all(|item| starts_tight(item))
        }
        _ => false,
    }
}

/// The text of a metadata field that holds one piece of text.
pub(crate) fn metadata_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Inlines(inlines) => text_of(inlines),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{XmlDoc, add_division_values, short_decimal};

    #[test]
    fn many_values_of_a_division_and_its_heading_take_linear_time() {
        let limit = std::time::Duration::from_secs(1);
        crate::linear_time::assert_linear("values", 50_000, limit, |size| {
            let values = |start: usize| {
                (start..start + size)
                    .map(|i| (format!("x{i}"), String::new()))
                    .collect::<Vec<_>>()
            };
            let mut heading = values(0);
            add_division_values(&mut heading, values(size / 2));
            assert_eq!(heading.len(), size + size / 2);
        });
    }

    #[test]
    fn short_decimal_formats_non_finite_values_like_pandoc() {
        assert_eq!(short_decimal(f64::INFINITY), "Infinity");
        assert_eq!(short_decimal(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(short_decimal(f64::NAN), "NaN");
    }

    #[test]
    fn layout_render_keeps_verbatim_line_ends_before_following_markup() {
        let options = crate::registry::FormatOptions::default();
        let mut xml = XmlDoc::new(&options);
        xml.open("Content", &[]);
        xml.verbatim("1\n\n\n");
        xml.close("Content");
        xml.fresh_line();
        xml.element_text("After", &[], "text");

        let expected = xml.render();
        assert_eq!(xml.into_doc().render(None), expected.trim_end_matches('\n'));
    }
}
