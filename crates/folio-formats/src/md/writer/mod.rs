//! One writer for Pandoc's Markdown, CommonMark and Markua output formats.
//! Extension switches decide the syntax; the variant covers what remains.
mod blocks;
mod escape;
mod html;
mod inlines;
mod markdown_attribute;
mod metadata;
pub(crate) mod plain;
mod tables;

use crate::layout::blocks::clear_link_identifiers;
use crate::layout::references::References;
use crate::layout::{Doc, Node, blankline, cat, cr};
use crate::markdown::MarkdownOptions;
use crate::registry::{ArtifactSink, BlockPosition, FormatError, FormatOptions, Writer};
use crate::template::{self, FragmentWriter};
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use crate::writer::WrapMode;
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;
use std::borrow::Cow;

const MAX_DEPTH: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Variant {
    Markdown,
    CommonMark,
    Markua,
    /// Markdown's layout without its markup, as far as extensions do not add some.
    Plain,
}

/// Writer for one named format of the family.
pub struct MarkdownWriter {
    format: &'static str,
    variant: Variant,
}

impl MarkdownWriter {
    pub fn new(name: &str) -> Option<Self> {
        let (format, variant) = match name {
            "markdown" => ("markdown", Variant::Markdown),
            "markdown_strict" => ("markdown_strict", Variant::Markdown),
            "markdown_mmd" => ("markdown_mmd", Variant::Markdown),
            "markdown_phpextra" => ("markdown_phpextra", Variant::Markdown),
            "markdown_github" => ("markdown_github", Variant::Markdown),
            "commonmark" => ("commonmark", Variant::CommonMark),
            "commonmark_x" => ("commonmark_x", Variant::CommonMark),
            "gfm" => ("gfm", Variant::CommonMark),
            "markua" => ("markua", Variant::Markua),
            "ipynb" => ("ipynb", Variant::Markdown),
            "plain" => ("plain", Variant::Plain),
            _ => return None,
        };
        Some(Self { format, variant })
    }
}

impl Writer for MarkdownWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let error = |message: String| FormatError::new(self.format, message);
        let extensions = MarkdownOptions::for_writer_format(self.format)
            .and_then(|extensions| extensions.apply_overrides(&options.extensions))
            .map_err(|failure| error(failure.to_string()))?;
        let options = &effective_options(options, &extensions);
        let mut renderer = Renderer::new(self, options, extensions, context);
        // Notes in metadata are numbered first, even when it is not printed.
        let metadata = template::metadata_context(document, options, &mut renderer)?;
        // The contents can take notes and link labels even if nothing prints them.
        let contents = options
            .table_of_contents
            .then(|| renderer.table_of_contents(document))
            .transpose()?;
        let metadata_has_notes = renderer.has_pending();
        let mut variables = None;
        if template::is_wanted(options) {
            let title_block = if renderer.on("yaml_metadata_block") {
                metadata::yaml_block(&metadata)
            } else if renderer.on("pandoc_title_block") {
                metadata::percent_block(&metadata)
            } else if renderer.on("mmd_title_block") {
                metadata::multimarkdown_block(&metadata)
            } else {
                Doc::default()
            };
            let mut context = template::with_user_variables(metadata, options)?;
            context.define("titleblock", title_block);
            if let Some(contents) = contents {
                context.define("toc", contents.clone());
                context.define("table-of-contents", contents);
            }
            variables = Some(context);
        }
        let blocks = renderer.without_bibliography(&document.blocks);
        let body = renderer.blocks_and_notes(blocks)?;
        let columns = crate::layout::blocks::wrap_columns(options);
        let body_columns = options.template.body_columns(self.format, columns);
        let body = if body_columns == columns {
            body
        } else {
            body.nowrap_nested()
        };
        let mut body = laid_out_between_breaks(body, body_columns);
        if options.markup.reference_location == BlockPosition::Document {
            if renderer.ends_with_links {
                body = body.chomp();
            } else if !renderer.notes.is_empty()
                && (renderer.on("footnotes") || renderer.variant == Variant::Markua)
            {
                // A line end that the template cannot take away.
                body = cat![body.chomp(), crate::layout::prefixed("", cr())];
            }
        }
        // Notes of the metadata before the first heading start a paragraph.
        if options.markup.reference_location == BlockPosition::Section
            && metadata_has_notes
            && variables.is_some()
            && matches!(blocks.first(), Some(Block::Header(..)))
        {
            body = cat![blankline(), body];
        } else if matches!(body.nodes().first(), Some(Node::Blank(_))) {
            // Other blank lines before the contents are dropped, not merged.
            body = body.nestle();
        }
        let output = match variables {
            Some(variables) => {
                // Link targets end without a line end, and notes with one that
                // does not merge with those of the template.
                let at_end = options.markup.reference_location == BlockPosition::Document;
                let body = if at_end && renderer.ends_with_links {
                    body.chomp()
                } else if at_end
                    && renderer.ends_with_notes
                    && (renderer.on("footnotes") || renderer.variant == Variant::Markua)
                {
                    let notes = body.chomp();
                    if matches!(notes.nodes().last(), Some(Node::Lines(text)) if text.ends_with('\n'))
                    {
                        notes
                    } else {
                        cat![notes, Node::Lines("\n".into())]
                    }
                } else {
                    body
                };
                template::fill(self.format, options, variables, body)?
            }
            None => {
                let mut output = body.render(None);
                if !output.ends_with('\n') {
                    output.push('\n');
                }
                output
            }
        };
        sink.write_main(output.as_bytes())
            .map_err(|failure| error(format!("failed writing output: {failure}")))
    }
}

