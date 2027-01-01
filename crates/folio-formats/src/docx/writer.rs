//! The document model to a WordprocessingML package.
pub(crate) mod inlines;
mod numbering;
pub(crate) mod package;
pub(crate) mod pictures;
pub(crate) mod tables;
#[cfg(test)]
mod tests;

use super::xml::escape;
use crate::extensions::Extensions;
use crate::html::terms::caption_labels;
use crate::xml_doc::metadata_text;
use crate::{
    layout::blocks::{stays_container, task_item},
    registry::{
        ArtifactSink, FormatError, FormatOptions, OutputKind, SyntaxHighlighting, TopLevelDivision,
        Writer,
    },
};
use folio_core::{
    model::{Attr, Block, Document, Inline, MathType, Table},
    resource::ConversionContext,
};
use inlines::splits;
use numbering::{Marker, NumberedLists};
use package::{Reference, StyleKind, folded};
use pictures::Picture;
use std::collections::BTreeMap;

const FORMAT: &str = "docx";
const VERBATIM: &str = "Verbatim Char";
const HORIZONTAL_RULE: &str = "<w:p><w:r><w:pict><v:rect style=\"width:0;height:1.5pt\" o:hralign=\"center\" o:hrstd=\"t\" o:hr=\"t\" /></w:pict></w:r></w:p>";

pub struct DocxWriter;

impl Writer for DocxWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        crate::highlight::validate_style(&options.syntax_highlighting, FORMAT)?;
        let reference = Reference::open(options.reference_doc.as_deref(), context)
            .map_err(|error| error.in_format(FORMAT))?;
        let bytes = encode(document, &reference, options, context)
            .map_err(|error| FormatError::new(FORMAT, error))?;
        sink.write_main(&bytes)
            .map_err(|error| FormatError::new(FORMAT, format!("failed writing output: {error}")))
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

/// Direct run formatting in effect.
#[derive(Clone, Debug, Default)]
struct RunFormat {
    style: Option<String>,
    east_asian: bool,
    bold: bool,
    italic: bool,
    small_caps: bool,
    not_bold: bool,
    not_italic: bool,
    not_small_caps: bool,
    strike: bool,
    highlight: bool,
    underline: bool,
    subscript: bool,
    superscript: bool,
    right_to_left: bool,
    language: Option<String>,
}

impl RunFormat {
    fn to_xml(&self) -> String {
        let mut xml = String::new();
        if let Some(style) = &self.style {
            xml.push_str(&format!("<w:rStyle w:val=\"{}\" />", escape(style)));
        }
        if self.east_asian {
            xml.push_str("<w:rFonts w:hint=\"eastAsia\" />");
        }
        if self.bold {
            xml.push_str("<w:b />");
        }
        if self.not_bold {
            xml.push_str("<w:b w:val=\"0\" />");
        }
        if self.bold {
            xml.push_str("<w:bCs />");
        }
        if self.italic {
            xml.push_str("<w:i />");
        }
        if self.not_italic {
            xml.push_str("<w:i w:val=\"0\" />");
        }
        if self.italic {
            xml.push_str("<w:iCs />");
        }
        if self.small_caps {
            xml.push_str("<w:smallCaps />");
        }
        if self.not_small_caps {
            xml.push_str("<w:smallCaps w:val=\"0\" />");
        }
        if self.strike {
            xml.push_str("<w:strike />");
        }
        if self.highlight {
            xml.push_str("<w:highlight w:val=\"yellow\" />");
        }
        if self.underline {
            xml.push_str("<w:u w:val=\"single\" />");
        }
        if self.subscript {
            xml.push_str("<w:vertAlign w:val=\"subscript\" />");
        }
        if self.superscript {
            xml.push_str("<w:vertAlign w:val=\"superscript\" />");
        }
        if self.right_to_left {
            xml.push_str("<w:rtl />");
        }
        if let Some(language) = &self.language {
            xml.push_str(&format!("<w:lang w:val=\"{}\" />", escape(language)));
        }
        xml
    }

    /// Runs of text in a `tag` element. Words with ideographs stand apart so
    /// that Word sets them in the East Asian font.
    fn text_runs(&self, tag: &str, text: &str) -> String {
        let mut output = String::new();
        for (index, part) in text
            .split('\u{ad}')
            .filter(|part| !part.is_empty())
            .enumerate()
        {
            if index > 0 || text.starts_with('\u{ad}') {
                output.push_str(&self.run("<w:softHyphen />"));
            }
            for (east_asian, piece) in split_east_asian_words(part) {
                let text = escape(piece);
                if text.is_empty() {
                    continue;
                }
                let format = Self {
                    east_asian,
                    ..self.clone()
                };
                output.push_str(
                    &format.run(&format!("<w:{tag} xml:space=\"preserve\">{text}</w:{tag}>")),
                );
            }
        }
        output
    }

