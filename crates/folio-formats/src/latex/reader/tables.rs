//! `tabular` and its relatives.
use super::error;
use super::input::Input;
use super::parser::{Miss, Parsed, Parser, Scope};
use super::tokens::{Kind, Token};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Row, Table, TableBody, TableFoot, TableHead,
};
use std::collections::{HashMap, HashSet};

/// A column with the tokens its declaration puts around every cell.
#[derive(Clone)]
struct Column {
    specification: ColumnSpec,
    before: Vec<Token>,
    after: Vec<Token>,
}

const MAX_COLUMNS: usize = 1000;
const MAX_CELLS: usize = 1_000_000;
/// Tables inside each other would double the warnings at each level.
const MAX_REPEATED_MISTAKES: usize = 1_000;

impl Parser<'_> {
    /// The table after `\begin{name}`, up to and including its end.
    pub(super) fn tabular(&mut self, name: &str) -> Parsed<Table> {
        if matches!(name, "tabular*" | "tabularx") {
            self.declaration_group()?;
        }
        self.option_tokens()?;
        let declaration = self.declaration_group()?;
        let columns = self.columns(declaration, true)?;
        self.table_caption()?;
        self.rules()?;
        let mut head = Vec::new();
        let mut has_head = false;
        let mut rows = Vec::new();
        let mistakes = self.mistakes.len();
        while !self.at_end()? {
            rows.push(self.row(&columns)?);
            self.table_cells += columns.len();
            if self.table_cells > MAX_CELLS {
                return Err(Miss::Fatal(error(format!(
                    "tables exceed {MAX_CELLS} cells"
                ))));
            }
            if self.rules()? && rows.len() == 1 && !has_head {
                head = std::mem::take(&mut rows);
                has_head = true;
            } else if rows.len() == 1 && !has_head {
                // Pandoc first reads the row as a head, in vain.
                self.repeat_mistakes(mistakes);
            }
        }
        self.end(name)?;
        plain_cells(head.iter_mut().chain(&mut rows).flatten());
        let count = columns.len();
        Ok(Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: columns
                .into_iter()
                .map(|column| column.specification)
                .collect(),
            head: TableHead {
                attr: Attr::empty(),
                rows: fit_rows(head, count),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: fit_rows(rows, count),
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        })
    }

    /// The tokens of a group as written. `\bgroup` and `\egroup`
    /// can stand for the braces around it.
    fn declaration_group(&mut self) -> Parsed<Vec<Token>> {
        self.skip_raw_spaces()?;
        self.open_group()?;
        let mut depth = 0usize;
        let mut tokens = Vec::new();
        loop {
            let Some(token) = self.next_raw()? else {
                return self.unexpected();
            };
            let is_mark = self.name(token) == "egroup";
            self.met_marks |= is_mark;
            if token.is(&self.text, '{') {
                depth += 1;
            } else if token.is(&self.text, '}') {
                if depth == 0 {
                    return Ok(tokens);
                }
                depth -= 1;
            } else if is_mark && self.mixes_marks && depth == 0 {
                // Pandoc drops the text of a table that starts with a `}`.
                self.skip_raw_spaces()?;
                if self.peek_is('}')? {
                    return self.unexpected();
                }
                return Ok(tokens);
            }
            tokens.push(token);
        }
    }

    /// Report the mistakes after the first `count` once more, as Pandoc does
    /// when it reads something twice.
    fn repeat_mistakes(&mut self, count: usize) {
        if self.mistakes.len() < MAX_REPEATED_MISTAKES {
            self.mistakes.extend_from_within(count..);
        }
    }

    fn at_end(&mut self) -> Parsed<bool> {
        self.skip_white()?;
        Ok(self.peek_name()? == "end" && !self.at_unpaired()?)
    }

    /// Whether a `\begin` or `\end` without a partner follows.
    fn at_unpaired(&mut self) -> Parsed<bool> {
        Ok(self
            .peek()?
            .is_some_and(|token| self.unpaired.contains(&token.start())))
    }

    /// A caption and a row end before the first rule or row.
    fn table_caption(&mut self) -> Parsed<()> {
        self.skip_white()?;
        if self.peek_name()? == "caption" {
            self.block_command("caption")?;
        }
        self.row_end()?;
        Ok(())
    }

    /// Consume rules between rows. Returns whether there were any.
    fn rules(&mut self) -> Parsed<bool> {
        let mut found = false;
        loop {
            self.skip_white()?;
            if !matches!(
                self.peek_name()?.as_str(),
                "hline"
                    | "toprule"
                    | "midrule"
                    | "bottomrule"
                    | "cline"
                    | "cmidrule"
                    | "endhead"
                    | "endfirsthead"
            ) {
                return Ok(found);
            }
            found = true;
            self.next_raw()?;
            self.option_tokens()?;
            self.attempt(|parser| {
                parser.expect('(')?;
                parser.verbatim_until(None, ')', false)
            })?;
        }
    }

    fn columns(&mut self, declaration: Vec<Token>, may_repeat: bool) -> Parsed<Vec<Column>> {
        let scope = self.group_scope();
        self.parse_tokens(declaration, scope, |parser| {
            let mut columns: Vec<Column> = Vec::new();
            let mut before = None;
            loop {
                parser.skip_raw_spaces()?;
                let Some(token) = parser.next_raw()? else {
                    break;
                };
                // Column letters may be run together in one word.
                let text = token.text(&parser.text).to_owned();
                if token.kind == Kind::Word && text.chars().count() > 1 {
                    let split = token.start() + text.chars().next().map_or(1, char::len_utf8);
                    let first = super::tokens::lex(&parser.text, token.start(), split);
                    let rest = super::tokens::lex(&parser.text, split, token.end());
                    parser.input.push(rest);
                    parser.input.push(first);
                    continue;
                }
                let alignment = match text.as_str() {
                    "l" | "p" | "m" | "b" | "X" => Alignment::Left,
                    "r" => Alignment::Right,
                    "c" => Alignment::Center,
                    _ if before.is_some() => return parser.unexpected(),
                    "|" => continue,
                    "@" => {
                        parser.group_tokens()?;
                        continue;
                    }
                    ">" => {
                        before = Some(parser.group_tokens()?);
                        continue;
                    }
                    "*" if may_repeat => {
                        let count = parser.raw_argument()?;
                        let count = parser.source(&count);
                        let repeated = parser.raw_argument()?;
                        let Ok(count) = count.trim().parse::<usize>() else {
                            return parser.miss("expected a number of columns");
                        };
                        let repeated = parser.columns(repeated, false)?;
                        if columns.len() + repeated.len().saturating_mul(count) > MAX_COLUMNS {
                            return parser.miss("too many table columns");
                        }
                        for _ in 0..count {
                            columns.extend(repeated.iter().cloned());
                        }
                        continue;
                    }
                    _ => return parser.unexpected(),
                };
                let width = if matches!(text.as_str(), "p" | "m" | "b") {
                    if !parser.peek_is('{')? {
                        return parser.unexpected();
                    }
                    let width = parser.group_text()?;
                    width
                        .strip_suffix("\\linewidth")
                        .map(str::trim)
                        .filter(|width| width.starts_with(|ch: char| ch.is_ascii_digit()))
                        .and_then(|width| width.parse().ok())
                } else {
                    None
                };
                if columns.len() == MAX_COLUMNS {
                    return parser.miss("too many table columns");
                }
                columns.push(Column {
                    specification: ColumnSpec { alignment, width },
                    before: before.take().unwrap_or_default(),
                    after: if parser.accept('<')? {
                        parser.group_tokens()?
                    } else {
                        Vec::new()
                    },
                });
            }
            Ok(columns)
        })
    }

    fn row_end(&mut self) -> Parsed<bool> {
        self.skip_white()?;
        let name = self.peek_name()?;
        if name != "\\" && name != "tabularnewline" {
            return Ok(false);
        }
        self.next_raw()?;
        self.option_tokens()?;
        Ok(true)
    }

    fn row(&mut self, columns: &[Column]) -> Parsed<Vec<Cell>> {
        if columns.is_empty() {
            return self.miss("expected table columns");
        }
        let mut cells: Vec<Cell> = Vec::new();
        for column in columns {
            let start = self.next_place();
            let tokens = self.cell_tokens()?;
            let place = (start, self.next_place());
            cells.push(self.cell(tokens, place, column)?);
            if !self.accept('&')? {
                break;
            }
        }
        for column in &columns[cells.len()..] {
            if column.before.is_empty() && column.after.is_empty() {
                continue;
            }
            // Column text also appears in cells that the row leaves out.
            if cells.iter().all(|cell| cell.column_span == 1) {
                let end = self.next_place();
                cells.push(self.cell(Vec::new(), (end, end), column)?);
            }
        }
        if !self.row_end()? && !self.at_end()? {
            return self.unexpected();
        }
        Ok(cells)
    }

    /// The tokens of a cell, up to a separator outside math and environments,
    /// which is not consumed. As in the reference, braces do not protect a
    /// separator.
    fn cell_tokens(&mut self) -> Parsed<Vec<Token>> {
        let mut environments = 0usize;
        let mut math = false;
        let mut tokens = Vec::new();
        while let Some(token) = self.peek()? {
            if !math && self.at_unpaired()? {
                // Pandoc drops the rest of the cell with it.
                self.next_raw()?;
                self.group_tokens()?;
                continue;
            }
            let name = self.name(token);
            let separates =
                token.is(&self.text, '&') || matches!(name, "\\" | "tabularnewline" | "end");
            if environments == 0 && !math && separates {
                return Ok(tokens);
            }
            match name {
                "verb" | "Verb" | "lstinline" if !self.next_is_group(token) => {
                    let ((), code) = self.recorded_tokens(|parser| {
                        parser.next_raw()?;
                        parser.option_tokens()?;
                        let delimiter = parser.single_token()?;
                        let delimiter = delimiter.text(&parser.text).chars().next();
                        parser
                            .verbatim_until(None, delimiter.unwrap_or('|'), false)
                            .map(drop)
                    })?;
                    tokens.extend(code);
                    continue;
                }
                "parbox" => {
                    let ((), content) = self.recorded_tokens(|parser| {
                        parser.next_raw()?;
                        while parser.option_tokens()?.is_some() {}
                        parser.group_tokens()?;
                        parser.group_tokens().map(drop)
                    })?;
                    tokens.extend(content);
                    continue;
                }
                "begin" => {
                    let ((), verbatim) = self.recorded_tokens(Self::skip_verbatim)?;
                    if verbatim.is_empty() {
                        environments += 1;
                    } else {
                        tokens.extend(verbatim);
                        continue;
                    }
                }
                "end" => environments = environments.saturating_sub(1),
                _ if token.is(&self.text, '$') => {
                    math = !math;
                    self.next_raw()?;
                    tokens.push(token);
                    // `$$` opens or closes display math at once.
                    if self.peek_is('$')?
                        && let Some(second) = self.next_raw()?
                    {
                        tokens.push(second);
                    }
                    continue;
                }
                _ => {}
            }
            self.next_raw()?;
            tokens.push(token);
        }
        Ok(tokens)
    }

    /// Consume an environment whose content is not to be expanded, if one
    /// begins here.
    fn skip_verbatim(&mut self) -> Parsed<()> {
        self.attempt(|parser| {
            let name = parser.begin()?;
            if is_verbatim(&name) {
                parser.verbatim_body(&name).map(drop)
            } else {
                parser.unexpected()
            }
        })?;
        Ok(())
    }

    fn next_is_group(&self, token: Token) -> bool {
        self.text[token.end().min(self.text.len())..].starts_with('{')
    }

    /// A cell of `tokens`, which start and end at `place`.
    fn cell(
        &mut self,
        mut tokens: Vec<Token>,
        place: (usize, usize),
        column: &Column,
    ) -> Parsed<Cell> {
        let scope = Scope {
            cell: true,
            ..self.group_scope()
        };
        let mut spans = (1, 1);
        let mut alignment = Alignment::Default;
        let mut around = (column.before.clone(), column.after.clone());
        while let Some(span) =
            self.parse_tokens(tokens.clone(), scope, |parser| parser.span(spans))?
        {
            match span {
                Span::Columns(count, column_alignment, content) => {
                    spans.1 = count;
                    alignment = column_alignment;
                    around = (Vec::new(), Vec::new());
                    tokens = content;
                }
                Span::Rows(count, content) => {
                    spans.0 = count;
                    tokens = content;
                    if spans.1 == 1 {
                        // A column span inside a row span is not a cell.
                        break;
                    }
                }
            }
        }
        let mistakes = self.mistakes.len();
        let holds_environment = [&around.0, &tokens, &around.1]
            .into_iter()
            .flatten()
            .any(|token| self.name(*token) == "begin");
        // The tokens of the column come from before the cell.
        self.last_expansion = self.last_expansion.max(place.0);
        let last = tokens.last().filter(|_| around.1.is_empty()).copied();
        let mut input = Input::cell(around, tokens, place);
        if let Some(last) = last {
            input.set_end(self.place(last) + last.end() - last.start());
        }
        // Whatever a cell holds after its readable part is dropped.
        let blocks = self.parse_input(input, scope, |parser| {
            let blocks = parser.blocks()?;
            while parser.next_raw()?.is_some() {}
            Ok(blocks)
        })?;
        if holds_environment {
            // Pandoc first reads such a cell as text, in vain.
            self.repeat_mistakes(mistakes);
        }
        Ok(Cell {
            attr: Attr::empty(),
            alignment,
            row_span: spans.0,
            column_span: spans.1,
            blocks,
        })
    }

    /// The span command a cell starts with, given the row and column spans
    /// already known.
    fn span(&mut self, known: (i64, i64)) -> Parsed<Option<Span>> {
        self.skip_white()?;
        let name = self.peek_name()?;
        let expected =
            name == "multicolumn" && known == (1, 1) || name == "multirow" && known.0 == 1;
        if expected {
            return self.span_command().map(Some);
        }
        while self.next_raw()?.is_some() {}
        Ok(None)
    }

    /// `\multicolumn` or `\multirow` with nothing after it.
    fn span_command(&mut self) -> Parsed<Span> {
        let columns = self.accept_name("multicolumn")?;
        if !columns {
            self.next_raw()?;
        }
        self.option_tokens()?;
        let count = self.group_text()?;
        let Some(count) = count.parse::<i64>().ok().filter(|count| *count >= 1) else {
            return self.miss("expected a positive number");
        };
        let span = if columns {
            let declaration = self.group_tokens()?;
            let alignment = self.span_alignment(declaration)?;
            Span::Columns(count, alignment, self.group_tokens()?)
        } else {
            self.option_tokens()?;
            self.group_tokens()?;
            self.option_tokens()?;
            Span::Rows(count, self.group_tokens()?)
        };
        self.skip_white()?;
        if self.peek()?.is_some() {
            return self.unexpected();
        }
        Ok(span)
    }

    fn span_alignment(&mut self, declaration: Vec<Token>) -> Parsed<Alignment> {
        let declaration = self.source(&declaration);
        if declaration.contains(['@', '>', '<', '!']) {
            return self.miss("expected a column");
        }
        match declaration
            .trim_matches(|ch: char| ch == '|' || ch.is_whitespace())
            .chars()
            .next()
        {
            Some('l') => Ok(Alignment::Left),
            Some('c') => Ok(Alignment::Center),
            Some('r') => Ok(Alignment::Right),
            Some('p' | 'm' | 'b') => Ok(Alignment::Default),
            _ => self.miss("expected a column"),
        }
    }
}