/// Lay a body out except for the line ends around it, which a template can merge
/// with its own. Many small nodes take several times the memory.
fn laid_out_between_breaks(mut body: Doc, columns: Option<usize>) -> Doc {
    let is_break = |node: &Node| match node {
        Node::Text(text) => text.is_empty(),
        node => matches!(node, Node::Cr | Node::NewLine | Node::Blank(_)),
    };
    let nodes = body.nodes_mut();
    let is_gap = |node: &Node| *node == Node::Space || is_break(node) && *node != Node::NewLine;
    if !nodes.is_empty() && nodes.iter().all(is_gap) {
        return blankline();
    }
    let end = nodes
        .iter()
        .rposition(|node| !is_break(node))
        .map_or(0, |last| last + 1);
    let after = nodes.split_off(end);
    let start = nodes.iter().take_while(|node| is_break(node)).count();
    let contents = nodes.split_off(start);
    if !contents.is_empty() {
        let mut middle = Doc::default();
        contents.into_iter().for_each(|node| middle.push(node));
        // Even empty text keeps the line ends around it apart.
        body.push(Node::Lines(middle.render(columns)));
    }
    for node in after {
        match node {
            // Further blank lines come from raw text, whose line ends all count.
            Node::Blank(count) if count > 1 => {
                (0..=count).for_each(|_| body.push(Node::NewLine));
            }
            node => body.push(node),
        }
    }
    body
}

/// The Markdown source of blocks that are part of another format's document.
pub(crate) fn fragment(
    format: &str,
    blocks: &[Block],
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let writer = MarkdownWriter::new(format)
        .ok_or_else(|| FormatError::new(format, "unknown Markdown profile"))?;
    let extensions = MarkdownOptions::for_writer_format(writer.format)
        .and_then(|extensions| extensions.apply_overrides(&options.extensions))
        .map_err(|failure| FormatError::new(format, failure.to_string()))?;
    let options = &effective_options(options, &extensions);
    Renderer::new(&writer, options, extensions, context).body(blocks)
}

/// With `hard_line_breaks` a line break added by wrapping would be a hard one.
fn effective_options<'a>(
    options: &'a FormatOptions,
    extensions: &MarkdownOptions,
) -> Cow<'a, FormatOptions> {
    if !extensions.extension_enabled("hard_line_breaks") || options.wrap == WrapMode::None {
        return Cow::Borrowed(options);
    }
    let mut options = options.clone();
    options.wrap = WrapMode::None;
    Cow::Owned(options)
}

