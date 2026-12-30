//! Native reStructuredText writer.
//!
//! Inline markup cannot nest in reStructuredText and must be delimited from
//! the surrounding text, so inlines are flattened and separated before they
//! are printed. Notes and images are collected and defined after the body.

use super::reader::escape_uri;
use crate::extensions::Extensions;
use crate::layout::blocks::{
    Dimension, all_rows, children, children_mut, edit_inline_lists, ends_with_plain, full_rows,
    is_punctuation, list_markers, soft_break, trim_inlines,
};
use crate::layout::grid::{GridOptions, grid_table};
use crate::layout::{
    Doc, Justify, Node, blankline, cat, cr, fill, hang, nest, prefixed, rect, space, text, vcat,
    vsep,
};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template::{self, FragmentWriter};
use crate::tiki::identifiers::{
    IdentifierOptions, haskell_is_space, inline_list_to_identifier, is_alpha_num,
};
use crate::vimwiki::uri::is_uri;
use crate::writer::WrapMode;
use folio_core::model::{
    Attr, Block, Document, Inline, ListNumberDelimiter, ListNumberStyle, MathType, QuoteType,
    Table, Target,
};
use folio_core::resource::ConversionContext;

pub struct RstWriter;

impl Writer for RstWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let extensions = Extensions::of_writer("rst", options);
        let mut state = State {
            options,
            smart: extensions.has("smart"),
            literate: extensions.has("literate_haskell"),
            identifiers: extensions.identifiers(),
            notes: Vec::new(),
            images: Vec::new(),
            links: Vec::new(),
            unnamed_images: 0,
            raw_tex: false,
            has_math: false,
            columns: options.columns,
        };
        // The notes of the title are numbered here and then once more as the
        // notes of a variable.
        // They are written even if the title itself is not.
        let title = title_block(document, &mut state);
        let mut variables = if template::is_wanted(options) {
            let metadata = template::metadata_context(document, options, &mut state)?;
            Some(template::with_user_variables(metadata, options)?)
        } else {
            None
        };
        let body = if variables.is_some() {
            let mut blocks = document.blocks.clone();
            close_level_gaps(&mut blocks);
            state.blocks(&blocks, true)
        } else {
            state.blocks(&document.blocks, true)
        };
        let mut parts = vec![body];
        parts.push(state.note_definitions());
        parts.push(state.link_definitions());
        parts.push(state.image_definitions());
        if let Some(variables) = &mut variables {
            variables.define("titleblock", title);
            variables.define("math", state.has_math);
            if state.raw_tex {
                variables.define("rawtex", true);
            }
            variables.define("toc-depth", options.toc_depth.to_string());
            variables.define("number-sections", options.number_sections);
        }
        let mut body = vsep(parts);
        if variables.is_some() && !state.images.is_empty() {
            // This line end does not merge with those of the template.
            body.push(Node::Lines("\n".into()));
        }
        let output = template::finish("rst", options, variables, body)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("rst", format!("failed writing output: {error}")))
    }
}

/// The title and subtitle, each between lines as long as itself.
fn title_block(document: &Document, state: &mut State) -> Doc {
    let mut ruled = |name: &str, mark: &str| {
        let title = template::line_field(document, name);
        if title.is_empty() {
            return Doc::default();
        }
        let title = state.inlines(&title);
        let width = title.offset();
        // Line feeds alone make no title.
        if width == 0 {
            return Doc::default();
        }
        let border = mark.repeat(width);
        let lines = cat![&border, cr(), title, cr(), &border];
        text(&lines.render(None))
    };
    let title = ruled("title", "=");
    if title.is_empty() {
        return title;
    }
    vcat([title, ruled("subtitle", "-")])
}

impl FragmentWriter for State<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(State::inlines(self, inlines))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        Ok(State::blocks(self, blocks, false))
    }
}

/// A complete reStructuredText document may not skip heading levels, so each
/// heading becomes one level deeper than the section that contains it.
fn close_level_gaps(blocks: &mut [Block]) {
    let mut open: Vec<i64> = Vec::new();
    for block in blocks {
        if let Block::Header(level, _, _) = block {
            while open.last().is_some_and(|outer| outer >= level) {
                open.pop();
            }
            open.push(*level);
            *level = i64::try_from(open.len()).unwrap_or(i64::MAX);
        }
    }
}

/// The identifier Docutils and Pandoc derive from a title by themselves.
fn automatic_identifier(options: IdentifierOptions, title: &[Inline]) -> String {
    let identifier = inline_list_to_identifier(options, title);
    if identifier.is_empty() {
        "section".into()
    } else {
        identifier
    }
}

struct Image {
    label: Vec<Inline>,
    attr: Attr,
    target: Target,
    link: Option<String>,
}

struct State<'a> {
    options: &'a FormatOptions,
    smart: bool,
    literate: bool,
    identifiers: IdentifierOptions,
    notes: Vec<Vec<Block>>,
    images: Vec<Image>,
    /// Text and address of the links whose targets come after the text.
    links: Vec<(Vec<Inline>, Target)>,
    unnamed_images: usize,
    raw_tex: bool,
    has_math: bool,
    columns: usize,
}

const ADMONITIONS: &[&str] = &[
    "attention",
    "caution",
    "danger",
    "error",
    "hint",
    "important",
    "note",
    "tip",
    "warning",
    "admonition",
];

/// Classes that say how code is shown, not which language it is in.
const PRESENTATION_CLASSES: &[&str] = &[
    "sourceCode",
    "literate",
    "numberLines",
    "number-lines",
    "example",
];

