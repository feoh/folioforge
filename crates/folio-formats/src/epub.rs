//! EPUB package reader and writer adapters.
pub mod writer;
use crate::{
    html::HtmlReader,
    package::{Package, PackageLimits},
    registry::{ExtensionOverride, FormatError, FormatOptions, Reader},
};
use folio_core::{
    model::{Block, Document, Inline, MediaAsset, MediaReference, MetaValue, Target},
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
        let mut package =
            Package::open(Cursor::new(source), PackageLimits::default()).map_err(|e| {
                let message = if source.len() < 22 {
                    "not enough bytes".to_owned()
                } else {
                    e.to_string()
                };
                FormatError::new("epub", message)
            })?;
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
        let mut chapter_prefixes = HashMap::new();
        for id in &parsed.spine {
            let href = parsed.manifest.get(id).ok_or_else(|| {
                FormatError::new(
                    "epub",
                    format!("spine references missing manifest id {id:?}"),
                )
            })?;
            let chapter_path = normalize_member(&base.join(href))?;
            let prefix = Path::new(&chapter_path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            chapter_prefixes.insert(chapter_path, prefix);
        }
        let mut media_types = HashMap::new();
        for (href, media_type) in &parsed.media_types {
            if let Ok(member) = normalize_member(&base.join(href)) {
                media_types.insert(member, media_type.clone());
            }
        }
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
        if !parsed.subjects.is_empty() {
            document.metadata.insert(
                "subject".into(),
                MetaValue::List(
                    parsed
                        .subjects
                        .into_iter()
                        .rev()
                        .map(|subject| MetaValue::Inlines(vec![Inline::Str(subject)]))
                        .collect(),
                ),
            );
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
        let mut media_cache = HashMap::new();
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
            namespace_epub_chapter(&mut parsed_chapter.blocks, &chapter_path, &chapter_prefixes);
            let linked_media = resolve_chapter_media(
                &mut parsed_chapter.blocks,
                &chapter_path,
                base,
                &media_types,
                &mut package,
                &mut media_cache,
                context,
            )?;
            for (asset, logical_path) in linked_media {
                let digest = asset.digest;
                document
                    .media
                    .insert(asset)
                    .map_err(|error| FormatError::new("epub", error.to_string()))?;
                document.media_references.push(MediaReference {
                    logical_path,
                    digest,
                });
            }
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
    subjects: Vec<String>,
    manifest: HashMap<String, String>,
    media_types: HashMap<String, String>,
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
    let mut media_types = HashMap::new();
    let mut spine = Vec::new();
    let mut metadata = HashMap::new();
    let mut creators = Vec::new();
    let mut subjects = Vec::new();
    let mut current = None::<String>;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "item" {
                    let mut id = None;
                    let mut href = None;
                    let mut media_type = None;
                    for attr in e.attributes().flatten() {
                        match attr.key.local_name().as_ref() {
                            b"id" => id = Some(String::from_utf8_lossy(&attr.value).into_owned()),
                            b"href" => {
                                href = Some(String::from_utf8_lossy(&attr.value).into_owned())
                            }
                            b"media-type" => {
                                media_type = Some(String::from_utf8_lossy(&attr.value).into_owned())
                            }
                            _ => {}
                        }
                    }
                    if let (Some(id), Some(href)) = (id, href) {
                        if let Some(media_type) = media_type {
                            media_types.insert(href.clone(), media_type);
                        }
                        manifest.insert(id, href);
                    }
                } else if name == "itemref" {
                    let mut id = None;
                    let mut linear = true;
                    for attr in e.attributes().flatten() {
                        match attr.key.local_name().as_ref() {
                            b"idref" => {
                                id = Some(String::from_utf8_lossy(&attr.value).into_owned())
                            }
                            b"linear" => linear = attr.value.as_ref() != b"no",
                            _ => {}
                        }
                    }
                    if linear {
                        if let Some(id) = id {
                            spine.push(id);
                        }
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
                        | "subject"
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
                    } else if tag == "subject" {
                        subjects.push(text);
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
                        | b"subject"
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
        subjects,
        manifest,
        media_types,
        spine,
    })
}

fn namespace_epub_chapter(
    blocks: &mut [Block],
    chapter_path: &str,
    chapter_prefixes: &HashMap<String, String>,
) {
    let prefix = chapter_prefixes
        .get(chapter_path)
        .map(String::as_str)
        .unwrap_or_default();
    namespace_chapter_blocks(blocks, chapter_path, prefix, chapter_prefixes);
}

fn namespace_chapter_blocks(
    blocks: &mut [Block],
    chapter_path: &str,
    prefix: &str,
    chapter_prefixes: &HashMap<String, String>,
) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                namespace_chapter_inlines(inlines, chapter_path, prefix, chapter_prefixes);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    namespace_chapter_inlines(line, chapter_path, prefix, chapter_prefixes);
                }
            }
            Block::CodeBlock(attr, _) => namespace_chapter_attr(attr, prefix),
            Block::Header(_, attr, inlines) => {
                namespace_chapter_attr(attr, prefix);
                namespace_chapter_inlines(inlines, chapter_path, prefix, chapter_prefixes);
            }
            Block::RawBlock(_, _) | Block::HorizontalRule => {}
            Block::BlockQuote(children) => {
                namespace_chapter_blocks(children, chapter_path, prefix, chapter_prefixes);
            }
            Block::Div(attr, children) => {
                namespace_chapter_attr(attr, prefix);
                namespace_chapter_blocks(children, chapter_path, prefix, chapter_prefixes);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    namespace_chapter_blocks(item, chapter_path, prefix, chapter_prefixes);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    namespace_chapter_inlines(term, chapter_path, prefix, chapter_prefixes);
                    for definition in definitions {
                        namespace_chapter_blocks(
                            definition,
                            chapter_path,
                            prefix,
                            chapter_prefixes,
                        );
                    }
                }
            }
            Block::Table(table) => {
                namespace_chapter_attr(&mut table.attr, prefix);
                if let Some(short) = &mut table.caption.short {
                    namespace_chapter_inlines(short, chapter_path, prefix, chapter_prefixes);
                }
                namespace_chapter_blocks(
                    &mut table.caption.long,
                    chapter_path,
                    prefix,
                    chapter_prefixes,
                );
                namespace_chapter_attr(&mut table.head.attr, prefix);
                namespace_chapter_rows(
                    &mut table.head.rows,
                    chapter_path,
                    prefix,
                    chapter_prefixes,
                );
                for body in &mut table.bodies {
                    namespace_chapter_attr(&mut body.attr, prefix);
                    namespace_chapter_rows(
                        &mut body.intermediate_head,
                        chapter_path,
                        prefix,
                        chapter_prefixes,
                    );
                    namespace_chapter_rows(
                        &mut body.body_rows,
                        chapter_path,
                        prefix,
                        chapter_prefixes,
                    );
                }
                namespace_chapter_attr(&mut table.foot.attr, prefix);
                namespace_chapter_rows(
                    &mut table.foot.rows,
                    chapter_path,
                    prefix,
                    chapter_prefixes,
                );
            }
            Block::Figure(attr, caption, children) => {
                namespace_chapter_attr(attr, prefix);
                if let Some(short) = &mut caption.short {
                    namespace_chapter_inlines(short, chapter_path, prefix, chapter_prefixes);
                }
                namespace_chapter_blocks(&mut caption.long, chapter_path, prefix, chapter_prefixes);
                namespace_chapter_blocks(children, chapter_path, prefix, chapter_prefixes);
            }
        }
    }
}

