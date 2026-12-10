//! FictionBook 2 output writer.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

pub struct Fb2Writer;

impl Writer for Fb2Writer {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut writer = Fb2Output {
            document,
            out: String::new(),
            notes: Vec::new(),
        };
        writer.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?><FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" xmlns:l=\"http://www.w3.org/1999/xlink\"><description><title-info><genre>unrecognised</genre>");
        writer.metadata("book-title", "title");
        writer.authors();
        writer.metadata("date", "date");
        if let Some(cover) = document.metadata.get("cover-image") {
            writer.out.push_str("<coverpage><image l:href=\"#");
            attr_escape(&meta_text(cover), &mut writer.out);
            writer.out.push_str("\"/></coverpage>");
        }
        writer.out.push_str("</title-info><document-info><program-used>pandoc</program-used></document-info></description><body>");
        writer.out.push_str("<title><p>");
        if let Some(title) = document.metadata.get("title") {
            xml_text(&meta_text(title), &mut writer.out);
        }
        writer.out.push_str("</p></title>");
        writer.out.push_str("<section>");
        writer.blocks(&document.blocks, true);
        writer.out.push_str("</section>");
        {
            writer.out.push_str("</body>");
            if !writer.notes.is_empty() {
                writer.out.push_str("<body name=\"notes\">");
                let notes = std::mem::take(&mut writer.notes);
                for (id, blocks) in notes {
                    writer.out.push_str("<section id=\"");
                    attr_escape(&id, &mut writer.out);
                    writer.out.push_str("\">");
                    writer.blocks(&blocks, false);
                    writer.out.push_str("</section>");
                }
                writer.out.push_str("</body>");
            }
            for reference in &document.media_references {
                if let Some(asset) = document.media.get(&reference.digest) {
                    writer.out.push_str("<binary id=\"");
                    attr_escape(&reference.logical_path, &mut writer.out);
                    if let Some(media_type) = &asset.media_type {
                        writer.out.push_str("\" content-type=\"");
                        attr_escape(media_type, &mut writer.out);
                    }
                    writer.out.push_str("\">");
                    writer.out.push_str(&STANDARD.encode(asset.bytes.as_ref()));
                    writer.out.push_str("</binary>");
                }
            }
            writer.out.push_str("</FictionBook>\n");
        }
        sink.write_main(writer.out.as_bytes())
            .map_err(|e| FormatError::new("fb2", format!("failed writing output: {e}")))
    }
}

