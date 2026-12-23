//! Partial RTF reader and writer for the typed document model.
//!
//! The writer emits fragments by default. Standalone output adds a small RTF
//! document shell; it does not attempt to reproduce every Pandoc template
//! variable or destination.

mod charset;
mod reader;
mod tokens;
pub use reader::RtfReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Block, Caption, Cell, Document, Inline, ListAttributes, MetaValue, Row, Table,
    Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::fmt::Write as _;

const FORMAT: &str = "rtf";

pub struct RtfWriter;

impl Writer for RtfWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            document,
            context,
            output: String::new(),
            list_depth: 0,
        };
        if options.standalone {
            renderer.write_standalone_prefix();
        }
        let has_title = document.metadata.get("title").and_then(meta_text);
        if options.standalone {
            if let Some(title) = has_title.as_deref() {
                renderer
                    .output
                    .push_str("{\\pard \\qc \\f0 \\sa180 \\li0 \\fi0 \\b \\fs36 ");
                renderer.write_text(title);
                renderer
                    .output
                    .push_str("\\par}\n{\\pard \\ql \\f0 \\sa180 \\li0 \\fi0 \\par}\n");
            }
        }
        renderer.write_blocks(&document.blocks, 0)?;
        if document.blocks.is_empty() && (!options.standalone || has_title.is_none()) {
            renderer.output.push('\n');
        }
        if options.standalone {
            renderer.output.push_str("}\n");
        }
        sink.write_main(renderer.output.as_bytes())
            .map_err(|error| FormatError::new("rtf", format!("failed writing output: {error}")))
    }
}

struct Renderer<'a> {
    document: &'a Document,
    context: &'a mut ConversionContext,
    output: String,
    list_depth: usize,
}