impl State<'_> {
    fn note_definitions(&mut self) -> Doc {
        let mut definitions = Vec::new();
        let mut index = 0;
        while index < self.notes.len() {
            let note = std::mem::take(&mut self.notes[index]);
            index += 1;
            let contents = self.blocks(&note, false);
            definitions.push(cat![format!(".. [{index}]"), cr(), nest(3, contents)]);
        }
        vsep(definitions)
    }

    fn link_definitions(&mut self) -> Doc {
        let mut definitions = Doc::default();
        for (label, target) in std::mem::take(&mut self.links) {
            let label = self.written(&label).render(None);
            let mark = if label.contains(':') { "`" } else { "" };
            definitions.push(text(&format!(".. _{mark}{label}{mark}: {}", target.url)));
            definitions.push(cr());
        }
        definitions
    }

    fn image_definitions(&mut self) -> Doc {
        let mut definitions = Vec::new();
        let mut index = 0;
        while index < self.images.len() {
            let image = &self.images[index];
            let (label, target, link) = (
                image.label.clone(),
                image.target.url.clone(),
                image.link.clone(),
            );
            let attributes = image_attribute_options(&image.attr);
            index += 1;
            let label = self.written(&label);
            let mut lines = vec![cat![".. |", label, "| image:: ", target]];
            lines.push(nest(3, attributes));
            if let Some(link) = link {
                lines.push(nest(3, format!(":target: {link}")));
            }
            definitions.push(vcat(lines).nowrap());
        }
        vcat(definitions)
    }

    fn blocks(&mut self, blocks: &[Block], top_level: bool) -> Doc {
        let mut parts = Vec::new();
        let mut separated = false;
        for (index, block) in blocks.iter().enumerate() {
            parts.push(self.block(block, top_level));
            // Without a comment the quotation would continue the list.
            separated = !separated
                && !closes_itself(block)
                && matches!(blocks.get(index + 1), Some(Block::BlockQuote(_)));
            if separated {
                parts.push(cat!["..", blankline()]);
            }
        }
        vcat(parts)
    }

    fn block(&mut self, block: &Block, top_level: bool) -> Doc {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) if inlines.contains(&Inline::LineBreak) => {
                let lines: Vec<Vec<Inline>> = inlines
                    .split(|inline| *inline == Inline::LineBreak)
                    .enumerate()
                    .filter(|(index, line)| *index == 0 || !line.is_empty())
                    .map(|(_, line)| line.to_vec())
                    .collect();
                self.line_block(&lines)
            }
            Block::Para(inlines) => cat![self.inlines(inlines), blankline()],
            Block::LineBlock(lines) => self.line_block(lines),
            Block::RawBlock(format, source) => match format.as_str() {
                "rst" => text(source),
                _ => {
                    let format = if format == "tex" { "latex" } else { format };
                    cat![
                        blankline(),
                        format!(".. raw:: {}", format.to_lowercase()),
                        blankline(),
                        nest(3, text(source)),
                        blankline(),
                    ]
                }
            },
            Block::HorizontalRule => cat![blankline(), "--------------", blankline()],
            Block::Header(level, attr, inlines) => self.header(*level, attr, inlines, top_level),
            Block::CodeBlock(attr, code) => self.code_block(attr, code),
            Block::BlockQuote(blocks) => {
                let mut contents = self.blocks(blocks, false);
                contents.trim_start();
                cat![nest(3, contents), blankline()]
            }
            Block::BulletList(items) => {
                let items = items.iter().map(|item| self.item("- ", item)).collect();
                cat![
                    blankline(),
                    items_doc(items, rst_list_is_tight(items_of(block))),
                    blankline()
                ]
            }
            Block::OrderedList(attributes, items) => {
                let markers = if attributes.start == 1
                    && attributes.style == ListNumberStyle::DefaultStyle
                    && attributes.delimiter == ListNumberDelimiter::DefaultDelim
                {
                    vec!["#.".to_owned(); items.len()]
                } else {
                    list_markers(*attributes, items.len())
                };
                let longest = markers.iter().map(String::len).max().unwrap_or(0);
                let contents = items
                    .iter()
                    .zip(markers)
                    .map(|(item, marker)| self.item(&format!("{marker:longest$} "), item))
                    .collect();
                cat![
                    blankline(),
                    items_doc(contents, rst_list_is_tight(items)),
                    blankline()
                ]
            }
            Block::DefinitionList(items) => {
                let mut contents = Vec::new();
                for (term, definitions) in items {
                    let label = self.inlines(term).nowrap();
                    let mut definition = Vec::new();
                    if let Some([Block::BlockQuote(_), ..]) = definitions.first().map(Vec::as_slice)
                    {
                        definition.push(cat!["..", blankline()]);
                    }
                    definition.extend(
                        definitions
                            .iter()
                            .map(|definition| self.blocks(definition, false)),
                    );
                    contents.push(cat![
                        label,
                        cr(),
                        nest(3, vcat(definition).nestle()),
                        if rst_list_is_tight(definitions) {
                            cr()
                        } else {
                            blankline()
                        },
                    ]);
                }
                cat![blankline(), vcat(contents), blankline()]
            }
            Block::Div(attr, blocks) => self.div(attr, blocks, true, false),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::Table(table) => self.table(table),
        }
    }

    fn item(&mut self, marker: &str, blocks: &[Block]) -> Doc {
        let starts_plain_and_ends_with_plain_definition = match (blocks.first(), blocks.last()) {
            (Some(Block::Plain(_)), Some(Block::DefinitionList(items))) => items
                .last()
                .and_then(|(_, definitions)| definitions.last())
                .is_some_and(|definition| definition_ends_with_plain(definition)),

            _ => false,
        };
        let mut contents = self.blocks(blocks, false);
        if starts_plain_and_ends_with_plain_definition {
            contents = contents.chomp();
        }
        if matches!(blocks.first(), Some(Block::BlockQuote(_))) {
            contents = cat!["..", blankline(), contents];
        }
        cat![
            hang(marker.len(), marker, contents),
            if blocks.is_empty()
                || ends_with_plain(blocks)
                || starts_plain_and_ends_with_plain_definition
            {
                cr()
            } else {
                blankline()
            },
        ]
    }

    fn line_block(&mut self, lines: &[Vec<Inline>]) -> Doc {
        let lines = lines
            .iter()
            .map(|line| hang(2, "| ", self.inlines(line)))
            .collect::<Vec<_>>();
        cat![vcat(lines), blankline()]
    }

    fn header(&mut self, level: i64, attr: &Attr, inlines: &[Inline], top_level: bool) -> Doc {
        let title = self.inlines(inlines).nowrap();
        if !top_level {
            let mut lines = vec![cat!["rubric:: ", title]];
            if !attr.identifier.is_empty() {
                lines.push(text(&format!(":name: {}", attr.identifier)));
            }
            if !attr.classes.is_empty() {
                lines.push(text(&format!(":class: {}", attr.classes.join(" "))));
            }
            return cat![hang(3, ".. ", vcat(lines)), blankline()];
        }
        let mut whole = Doc::default();
        let name = &attr.identifier;
        if !name.is_empty() && *name != automatic_identifier(self.identifiers, inlines) {
            let quote = if name.contains(':') || name.starts_with('_') {
                "`"
            } else {
                ""
            };
            whole.push(format!(".. _{quote}{name}{quote}:"));
            whole.push(blankline());
        }
        let mark = match level {
            1 => "=",
            2 => "-",
            3 => "~",
            4 => "^",
            5 => "'",
            _ => " ",
        };
        let title_width = title.offset();
        let border = mark.repeat(title_width);
        cat![whole, title, cr(), border, blankline()]
    }

    fn code_block(&self, attr: &Attr, code: &str) -> Doc {
        let has = |class: &str| attr.classes.iter().any(|candidate| candidate == class);
        if self.literate && has("haskell") && has("literate") {
            return cat![prefixed("> ", text(code)), blankline()];
        }
        let language = attr
            .classes
            .iter()
            .find(|class| !PRESENTATION_CLASSES.contains(&class.as_str()));
        let mut head = text("::");
        if let Some(language) = language {
            head = cat![blankline(), format!(".. code:: {language}")];
            if has("numberLines") {
                let start = attr
                    .key_values
                    .iter()
                    .find(|(key, _)| key == "startFrom")
                    .map(|(_, value)| format!(" {value}"))
                    .unwrap_or_default();
                head.push(cr());
                head.push(format!("   :number-lines:{start}"));
            }
        }
        cat![head, blankline(), nest(3, text(code)), blankline()]
    }

    fn div(
        &mut self,
        attr: &Attr,
        blocks: &[Block],
        quote_comment: bool,
        figure_width_space: bool,
    ) -> Doc {
        if attr.identifier.is_empty() && attr.classes == ["title"] {
            return Doc::default();
        }
        let (head, empty_container_classes) = match attr.classes.first() {
            Some(class) if ADMONITIONS.contains(&class.as_str()) => {
                (Doc::from(format!(".. {class}::")), false)
            }
            _ => {
                let classes = attr
                    .classes
                    .iter()
                    .filter(|class| *class != "container")
                    .cloned()
                    .collect::<Vec<_>>();
                if classes.is_empty() {
                    (".. container::".into(), true)
                } else {
                    let classes = text(&classes.join(" "));
                    (cat![".. container::", space(), classes], false)
                }
            }
        };
        let mut contents = self.blocks(blocks, false);
        if quote_comment && matches!(blocks.first(), Some(Block::BlockQuote(_))) {
            contents = cat!["..", blankline(), contents];
        }
        let mut whole = cat![blankline(), head];
        if empty_container_classes || figure_width_space {
            whole.push(space());
        }
        whole.push(cr());
        if !attr.identifier.is_empty() {
            whole.push(format!("   :name: {}", attr.identifier));
        }
        cat![whole, blankline(), nest(3, contents), blankline()]
    }

    fn figure(
        &mut self,
        attr: &Attr,
        caption: &folio_core::model::Caption,
        content: &[Block],
    ) -> Doc {
        if let [Block::Plain(inlines) | Block::Para(inlines)] = content
            && let [Inline::Image(image_attr, alt, target)] = inlines.as_slice()
        {
            let alternative = self.inlines(alt);
            let caption = self.blocks(&caption.long, false);
            // A long address moves to a line of its own.
            let mut lines = vec![cat![space(), text(&target.url)]];
            if !attr.identifier.is_empty() {
                lines.push(text(&format!("name: {}", attr.identifier)));
            }
            if !alt.is_empty() {
                let blank_alt = alternative.render(None).trim().is_empty()
                    && !alt.iter().any(|inline| {
                        matches!(inline, Inline::Str(source) if !source.is_empty() && source.chars().all(|character| character == ' '))
                    });
                if blank_alt {
                    lines.push(text(":alt:"));
                } else {
                    lines.push(cat![":alt:", space(), alternative]);
                }
            } else if !target.title.is_empty() {
                lines.push(text(&format!(":alt: {}", target.title)));
            }
            lines.push(attribute_options(image_attr, "figclass"));
            return cat![
                hang(3, ".. figure::", cat![vcat(lines), blankline(), caption]),
                blankline(),
            ];
        }
        let figure_width_space = attr.classes.is_empty();
        let mut classes = vec!["float".to_owned()];
        classes.extend(attr.classes.iter().cloned());
        let attr = Attr {
            classes,
            ..attr.clone()
        };
        self.div(&attr, content, false, figure_width_space)
    }

    fn table(&mut self, table: &Table) -> Doc {
        let caption = self.table_caption(&table.caption.long);
        if self.options.markup.list_tables {
            return self.list_table(table, caption);
        }
        // Simple tables have no syntax for a cell that spans rows.
        let simple = table.columns.len() > 1
            && table
                .columns
                .iter()
                .all(|column| column.width.is_none_or(|width| width == 0.0))
            && crate::layout::blocks::all_rows(table)
                .flat_map(|row| &row.cells)
                .all(|cell| cell.row_span <= 1);
        let contents = simple
            .then(|| self.simple_table(table))
            .filter(|contents| contents.offset() <= self.columns)
            .unwrap_or_else(|| {
                if table.columns.is_empty() {
                    // Every row is an empty line between two bars.
                    let mut rows = Doc::default();
                    for _ in all_rows(table) {
                        rows.push(cat!["|  |", cr()]);
                    }
                    return rows.chomp();
                }
                let options = GridOptions {
                    columns: self.columns,
                    unwrapped: self.options.wrap == WrapMode::None,
                    alignment_marks: false,
                };
                grid_table(table, &options, &mut |blocks| self.blocks(blocks, false))
            });
        if caption.is_empty() {
            return cat![blankline(), contents, blankline()];
        }
        cat![
            blankline(),
            ".. table:: ",
            caption,
            blankline(),
            nest(3, contents),
            blankline()
        ]
    }

    fn table_caption(&mut self, blocks: &[Block]) -> Doc {
        self.inlines(&crate::wiki::blocks_to_inlines(blocks))
    }

    fn list_table(&mut self, table: &Table, caption: Doc) -> Doc {
        let mut contents = cat![".. list-table::", space(), caption, cr()];
        let widths = table
            .columns
            .iter()
            .filter_map(|column| column.width)
            .map(|width| format!("{}", (width * self.columns as f64).round()))
            .collect::<Vec<_>>();
        if !widths.is_empty() {
            contents.push(format!("   :widths: {}", widths.join(" ")).as_str());
            contents.push(cr());
        }
        let has_head = table
            .head
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .any(|cell| !cell.blocks.is_empty());
        if has_head {
            contents.push("   :header-rows: 1");
            contents.push(cr());
        }
        let skipped = if has_head { 0 } else { table.head.rows.len() };
        let mut rows = Doc::default();
        for row in full_rows(table.columns.len(), all_rows(table))
            .into_iter()
            .skip(skipped)
        {
            let mut cells = Doc::default();
            for cell in row {
                let blocks = cell.map_or(&[][..], |cell| &cell.blocks);
                if blocks.is_empty() {
                    cells.push(cat![text("- "), cr()]);
                } else {
                    cells.push(cat![self.item("- ", blocks).chomp(), cr()]);
                    if !matches!(blocks, [Block::Plain(_)]) {
                        cells.push(blankline());
                    }
                }
            }
            rows.push(cat![hang(2, "* ", cells.chomp()), cr()]);
        }
        cat![
            blankline(),
            contents,
            blankline(),
            nest(3, rows.chomp()),
            blankline()
        ]
    }

    fn simple_table(&mut self, table: &Table) -> Doc {
        let mut rows: Vec<Vec<(Doc, usize)>> = Vec::new();
        for row in all_rows(table) {
            rows.push(
                row.cells
                    .iter()
                    .map(|cell| {
                        let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                        (self.blocks(&cell.blocks, false), span)
                    })
                    .collect(),
            );
        }
        let (head, body) = rows.split_at_mut(table.head.rows.len());
        for section in [&mut *head, &mut *body] {
            // A row that starts with blanks would continue the rule above it.
            if let Some((first, _)) = section.first_mut().and_then(|row| row.first_mut())
                && first.is_empty()
            {
                *first = text("\\ ");
            }
        }
        let headless = table
            .head
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .all(|cell| cell.blocks.is_empty());
        // Cells beyond the declared columns are written too.
        let taken = |row: &Vec<(Doc, usize)>| row.iter().map(|(_, span)| span).sum::<usize>();
        let count = head.iter().chain(body.iter()).map(taken).max().unwrap_or(0);
        let mut widths = vec![0; table.columns.len().max(count)];
        let mut measure = |row: &[(Doc, usize)]| {
            let mut column = 0;
            for (contents, span) in row {
                if let Some(size) = widths.get_mut(column) {
                    *size = contents.offset().max(*size);
                }
                column += span;
            }
        };
        if !headless {
            for row in head.iter() {
                measure(row);
            }
        }
        for row in body.iter() {
            measure(row);
        }
        let rule = widths
            .iter()
            .filter(|size| **size > 0)
            .map(|size| "=".repeat(*size))
            .collect::<Vec<_>>()
            .join(" ");
        let mut whole = cat![rule.as_str(), cr()];
        if !headless {
            whole.push(simple_rows(head, &widths));
            whole.push(rule.as_str());
            whole.push(cr());
        }
        whole.push(simple_rows(body, &widths));
        whole.push(rule);
        whole
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        self.written(&transform(inlines))
    }

    fn written(&mut self, inlines: &[Inline]) -> Doc {
        let mut whole = Doc::default();
        for (index, inline) in inlines.iter().enumerate() {
            // A text that starts with "* " or "| " would be a list or a line
            // block. Pandoc leaves the mark bare there.
            let starts_block = index == 0
                && matches!(inline, Inline::Str(source)
                    if source.starts_with(['*', '|']) && has_blank_second(source));
            if starts_block {
                whole.push(text("\\"));
            }
            whole.push(self.inline(inline));
        }
        whole
    }

    fn styled(&mut self, open: &str, inner: &[Inline], close: &str) -> Doc {
        cat![open, self.written(inner), close]
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(source) => {
                let escaped = escape(source, self.smart);
                text(&if self.smart {
                    unsmart(&escaped)
                } else {
                    escaped
                })
            }
            Inline::Space => space(),
            Inline::SoftBreak => soft_break(self.options),
            Inline::LineBreak => cr(),
            Inline::Emph(inner) | Inline::Underline(inner) => self.styled("*", inner, "*"),
            Inline::Strong(inner) => self.styled("**", inner, "**"),
            Inline::Strikeout(inner) => self.styled("[STRIKEOUT:", inner, "]"),
            Inline::Superscript(inner) => self.styled(":sup:`", inner, "`"),
            Inline::Subscript(inner) => self.styled(":sub:`", inner, "`"),
            Inline::SmallCaps(inner) | Inline::Cite(_, inner) => self.written(inner),
            Inline::Span(attr, inner) => {
                match attr.key_values.iter().find(|(key, _)| key == "role") {
                    Some((_, role)) => self.styled(&format!(":{role}:`"), inner, "`"),
                    None if is_highlight(attr) => self.styled(":mark:`", inner, "`"),
                    None => self.written(inner),
                }
            }
            Inline::Quoted(kind, inner) => {
                let (open, close) = match (kind, self.smart) {
                    (QuoteType::SingleQuote, true) => ("'", "'"),
                    (QuoteType::DoubleQuote, true) => ("\"", "\""),
                    (QuoteType::SingleQuote, false) => ("‘", "’"),
                    (QuoteType::DoubleQuote, false) => ("“", "”"),
                };
                self.styled(open, inner, close)
            }
            Inline::Code(attr, code) => {
                let role = attr.key_values.iter().find(|(key, _)| key == "role");
                if let Some((_, role)) = role
                    && attr.classes == ["interpreted-text"]
                {
                    return text(&format!(":{role}:`{code}`"));
                }
                // Other spaces, such as a no-break space, belong to the code.
                let code = code.trim_matches([' ', '\t', '\n', '\r']);
                text(&if code.contains('`') {
                    // Pandoc leaves a leading backtick bare before a space, which
                    // ends the role: :literal:`` x`.
                    let bare = code.starts_with('`') && has_blank_second(code);
                    let mark = if bare { "\\" } else { "" };
                    format!(":literal:`{mark}{}`", escape(code, self.smart))
                } else {
                    format!("``{code}``")
                })
            }
            Inline::Math(..) if !self.has_math => {
                self.has_math = true;
                self.inline(inline)
            }
            Inline::Math(MathType::InlineMath, source) => text(&format!(":math:`{source}`")),
            Inline::Math(MathType::DisplayMath, source) if source.contains('\n') => cat![
                blankline(),
                ".. math::",
                blankline(),
                nest(3, text(source)),
                blankline(),
            ],
            Inline::Math(MathType::DisplayMath, source) => {
                cat![blankline(), format!(".. math:: {source}"), blankline()]
            }
            Inline::RawInline(format, source) => match format.as_str() {
                "rst" => text(source),
                "latex" | "tex" => {
                    self.raw_tex = true;
                    text(&format!(":raw-latex:`{source}`"))
                }
                _ => Doc::default(),
            },
            Inline::Link(_, inner, target) => self.link(inner, target),
            Inline::Image(attr, alt, target) => self.image(attr, alt, target, None),
            Inline::Note(blocks) => {
                self.notes.push(blocks.clone());
                text(&format!(" [{}]_", self.notes.len()))
            }
        }
    }

    fn link(&mut self, inner: &[Inline], target: &Target) -> Doc {
        if let [Inline::Str(label)] = inner
            && is_uri(&target.url)
        {
            // An address stands for itself only where all of it is valid, and
            // then as the target spells it.
            match target.url.strip_prefix("mailto:") {
                Some(address) if address == escape_uri(label) => return text(address),
                None if target.url == escape_uri(label) => return text(&target.url),
                _ => {}
            }
        }
        if let [Inline::Image(attr, alt, image)] = inner {
            return self.image(attr, alt, image, Some(&target.url));
        }
        let inner = trim_inlines(inner);
        let label = self.written(inner);
        if self.options.markup.reference_links {
            match self.links.iter().find(|(known, _)| known == inner) {
                Some((_, known)) if known == target => return cat!["`", label, "`_"],
                Some(_) => {}
                None => {
                    self.links.push((inner.to_vec(), target.clone()));
                    return cat!["`", label, "`_"];
                }
            }
        }
        cat!["`", label, format!(" <{}>`__", target.url)]
    }

    fn image(&mut self, attr: &Attr, alt: &[Inline], target: &Target, link: Option<&str>) -> Doc {
        let same = self.images.iter().any(|image| {
            image.label == alt
                && image.attr == *attr
                && image.target == *target
                && image.link.as_deref() == link
        });
        let mut label = alt.to_vec();
        if !same {
            if alt.is_empty()
                || alt == [Inline::Str(String::new())]
                || self.images.iter().any(|image| image.label == alt)
            {
                self.unnamed_images += 1;
                label = vec![Inline::Str(format!("image{}", self.unnamed_images))];
            }
            self.images.push(Image {
                label: label.clone(),
                attr: attr.clone(),
                target: target.clone(),
                link: link.map(str::to_owned),
            });
        }
        cat!["|", self.written(&label), "|"]
    }
}