struct Fb2Output<'a> {
    document: &'a Document,
    out: String,
    notes: Vec<(String, Vec<Block>)>,
}
impl Fb2Output<'_> {
    fn metadata(&mut self, tag: &str, key: &str) {
        if let Some(value) = self.document.metadata.get(key) {
            self.out.push('<');
            self.out.push_str(tag);
            self.out.push('>');
            xml_text(&meta_text(value), &mut self.out);
            self.out.push_str("</");
            self.out.push_str(tag);
            self.out.push('>');
        }
    }
    fn authors(&mut self) {
        if let Some(value) = self.document.metadata.get("author") {
            let values: Vec<&MetaValue> = match value {
                MetaValue::List(items) => items.iter().collect(),
                _ => vec![value],
            };
            for author in values {
                let name = meta_text(author);
                let parts: Vec<_> = name.split_whitespace().collect();
                if parts.is_empty() {
                    continue;
                }
                self.out.push_str("<author><first-name>");
                xml_text(parts[0], &mut self.out);
                self.out.push_str("</first-name>");
                if parts.len() > 1 {
                    self.out.push_str("<last-name>");
                    xml_text(&parts[1..].join(" "), &mut self.out);
                    self.out.push_str("</last-name>");
                }
                self.out.push_str("</author>");
            }
        }
    }
    fn blocks(&mut self, blocks: &[Block], sections: bool) {
        let mut section_open = false;
        for block in blocks {
            match block {
                Block::Header(_, attr, title) if sections => {
                    if section_open {
                        self.out.push_str("</section>");
                    }
                    self.out.push_str("<section");
                    if !attr.identifier.is_empty() {
                        self.out.push_str(" id=\"");
                        attr_escape(&attr.identifier, &mut self.out);
                        self.out.push('"');
                    }
                    self.out.push_str("><title><p>");
                    self.inlines(title);
                    self.out.push_str("</p></title>");
                    section_open = true;
                }
                Block::Div(attr, inner) if attr.classes.iter().any(|x| x == "section") => {
                    if section_open {
                        self.out.push_str("</section>");
                    }
                    self.out.push_str("<section");
                    if !attr.identifier.is_empty() {
                        self.out.push_str(" id=\"");
                        attr_escape(&attr.identifier, &mut self.out);
                        self.out.push('"');
                    }
                    self.out.push('>');
                    self.blocks(inner, false);
                    self.out.push_str("</section>");
                }
                Block::Div(attr, inner) if attr.classes.iter().any(|x| x == "epigraph") => {
                    self.out.push_str("<epigraph>");
                    self.blocks(inner, false);
                    self.out.push_str("</epigraph>");
                }
                Block::Para(xs) | Block::Plain(xs) => {
                    self.out.push_str("<p>");
                    self.inlines(xs);
                    self.out.push_str("</p>");
                }
                Block::Header(_, _, xs) => {
                    self.out.push_str("<title><p>");
                    self.inlines(xs);
                    self.out.push_str("</p></title>");
                }
                Block::BlockQuote(bs) => {
                    self.out.push_str("<cite>");
                    self.blocks(bs, false);
                    self.out.push_str("</cite>");
                }
                Block::Div(_, bs) => self.blocks(bs, false),
                Block::LineBlock(lines) => {
                    for line in lines {
                        self.out.push_str("<p>");
                        self.inlines(line);
                        self.out.push_str("</p>");
                    }
                }
                Block::HorizontalRule => self.out.push_str("<empty-line/>"),
                Block::CodeBlock(_, code) => {
                    self.out.push_str("<p><code>");
                    xml_text(code, &mut self.out);
                    self.out.push_str("</code></p>");
                }
                _ => {}
            }
        }
        if section_open {
            self.out.push_str("</section>");
        }
    }
    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Str(s) => xml_text(s, &mut self.out),
                Inline::Space | Inline::SoftBreak => self.out.push(' '),
                Inline::LineBreak => self.out.push_str("<br/>"),
                Inline::Emph(xs) => self.tagged("emphasis", xs),
                Inline::Strong(xs) => self.tagged("strong", xs),
                Inline::Strikeout(xs) => self.tagged("strikethrough", xs),
                Inline::Subscript(xs) => self.tagged("sub", xs),
                Inline::Superscript(xs) => self.tagged("sup", xs),
                Inline::Code(_, s) => {
                    self.out.push_str("<code>");
                    xml_text(s, &mut self.out);
                    self.out.push_str("</code>");
                }
                Inline::Link(_, xs, target) => {
                    self.out.push_str("<a l:href=\"");
                    attr_escape(&target.url, &mut self.out);
                    self.out.push_str("\"");
                    self.inlines(xs);
                    self.out.push_str("</a>");
                }
                Inline::Image(_, _alt, target) => {
                    let href = target.url.trim_start_matches('#');
                    self.out.push_str("<image l:href=\"#");
                    attr_escape(href, &mut self.out);
                    self.out.push_str("\"/>");
                }
                Inline::Note(blocks) => {
                    let id = format!("note{}", self.notes.len() + 1);
                    self.notes.push((id.clone(), blocks.clone()));
                    self.out.push_str("<a type=\"note\" l:href=\"#");
                    attr_escape(&id, &mut self.out);
                    self.out.push_str("\">*</a>");
                }
                Inline::Underline(xs)
                | Inline::SmallCaps(xs)
                | Inline::Quoted(_, xs)
                | Inline::Cite(_, xs)
                | Inline::Span(_, xs) => self.inlines(xs),
                Inline::Math(_, s) | Inline::RawInline(_, s) => xml_text(s, &mut self.out),
            }
        }
    }
    fn tagged(&mut self, tag: &str, xs: &[Inline]) {
        self.out.push('<');
        self.out.push_str(tag);
        self.out.push('>');
        self.inlines(xs);
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }
}

