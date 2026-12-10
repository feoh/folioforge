//! FictionBook 2 output writer.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folio_core::model::{Block, Document, Inline, MediaAsset, MetaValue};
use folio_core::resource::{ConversionContext, ResolvedResource};

pub struct Fb2Writer;

impl Writer for Fb2Writer {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let cover_target = document.metadata.get("cover-image").map(meta_text);
        let mut inline_targets = Vec::new();
        collect_image_targets(&document.blocks, &mut inline_targets);
        let mut next_image_id = 1;
        let cover_media = cover_target
            .as_deref()
            .and_then(|target| resolve_media(context, target))
            .map(|asset| {
                let id = format!("image{}", next_image_id);
                next_image_id += 1;
                (id, asset)
            });
        let inline_media = inline_targets
            .iter()
            .map(|target| {
                resolve_media(context, target).map(|asset| {
                    let id = format!("image{}", next_image_id);
                    next_image_id += 1;
                    (id, asset)
                })
            })
            .collect();
        let mut writer = Fb2Output {
            document,
            cover_media,
            inline_media,
            inline_media_index: 0,
            out: String::new(),
            notes: Vec::new(),
            unsupported: Vec::new(),
        };
        writer.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?><FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" xmlns:l=\"http://www.w3.org/1999/xlink\"><description><title-info><genre>unrecognised</genre>");
        writer.authors();
        writer.metadata("book-title", "title");
        writer.metadata("date", "date");
        if let Some(annotation) = document.metadata.get("abstract") {
            writer.out.push_str("<annotation>");
            if let MetaValue::Blocks(blocks) = annotation {
                writer.blocks(blocks, false);
            } else {
                xml_text(&meta_text(annotation), &mut writer.out);
            }
            writer.out.push_str("</annotation>");
        }
        if let Some(cover) = document.metadata.get("cover-image") {
            let href = writer
                .cover_media
                .as_ref()
                .map_or_else(|| meta_text(cover), |(id, _)| id.clone());
            writer.out.push_str("<coverpage><image l:href=\"#");
            attr_escape(&href, &mut writer.out);
            if writer.cover_media.is_some() {
                writer
                    .out
                    .push_str("\" l:type=\"inlineImageType\" alt=\"\" />");
            } else {
                writer.out.push_str("\"/></coverpage>");
            }
            if writer.cover_media.is_some() {
                writer.out.push_str("</coverpage>");
            }
        }
        writer.out.push_str("</title-info><document-info><program-used>pandoc</program-used></document-info></description><body>");
        writer.out.push_str("<title><p>");
        if let Some(title) = document.metadata.get("title") {
            xml_text(&meta_text(title), &mut writer.out);
        }
        writer.out.push_str("</p></title>");
        writer.blocks(&document.blocks, true);
        {
            writer.out.push_str("</body>");
            if !writer.notes.is_empty() {
                writer.out.push_str("<body name=\"notes\">");
                let notes = std::mem::take(&mut writer.notes);
                for (id, blocks) in notes {
                    writer.out.push_str("<section id=\"");
                    attr_escape(&id, &mut writer.out);
                    writer.out.push_str("\"><title><p>");
                    xml_text(&id.trim_start_matches('n').to_owned(), &mut writer.out);
                    writer.out.push_str("</p></title>");
                    writer.blocks(&blocks, false);
                    writer.out.push_str("</section>");
                }
                writer.out.push_str("</body>");
            }
            for reference in &document.media_references {
                if let Some(asset) = document.media.get(&reference.digest) {
                    writer.binary(&reference.logical_path, asset);
                }
            }
            for (id, asset) in writer.inline_media.clone().into_iter().flatten() {
                writer.binary(&id, &asset);
            }
            if let Some((id, asset)) = writer.cover_media.clone() {
                writer.binary(&id, &asset);
            }
            writer.out.push_str("</FictionBook>\n");
        }
        if let Some(character) = writer
            .out
            .chars()
            .find(|character| !is_xml10_char(*character))
        {
            return Err(FormatError::new(
                "fb2",
                format!(
                    "output contains a character forbidden by XML 1.0: U+{:04X}",
                    character as u32
                ),
            ));
        }
        if !writer.unsupported.is_empty() {
            return Err(FormatError::new(
                "fb2",
                format!(
                    "unsupported block constructors: {}",
                    writer.unsupported.join(", ")
                ),
            ));
        }
        sink.write_main(writer.out.as_bytes())
            .map_err(|e| FormatError::new("fb2", format!("failed writing output: {e}")))
    }
}

