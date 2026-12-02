//! Multi-line inline enclosures (`Do`/`Dc`, `So`/`Sc`, `Bf`/`Ef`).
//!
//! Their halves may sit on different control lines, so the line parser
//! emits marker inlines that this pass pairs up and replaces with the
//! enclosing node once the whole document has been read. Unpaired markers
//! are dropped and their content kept in place.
use super::inlines::stringify;
use folio_core::model::{Attr, Block, Inline, QuoteType};

/// The raw-inline format of markers; a NUL byte cannot occur in the
/// format of any raw inline the reader produces from source text.
const FORMAT: &str = "\u{0}mdoc";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Marker {
    DoubleQuote,
    SingleQuote,
    Emphasis,
    Symbolic,
    Literal,
}

impl Marker {
    fn name(self) -> &'static str {
        match self {
            Self::DoubleQuote => "Dq",
            Self::SingleQuote => "Sq",
            Self::Emphasis => "Em",
            Self::Symbolic => "Sy",
            Self::Literal => "Li",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [
            Self::DoubleQuote,
            Self::SingleQuote,
            Self::Emphasis,
            Self::Symbolic,
            Self::Literal,
        ]
        .into_iter()
        .find(|marker| marker.name() == name)
    }

    fn closes(self, closing: Marker) -> bool {
        let font = |marker| matches!(marker, Self::Emphasis | Self::Symbolic | Self::Literal);
        self == closing || (font(self) && font(closing))
    }

    fn wrap(self, content: Vec<Inline>) -> Inline {
        match self {
            Self::DoubleQuote => Inline::Quoted(QuoteType::DoubleQuote, content),
            Self::SingleQuote => Inline::Quoted(QuoteType::SingleQuote, content),
            Self::Emphasis => Inline::Emph(content),
            Self::Symbolic => Inline::Strong(content),
            Self::Literal => Inline::Code(Attr::empty(), stringify(&content)),
        }
    }
}

pub(super) fn open(marker: Marker) -> Inline {
    Inline::RawInline(FORMAT.to_owned(), format!("+{}", marker.name()))
}

pub(super) fn close(marker: Marker) -> Inline {
    Inline::RawInline(FORMAT.to_owned(), format!("-{}", marker.name()))
}

fn parse(inline: &Inline) -> Option<(bool, Marker)> {
    let Inline::RawInline(format, text) = inline else {
        return None;
    };
    if format != FORMAT {
        return None;
    }
    let opening = text.starts_with('+');
    Marker::from_name(&text[1..]).map(|marker| (opening, marker))
}

pub(super) fn resolve_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve(inlines)
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(resolve),
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => resolve_blocks(blocks),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter_mut().for_each(|item| resolve_blocks(item))
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve(term);
                    definitions
                        .iter_mut()
                        .for_each(|definition| resolve_blocks(definition));
                }
            }
            Block::Table(table) => {
                for body in &mut table.bodies {
                    for row in &mut body.body_rows {
                        for cell in &mut row.cells {
                            resolve_blocks(&mut cell.blocks);
                        }
                    }
                }
            }
            Block::CodeBlock(..)
            | Block::RawBlock(..)
            | Block::HorizontalRule
            | Block::Figure(..) => {}
        }
    }
}

fn resolve(inlines: &mut Vec<Inline>) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Emph(content)
            | Inline::Strong(content)
            | Inline::Quoted(_, content)
            | Inline::Span(_, content)
            | Inline::Link(_, content, _) => resolve(content),
            _ => {}
        }
    }
    if !inlines.iter().any(|inline| parse(inline).is_some()) {
        return;
    }
    let mut stack: Vec<(Marker, Vec<Inline>)> = Vec::new();
    let mut top = Vec::new();
    for inline in std::mem::take(inlines) {
        match parse(&inline) {
            Some((true, marker)) => stack.push((marker, Vec::new())),
            Some((false, marker)) => {
                if stack.last().is_some_and(|(open, _)| open.closes(marker)) {
                    let (open, content) = stack.pop().expect("checked above");
                    let target = stack.last_mut().map_or(&mut top, |(_, content)| content);
                    target.push(open.wrap(content));
                }
            }
            None => stack
                .last_mut()
                .map_or(&mut top, |(_, content)| content)
                .push(inline),
        }
    }
    while let Some((_, content)) = stack.pop() {
        stack
            .last_mut()
            .map_or(&mut top, |(_, parent)| parent)
            .extend(content);
    }
    *inlines = top;
}