impl Renderer<'_> {
    fn write_standalone_prefix(&mut self) {
        self.output.push_str("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 \\fswiss Helvetica;}{\\f1 \\fmodern Courier;}}\n{\\colortbl;\\red255\\green0\\blue0;\\red0\\green0\\blue255;}\n");
        if contains_list(&self.document.blocks) {
            self.output.push_str("{\\*\\listtable{\\list\\listtemplateid1{\\listlevel\\levelnfc23\\levelnfcn23\\leveljc0\\leveljcn0\\levelfollow0\\levelstartat1\\levelindent0{\\leveltext\\'01\\u8226 ?;}{\\levelnumbers;}\\fi-360\\li360\\lin360 }{\\listname ;}\\listid1}\n}\n{\\*\\listoverridetable{\\listoverride\\listid1\\listoverridecount0\\ls1}}\n");
        }
        self.output.push_str("\\widowctrl\\hyphauto\n\n");
    }

    fn write_blocks(&mut self, blocks: &[Block], indent: usize) -> Result<(), FormatError> {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    self.write_paragraph(inlines, "\\ql", 180, indent, 0, false)?;
                }
                Block::Header(level, _, inlines) => {
                    self.output
                        .push_str("{\\pard \\ql \\f0 \\fs28 \\sa180 \\li0 \\fi0 \\b ");
                    self.write_inlines(inlines)?;
                    self.output.push_str("\\par}\n");
                    if *level <= 0 {
                        return Err(FormatError::new("rtf", "heading level must be positive"));
                    }
                }
                Block::LineBlock(lines) => {
                    self.output
                        .push_str("{\\pard \\ql \\f0 \\fs24 \\sa180 \\li0 \\fi0 ");
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            self.output.push_str("\\line ");
                        }
                        self.write_inlines(line)?;
                    }
                    self.output.push_str("\\par}\n");
                }
                Block::CodeBlock(_, code) => {
                    self.output
                        .push_str("{\\pard \\ql \\f1 \\fs20 \\sa180 \\li0 \\fi0 ");
                    for (index, line) in code.split('\n').enumerate() {
                        if index > 0 {
                            self.output.push_str("\\line ");
                        }
                        self.write_text(line);
                    }
                    self.output.push_str("\\par}\n");
                }
                Block::RawBlock(format, raw) if format == "rtf" => {
                    self.output.push_str(raw);
                    if !raw.ends_with('\n') {
                        self.output.push('\n');
                    }
                }
                Block::RawBlock(_, _) | Block::HorizontalRule => {}
                Block::BlockQuote(children) => self.write_blocks(children, indent + 720)?,
                Block::BulletList(items) => self.write_list(items, None, indent)?,
                Block::OrderedList(attributes, items) => {
                    self.write_list(items, Some(*attributes), indent)?
                }
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        self.write_paragraph(term, "\\ql", 0, indent, 0, true)?;
                        for definition in definitions {
                            self.write_blocks(definition, indent + 360)?;
                        }
                    }
                }
                Block::Table(table) => self.write_table(table, indent)?,
                Block::Figure(_, caption, content) => {
                    for child in content {
                        match child {
                            Block::Plain(inlines) | Block::Para(inlines)
                                if inlines
                                    .iter()
                                    .any(|inline| matches!(inline, Inline::Image(_, _, _))) =>
                            {
                                self.write_paragraph(inlines, "\\ql", 0, indent, 0, false)?;
                            }
                            other => self.write_blocks(std::slice::from_ref(other), indent)?,
                        }
                    }
                    self.write_figure_caption(caption, indent)?;
                }
                Block::Div(_, children) => self.write_blocks(children, indent)?,
            }
        }
        Ok(())
    }

    fn write_paragraph(
        &mut self,
        inlines: &[Inline],
        alignment: &str,
        after: i32,
        indent: usize,
        first_indent: i32,
        in_table: bool,
    ) -> Result<(), FormatError> {
        self.output.push_str("{\\pard ");
        if in_table {
            self.output.push_str("\\intbl ");
        }
        self.output.push_str(alignment);
        self.output.push_str(" \\f0 \\fs24 ");
        let _ = write!(self.output, "\\sa{after} \\li{indent} \\fi{first_indent} ");
        self.write_inlines(inlines)?;
        self.output.push_str("\\par}");
        self.output.push('\n');
        Ok(())
    }

    fn write_inlines(&mut self, inlines: &[Inline]) -> Result<(), FormatError> {
        for inline in inlines {
            match inline {
                Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                    self.write_text(text)
                }
                Inline::Space | Inline::SoftBreak => self.output.push(' '),
                Inline::LineBreak => self.output.push_str("\\line "),
                Inline::Emph(children) => self.write_styled("\\i", children)?,
                Inline::Underline(children) => self.write_styled("\\ul", children)?,
                Inline::Strong(children) => self.write_styled("\\b", children)?,
                Inline::Strikeout(children) => self.write_styled("\\strike", children)?,
                Inline::Superscript(children) => self.write_styled("\\super", children)?,
                Inline::Subscript(children) => self.write_styled("\\sub", children)?,
                Inline::SmallCaps(children) => self.write_styled("\\scaps", children)?,
                Inline::Quoted(kind, children) => {
                    self.write_text(
                        if matches!(kind, folio_core::model::QuoteType::SingleQuote) {
                            "‘"
                        } else {
                            "“"
                        },
                    );
                    self.write_inlines(children)?;
                    self.write_text(
                        if matches!(kind, folio_core::model::QuoteType::SingleQuote) {
                            "’"
                        } else {
                            "”"
                        },
                    );
                }
                Inline::Cite(_, children) | Inline::Span(_, children) => {
                    self.write_inlines(children)?
                }
                Inline::RawInline(format, raw) if format == "rtf" => self.output.push_str(raw),
                Inline::RawInline(_, _) => {}
                Inline::Link(_, label, target) => self.write_link(label, target)?,
                Inline::Image(_, alt, target) => self.write_image(target, alt)?,
                Inline::Note(blocks) => self.write_note(blocks)?,
            }
        }
        Ok(())
    }

    fn write_styled(&mut self, style: &str, children: &[Inline]) -> Result<(), FormatError> {
        self.output.push('{');
        self.output.push_str(style);
        self.output.push(' ');
        self.write_inlines(children)?;
        self.output.push('}');
        Ok(())
    }

    fn write_text(&mut self, text: &str) {
        for ch in text.chars() {
            match ch {
                '{' => self.output.push_str("\\{"),
                '}' => self.output.push_str("\\}"),
                '\\' => self.output.push_str("\\\\"),
                '\n' => self.output.push_str("\\line "),
                '\r' => {}
                _ if ch.is_ascii() && !ch.is_ascii_control() => self.output.push(ch),
                _ if ch.is_ascii_control() => self.output.push(' '),
                _ => {
                    let mut buffer = [0u16; 2];
                    for unit in ch.encode_utf16(&mut buffer).iter() {
                        let _ = write!(self.output, "\\u{} ?", unit);
                    }
                }
            }
        }
    }

    fn write_link(&mut self, label: &[Inline], target: &Target) -> Result<(), FormatError> {
        self.output.push_str("{\\field{\\*\\fldinst{HYPERLINK \"");
        for ch in target.url.chars() {
            match ch {
                '"' => self.output.push_str("\\\""),
                '{' => self.output.push_str("\\{"),
                '}' => self.output.push_str("\\}"),
                '\\' => self.output.push_str("\\\\"),
                _ => self.output.push(ch),
            }
        }
        self.output.push_str("\"}}{\\fldrslt{\\ul\n");
        self.write_inlines(label)?;
        self.output.push_str("\n}}}\n");
        Ok(())
    }

    fn write_note(&mut self, blocks: &[Block]) -> Result<(), FormatError> {
        self.output
            .push_str("{\\super\\chftn}{\\*\\footnote\\chftn\\~\\plain\\pard ");
        self.write_blocks(blocks, 0)?;
        self.output.push('}');
        Ok(())
    }

    fn write_list(
        &mut self,
        items: &[Vec<Block>],
        ordered: Option<ListAttributes>,
        indent: usize,
    ) -> Result<(), FormatError> {
        self.list_depth += 1;
        for (index, item) in items.iter().enumerate() {
            let left = indent + 360 * (self.list_depth);
            let level = self.list_depth - 1;
            let first = -360i32;
            self.output.push_str("{\\pard \\ql \\f0 \\fs24 ");
            let _ = write!(
                self.output,
                "\\sa0 \\li{left} \\fi{first}\\ls1\\ilvl{level}\\tx{left} {{\\listtext\\tab "
            );
            if let Some(attributes) = ordered {
                let number = attributes.start.saturating_add(index as i64);
                let _ = write!(self.output, "{number}. ");
            } else {
                self.output.push_str("\\bullet ");
            }
            self.output.push_str("\\tab} ");
            if let Some(first_block) = item.first() {
                match first_block {
                    Block::Plain(inlines) | Block::Para(inlines) => self.write_inlines(inlines)?,
                    other => self.write_blocks(std::slice::from_ref(other), left)?,
                }
                for block in item.iter().skip(1) {
                    if matches!(block, Block::BulletList(_) | Block::OrderedList(_, _)) {
                        self.output.push_str("\\par}\n");
                        self.write_blocks(std::slice::from_ref(block), left + 360)?;
                        self.output.push_str("{\\pard ");
                    } else {
                        self.write_blocks(std::slice::from_ref(block), left + 360)?;
                    }
                }
            }
            if index + 1 == items.len() {
                self.output.push_str("\\sa180");
            }
            self.output.push_str("\\par}\n");
        }
        self.list_depth -= 1;
        Ok(())
    }

    fn write_table(&mut self, table: &Table, indent: usize) -> Result<(), FormatError> {
        let columns = table.columns.len().max(1);
        let alignments = table
            .columns
            .iter()
            .map(|column| column.alignment)
            .collect::<Vec<_>>();
        let width = 8640usize;
        let mut boundaries = Vec::with_capacity(columns);
        for index in 1..=columns {
            boundaries.push(width * index / columns);
        }
        self.write_table_rows(&table.head.rows, &boundaries, &alignments, true, indent)?;
        for body in &table.bodies {
            self.write_table_rows(
                &body.intermediate_head,
                &boundaries,
                &alignments,
                false,
                indent,
            )?;
            self.write_table_rows(&body.body_rows, &boundaries, &alignments, false, indent)?;
        }
        self.write_table_rows(&table.foot.rows, &boundaries, &alignments, false, indent)?;
        self.output
            .push_str("{\\pard \\ql \\f0 \\fs24 \\sa180 \\li0 \\fi0 \\par}\n");
        Ok(())
    }

    fn write_table_rows(
        &mut self,
        rows: &[Row],
        boundaries: &[usize],
        alignments: &[Alignment],
        header: bool,
        indent: usize,
    ) -> Result<(), FormatError> {
        for row in rows {
            self.output.push_str("{\n\\trowd \\trgaph120\n");
            for boundary in boundaries {
                if header {
                    self.output.push_str("\\clbrdrb\\brdrs");
                }
                let _ = write!(self.output, "\\cellx{}", boundary + indent);
            }
            self.output.push_str("\n\\trkeep\\intbl\n{\n");
            for index in 0..boundaries.len() {
                let cell = row.cells.get(index);
                self.output.push('{');
                self.output.push('{');
                if let Some(cell) = cell {
                    let alignment = alignments.get(index).copied().unwrap_or(cell.alignment);
                    self.write_cell(cell, alignment)?;
                } else {
                    self.output
                        .push_str("\\pard\\intbl \\ql \\f0 \\fs24 \\sa0 \\li0 \\fi0 \\par");
                }
                self.output.push_str("}\n\\cell}\n");
            }
            self.output.push_str("}\n\\intbl\\row}\n");
        }
        Ok(())
    }

    fn write_cell(&mut self, cell: &Cell, alignment: Alignment) -> Result<(), FormatError> {
        self.output.push_str("\\pard\\intbl ");
        self.output.push_str(match alignment {
            Alignment::Right => "\\qr ",
            Alignment::Center => "\\qc ",
            Alignment::Default | Alignment::Left => "\\ql ",
        });
        self.output.push_str("\\f0 \\fs24 \\sa0 \\li0 \\fi0 ");
        self.write_blocks_inline(cell)?;
        self.output.push_str("\\par");
        Ok(())
    }

    fn write_blocks_inline(&mut self, cell: &Cell) -> Result<(), FormatError> {
        for block in &cell.blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => self.write_inlines(inlines)?,
                _ => self.write_blocks(std::slice::from_ref(block), 0)?,
            }
        }
        Ok(())
    }

    fn write_figure_caption(
        &mut self,
        caption: &Caption,
        indent: usize,
    ) -> Result<(), FormatError> {
        if !caption.long.is_empty() {
            for block in &caption.long {
                match block {
                    Block::Plain(inlines) | Block::Para(inlines) => {
                        self.write_paragraph(inlines, "\\ql", 0, indent, 0, false)?;
                    }
                    other => self.write_blocks(std::slice::from_ref(other), indent)?,
                }
            }
        } else if let Some(short) = &caption.short {
            self.write_paragraph(short, "\\ql", 0, indent, 0, false)?;
        }
        Ok(())
    }

    fn write_image(&mut self, target: &Target, alt: &[Inline]) -> Result<(), FormatError> {
        let asset = self
            .document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == target.url)
            .and_then(|reference| self.document.media.get(&reference.digest))
            .cloned();
        let asset = if let Some(asset) = asset {
            Some(asset)
        } else {
            match self.context.resolve(&target.url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => Some(asset),
                Ok(ResolvedResource::Remote(_)) => None,
                Err(error) => return Err(FormatError::new("rtf", error.to_string())),
            }
        };
        if let Some(asset) = asset {
            if let Some((kind, width, height)) = image_dimensions(&asset.bytes) {
                self.output.push_str("{\\pict\\");
                self.output.push_str(kind);
                let _ = write!(
                    self.output,
                    "\\picw{width}\\pich{height}\\picwgoal{}\\pichgoal{} ",
                    width.saturating_mul(20),
                    height.saturating_mul(20)
                );
                for byte in asset.bytes.iter() {
                    let _ = write!(self.output, "{byte:02x}");
                }
                self.output.push('}');
                return Ok(());
            }
        }
        self.write_inlines(alt)
    }
}

fn image_dimensions(bytes: &[u8]) -> Option<(&'static str, usize, usize)> {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.starts_with(PNG) && bytes.len() >= 24 {
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?) as usize;
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?) as usize;
        return Some(("pngblip", width, height));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        return Some(("jpegblip", 0, 0));
    }
    None
}

fn meta_text(value: &MetaValue) -> Option<String> {
    match value {
        MetaValue::String(value) => Some(value.clone()),
        MetaValue::Inlines(inlines) => {
            let mut output = String::new();
            for inline in inlines {
                match inline {
                    Inline::Str(text) => output.push_str(text),
                    Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
                    _ => {}
                }
            }
            Some(output)
        }
        _ => None,
    }
}

fn contains_list(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::BulletList(_) | Block::OrderedList(_, _) => true,
        Block::BlockQuote(children) | Block::Div(_, children) => contains_list(children),
        Block::Figure(_, _, children) => contains_list(children),
        _ => false,
    })
}
