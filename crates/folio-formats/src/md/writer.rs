//! Bounded Markdown-family writer core. Each profile is explicit; unimplemented
//! Pandoc constructors and profile-specific extensions fail instead of vanishing.
use crate::markdown::MarkdownOptions;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, MathMethod, Writer};
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    MetaValue, Table,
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
        let mut extensions = MarkdownOptions::for_writer_format(self.0.name())
            .map_err(|e| error(self.0, e.to_string()))?;
        extensions = extensions
            .apply_overrides(&options.extensions)
            .map_err(|e| error(self.0, e.to_string()))?;
        for override_ in &options.extensions {
            if !matches!(
                override_.name.as_str(),
                "citations"
                    | "fenced_divs"
                    | "header_attributes"
                    | "inline_code_attributes"
                    | "pipe_tables"
                    | "raw_html"
                    | "simple_tables"
                    | "strikeout"
                    | "yaml_metadata_block"
            ) {
                return Err(error(
                    self.0,
                    format!("writer extension {:?} is not implemented", override_.name),
                ));
            }
        }
        if options.standalone
            && (options.template.template.is_some()
                || options.template.data_dir.is_some()
                || !options.template.variables.is_empty()
                || !options.template.before_body.is_empty()
                || !options.template.after_body.is_empty()
                || options.template.language.is_some())
        {
            return Err(error(
                self.0,
                "custom Markdown templates, variables, includes, and language are not implemented",
            ));
        }
        let notes = Rc::new(RefCell::new(Vec::new()));
        let mut renderer = Renderer {
            profile: self.0,
            extensions,
            out: String::new(),
            notes: Rc::clone(&notes),
            math_method: options.math_method.as_ref(),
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
                extensions: renderer.extensions.clone(),
                out: String::new(),
                notes: Rc::clone(&notes),
                math_method: options.math_method.as_ref(),
            };
            body.blocks(&note, 0)?;
            renderer.out.push_str(body.out.trim());
            note_index += 1;
        }
        while renderer.out.ends_with('\n') {
            renderer.out.pop();
        }
        renderer.out.push('\n');
        let metadata = if options.standalone {
            standalone_metadata(
                self.0,
                document,
                &options.template.metadata,
                &renderer.extensions,
            )?
        } else {
            String::new()
        };
        let output = format!("{metadata}{}", renderer.out);
        sink.write_main(output.as_bytes())
            .map_err(|e| error(self.0, format!("failed writing output: {e}")))
    }
}

fn standalone_metadata(
    profile: Profile,
    document: &Document,
    overrides: &[(String, MetaValue)],
    extensions: &MarkdownOptions,
) -> Result<String, FormatError> {
    if !matches!(profile, Profile::Markdown | Profile::MultiMarkdown) {
        return Ok(String::new());
    }
    if profile == Profile::Markdown && !extensions.extension_enabled("yaml_metadata_block") {
        return Ok(String::new());
    }
    let mut metadata = document.metadata.clone();
    for (key, value) in overrides {
        metadata.insert(key.clone(), value.clone());
    }
    if metadata.is_empty() {
        return Ok(String::new());
    }
    let mut lines = Vec::new();
    for (key, value) in metadata {
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(error(
                profile,
                format!("unsafe Markdown metadata key {key:?}"),
            ));
        }
        match value {
            MetaValue::String(value) => {
                lines.push(format!("{key}: {}", yaml_scalar(&value, profile)?))
            }
            MetaValue::Inlines(value) => {
                let text = metadata_inline_text(&value, profile)?;
                lines.push(format!("{key}: {}", yaml_scalar(&text, profile)?));
            }
            MetaValue::Bool(value) => lines.push(format!("{key}: {value}")),
            MetaValue::List(values) => {
                lines.push(format!("{key}:"));
                for value in values {
                    let value = match value {
                        MetaValue::String(value) => value,
                        MetaValue::Inlines(value) => metadata_inline_text(&value, profile)?,
                        MetaValue::Bool(value) => value.to_string(),
                        _ => return Err(error(profile, "complex metadata lists are unsupported")),
                    };
                    lines.push(format!("- {}", yaml_scalar(&value, profile)?));
                }
            }
            _ => {
                return Err(error(
                    profile,
                    format!("unsupported metadata value for {key:?}"),
                ));
            }
        }
    }
    let body = lines.join("\n");
    Ok(match profile {
        Profile::Markdown => format!("---\n{body}\n---\n\n"),
        Profile::MultiMarkdown => format!("{body}\n\n"),
        _ => String::new(),
    })
}

fn metadata_inline_text(inlines: &[Inline], profile: Profile) -> Result<String, FormatError> {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(value) => text.push_str(value),
            Inline::Space | Inline::SoftBreak => text.push(' '),
            _ => return Err(error(profile, "metadata inlines must be plain text")),
        }
    }
    Ok(text)
}

