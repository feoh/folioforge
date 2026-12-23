//! Complete OpenDocument content documents around the text itself.
use super::content::{ContentWriter, escape};
use crate::{
    layout::{Doc, blocks::wrap_columns, cat, cr, text, vcat},
    registry::{FormatError, FormatOptions},
};
use folio_core::model::*;
use std::collections::BTreeMap;

const HEADER: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n",
    "<office:document-content",
    " xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"",
    " xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\"",
    " xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"",
    " xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\"",
    " xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\"",
    " xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"",
    " xmlns:xlink=\"http://www.w3.org/1999/xlink\"",
    " xmlns:dc=\"http://purl.org/dc/elements/1.1/\"",
    " xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\"",
    " xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\"",
    " xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\"",
    " xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\"",
    " xmlns:dr3d=\"urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0\"",
    " xmlns:math=\"http://www.w3.org/1998/Math/MathML\"",
    " xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\"",
    " xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\"",
    " xmlns:ooo=\"http://openoffice.org/2004/office\"",
    " xmlns:ooow=\"http://openoffice.org/2004/writer\"",
    " xmlns:oooc=\"http://openoffice.org/2004/calc\"",
    " xmlns:dom=\"http://www.w3.org/2001/xml-events\"",
    " xmlns:xforms=\"http://www.w3.org/2002/xforms\"",
    " xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\"",
    " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"",
    " office:version=\"1.3\">\n",
);

const FONTS: &str = concat!(
    "  <office:font-face-decls>\n",
    "    <style:font-face style:name=\"Courier New\" style:font-family-generic=\"modern\"",
    " style:font-pitch=\"fixed\" svg:font-family=\"'Courier New'\" />\n",
    "  </office:font-face-decls>\n",
);

/// Metadata shown at the top of the text.
struct FrontMatter {
    title: Doc,
    subtitle: Doc,
    authors: Vec<Doc>,
    date: Doc,
    abstract_text: Doc,
    toc_title: Doc,
}

fn meta_inlines(
    writer: &mut ContentWriter<'_>,
    value: Option<&MetaValue>,
) -> Result<Doc, FormatError> {
    Ok(match value {
        None | Some(MetaValue::Bool(false)) => Doc::default(),
        Some(MetaValue::Bool(true) | MetaValue::Map(_)) => text("true"),
        Some(MetaValue::String(value)) => text(&escape(value)),
        Some(MetaValue::Inlines(inlines)) => writer.inlines(inlines)?.chomp(),
        Some(MetaValue::Blocks(blocks)) => writer.blocks(blocks)?,
        Some(MetaValue::List(values)) => {
            let mut joined = Doc::default();
            for value in values {
                joined.push(meta_inlines(writer, Some(value))?);
            }
            joined
        }
    })
}

impl FrontMatter {
    fn read(
        writer: &mut ContentWriter<'_>,
        metadata: &BTreeMap<String, MetaValue>,
    ) -> Result<Self, FormatError> {
        let field = |name: &str| metadata.get(name);
        let abstract_text = match field("abstract") {
            Some(MetaValue::Blocks(blocks)) => writer.styled_blocks("Abstract", blocks)?,
            Some(MetaValue::Inlines(inlines)) => {
                writer.styled_blocks("Abstract", &[Block::Para(inlines.clone())])?
            }
            Some(MetaValue::String(value)) => writer.styled_blocks(
                "Abstract",
                &[Block::Para(vec![Inline::Str(value.clone())])],
            )?,
            _ => Doc::default(),
        };
        let mut authors = Vec::new();
        match field("author") {
            Some(MetaValue::List(values)) => {
                for value in values {
                    authors.push(meta_inlines(writer, Some(value))?);
                }
            }
            Some(value) => authors.push(meta_inlines(writer, Some(value))?),
            None => {}
        }
        authors.retain(|author| !author.is_empty());
        Ok(Self {
            title: meta_inlines(writer, field("title"))?,
            subtitle: meta_inlines(writer, field("subtitle"))?,
            authors,
            date: meta_inlines(writer, field("date"))?,
            abstract_text,
            toc_title: meta_inlines(writer, field("toc-title"))?,
        })
    }
}