    fn run(&self, content: &str) -> String {
        let properties = self.to_xml();
        if properties.is_empty() {
            format!("<w:r>{content}</w:r>")
        } else {
            format!("<w:r><w:rPr>{properties}</w:rPr>{content}</w:r>")
        }
    }
}

/// The direction that `dir` sets, if any. Left to right leaves no mark.
fn is_right_to_left(attr: &Attr) -> Option<bool> {
    match attribute(attr, "dir") {
        Some("rtl") => Some(true),
        Some("ltr") => Some(false),
        _ => None,
    }
}

fn is_east_asian(character: char) -> bool {
    matches!(
        character,
        '\u{4e00}'..='\u{a4cf}'
            | '\u{f900}'..='\u{faff}'
            | '\u{fe10}'..='\u{fe1f}'
            | '\u{fe30}'..='\u{fe6f}'
            | '\u{ff00}'..='\u{ffee}'
            | '\u{1b000}'..='\u{1b16f}'
            | '\u{20000}'..='\u{2a6df}'
            | '\u{2a700}'..='\u{2ebef}'
            | '\u{2f800}'..='\u{2fa1f}'
            | '\u{30000}'..='\u{3134f}'
    )
}

/// Split text around the words that have East Asian characters.
fn split_east_asian_words(text: &str) -> Vec<(bool, &str)> {
    let mut pieces = Vec::new();
    let mut plain_start = 0;
    let mut position = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let trimmed = word.trim_end();
        if trimmed.contains(is_east_asian) {
            if plain_start < position {
                pieces.push((false, &text[plain_start..position]));
            }
            plain_start = position + trimmed.len();
            pieces.push((true, trimmed));
        }
        position += word.len();
    }
    if plain_start < text.len() {
        pieces.push((false, &text[plain_start..]));
    }
    pieces
}

/// How an item's paragraphs take part in its list.
#[derive(Clone, Copy, Debug)]
struct ListPlace {
    level: usize,
    number: usize,
}

/// Settings that apply to everything inside a block.
#[derive(Clone, Debug, Default)]
struct BlockFormat {
    style: Option<String>,
    alignment: Option<&'static str>,
    right_to_left: bool,
    list: Option<ListPlace>,
    in_table: bool,
    hanging: bool,
    /// Space between bibliography lines and entries, in twentieths of a point.
    line_spacing: Option<i64>,
    entry_spacing: Option<i64>,
}

struct DocumentWriter<'a> {
    options: &'a FormatOptions,
    context: &'a mut ConversionContext,
    document: &'a Document,
    reference: &'a Reference,
    next_id: u64,
    lists: NumberedLists,
    /// Link targets and the relationship that carries each.
    links: BTreeMap<String, u64>,
    pictures: Vec<Picture>,
    pdf_budget: crate::image_size::pdf::Budget,
    /// Footnotes by number; one inside another has the higher number.
    notes: BTreeMap<u64, String>,
    comments: Vec<String>,
    in_note: bool,
    /// Direction, language and tightness of the paragraph being written.
    note_context: (bool, Option<String>, bool),
    insertions: usize,
    deletions: usize,
    comment_insertions: usize,
    comment_deletions: usize,
    in_deletion: bool,
    /// Whether the next body paragraph opens a stretch of text.
    first_paragraph: bool,
    /// The next list paragraph starts an item and carries its marker.
    item_starts: bool,
    /// Whether a table has ended since the last one began. Pandoc then takes
    /// even the rest of an outer table for ordinary text.
    left_table: bool,
    section_numbers: Vec<i64>,
    section_level_shift: i64,
    /// How many blocks other than divisions are open.
    containers: usize,
    /// A part or chapter came before.
    follows_division: bool,
    /// Names of styles the text asks for, by what `folded` makes of them.
    custom_paragraph_styles: BTreeMap<String, String>,
    custom_character_styles: BTreeMap<String, String>,
    empty_paragraphs: bool,
    /// Number captions with fields.
    native_numbering: bool,
    captioned_tables: usize,
    captioned_figures: usize,
    /// What figures and tables are called.
    caption_labels: (&'static str, &'static str),
}

/// A bookmark name Word accepts: at most 40 characters, starting with `_`.
fn bookmark_name(identifier: &str) -> String {
    let name = format!("_{identifier}");
    let is_plain = name
        .chars()
        .all(|character| character.is_alphanumeric() || character == '_');
    if name.chars().count() <= 40 && is_plain {
        name
    } else {
        use sha1::{Digest, Sha1};
        let digest = Sha1::digest(identifier.as_bytes());
        let hash = digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("_{}", &hash[1..])
    }
}

