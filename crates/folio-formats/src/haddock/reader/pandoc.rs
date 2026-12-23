//! Pandoc 3.14's `docHToBlocks` / `docHToInlines` over the Haddock tree.
use super::Failure;
use super::markup::{Doc, Example, GridTable, Text};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, Row, Table, TableBody, TableFoot, TableHead, Target,
};

pub(super) fn blocks(doc: &Doc) -> Result<Vec<Block>, Failure> {
    let mut out = Vec::new();
    push_blocks(doc, &mut out)?;
    Ok(out)
}

fn push_blocks(doc: &Doc, out: &mut Vec<Block>) -> Result<(), Failure> {
    match doc {
        Doc::Empty => {}
        Doc::Seq(items) => {
            for item in items {
                push_blocks(item, out)?;
            }
        }
        Doc::Paragraph(inner) if matches!(**inner, Doc::AName(_)) => plain(inner, out)?,
        Doc::Paragraph(inner) => out.push(Block::Para(inlines(inner, false)?)),
        Doc::Header { level, title } => out.push(Block::Header(
            *level as i64,
            Attr::empty(),
            inlines(title, false)?,
        )),
        Doc::UnorderedList(items) => out.push(Block::BulletList(
            items.iter().map(blocks).collect::<Result<_, _>>()?,
        )),
        Doc::OrderedList(items) => {
            let start = items.first().map_or(1, |(index, _)| *index);
            out.push(Block::OrderedList(
                ListAttributes {
                    start,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                items
                    .iter()
                    .map(|(_, item)| blocks(item))
                    .collect::<Result<_, _>>()?,
            ));
        }
        Doc::DefList(items) => {
            let mut entries = Vec::with_capacity(items.len());
            for (term, definition) in items {
                entries.push((
                    inlines(term, false)?,
                    vec![consolidate_plains(blocks(definition)?)],
                ));
            }
            out.push(Block::DefinitionList(entries));
        }
        Doc::CodeBlock(inner) => match &**inner {
            Doc::Str(text) => out.push(Block::CodeBlock(Attr::empty(), force(text)?.to_owned())),
            other => out.push(Block::Para(inlines(other, true)?)),
        },
        Doc::Property(text) => out.push(Block::CodeBlock(
            classes(&["property", "haskell"]),
            text.clone(),
        )),
        Doc::Examples(examples) => out.extend(examples.iter().map(example)),
        Doc::Table(table) => out.push(Block::Table(Box::new(grid_table(table)?))),
        Doc::Str(_)
        | Doc::Identifier(_)
        | Doc::Module { .. }
        | Doc::Emphasis(_)
        | Doc::Monospaced(_)
        | Doc::Bold(_)
        | Doc::MathInline(_)
        | Doc::MathDisplay(_)
        | Doc::Hyperlink { .. }
        | Doc::Pic { .. }
        | Doc::AName(_) => plain(doc, out)?,
    }
    Ok(())
}

/// The reference's inline fallback: `B.plain`, which drops empty content.
fn plain(doc: &Doc, out: &mut Vec<Block>) -> Result<(), Failure> {
    let inlines = inlines(doc, false)?;
    if !inlines.is_empty() {
        out.push(Block::Plain(inlines));
    }
    Ok(())
}

fn force(text: &Text) -> Result<&str, Failure> {
    match text.bad_code_point {
        Some(value) => Err(Failure::BadCodePoint(value)),
        None => Ok(&text.text),
    }
}

fn classes(names: &[&str]) -> Attr {
    Attr {
        classes: names.iter().map(|name| (*name).to_owned()).collect(),
        ..Attr::empty()
    }
}

/// Runs of `Plain` blocks become one `Para` (plain list concatenation).
fn consolidate_plains(blocks: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len());
    let mut pending: Option<Vec<Inline>> = None;
    for block in blocks {
        match block {
            Block::Plain(inlines) => pending.get_or_insert_with(Vec::new).extend(inlines),
            other => {
                if let Some(inlines) = pending.take() {
                    out.push(Block::Para(inlines));
                }
                out.push(other);
            }
        }
    }
    if let Some(inlines) = pending {
        out.push(Block::Para(inlines));
    }
    out
}

