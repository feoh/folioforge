//! Man macro parser: turns roff tokens into Pandoc blocks.
//!
//! Block and inline structure follows the observed behavior of Pandoc 3.14's
//! man reader; see `docs/man-reader.md` for the supported macro set.
use super::inlines::{concat, extract_spaces, join, line_parts_to_inlines, stringify, text, trim};
use super::lexer::{Arg, Part, Table, Token, parts_text};
use folio_core::model::{
    Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MetaValue, Row, TableBody, TableFoot, TableHead, Target,
};
use std::collections::BTreeMap;

/// Nesting bound for `.RS` blocks and nested lists, so hostile input fails
/// with an error rather than exhausting the stack.
const MAX_DEPTH: usize = 200;

pub(super) struct Parsed {
    pub blocks: Vec<Block>,
    pub metadata: BTreeMap<String, MetaValue>,
    /// The requests that are passed over, each time that they are, and the index
    /// of each in the source.
    pub skipped: Vec<(String, usize)>,
}

pub(super) fn parse(tokens: &[Token], notes_skipped: bool) -> Result<Parsed, String> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        metadata: BTreeMap::new(),
        depth: 0,
        too_deep: false,
        skipped: notes_skipped.then(Vec::new),
    };
    let mut blocks = Vec::new();
    while parser.pos < tokens.len() {
        match parser.block(true) {
            Some(parsed) => blocks.extend(parsed),
            None => parser.pos += 1,
        }
        if parser.too_deep {
            return Err(format!("nesting deeper than {MAX_DEPTH} levels"));
        }
    }
    Ok(Parsed {
        blocks,
        metadata: parser.metadata,
        skipped: parser.skipped.unwrap_or_default(),
    })
}

#[derive(Clone, Debug, PartialEq)]
enum ItemKind {
    Bullet,
    Ordered(ListAttributes),
    Definition(Vec<Inline>),
}

impl ItemKind {
    fn continues(&self, previous: &ItemKind) -> bool {
        match (previous, self) {
            (ItemKind::Bullet, ItemKind::Bullet)
            | (ItemKind::Definition(_), ItemKind::Definition(_)) => true,
            (ItemKind::Ordered(left), ItemKind::Ordered(right)) => {
                left.style == right.style && left.delimiter == right.delimiter
            }
            _ => false,
        }
    }
}

/// A `.IP` without arguments followed by something other than a paragraph
/// inside an item's continuation makes the whole item fail in the reference.
struct ItemFailure;

/// Macros that end a list item or definition instead of being skipped.
const ENDS_ITEM: &[&str] = &[
    "TP", "TQ", "IP", "SH", "SS", "PP", "LP", "P", "HP", "RE", "TH", "PD", "AT", "DT", "UC",
];