fn definition_ends_with_plain(blocks: &[Block]) -> bool {
    match blocks.last() {
        Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => items
            .last()
            .is_some_and(|item| definition_ends_with_plain(item)),
        _ => false,
    }
}

fn items_of(block: &Block) -> &[Vec<Block>] {
    match block {
        Block::BulletList(items) | Block::OrderedList(_, items) => items,
        _ => &[],
    }
}

fn items_doc(items: Vec<Doc>, tight: bool) -> Doc {
    if tight { vcat(items) } else { vsep(items) }
}

fn rst_list_is_tight(items: &[Vec<Block>]) -> bool {
    items.iter().all(|item| match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(inner) | Block::OrderedList(_, inner)) => {
            item.len() == 1 && rst_list_is_tight(inner)
        }
        _ => false,
    })
}

/// Whether an indented block after this one starts a quotation by itself.
fn closes_itself(block: &Block) -> bool {
    matches!(
        block,
        Block::Plain(_)
            | Block::Para(_)
            | Block::Header(..)
            | Block::LineBlock(_)
            | Block::HorizontalRule
    )
}

fn simple_rows(rows: &[Vec<(Doc, usize)>], widths: &[usize]) -> Doc {
    let mut whole = Doc::default();
    for cells in rows {
        let mut rule = String::new();
        let mut column = 0;
        for (index, (contents, span)) in cells.iter().enumerate() {
            let end = (column + span).min(widths.len());
            if column == end {
                break;
            }
            let size = widths[column..end].iter().sum::<usize>() + (end - column).saturating_sub(1);
            if index > 0 {
                whole.push(fill(" "));
            }
            if !rule.is_empty() && size > 0 {
                rule.push(' ');
            }
            whole.push(rect(Justify::Left, widths[column], contents));
            for covered in &widths[column + 1..end] {
                whole.push(fill(" "));
                whole.push(rect(Justify::Left, *covered, &Doc::default()));
            }
            rule.push_str(&"-".repeat(size));
            column = end;
        }
        whole.push(cr());
        if cells.iter().any(|(_, span)| *span > 1) {
            whole.push(rule);
            whole.push(cr());
        }
    }
    whole
}