fn example(example: &Example) -> Block {
    let code = |names: &[&str], text: &str| Inline::Code(classes(names), text.to_owned());
    let mut inlines = vec![
        code(&["prompt"], ">>>"),
        Inline::Space,
        code(&["haskell", "expr"], &example.expression),
        Inline::LineBreak,
    ];
    for (index, line) in example.result.iter().enumerate() {
        if index > 0 {
            inlines.push(Inline::LineBreak);
        }
        inlines.push(code(&["result"], line));
    }
    Block::Para(inlines)
}

fn grid_table(table: &GridTable) -> Result<Table, Failure> {
    let (header, body): (Option<&Vec<Doc>>, Vec<&Vec<Doc>>) = match table.header_rows.split_first()
    {
        None => (None, table.body_rows.iter().collect()),
        Some((first, rest)) => (Some(first), rest.iter().chain(&table.body_rows).collect()),
    };
    let width = body.iter().map(|row| row.len()).max().unwrap_or(0);
    // `B.table` clips every row to the column count and pads short rows.
    // Clipped header cells are still converted first, so a failure inside
    // one fails the read as in the reference.
    let row = |cells: Vec<Vec<Block>>| Row {
        attr: Attr::empty(),
        cells: (0..crate::table_fill::row_width(cells.len(), width))
            .zip(cells.into_iter().map(Some).chain(std::iter::repeat(None)))
            .map(|(_, blocks)| Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: blocks.unwrap_or_default(),
            })
            .collect(),
    };
    let mut head_rows = Vec::new();
    if let Some(header) = header.filter(|row| !row.is_empty()) {
        head_rows.push(row(row_cells(header)?));
    }
    let mut body_rows = Vec::with_capacity(body.len());
    for cells_row in body {
        body_rows.push(row(row_cells(cells_row)?));
    }
    Ok(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            };
            width
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    })
}

fn row_cells(row: &[Doc]) -> Result<Vec<Vec<Block>>, Failure> {
    row.iter().map(blocks).collect()
}

pub(super) fn inlines(doc: &Doc, code: bool) -> Result<Vec<Inline>, Failure> {
    let mut out = Vec::new();
    push_inlines(doc, code, &mut out)?;
    Ok(out)
}

fn push_inlines(doc: &Doc, code: bool, out: &mut Vec<Inline>) -> Result<(), Failure> {
    match doc {
        Doc::Empty
        | Doc::Paragraph(_)
        | Doc::Header { .. }
        | Doc::UnorderedList(_)
        | Doc::OrderedList(_)
        | Doc::DefList(_)
        | Doc::CodeBlock(_)
        | Doc::Property(_)
        | Doc::Examples(_)
        | Doc::Table(_) => {}
        Doc::Seq(items) => {
            for item in items {
                push_inlines(item, code, out)?;
            }
        }
        Doc::Str(text) if code => {
            let pieces = split_lines(force(text)?);
            let mut built = Vec::with_capacity(pieces.len() * 2);
            for (index, piece) in pieces.into_iter().enumerate() {
                if index > 0 {
                    built.push(Inline::LineBreak);
                }
                built.push(Inline::Code(Attr::empty(), piece.to_owned()));
            }
            meld(out, built);
        }
        Doc::Str(text) => meld(out, text_inlines(force(text)?)),
        Doc::Identifier(identifier) => meld(
            out,
            vec![Inline::Code(
                classes(&["haskell", "identifier"]),
                identifier.name.clone(),
            )],
        ),
        Doc::Module { name, .. } => meld(
            out,
            vec![Inline::Code(classes(&["haskell", "module"]), name.clone())],
        ),
        Doc::Emphasis(inner) => meld(out, vec![Inline::Emph(inlines(inner, code)?)]),
        Doc::Bold(inner) => meld(out, vec![Inline::Strong(inlines(inner, code)?)]),
        Doc::Monospaced(inner) => match &**inner {
            Doc::Str(text) => meld(
                out,
                vec![Inline::Code(Attr::empty(), force(text)?.to_owned())],
            ),
            other => push_inlines(other, true, out)?,
        },
        Doc::MathInline(text) => meld(out, vec![Inline::Math(MathType::InlineMath, text.clone())]),
        Doc::MathDisplay(text) => {
            meld(out, vec![Inline::Math(MathType::DisplayMath, text.clone())])
        }
        Doc::Hyperlink { url, label } => {
            let label = match label {
                Some(label) => inlines(label, code)?,
                None => text_inlines(url),
            };
            meld(
                out,
                vec![Inline::Link(
                    Attr::empty(),
                    label,
                    Target {
                        url: url.clone(),
                        title: url.clone(),
                    },
                )],
            );
        }
        Doc::Pic { uri, title } => {
            let (alt, title) = match title {
                Some(title) => {
                    let title = force(title)?;
                    (text_inlines(title), title.to_owned())
                }
                None => (Vec::new(), uri.clone()),
            };
            meld(
                out,
                vec![Inline::Image(
                    Attr::empty(),
                    alt,
                    Target {
                        url: uri.clone(),
                        title,
                    },
                )],
            );
        }
        Doc::AName(name) => meld(
            out,
            vec![Inline::Span(
                Attr {
                    identifier: name.clone(),
                    classes: vec!["anchor".to_owned()],
                    key_values: Vec::new(),
                },
                Vec::new(),
            )],
        ),
    }
    Ok(())
}