impl BlockFormat {
    /// Take the indentation and the spacing of a bibliography from its attributes.
    fn set_bibliography(&mut self, attr: &Attr) {
        let spacing = |name, above: f64| {
            attribute(attr, name)
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|lines| *lines > above && lines.is_finite())
                .map(|lines| (lines * 240.0).round() as i64)
        };
        self.hanging = attr.classes.iter().any(|class| class == "hanging-indent");
        self.line_spacing = spacing("line-spacing", 1.0);
        self.entry_spacing = spacing("entry-spacing", 0.0);
    }
}

/// What the heading of an open section sets for the blocks in it.
struct SectionContext {
    level: i64,
    format: BlockFormat,
    run: RunFormat,
    /// Whether a paragraph in place of the section would be a first one.
    outer_first: bool,
}

/// The level of the heading that a block is or, as a Div, starts with.
fn opening_heading_level(block: &Block) -> Option<i64> {
    match block {
        Block::Header(level, ..) => Some(*level),
        Block::Div(_, children) => children.first().and_then(opening_heading_level),
        _ => None,
    }
}

/// Whether a heading at `level` or above starts another section in `blocks`.
fn has_heading_up_to(blocks: &[Block], level: i64) -> bool {
    blocks.iter().any(|block| match block {
        Block::Header(other, _, _) => *other <= level,
        Block::Div(_, children) => has_heading_up_to(children, level),
        _ => false,
    })
}

