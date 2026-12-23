//! DocBook 4 and 5 output from the shared document model.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, TopLevelDivision, Writer};
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberStyle, MetaValue, Table,
};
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
            out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n");
            match self.0 {
                DocBookVersion::V4 => out.push_str("<!DOCTYPE article PUBLIC \"-//OASIS//DTD DocBook EBNF Module V1.1CR1//EN\"\n                  \"http://www.oasis-open.org/docbook/xml/mathml/1.1CR1/dbmathml.dtd\">\n<article>\n"),
                DocBookVersion::V5 => out.push_str("<!DOCTYPE article>\n<article\n  xmlns=\"http://docbook.org/ns/docbook\" version=\"5.0\"\n  xmlns:mml=\"http://www.w3.org/1998/Math/MathML\"\n  xmlns:xlink=\"http://www.w3.org/1999/xlink\" >\n"),
            }
            let title = document
                .metadata
                .get("title")
                .map(meta_text)
                .unwrap_or_default();
            if self.0 == DocBookVersion::V4 {
                out.push_str("  <articleinfo>\n    <title>");
                text(&title, &mut out);
                out.push_str("</title>\n  </articleinfo>\n");
            } else {
                out.push_str("  <info>\n    <title>");
                text(&title, &mut out);
                out.push_str("</title>\n  </info>\n");
            }
        }
        let base = usize::from(options.standalone);
        let mut levels = Vec::new();
        let division = options
            .top_level_division
            .unwrap_or(TopLevelDivision::Default);
        let blocks = crate::passes::section_blocks(document, division);
        for block in &blocks {
            if let Block::Header(depth, attr, title) = block {
                section_start(
                    *depth,
                    (attr, title),
                    self.0,
                    &mut out,
                    &mut levels,
                    base,
                    !options.standalone && *depth == division.depth(1),
                )?;
                continue;
            }
            block_out(block, self.0, &mut out, &mut levels, base)?;
        }
        while let Some(level) = levels.pop() {
            close_empty_section(&mut out, base + levels.len() + 1);
            indent(&mut out, base + levels.len());
            section_end(level, self.0, &mut out);
            out.push('\n');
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
    base: usize,
) -> Result<(), FormatError> {
    match block {
        Block::Plain(i) | Block::Para(i) => {
            let depth = base + levels.len();
            indent(out, depth);
            if i.iter().any(inline_has_line_break) {
                out.push_str("<literallayout>");
                inlines_mode(i, version, out, true);
                out.push_str("</literallayout>\n");
            } else {
                out.push_str("<para>\n");
                indent(out, depth + 1);
                inlines(i, version, out);
                out.push('\n');
                indent(out, depth);
                out.push_str("</para>\n");
            }
        }
        Block::Header(level, attr, title) => {
            section_start(*level, (attr, title), version, out, levels, base, false)?;
        }
        Block::CodeBlock(_, code) => {
            let depth = base + levels.len();
            indent(out, depth);
            out.push_str("<programlisting>\n");
            text(code, out);
            out.push('\n');
            out.push_str("</programlisting>\n");
        }
        Block::BlockQuote(children) => {
            let depth = base + levels.len();
            indent(out, depth);
            out.push_str("<blockquote>\n");
            let mut quote_levels = Vec::new();
            let quote_blocks = children
                .iter()
                .filter(|child| !matches!(child, Block::Header(..)))
                .cloned()
                .collect::<Vec<_>>();
            blocks_inline_children(&quote_blocks, version, out, &mut quote_levels, depth + 1)?;
            while let Some(level) = quote_levels.pop() {
                indent(out, depth + 1 + quote_levels.len());
                section_end(level, version, out);
                out.push('\n');
            }
            indent(out, depth);
            out.push_str("</blockquote>\n");
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            let depth = base + levels.len();
            indent(out, depth);
            match block {
                Block::BulletList(_) => out.push_str("<itemizedlist spacing=\"compact\">\n"),
                Block::OrderedList(attributes, _) => ordered_list_open(*attributes, out),
                _ => unreachable!(),
            }
            for item in items {
                indent(out, depth + 1);
                out.push_str("<listitem>\n");
                for child in item {
                    block_out(child, version, out, levels, base + 2)?;
                }
                indent(out, depth + 1);
                out.push_str("</listitem>\n");
            }
            indent(out, depth);
            out.push_str(if matches!(block, Block::BulletList(_)) {
                "</itemizedlist>\n"
            } else {
                "</orderedlist>\n"
            });
        }
        Block::HorizontalRule => out.push_str("<bridgehead> </bridgehead>\n"),
        Block::Table(t) => table(t, version, out, base + levels.len())?,
        Block::Div(_, children) => {
            for b in children {
                block_out(b, version, out, levels, base)?;
            }
        }
        // Pandoc 3.14's DocBook 4 writer omits Figure nodes, while DocBook 5
        // renders figures with a title and body.
        Block::Figure(_, _, _) if version == DocBookVersion::V4 => out.push('\n'),
        Block::Figure(_, caption, children) => {
            let depth = base + levels.len();
            indent(out, depth);
            out.push_str("<figure>\n");
            if !caption.long.is_empty() {
                indent(out, depth + 1);
                out.push_str("<title>");
                for (index, block) in caption.long.iter().enumerate() {
                    if index > 0 {
                        out.push('\n');
                        indent(out, depth + 1);
                    }
                    match block {
                        Block::Plain(items) | Block::Para(items) => {
                            let mut text = String::new();
                            inlines_mode(items, version, &mut text, true);
                            let continuation_indent = "  ".repeat(depth + 1);
                            out.push_str(&text.replace('\n', &format!("\n{continuation_indent}")));
                        }
                        _ => {
                            return Err(FormatError::new(
                                "docbook",
                                "figure caption contains unsupported block content",
                            ));
                        }
                    }
                }
                out.push_str("</title>\n");
            }
            for child in children {
                block_out(child, version, out, levels, base + 1)?;
            }
            indent(out, depth);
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
                        block_out(b, version, out, levels, base)?;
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
fn ordered_list_open(attributes: ListAttributes, out: &mut String) {
    out.push_str("<orderedlist");
    let numeration = match attributes.style {
        ListNumberStyle::DefaultStyle => None,
        ListNumberStyle::Example | ListNumberStyle::Decimal => Some("arabic"),
        ListNumberStyle::LowerRoman => Some("lowerroman"),
        ListNumberStyle::UpperRoman => Some("upperroman"),
        ListNumberStyle::LowerAlpha => Some("loweralpha"),
        ListNumberStyle::UpperAlpha => Some("upperalpha"),
    };
    if let Some(numeration) = numeration {
        out.push_str(" numeration=\"");
        out.push_str(numeration);
        out.push('"');
    }
    out.push_str(" spacing=\"compact\"");
    if attributes.start != 1 {
        out.push_str(" startingnumber=\"");
        out.push_str(&attributes.start.to_string());
        out.push('"');
    }
    out.push_str(">\n");
}

fn blocks_inline_children(
    children: &[Block],
    v: DocBookVersion,
    out: &mut String,
    levels: &mut Vec<i64>,
    base: usize,
) -> Result<(), FormatError> {
    for b in children {
        block_out(b, v, out, levels, base)?;
    }
    Ok(())
}
fn inline_has_line_break(inline: &Inline) -> bool {
    match inline {
        Inline::LineBreak => true,
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Cite(_, children)
        | Inline::Span(_, children) => children.iter().any(inline_has_line_break),
        Inline::Link(_, label, _) | Inline::Image(_, label, _) => {
            label.iter().any(inline_has_line_break)
        }
        _ => false,
    }
}

fn inlines(items: &[Inline], version: DocBookVersion, out: &mut String) {
    inlines_mode(items, version, out, false);
}

fn inlines_mode(
    items: &[Inline],
    version: DocBookVersion,
    out: &mut String,
    line_break_as_newline: bool,
) {
    for item in items {
        match item {
            Inline::Str(s) => text(s, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak if line_break_as_newline => out.push('\n'),
            Inline::LineBreak => out.push_str("<literallayout/>"),
            Inline::Emph(c) => wrap("emphasis", c, version, out, line_break_as_newline),
            Inline::Strong(c) => {
                out.push_str("<emphasis role=\"strong\">");
                inlines_mode(c, version, out, line_break_as_newline);
                out.push_str("</emphasis>");
            }
            Inline::Underline(c) => {
                out.push_str("<emphasis role=\"underline\">");
                inlines_mode(c, version, out, line_break_as_newline);
                out.push_str("</emphasis>");
            }
            Inline::Strikeout(c) => {
                out.push_str("<emphasis role=\"strikethrough\">");
                inlines_mode(c, version, out, line_break_as_newline);
                out.push_str("</emphasis>");
            }
            Inline::Superscript(c) => wrap("superscript", c, version, out, line_break_as_newline),
            Inline::Subscript(c) => wrap("subscript", c, version, out, line_break_as_newline),
            Inline::SmallCaps(c) => {
                out.push_str("<phrase role=\"small-caps\">");
                inlines_mode(c, version, out, line_break_as_newline);
                out.push_str("</phrase>");
            }
            Inline::Quoted(_, c) | Inline::Cite(_, c) | Inline::Span(_, c) => {
                inlines_mode(c, version, out, line_break_as_newline)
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
                    inlines_mode(label, version, out, line_break_as_newline);
                    out.push_str("</link>");
                } else {
                    if version == DocBookVersion::V5 {
                        out.push_str("<link xlink:href=\"");
                    } else {
                        out.push_str("<ulink url=\"");
                    }
                    attribute(&target.url, out);
                    out.push_str("\">");
                    inlines_mode(label, version, out, line_break_as_newline);
                    out.push_str(if version == DocBookVersion::V5 {
                        "</link>"
                    } else {
                        "</ulink>"
                    });
                }
                let _ = attr;
            }
            Inline::Image(_, alt, target) => {
                out.push_str("<inlinemediaobject>\n          <imageobject>\n            <imagedata fileref=\"");
                attribute(&target.url, out);
                out.push_str(
                    "\" />\n          </imageobject>\n          <textobject>\n            <phrase>",
                );
                inlines_mode(alt, version, out, line_break_as_newline);
                out.push_str("</phrase>\n          </textobject>\n        </inlinemediaobject>");
            }
            Inline::Note(_) => {}
        }
    }
}
fn wrap(
    tag: &str,
    children: &[Inline],
    v: DocBookVersion,
    out: &mut String,
    line_break_as_newline: bool,
) {
    out.push('<');
    out.push_str(tag);
    out.push('>');
    inlines_mode(children, v, out, line_break_as_newline);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}
fn table(
    t: &Table,
    version: DocBookVersion,
    out: &mut String,
    depth: usize,
) -> Result<(), FormatError> {
    let tag = if t.caption.long.is_empty() && t.caption.short.is_none() {
        "informaltable"
    } else {
        "table"
    };
    indent(out, depth);
    out.push('<');
    out.push_str(tag);
    out.push_str(">\n");
    indent(out, depth + 1);
    out.push_str("<tgroup cols=\"");
    out.push_str(&t.columns.len().max(1).to_string());
    out.push_str("\">\n");
    for column in &t.columns {
        indent(out, depth + 2);
        out.push_str("<colspec align=\"");
        out.push_str(match column.alignment {
            folio_core::model::Alignment::Right => "right",
            folio_core::model::Alignment::Center => "center",
            _ => "left",
        });
        out.push_str("\" />\n");
    }
    if !t.head.rows.is_empty() {
        indent(out, depth + 2);
        out.push_str("<thead>\n");
        for row in &t.head.rows {
            table_row(row, version, out, depth + 3)?;
        }
        indent(out, depth + 2);
        out.push_str("</thead>\n");
    }
    indent(out, depth + 2);
    out.push_str("<tbody>\n");
    for body in &t.bodies {
        for row in &body.body_rows {
            table_row(row, version, out, depth + 3)?;
        }
    }
    indent(out, depth + 2);
    out.push_str("</tbody>\n");
    if !t.foot.rows.is_empty() {
        indent(out, depth + 2);
        out.push_str("<tfoot>\n");
        for row in &t.foot.rows {
            table_row(row, version, out, depth + 3)?;
        }
        indent(out, depth + 2);
        out.push_str("</tfoot>\n");
    }
    indent(out, depth + 1);
    out.push_str("</tgroup>\n");
    indent(out, depth);
    out.push_str("</");
    out.push_str(tag);
    out.push_str(">\n");
    Ok(())
}
fn table_row(
    row: &folio_core::model::Row,
    version: DocBookVersion,
    out: &mut String,
    depth: usize,
) -> Result<(), FormatError> {
    indent(out, depth);
    out.push_str("<row>\n");
    for cell in &row.cells {
        indent(out, depth + 1);
        out.push_str("<entry>\n");
        for block in &cell.blocks {
            if !table_cell_block_supported(block) {
                return Err(FormatError::new(
                    "docbook",
                    "table cell contains unsupported block content",
                ));
            }
            if let Block::Plain(items) | Block::Para(items) = block {
                indent(out, depth + 2);
                let has_line_break = items.iter().any(inline_has_line_break);
                let mut contents = String::new();
                inlines_mode(items, version, &mut contents, has_line_break);
                if has_line_break {
                    let continuation_indent = format!("\n{}", "  ".repeat(depth + 2));
                    out.push_str(&contents.replace('\n', &continuation_indent));
                } else {
                    out.push_str(&contents);
                }
                out.push('\n');
            } else {
                let mut cell_levels = Vec::new();
                block_out(block, version, out, &mut cell_levels, depth + 2)?;
            }
        }
        indent(out, depth + 1);
        out.push_str("</entry>\n");
    }
    indent(out, depth);
    out.push_str("</row>\n");
    Ok(())
}
fn table_cell_block_supported(block: &Block) -> bool {
    match block {
        Block::Plain(_) | Block::Para(_) | Block::CodeBlock(..) => true,
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().flatten().all(table_cell_block_supported)
        }
        _ => false,
    }
}
/// Element name for a section at `depth` in the part/chapter/section hierarchy.
fn section_element(depth: i64, version: DocBookVersion) -> String {
    match (depth, version) {
        (..=-1, _) => "part".into(),
        (0, _) => "chapter".into(),
        (1..=5, DocBookVersion::V4) => format!("sect{depth}"),
        (1..=5, DocBookVersion::V5) => "section".into(),
        _ => "simplesect".into(),
    }
}

/// Close sections that end here, then open one for this heading.
fn section_start(
    depth: i64,
    (attr, title): (&Attr, &[Inline]),
    version: DocBookVersion,
    out: &mut String,
    levels: &mut Vec<i64>,
    base: usize,
    declare_namespaces: bool,
) -> Result<(), FormatError> {
    if depth > 512 {
        return Err(FormatError::new(
            "docbook",
            "section nesting exceeds 512 levels",
        ));
    }
    while levels.last().is_some_and(|open| *open >= depth) {
        let closed = levels.pop().unwrap();
        close_empty_section(out, base + levels.len() + 1);
        indent(out, base + levels.len());
        section_end(closed, version, out);
        out.push('\n');
    }
    indent(out, base + levels.len());
    out.push('<');
    out.push_str(&section_element(depth, version));
    if declare_namespaces && version == DocBookVersion::V5 {
        out.push_str(
            " xmlns=\"http://docbook.org/ns/docbook\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"",
        );
    }
    id_attr(&attr.identifier, version, out);
    let role = attr
        .key_values
        .iter()
        .find(|(name, _)| name == "role")
        .map(|(_, role)| role.as_str())
        .or_else(|| {
            attr.classes
                .iter()
                .any(|class| class == "unnumbered")
                .then_some("unnumbered")
        });
    if let Some(role) = role {
        out.push_str(" role=\"");
        text(role, out);
        out.push('"');
    }
    out.push_str(">\n");
    indent(out, base + levels.len() + 1);
    out.push_str("<title>");
    inlines(title, version, out);
    out.push_str("</title>\n");
    levels.push(depth);
    Ok(())
}

/// DocBook sections need content, so an empty one gets an empty paragraph.
fn close_empty_section(out: &mut String, depth: usize) {
    if out.ends_with("</title>\n") {
        indent(out, depth);
        out.push_str("<para>\n");
        indent(out, depth);
        out.push_str("</para>\n");
    }
}

fn section_end(depth: i64, version: DocBookVersion, out: &mut String) {
    out.push_str("</");
    out.push_str(&section_element(depth, version));
    out.push('>');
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
fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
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
