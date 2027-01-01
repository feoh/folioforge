//! Writer for Jira wiki markup.
//!
//! The document is first turned into Jira's own blocks and inline tokens.
//! Whether a character needs escaping, and whether a style needs the `{_}`
//! form, depends on the neighbouring tokens and is decided when printing.

use crate::layout::{Doc, cr, prefixed, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::texmath::tex_to_inlines;
use crate::wiki::grid::{has_head, unspanned_body, unspanned_head};
use crate::wiki::stringify;
use crate::writer::WrapMode;
use folio_core::model::{Attr, Block, Cell, Document, Inline, MathType, QuoteType, Table, Target};
use folio_core::resource::ConversionContext;

pub struct JiraWriter;

impl Writer for JiraWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut converter = Converter {
            keep_line_ends: options.wrap == WrapMode::Preserve,
            in_panel: false,
            notes: Vec::new(),
            unconverted_math: Vec::new(),
        };
        let variables = template::begin(document, options, &mut converter)?;
        converter.notes.clear();
        let blocks = converter.blocks(&document.blocks);
        for (formula, reason) in std::mem::take(&mut converter.unconverted_math) {
            crate::math::warn_unconverted(context, &formula, reason);
        }
        let mut output = print_blocks(&blocks, "", false);
        for (index, note) in converter.notes.iter().enumerate() {
            output.push_str(&format!("\n\n\\[{}] ", index + 1));
            output.push_str(&print_blocks(note, "", false));
        }
        if let Some(variables) = variables {
            let ending = if converter.notes.is_empty() {
                Doc::default()
            } else {
                prefixed("", cr())
            };
            // The line ends of the text stay as they are.
            let mut content = text(&output);
            content.push(ending);
            output = template::fill("jira", options, variables, content)?;
        } else if !converter.notes.is_empty() || !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("jira", format!("failed writing output: {error}")))
    }
}

enum JiraBlock {
    Paragraph(Vec<Token>),
    Heading(i64, String, Vec<Token>),
    Code(String, String),
    NoFormat(String),
    Quote(Vec<JiraBlock>),
    List(char, Vec<Vec<JiraBlock>>),
    Rule,
    Table(Vec<TableRow>),
    Panel(String, Vec<JiraBlock>),
}

struct TableRow {
    is_head: bool,
    cells: Vec<Vec<JiraBlock>>,
}

enum Token {
    /// Text that needs no escaping by itself.
    Text(String),
    Space,
    LineEnd,
    /// A character that may start or end markup.
    Special(char),
    Styled(char, Vec<Token>),
    Markup(String),
}

impl template::FragmentWriter for Converter {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        self.notes.clear();
        let blocks = Converter::blocks(self, &[Block::Plain(inlines.to_vec())]);
        Ok(text(
            print_blocks(&blocks, "", false).trim_end_matches('\n'),
        ))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        self.notes.clear();
        let blocks = Converter::blocks(self, blocks);
        Ok(text(&print_blocks(&blocks, "", false)))
    }
}

struct Converter {
    /// Write soft breaks as line ends.
    keep_line_ends: bool,
    /// Panels do not nest; an inner one leaves only its content.
    in_panel: bool,
    notes: Vec<Vec<JiraBlock>>,
    /// Formulas kept as TeX, with the reason.
    unconverted_math: Vec<(String, String)>,
}

impl Converter {
    fn blocks(&mut self, blocks: &[Block]) -> Vec<JiraBlock> {
        let mut out = Vec::new();
        for block in blocks {
            self.block(block, &mut out);
        }
        out
    }