fn resolve_media(context: &mut ConversionContext, target: &str) -> Option<MediaAsset> {
    match context.resolve(target).ok()? {
        ResolvedResource::Embedded { asset, .. } => Some(asset),
        ResolvedResource::Remote(_) => None,
    }
}

fn collect_image_targets(blocks: &[Block], targets: &mut Vec<String>) {
    fn inlines(values: &[Inline], targets: &mut Vec<String>) {
        for inline in values {
            match inline {
                Inline::Image(_, _, target) => targets.push(target.url.clone()),
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children)
                | Inline::Link(_, children, _)
                | Inline::Span(_, children)
                | Inline::Cite(_, children) => inlines(children, targets),
                Inline::Note(blocks) => collect_image_targets(blocks, targets),
                _ => {}
            }
        }
    }
    for block in blocks {
        match block {
            Block::Plain(values) | Block::Para(values) | Block::Header(_, _, values) => {
                inlines(values, targets)
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    inlines(line, targets);
                }
            }
            Block::BlockQuote(children)
            | Block::Div(_, children)
            | Block::Figure(_, _, children) => collect_image_targets(children, targets),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    collect_image_targets(item, targets);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    inlines(term, targets);
                    for definition in definitions {
                        collect_image_targets(definition, targets);
                    }
                }
            }
            Block::Table(_)
            | Block::CodeBlock(_, _)
            | Block::RawBlock(_, _)
            | Block::HorizontalRule => {}
        }
    }
}