/// Pandoc's `splitTextBy (== '\n')`: separator runs collapse and leading or
/// trailing separators produce no empty piece at the end.
fn split_lines(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find('\n').unwrap_or(rest.len());
        pieces.push(&rest[..end]);
        rest = rest[end..].trim_start_matches('\n');
    }
    pieces
}

/// `B.text`: words become `Str`; whitespace runs become `Space`, or
/// `SoftBreak` when they contain a newline.
fn text_inlines(text: &str) -> Vec<Inline> {
    let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\r' | '\n');
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let space = is_space(first);
        let end = rest
            .find(|ch: char| is_space(ch) != space)
            .unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        out.push(if !space {
            Inline::Str(run.to_owned())
        } else if run.contains(['\n', '\r']) {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
        rest = tail;
    }
    out
}

/// pandoc-types' `Inlines` monoid: meld the boundary of two sequences.
fn meld(target: &mut Vec<Inline>, items: Vec<Inline>) {
    let mut items = items.into_iter();
    let Some(first) = items.next() else {
        return;
    };
    match target.pop() {
        None => target.push(first),
        Some(last) => match (last, first) {
            (Inline::Space, Inline::Space) => target.push(Inline::Space),
            (Inline::Space | Inline::SoftBreak, Inline::SoftBreak)
            | (Inline::SoftBreak, Inline::Space) => target.push(Inline::SoftBreak),
            (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {
                target.push(Inline::LineBreak)
            }
            (Inline::Str(mut left), Inline::Str(right)) => {
                left.push_str(&right);
                target.push(Inline::Str(left));
            }
            (Inline::Emph(mut left), Inline::Emph(right)) => {
                left.extend(right);
                target.push(Inline::Emph(left));
            }
            (Inline::Strong(mut left), Inline::Strong(right)) => {
                left.extend(right);
                target.push(Inline::Strong(left));
            }
            (last, first) => {
                target.push(last);
                target.push(first);
            }
        },
    }
    target.extend(items);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_lines_matches_split_text_by() {
        assert_eq!(split_lines("\n  indented\n"), ["", "  indented"]);
        assert_eq!(split_lines("a\n\nb"), ["a", "b"]);
        assert!(split_lines("").is_empty());
    }

    #[test]
    fn text_matches_builder_text() {
        assert_eq!(
            text_inlines("a  b\n c "),
            [
                Inline::Str("a".into()),
                Inline::Space,
                Inline::Str("b".into()),
                Inline::SoftBreak,
                Inline::Str("c".into()),
                Inline::Space
            ]
        );
    }
}