fn meta_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(s) => s.clone(),
        MetaValue::Inlines(xs) => inline_text(xs),
        MetaValue::List(xs) => xs.iter().map(meta_text).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}
fn inline_text(xs: &[Inline]) -> String {
    let mut out = String::new();
    for x in xs {
        match x {
            Inline::Str(s) | Inline::Code(_, s) => out.push_str(s),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(v)
            | Inline::Strong(v)
            | Inline::Underline(v)
            | Inline::Strikeout(v)
            | Inline::Subscript(v)
            | Inline::Superscript(v)
            | Inline::SmallCaps(v)
            | Inline::Quoted(_, v)
            | Inline::Cite(_, v)
            | Inline::Span(_, v) => out.push_str(&inline_text(v)),
            Inline::Link(_, v, _) | Inline::Image(_, v, _) => out.push_str(&inline_text(v)),
            _ => {}
        }
    }
    out
}
fn xml_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}
fn attr_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{BufferedOutput, FormatOptions};
    use folio_core::model::{ContentDigest, MediaAsset, MediaReference};
    use folio_core::resource::{ConversionContext, ResourceOptions};
    use sha2::{Digest, Sha256};

    #[test]
    fn emits_fb2_document_with_metadata_and_body_sections() {
        let mut document = Document::empty();
        document.metadata.insert(
            "title".into(),
            MetaValue::Inlines(vec![Inline::Str("A & B".into())]),
        );
        document.metadata.insert(
            "author".into(),
            MetaValue::List(vec![
                MetaValue::Inlines(vec![Inline::Str("Ada Lovelace".into())]),
                MetaValue::Inlines(vec![Inline::Str("Grace Hopper".into())]),
            ]),
        );
        document
            .metadata
            .insert("cover-image".into(), MetaValue::String("cover-art".into()));
        let bytes: &[u8] = &[1, 2, 3];
        let digest = ContentDigest(Sha256::digest(bytes).into());
        document
            .media
            .insert(MediaAsset {
                logical_paths: vec!["cover-art".into()],
                digest,
                media_type: Some("image/png".into()),
                bytes: std::sync::Arc::from(bytes),
            })
            .unwrap();
        document.media_references.push(MediaReference {
            logical_path: "cover-art".into(),
            digest,
        });
        document.blocks.push(Block::Para(vec![
            Inline::Str("Text".into()),
            Inline::Space,
            Inline::Note(vec![Block::Para(vec![Inline::Str("Note body".into())])]),
        ]));
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut output = BufferedOutput::default();
        Fb2Writer
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut output,
            )
            .unwrap();
        let text = String::from_utf8(output.main).unwrap();
        assert!(text.starts_with("<?xml version=\"1.0\""));
        assert!(text.contains("<book-title>A &amp; B</book-title>"));
        assert!(text.find("Ada").unwrap() < text.find("Grace").unwrap());
        assert!(
            text.contains(
                "<section><p>Text <a type=\"note\" l:href=\"#note1\">*</a></p></section>"
            )
        );
        assert!(text.contains(
            "<body name=\"notes\"><section id=\"note1\"><p>Note body</p></section></body>"
        ));
        assert!(text.contains("<coverpage><image l:href=\"#cover-art\"/></coverpage>"));
        assert!(text.contains("<binary id=\"cover-art\" content-type=\"image/png\">AQID</binary>"));
    }
}
