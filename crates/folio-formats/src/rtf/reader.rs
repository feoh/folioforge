//! Bounded reader for the text, fields, notes, and pictures used by RTF documents.
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, MediaReference,
    MediaStore, MetaValue, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::ConversionContext;

const FORMAT: &str = "rtf";
const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
const MAX_GROUP_DEPTH: usize = 256;

#[derive(Clone, Default)]
struct State {
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    superscript: bool,
    subscript: bool,
    unicode_fallback: usize,
    pending_high_surrogate: Option<u16>,
}

#[derive(Clone, Copy)]
enum Style {
    Strong,
    Emph,
    Underline,
    Strikeout,
    Superscript,
    Subscript,
}

pub struct RtfReader;

impl Reader for RtfReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "east_asian_line_breaks"
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(FORMAT, "source exceeds the 16 MiB limit"));
        }
        if source.iter().all(u8::is_ascii_whitespace) {
            return Ok(Document {
                api_version: vec![1, 23, 1, 2],
                ..Document::empty()
            });
        }
        let start = source
            .iter()
            .position(|byte| !byte.is_ascii_whitespace())
            .unwrap_or(source.len());
        if source.get(start..start + 5) != Some(b"{\\rtf") {
            return Err(FormatError::new(FORMAT, "expected an RTF document header"));
        }
        let mut parser = Parser {
            source,
            context,
            blocks: Vec::new(),
            paragraph: Vec::new(),
            metadata: Default::default(),
            media_references: Vec::new(),
            media: MediaStore::default(),
            fallback_remaining: 0,
            list_items: Vec::new(),
            paragraph_is_list: false,
            skip_list_space: false,
            table: None,
        };
        let end = parser.group_end(start, 0)?;
        let mut state = State::default();
        parser.parse_range(start + 1, end, &mut state, 1)?;
        parser.flush_paragraph();
        parser.finish_table();
        parser.finish_list();
        let document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata: parser.metadata,
            blocks: parser.blocks,
            media: parser.media,
            media_references: parser.media_references,
            ..Document::empty()
        };
        Ok(document)
    }
}

struct TableBuilder {
    rows: Vec<Row>,
    cells: Vec<Cell>,
    cell_blocks: Vec<Block>,
    columns: usize,
    in_row: bool,
}

struct Parser<'a, 'c> {
    source: &'a [u8],
    context: &'c mut ConversionContext,
    blocks: Vec<Block>,
    paragraph: Vec<Inline>,
    metadata: std::collections::BTreeMap<String, MetaValue>,
    media_references: Vec<MediaReference>,
    media: MediaStore,
    fallback_remaining: usize,
    list_items: Vec<Vec<Block>>,
    paragraph_is_list: bool,
    skip_list_space: bool,
    table: Option<TableBuilder>,
}