impl FragmentWriter for Renderer<'_> {
    fn keeps_last_space(&self) -> bool {
        true
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Renderer::inlines(self, inlines)
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        if self.variant == Variant::Plain {
            let contents = if self.options.markup.reference_location == BlockPosition::Block {
                self.blocks_and_notes(blocks)
            } else {
                Renderer::blocks(self, blocks)
            };
            let mut contents = contents?;
            // In metadata a last `Plain` is a paragraph.
            if contents.nodes().last() == Some(&Node::Cr) {
                contents.push(blankline());
            }
            return Ok(contents);
        }
        if self.options.markup.reference_location == BlockPosition::Block && !blocks.is_empty() {
            return Ok(cat![self.blocks_and_notes(blocks)?.chomp(), blankline()]);
        }
        let content = Renderer::blocks(self, blocks)?;
        if content.is_empty() {
            return Ok(content);
        }
        if matches!(blocks.last(), Some(Block::RawBlock(..))) {
            return Ok(cat![content.chomp(), cr()]);
        }
        Ok(cat![content, blankline()])
    }
}

/// HTML with a character reference for the line end of each blank line.
fn blank_lines_as_references(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(end) = rest.find('\n') {
        let (line, after) = rest.split_at(end + 1);
        out.push_str(line);
        let content = after.trim_start_matches(|ch: char| ch.is_whitespace() && ch != '\n');
        rest = match content.strip_prefix('\n') {
            Some(next) => {
                out.push_str(&after[..after.len() - content.len()]);
                out.push_str("&#10;");
                next
            }
            None => after,
        };
    }
    out + rest
}

struct Renderer<'a> {
    format: &'static str,
    variant: Variant,
    options: &'a FormatOptions,
    extensions: MarkdownOptions,
    context: &'a mut ConversionContext,
    /// Whether `<` and `>` are escaped with a backslash.
    angle_brackets: bool,
    /// The `smart` extension, which every word asks for.
    smart: bool,
    notes: Vec<Vec<Block>>,
    /// How many of the notes are written.
    written_notes: usize,
    references: References,
    /// Whether the last notes and link targets had any link targets.
    ends_with_links: bool,
    /// Whether they had notes and no link targets.
    ends_with_notes: bool,
    /// Whether a label alone is a link here.
    shortcut: bool,
    identifiers: IdentifierRegistry,
    depth: usize,
    image_depth: usize,
    in_list: bool,
    /// Inside a superscript or subscript, where a space needs a backslash.
    escape_spaces: bool,
    in_inline_math: bool,
    in_delimited: bool,
    /// The depth of a paragraph's own inlines, whose lines after a break need the
    /// same escapes as its first.
    lead_depth: Option<usize>,
}

impl<'a> Renderer<'a> {
    fn new(
        writer: &MarkdownWriter,
        options: &'a FormatOptions,
        extensions: MarkdownOptions,
        context: &'a mut ConversionContext,
    ) -> Self {
        let angle_brackets = writer.variant == Variant::CommonMark
            || extensions.extension_enabled("all_symbols_escapable");
        let smart = extensions.extension_enabled("smart");
        Self {
            format: writer.format,
            variant: writer.variant,
            options,
            extensions,
            context,
            angle_brackets,
            smart,
            notes: Vec::new(),
            written_notes: 0,
            references: References::default(),
            ends_with_links: false,
            ends_with_notes: false,
            shortcut: true,
            identifiers: IdentifierRegistry::default(),
            depth: 0,
            image_depth: 0,
            in_list: false,
            escape_spaces: false,
            in_inline_math: false,
            in_delimited: false,
            lead_depth: None,
        }
    }

    fn table_of_contents(&mut self, document: &Document) -> Result<Doc, FormatError> {
        let mut contents = vec![template::table_of_contents(document, self.options)];
        if !matches!(self.variant, Variant::Markdown | Variant::Plain) && !self.on("attributes")
            || !(self.on("attributes") || self.on("link_attributes"))
        {
            clear_link_identifiers(&mut contents);
        }
        let mut contents = cat![self.blocks(&contents)?, blankline()];
        if self.options.markup.reference_location == BlockPosition::Block {
            contents.push(self.notes_and_links()?);
        }
        Ok(contents)
    }

    /// The blocks and the notes they collected.
    fn body(&mut self, blocks: &[Block]) -> Result<String, FormatError> {
        let body = self
            .blocks_and_notes(blocks)?
            .chomp()
            .trim_start_blanks()
            .render(crate::layout::blocks::wrap_columns(self.options));
        Ok(body)
    }