/// Identifier, class and size options of an image directive.
fn attribute_options(attr: &Attr, class_option: &str) -> Doc {
    let mut lines = Vec::new();
    if !attr.classes.is_empty() {
        lines.push(text(&format!(
            ":{class_option}: {}",
            attr.classes.join(" ")
        )));
    }
    if !attr.identifier.is_empty() {
        lines.push(text(&format!(":name: {}", attr.identifier)));
    }
    for name in ["width", "height"] {
        if let Some((_, value)) = attr.key_values.iter().find(|(key, _)| key == name)
            && let Some(size) = Dimension::parse(value)
            && (name != "height" || size.percent().is_none())
        {
            lines.push(text(&format!(":{name}: {size}")));
        }
    }
    vcat(lines)
}

#[derive(Clone, Copy)]
enum ImageAlignment {
    Discard,
    Emit(&'static str),
}

fn image_attribute_options(attr: &Attr) -> Doc {
    let alignment = match attr.classes.as_slice() {
        [class] => match class.as_str() {
            "align-left" | "align-center" | "align-right" => Some(ImageAlignment::Discard),
            "align-top" => Some(ImageAlignment::Emit("top")),
            "align-middle" => Some(ImageAlignment::Emit("middle")),
            "align-bottom" => Some(ImageAlignment::Emit("bottom")),
            _ => None,
        },
        _ => None,
    };
    let mut attr = attr.clone();
    if alignment.is_some() {
        attr.classes.clear();
    }
    let attributes = attribute_options(&attr, "class");
    match alignment {
        Some(ImageAlignment::Emit(value)) => {
            let mut lines = vec![text(&format!(":align: {value}"))];
            if !attributes.is_empty() {
                lines.push(attributes);
            }
            vcat(lines)
        }
        Some(ImageAlignment::Discard) | None => attributes,
    }
}

fn is_marked(inline: &Inline) -> bool {
    match inline {
        Inline::Emph(_)
        | Inline::Underline(_)
        | Inline::Strong(_)
        | Inline::SmallCaps(_)
        | Inline::Strikeout(_)
        | Inline::Superscript(_)
        | Inline::Subscript(_)
        | Inline::Link(..)
        | Inline::Image(..)
        | Inline::Code(..)
        | Inline::Math(..) => true,
        Inline::Span(attr, _) if is_highlight(attr) => false,
        Inline::Cite(_, inner) | Inline::Span(_, inner) => inner.first().is_some_and(is_marked),
        _ => false,
    }
}

fn is_blank(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Space | Inline::SoftBreak | Inline::LineBreak
    )
}

