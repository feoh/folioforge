//! Bounded Markdown-family writer core. Each profile is explicit; unimplemented
//! Pandoc constructors and profile-specific extensions fail instead of vanishing.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    Table,
};
use folio_core::resource::ConversionContext;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Markdown,
    Strict,
    MultiMarkdown,
    PhpExtra,
    Github,
}
impl Profile {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "markdown" => Self::Markdown,
            "markdown_strict" => Self::Strict,
            "markdown_mmd" => Self::MultiMarkdown,
            "markdown_phpextra" => Self::PhpExtra,
            "markdown_github" => Self::Github,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Strict => "markdown_strict",
            Self::MultiMarkdown => "markdown_mmd",
            Self::PhpExtra => "markdown_phpextra",
            Self::Github => "markdown_github",
        }
    }
}

pub struct MarkdownWriter(pub Profile);
impl MarkdownWriter {
    pub fn new(name: &str) -> Option<Self> {
        Profile::from_name(name).map(Self)
    }
}
impl Writer for MarkdownWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if !options.extensions.is_empty() {
            return Err(error(
                self.0,
                "Markdown writer extension overrides are not implemented",
            ));
        }
        if options.standalone {
            return Err(error(
                self.0,
                "standalone document output is not implemented",
            ));
        }
        if !document.media_references.is_empty() {
            return Err(error(self.0, "media bundles are not implemented"));
        }
        let notes = Rc::new(RefCell::new(Vec::new()));
        let mut renderer = Renderer {
            profile: self.0,
            out: String::new(),
            notes: Rc::clone(&notes),
        };
        renderer.blocks(&document.blocks, 0)?;
        let mut note_index = 0;
        loop {
            let note = notes.borrow().get(note_index).cloned();
            let Some(note) = note else { break };
            renderer.out.push_str("\n\n");
            match self.0 {
                Profile::Strict => renderer.out.push_str(&format!("[{}] ", note_index + 1)),
                _ => renderer.out.push_str(&format!("[^{}]: ", note_index + 1)),
            }
            let mut body = Renderer {
                profile: self.0,
                out: String::new(),
                notes: Rc::clone(&notes),
            };
            body.blocks(&note, 0)?;
            renderer.out.push_str(body.out.trim());
            note_index += 1;
        }
        while renderer.out.ends_with('\n') {
            renderer.out.pop();
        }
        renderer.out.push('\n');
        sink.write_main(renderer.out.as_bytes())
            .map_err(|e| error(self.0, format!("failed writing output: {e}")))
    }
}

fn error(profile: Profile, message: impl Into<String>) -> FormatError {
    FormatError::new(profile.name(), message)
}