    fn block(&mut self, block: &Block, out: &mut Vec<JiraBlock>) {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                out.push(JiraBlock::Paragraph(self.inlines(inlines)));
            }
            Block::LineBlock(lines) => {
                let mut tokens = Vec::new();
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        tokens.push(Token::LineEnd);
                    }
                    tokens.extend(self.inlines(line));
                }
                out.push(JiraBlock::Paragraph(tokens));
            }
            Block::Header(level, attr, inlines) => {
                let text = self.inlines(inlines);
                out.push(JiraBlock::Heading(*level, attr.identifier.clone(), text));
            }
            Block::CodeBlock(attr, code) => {
                out.extend(anchor(attr).map(|anchor| JiraBlock::Paragraph(vec![anchor])));
                out.push(match attr.classes.first() {
                    Some(language) => JiraBlock::Code(language.clone(), code.clone()),
                    None => JiraBlock::NoFormat(code.clone()),
                });
            }
            Block::RawBlock(format, text) => {
                if format == "jira" {
                    out.push(JiraBlock::Paragraph(vec![Token::Text(text.clone())]));
                }
            }
            Block::BlockQuote(children) => out.push(JiraBlock::Quote(self.blocks(children))),
            Block::BulletList(items) => out.push(self.list('*', items)),
            Block::OrderedList(_, items) => out.push(self.list('#', items)),
            Block::DefinitionList(items) => {
                let items = items
                    .iter()
                    .map(|(term, definitions)| {
                        let term = Token::Styled('*', self.inlines(term));
                        let mut item = vec![JiraBlock::Paragraph(vec![term])];
                        for definition in definitions {
                            item.extend(self.blocks(definition));
                        }
                        item
                    })
                    .collect();
                out.push(JiraBlock::List('*', items));
            }
            Block::HorizontalRule => out.push(JiraBlock::Rule),
            Block::Table(table) => out.push(self.table(table)),
            Block::Div(attr, children) | Block::Figure(attr, _, children) => {
                let is_panel = !attr.key_values.is_empty()
                    || attr.classes.iter().any(|class| class == "panel");
                if self.in_panel || !is_panel {
                    out.extend(self.anchored(attr, children));
                } else {
                    self.in_panel = true;
                    let content = self.anchored(attr, children);
                    self.in_panel = false;
                    let parameters: Vec<_> = attr
                        .key_values
                        .iter()
                        .map(|(name, value)| format!("{name}={value}"))
                        .collect();
                    out.push(JiraBlock::Panel(parameters.join("|"), content));
                }
            }
        }
    }

    /// `children` with an anchor for the identifier in the first paragraph.
    fn anchored(&mut self, attr: &Attr, children: &[Block]) -> Vec<JiraBlock> {
        let mut blocks = self.blocks(children);
        if let Some(anchor) = anchor(attr) {
            match blocks.first_mut() {
                Some(JiraBlock::Paragraph(tokens)) => tokens.insert(0, anchor),
                _ => blocks.insert(0, JiraBlock::Paragraph(vec![anchor])),
            }
        }
        blocks
    }

    fn list(&mut self, marker: char, items: &[Vec<Block>]) -> JiraBlock {
        let items = items.iter().map(|item| self.blocks(item)).collect();
        JiraBlock::List(marker, items)
    }

    fn table(&mut self, table: &Table) -> JiraBlock {
        let has_head = has_head(table);
        let mut rows = Vec::new();
        for (index, cells) in unspanned_head(table).enumerate() {
            if index > 0 || has_head {
                rows.push(self.table_row(index == 0, &cells));
            }
        }
        for cells in unspanned_body(table) {
            rows.push(self.table_row(false, &cells));
        }
        JiraBlock::Table(rows)
    }

    fn table_row(&mut self, is_head: bool, cells: &[Option<&Cell>]) -> TableRow {
        let cells = cells
            .iter()
            .map(|cell| {
                cell.map(|cell| self.blocks(&cell.blocks))
                    .unwrap_or_default()
            })
            .collect();
        TableRow { is_head, cells }
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Vec<Token> {
        let mut out = Vec::new();
        for inline in inlines {
            self.inline(inline, &mut out);
        }
        out
    }

    fn inline(&mut self, inline: &Inline, out: &mut Vec<Token>) {
        match inline {
            Inline::Str(text) => tokenize(text, out),
            Inline::SoftBreak if self.keep_line_ends => out.push(Token::LineEnd),
            Inline::Space | Inline::SoftBreak => out.push(Token::Space),
            Inline::LineBreak => out.push(Token::LineEnd),
            Inline::Emph(children) => self.styled('_', children, out),
            Inline::Strong(children) | Inline::SmallCaps(children) => {
                self.styled('*', children, out);
            }
            Inline::Strikeout(children) => self.styled('-', children, out),
            Inline::Underline(children) => self.styled('+', children, out),
            Inline::Superscript(children) => self.styled('^', children, out),
            Inline::Subscript(children) => self.styled('~', children, out),
            Inline::Cite(_, children) => out.extend(self.inlines(children)),
            Inline::Span(attr, children) => {
                let mut content: Vec<_> = anchor(attr).into_iter().collect();
                content.extend(self.inlines(children));
                match attr.key_values.iter().find(|(name, _)| name == "color") {
                    Some((_, color)) => out.push(Token::Markup(format!(
                        "{{color:{color}}}{}{{color}}",
                        print_tokens(&content)
                    ))),
                    None => out.extend(content),
                }
            }
            Inline::Quoted(kind, children) => {
                let mark = match kind {
                    QuoteType::SingleQuote => "'",
                    QuoteType::DoubleQuote => "\"",
                };
                out.push(Token::Text(mark.to_owned()));
                out.extend(self.inlines(children));
                out.push(Token::Text(mark.to_owned()));
            }
            Inline::Code(_, code) => {
                let mut content = Vec::new();
                tokenize(code, &mut content);
                out.push(Token::Markup(format!("{{{{{}}}}}", print_tokens(&content))));
            }
            Inline::Math(kind, formula) => {
                let is_display = *kind == MathType::DisplayMath;
                if is_display {
                    out.push(Token::LineEnd);
                }
                match tex_to_inlines(formula) {
                    Ok(inlines) => out.extend(self.inlines(&inlines)),
                    Err(reason) => {
                        self.unconverted_math.push((formula.clone(), reason));
                        let mark = if is_display { "$$" } else { "$" };
                        tokenize(&format!("{mark}{formula}{mark}"), out);
                    }
                }
                if is_display {
                    out.push(Token::LineEnd);
                }
            }
            Inline::RawInline(format, text) => {
                if format == "jira" {
                    out.push(Token::Text(text.clone()));
                }
            }
            Inline::Link(attr, label, target) => {
                let text = self.inlines(label);
                out.push(Token::Markup(link(
                    attr,
                    &stringify(label),
                    &print_tokens(&text),
                    &target.url,
                )));
            }
            Inline::Image(attr, label, target) => {
                out.push(Token::Markup(image(attr, label, target)));
            }
            Inline::Note(blocks) => {
                // The reference keeps only the outermost note, but numbers
                // nested ones as if they followed the notes before it.
                let position = self.notes.len();
                let content = self.blocks(blocks);
                self.notes.truncate(position);
                self.notes.push(content);
                out.push(Token::Text(format!("[{}]", position + 1)));
            }
        }
    }

    fn styled(&mut self, mark: char, children: &[Inline], out: &mut Vec<Token>) {
        let children = self.inlines(children);
        out.push(Token::Styled(mark, children));
    }
}