impl DocumentWriter<'_> {
    fn unique_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn paragraph_style(&self, name: &str) -> String {
        self.reference.styles.id(StyleKind::Paragraph, name)
    }

    fn character_style(&self, name: &str) -> String {
        self.reference.styles.id(StyleKind::Character, name)
    }

    fn set_custom_style(&mut self, style: &str, format: &mut BlockFormat) {
        self.custom_paragraph_styles
            .insert(folded(style), style.to_owned());
        format.style = Some(self.paragraph_style(style));
    }

    fn run_format_with_attr(&mut self, attr: &Attr, run: &RunFormat) -> RunFormat {
        let mut format = run.clone();
        if let Some(style) = attribute(attr, "custom-style") {
            self.custom_character_styles
                .insert(folded(style), style.to_owned());
            format.style = Some(self.character_style(style));
        }
        format.right_to_left = is_right_to_left(attr).unwrap_or(format.right_to_left);
        if let Some(language) = attribute(attr, "lang") {
            format.language = Some(language.to_owned());
        }
        format
    }

    fn body_style(&mut self) -> String {
        let name = if self.in_note {
            "Footnote Text"
        } else if std::mem::take(&mut self.first_paragraph) {
            "First Paragraph"
        } else {
            "Body Text"
        };
        self.paragraph_style(name)
    }

    fn paragraph_properties(&mut self, format: &BlockFormat, style: Option<&str>) -> String {
        let mut xml = String::new();
        if let Some(style) = style {
            xml.push_str(&format!("<w:pStyle w:val=\"{}\" />", escape(style)));
        }
        let mut indentation = None;
        if let Some(place) = format.list {
            if std::mem::take(&mut self.item_starts) {
                xml.push_str(&format!(
                    "<w:numPr><w:ilvl w:val=\"{}\" /><w:numId w:val=\"{}\" /></w:numPr>",
                    place.level, place.number
                ));
            } else {
                indentation = Some(720 * (place.level + 1));
            }
        }
        if format.right_to_left {
            xml.push_str("<w:bidi />");
        }
        if format.line_spacing.is_some() || format.entry_spacing.is_some() {
            xml.push_str("<w:spacing");
            if let Some(line) = format.line_spacing {
                xml.push_str(&format!(" w:line=\"{line}\" w:lineRule=\"auto\""));
            }
            if let Some(after) = format.entry_spacing {
                xml.push_str(&format!(" w:after=\"{after}\""));
            }
            xml.push_str(" />");
        }
        if format.hanging {
            xml.push_str("<w:ind w:left=\"720\" w:hanging=\"720\" />");
        }
        if let Some(left) = indentation {
            xml.push_str(&format!("<w:ind w:left=\"{left}\" w:firstLine=\"0\" />"));
        }
        if let Some(alignment) = format.alignment {
            xml.push_str(&format!("<w:jc w:val=\"{alignment}\" />"));
        }
        if xml.is_empty() {
            xml
        } else {
            format!("<w:pPr>{xml}</w:pPr>")
        }
    }

    fn paragraph(
        &mut self,
        content: &[Inline],
        style: Option<&str>,
        format: &BlockFormat,
        run: &RunFormat,
    ) -> String {
        let properties = self.paragraph_properties(format, style);
        self.note_context = (
            format.right_to_left,
            run.language.clone(),
            format.in_table || format.list.is_some(),
        );
        let mut runs = self.inlines(content, run);
        if matches!(content, [Inline::Math(MathType::InlineMath, _)]) {
            // Word would set a formula alone in a paragraph as a display.
            runs.push_str(&run.run("<w:t xml:space=\"preserve\">\u{200b}</w:t>"));
        }
        format!("<w:p>{properties}{runs}</w:p>")
    }

    /// Convert blocks; each entry of the result is one element of the body.
    fn blocks(&mut self, blocks: &[Block], format: &BlockFormat, run: &RunFormat) -> Vec<String> {
        let mut output = Vec::new();
        let mut follows_table = false;
        // Heading attributes can scope style, language, direction and CSL hanging indentation through a section.
        let mut section_contexts: Vec<SectionContext> = Vec::new();
        let mut current_format = (*format).clone();
        let mut current_run = (*run).clone();
        for block in blocks {
            if let Some(level) = opening_heading_level(block)
                && (self.containers == 0 || matches!(block, Block::Header(..)))
            {
                while let Some(ended) = section_contexts.last()
                    && ended.level >= level
                {
                    // Text after a section goes on as if it were not there.
                    self.first_paragraph = ended.outer_first;
                    section_contexts.pop();
                }
                let parent = section_contexts.last();
                current_format =
                    parent.map_or_else(|| (*format).clone(), |parent| parent.format.clone());
                current_run = parent.map_or_else(|| (*run).clone(), |parent| parent.run.clone());
            }
            if let Block::Header(level, attr, _) = block {
                let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
                if self.containers == 0 && has_class("csl-bib-body") {
                    current_format.set_bibliography(attr);
                }
                if self.containers == 0 {
                    if let Some(style) = attribute(attr, "custom-style") {
                        self.set_custom_style(style, &mut current_format);
                    }
                    if let Some(language) = attribute(attr, "lang") {
                        current_run.language = Some(language.to_owned());
                    }
                    if let Some(right_to_left) = is_right_to_left(attr) {
                        current_format.right_to_left = right_to_left;
                        current_run.right_to_left = right_to_left;
                    }
                }
                section_contexts.push(SectionContext {
                    level: *level,
                    format: current_format.clone(),
                    run: current_run.clone(),
                    outer_first: self.first_paragraph,
                });
            }
            let is_table = matches!(block, Block::Table(_));
            if is_table && follows_table {
                output.push("<w:p />".to_owned());
            }
            // Raw markup that is left out does not stand between two tables.
            let is_left_out = matches!(block, Block::RawBlock(format, _) if !format.eq_ignore_ascii_case("openxml"));
            follows_table = is_table || follows_table && is_left_out;
            // Headings count as sections only outside lists, quotations, tables
            // and notes.
            let holds_sections = matches!(block, Block::Div(..) | Block::Header(..));
            self.containers += usize::from(!holds_sections);
            self.block(block, &current_format, &current_run, &mut output);
            self.containers -= usize::from(!holds_sections);
        }
        output
    }

    fn with_bookmark(
        &mut self,
        identifier: &str,
        output: &mut Vec<String>,
        content: impl FnOnce(&mut Self, &mut Vec<String>),
    ) {
        if identifier.is_empty() {
            content(self, output);
            return;
        }
        let mut inner = Vec::new();
        content(self, &mut inner);
        let id = self.unique_id();
        output.push(format!(
            "<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\" />",
            escape(&bookmark_name(identifier))
        ));
        output.append(&mut inner);
        output.push(format!("<w:bookmarkEnd w:id=\"{id}\" />"));
    }

    fn block(
        &mut self,
        block: &Block,
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        match block {
            Block::Plain(content)
                if (format.list.is_some() || (format.in_table && !self.left_table))
                    && (!content.is_empty() || self.empty_paragraphs) =>
            {
                let compact = BlockFormat {
                    style: Some(self.paragraph_style("Compact")),
                    ..format.clone()
                };
                self.text_paragraphs(content, &compact, run, output);
                self.first_paragraph = content.iter().any(is_display);
            }
            Block::Plain(content) | Block::Para(content) => {
                if !content.is_empty() || self.empty_paragraphs {
                    self.text_paragraphs(content, format, run, output);
                }
            }
            Block::LineBlock(lines) => {
                let content = lines.join(&Inline::LineBreak);
                let is_formula =
                    matches!(content.as_slice(), [Inline::Math(MathType::DisplayMath, _)]);
                if is_formula || content.is_empty() {
                    self.block(&Block::Para(content), format, run, output);
                } else {
                    // Formulas stay in their lines.
                    let style = match &format.style {
                        Some(style) => style.clone(),
                        None => self.body_style(),
                    };
                    output.push(self.paragraph(&content, Some(&style), format, run));
                    self.first_paragraph |= content.iter().any(is_display);
                }
            }
            Block::Header(level, attr, content) => {
                self.first_paragraph = true;
                if !self.in_note && self.is_division(*level) {
                    if self.follows_division {
                        let section = self.reference.section_break();
                        output.push(format!("<w:p><w:pPr>{section}</w:pPr></w:p>"));
                    }
                    self.follows_division = true;
                }
                output.push(self.heading(*level, attr, content, format, run));
            }
            Block::HorizontalRule => {
                self.first_paragraph = true;
                output.push(HORIZONTAL_RULE.to_owned());
            }
            Block::BlockQuote(children) => {
                let style = if self.in_note {
                    "Footnote Block Text"
                } else {
                    "Block Text"
                };
                let inner = BlockFormat {
                    style: Some(self.paragraph_style(style)),
                    ..format.clone()
                };
                output.append(&mut self.blocks(children, &inner, run));
                self.first_paragraph = true;
            }
            Block::CodeBlock(attr, code) => {
                self.with_bookmark(&attr.identifier, output, |writer, output| {
                    let runs = writer.code_runs(attr, code, run);
                    let style = writer.paragraph_style("Source Code");
                    let properties = writer.paragraph_properties(format, Some(&style));
                    output.push(format!("<w:p>{properties}{runs}</w:p>"));
                });
                self.first_paragraph = true;
            }
            Block::RawBlock(raw_format, content) => {
                if raw_format.eq_ignore_ascii_case("openxml") {
                    output.push(content.clone());
                }
            }
            Block::BulletList(items) => {
                self.list(Marker::Bullet, items, format, run, output);
            }
            Block::OrderedList(attributes, items) => {
                self.list(Marker::Number(*attributes), items, format, run, output);
            }
            Block::DefinitionList(entries) => {
                let term_style = self.paragraph_style("Definition Term");
                for (term, definitions) in entries {
                    if !term.is_empty() || self.empty_paragraphs {
                        output.push(self.paragraph(term, Some(&term_style), format, run));
                    }
                    let inner = BlockFormat {
                        style: Some(self.paragraph_style("Definition")),
                        ..format.clone()
                    };
                    for definition in definitions {
                        output.append(&mut self.blocks(definition, &inner, run));
                    }
                }
                self.first_paragraph = true;
            }
            Block::Div(attr, children) => self.div(attr, children, format, run, output),
            Block::Table(table) => {
                if table_has_content(table) {
                    self.item_starts = false;
                }
                self.with_bookmark(&table.attr.identifier, output, |writer, output| {
                    writer.table(table, format, run, output);
                });
                self.first_paragraph = true;
            }
            Block::Figure(attr, caption, content) => {
                self.with_bookmark(&attr.identifier, output, |writer, output| {
                    writer.figure(attr, caption, content, format, run, output);
                });
                self.first_paragraph = true;
            }
        }
    }

    /// A paragraph of text. Displayed formulas inside it stand on their own.
    fn text_paragraphs(
        &mut self,
        content: &[Inline],
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        let mut parts = Vec::new();
        for part in content.chunk_by(|left, right| stands_apart(left) == stands_apart(right)) {
            let is_space = |inline: &&Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
            let start = part.iter().take_while(is_space).count();
            let end = part.len() - part[start..].iter().rev().take_while(is_space).count();
            if start < end {
                parts.push(&part[start..end]);
            }
        }
        let has_display = content.iter().any(is_display);
        if !content.iter().any(stands_apart) {
            parts = vec![content];
        }
        // Pandoc resets style for top-level display math even when adjacent whitespace is discarded.
        let has_display_spacing = content
            .iter()
            .any(|inline| matches!(inline, Inline::Math(MathType::DisplayMath, _)))
            && content
                .iter()
                .any(|inline| matches!(inline, Inline::Space | Inline::SoftBreak));
        let is_split = parts.len() > 1 || has_display_spacing;
        self.first_paragraph |= is_split;
        for part in parts {
            let style = match &format.style {
                Some(style) => style.clone(),
                None => self.body_style(),
            };
            if part.iter().any(stands_apart) {
                // Word centers a formula across the page, so lists do not apply.
                let displayed = BlockFormat {
                    list: None,
                    ..format.clone()
                };
                self.item_starts = false;
                output.push(self.paragraph(part, Some(&style), &displayed, run));
                self.first_paragraph = true;
            } else {
                output.push(self.paragraph(part, Some(&style), format, run));
                self.first_paragraph |= part.iter().any(is_display);
            }
        }
        if has_display {
            self.first_paragraph = true;
        }
    }

    fn heading(
        &mut self,
        level: i64,
        attr: &Attr,
        content: &[Inline],
        format: &BlockFormat,
        run: &RunFormat,
    ) -> String {
        let outer_note_context = std::mem::replace(
            &mut self.note_context,
            (
                format.right_to_left,
                run.language.clone(),
                format.in_table || format.list.is_some(),
            ),
        );
        let style = self.paragraph_style(&format!("Heading {level}"));
        let mut number = String::new();
        if self.options.number_sections
            && self.containers == 0
            && !attr.classes.iter().any(|class| class == "unnumbered")
            && let Some(text) =
                self.next_section_number(level.saturating_add(self.section_level_shift))
        {
            let numbered = RunFormat {
                style: Some("SectionNumber".to_owned()),
                ..run.clone()
            };
            number = numbered.run(&format!("<w:t xml:space=\"preserve\">{text}</w:t>"));
            number.push_str("<w:r><w:tab /></w:r>");
        }
        let properties = self.paragraph_properties(format, Some(&style));
        let mut runs = String::new();
        if attr.identifier.is_empty() {
            runs.push_str(&number);
            runs.push_str(&self.inlines(content, run));
        } else {
            let inner = self.inlines(content, run);
            let id = self.unique_id();
            runs.push_str(&format!(
                "<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\" />{number}{inner}<w:bookmarkEnd w:id=\"{id}\" />",
                escape(&bookmark_name(&attr.identifier))
            ));
        }
        let paragraph = format!("<w:p>{properties}{runs}</w:p>");
        self.note_context = outer_note_context;
        paragraph
    }

    /// Whether a heading starts a part or a chapter, which get a section of
    /// the document each.
    fn is_division(&self, level: i64) -> bool {
        match self.options.top_level_division {
            Some(TopLevelDivision::Part) => level <= 2,
            Some(TopLevelDivision::Chapter) => level == 1,
            _ => false,
        }
    }

    fn next_section_number(&mut self, level: i64) -> Option<String> {
        let depth = usize::try_from(level)
            .ok()
            .filter(|depth| (1..=1024).contains(depth))?;
        self.section_numbers.resize(depth, 0);
        let last = self.section_numbers.last_mut()?;
        *last = last.saturating_add(1);
        Some(
            self.section_numbers
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join("."),
        )
    }

    fn list(
        &mut self,
        marker: Marker,
        items: &[Vec<Block>],
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        let tasks: Option<Vec<_>> = match marker {
            Marker::Bullet if !items.is_empty() => items.iter().map(|item| task(item)).collect(),
            _ => None,
        };
        if let Some(tasks) = tasks {
            // Every box is a list of its own with that box as its bullet.
            for (is_done, item) in tasks {
                self.items(Marker::Task(is_done), &[item], format, run, output);
            }
        } else {
            self.items(marker, items, format, run, output);
        }
    }

    fn items(
        &mut self,
        marker: Marker,
        items: &[Vec<Block>],
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        if items.is_empty() {
            // Pandoc reserves a numbering instance even for an empty ordered list.
            if matches!(marker, Marker::Number(_)) {
                self.lists.start(marker);
            }
            self.item_starts = false;
            self.first_paragraph = true;
            return;
        }
        let number = self.lists.start(marker);
        let inner = BlockFormat {
            list: Some(ListPlace {
                level: format.list.map_or(0, |place| place.level + 1),
                number,
            }),
            ..format.clone()
        };
        for item in items {
            self.item_starts = true;
            self.first_paragraph = true;
            if item.is_empty() {
                continue;
            }
            if matches!(item[0], Block::BulletList(_) | Block::OrderedList(..)) {
                // The outer marker needs a paragraph of its own.
                let compact = self.paragraph_style("Compact");
                output.push(self.paragraph(&[], Some(&compact), &inner, run));
            }
            let start = output.len();
            output.append(&mut self.blocks(item, &inner, run));
            if matches!(marker, Marker::Task(_)) && (self.item_starts || is_box_before_list(item)) {
                // No paragraph shows the box, which says whether the task is done.
                self.item_starts = true;
                let compact = self.paragraph_style("Compact");
                output.insert(start, self.paragraph(&[], Some(&compact), &inner, run));
            }
        }
        self.item_starts = false;
        self.first_paragraph = true;
    }

    fn div(
        &mut self,
        attr: &Attr,
        children: &[Block],
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        let mut inner = format.clone();
        let mut inner_run = run.clone();
        if let Some(style) = attribute(attr, "custom-style") {
            self.set_custom_style(style, &mut inner);
        }
        if let Some(right_to_left) = is_right_to_left(attr) {
            inner.right_to_left = right_to_left;
            inner_run.right_to_left = right_to_left;
        }
        if let Some(language) = attribute(attr, "lang") {
            inner_run.language = Some(language.to_owned());
        }
        if attr.identifier == "refs" {
            inner.style = Some(self.paragraph_style("Bibliography"));
        }
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        if attr.identifier == "refs" || has_class("csl-bib-body") {
            inner.set_bibliography(attr);
        }
        // The name of a Div that is one section belongs on its heading. In lists,
        // quotations, tables and notes only a Div that claims to be one is.
        let can_be_section = has_class("section") || self.containers == 0 && !stays_container(attr);
        let named_heading = match children.first() {
            Some(Block::Header(level, heading, content))
                if can_be_section
                    && heading.identifier.is_empty()
                    && !attr.identifier.is_empty()
                    && !has_heading_up_to(&children[1..], *level) =>
            {
                Some(Block::Header(
                    *level,
                    Attr {
                        identifier: attr.identifier.clone(),
                        ..heading.clone()
                    },
                    content.clone(),
                ))
            }
            _ => None,
        };
        let heading_owns_div_id = matches!(
            children.first(),
            Some(Block::Header(_, heading, _)) if heading.identifier == attr.identifier
        );
        // Text after the division goes on as if it were not there.
        let outer_first = self.first_paragraph;
        self.first_paragraph = true;
        if let Some(heading) = named_heading {
            let mut children = children.to_vec();
            children[0] = heading;
            output.append(&mut self.blocks(&children, &inner, &inner_run));
        } else if heading_owns_div_id {
            output.append(&mut self.blocks(children, &inner, &inner_run));
        } else {
            self.with_bookmark(&attr.identifier, output, |writer, output| {
                output.append(&mut writer.blocks(children, &inner, &inner_run));
            });
        }
        self.first_paragraph = outer_first;
    }

    /// Code as highlighted runs, one line break between lines.
    fn code_runs(&mut self, attr: &Attr, code: &str, run: &RunFormat) -> String {
        // Token styles stand alone, without the formatting around them.
        let verbatim = |text: &str, style: &str| {
            let surrounding = match style {
                VERBATIM => run.clone(),
                _ => RunFormat::default(),
            };
            let format = RunFormat {
                style: Some(self.character_style(style)),
                ..surrounding
            };
            if style == VERBATIM {
                return format.text_runs("t", text);
            }
            format.run(&format!(
                "<w:t xml:space=\"preserve\">{}</w:t>",
                escape(text)
            ))
        };
        let lines = code_lines(self.options, attr, code)
            .unwrap_or_else(|| lines_of_tokens([(VERBATIM, without_last_line_end(code))]));
        let lines = lines.into_iter().map(|line| {
            line.iter()
                .map(|(style, text)| verbatim(text, style))
                .collect::<String>()
        });
        lines.collect::<Vec<_>>().join("<w:r><w:br /></w:r>")
    }
}