struct Renderer {
    profile: Profile,
    out: String,
    notes: Rc<RefCell<Vec<Vec<Block>>>>,
}
impl Renderer {
    fn blocks(&mut self, blocks: &[Block], depth: usize) -> Result<(), FormatError> {
        if depth > 512 {
            return Err(error(
                self.profile,
                "block nesting exceeds the Markdown writer limit",
            ));
        }
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                let separator = match (&blocks[index - 1], block) {
                    (
                        Block::Plain(_) | Block::Para(_),
                        Block::BulletList(_) | Block::OrderedList(_, _),
                    ) if depth > 0 => "\n",
                    _ => "\n\n",
                };
                self.out.push_str(separator);
            }
            match block {
                Block::Plain(xs) | Block::Para(xs) => self.inlines(xs)?,
                Block::Header(level, attr, xs) => {
                    if (!attr.classes.is_empty() || !attr.key_values.is_empty())
                        || (self.profile == Profile::PhpExtra
                            && !attr.identifier.is_empty()
                            && !valid_header_identifier(&attr.identifier))
                    {
                        return Err(error(self.profile, "unsupported header attributes"));
                    }
                    if !(1..=6).contains(level) {
                        return Err(error(self.profile, format!("invalid header level {level}")));
                    }
                    self.out.push_str(&"#".repeat(*level as usize));
                    self.out.push(' ');
                    self.inlines(xs)?;
                    if self.profile == Profile::PhpExtra && !attr.identifier.is_empty() {
                        self.out.push_str(" {#");
                        self.out.push_str(&attr.identifier);
                        self.out.push('}');
                    }
                }
                Block::HorizontalRule => self.out.push_str("---"),
                Block::RawBlock(format, text) if format.eq_ignore_ascii_case("html") => {
                    self.out.push_str(text);
                }
                Block::CodeBlock(attr, text) => {
                    if !attr_is_empty(attr) {
                        return Err(error(
                            self.profile,
                            "code-block attributes are not implemented",
                        ));
                    }
                    let ticks = "`".repeat(3.max(longest_run(text, '`') + 1));
                    self.out.push_str(&ticks);
                    self.out.push('\n');
                    self.out.push_str(text);
                    if !text.ends_with('\n') {
                        self.out.push('\n');
                    }
                    self.out.push_str(&ticks);
                }
                Block::BlockQuote(children) => {
                    let mut nested = Renderer {
                        profile: self.profile,
                        out: String::new(),
                        notes: Rc::clone(&self.notes),
                    };
                    nested.blocks(children, depth + 1)?;
                    for (i, line) in nested.out.trim_end().lines().enumerate() {
                        if i > 0 {
                            self.out.push('\n');
                        }
                        self.out.push_str("> ");
                        self.out.push_str(line);
                    }
                }
                Block::Div(attr, children) => self.div(attr, children, depth)?,
                Block::BulletList(items) => self.list(items, None, depth)?,
                Block::OrderedList(attrs, items) => self.list(items, Some(*attrs), depth)?,
                Block::Table(table) => self.pipe_table(table)?,
                _ => {
                    return Err(error(
                        self.profile,
                        format!("unsupported block constructor: {block:?}"),
                    ));
                }
            }
        }
        Ok(())
    }

    fn div(&mut self, attr: &Attr, children: &[Block], depth: usize) -> Result<(), FormatError> {
        let mut nested = Renderer {
            profile: self.profile,
            out: String::new(),
            notes: Rc::clone(&self.notes),
        };
        nested.blocks(children, depth + 1)?;
        let contents = nested.out.trim_end();
        match self.profile {
            Profile::Markdown => {
                let fence_len = 3.max(longest_line_run(contents, ':') + 1);
                let fence = ":".repeat(fence_len);
                self.out.push_str(&fence);
                if !attr_is_empty(attr) {
                    if !attr.identifier.is_empty() || !attr.key_values.is_empty() {
                        return Err(error(
                            self.profile,
                            "Markdown fenced-Div identifiers and key/value attributes are not implemented",
                        ));
                    }
                    for class in &attr.classes {
                        if class.is_empty() || class.chars().any(char::is_whitespace) {
                            return Err(error(self.profile, "invalid fenced-Div class"));
                        }
                        self.out.push(' ');
                        self.out.push_str(class);
                    }
                }
                self.out.push('\n');
                self.out.push_str(contents);
                if !contents.is_empty() {
                    self.out.push('\n');
                }
                self.out.push_str(&fence);
            }
            Profile::MultiMarkdown | Profile::PhpExtra => {
                self.out.push_str("<div");
                self.write_html_attr(attr)?;
                self.out.push_str(" markdown=\"1\">\n\n");
                self.out.push_str(contents);
                if !contents.is_empty() {
                    self.out.push_str("\n\n");
                }
                self.out.push_str("</div>");
            }
            Profile::Strict | Profile::Github => self.out.push_str(contents),
        }
        Ok(())
    }

    fn write_html_attr(&mut self, attr: &Attr) -> Result<(), FormatError> {
        if !attr.identifier.is_empty() {
            self.out.push_str(" id=\"");
            self.out.push_str(&escape_html_attr(&attr.identifier));
            self.out.push('"');
        }
        if !attr.classes.is_empty() {
            self.out.push_str(" class=\"");
            self.out
                .push_str(&escape_html_attr(&attr.classes.join(" ")));
            self.out.push('"');
        }
        for (key, value) in &attr.key_values {
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
            {
                return Err(error(self.profile, "unsafe HTML attribute name in Div"));
            }
            self.out.push(' ');
            self.out.push_str(key);
            self.out.push_str("=\"");
            self.out.push_str(&escape_html_attr(value));
            self.out.push('"');
        }
        Ok(())
    }

    fn pipe_table(&mut self, table: &Table) -> Result<(), FormatError> {
        if matches!(self.profile, Profile::Markdown | Profile::Strict) {
            return Err(error(
                self.profile,
                "this Markdown profile's table representation is not implemented",
            ));
        }
        if !attr_is_empty(&table.attr)
            || table.caption.short.is_some()
            || !table.caption.long.is_empty()
            || table.head.rows.len() != 1
            || !attr_is_empty(&table.head.attr)
            || !table.foot.rows.is_empty()
            || !attr_is_empty(&table.foot.attr)
            || table.bodies.len() != 1
        {
            return Err(error(self.profile, "unsupported table structure"));
        }
        let body = &table.bodies[0];
        if !attr_is_empty(&body.attr)
            || body.row_head_columns != 0
            || !body.intermediate_head.is_empty()
        {
            return Err(error(self.profile, "unsupported table body structure"));
        }
        let columns = table.columns.len();
        if columns == 0 || table.head.rows[0].cells.len() != columns {
            return Err(error(
                self.profile,
                "table header does not match its columns",
            ));
        }
        let mut rows = vec![self.table_row(&table.head.rows[0].cells, columns)?];
        for row in &body.body_rows {
            if !attr_is_empty(&row.attr) || row.cells.len() != columns {
                return Err(error(self.profile, "table row does not match its columns"));
            }
            rows.push(self.table_row(&row.cells, columns)?);
        }
        let widths = (0..columns)
            .map(|column| {
                rows.iter()
                    .map(|row| row[column].chars().count() + 2)
                    .max()
                    .unwrap_or(3)
                    .max(3)
            })
            .collect::<Vec<_>>();
        let write_row = |cells: &[String], out: &mut String| {
            out.push('|');
            for (index, cell) in cells.iter().enumerate() {
                let width = widths[index];
                out.push(' ');
                out.push_str(cell);
                out.push_str(&" ".repeat(width.saturating_sub(cell.chars().count() + 1)));
                out.push('|');
            }
        };
        write_row(&rows[0], &mut self.out);
        self.out.push('\n');
        self.out.push('|');
        for (column, width) in widths.iter().enumerate() {
            let dashes = width - 1;
            match table.columns[column].alignment {
                Alignment::Default => self.out.push_str(&"-".repeat(*width)),
                Alignment::Left => {
                    self.out.push(':');
                    self.out.push_str(&"-".repeat(dashes));
                }
                Alignment::Right => {
                    self.out.push_str(&"-".repeat(dashes));
                    self.out.push(':');
                }
                Alignment::Center => {
                    self.out.push(':');
                    self.out.push_str(&"-".repeat(width.saturating_sub(2)));
                    self.out.push(':');
                }
            }
            self.out.push('|');
        }
        for row in rows.iter().skip(1) {
            self.out.push('\n');
            write_row(row, &mut self.out);
        }
        Ok(())
    }

    fn table_row(
        &mut self,
        cells: &[folio_core::model::Cell],
        columns: usize,
    ) -> Result<Vec<String>, FormatError> {
        let mut rendered = Vec::with_capacity(columns);
        for cell in cells {
            if !attr_is_empty(&cell.attr)
                || cell.row_span != 1
                || cell.column_span != 1
                || !matches!(cell.alignment, Alignment::Default)
                || cell.blocks.len() != 1
            {
                return Err(error(self.profile, "unsupported table cell structure"));
            }
            let inline = match &cell.blocks[0] {
                Block::Plain(inline) | Block::Para(inline) => inline,
                _ => return Err(error(self.profile, "table cells must contain inline text")),
            };
            let mut renderer = Renderer {
                profile: self.profile,
                out: String::new(),
                notes: Rc::clone(&self.notes),
            };
            renderer.inlines(inline)?;
            rendered.push(renderer.out.replace('|', "\\|"));
        }
        if rendered.len() != columns {
            return Err(error(self.profile, "table row does not match its columns"));
        }
        Ok(rendered)
    }

    fn list(
        &mut self,
        items: &[Vec<Block>],
        attrs: Option<ListAttributes>,
        depth: usize,
    ) -> Result<(), FormatError> {
        if attrs.is_some_and(|a| {
            !matches!(
                a.style,
                ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal
            )
        }) {
            return Err(error(
                self.profile,
                "non-decimal ordered-list styles are not implemented",
            ));
        }
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.out.push('\n');
            }
            let marker = match attrs {
                None => "-".to_owned(),
                Some(a) => {
                    let n = a.start.saturating_add(index as i64);
                    match a.delimiter {
                        ListNumberDelimiter::OneParen => format!("{n})"),
                        ListNumberDelimiter::TwoParens => format!("({n})"),
                        _ => format!("{n}."),
                    }
                }
            };
            let mut nested = Renderer {
                profile: self.profile,
                out: String::new(),
                notes: Rc::clone(&self.notes),
            };
            nested.blocks(item, depth + 1)?;
            let mut lines = nested.out.trim_end().lines();
            if let Some(line) = lines.next() {
                self.out.push_str(&marker);
                self.out.push(' ');
                self.out.push_str(line);
                for line in lines {
                    self.out.push('\n');
                    if !line.is_empty() {
                        self.out.push_str(&" ".repeat(marker.len() + 1));
                        self.out.push_str(line);
                    }
                }
            } else {
                return Err(error(
                    self.profile,
                    "empty list item has no Markdown representation",
                ));
            }
        }
        Ok(())
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<(), FormatError> {
        for inline in inlines {
            match inline {
                Inline::Str(s) => self.out.push_str(&escape_text(s)),
                Inline::Space => self.out.push(' '),
                Inline::SoftBreak => self.out.push('\n'),
                Inline::LineBreak => self.out.push_str("  \n"),
                Inline::Emph(xs) => self.wrapped("*", xs)?,
                Inline::Strong(xs) => self.wrapped("**", xs)?,
                Inline::Strikeout(xs) if self.profile != Profile::Strict => {
                    self.wrapped("~~", xs)?
                }
                Inline::Code(attr, text) => {
                    if !attr_is_empty(attr) {
                        return Err(error(
                            self.profile,
                            "inline-code attributes are not implemented",
                        ));
                    }
                    let ticks = "`".repeat(1.max(longest_run(text, '`') + 1));
                    self.out.push_str(&ticks);
                    if text.starts_with('`') || text.ends_with(' ') {
                        self.out.push(' ');
                    }
                    self.out.push_str(text);
                    if text.starts_with('`') || text.ends_with(' ') {
                        self.out.push(' ');
                    }
                    self.out.push_str(&ticks);
                }
                Inline::Link(attr, label, target) => {
                    if !attr_is_empty(attr) {
                        return Err(error(self.profile, "link attributes are not implemented"));
                    }
                    self.out.push('[');
                    self.inlines(label)?;
                    self.out.push_str("](");
                    self.out.push_str(&escape_destination(&target.url));
                    if !target.title.is_empty() {
                        self.out.push_str(" \"");
                        self.out.push_str(&escape_title(&target.title));
                        self.out.push('"');
                    }
                    self.out.push(')');
                }
                Inline::RawInline(format, text) if format.eq_ignore_ascii_case("html") => {
                    self.out.push_str(text);
                }
                Inline::Cite(_, rendered) => {
                    let mut citation = Renderer {
                        profile: self.profile,
                        out: String::new(),
                        notes: Rc::clone(&self.notes),
                    };
                    citation.inlines(rendered)?;
                    if self.profile == Profile::Markdown {
                        self.out
                            .push_str(&citation.out.replace("\\[", "[").replace("\\]", "]"));
                    } else {
                        self.out.push_str(&citation.out);
                    }
                }
                Inline::Note(blocks) => {
                    let mut notes = self.notes.borrow_mut();
                    let number = notes.len() + 1;
                    notes.push(blocks.clone());
                    match self.profile {
                        Profile::Strict => self.out.push_str(&format!("[{number}]")),
                        _ => self.out.push_str(&format!("[^{number}]")),
                    }
                }
                Inline::Image(attr, label, target) => {
                    if !attr_is_empty(attr) {
                        return Err(error(self.profile, "image attributes are not implemented"));
                    }
                    self.out.push_str("![");
                    self.inlines(label)?;
                    self.out.push_str("](");
                    self.out.push_str(&escape_destination(&target.url));
                    if !target.title.is_empty() {
                        self.out.push_str(" \"");
                        self.out.push_str(&escape_title(&target.title));
                        self.out.push('\"');
                    }
                    self.out.push(')');
                }
                Inline::Strikeout(_) => {
                    return Err(error(
                        self.profile,
                        "strikeout is unsupported by markdown_strict",
                    ));
                }
                _ => {
                    return Err(error(
                        self.profile,
                        format!("unsupported inline constructor: {inline:?}"),
                    ));
                }
            }
        }
        Ok(())
    }

    fn wrapped(&mut self, marker: &str, children: &[Inline]) -> Result<(), FormatError> {
        self.out.push_str(marker);
        self.inlines(children)?;
        self.out.push_str(marker);
        Ok(())
    }
}

fn attr_is_empty(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
}
fn valid_header_identifier(identifier: &str) -> bool {
    !identifier.is_empty()
        && identifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}
fn longest_run(text: &str, needle: char) -> usize {
    let (mut longest, mut current) = (0, 0);
    for ch in text.chars() {
        if ch == needle {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}
fn longest_line_run(text: &str, needle: char) -> usize {
    text.lines()
        .map(|line| line.chars().take_while(|ch| *ch == needle).count())
        .max()
        .unwrap_or(0)
}
fn escape_html_attr(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '<' | '>' | '#'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}
fn escape_destination(url: &str) -> String {
    url.replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29")
}

fn escape_title(title: &str) -> String {
    // Pandoc 3.14 writes reference titles verbatim, including delimiters and
    // line breaks. Preserve that byte-level behavior rather than normalizing.
    title.to_owned()
}