fn anchor(attr: &Attr) -> Option<Token> {
    (!attr.identifier.is_empty()).then(|| Token::Markup(format!("{{anchor:{}}}", attr.identifier)))
}

fn link(attr: &Attr, plain: &str, label: &str, url: &str) -> String {
    let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
    let is_own_label = plain == url;
    let label = if is_own_label { "" } else { label };
    if has_class("user-account") {
        let account = url.strip_prefix('~').unwrap_or(url);
        return if is_own_label {
            format!("[~{account}]")
        } else {
            format!("[{label}|~{account}]")
        };
    }
    if has_class("attachment") {
        return format!("[{label}^{url}]");
    }
    for kind in ["smart-link", "smart-card"] {
        if has_class(kind) {
            return format!("[{label}|{url}|{kind}]");
        }
    }
    let is_own_address = url
        .strip_prefix("mailto:")
        .is_some_and(|address| address == plain);
    if label.is_empty() || is_own_address {
        format!("[{url}]")
    } else {
        format!("[{label}|{url}]")
    }
}

fn image(attr: &Attr, label: &[Inline], target: &Target) -> String {
    let url = &target.url;
    if attr.classes.iter().any(|class| class == "thumbnail") {
        return format!("!{url}|thumbnail!");
    }
    let mut parameters = Vec::new();
    if !target.title.is_empty() {
        parameters.push(format!("title={}", target.title));
    }
    let alt = stringify(label);
    if !alt.is_empty() {
        parameters.push(format!("alt={alt}"));
    }
    for (name, value) in &attr.key_values {
        parameters.push(format!("{name}={value}"));
    }
    let separator = if parameters.is_empty() { "" } else { "|" };
    format!("!{url}{separator}{}!", parameters.join(", "))
}

