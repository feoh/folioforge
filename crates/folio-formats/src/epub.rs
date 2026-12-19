//! Bounded EPUB package reader: container, OPF spine, then XHTML chapters.
use crate::{
    html::HtmlReader,
    package::{Package, PackageLimits},
    registry::{ExtensionOverride, FormatError, FormatOptions, Reader},
};
use folio_core::{
    model::{Block, Document, Inline, MetaValue},
    resource::ConversionContext,
};
use quick_xml::{Reader as XmlReader, events::Event};
use std::{
    collections::HashMap,
    io::Cursor,
    path::{Component, Path},
};

const MAX_EPUB_BYTES: usize = 256 * 1024 * 1024;

pub struct EpubReader;

impl Reader for EpubReader {
    fn supports_extension(&self, _name: &str) -> bool {
        false
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_EPUB_BYTES {
            return Err(FormatError::new(
                "epub",
                "input exceeds the 256 MiB EPUB limit",
            ));
        }
        let mut package = Package::open(Cursor::new(source), PackageLimits::default())
            .map_err(|e| FormatError::new("epub", e.to_string()))?;
        let container = package.read("META-INF/container.xml").map_err(|e| {
            FormatError::new("epub", format!("cannot read META-INF/container.xml: {e}"))
        })?;
        let opf_path = rootfile_path(&container)?;
        let opf = package.read(&opf_path).map_err(|e| {
            FormatError::new(
                "epub",
                format!("cannot read package document {opf_path:?}: {e}"),
            )
        })?;
        let parsed = parse_opf(&opf)?;
        let base = Path::new(&opf_path).parent().unwrap_or(Path::new(""));
        let mut chapter_options = options.clone();
        chapter_options.extensions.push(ExtensionOverride {
            name: "auto_identifiers".into(),
            enabled: false,
        });
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        for (key, val) in parsed.metadata {
            document
                .metadata
                .insert(key, MetaValue::Inlines(vec![Inline::Str(val)]));
        }
        if !parsed.creators.is_empty() {
            let mut creators = parsed.creators.into_iter().map(Inline::Str);
            let mut author = Vec::new();
            for creator in creators.by_ref() {
                if !author.is_empty() {
                    author.push(Inline::Space);
                }
                author.push(creator);
            }
            document
                .metadata
                .insert("author".into(), MetaValue::Inlines(author));
        }
        for id in parsed.spine {
            let href = parsed.manifest.get(&id).ok_or_else(|| {
                FormatError::new(
                    "epub",
                    format!("spine references missing manifest id {id:?}"),
                )
            })?;
            let chapter_path = normalize_member(&base.join(href))?;
            let chapter = package.read(&chapter_path).map_err(|e| {
                FormatError::new(
                    "epub",
                    format!("cannot read spine item {chapter_path:?}: {e}"),
                )
            })?;
            let mut parsed_chapter = HtmlReader
                .read(&chapter, &chapter_options, context)
                .map_err(|e| FormatError::new("epub", format!("chapter {chapter_path:?}: {e}")))?;
            document.blocks.push(Block::Para(vec![Inline::Span(
                {
                    let mut attr = folio_core::model::Attr::empty();
                    attr.identifier = Path::new(&chapter_path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    attr
                },
                Vec::new(),
            )]));
            document.blocks.append(&mut parsed_chapter.blocks);
            for reference in &parsed_chapter.media_references {
                if let Some(asset) = parsed_chapter.media.get(&reference.digest) {
                    let _ = document.media.insert(asset.clone());
                }
            }
            document
                .media_references
                .append(&mut parsed_chapter.media_references);
        }
        Ok(document)
    }
}

struct Opf {
    metadata: HashMap<String, String>,
    creators: Vec<String>,
    manifest: HashMap<String, String>,
    spine: Vec<String>,
}

fn rootfile_path(xml: &[u8]) -> Result<String, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.local_name().as_ref() == b"rootfile" => {
                for attr in e.attributes().flatten() {
                    if attr.key.local_name().as_ref() == b"full-path" {
                        return String::from_utf8(attr.value.into_owned()).map_err(|e| {
                            FormatError::new("epub", format!("invalid rootfile path: {e}"))
                        });
                    }
                }
                return Err(FormatError::new(
                    "epub",
                    "container rootfile has no full-path",
                ));
            }
            Ok(Event::Eof) => return Err(FormatError::new("epub", "container has no rootfile")),
            Err(e) => {
                return Err(FormatError::new(
                    "epub",
                    format!("invalid container XML: {e}"),
                ));
            }
            _ => {}
        }
    }
}

fn parse_opf(xml: &[u8]) -> Result<Opf, FormatError> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut manifest = HashMap::new();
    let mut spine = Vec::new();
    let mut metadata = HashMap::new();
    let mut creators = Vec::new();
    let mut current = None::<String>;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "item" {
                    let mut id = None;
                    let mut href = None;
                    for attr in e.attributes().flatten() {
                        match attr.key.local_name().as_ref() {
                            b"id" => id = Some(String::from_utf8_lossy(&attr.value).into_owned()),
                            b"href" => {
                                href = Some(String::from_utf8_lossy(&attr.value).into_owned())
                            }
                            _ => {}
                        }
                    }
                    if let (Some(id), Some(href)) = (id, href) {
                        manifest.insert(id, href);
                    }
                } else if name == "itemref" {
                    if let Some(id) = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.local_name().as_ref() == b"idref")
                        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
                    {
                        spine.push(id);
                    }
                } else if matches!(
                    name.as_str(),
                    "title"
                        | "language"
                        | "identifier"
                        | "date"
                        | "publisher"
                        | "description"
                        | "rights"
                        | "creator"
                ) {
                    current = Some(name);
                }
            }
            Ok(Event::Text(text)) => {
                if let Some(tag) = &current {
                    let text = text
                        .decode()
                        .map_err(|e| FormatError::new("epub", format!("invalid OPF text: {e}")))?
                        .into_owned();
                    if tag == "creator" {
                        creators.push(text);
                    } else {
                        metadata
                            .entry(tag.clone())
                            .and_modify(|s: &mut String| {
                                s.push_str("; ");
                                s.push_str(&text);
                            })
                            .or_insert(text);
                    }
                }
            }
            Ok(Event::End(e)) => {
                if matches!(
                    e.local_name().as_ref(),
                    b"title"
                        | b"language"
                        | b"identifier"
                        | b"date"
                        | b"publisher"
                        | b"description"
                        | b"rights"
                        | b"creator"
                ) {
                    current = None;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(FormatError::new("epub", format!("invalid OPF XML: {e}"))),
            _ => {}
        }
    }
    Ok(Opf {
        metadata,
        creators,
        manifest,
        spine,
    })
}

fn normalize_member(path: &Path) -> Result<String, FormatError> {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir if !parts.is_empty() => {
                parts.pop();
            }
            _ => {
                return Err(FormatError::new(
                    "epub",
                    "unsafe package-relative resource path",
                ));
            }
        }
    }
    Ok(parts.join("/"))
}