fn may_follow_markup(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text) => text
            .chars()
            .next()
            .is_some_and(|ch| haskell_is_space(ch) || "-.,:;!?\\/'\")]}>–—".contains(ch)),
        other => is_blank(other),
    }
}

fn may_precede_markup(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text) => text
            .chars()
            .next_back()
            .is_some_and(|ch| haskell_is_space(ch) || "-:/'\"<([{–—".contains(ch)),
        other => is_blank(other),
    }
}

/// Whether two texts put the markup between them in quotes or brackets,
/// which stops the markup from being recognized.
fn enclose(before: &Inline, after: &Inline) -> bool {
    let (Inline::Str(before), Inline::Str(after)) = (before, after) else {
        return false;
    };
    matches!(
        (before.chars().next_back(), after.chars().next()),
        (Some('\''), Some('\''))
            | (Some('"'), Some('"'))
            | (Some('<'), Some('>'))
            | (Some('['), Some(']'))
            | (Some('{'), Some('}'))
    )
}

/// Put an escaped space wherever markup would touch other text.
fn separate_markup(inlines: &mut Vec<Inline>) {
    let mut result: Vec<Inline> = Vec::with_capacity(inlines.len());
    let source = std::mem::take(inlines);
    let mut enclosed = false;
    for (index, inline) in source.iter().enumerate() {
        result.push(inline.clone());
        let Some(next) = source.get(index + 1) else {
            break;
        };
        if std::mem::take(&mut enclosed) {
            continue;
        }
        if is_marked(next)
            && source
                .get(index + 2)
                .is_some_and(|after| enclose(inline, after))
        {
            enclosed = true;
            continue;
        }
        if (is_marked(inline) && !may_follow_markup(next))
            || (is_marked(next) && !may_precede_markup(inline))
        {
            result.push(Inline::RawInline("rst".into(), "\\ ".into()));
        }
    }
    *inlines = result;
}