fn yaml_scalar(value: &str, profile: Profile) -> Result<String, FormatError> {
    if value.chars().any(char::is_control) {
        return Err(error(
            profile,
            "control characters in metadata strings are unsupported",
        ));
    }
    let plain = !value.is_empty()
        && value.trim() == value
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-' | b'_' | b'.' | b'/' | b':')
        })
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "null" | "true" | "false" | "yes" | "no"
        )
        && !value.chars().all(|ch| ch.is_ascii_digit());
    if plain {
        Ok(value.to_owned())
    } else {
        Ok(format!("'{}'", value.replace('\'', "''")))
    }
}

fn error(profile: Profile, message: impl Into<String>) -> FormatError {
    FormatError::new(profile.name(), message)
}

#[derive(Clone, Copy)]
enum TableCellMode {
    Markdown { escape_pipes: bool },
    HtmlText,
}

struct Renderer<'a> {
    profile: Profile,
    extensions: MarkdownOptions,
    out: String,
    notes: Rc<RefCell<Vec<Vec<Block>>>>,
    math_method: Option<&'a MathMethod>,
}
impl Renderer<'_> {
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
                    if self.profile == Profile::PhpExtra
                        && self.extensions.extension_enabled("header_attributes")
                        && !attr.identifier.is_empty()
                    {
                        self.out.push_str(" {#");
                        self.out.push_str(&attr.identifier);
                        self.out.push('}');
                    }
                }
                Block::HorizontalRule => self.out.push_str("---"),
                Block::RawBlock(format, text)
                    if format.eq_ignore_ascii_case("html")
                        && self.extensions.extension_enabled("raw_html") =>
                {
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
                        extensions: self.extensions.clone(),
                        out: String::new(),
                        notes: Rc::clone(&self.notes),
                        math_method: self.math_method,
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
                Block::Table(table) => self.pipe_table(table, depth)?,
                Block::Figure(attr, caption, content) => {
                    if !attr_is_empty(attr) {
                        return Err(error(self.profile, "figure attributes are not implemented"));
                    }
                    let mut nested = Renderer {
                        profile: self.profile,
                        extensions: self.extensions.clone(),
                        out: String::new(),
                        notes: Rc::clone(&self.notes),
                        math_method: self.math_method,
                    };
                    nested.blocks(content, depth + 1)?;
                    let rendered_content = nested.out.trim_end();
                    self.out.push_str(rendered_content);
                    if !caption.long.is_empty() {
                        let mut caption_renderer = Renderer {
                            profile: self.profile,
                            extensions: self.extensions.clone(),
                            out: String::new(),
                            notes: Rc::clone(&self.notes),
                            math_method: self.math_method,
                        };
                        caption_renderer.blocks(&caption.long, depth + 1)?;
                        if !rendered_content.is_empty() && !caption_renderer.out.is_empty() {
                            self.out.push_str("\n\n");
                        }
                        self.out.push_str(caption_renderer.out.trim_end());
                    } else if let Some(short) = &caption.short {
                        if !rendered_content.is_empty() && !short.is_empty() {
                            self.out.push_str("\n\n");
                        }
                        self.inlines(short)?;
                    }
                }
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
            extensions: self.extensions.clone(),
            out: String::new(),
            notes: Rc::clone(&self.notes),
            math_method: self.math_method,
        };
        nested.blocks(children, depth + 1)?;
        let contents = nested.out.trim_end();
        match self.profile {
            Profile::Markdown if self.extensions.extension_enabled("fenced_divs") => {
                let fence_len = 3.max(longest_line_run(contents, ':') + 1);
                let fence = ":".repeat(fence_len);
                self.out.push_str(&fence);
                if !attr_is_empty(attr) {
                    if attr.identifier.is_empty() && attr.key_values.is_empty() {
                        for class in &attr.classes {
                            if !valid_header_identifier(class) {
                                return Err(error(self.profile, "invalid fenced-Div class"));
                            }
                            self.out.push(' ');
                            self.out.push_str(class);
                        }
                    } else {
                        self.out.push(' ');
                        self.out
                            .push_str(&markdown_inline_attributes(attr, self.profile)?);
                    }
                }
                self.out.push('\n');
                self.out.push_str(contents);
                if !contents.is_empty() {
                    self.out.push('\n');
                }
                self.out.push_str(&fence);
            }
            Profile::Markdown => self.out.push_str(contents),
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

    fn pipe_table(&mut self, table: &Table, depth: usize) -> Result<(), FormatError> {
        if self.profile == Profile::Strict {
            return self.html_table(table);
        }
        if self.profile == Profile::Markdown && self.extensions.extension_enabled("simple_tables") {
            return self.simple_table(table, depth);
        }
        if !self.extensions.extension_enabled("pipe_tables") {
            return Err(error(self.profile, "pipe-table extension is disabled"));
        }
        let rows = self.basic_table_rows(table, TableCellMode::Markdown { escape_pipes: true })?;
        let columns = table.columns.len();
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

    fn simple_table(&mut self, table: &Table, depth: usize) -> Result<(), FormatError> {
        let rows = self.basic_table_rows(
            table,
            TableCellMode::Markdown {
                escape_pipes: false,
            },
        )?;
        let columns = table.columns.len();
        let widths = (0..columns)
            .map(|column| {
                rows.iter()
                    .map(|row| row[column].chars().count())
                    .max()
                    .unwrap_or(0)
                    + 2
            })
            .collect::<Vec<_>>();
        for (row_index, row) in rows.iter().enumerate() {
            if depth > 0 {
                self.out.push_str("  ");
            }
            for (column, cell) in row.iter().enumerate() {
                if column > 0 {
                    self.out.push_str("  ");
                }
                self.out.push_str(cell);
                if column + 1 < columns {
                    self.out
                        .push_str(&" ".repeat(widths[column].saturating_sub(cell.chars().count())));
                }
            }
            self.out.push('\n');
            if row_index == 0 {
                if depth > 0 {
                    self.out.push_str("  ");
                }
                for (column, width) in widths.iter().enumerate() {
                    if column > 0 {
                        self.out.push(' ');
                    }
                    self.out.push_str(&"-".repeat(*width));
                }
                self.out.push('\n');
            }
        }
        Ok(())
    }

    fn html_table(&mut self, table: &Table) -> Result<(), FormatError> {
        let rows = self.basic_table_rows(table, TableCellMode::HtmlText)?;
        self.out.push_str("<table>\n<thead>\n<tr>\n");
        for (column, cell) in rows[0].iter().enumerate() {
            let align = html_alignment(table.columns[column].alignment);
            self.out.push_str(&format!(
                "<th style=\"text-align: {align};\">{}</th>\n",
                escape_html(cell)
            ));
        }
        self.out.push_str("</tr>\n</thead>\n<tbody>\n");
        for row in rows.iter().skip(1) {
            self.out.push_str("<tr>\n");
            for (column, cell) in row.iter().enumerate() {
                let align = html_alignment(table.columns[column].alignment);
                self.out.push_str(&format!(
                    "<td style=\"text-align: {align};\">{}</td>\n",
                    escape_html(cell)
                ));
            }
            self.out.push_str("</tr>\n");
        }
        self.out.push_str("</tbody>\n</table>");
        Ok(())
    }

    fn basic_table_rows(
        &mut self,
        table: &Table,
        mode: TableCellMode,
    ) -> Result<Vec<Vec<String>>, FormatError> {
        if !attr_is_empty(&table.attr)
            || table.caption.short.is_some()
            || !table.caption.long.is_empty()
            || !attr_is_empty(&table.head.attr)
            || !table.foot.rows.is_empty()
            || !attr_is_empty(&table.foot.attr)
            || table.bodies.len() != 1
        {
            return Err(error(self.profile, "unsupported table structure"));
        }
        let body = &table.bodies[0];
        if !attr_is_empty(&body.attr) || body.row_head_columns != 0 {
            return Err(error(self.profile, "unsupported table body structure"));
        }
        let (header, body_rows) = match (
            table.head.rows.as_slice(),
            body.intermediate_head.as_slice(),
            body.body_rows.as_slice(),
        ) {
            ([header], [], rows) => (header, rows),
            ([], [header], rows) => (header, rows),
            ([], [], [header, rows @ ..]) => (header, rows),
            _ => return Err(error(self.profile, "unsupported table header structure")),
        };
        let columns = table.columns.len();
        if columns == 0 || header.cells.len() != columns || !attr_is_empty(&header.attr) {
            return Err(error(
                self.profile,
                "table header does not match its columns",
            ));
        }
        let mut rows = vec![self.table_row(&header.cells, columns, mode)?];
        for row in body_rows {
            if !attr_is_empty(&row.attr) || row.cells.len() != columns {
                return Err(error(self.profile, "table row does not match its columns"));
            }
            rows.push(self.table_row(&row.cells, columns, mode)?);
        }
        Ok(rows)
    }

    fn table_row(
        &mut self,
        cells: &[folio_core::model::Cell],
        columns: usize,
        mode: TableCellMode,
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
            let text = match mode {
                TableCellMode::Markdown { escape_pipes } => {
                    let mut renderer = Renderer {
                        profile: self.profile,
                        extensions: self.extensions.clone(),
                        out: String::new(),
                        notes: Rc::clone(&self.notes),
                        math_method: self.math_method,
                    };
                    renderer.inlines(inline)?;
                    if escape_pipes {
                        renderer.out.replace('|', "\\|")
                    } else {
                        renderer.out
                    }
                }
                TableCellMode::HtmlText => {
                    let mut text = String::new();
                    for inline in inline {
                        match inline {
                            Inline::Str(value) => text.push_str(value),
                            Inline::Space => text.push(' '),
                            _ => {
                                return Err(error(
                                    self.profile,
                                    "HTML table cells require plain text",
                                ));
                            }
                        }
                    }
                    text
                }
            };
            rendered.push(text);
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
                extensions: self.extensions.clone(),
                out: String::new(),
                notes: Rc::clone(&self.notes),
                math_method: self.math_method,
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
                Inline::Span(attr, children) if attr_is_empty(attr) => self.inlines(children)?,
                Inline::Span(_, _) => {
                    return Err(error(self.profile, "span attributes are not implemented"));
                }
                Inline::Strikeout(xs) if self.extensions.extension_enabled("strikeout") => {
                    self.wrapped("~~", xs)?
                }
                Inline::Math(kind, source) => {
                    if let Some(MathMethod::WebTeX { url }) = self.math_method {
                        self.out.push_str("![");
                        self.out.push_str(&escape_text(source).replace('^', "\\^"));
                        self.out.push_str("](");
                        self.out.push_str(&escape_destination(&format!(
                            "{url}{}",
                            percent_encode_math(source)
                        )));
                        self.out.push_str(" \"");
                        self.out.push_str(&escape_title(source));
                        self.out.push_str("\")");
                    } else {
                        let delimiter = if *kind == folio_core::model::MathType::DisplayMath {
                            "$$"
                        } else {
                            "$"
                        };
                        self.out.push_str(delimiter);
                        self.out.push_str(source);
                        self.out.push_str(delimiter);
                    }
                }
                Inline::Code(attr, text) => {
                    let attributes = if self.extensions.extension_enabled("inline_code_attributes")
                    {
                        markdown_inline_attributes(attr, self.profile)?
                    } else {
                        String::new()
                    };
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
                    self.out.push_str(&attributes);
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
                Inline::RawInline(format, text)
                    if format.eq_ignore_ascii_case("html")
                        && self.extensions.extension_enabled("raw_html") =>
                {
                    self.out.push_str(text);
                }
                Inline::Cite(citations, rendered) => {
                    let mut citation = Renderer {
                        profile: self.profile,
                        extensions: self.extensions.clone(),
                        out: String::new(),
                        notes: Rc::clone(&self.notes),
                        math_method: self.math_method,
                    };
                    citation.inlines(rendered)?;
                    if self.extensions.extension_enabled("citations") {
                        restore_citation_nbsp(&mut citation.out, citations);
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
                    let pandoc_ignored_alignment = attr.identifier.is_empty()
                        && attr.key_values.is_empty()
                        && attr.classes.as_slice() == ["align-center"];
                    if !attr_is_empty(attr) && !pandoc_ignored_alignment {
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

fn markdown_inline_attributes(attr: &Attr, profile: Profile) -> Result<String, FormatError> {
    let mut values = Vec::new();
    if !attr.identifier.is_empty() {
        if !valid_header_identifier(&attr.identifier) {
            return Err(error(profile, "unsafe inline-code ID"));
        }
        values.push(format!("#{}", attr.identifier));
    }
    for class in &attr.classes {
        if !valid_header_identifier(class) {
            return Err(error(profile, "unsafe inline-code class"));
        }
        values.push(format!(".{class}"));
    }
    for (key, value) in &attr.key_values {
        if key.is_empty()
            || !key.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':')
            })
            || !value.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':' | b'/')
            })
        {
            return Err(error(profile, "unsafe inline-code key/value attribute"));
        }
        values.push(format!("{key}=\"{value}\""));
    }
    Ok(if values.is_empty() {
        String::new()
    } else {
        format!("{{{}}}", values.join(" "))
    })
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
fn restore_citation_nbsp(output: &mut String, citations: &[folio_core::model::Citation]) {
    for citation in citations {
        for inline in &citation.suffix {
            let Inline::Str(text) = inline else {
                continue;
            };
            let Some((_, following)) = text.split_once('\u{a0}') else {
                continue;
            };
            let Some(word) = following.split_whitespace().next() else {
                continue;
            };
            let spaced = format!(" {word}");
            if let Some(index) = output.find(&spaced) {
                output.replace_range(index..index + spaced.len(), &format!("\u{a0}{word}"));
            }
        }
    }
}

fn html_alignment(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Default | Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
    }
}
fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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
fn percent_encode_math(source: &str) -> String {
    source
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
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