/// Where a `\begin` or `\end` in a table has no partner before the table ends,
/// in one pass over the text.
pub(super) fn unpaired_in_tables(text: &str, tokens: &[Token]) -> HashSet<usize> {
    let mut unpaired = HashSet::new();
    let mut open: Vec<(String, usize)> = Vec::new();
    // Where the open tables are in `open`.
    let mut tables: Vec<usize> = Vec::new();
    // How many environments of each name are open.
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut verbatim: Option<String> = None;
    for (index, token) in tokens.iter().enumerate() {
        let command = token.name(text);
        if !matches!(command, "begin" | "end") {
            continue;
        }
        let Some(name) = environment_name(text, &tokens[index + 1..]) else {
            continue;
        };
        if let Some(outer) = &verbatim {
            if command == "end" && *outer == name {
                verbatim = None;
            }
            continue;
        }
        if command == "begin" {
            if is_verbatim(&name) {
                verbatim = Some(name);
                continue;
            }
            if is_table(&name) {
                tables.push(open.len());
            }
            *names.entry(name.clone()).or_default() += 1;
            open.push((name, token.start()));
            continue;
        }
        let partner = if names.get(&name).is_some_and(|count| *count > 0) {
            open.iter().rposition(|(outer, _)| *outer == name)
        } else {
            None
        };
        let table = tables.last().copied();
        let keep = match (partner, table) {
            (Some(partner), Some(table)) if partner >= table => {
                unpaired.extend(open[partner + 1..].iter().map(|(_, start)| *start));
                partner
            }
            // The table has no end.
            (Some(partner), _) => partner,
            (None, Some(_)) => {
                unpaired.insert(token.start());
                continue;
            }
            (None, None) => continue,
        };
        for (name, _) in open.drain(keep..) {
            if let Some(count) = names.get_mut(&name) {
                *count -= 1;
            }
        }
        while tables.last().is_some_and(|table| *table >= keep) {
            tables.pop();
        }
    }
    unpaired
}