fn table_has_content(table: &Table) -> bool {
    !table.caption.long.is_empty()
        || table
            .caption
            .short
            .as_ref()
            .is_some_and(|content| !content.is_empty())
        || table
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
            .flat_map(|row| &row.cells)
            .any(|cell| !cell.blocks.is_empty())
}

/// Whether an inline is a displayed formula, by itself or alone in a span. Only
/// such a formula leaves its paragraph.
fn stands_apart(inline: &Inline) -> bool {
    let is_formula = |inline: &Inline| matches!(inline, Inline::Math(MathType::DisplayMath, _));
    match inline {
        Inline::Span(_, content) => matches!(content.as_slice(), [only] if is_formula(only)),
        inline => is_formula(inline),
    }
}

/// Whether an inline is or holds a displayed formula.
fn is_display(inline: &Inline) -> bool {
    match inline {
        Inline::Math(MathType::DisplayMath, _) => true,
        Inline::Emph(content)
        | Inline::Underline(content)
        | Inline::Strong(content)
        | Inline::Strikeout(content)
        | Inline::Superscript(content)
        | Inline::Subscript(content)
        | Inline::SmallCaps(content)
        | Inline::Quoted(_, content)
        | Inline::Cite(_, content)
        | Inline::Span(_, content) => content.iter().any(is_display),
        Inline::Link(_, content, _) | Inline::Image(_, content, _) => {
            content.iter().any(is_display)
        }
        _ => false,
    }
}