    fn blocks_and_notes(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let mut body = Doc::default();
        let position = self.options.markup.reference_location;
        for range in crate::layout::blocks::note_ranges(blocks, position) {
            let end = range.end;
            body.push(self.blocks_in(blocks, range)?);
            body.push(self.notes_and_links()?);
            if end < blocks.len() && !matches!(body.nodes().last(), Some(Node::Blank(_))) {
                body.push(blankline());
            }
        }
        Ok(body)
    }

    /// The blocks to write: the bibliography at the end comes back from the
    /// citations.
    fn without_bibliography<'b>(&self, blocks: &'b [Block]) -> &'b [Block] {
        match blocks.split_last() {
            Some((Block::Div(attr, _), before))
                if attr.identifier == "refs" && self.on("citations") =>
            {
                before
            }
            _ => blocks,
        }
    }

    /// The notes and link targets since the last call.
    fn notes_and_links(&mut self) -> Result<Doc, FormatError> {
        let notes = self.notes()?;
        let links = self.link_definitions();
        self.ends_with_links = !links.is_empty();
        self.ends_with_notes = !notes.is_empty() && links.is_empty();
        Ok(cat![notes, links])
    }

    /// Whether notes or link targets wait to be written.
    fn has_pending(&self) -> bool {
        self.written_notes < self.notes.len() || !self.references.is_empty()
    }

    fn link_definitions(&mut self) -> Doc {
        let keeps_attributes = self.on("link_attributes") || self.on("attributes");
        let columns = (self.options.wrap != WrapMode::None).then_some(self.options.columns);
        self.references.definitions(columns, |attr| {
            if keeps_attributes && !blocks::is_empty_attr(attr) {
                escape::breakable_attributes(attr, &self.options.identifier_prefix)
            } else {
                Doc::default()
            }
        })
    }

    fn on(&self, extension: &str) -> bool {
        self.extensions.extension_enabled(extension)
    }

    fn tab_stop(&self) -> usize {
        let widest = crate::writer::MAX_TAB_STOP;
        self.options.tab_stop.unwrap_or(4).clamp(1, widest)
    }

    /// A blank line would end an HTML block in CommonMark; write it as a
    /// character reference instead.
    fn html_block(&self, html: &str) -> Doc {
        crate::layout::text(&if self.variant == Variant::CommonMark {
            blank_lines_as_references(html)
        } else {
            html.to_owned()
        })
    }

    fn error(&self, message: String) -> FormatError {
        FormatError::new(self.format, message)
    }

    /// Whether a reader would give the heading this identifier by itself.
    fn automatic_identifier(&mut self, inlines: &[Inline], identifier: &str) -> bool {
        let automatic = self.identifiers.register(
            IdentifierOptions {
                auto: self.on("auto_identifiers") || self.on("gfm_auto_identifiers"),
                gfm: self.on("gfm_auto_identifiers"),
                ascii: self.on("ascii_identifiers"),
            },
            inlines,
        );
        automatic == identifier
    }

    fn markua_attr(&self, attr: &folio_core::model::Attr) -> Doc {
        crate::layout::text(&escape::markua_attributes(
            attr,
            &self.options.identifier_prefix,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::model::Block;
    use folio_core::resource::ResourceOptions;

    fn markdown(inline: Inline) -> String {
        let blocks = [Block::Para(vec![inline, Inline::Str("t".into())])];
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        super::fragment("markdown", &blocks, &FormatOptions::default(), &mut context).unwrap()
    }

    #[test]
    fn only_edge_breaks_move_outside_delimiters() {
        let a = || Inline::Str("a".into());
        assert_eq!(
            markdown(Inline::Strong(vec![a(), Inline::LineBreak])),
            "**a\\**\nt"
        );
        assert_eq!(
            markdown(Inline::Strong(vec![a(), Inline::LineBreak, a()])),
            "**a\\\na**t"
        );
        assert_eq!(
            markdown(Inline::Emph(vec![a(), Inline::SoftBreak])),
            "*a* t"
        );
    }
}