fn has_contents(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text) => !text.is_empty(),
        Inline::Link(_, inner, target) => !inner.is_empty() || !target.url.is_empty(),
        Inline::Image(_, inner, target) => !inner.is_empty() || !target.url.is_empty(),
        other => children(other).is_none_or(|inner| !inner.is_empty()),
    }
}

/// Flatten nested markup, drop inlines that print nothing and separate the
/// rest. Notes are transformed with the text that holds them, and once more
/// when they are printed.
fn transform(inlines: &[Inline]) -> Vec<Inline> {
    let mut result = Vec::with_capacity(inlines.len());
    let mut after_display_math = false;
    let mut display_math_count = 0;
    for inline in inlines {
        if after_display_math && *inline == Inline::Space {
            if display_math_count > 1 {
                result.push(Inline::Space);
            }
            continue;
        }
        after_display_math = matches!(inline, Inline::Math(MathType::DisplayMath, _));
        if after_display_math {
            display_math_count += 1;
        }
        let mut inline = inline.clone();
        if let Inline::Note(blocks) = &mut inline {
            edit_inline_lists(blocks, &mut |inlines| *inlines = transform(inlines));
        } else if let Some(inner) = children_mut(&mut inline) {
            *inner = transform(inner);
        }
        for part in flatten(inline) {
            result.extend(move_spaces_out(part).into_iter().filter(has_contents));
        }
    }
    separate_markup(&mut result);
    result
}

fn is_highlight(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.classes == ["mark"] && attr.key_values.is_empty()
}