/// The name in the braces that `tokens` start with.
fn environment_name(text: &str, tokens: &[Token]) -> Option<String> {
    let mut tokens = tokens.iter().skip_while(|token| token.kind == Kind::Space);
    tokens.next().filter(|token| token.is(text, '{'))?;
    let mut name = String::new();
    for token in tokens {
        if token.is(text, '}') {
            return Some(name.trim().to_owned());
        }
        if token.kind == Kind::Newline || name.len() > 256 {
            return None;
        }
        name.push_str(token.text(text));
    }
    None
}

fn is_table(name: &str) -> bool {
    matches!(
        name,
        "tabular" | "tabular*" | "tabularx" | "longtable" | "supertabular"
    )
}

/// Whether the content of an environment is not to be expanded.
fn is_verbatim(name: &str) -> bool {
    matches!(name, "verbatim" | "Verbatim" | "lstlisting" | "minted")
}

enum Span {
    Columns(i64, Alignment, Vec<Token>),
    Rows(i64, Vec<Token>),
}

/// Paragraphs become plain text when no cell holds more than one.
fn plain_cells<'a>(cells: impl Iterator<Item = &'a mut Cell>) {
    let cells: Vec<_> = cells.collect();
    if cells
        .iter()
        .all(|cell| matches!(cell.blocks.as_slice(), [] | [Block::Para(_)]))
    {
        for cell in cells {
            if let Some(block) = cell.blocks.first_mut()
                && let Block::Para(inlines) = block
            {
                *block = Block::Plain(std::mem::take(inlines));
            }
        }
    }
}