/// Text that Jira would turn into an icon.
const ICONS: [&str; 22] = [
    ":)", ":(", ":P", ":D", ";)", "(y)", "(n)", "(i)", "(/)", "(x)", "(!)", "(+)", "(-)", "(?)",
    "(on)", "(off)", "(*)", "(*r)", "(*g)", "(*b)", "(*y)", "(flag)",
];

fn tokenize(text: &str, out: &mut Vec<Token>) {
    let mut rest = text.trim_end_matches(' ');
    let start = out.len();
    let mut after_icon = false;
    while let Some(character) = rest.chars().next() {
        let icon = ICONS.iter().find(|icon| {
            rest.strip_prefix(**icon)
                .is_some_and(|after| !after.starts_with(char::is_alphanumeric))
        });
        if let Some(icon) = icon {
            // It belongs to the word before it, but not to another icon.
            let is_after_icon = std::mem::replace(&mut after_icon, true);
            match out[start..].last_mut() {
                Some(Token::Text(word)) if !is_after_icon => word.push_str(&format!("\\{icon}")),
                _ => out.push(Token::Text(format!("\\{icon}"))),
            }
            rest = &rest[icon.len()..];
            continue;
        }
        after_icon = false;
        if character == ' ' {
            out.push(Token::Space);
            rest = rest.trim_start_matches(' ');
            continue;
        }
        if is_special(character) {
            out.push(Token::Special(character));
            rest = &rest[character.len_utf8()..];
            continue;
        }
        let end = rest
            .find(|character| character == ' ' || is_special(character))
            .unwrap_or(rest.len());
        out.push(Token::Text(rest[..end].to_owned()));
        rest = &rest[end..];
    }
}

fn is_special(character: char) -> bool {
    matches!(
        character,
        '_' | '+'
            | '-'
            | '*'
            | '~'
            | '^'
            | '|'
            | '['
            | ']'
            | '{'
            | '}'
            | '('
            | '!'
            | '&'
            | '\\'
            | ':'
            | ';'
            | '?'
    )
}