fn styled_line(style: &str, content: Doc) -> Doc {
    if content.is_empty() {
        return content;
    }
    cat![
        format!("<text:p text:style-name=\"{style}\">"),
        content,
        "</text:p>"
    ]
}

/// An index source editors use to build the table of contents.
fn table_of_contents(depth: usize, title: Doc) -> Doc {
    let mut out = cat![
        format!(
            "<text:table-of-content>\n  <text:table-of-content-source text:outline-level=\"{depth}\">"
        ),
    ];
    if !title.is_empty() {
        out.push("\n    <text:index-title-template text:style-name=\"Contents_20_Heading\">");
        out.push(title);
        out.push("</text:index-title-template>");
    }
    for level in 1..=10 {
        out.push(format!(
            "
    <text:table-of-content-entry-template text:outline-level=\"{level}\"
    text:style-name=\"Contents_20_{level}\">
      <text:index-entry-link-start text:style-name=\"Internet_20_link\" />
      <text:index-entry-chapter />
      <text:index-entry-text />
      <text:index-entry-link-end />
      <text:index-entry-tab-stop style:type=\"right\"
      style:leader-char=\".\" />
      <text:index-entry-link-start text:style-name=\"Internet_20_link\" />
      <text:index-entry-page-number />
      <text:index-entry-link-end />
    </text:table-of-content-entry-template>"
        ));
    }
    out.push("\n  </text:table-of-content-source>\n</text:table-of-content>");
    out
}

/// Text fragments supplied from outside the document.
#[derive(Default)]
pub(crate) struct Includes {
    pub before: String,
    pub after: String,
}

impl Includes {
    pub(crate) fn read(options: &FormatOptions) -> Result<Self, FormatError> {
        let read = |paths: &[std::path::PathBuf]| {
            let mut joined = String::new();
            for path in paths {
                joined.push_str(&std::fs::read_to_string(path).map_err(|error| {
                    super::fail(format!("cannot read include {}: {error}", path.display()))
                })?);
            }
            Ok::<_, FormatError>(joined)
        };
        Ok(Self {
            before: read(&options.template.before_body)?,
            after: read(&options.template.after_body)?,
        })
    }
}

/// The body text and its title block, laid out.
pub(crate) fn body(
    writer: &mut ContentWriter<'_>,
    blocks: &[Block],
    metadata: &BTreeMap<String, MetaValue>,
    options: &FormatOptions,
    includes: &Includes,
) -> Result<String, FormatError> {
    let content = writer.blocks(blocks)?;
    let front = FrontMatter::read(writer, metadata)?;
    let mut parts = vec![
        styled_line("Title", front.title),
        styled_line("Subtitle", front.subtitle),
    ];
    parts.extend(
        front
            .authors
            .into_iter()
            .map(|author| styled_line("Author", author)),
    );
    parts.push(styled_line("Date", front.date));
    parts.push(front.abstract_text);
    parts.push(text(includes.before.trim_end_matches('\n')));
    if options.table_of_contents {
        parts.push(table_of_contents(options.toc_depth, front.toc_title));
    }
    let is_empty = content.is_empty();
    parts.push(content);
    parts.push(text(includes.after.trim_end_matches('\n')));
    let mut body = cat![vcat(parts), cr()].render(wrap_columns(options));
    if is_empty {
        body.push('\n');
    }
    Ok(body)
}

/// A complete content document around rendered body text.
pub(crate) fn document_content(automatic_styles: &str, body: &str) -> String {
    format!(
        "{HEADER}{FONTS}  <office:automatic-styles>\n{automatic_styles}  </office:automatic-styles>\n<office:body>\n<office:text>\n{body}</office:text>\n</office:body>\n</office:document-content>\n"
    )
}