/// Markup must touch its contents, so spaces at its edges go outside it.
fn move_spaces_out(mut inline: Inline) -> Vec<Inline> {
    if !matches!(
        inline,
        Inline::Emph(_)
            | Inline::Underline(_)
            | Inline::Strong(_)
            | Inline::Strikeout(_)
            | Inline::Superscript(_)
            | Inline::Subscript(_)
            | Inline::SmallCaps(_)
            | Inline::Link(..)
            | Inline::Image(..)
    ) {
        return vec![inline];
    }
    let mut result = Vec::new();
    let mut trailing = None;
    if let Some(inner) = children_mut(&mut inline) {
        let kept = trim_inlines(inner).to_vec();
        if kept.len() < inner.len() {
            result.extend(
                inner
                    .first()
                    .filter(|first| **first == Inline::Space)
                    .cloned(),
            );
            trailing = inner.last().filter(|last| **last == Inline::Space).cloned();
        }
        *inner = kept;
    }
    result.push(inline);
    result.extend(trailing);
    result
}

/// Split `outer` so that no markup is left inside markup: links and strong
/// text inside it stand on their own, other nested styles are dropped.
fn flatten(outer: Inline) -> Vec<Inline> {
    let inner = match children(&outer) {
        Some(inner) if !inner.is_empty() => inner.clone(),
        _ => return vec![outer],
    };
    let plain_span =
        |inline: &Inline| matches!(inline, Inline::Span(attr, _) if attr.key_values.is_empty());
    let with_children = |contents: Vec<Inline>| {
        let mut copy = outer.clone();
        if let Some(slot) = children_mut(&mut copy) {
            *slot = contents;
        }
        copy
    };
    let mut result: Vec<Inline> = Vec::new();
    let mut open: Vec<Inline> = Vec::new();
    for part in inner {
        let same_link = same_link(&outer, &part);
        // A link to the same place starts the outer one again.
        if same_link && !open.is_empty() {
            result.push(with_children(std::mem::take(&mut open)));
        }
        let keep = matches!(outer, Inline::Quoted(..))
            || matches!(part, Inline::Quoted(..))
            || plain_span(&outer)
            || plain_span(&part)
            || matches!((&outer, &part), (Inline::Link(..), Inline::Image(..)));
        let emerge = !keep
            && ((matches!(part, Inline::Link(..)) && !same_link)
                || matches!((&outer, &part), (Inline::Emph(_), Inline::Strong(_))));
        if keep {
            open.push(part);
        } else if emerge {
            if !open.is_empty() {
                result.push(with_children(std::mem::take(&mut open)));
            }
            result.push(part);
        } else {
            match children(&part) {
                Some(contents) => open.extend(contents.iter().cloned()),
                None => open.push(part),
            }
        }
    }
    if !open.is_empty() {
        result.push(with_children(open));
    }
    result
}

fn same_link(outer: &Inline, inner: &Inline) -> bool {
    match (outer, inner) {
        (Inline::Link(outer_attr, _, outer), Inline::Link(inner_attr, _, inner)) => {
            outer_attr == inner_attr && outer == inner
        }
        _ => false,
    }
}

/// Whether the second character is a blank of ASCII.
fn has_blank_second(source: &str) -> bool {
    source
        .chars()
        .nth(1)
        .is_some_and(|ch| ch.is_ascii_whitespace())
}

/// Brackets outside ASCII (Unicode categories Ps and Pe) and connectors (Pc).
/// Pandoc counts an opening one as the end of markup and a closing one as the
/// start, and a connector as neither.
const OPENING: &str = "\
    \u{f3a}\u{f3c}\u{169b}\u{201a}\u{201e}\u{2045}\u{207d}\u{208d}\u{2308}\u{230a}\u{2329}\
    \u{2768}\u{276a}\u{276c}\u{276e}\u{2770}\u{2772}\u{2774}\u{27c5}\u{27e6}\u{27e8}\
    \u{27ea}\u{27ec}\u{27ee}\u{2983}\u{2985}\u{2987}\u{2989}\u{298b}\u{298d}\u{298f}\
    \u{2991}\u{2993}\u{2995}\u{2997}\u{29d8}\u{29da}\u{29fc}\u{2e22}\u{2e24}\u{2e26}\
    \u{2e28}\u{2e42}\u{2e55}\u{2e57}\u{2e59}\u{2e5b}\u{3008}\u{300a}\u{300c}\u{300e}\
    \u{3010}\u{3014}\u{3016}\u{3018}\u{301a}\u{301d}\u{fd3f}\u{fe17}\u{fe35}\u{fe37}\
    \u{fe39}\u{fe3b}\u{fe3d}\u{fe3f}\u{fe41}\u{fe43}\u{fe47}\u{fe59}\u{fe5b}\u{fe5d}\
    \u{ff08}\u{ff3b}\u{ff5b}\u{ff5f}\u{ff62}";
const CLOSING: &str = "\
    \u{f3b}\u{f3d}\u{169c}\u{2046}\u{207e}\u{208e}\u{2309}\u{230b}\u{232a}\u{2769}\u{276b}\
    \u{276d}\u{276f}\u{2771}\u{2773}\u{2775}\u{27c6}\u{27e7}\u{27e9}\u{27eb}\u{27ed}\
    \u{27ef}\u{2984}\u{2986}\u{2988}\u{298a}\u{298c}\u{298e}\u{2990}\u{2992}\u{2994}\
    \u{2996}\u{2998}\u{29d9}\u{29db}\u{29fd}\u{2e23}\u{2e25}\u{2e27}\u{2e29}\u{2e56}\
    \u{2e58}\u{2e5a}\u{2e5c}\u{3009}\u{300b}\u{300d}\u{300f}\u{3011}\u{3015}\u{3017}\
    \u{3019}\u{301b}\u{301e}\u{301f}\u{fd3e}\u{fe18}\u{fe36}\u{fe38}\u{fe3a}\u{fe3c}\
    \u{fe3e}\u{fe40}\u{fe42}\u{fe44}\u{fe48}\u{fe5a}\u{fe5c}\u{fe5e}\u{ff09}\u{ff3d}\
    \u{ff5d}\u{ff60}\u{ff63}";
const CONNECTORS: &str = "\u{203f}\u{2040}\u{2054}\u{fe33}\u{fe34}\u{fe4d}\u{fe4e}\u{fe4f}\u{ff3f}";

/// Whether inline markup may start after `before`.
fn opens_after(before: Option<char>) -> bool {
    before.is_none_or(|ch| {
        haskell_is_space(ch) || "\"'(-/:<[{".contains(ch) || is_wide_mark(ch, OPENING)
    })
}