/// Whether an item without its box has only empty paragraphs before a list.
fn is_box_before_list(item: &[Block]) -> bool {
    item.iter()
        .find(|block| !matches!(block, Block::Plain(text) | Block::Para(text) if text.is_empty()))
        .is_some_and(|block| matches!(block, Block::BulletList(_) | Block::OrderedList(..)))
}

/// Whether the task of a list item is done, and the item without its box.
/// A paragraph that displayed math splits starts no task.
fn task(item: &[Block]) -> Option<(bool, Vec<Block>)> {
    let (first, rest) = item.split_first()?;
    let task = |content: &[Inline]| match content {
        [Inline::Str(mark)] if mark == "☐" => Some((false, Vec::new())),
        [Inline::Str(mark)] if mark == "☒" => Some((true, Vec::new())),
        _ if splits(content) => None,
        _ => task_item(content).map(|(is_done, content)| (is_done, content.to_vec())),
    };
    let (is_done, first) = match first {
        Block::Plain(content) => {
            let (is_done, content) = task(content)?;
            (is_done, Block::Plain(content))
        }
        Block::Para(content) => {
            let (is_done, content) = task(content)?;
            (is_done, Block::Para(content))
        }
        _ => return None,
    };
    Some((
        is_done,
        std::iter::once(first).chain(rest.iter().cloned()).collect(),
    ))
}