/// An inline wrapper constructor such as `Inline::Strong`.
type Wrap = fn(Vec<Inline>) -> Inline;

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    metadata: BTreeMap<String, MetaValue>,
    depth: usize,
    too_deep: bool,
    /// See [`Parsed::skipped`]; only on request.
    skipped: Option<Vec<(String, usize)>>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn control(&self) -> Option<(&'a str, &'a [Arg])> {
        match self.peek() {
            Some(Token::Control { name, args, .. }) => Some((name.as_str(), args.as_slice())),
            _ => None,
        }
    }

    /// Pass over the request here. Pandoc says so again if it comes back to it.
    fn skip_control(&mut self) {
        if let Some(skipped) = &mut self.skipped
            && let Some(Token::Control { name, at, .. }) = self.tokens.get(self.pos)
        {
            skipped.push((format!(".{name}"), *at));
        }
        self.pos += 1;
    }

    fn at_control(&self, names: &[&str]) -> bool {
        self.control()
            .is_some_and(|(name, _)| names.contains(&name))
    }

    fn at_bare_ip(&self) -> bool {
        matches!(self.control(), Some(("IP", [])))
    }

    fn skip_empty_lines(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.peek(), Some(Token::Empty)) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn enter(&mut self) -> bool {
        if self.depth >= MAX_DEPTH {
            self.too_deep = true;
            return false;
        }
        self.depth += 1;
        true
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// One block. `allow_empty_line` is false where an empty line must not
    /// count as a block (the first block after a `.TP` term).
    fn block(&mut self, allow_empty_line: bool) -> Option<Vec<Block>> {
        if self.too_deep {
            return None;
        }
        if let Some(block) = self.list() {
            return Some(vec![block]);
        }
        if let Some(block) = self.definition_list() {
            return Some(vec![block]);
        }
        if let Some(block) = self.header() {
            return Some(vec![block]);
        }
        if self.title() {
            return Some(Vec::new());
        }
        if let Some(block) = self.code_block() {
            return Some(vec![block]);
        }
        if let Some(block) = self.block_quote() {
            return Some(vec![block]);
        }
        if let Some(block) = self.table() {
            return Some(vec![block]);
        }
        if self.at_control(&["P", "PP", "LP"])
            || (allow_empty_line && matches!(self.peek(), Some(Token::Empty)))
        {
            self.pos += 1;
            return Some(Vec::new());
        }
        if let Some(block) = self.para() {
            return Some(vec![block]);
        }
        if self.control().is_some() {
            // Unknown or unusable requests are skipped.
            self.skip_control();
            return Some(Vec::new());
        }
        None
    }

    fn table(&mut self) -> Option<Block> {
        let Some(Token::Table(table)) = self.peek() else {
            return None;
        };
        self.pos += 1;
        let block = self.table_block(table);
        if let Some(skipped) = &mut self.skipped
            && !matches!(block, Block::Table(_))
        {
            skipped.push(("TABLE".to_owned(), table.at));
        }
        Some(block)
    }

    /// A tbl table, or the reference's `TABLE` placeholder paragraph when a
    /// column type (span or rule) cannot be represented.
    fn table_block(&mut self, table: &Table) -> Block {
        let placeholder = Block::Para(vec![Inline::Str("TABLE".into())]);
        let Some(alignments) = table
            .alignments
            .iter()
            .copied()
            .collect::<Option<Vec<_>>>()
            .filter(|alignments| !alignments.is_empty())
        else {
            return placeholder;
        };
        let (head, body) = match table.rows.as_slice() {
            // A rule row only separates a header in multi-column tables.
            [head, rule, body @ ..] if rule.hrule && alignments.len() > 1 => (Some(head), body),
            rows => (None, rows),
        };
        let mut plain = true;
        let mut cells_of = |row: &super::lexer::TableRow| -> Option<Row> {
            let mut cells = Vec::with_capacity(row.cells.len().min(alignments.len()));
            for tokens in row.cells.iter().take(alignments.len()) {
                cells.push(empty_cell(self.cell_blocks(tokens, &mut plain)?));
            }
            let filled = crate::table_fill::row_width(cells.len(), alignments.len());
            cells.resize_with(filled, || empty_cell(Vec::new()));
            Some(Row {
                attr: Attr::empty(),
                cells,
            })
        };
        let head_rows: Option<Vec<Row>> = head.into_iter().map(&mut cells_of).collect();
        let body_rows: Option<Vec<Row>> = body.iter().map(&mut cells_of).collect();
        let (Some(mut head_rows), Some(mut body_rows)) = (head_rows, body_rows) else {
            return placeholder;
        };
        let rows = || head_rows.iter().chain(&body_rows);
        let is_simple = rows().flat_map(|row| &row.cells).all(|cell| {
            matches!(
                cell.blocks.as_slice(),
                [] | [Block::Plain(_) | Block::Para(_)]
            )
        });
        if is_simple {
            let rows = head_rows.iter_mut().chain(&mut body_rows);
            for cell in rows.flat_map(|row| &mut row.cells) {
                if let [block @ Block::Para(_)] = cell.blocks.as_mut_slice()
                    && let Block::Para(inlines) = block
                {
                    *block = Block::Plain(std::mem::take(inlines));
                }
            }
        }
        let width = (!plain).then(|| 1.0 / alignments.len() as f64);
        Block::Table(Box::new(folio_core::model::Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: alignments
                .iter()
                .map(|alignment| ColumnSpec {
                    alignment: *alignment,
                    width,
                })
                .collect(),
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
        }))
    }

    /// A cell is plain inlines when it holds one run of inline content;
    /// otherwise its blocks, which make the whole table non-plain.
    fn cell_blocks(&mut self, tokens: &[Token], plain: &mut bool) -> Option<Vec<Block>> {
        if tokens.is_empty() {
            return Some(Vec::new());
        }
        let mut cell = Parser {
            tokens,
            pos: 0,
            metadata: BTreeMap::new(),
            depth: self.depth,
            too_deep: false,
            skipped: self.skipped.is_some().then(Vec::new),
        };
        cell.skip_empty_lines();
        if let Some(inlines) = cell.inlines() {
            if cell.pos == tokens.len() {
                // Like Pandoc's `plain` builder, empty content is no block.
                let inlines = trim(inlines);
                return Some(if inlines.is_empty() {
                    Vec::new()
                } else {
                    vec![Block::Plain(inlines)]
                });
            }
        }
        cell.pos = 0;
        cell.skip_empty_lines();
        let starts_paragraph = cell.at_control(&["PP"]);
        let mut blocks = Vec::new();
        while cell.pos < tokens.len() {
            let block = cell.block(true);
            if let (Some(all), Some(own)) = (&mut self.skipped, &mut cell.skipped) {
                all.append(own);
            }
            blocks.extend(block?);
            if cell.too_deep {
                self.too_deep = true;
                return None;
            }
        }
        *plain = false;
        // A lone paragraph is still shown as plain inlines. After `.PP` it
        // depends on the other cells of the table.
        if starts_paragraph {
            return Some(blocks);
        }
        if let [Block::Para(inlines)] = blocks.as_mut_slice() {
            return Some(vec![Block::Plain(std::mem::take(inlines))]);
        }
        Some(blocks)
    }

    fn header(&mut self) -> Option<Block> {
        let (name, args) = self.control()?;
        let level = match name {
            "SH" => 1,
            "SS" => 2,
            _ => return None,
        };
        let contents = if args.is_empty() {
            self.pos += 1;
            match self.peek() {
                Some(Token::Text(parts)) => {
                    let inlines = line_parts_to_inlines(parts);
                    self.pos += 1;
                    inlines
                }
                _ => Vec::new(),
            }
        } else {
            let contents = join_args(args);
            self.pos += 1;
            contents
        };
        Some(Block::Header(level, Attr::empty(), contents))
    }

    fn title(&mut self) -> bool {
        let Some(("TH", args)) = self.control() else {
            return false;
        };
        for (key, arg) in ["title", "section", "date", "footer", "header"]
            .into_iter()
            .zip(args)
        {
            self.metadata.insert(
                key.to_owned(),
                MetaValue::Inlines(line_parts_to_inlines(arg)),
            );
        }
        self.pos += 1;
        true
    }

    fn para(&mut self) -> Option<Block> {
        let inlines = self.inlines()?;
        Some(Block::Para(trim(inlines)))
    }

    /// One or more inline lines/macros, separated by spaces.
    fn inlines(&mut self) -> Option<Vec<Inline>> {
        let mut pieces = Vec::new();
        while let Some(inline) = self.inline() {
            pieces.push(inline);
        }
        (!pieces.is_empty()).then(|| join(pieces, &[Inline::Space]))
    }

    fn inline(&mut self) -> Option<Vec<Inline>> {
        let start = self.pos;
        let (name, args) = match self.peek()? {
            Token::Text(parts) => {
                self.pos += 1;
                return Some(line_parts_to_inlines(parts));
            }
            Token::Empty | Token::Table(_) => return None,
            Token::Control { name, args, .. } => (name.as_str(), args.as_slice()),
        };
        let result = match name {
            "UR" => self.link(args, "UE", ""),
            "MT" => self.link(args, "ME", "mailto:"),
            "B" => self.font_macro(args, Inline::Strong),
            "I" => self.font_macro(args, Inline::Emph),
            "br" => {
                self.pos += 1;
                Some(vec![Inline::LineBreak])
            }
            "BI" => self.alternating(args, &[Some(Inline::Strong), Some(Inline::Emph)]),
            "IB" => self.alternating(args, &[Some(Inline::Emph), Some(Inline::Strong)]),
            "IR" => self.alternating(args, &[Some(Inline::Emph), None]),
            "RI" => self.alternating(args, &[None, Some(Inline::Emph)]),
            "BR" => self.alternating(args, &[Some(Inline::Strong), None]),
            "RB" => self.alternating(args, &[None, Some(Inline::Strong)]),
            "SY" => {
                self.pos += 1;
                Some(extract_spaces(join_args(args), Inline::Strong))
            }
            "YS" => {
                self.pos += 1;
                Some(Vec::new())
            }
            "OP" => {
                self.pos += 1;
                Some(option_synopsis(args))
            }
            _ => None,
        };
        if result.is_none() {
            self.pos = start;
        }
        result
    }

    fn font_macro(&mut self, args: &[Arg], wrap: Wrap) -> Option<Vec<Inline>> {
        if !args.is_empty() {
            self.pos += 1;
            return Some(extract_spaces(join_args(args), wrap));
        }
        match self.tokens.get(self.pos + 1) {
            Some(Token::Text(parts)) => {
                self.pos += 2;
                Some(extract_spaces(line_parts_to_inlines(parts), wrap))
            }
            _ => None,
        }
    }

    fn alternating(&mut self, args: &[Arg], fonts: &[Option<Wrap>]) -> Option<Vec<Inline>> {
        self.pos += 1;
        let pieces = args
            .iter()
            .zip(fonts.iter().cycle())
            .map(|(arg, font)| {
                let inlines = line_parts_to_inlines(arg);
                match font {
                    Some(wrap) => vec![wrap(inlines)],
                    None => inlines,
                }
            })
            .collect();
        Some(concat(pieces))
    }

    /// `.UR`/`.MT` text lines, closed by `.UE`/`.ME`; text after the closing
    /// macro (usually punctuation) follows the link without a space.
    fn link(&mut self, args: &[Arg], end: &str, prefix: &str) -> Option<Vec<Inline>> {
        self.pos += 1;
        let mut pieces = Vec::new();
        while let Some(Token::Text(parts)) = self.peek() {
            pieces.push(line_parts_to_inlines(parts));
            self.pos += 1;
        }
        let (name, end_args) = self.control()?;
        if name != end {
            return None;
        }
        let url = match args.first() {
            Some(arg) => format!("{prefix}{}", parts_text(arg)),
            None => String::new(),
        };
        let trailing = end_args
            .first()
            .map(|arg| line_parts_to_inlines(arg))
            .unwrap_or_default();
        self.pos += 1;
        Some(concat(vec![
            vec![Inline::Link(
                Attr::empty(),
                concat(pieces),
                Target {
                    url,
                    title: String::new(),
                },
            )],
            trailing,
        ]))
    }

    fn code_block(&mut self) -> Option<Block> {
        let start = self.pos;
        if self.at_bare_ip() {
            self.pos += 1;
        }
        let end = match self.control() {
            Some(("nf", _)) => "fi",
            Some(("EX", _)) => "EE",
            _ => {
                self.pos = start;
                return None;
            }
        };
        self.pos += 1;
        let mut lines: Vec<String> = Vec::new();
        while let Some(token) = self.peek() {
            match token {
                Token::Empty => {
                    lines.push(String::new());
                    self.pos += 1;
                }
                Token::Text(parts) => {
                    // Lines holding only font changes add nothing.
                    let line = parts_text(parts);
                    if !line.is_empty() {
                        lines.push(line);
                    }
                    self.pos += 1;
                }
                // The reference renders a table inside no-fill text as a
                // placeholder line.
                Token::Table(_) => {
                    lines.push("TABLE".to_owned());
                    self.pos += 1;
                }
                Token::Control { name, .. } => {
                    if name == end {
                        self.pos += 1;
                        break;
                    }
                    if name == "SH" || name == "SS" {
                        break;
                    }
                    // Only `.PP` (not `.LP` or `.P`) leaves a blank line.
                    if name == "PP" {
                        lines.push(String::new());
                        self.pos += 1;
                    } else if let Some(inlines) = self.inline() {
                        lines.push(stringify(&inlines));
                    } else {
                        self.skip_control();
                    }
                }
            }
        }
        Some(Block::CodeBlock(Attr::empty(), lines.join("\n")))
    }

    fn block_quote(&mut self) -> Option<Block> {
        if self.at_control(&["RS"]) {
            return self.indented_blocks().map(Block::BlockQuote);
        }
        if !self.at_bare_ip() {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        let Some(first) = self.para() else {
            self.pos = start;
            return None;
        };
        let mut blocks = vec![first];
        // Each continuation is exactly one empty line (or `.sp`) followed by
        // a paragraph or a no-fill block.
        loop {
            let save = self.pos;
            if !matches!(self.peek(), Some(Token::Empty)) {
                break;
            }
            self.pos += 1;
            match self.code_block().or_else(|| self.para()) {
                Some(block) => blocks.push(block),
                None => {
                    self.pos = save;
                    break;
                }
            }
        }
        Some(Block::BlockQuote(blocks))
    }

    /// Blocks from `.RS` up to the matching `.RE`, a section heading, or the
    /// end of input.
    fn indented_blocks(&mut self) -> Option<Vec<Block>> {
        if !self.enter() {
            return None;
        }
        self.pos += 1;
        let mut blocks = Vec::new();
        while self.pos < self.tokens.len() {
            if self.at_control(&["RE"]) {
                self.pos += 1;
                break;
            }
            if self.at_control(&["SH", "SS"]) {
                break;
            }
            match self.block(true) {
                Some(parsed) => blocks.extend(parsed),
                None => break,
            }
        }
        self.leave();
        Some(blocks)
    }

    /// Blocks that extend a list item or `.TP` definition. Returns the blocks
    /// and whether any continuation matched.
    fn continuations(&mut self) -> Result<(Vec<Block>, bool), ItemFailure> {
        let mut blocks = Vec::new();
        let mut matched = false;
        loop {
            let save = self.pos;
            self.skip_empty_lines();
            if self.at_control(&["RS"]) {
                match self.indented_blocks() {
                    Some(inner) => blocks.extend(inner),
                    None => return Err(ItemFailure),
                }
            } else if self.at_bare_ip() {
                self.pos += 1;
                match self.para() {
                    Some(block) => blocks.push(block),
                    None => return Err(ItemFailure),
                }
            } else if let Some(block) = self.code_block() {
                blocks.push(block);
            } else if let Some(block) = self.table() {
                blocks.push(block);
            } else if let Some(block) = self.para() {
                blocks.push(block);
            } else if self
                .control()
                .is_some_and(|(name, _)| !ENDS_ITEM.contains(&name))
            {
                // Requests without a block meaning are skipped inside items.
                self.skip_control();
            } else {
                self.pos = save;
                return Ok((blocks, matched));
            }
            matched = true;
        }
    }

    fn list(&mut self) -> Option<Block> {
        if !self.enter() {
            return None;
        }
        let result = self.list_inner();
        self.leave();
        result
    }

    fn list_inner(&mut self) -> Option<Block> {
        let (kind, first) = self.list_item(None)?;
        let mut items = vec![(kind.clone(), first)];
        loop {
            let save = self.pos;
            self.skip_empty_lines();
            match self.list_item(Some(&kind)) {
                Some(item) => items.push(item),
                None => {
                    self.pos = save;
                    break;
                }
            }
        }
        Some(match kind {
            ItemKind::Bullet => {
                Block::BulletList(items.into_iter().map(|(_, blocks)| blocks).collect())
            }
            ItemKind::Ordered(attributes) => Block::OrderedList(
                attributes,
                items.into_iter().map(|(_, blocks)| blocks).collect(),
            ),
            ItemKind::Definition(_) => Block::DefinitionList(
                items
                    .into_iter()
                    .map(|(kind, blocks)| match kind {
                        ItemKind::Definition(term) => (term, vec![blocks]),
                        _ => (Vec::new(), vec![blocks]),
                    })
                    .collect(),
            ),
        })
    }

    fn list_item(&mut self, previous: Option<&ItemKind>) -> Option<(ItemKind, Vec<Block>)> {
        let Some(("IP", [marker, ..])) = self.control() else {
            return None;
        };
        let kind = classify_marker(marker);
        if previous.is_some_and(|previous| !kind.continues(previous)) {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        self.skip_empty_lines();
        let inlines = self.inlines().unwrap_or_default();
        let Ok((continuations, _)) = self.continuations() else {
            self.pos = start;
            return None;
        };
        // Unlike other paragraphs, an `.IP` item's first paragraph keeps
        // edge spaces.
        let mut blocks = vec![Block::Para(inlines)];
        blocks.extend(continuations);
        Some((kind, blocks))
    }

    fn definition_list(&mut self) -> Option<Block> {
        if !self.enter() {
            return None;
        }
        let result = self.definition_list_inner();
        self.leave();
        result
    }

    fn definition_list_inner(&mut self) -> Option<Block> {
        let mut items = vec![self.definition_item()?];
        loop {
            let save = self.pos;
            self.skip_empty_lines();
            match self.definition_item() {
                Some(item) => items.push(item),
                None => {
                    self.pos = save;
                    break;
                }
            }
        }
        Some(Block::DefinitionList(items))
    }

    fn definition_item(&mut self) -> Option<(Vec<Inline>, Vec<Vec<Block>>)> {
        if !self.at_control(&["TP"]) {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        self.skip_empty_lines();
        let Some(term) = self.inline() else {
            self.pos = start;
            return None;
        };
        let mut terms = vec![term];
        loop {
            let save = self.pos;
            if !self.at_control(&["TQ"]) {
                break;
            }
            self.pos += 1;
            match self.inline() {
                Some(term) => terms.push(term),
                None => {
                    self.pos = save;
                    break;
                }
            }
        }
        self.skip_empty_lines();
        let first = self.block(false);
        if self.too_deep {
            return None;
        }
        let Ok((continuations, matched)) = self.continuations() else {
            self.pos = start;
            return None;
        };
        if first.is_none() && !matched {
            self.pos = start;
            return None;
        }
        let mut blocks = first.unwrap_or_default();
        blocks.extend(continuations);
        Some((join(terms, &[Inline::LineBreak]), vec![blocks]))
    }
}

fn join_args(args: &[Arg]) -> Vec<Inline> {
    join(
        args.iter().map(|arg| line_parts_to_inlines(arg)).collect(),
        &[Inline::Space],
    )
}

/// `.OP flag [arg...]`: ` [ ` **flag** ` arg ]`.
fn option_synopsis(args: &[Arg]) -> Vec<Inline> {
    let Some((flag, rest)) = args.split_first() else {
        return Vec::new();
    };
    let mut pieces = vec![
        vec![Inline::Space, Inline::Str("[".into()), Inline::Space],
        extract_spaces(line_parts_to_inlines(flag), Inline::Strong),
    ];
    for arg in rest {
        pieces.push(vec![Inline::Space]);
        pieces.push(line_parts_to_inlines(arg));
    }
    pieces.push(vec![Inline::Space, Inline::Str("]".into())]);
    concat(pieces)
}

fn classify_marker(marker: &[Part]) -> ItemKind {
    let marker = parts_text(marker);
    let delimited = marker.contains('.') || marker.contains(')');
    let candidate = if delimited {
        marker.clone()
    } else {
        format!("{marker}.")
    };
    if let Some(mut attributes) = ordered_marker(&candidate) {
        if !delimited {
            attributes.delimiter = ListNumberDelimiter::DefaultDelim;
        }
        return ItemKind::Ordered(attributes);
    }
    if matches!(marker.as_str(), "\u{00B7}" | "*" | "-" | "+") {
        return ItemKind::Bullet;
    }
    // Font changes in an `.IP` tag are dropped by the reference.
    ItemKind::Definition(text(&marker))
}

/// Pandoc's ordered list marker grammar: a number form (decimal, `#`, `i`,
/// a letter, or a roman numeral) inside `N.`, `N)` or `(N)`. Text after the
/// marker is ignored.
fn ordered_marker(text: &str) -> Option<ListAttributes> {
    let chars: Vec<char> = text.chars().collect();
    let attributes = |start, style, delimiter| ListAttributes {
        start,
        style,
        delimiter,
    };
    // As observed in the reference, a period marker may also follow an
    // opening parenthesis: `(1.1)` is a decimal list with a period.
    for (open, close, delimiter) in [
        (false, '.', ListNumberDelimiter::Period),
        (true, '.', ListNumberDelimiter::Period),
        (false, ')', ListNumberDelimiter::OneParen),
        (true, ')', ListNumberDelimiter::TwoParens),
    ] {
        let body = if open {
            match chars.split_first() {
                Some(('(', rest)) => rest,
                _ => continue,
            }
        } else {
            &chars[..]
        };
        for number in NUMBER_FORMS {
            if let Some((start, style, used)) = number(body) {
                if body.get(used) == Some(&close) {
                    let delimiter = if style == ListNumberStyle::DefaultStyle
                        && delimiter == ListNumberDelimiter::Period
                    {
                        ListNumberDelimiter::DefaultDelim
                    } else {
                        delimiter
                    };
                    return Some(attributes(start, style, delimiter));
                }
            }
        }
    }
    None
}

type NumberForm = fn(&[char]) -> Option<(i64, ListNumberStyle, usize)>;

const NUMBER_FORMS: [NumberForm; 8] = [
    |chars| {
        let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        let text: String = chars[..digits].iter().collect();
        Some((text.parse().unwrap_or(1), ListNumberStyle::Decimal, digits))
    },
    |chars| (chars.first() == Some(&'#')).then_some((1, ListNumberStyle::DefaultStyle, 1)),
    // Example markers (`@label`) always start at 1: each tag is parsed alone.
    |chars| {
        if chars.first() != Some(&'@') {
            return None;
        }
        // Label characters are alphanumerics, plus `_` or `-` only when an
        // alphanumeric follows.
        let mut used = 1;
        while let Some(&character) = chars.get(used) {
            let joins = matches!(character, '_' | '-')
                && chars
                    .get(used + 1)
                    .is_some_and(|next| super::unicode::is_alpha_num(*next));
            if super::unicode::is_alpha_num(character) || joins {
                used += 1;
            } else {
                break;
            }
        }
        Some((1, ListNumberStyle::Example, used))
    },
    |chars| match chars.first() {
        Some('i') => Some((1, ListNumberStyle::LowerRoman, 1)),
        Some('I') => Some((1, ListNumberStyle::UpperRoman, 1)),
        _ => None,
    },
    |chars| {
        let letter = chars.first().filter(|c| c.is_ascii_lowercase())?;
        Some((
            i64::from(*letter as u8 - b'a' + 1),
            ListNumberStyle::LowerAlpha,
            1,
        ))
    },
    |chars| roman(chars, false).map(|(value, used)| (value, ListNumberStyle::LowerRoman, used)),
    |chars| {
        let letter = chars.first().filter(|c| c.is_ascii_uppercase())?;
        Some((
            i64::from(*letter as u8 - b'A' + 1),
            ListNumberStyle::UpperAlpha,
            1,
        ))
    },
    |chars| roman(chars, true).map(|(value, used)| (value, ListNumberStyle::UpperRoman, used)),
];

/// Pandoc's roman numeral grammar; returns the value and characters used.
fn roman(chars: &[char], upper: bool) -> Option<(i64, usize)> {
    let digit = |letter: char| {
        if upper {
            letter
        } else {
            letter.to_ascii_lowercase()
        }
    };
    let mut pos = 0;
    let is = |pos: usize, letter: char| chars.get(pos) == Some(&digit(letter));
    if !"IVXLCDM".chars().any(|letter| is(0, letter)) {
        return None;
    }
    let mut total = 0;
    let many = |pos: &mut usize, letter: char, value: i64, total: &mut i64| {
        while is(*pos, letter) {
            *pos += 1;
            *total += value;
        }
    };
    let pair = |pos: &mut usize, first: char, second: char, value: i64, total: &mut i64| {
        if is(*pos, first) && is(*pos + 1, second) {
            *pos += 2;
            *total += value;
        }
    };
    let single = |pos: &mut usize, letter: char, value: i64, total: &mut i64| {
        if is(*pos, letter) {
            *pos += 1;
            *total += value;
        }
    };
    many(&mut pos, 'M', 1000, &mut total);
    pair(&mut pos, 'C', 'M', 900, &mut total);
    single(&mut pos, 'D', 500, &mut total);
    pair(&mut pos, 'C', 'D', 400, &mut total);
    many(&mut pos, 'C', 100, &mut total);
    pair(&mut pos, 'X', 'C', 90, &mut total);
    single(&mut pos, 'L', 50, &mut total);
    pair(&mut pos, 'X', 'L', 40, &mut total);
    many(&mut pos, 'X', 10, &mut total);
    pair(&mut pos, 'I', 'X', 9, &mut total);
    single(&mut pos, 'V', 5, &mut total);
    pair(&mut pos, 'I', 'V', 4, &mut total);
    many(&mut pos, 'I', 1, &mut total);
    (total > 0).then_some((total, pos))
}

fn empty_cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: folio_core::model::Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}