impl Parser<'_, '_> {
    fn parse_range(
        &mut self,
        mut index: usize,
        end: usize,
        state: &mut State,
        depth: usize,
    ) -> Result<(), FormatError> {
        if depth > MAX_GROUP_DEPTH {
            return Err(FormatError::new(
                FORMAT,
                "RTF group nesting exceeds the 256-level limit",
            ));
        }
        while index < end {
            match self.source[index] {
                b'{' => {
                    let group_end = self.group_end(index, depth)?;
                    let body_start = index + 1;
                    if let Some(destination) = self.destination(body_start, group_end) {
                        match destination.as_str() {
                            "info" => self.read_info(body_start, group_end)?,
                            "field" => self.read_field(body_start, group_end, state, depth + 1)?,
                            "footnote" => {
                                self.read_footnote(body_start, group_end, state, depth + 1)?
                            }
                            "pict" => self.read_picture(body_start, group_end)?,
                            "listtext" | "pntext" => self.read_list_marker(body_start, group_end),
                            _ => {}
                        }
                    } else {
                        let mut child_state = state.clone();
                        self.parse_range(body_start, group_end, &mut child_state, depth + 1)?;
                    }
                    index = group_end + 1;
                }
                b'\\' => {
                    index = self.control(index, end, state)?;
                }
                b'}' => return Err(FormatError::new(FORMAT, "unexpected closing brace")),
                b'\r' | b'\n' => index += 1,
                _ => {
                    let start = index;
                    while index < end
                        && !matches!(self.source[index], b'{' | b'}' | b'\\' | b'\r' | b'\n')
                    {
                        index += 1;
                    }
                    for byte in &self.source[start..index] {
                        if self.skip_list_space && byte.is_ascii_whitespace() {
                            continue;
                        }
                        self.skip_list_space = false;
                        if self.fallback_remaining > 0 {
                            self.fallback_remaining -= 1;
                        } else {
                            self.append_text(decode_byte(*byte), state);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn control(
        &mut self,
        slash: usize,
        end: usize,
        state: &mut State,
    ) -> Result<usize, FormatError> {
        let Some(&next) = self.source.get(slash + 1) else {
            return Err(FormatError::new(
                FORMAT,
                "trailing backslash in RTF control",
            ));
        };
        if next == b'\\' || next == b'{' || next == b'}' {
            if self.fallback_remaining > 0 {
                self.fallback_remaining -= 1;
            } else {
                self.append_text(char::from(next).to_string(), state);
            }
            return Ok(slash + 2);
        }
        if next == b'\'' {
            if slash + 3 >= end {
                return Err(FormatError::new(
                    FORMAT,
                    "truncated hexadecimal RTF character",
                ));
            }
            let value = u8::from_str_radix(
                std::str::from_utf8(&self.source[slash + 2..slash + 4]).unwrap_or(""),
                16,
            )
            .map_err(|_| FormatError::new(FORMAT, "invalid hexadecimal RTF character"))?;
            if self.fallback_remaining > 0 {
                self.fallback_remaining -= 1;
            } else {
                self.append_text(decode_byte(value), state);
            }
            return Ok(slash + 4);
        }
        if !next.is_ascii_alphabetic() {
            if self.fallback_remaining > 0 {
                self.fallback_remaining -= 1;
            } else {
                let value = match next {
                    b'~' => '\u{00a0}',
                    b'-' => '\u{00ad}',
                    b'_' => '\u{2011}',
                    _ => return Ok(slash + 2),
                };
                self.append_text(value.to_string(), state);
            }
            return Ok(slash + 2);
        }
        let mut cursor = slash + 1;
        while cursor < end && self.source[cursor].is_ascii_alphabetic() {
            cursor += 1;
        }
        let word = std::str::from_utf8(&self.source[slash + 1..cursor]).unwrap_or("");
        let sign_start = cursor;
        if cursor < end && matches!(self.source[cursor], b'-' | b'+') {
            cursor += 1;
        }
        let number_start = cursor;
        while cursor < end && self.source[cursor].is_ascii_digit() {
            cursor += 1;
        }
        let number = if cursor > number_start {
            std::str::from_utf8(&self.source[sign_start..cursor])
                .ok()
                .and_then(|v| v.parse::<i32>().ok())
        } else {
            None
        };
        if cursor < end && self.source[cursor] == b' ' {
            cursor += 1;
        }
        match word {
            "par" | "sect" => {
                if self
                    .table
                    .as_ref()
                    .is_some_and(|table| !table.in_row && !table.rows.is_empty())
                {
                    self.finish_table();
                }
                self.flush_paragraph();
            }
            "pard" => {
                if self.table.as_ref().is_some_and(|table| !table.in_row) {
                    self.finish_table();
                }
                self.paragraph_is_list = false;
            }
            "trowd" => {
                if self.table.is_none() {
                    self.table = Some(TableBuilder {
                        rows: Vec::new(),
                        cells: Vec::new(),
                        cell_blocks: Vec::new(),
                        columns: 0,
                        in_row: false,
                    });
                }
                if let Some(table) = &mut self.table {
                    table.in_row = true;
                    table.columns = 0;
                    table.cells.clear();
                    table.cell_blocks.clear();
                }
            }
            "cellx" => {
                if let Some(table) = &mut self.table {
                    table.columns = table.columns.saturating_add(1);
                }
            }
            "cell" => self.finish_cell(),
            "row" => self.finish_row(),
            "ls" => self.paragraph_is_list = number.is_some_and(|value| value != 0),
            "pntext" => self.paragraph_is_list = true,
            "line" => self.append_text("\n".to_owned(), state),
            "tab" => self.append_text("\t".to_owned(), state),
            "b" => state.bold = number != Some(0),
            "i" => state.italic = number != Some(0),
            "ul" | "ulnone" => state.underline = word == "ul" && number != Some(0),
            "strike" | "striked" => state.strikeout = number != Some(0),
            "super" => {
                state.superscript = true;
                state.subscript = false;
            }
            "sub" => {
                state.subscript = true;
                state.superscript = false;
            }
            "nosupersub" => {
                state.subscript = false;
                state.superscript = false;
            }
            "plain" => {
                state.bold = false;
                state.italic = false;
                state.underline = false;
                state.strikeout = false;
                state.superscript = false;
                state.subscript = false;
            }
            "uc" => state.unicode_fallback = number.unwrap_or(1).clamp(0, 16) as usize,
            "u" => {
                if let Some(value) = number {
                    self.append_unicode(value as i16 as u16, state);
                    self.fallback_remaining = state.unicode_fallback;
                }
            }
            "emdash" => self.append_text("—".to_owned(), state),
            "endash" => self.append_text("–".to_owned(), state),
            "bullet" => self.append_text("•".to_owned(), state),
            "lquote" => self.append_text("‘".to_owned(), state),
            "rquote" => self.append_text("’".to_owned(), state),
            "ldblquote" => self.append_text("“".to_owned(), state),
            "rdblquote" => self.append_text("”".to_owned(), state),
            _ => {}
        }
        Ok(cursor)
    }

    fn group_end(&self, start: usize, depth: usize) -> Result<usize, FormatError> {
        if depth > MAX_GROUP_DEPTH {
            return Err(FormatError::new(
                FORMAT,
                "RTF group nesting exceeds the 256-level limit",
            ));
        }
        let mut nesting = 0usize;
        let mut index = start;
        while index < self.source.len() {
            match self.source[index] {
                b'\\' => index = (index + 2).min(self.source.len()),
                b'{' => {
                    nesting += 1;
                    index += 1;
                }
                b'}' => {
                    nesting = nesting.saturating_sub(1);
                    if nesting == 0 {
                        return Ok(index);
                    }
                    index += 1;
                }
                _ => index += 1,
            }
        }
        Err(FormatError::new(
            FORMAT,
            "unexpected end of input (unclosed RTF group)",
        ))
    }

    fn destination(&self, start: usize, end: usize) -> Option<String> {
        let mut index = start;
        while index < end && self.source[index].is_ascii_whitespace() {
            index += 1;
        }
        if self.source.get(index) == Some(&b'\\') && self.source.get(index + 1) == Some(&b'*') {
            return Some("ignorable".to_owned());
        }
        if self.source.get(index) != Some(&b'\\') {
            return None;
        }
        index += 1;
        let word_start = index;
        while index < end && self.source[index].is_ascii_alphabetic() {
            index += 1;
        }
        let word = std::str::from_utf8(&self.source[word_start..index]).ok()?;
        const DESTINATIONS: &[&str] = &[
            "fonttbl",
            "colortbl",
            "stylesheet",
            "listtable",
            "listoverridetable",
            "generator",
            "xmlnstbl",
            "revtbl",
            "rsidtbl",
            "themedata",
            "colorschememapping",
            "filetbl",
            "object",
            "header",
            "footer",
            "headerl",
            "headerr",
            "footerl",
            "footerr",
            "listtext",
            "pntext",
        ];
        if word == "info"
            || word == "field"
            || word == "footnote"
            || word == "pict"
            || DESTINATIONS.contains(&word)
        {
            Some(word.to_owned())
        } else if word == "fldinst" || word == "fldrslt" {
            None
        } else if word == "*" {
            Some("ignorable".to_owned())
        } else {
            None
        }
    }

    fn append_text(&mut self, text: String, state: &State) {
        if text.is_empty() {
            return;
        }
        let styles = [
            (state.bold, Style::Strong),
            (state.italic, Style::Emph),
            (state.underline, Style::Underline),
            (state.strikeout, Style::Strikeout),
            (state.superscript, Style::Superscript),
            (state.subscript, Style::Subscript),
        ]
        .into_iter()
        .filter_map(|(active, style)| active.then_some(style))
        .collect::<Vec<_>>();
        for piece in split_text(&text) {
            push_styled(&mut self.paragraph, &styles, piece);
        }
    }

    fn append_unicode(&mut self, unit: u16, state: &mut State) {
        if (0xd800..=0xdbff).contains(&unit) {
            state.pending_high_surrogate = Some(unit);
        } else if (0xdc00..=0xdfff).contains(&unit) {
            if let Some(high) = state.pending_high_surrogate.take() {
                let scalar = 0x10000 + (((high as u32 - 0xd800) << 10) | (unit as u32 - 0xdc00));
                if let Some(character) = char::from_u32(scalar) {
                    self.append_text(character.to_string(), state);
                }
            } else {
                self.append_text('\u{fffd}'.to_string(), state);
            }
        } else {
            state.pending_high_surrogate = None;
            if let Some(character) = char::from_u32(unit as u32) {
                self.append_text(character.to_string(), state);
            }
        }
    }

    fn flush_paragraph(&mut self) {
        if self.paragraph.is_empty() {
            return;
        }
        let paragraph = Block::Para(std::mem::take(&mut self.paragraph));
        if let Some(table) = &mut self.table {
            if table.in_row {
                table.cell_blocks.push(paragraph);
                self.paragraph_is_list = false;
                return;
            }
        }
        if self.paragraph_is_list {
            self.list_items.push(vec![paragraph]);
        } else {
            self.finish_list();
            self.blocks.push(paragraph);
        }
        self.paragraph_is_list = false;
    }

    fn finish_cell(&mut self) {
        self.flush_paragraph();
        if let Some(table) = &mut self.table {
            if table.in_row {
                table.cells.push(Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: std::mem::take(&mut table.cell_blocks),
                });
            }
        }
    }

    fn finish_row(&mut self) {
        self.flush_paragraph();
        let Some(table) = &mut self.table else {
            return;
        };
        if !table.in_row {
            return;
        }
        if table.cells.len() < table.columns || !table.cell_blocks.is_empty() {
            table.cells.push(Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: std::mem::take(&mut table.cell_blocks),
            });
        }
        table.rows.push(Row {
            attr: Attr::empty(),
            cells: std::mem::take(&mut table.cells),
        });
        table.in_row = false;
    }

    fn finish_table(&mut self) {
        let Some(mut builder) = self.table.take() else {
            return;
        };
        if builder.in_row {
            if !builder.cells.is_empty() || !builder.cell_blocks.is_empty() {
                builder.cells.push(Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: std::mem::take(&mut builder.cell_blocks),
                });
            }
            builder.rows.push(Row {
                attr: Attr::empty(),
                cells: std::mem::take(&mut builder.cells),
            });
        }
        if builder.rows.is_empty() {
            return;
        }
        let columns = builder
            .rows
            .iter()
            .map(|row| row.cells.len())
            .max()
            .unwrap_or(1)
            .max(1);
        self.blocks.push(Block::Table(Box::new(Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: (0..columns)
                .map(|_| ColumnSpec {
                    alignment: Alignment::Default,
                    width: None,
                })
                .collect(),
            head: TableHead {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: builder.rows,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        })));
    }

    fn finish_list(&mut self) {
        if self.list_items.is_empty() {
            return;
        }
        self.blocks
            .push(Block::BulletList(std::mem::take(&mut self.list_items)));
    }

    fn read_list_marker(&mut self, _start: usize, _end: usize) {
        self.paragraph_is_list = true;
        self.skip_list_space = true;
    }

    fn read_info(&mut self, start: usize, end: usize) -> Result<(), FormatError> {
        for name in ["title", "author", "subject", "keywords", "comment", "date"] {
            if let Some((payload_start, payload_end)) =
                find_destination(self.source, start, end, name)
            {
                let value = decode_plain(&self.source[payload_start..payload_end]);
                if !value.trim().is_empty() {
                    self.metadata.insert(
                        name.to_owned(),
                        MetaValue::Inlines(split_text(value.trim())),
                    );
                }
            }
        }
        Ok(())
    }

    fn read_field(
        &mut self,
        start: usize,
        end: usize,
        _state: &mut State,
        _depth: usize,
    ) -> Result<(), FormatError> {
        let Some((instruction_start, instruction_end)) =
            find_destination(self.source, start, end, "fldinst")
        else {
            return Ok(());
        };
        let Some((result_start, result_end)) = find_destination(self.source, start, end, "fldrslt")
        else {
            return Ok(());
        };
        let instruction = decode_plain(&self.source[instruction_start..instruction_end]);
        let Some(url) = hyperlink_target(&instruction) else {
            return Ok(());
        };
        let label = split_text(decode_plain(&self.source[result_start..result_end]).trim());
        if !label.is_empty() {
            self.paragraph.push(Inline::Link(
                folio_core::model::Attr::empty(),
                label,
                Target {
                    url,
                    title: String::new(),
                },
            ));
        }
        Ok(())
    }

    fn read_footnote(
        &mut self,
        start: usize,
        end: usize,
        _state: &mut State,
        _depth: usize,
    ) -> Result<(), FormatError> {
        let content_start = skip_group_header(self.source, start, end);
        let body = decode_plain(&self.source[content_start..end]);
        let inlines = split_text(body.trim());
        if !inlines.is_empty() {
            self.paragraph
                .push(Inline::Note(vec![Block::Para(inlines)]));
        }
        Ok(())
    }

    fn read_picture(&mut self, start: usize, end: usize) -> Result<(), FormatError> {
        let body = &self.source[start..end];
        let mime = if contains_word(body, b"jpegblip") {
            "image/jpeg"
        } else if contains_word(body, b"pngblip") {
            "image/png"
        } else {
            return Ok(());
        };
        let extension = if mime == "image/jpeg" { "jpg" } else { "png" };
        let hex_start = picture_payload_start(body).unwrap_or(body.len());
        let hex = body[hex_start..]
            .iter()
            .copied()
            .filter(|byte| byte.is_ascii_hexdigit())
            .collect::<Vec<_>>();
        if hex.is_empty() || hex.len() % 2 != 0 {
            return Ok(());
        }
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        for pair in hex.chunks_exact(2) {
            let value = u8::from_str_radix(std::str::from_utf8(pair).unwrap_or("00"), 16)
                .map_err(|_| FormatError::new(FORMAT, "invalid hexadecimal picture data"))?;
            bytes.push(value);
        }
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(FormatError::new(FORMAT, "picture exceeds the 8 MiB limit"));
        }
        let digest = sha1_hex(&bytes);
        let logical_path = format!("{digest}.{extension}");
        let asset = self
            .context
            .register_internal(logical_path.clone(), Some(mime.to_owned()), bytes)
            .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        self.media
            .insert(asset.clone())
            .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        self.media_references.push(MediaReference {
            logical_path: logical_path.clone(),
            digest: asset.digest,
        });
        self.paragraph.push(Inline::Image(
            folio_core::model::Attr::empty(),
            vec![Inline::Str("image".to_owned())],
            Target {
                url: logical_path,
                title: String::new(),
            },
        ));
        Ok(())
    }
}

fn split_text(text: &str) -> Vec<Inline> {
    let mut result = Vec::new();
    let mut word = String::new();
    for character in text.chars() {
        if character.is_whitespace() {
            if !word.is_empty() {
                result.push(Inline::Str(std::mem::take(&mut word)));
            }
            match character {
                '\n' | '\r' => result.push(Inline::LineBreak),
                '\t' => result.push(Inline::Str("\\t".to_owned())),
                _ => result.push(Inline::Space),
            }
        } else {
            word.push(character);
        }
    }
    if !word.is_empty() {
        result.push(Inline::Str(word));
    }
    result
}

fn push_styled(target: &mut Vec<Inline>, styles: &[Style], item: Inline) {
    if styles.is_empty() {
        if let (Some(Inline::Str(previous)), Inline::Str(next)) = (target.last_mut(), &item) {
            previous.push_str(next);
        } else {
            target.push(item);
        }
        return;
    }
    let last_matches = target
        .last()
        .is_some_and(|item| style_children(item, styles[0]).is_some());
    let children = if last_matches {
        style_children_mut(target.last_mut().expect("last item checked"), styles[0])
            .expect("style checked")
    } else {
        target.push(empty_style(styles[0]));
        style_children_mut(target.last_mut().expect("style was pushed"), styles[0])
            .expect("style checked")
    };
    push_styled(children, &styles[1..], item);
}

fn empty_style(style: Style) -> Inline {
    match style {
        Style::Strong => Inline::Strong(Vec::new()),
        Style::Emph => Inline::Emph(Vec::new()),
        Style::Underline => Inline::Underline(Vec::new()),
        Style::Strikeout => Inline::Strikeout(Vec::new()),
        Style::Superscript => Inline::Superscript(Vec::new()),
        Style::Subscript => Inline::Subscript(Vec::new()),
    }
}
fn style_children(item: &Inline, style: Style) -> Option<&Vec<Inline>> {
    match (item, style) {
        (Inline::Strong(children), Style::Strong)
        | (Inline::Emph(children), Style::Emph)
        | (Inline::Underline(children), Style::Underline)
        | (Inline::Strikeout(children), Style::Strikeout)
        | (Inline::Superscript(children), Style::Superscript)
        | (Inline::Subscript(children), Style::Subscript) => Some(children),
        _ => None,
    }
}
fn style_children_mut(item: &mut Inline, style: Style) -> Option<&mut Vec<Inline>> {
    match (item, style) {
        (Inline::Strong(children), Style::Strong)
        | (Inline::Emph(children), Style::Emph)
        | (Inline::Underline(children), Style::Underline)
        | (Inline::Strikeout(children), Style::Strikeout)
        | (Inline::Superscript(children), Style::Superscript)
        | (Inline::Subscript(children), Style::Subscript) => Some(children),
        _ => None,
    }
}

fn decode_byte(byte: u8) -> String {
    let character = match byte {
        0x80 => '€',
        0x82 => '‚',
        0x83 => 'ƒ',
        0x84 => '„',
        0x85 => '…',
        0x86 => '†',
        0x87 => '‡',
        0x88 => 'ˆ',
        0x89 => '‰',
        0x8a => 'Š',
        0x8b => '‹',
        0x8c => 'Œ',
        0x8e => 'Ž',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x98 => '˜',
        0x99 => '™',
        0x9a => 'š',
        0x9b => '›',
        0x9c => 'œ',
        0x9e => 'ž',
        0x9f => 'Ÿ',
        value => char::from_u32(value as u32).unwrap_or('\u{fffd}'),
    };
    character.to_string()
}

fn find_destination(
    source: &[u8],
    start: usize,
    end: usize,
    wanted: &str,
) -> Option<(usize, usize)> {
    let mut index = start;
    while index < end {
        if source[index] == b'{' {
            let group_end = find_group_end(source, index)?;
            if group_end >= end {
                return None;
            }
            let body_start = index + 1;
            let mut cursor = body_start;
            while cursor < group_end && source[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if source.get(cursor) == Some(&b'\\') && source.get(cursor + 1) == Some(&b'*') {
                cursor += 2;
                while cursor < group_end && source[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
            }
            if source.get(cursor) == Some(&b'\\') {
                cursor += 1;
                let word_start = cursor;
                while cursor < group_end && source[cursor].is_ascii_alphabetic() {
                    cursor += 1;
                }
                if std::str::from_utf8(&source[word_start..cursor]).ok() == Some(wanted) {
                    return Some((skip_group_header(source, body_start, group_end), group_end));
                }
            }
            index = group_end + 1;
        } else {
            index += 1;
        }
    }
    None
}
fn find_group_end(source: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = start;
    while index < source.len() {
        match source[index] {
            b'\\' => index = (index + 2).min(source.len()),
            b'{' => {
                depth += 1;
                index += 1;
            }
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    None
}
fn skip_group_header(source: &[u8], mut start: usize, end: usize) -> usize {
    while start < end && source[start].is_ascii_whitespace() {
        start += 1;
    }
    if source.get(start) == Some(&b'\\') {
        start += 1;
        while start < end && source[start].is_ascii_alphabetic() {
            start += 1;
        }
        while start < end && (source[start].is_ascii_digit() || source[start] == b'-') {
            start += 1;
        }
        if source.get(start) == Some(&b' ') {
            start += 1;
        }
    }
    start
}
fn decode_plain(source: &[u8]) -> String {
    let mut output = String::new();
    let mut index = 0usize;
    while index < source.len() {
        match source[index] {
            b'\\' if index + 1 < source.len() => match source[index + 1] {
                b'\\' | b'{' | b'}' => {
                    output.push(source[index + 1] as char);
                    index += 2;
                }
                b'\'' if index + 3 < source.len() => {
                    if let Ok(hex) = std::str::from_utf8(&source[index + 2..index + 4]) {
                        if let Ok(byte) = u8::from_str_radix(hex, 16) {
                            output.push_str(&decode_byte(byte));
                        }
                    }
                    index += 4;
                }
                ch if ch.is_ascii_alphabetic() => {
                    index += 1;
                    let word_start = index;
                    while index < source.len() && source[index].is_ascii_alphabetic() {
                        index += 1;
                    }
                    let word = std::str::from_utf8(&source[word_start..index]).unwrap_or("");
                    let number_start = index;
                    if index < source.len() && source[index] == b'-' {
                        index += 1;
                    }
                    while index < source.len() && source[index].is_ascii_digit() {
                        index += 1;
                    }
                    let number = std::str::from_utf8(&source[number_start..index])
                        .ok()
                        .and_then(|v| v.parse::<i32>().ok());
                    match word {
                        "u" => {
                            if let Some(n) =
                                number.and_then(|n| char::from_u32(n as i16 as u16 as u32))
                            {
                                output.push(n);
                            }
                        }
                        "par" | "line" | "tab" => output.push(' '),
                        _ => {}
                    }
                    if source.get(index) == Some(&b' ') {
                        index += 1;
                    }
                }
                other => {
                    if other == b'~' {
                        output.push('\u{00a0}');
                    }
                    index += 2;
                }
            },
            b'{' | b'}' => index += 1,
            b'\r' | b'\n' => {
                output.push(' ');
                index += 1;
            }
            byte => {
                output.push_str(&decode_byte(byte));
                index += 1;
            }
        }
    }
    output
}
fn hyperlink_target(instruction: &str) -> Option<String> {
    let upper = instruction.to_ascii_uppercase();
    let position = upper.find("HYPERLINK")? + "HYPERLINK".len();
    let rest = instruction[position..].trim();
    let quoted = rest.strip_prefix('"')?;
    Some(quoted.split('"').next()?.to_owned())
}
fn picture_payload_start(source: &[u8]) -> Option<usize> {
    let mut index = source.iter().position(|byte| *byte == b'\\')?;
    while index < source.len() {
        if source[index] == b'\\' {
            index += 1;
            if index == source.len() {
                return None;
            }
            if !source[index].is_ascii_alphabetic() {
                index += 1;
                continue;
            }
            while index < source.len() && source[index].is_ascii_alphabetic() {
                index += 1;
            }
            if index < source.len() && matches!(source[index], b'-' | b'+') {
                index += 1;
            }
            while index < source.len() && source[index].is_ascii_digit() {
                index += 1;
            }
            if index < source.len() && source[index] == b' ' {
                index += 1;
            }
        } else if source[index].is_ascii_whitespace() {
            index += 1;
        } else if source[index].is_ascii_hexdigit() {
            return Some(index);
        } else {
            index += 1;
        }
    }
    None
}
fn contains_word(source: &[u8], word: &[u8]) -> bool {
    source
        .windows(word.len())
        .any(|window| window.eq_ignore_ascii_case(word))
}
fn sha1_hex(bytes: &[u8]) -> String {
    let mut message = bytes.to_vec();
    let bit_len = (message.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    let (mut h0, mut h1, mut h2, mut h3, mut h4) = (
        0x67452301u32,
        0xefcdab89u32,
        0x98badcfeu32,
        0x10325476u32,
        0xc3d2e1f0u32,
    );
    for chunk in message.chunks_exact(64) {
        let mut words = [0u32; 80];
        for (index, bytes) in chunk.chunks_exact(4).enumerate() {
            words[index] = u32::from_be_bytes(bytes.try_into().expect("four bytes"));
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (index, word) in words.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}