struct Fb2Output<'a> {
    document: &'a Document,
    cover_media: Option<(String, MediaAsset)>,
    inline_media: Vec<Option<(String, MediaAsset)>>,
    inline_media_index: usize,
    out: String,
    notes: Vec<(String, Vec<Block>)>,
    unsupported: Vec<&'static str>,
}
impl Fb2Output<'_> {
    fn binary(&mut self, logical_path: &str, asset: &MediaAsset) {
        self.out.push_str("<binary id=\"");
        attr_escape(logical_path, &mut self.out);
        if let Some(media_type) = &asset.media_type {
            self.out.push_str("\" content-type=\"");
            attr_escape(media_type, &mut self.out);
        }
        self.out.push_str("\">");
        self.out.push_str(&STANDARD.encode(asset.bytes.as_ref()));
        self.out.push_str("</binary>");
    }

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
            if sections
                && !section_open
                && !matches!(block, Block::Header(_, _, _))
                && !matches!(block, Block::Div(attr, _) if attr.classes.iter().any(|class| class == "section"))
            {
                self.out.push_str("<section>");
                section_open = true;
            }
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
                        // Pandoc places this content in the current section after ordinary body text.
                        self.blocks(inner, false);
                    } else {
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
                }
                Block::Div(attr, inner) if attr.classes.iter().any(|x| x == "epigraph") => {
                    self.out.push_str("<epigraph>");
                    self.blocks(inner, false);
                    self.out.push_str("</epigraph>");
                }
                Block::Para(xs) if matches!(xs.as_slice(), [Inline::Image(_, _, _)]) => {
                    self.inlines(xs);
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
                Block::RawBlock(_, _) => {}
                Block::BulletList(_) => self.unsupported.push("BulletList"),
                Block::OrderedList(_, _) => self.unsupported.push("OrderedList"),
                Block::DefinitionList(_) => self.unsupported.push("DefinitionList"),
                Block::Table(_) => self.unsupported.push("Table"),
                Block::Figure(_, _, _) => self.unsupported.push("Figure"),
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
                    self.out.push_str("\">");
                    self.inlines(xs);
                    self.out.push_str("</a>");
                }
                Inline::Image(_, alt, target) => {
                    let media = self
                        .inline_media
                        .get(self.inline_media_index)
                        .and_then(Option::as_ref)
                        .map(|(id, asset)| (id.clone(), asset.clone()));
                    self.inline_media_index += 1;
                    let href = media.as_ref().map_or_else(
                        || target.url.trim_start_matches('#').to_owned(),
                        |(id, _)| id.clone(),
                    );
                    self.out.push_str("<image l:href=\"#");
                    attr_escape(&href, &mut self.out);
                    if media.is_some() {
                        self.out.push_str("\" l:type=\"imageType\" alt=\"");
                        attr_escape(&inline_text(alt), &mut self.out);
                        self.out.push_str("\" />");
                    } else {
                        self.out.push_str("\"/>");
                    }
                }
                Inline::Note(blocks) => {
                    let number = self.notes.len() + 1;
                    let id = format!("n{number}");
                    self.notes.push((id.clone(), blocks.clone()));
                    self.out.push_str("<a l:href=\"#");
                    attr_escape(&id, &mut self.out);
                    self.out.push_str("\" type=\"note\">[");
                    self.out.push_str(&number.to_string());
                    self.out.push_str("]</a>");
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
fn is_xml10_char(character: char) -> bool {
    matches!(character, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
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
    fn unsupported_block_shapes_are_reported_instead_of_silently_dropped() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::BulletList(vec![vec![Block::Plain(vec![
                Inline::Str("item".into()),
            ])]]));
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut output = BufferedOutput::default();
        let error = Fb2Writer
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut output,
            )
            .unwrap_err();
        assert!(error.message.contains("BulletList"));
        assert!(output.main.is_empty());
    }

    #[test]
    fn local_cover_and_body_image_share_a_binary_with_decoded_source_bytes() {
        let mut document = Document::empty();
        document.metadata.insert(
            "cover-image".into(),
            MetaValue::String("cover-body.svg".into()),
        );
        document.blocks.push(Block::Para(vec![Inline::Image(
            folio_core::model::Attr::empty(),
            vec![Inline::Str("Shared cover and body image".into())],
            folio_core::model::Target {
                url: "cover-body.svg".into(),
                title: String::new(),
            },
        )]));
        let asset_dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat/fb2/writer");
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: asset_dir.clone(),
            allowed_roots: vec![asset_dir],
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
        assert!(text.contains(
            "<coverpage><image l:href=\"#image1\" l:type=\"inlineImageType\" alt=\"\" /></coverpage>"
        ));
        assert!(text.contains(
            "<image l:href=\"#image2\" l:type=\"imageType\" alt=\"Shared cover and body image\" />"
        ));
        let expected = include_bytes!("../../tests/compat/fb2/writer/cover-body.svg");
        for id in ["image2", "image1"] {
            let encoded = text
                .split_once(&format!(
                    "<binary id=\"{id}\" content-type=\"image/svg+xml\">"
                ))
                .unwrap()
                .1
                .split_once("</binary>")
                .unwrap()
                .0;
            let decoded = STANDARD.decode(encoded).unwrap();
            assert_eq!(decoded, expected);
            assert_eq!(
                format!("{:x}", Sha256::digest(&decoded)),
                "81e46ffbe7dd16602ab632572c1fad1c43c7909d61eb4970c8a13507ad8cd1bd"
            );
        }
    }

    #[test]
    fn emits_fb2_document_with_metadata_and_body_sections() {
        let mut document = Document::empty();
        document.metadata.insert(
            "title".into(),
            MetaValue::Inlines(vec![Inline::Str("A & B".into())]),
        );
        document.metadata.insert(
            "abstract".into(),
            MetaValue::Blocks(vec![Block::Para(vec![Inline::Str(
                "A practical survey.".into(),
            )])]),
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
        document.blocks.push(Block::Div(
            folio_core::model::Attr {
                identifier: "chapter-1".into(),
                classes: vec!["section".into()],
                key_values: vec![],
            },
            vec![
                Block::Para(vec![
                    Inline::Str("Text".into()),
                    Inline::Space,
                    Inline::Image(
                        folio_core::model::Attr::empty(),
                        vec![],
                        folio_core::model::Target {
                            url: "#cover-art".into(),
                            title: String::new(),
                        },
                    ),
                    Inline::Space,
                    Inline::Link(
                        folio_core::model::Attr::empty(),
                        vec![Inline::Str("chapter".into())],
                        folio_core::model::Target {
                            url: "#chapter-1".into(),
                            title: String::new(),
                        },
                    ),
                    Inline::Space,
                    Inline::Note(vec![Block::Para(vec![Inline::Str("Note body".into())])]),
                ]),
                Block::Div(
                    folio_core::model::Attr {
                        identifier: String::new(),
                        classes: vec!["epigraph".into()],
                        key_values: vec![],
                    },
                    vec![Block::Para(vec![Inline::Str(
                        "A quoted observation.".into(),
                    )])],
                ),
            ],
        ));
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
        assert!(text.contains("<annotation><p>A practical survey.</p></annotation>"));
        assert!(text.contains("<epigraph><p>A quoted observation.</p></epigraph>"));
        assert!(text.find("Ada").unwrap() < text.find("Grace").unwrap());
        assert!(text.contains("<section id=\"chapter-1\"><p>Text <image l:href=\"#cover-art\"/> <a l:href=\"#chapter-1\">chapter</a> <a l:href=\"#n1\" type=\"note\">[1]</a></p><epigraph><p>A quoted observation.</p></epigraph></section>"), "{text}");
        assert!(text.contains(
            "<body name=\"notes\"><section id=\"n1\"><title><p>1</p></title><p>Note body</p></section></body>"
        ));
        assert!(text.contains("<coverpage><image l:href=\"#cover-art\"/></coverpage>"));
        assert_eq!(text.matches("<body").count(), 2, "main and notes bodies");
        let binary = text
            .split_once("<binary id=\"cover-art\" content-type=\"image/png\">")
            .unwrap()
            .1
            .split_once("</binary>")
            .unwrap()
            .0;
        let decoded = STANDARD.decode(binary).unwrap();
        let expected: &[u8] = &[1, 2, 3];
        assert_eq!(decoded, expected);
        assert_eq!(
            format!("{:x}", Sha256::digest(&decoded)),
            "039058c6f2c0cb492c533b0a4d14ef77cc0f78abccced5287d84a1a2011cfb81"
        );
        assert_eq!(
            text.matches("#cover-art").count(),
            2,
            "cover and body image refer to the same resource"
        );
    }

    #[test]
    fn rejects_xml_10_control_characters_without_writing_output() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Para(vec![Inline::Str("bad\u{1}text".into())]));
        let mut context = test_context();
        let mut output = BufferedOutput::default();
        let error = Fb2Writer
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut output,
            )
            .unwrap_err();
        assert!(error.message.contains("forbidden by XML 1.0"));
        assert!(error.message.contains("U+0001"));
        assert!(output.main.is_empty());

        let mut document = Document::empty();
        document.blocks.push(Block::Header(
            1,
            folio_core::model::Attr {
                identifier: "bad\u{1}id".into(),
                classes: Vec::new(),
                key_values: Vec::new(),
            },
            vec![Inline::Str("Title".into())],
        ));
        let mut context = test_context();
        let mut output = BufferedOutput::default();
        let error = Fb2Writer
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut output,
            )
            .unwrap_err();
        assert!(error.message.contains("U+0001"));
        assert!(output.main.is_empty());
    }

    #[test]
    fn section_div_after_ordinary_content_is_well_formed_and_deterministic() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Para(vec![Inline::Str("First paragraph".into())]));
        document.blocks.push(Block::Div(
            folio_core::model::Attr {
                identifier: "chapter".into(),
                classes: vec!["section".into()],
                key_values: vec![],
            },
            vec![Block::Para(vec![Inline::Str("Second paragraph".into())])],
        ));
        let render = || {
            let mut context = test_context();
            let mut output = BufferedOutput::default();
            Fb2Writer
                .write(
                    &document,
                    &FormatOptions::default(),
                    &mut context,
                    &mut output,
                )
                .unwrap();
            String::from_utf8(output.main).unwrap()
        };
        let text = render();
        assert_eq!(text, render());
        assert!(text.contains("<section><p>First paragraph</p><p>Second paragraph</p></section>"));
        let mut reader = quick_xml::Reader::from_str(&text);
        loop {
            match reader.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => {}
                Err(error) => panic!("invalid XML output: {error}"),
            }
        }
    }

    #[test]
    fn local_resource_quota_prevents_embedding_oversized_images() {
        let mut document = Document::empty();
        document.metadata.insert(
            "cover-image".into(),
            MetaValue::String("cover-body.svg".into()),
        );
        let asset_dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat/fb2/writer");
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: asset_dir.clone(),
            allowed_roots: vec![asset_dir],
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas {
                max_resource_bytes: 1,
                ..Default::default()
            },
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
        assert!(text.contains("<coverpage><image l:href=\"#cover-body.svg\"/></coverpage>"));
        assert!(!text.contains("<binary"));
    }

    fn test_context() -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: std::path::PathBuf::from("."),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: Default::default(),
            source: None,
        })
        .unwrap()
    }
}