fn namespace_chapter_rows(
    rows: &mut [folio_core::model::Row],
    chapter_path: &str,
    prefix: &str,
    chapter_prefixes: &HashMap<String, String>,
) {
    for row in rows {
        namespace_chapter_attr(&mut row.attr, prefix);
        for cell in &mut row.cells {
            namespace_chapter_attr(&mut cell.attr, prefix);
            namespace_chapter_blocks(&mut cell.blocks, chapter_path, prefix, chapter_prefixes);
        }
    }
}

fn namespace_chapter_attr(attr: &mut folio_core::model::Attr, prefix: &str) {
    if !attr.identifier.is_empty() && !prefix.is_empty() {
        attr.identifier = format!("{prefix}_{}", attr.identifier);
    }
}

fn namespace_chapter_inlines(
    inlines: &mut [Inline],
    chapter_path: &str,
    prefix: &str,
    chapter_prefixes: &HashMap<String, String>,
) {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children) => {
                namespace_chapter_inlines(children, chapter_path, prefix, chapter_prefixes);
            }
            Inline::Code(attr, _) => namespace_chapter_attr(attr, prefix),
            Inline::Image(attr, alt, _) => {
                namespace_chapter_attr(attr, prefix);
                namespace_chapter_inlines(alt, chapter_path, prefix, chapter_prefixes);
            }
            Inline::Link(attr, children, target) => {
                namespace_chapter_attr(attr, prefix);
                namespace_chapter_link(target, chapter_path, chapter_prefixes);
                namespace_chapter_inlines(children, chapter_path, prefix, chapter_prefixes);
            }
            Inline::Span(attr, children) => {
                namespace_chapter_attr(attr, prefix);
                namespace_chapter_inlines(children, chapter_path, prefix, chapter_prefixes);
            }
            Inline::Note(children) => {
                namespace_chapter_blocks(children, chapter_path, prefix, chapter_prefixes);
            }
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn namespace_chapter_link(
    target: &mut Target,
    chapter_path: &str,
    chapter_prefixes: &HashMap<String, String>,
) {
    let Some((path, fragment)) = target.url.split_once('#') else {
        return;
    };
    if fragment.is_empty() || path.contains(':') || path.starts_with('/') {
        return;
    }
    let target_path = if path.is_empty() {
        chapter_path.to_owned()
    } else {
        let chapter_parent = Path::new(chapter_path).parent().unwrap_or(Path::new(""));
        let Ok(path) = normalize_member(&chapter_parent.join(path)) else {
            return;
        };
        path
    };
    if let Some(prefix) = chapter_prefixes.get(&target_path) {
        target.url = format!("#{prefix}_{fragment}");
    }
}