/// The pieces of a line of code: the name of a token style, and the text.
type CodeLine = Vec<(&'static str, String)>;

/// Highlighting works on lines, so the last line end starts no new one.
fn without_last_line_end(code: &str) -> &str {
    code.strip_suffix('\n').unwrap_or(code)
}

fn lines_of_tokens<'a>(tokens: impl IntoIterator<Item = (&'static str, &'a str)>) -> Vec<CodeLine> {
    let mut lines = vec![Vec::new()];
    for (style, text) in tokens {
        for (index, part) in text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut()
                && !part.is_empty()
            {
                line.push((style, part.to_owned()));
            }
        }
    }
    lines
}

/// The lines of highlighted code, or `None` if it is not to be highlighted.
pub(crate) fn code_lines(
    options: &FormatOptions,
    attr: &Attr,
    code: &str,
) -> Option<Vec<CodeLine>> {
    if matches!(options.syntax_highlighting, SyntaxHighlighting::None) {
        return None;
    }
    let definitions = &options.syntax_definition;
    let source = without_last_line_end(code);
    let tokens = crate::highlight::tokenize_classes(definitions, &attr.classes, source);
    if let Some(tokens) = tokens {
        return Some(lines_of_tokens(
            tokens
                .iter()
                .map(|token| (token.kind.latex_macro(), token.text.as_str())),
        ));
    }
    // Asking for line numbers formats code as source in any language. Each
    // line is one token then, also an empty line.
    crate::highlight::numbers_lines(definitions, &attr.classes, source).then(|| {
        let style = crate::highlight::TokenKind::Normal.latex_macro();
        code.split_terminator('\n')
            .map(|line| vec![(style, line.to_owned())])
            .collect()
    })
}