/// Lay cells out on a grid of `count` columns: cells below a row span are
/// dropped, spans are cut at the edges and missing cells are added.
fn fit_rows(rows: Vec<Vec<Cell>>, count: usize) -> Vec<Row> {
    let total = rows.len();
    let mut covered = vec![0usize; count];
    rows.into_iter()
        .enumerate()
        .map(|(index, source)| {
            let mut cells = Vec::new();
            let mut at = 0;
            for mut cell in source {
                if at >= count {
                    break;
                }
                let width = usize::try_from(cell.column_span)
                    .unwrap_or(1)
                    .min(count - at);
                if covered[at] > 0 {
                    at += covered[at..]
                        .iter()
                        .take(width)
                        .take_while(|rows| **rows > 0)
                        .count();
                    continue;
                }
                let end = at + width;
                let width = covered[at..end]
                    .iter()
                    .take_while(|rows| **rows == 0)
                    .count();
                let height = usize::try_from(cell.row_span)
                    .unwrap_or(1)
                    .min(total - index);
                covered[at..at + width].fill(height);
                cell.column_span = i64::try_from(width).unwrap_or(1);
                cell.row_span = i64::try_from(height).unwrap_or(1);
                cells.push(cell);
                at = end;
            }
            while at < count {
                if covered[at] == 0 {
                    covered[at] = 1;
                    cells.push(Cell {
                        attr: Attr::empty(),
                        alignment: Alignment::Default,
                        row_span: 1,
                        column_span: 1,
                        blocks: Vec::new(),
                    });
                }
                at += 1;
            }
            for rows in &mut covered {
                *rows = rows.saturating_sub(1);
            }
            Row {
                attr: Attr::empty(),
                cells,
            }
        })
        .collect()
}
