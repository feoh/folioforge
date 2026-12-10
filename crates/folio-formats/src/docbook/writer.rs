//! DocBook 4 and 5 output from the shared document model.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MetaValue, Table};
use folio_core::resource::ConversionContext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocBookVersion {
    V4,
    V5,
}

#[derive(Clone, Copy, Debug)]
pub struct DocBookWriter(pub DocBookVersion);

impl Writer for DocBookWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut out = String::new();
        if options.standalone {
            out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
            match self.0 {
                DocBookVersion::V4 => out.push_str("<!DOCTYPE article PUBLIC \"-//OASIS//DTD DocBook EBNF Module V1.1CR1//EN\" \"http://www.oasis-open.org/docbook/xml/mathml/1.1CR1/dbmathml.dtd\">\n<article"),
                DocBookVersion::V5 => out.push_str("<!DOCTYPE article>\n<article xmlns=\"http://docbook.org/ns/docbook\" xmlns:mml=\"http://www.w3.org/1998/Math/MathML\" xmlns:xlink=\"http://www.w3.org/1999/xlink\""),
            }
            if self.0 == DocBookVersion::V5 {
                out.push_str(" version=\"5.0\">\n");
            } else {
                out.push_str(">\n");
            }
            if let Some(title) = document.metadata.get("title") {
                out.push_str("<info><title>");
                text(&meta_text(title), &mut out);
                out.push_str("</title></info>\n");
            }
        }
        let mut levels = Vec::new();
        for block in &document.blocks {
            block_out(block, self.0, &mut out, &mut levels)?;
        }
        while levels.pop().is_some() {
            out.push_str("</section>\n");
        }
        if options.standalone {
            out.push_str("</article>\n");
        }
        sink.write_main(out.as_bytes())
            .map_err(|e| FormatError::new("docbook", format!("failed writing output: {e}")))
    }
}