fn print_tokens(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut rest = tokens;
    loop {
        rest = match rest {
            [] => return out,
            [Token::Text(text), Token::Styled(mark, children), rest @ ..] => {
                out.push_str(text);
                print_styled(*mark, children, true, &mut out);
                rest
            }
            [Token::Styled(mark, children), Token::Text(text), rest @ ..]
                if text.starts_with(char::is_alphanumeric) =>
            {
                print_styled(*mark, children, true, &mut out);
                out.push_str(text);
                rest
            }
            // Between words, or alone between spaces, a character is literal.
            [
                Token::Text(text),
                Token::Special(special),
                Token::Text(_),
                ..,
            ] if !matches!(special, '{' | '}') => {
                out.push_str(text);
                out.push(*special);
                &rest[2..]
            }
            [
                before @ (Token::Space | Token::LineEnd),
                Token::Special(special),
                Token::Space,
                ..,
            ] if !matches!(special, '{' | '}') => {
                let is_space = matches!(before, Token::Space);
                out.push(if is_space { ' ' } else { '\n' });
                out.push(*special);
                &rest[2..]
            }
            [Token::Special('?'), Token::Special('?'), ..] => {
                out.push_str("\\?");
                &rest[1..]
            }
            [token, rest @ ..] => {
                match token {
                    Token::Text(text) | Token::Markup(text) => out.push_str(text),
                    Token::Space => out.push(' '),
                    Token::LineEnd => out.push('\n'),
                    Token::Special('\\') => out.push_str("&bsol;"),
                    Token::Special(special @ (':' | ';' | '?')) => out.push(*special),
                    Token::Special(special) => {
                        out.push('\\');
                        out.push(*special);
                    }
                    Token::Styled(mark, children) => {
                        print_styled(*mark, children, false, &mut out);
                    }
                }
                rest
            }
        };
    }
}

/// Next to a word the marks need braces to be recognized.
fn print_styled(mark: char, children: &[Token], beside_word: bool, out: &mut String) {
    let mark = if beside_word {
        format!("{{{mark}}}")
    } else {
        mark.to_string()
    };
    out.push_str(&mark);
    out.push_str(&print_tokens(children));
    out.push_str(&mark);
}

/// `markers` are those of the enclosing lists. Blocks in lists and cells are
/// `compact`: paragraphs and lists there are not followed by an empty line.
fn print_blocks(blocks: &[JiraBlock], markers: &str, compact: bool) -> String {
    let blocks: Vec<_> = blocks
        .iter()
        .map(|block| print_block(block, markers, compact))
        .collect();
    blocks.join("\n")
}

fn print_block(block: &JiraBlock, markers: &str, compact: bool) -> String {
    let end = if compact { "" } else { "\n" };
    match block {
        JiraBlock::Paragraph(tokens) => print_tokens(tokens) + end,
        JiraBlock::Heading(level, identifier, tokens) => {
            format!("h{level}. {{anchor:{identifier}}}{}", print_tokens(tokens))
        }
        JiraBlock::Code(language, code) => format!("{{code:{language}}}\n{code}\n{{code}}"),
        JiraBlock::NoFormat(code) => format!("{{noformat}}\n{code}{{noformat}}"),
        JiraBlock::Quote(blocks) => match blocks.as_slice() {
            [JiraBlock::Paragraph(tokens)]
                if !tokens.iter().any(|token| matches!(token, Token::LineEnd)) =>
            {
                format!("bq. {}", print_tokens(tokens))
            }
            blocks => format!(
                "{{quote}}\n{}{{quote}}",
                print_blocks(blocks, markers, compact)
            ),
        },
        JiraBlock::List(marker, items) => {
            let markers = format!("{markers}{marker}");
            let items: Vec<_> = items
                .iter()
                .map(|item| {
                    let text = print_blocks(item, &markers, true);
                    match item.first() {
                        Some(JiraBlock::List(_, _)) => text,
                        _ => format!("{markers} {text}"),
                    }
                })
                .collect();
            items.join("\n") + end
        }
        JiraBlock::Rule => "----".to_owned(),
        JiraBlock::Table(rows) => rows
            .iter()
            .map(|row| {
                let border = if row.is_head { "||" } else { "|" };
                if row.cells.is_empty() {
                    format!(" {border}{border}\n")
                } else {
                    let cells: String = row
                        .cells
                        .iter()
                        .map(|cell| format!("{border} {} ", print_blocks(cell, markers, true)))
                        .collect();
                    format!("{cells}{border}\n")
                }
            })
            .collect(),
        JiraBlock::Panel(parameters, blocks) => {
            let separator = if parameters.is_empty() { "" } else { ":" };
            format!(
                "{{panel{separator}{parameters}}}\n{}{{panel}}",
                print_blocks(blocks, markers, compact)
            )
        }
    }
}