fn attribute<'a>(attr: &'a Attr, name: &str) -> Option<&'a str> {
    attr.key_values
        .iter()
        .find_map(|(key, value)| (key == name).then_some(value.as_str()))
}

fn encode(
    document: &Document,
    reference: &Reference,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<Vec<u8>, String> {
    let extensions = Extensions::of_writer("docx", options);
    let next_id = reference.first_free_id();
    let mut writer = DocumentWriter {
        options,
        context,
        document,
        reference,
        next_id,
        lists: NumberedLists::default(),
        links: BTreeMap::new(),
        pictures: Vec::new(),
        pdf_budget: Default::default(),
        notes: BTreeMap::new(),
        comments: Vec::new(),
        in_note: false,
        note_context: (false, None, false),
        insertions: 0,
        deletions: 0,
        comment_insertions: 0,
        comment_deletions: 0,
        in_deletion: false,
        first_paragraph: true,
        item_starts: false,
        left_table: false,
        section_numbers: options.number_offset.clone(),
        section_level_shift: crate::passes::section_level_shift(
            crate::passes::shallowest_heading(&document.blocks),
            &options.number_offset,
        ),
        containers: 0,
        follows_division: false,
        custom_paragraph_styles: BTreeMap::new(),
        custom_character_styles: BTreeMap::new(),
        empty_paragraphs: extensions.has("empty_paragraphs"),
        native_numbering: extensions.has("native_numbering"),
        captioned_tables: 0,
        captioned_figures: 0,
        caption_labels: document
            .metadata
            .get("lang")
            .map_or(("Figure", "Table"), |language| {
                caption_labels(&metadata_text(language))
            }),
    };
    let main_part = writer.main_part().map_err(|error| error.message)?;
    writer.finish_comment_revisions();
    writer.package(main_part)
}