fn block_out(
    block: &Block,
    version: DocBookVersion,
    out: &mut String,
    levels: &mut Vec<i64>,
) -> Result<(), FormatError> {
    match block {
        Block::Plain(i) | Block::Para(i) => {
            out.push_str("<para>");
            inlines(i, version, out);
            out.push_str("</para>\n");
        }
        Block::Header(level, attr, title) => {
            let level = (*level).max(1);
            while levels.last().is_some_and(|n| *n >= level) {
                levels.pop();
                out.push_str("</section>\n");
            }
            while levels.len() < (level as usize).saturating_sub(1) {
                out.push_str("<section><title></title>\n");
                levels.push(levels.len() as i64 + 1);
            }
            out.push_str("<section");
            id_attr(&attr.identifier, version, out);
            out.push_str("><title>");
            inlines(title, version, out);
            out.push_str("</title>\n");
            levels.push(level);
        }
        Block::CodeBlock(_, code) => {
            out.push_str("<programlisting>");
            text(code, out);
            out.push_str("</programlisting>\n");
        }
        Block::BlockQuote(children) => {
            out.push_str("<blockquote><para>");
            blocks_inline_children(children, version, out, levels)?;
            out.push_str("</para></blockquote>\n");
        }
        Block::BulletList(items) => {
            out.push_str("<itemizedlist>\n");
            for item in items {
                out.push_str("<listitem>");
                for b in item {
                    block_out(b, version, out, levels)?;
                }
                out.push_str("</listitem>\n");
            }
            out.push_str("</itemizedlist>\n");
        }
        Block::OrderedList(_, items) => {
            out.push_str("<orderedlist>\n");
            for item in items {
                out.push_str("<listitem>");
                for b in item {
                    block_out(b, version, out, levels)?;
                }
                out.push_str("</listitem>\n");
            }
            out.push_str("</orderedlist>\n");
        }
        Block::HorizontalRule => out.push_str("<bridgehead> </bridgehead>\n"),
        Block::Table(t) => table(t, version, out),
        Block::Div(attr, children) => {
            out.push_str("<section");
            id_attr(&attr.identifier, version, out);
            out.push('>');
            for b in children {
                block_out(b, version, out, levels)?;
            }
            out.push_str("</section>\n");
        }
        Block::Figure(_, caption, children) => {
            out.push_str("<figure>");
            for b in children {
                block_out(b, version, out, levels)?;
            }
            if !caption.long.is_empty() {
                out.push_str("<title>");
                for b in &caption.long {
                    block_out(b, version, out, levels)?;
                }
                out.push_str("</title>");
            }
            out.push_str("</figure>\n");
        }
        Block::LineBlock(lines) => {
            out.push_str("<literallayout>");
            for l in lines {
                inlines(l, version, out);
                out.push('\n');
            }
            out.push_str("</literallayout>\n");
        }
        Block::DefinitionList(entries) => {
            out.push_str("<variablelist>");
            for (term, defs) in entries {
                out.push_str("<varlistentry><term>");
                inlines(term, version, out);
                out.push_str("</term><listitem>");
                for d in defs {
                    for b in d {
                        block_out(b, version, out, levels)?;
                    }
                }
                out.push_str("</listitem></varlistentry>");
            }
            out.push_str("</variablelist>");
        }
        Block::RawBlock(format, raw) if format.eq_ignore_ascii_case("docbook") => out.push_str(raw),
        Block::RawBlock(_, _) => {}
    }
    Ok(())
}
fn blocks_inline_children(
    children: &[Block],
    v: DocBookVersion,
    out: &mut String,
    levels: &mut Vec<i64>,
) -> Result<(), FormatError> {
    for b in children {
        block_out(b, v, out, levels)?;
    }
    Ok(())
}
fn inlines(items: &[Inline], version: DocBookVersion, out: &mut String) {
    for item in items {
        match item {
            Inline::Str(s) => text(s, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str("<literallayout/>"),
            Inline::Emph(c) => wrap("emphasis", c, version, out),
            Inline::Strong(c) => {
                out.push_str("<emphasis role=\"strong\">");
                inlines(c, version, out);
                out.push_str("</emphasis>");
            }
            Inline::Underline(c) => {
                out.push_str("<emphasis role=\"underline\">");
                inlines(c, version, out);
                out.push_str("</emphasis>");
            }
            Inline::Strikeout(c) => {
                out.push_str("<emphasis role=\"strikethrough\">");
                inlines(c, version, out);
                out.push_str("</emphasis>");
            }
            Inline::Superscript(c) => wrap("superscript", c, version, out),
            Inline::Subscript(c) => wrap("subscript", c, version, out),
            Inline::SmallCaps(c) => {
                out.push_str("<phrase role=\"small-caps\">");
                inlines(c, version, out);
                out.push_str("</phrase>");
            }
            Inline::Quoted(_, c) | Inline::Cite(_, c) | Inline::Span(_, c) => {
                inlines(c, version, out)
            }
            Inline::Code(_, s) => {
                out.push_str("<literal>");
                text(s, out);
                out.push_str("</literal>");
            }
            Inline::Math(_, s) => {
                out.push_str("<inlineequation><mathphrase>");
                text(s, out);
                out.push_str("</mathphrase></inlineequation>");
            }
            Inline::RawInline(f, s) if f.eq_ignore_ascii_case("docbook") => out.push_str(s),
            Inline::RawInline(_, s) => text(s, out),
            Inline::Link(attr, label, target) => {
                if let Some(id) = target.url.strip_prefix('#') {
                    out.push_str("<link linkend=\"");
                    attribute(id, out);
                    out.push_str("\">");
                    inlines(label, version, out);
                    out.push_str("</link>");
                } else {
                    out.push_str("<link");
                    if version == DocBookVersion::V5 {
                        out.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xlink:href=\"");
                    } else {
                        out.push_str(" href=\"");
                    }
                    attribute(&target.url, out);
                    out.push_str("\">");
                    inlines(label, version, out);
                    out.push_str("</link>");
                }
                let _ = attr;
            }
            Inline::Image(_, alt, target) => {
                out.push_str("<inlinemediaobject><imageobject><imagedata fileref=\"");
                attribute(&target.url, out);
                out.push_str("\"/></imageobject><textobject><phrase>");
                inlines(alt, version, out);
                out.push_str("</phrase></textobject></inlinemediaobject>");
            }
            Inline::Note(_) => {}
        }
    }
}
fn wrap(tag: &str, children: &[Inline], v: DocBookVersion, out: &mut String) {
    out.push('<');
    out.push_str(tag);
    out.push('>');
    inlines(children, v, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}
fn table(t: &Table, v: DocBookVersion, out: &mut String) {
    out.push_str("<table><tgroup cols=\"");
    out.push_str(&t.columns.len().max(1).to_string());
    out.push_str("\"><tbody>");
    for row in t
        .head
        .rows
        .iter()
        .chain(t.bodies.iter().flat_map(|b| b.body_rows.iter()))
        .chain(t.foot.rows.iter())
    {
        out.push_str("<row>");
        for cell in &row.cells {
            out.push_str("<entry>");
            for b in &cell.blocks {
                let _ = block_out(b, v, out, &mut Vec::new());
            }
            out.push_str("</entry>");
        }
        out.push_str("</row>");
    }
    out.push_str("</tbody></tgroup></table>\n");
}
fn id_attr(id: &str, v: DocBookVersion, out: &mut String) {
    if !id.is_empty() {
        out.push_str(if v == DocBookVersion::V5 {
            " xml:id=\""
        } else {
            " id=\""
        });
        attribute(id, out);
        out.push('"');
    }
}
fn text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}
fn attribute(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
}
fn meta_text(m: &MetaValue) -> String {
    match m {
        MetaValue::String(s) => s.clone(),
        MetaValue::Inlines(v) => v
            .iter()
            .map(|i| {
                if let Inline::Str(s) = i {
                    s.as_str()
                } else {
                    ""
                }
            })
            .collect(),
        MetaValue::List(v) => v.iter().map(meta_text).collect::<Vec<_>>().join(", "),
        MetaValue::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