fn resolve_chapter_media(
    blocks: &mut [Block],
    chapter_path: &str,
    package_base: &Path,
    media_types: &HashMap<String, String>,
    package: &mut Package<Cursor<&[u8]>>,
    media_cache: &mut HashMap<String, MediaAsset>,
    context: &mut ConversionContext,
) -> Result<Vec<(MediaAsset, String)>, FormatError> {
    let mut media = Vec::new();
    resolve_media_blocks(
        blocks,
        chapter_path,
        package_base,
        media_types,
        package,
        media_cache,
        context,
        &mut media,
    )?;
    Ok(media)
}

#[allow(clippy::too_many_arguments)]
fn resolve_media_blocks(
    blocks: &mut [Block],
    chapter_path: &str,
    package_base: &Path,
    media_types: &HashMap<String, String>,
    package: &mut Package<Cursor<&[u8]>>,
    media_cache: &mut HashMap<String, MediaAsset>,
    context: &mut ConversionContext,
    media: &mut Vec<(MediaAsset, String)>,
) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve_media_inlines(
                    inlines,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                    media,
                )?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_media_inlines(
                        line,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => resolve_media_blocks(
                inner,
                chapter_path,
                package_base,
                media_types,
                package,
                media_cache,
                context,
                media,
            )?,
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    resolve_media_blocks(
                        item,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_media_inlines(
                        term,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                    for definition in definitions {
                        resolve_media_blocks(
                            definition,
                            chapter_path,
                            package_base,
                            media_types,
                            package,
                            media_cache,
                            context,
                            media,
                        )?;
                    }
                }
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    resolve_media_inlines(
                        short,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                }
                resolve_media_blocks(
                    &mut table.caption.long,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                    media,
                )?;
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_media_blocks(
                            &mut cell.blocks,
                            chapter_path,
                            package_base,
                            media_types,
                            package,
                            media_cache,
                            context,
                            media,
                        )?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    resolve_media_inlines(
                        short,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                }
                resolve_media_blocks(
                    &mut caption.long,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                    media,
                )?;
                resolve_media_blocks(
                    content,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                    media,
                )?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn resolve_media_inlines(
    inlines: &mut [Inline],
    chapter_path: &str,
    package_base: &Path,
    media_types: &HashMap<String, String>,
    package: &mut Package<Cursor<&[u8]>>,
    media_cache: &mut HashMap<String, MediaAsset>,
    context: &mut ConversionContext,
    media: &mut Vec<(MediaAsset, String)>,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _) => resolve_media_inlines(
                children,
                chapter_path,
                package_base,
                media_types,
                package,
                media_cache,
                context,
                media,
            )?,
            Inline::Image(_, children, target) => {
                resolve_media_inlines(
                    children,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                    media,
                )?;
                if let Some((asset, logical_path)) = resolve_media_target(
                    target,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                )? {
                    media.push((asset, logical_path));
                }
            }
            Inline::Cite(citations, children) => {
                resolve_media_inlines(
                    children,
                    chapter_path,
                    package_base,
                    media_types,
                    package,
                    media_cache,
                    context,
                    media,
                )?;
                for citation in citations {
                    resolve_media_inlines(
                        &mut citation.prefix,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                    resolve_media_inlines(
                        &mut citation.suffix,
                        chapter_path,
                        package_base,
                        media_types,
                        package,
                        media_cache,
                        context,
                        media,
                    )?;
                }
            }
            Inline::Note(blocks) => resolve_media_blocks(
                blocks,
                chapter_path,
                package_base,
                media_types,
                package,
                media_cache,
                context,
                media,
            )?,
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn resolve_media_target(
    target: &mut Target,
    chapter_path: &str,
    package_base: &Path,
    media_types: &HashMap<String, String>,
    package: &mut Package<Cursor<&[u8]>>,
    media_cache: &mut HashMap<String, MediaAsset>,
    context: &mut ConversionContext,
) -> Result<Option<(MediaAsset, String)>, FormatError> {
    let url = target.url.as_str();
    if url.is_empty() || url.starts_with('#') || url.starts_with('/') || url.contains(':') {
        return Ok(None);
    }
    let (path, fragment) = url.split_once('#').unwrap_or((url, ""));
    if path.is_empty() || path.contains('?') {
        return Ok(None);
    }
    let Some(decoded_path) = decode_uri_path(path) else {
        return Ok(None);
    };
    let member = normalize_member(
        &Path::new(chapter_path)
            .parent()
            .unwrap_or(Path::new(""))
            .join(decoded_path),
    )?;
    let Some(media_type) = media_types.get(&member) else {
        return Ok(None);
    };
    let Ok(logical_path) = Path::new(&member)
        .strip_prefix(package_base)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
    else {
        return Ok(None);
    };
    if logical_path.is_empty() {
        return Ok(None);
    }
    let asset = if let Some(asset) = media_cache.get(&member) {
        asset.clone()
    } else {
        let bytes = package.read(&member).map_err(|error| {
            FormatError::new("epub", format!("cannot read media {member:?}: {error}"))
        })?;
        let asset = context
            .register_internal(logical_path.clone(), Some(media_type.clone()), bytes)
            .map_err(|error| FormatError::new("epub", error.to_string()))?;
        media_cache.insert(member, asset.clone());
        asset
    };
    let logical_url_path = encode_uri_path(&logical_path);
    target.url = if fragment.is_empty() {
        logical_url_path
    } else {
        format!("{logical_url_path}#{fragment}")
    };
    Ok(Some((asset, logical_path)))
}

fn decode_uri_path(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex_value(high)? << 4) | hex_value(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn encode_uri_path(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'/'
                    | b':'
                    | b'@'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
            )
        {
            encoded.push(byte as char);
        } else {
            use std::fmt::Write as _;
            write!(encoded, "%{byte:02X}").expect("writing to String cannot fail");
        }
    }
    encoded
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