/// Whether inline markup may end before `after`.
fn closes_before(after: Option<char>) -> bool {
    after.is_none_or(|ch| {
        haskell_is_space(ch) || "!\"'),-.:;>?]}".contains(ch) || is_wide_mark(ch, CLOSING)
    })
}

/// Punctuation outside ASCII, apart from connectors and the characters of EXCEPT.
fn is_wide_mark(ch: char, except: &str) -> bool {
    !ch.is_ascii() && is_punctuation(ch) && !except.contains(ch) && !CONNECTORS.contains(ch)
}

fn escape(source: &str, smart: bool) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    for (index, &ch) in chars.iter().enumerate() {
        let before = index.checked_sub(1).map(|index| chars[index]);
        let after = chars.get(index + 1).copied();
        let special = match ch {
            '\\' => true,
            // Markup that opens touches its text.
            '*' | '`' | '|' if opens_after(before) => !after.is_some_and(haskell_is_space),
            '*' | '`' | '|' => closes_before(after),
            '_' => opens_after(before) || after.is_none_or(|ch| !is_alpha_num(ch)),
            '\'' | '"' => smart,
            '-' => smart && after == Some('-'),
            '.' => smart && after == Some('.') && chars.get(index + 2) == Some(&'.'),
            _ => false,
        };
        if special {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Spell typographic characters the way a `smart` reader expects them.
fn unsmart(source: &str) -> String {
    source
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .replace('\u{2026}', "...")
        .replace('\u{2013}', "--")
        .replace('\u{2014}', "---")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_alignment_classes_match_rst_directive_options() {
        let image_attr = |classes: &[&str]| {
            let mut attr = Attr::empty();
            attr.classes = classes.iter().map(|class| (*class).to_owned()).collect();
            attr
        };
        for class in ["align-left", "align-center", "align-right"] {
            assert_eq!(
                image_attribute_options(&image_attr(&[class])).render(None),
                ""
            );
        }
        for (class, alignment) in [
            ("align-top", "top"),
            ("align-middle", "middle"),
            ("align-bottom", "bottom"),
        ] {
            assert_eq!(
                image_attribute_options(&image_attr(&[class])).render(None),
                format!(":align: {alignment}")
            );
        }
        assert_eq!(
            image_attribute_options(&image_attr(&["align-right", "custom"])).render(None),
            ":class: align-right custom"
        );
    }

    #[test]
    fn nested_links_merge_only_when_attributes_and_targets_match() {
        let target = Target {
            url: "https://example.org/".into(),
            title: String::new(),
        };
        let attr = Attr::empty();
        let inner = Inline::Link(attr.clone(), vec![Inline::Str("b".into())], target.clone());
        let outer = Inline::Link(attr.clone(), vec![inner, Inline::Space], target.clone());
        assert_eq!(
            flatten(outer),
            vec![Inline::Link(
                attr,
                vec![Inline::Str("b".into()), Inline::Space],
                target
            )]
        );

        let inner_target = Target {
            url: "https://inner.example/".into(),
            title: String::new(),
        };
        let outer_target = Target {
            url: "https://outer.example/".into(),
            title: String::new(),
        };
        let inner = Inline::Link(
            Attr::empty(),
            vec![Inline::Str("b".into())],
            inner_target.clone(),
        );
        let outer = Inline::Link(
            Attr::empty(),
            vec![inner.clone(), Inline::Space],
            outer_target.clone(),
        );
        assert_eq!(
            flatten(outer),
            vec![
                inner,
                Inline::Link(Attr::empty(), vec![Inline::Space], outer_target),
            ]
        );

        let same_target = Target {
            url: "https://same.example/".into(),
            title: String::new(),
        };
        let inner = Inline::Link(
            Attr::empty(),
            vec![Inline::Str("b".into())],
            same_target.clone(),
        );
        let mut outer_attr = Attr::empty();
        outer_attr.identifier = "outer".into();
        let outer = Inline::Link(
            outer_attr.clone(),
            vec![inner.clone(), Inline::Space],
            same_target.clone(),
        );
        assert_eq!(
            flatten(outer),
            vec![
                inner,
                Inline::Link(outer_attr, vec![Inline::Space], same_target),
            ]
        );
    }

    #[test]
    fn later_display_math_spaces_do_not_create_rst_separators() {
        let display = |source: &str| Inline::Math(MathType::DisplayMath, source.into());
        assert_eq!(
            transform(&[display("a"), display("b"), Inline::Space, display("c")]),
            vec![
                display("a"),
                Inline::RawInline("rst".into(), "\\ ".into()),
                display("b"),
                Inline::Space,
                display("c"),
            ]
        );
        assert_eq!(
            transform(&[
                display("a"),
                Inline::Str("w".into()),
                display("b"),
                Inline::Space,
                display("c"),
            ]),
            vec![
                display("a"),
                Inline::RawInline("rst".into(), "\\ ".into()),
                Inline::Str("w".into()),
                Inline::RawInline("rst".into(), "\\ ".into()),
                display("b"),
                Inline::Space,
                display("c"),
            ]
        );
    }

    #[test]
    fn only_characters_that_could_delimit_markup_are_escaped() {
        assert_eq!(escape("a_b a*b", false), "a_b a*b");
        assert_eq!(escape("(*x*)_", false), "(\\*x\\*)\\_");
        assert_eq!(escape("a * b | c ` d", false), "a * b | c ` d");
        assert_eq!(
            escape("a* b*\u{202f}c *\u{202f}d", false),
            "a\\* b\\*\u{202f}c *\u{202f}d"
        );
        assert_eq!(escape("a_ b _ c__ d", false), "a\\_ b \\_ c\\_\\_ d");
    }

    #[test]
    fn markup_is_separated_from_adjacent_text() {
        let mut inlines = vec![
            Inline::Str("un".into()),
            Inline::Emph(vec![Inline::Str("x".into())]),
            Inline::Str(".".into()),
        ];
        separate_markup(&mut inlines);
        assert_eq!(inlines[1], Inline::RawInline("rst".into(), "\\ ".into()));
        assert_eq!(inlines.len(), 4);
    }
}
