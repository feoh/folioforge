//! EPUB package reader.

use super::{
    mime,
    walk::{self, Rewrite},
};
use crate::{
    html::HtmlReader,
    package::{Package, PackageLimits, extra_markup_nodes},
    registry::{ExtensionOverride, FormatError, FormatOptions, Reader},
    xml_tree::{self, Element},
};
use folio_core::{
    model::{Attr, Block, Document, Inline, MediaReference, MetaValue, Target},
    resource::{ConversionContext, NodeAllowance},
};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};

/// A spine may name a chapter many times, so the text read is limited too.
const MAX_CHAPTER_BYTES: usize = 64 * 1024 * 1024;
const CHAPTER_TYPE: &str = "application/xhtml+xml";
const MAX_SPINE_ITEMS: usize = 100_000;

pub struct EpubReader;

impl Reader for EpubReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context.check_input_size(source.len()).map_err(fail)?;
        let limits = PackageLimits::for_archive(context, source.len());
        let mut package =
            Package::open(Cursor::new(source), limits).map_err(|error| match source.len() {
                0..22 => fail("not enough bytes"),
                _ => fail(error),
            })?;
        let root = xml_member(&mut package, "META-INF/container.xml", context)?
            .descendant("rootfile")
            .ok_or_else(|| fail("container has no rootfile"))?
            .attribute("full-path")
            .ok_or_else(|| fail("container rootfile has no full-path"))?
            .to_owned();
        let opf = xml_member(&mut package, &root, context)?;
        let manifest = Manifest::new(&opf, &root);
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        read_metadata(&opf, &mut document);
        if let Some(url) = cover(&opf, &manifest) {
            document.blocks.push(image(url));
        }
        let spine = spine(&opf, &manifest)?;
        let files = spine
            .iter()
            .map(|item| escape_uri(file_name(&item.href)))
            .collect::<Vec<_>>();
        let prefixes = Prefixes::new(&files);
        let options = chapter_options(options);
        let chapters = read_chapters(&spine, &manifest, &mut package, context.node_allowance())?;
        context.allow_document_nodes(context.node_allowance().for_package(package.total_read()));
        for item in &spine {
            let path = unescape_uri(&item.href);
            document.blocks.push(chapter_start(file_name(&item.href)));
            match item.media_type.as_str() {
                CHAPTER_TYPE => {
                    let mut chapter = HtmlReader
                        .read(&chapters[item.href.as_str()], &options, context)
                        .map_err(|error| fail(format!("chapter {path:?}: {error}")))?;
                    let (directory, file) = path.split_at(path.len() - file_name(&path).len());
                    walk::blocks(
                        &mut chapter.blocks,
                        &mut ChapterReferences {
                            directory,
                            file: escape_uri(file),
                            prefixes: &prefixes,
                        },
                    );
                    document.blocks.append(&mut chapter.blocks);
                    for reference in chapter.media_references {
                        if let Some(asset) = chapter.media.get(&reference.digest) {
                            document.media.insert(asset.clone()).map_err(fail)?;
                            document.media_references.push(reference);
                        }
                    }
                }
                "image/gif" | "image/jpeg" | "image/png" => document.blocks.push(image(path)),
                _ => {}
            }
        }
        load_images(&mut document, &manifest, &mut package, context)?;
        Ok(document)
    }
}

fn fail(message: impl ToString) -> FormatError {
    FormatError::new("epub", message.to_string())
}

fn chapter_options(options: &FormatOptions) -> FormatOptions {
    let extension = |name: &str, enabled| ExtensionOverride {
        name: name.into(),
        enabled,
    };
    let mut options = options.clone();
    let mut extensions = vec![
        extension("auto_identifiers", false),
        extension("line_blocks", false),
        extension("epub_html_exts", true),
    ];
    extensions.append(&mut options.extensions);
    extensions.push(extension("raw_html", true));
    options.extensions = extensions;
    options
}

fn xml_member(
    package: &mut Package<Cursor<&[u8]>>,
    name: &str,
    context: &ConversionContext,
) -> Result<Element, FormatError> {
    let bytes = package
        .read(name)
        .map_err(|error| fail(format!("cannot read {name:?}: {error}")))?;
    let source = std::str::from_utf8(&bytes)
        .map_err(|error| fail(format!("{name:?} is not UTF-8: {error}")))?;
    let children = xml_tree::parse(
        source.strip_prefix('\u{feff}').unwrap_or(source),
        context.validation_limits(),
    )
    .map_err(|error| fail(format!("cannot parse {name:?}: {error}")))?;
    Ok(Element {
        children,
        ..Element::default()
    })
}

struct Item {
    id: String,
    href: String,
    media_type: String,
    is_cover: bool,
}

struct Manifest {
    directory: String,
    items: Vec<Item>,
}

impl Manifest {
    fn new(opf: &Element, root: &str) -> Self {
        let items = opf
            .descendant("manifest")
            .into_iter()
            .flat_map(|manifest| manifest.named("item"))
            .map(|item| Item {
                id: item.value("id").to_owned(),
                href: item.value("href").to_owned(),
                media_type: item.value("media-type").to_owned(),
                is_cover: item.value("properties").contains("cover-image"),
            })
            .collect();
        Self {
            directory: root[..root.len() - file_name(root).len()].to_owned(),
            items,
        }
    }

    /// The archive member that a reference in the package document names.
    fn member(&self, href: &str) -> Option<String> {
        let path = collapse_path(&format!("{}{}", self.directory, unescape_uri(href)));
        (!path.starts_with(['/', '.'])).then_some(path)
    }
}

fn read_metadata(opf: &Element, document: &mut Document) {
    let Some(metadata) = opf.descendant("metadata") else {
        return;
    };
    let elements = metadata
        .elements()
        .filter(|element| element.prefix == "dc")
        .collect::<Vec<_>>();
    for element in elements.into_iter().rev() {
        let name = match element.name.as_str() {
            "creator" => "author",
            name => name,
        };
        let value = MetaValue::Inlines(vec![Inline::Str(element.own_text())]);
        match document.metadata.get_mut(name) {
            Some(MetaValue::List(values)) => values.push(value),
            Some(first) => {
                let values = vec![std::mem::replace(first, MetaValue::Bool(false)), value];
                *first = MetaValue::List(values);
            }
            None => {
                document.metadata.insert(name.to_owned(), value);
            }
        }
    }
}

/// The address of the cover image. EPUB 2 names a manifest item, but some
/// books give the address itself.
fn cover(opf: &Element, manifest: &Manifest) -> Option<String> {
    let id = opf
        .descendant("metadata")?
        .elements()
        .find(|element| element.attribute("name") == Some("cover"))
        .and_then(|element| element.attribute("content"));
    manifest
        .items
        .iter()
        .find(|item| item.is_cover || Some(item.id.as_str()) == id)
        .map(|item| item.href.clone())
        .or_else(|| id.map(str::to_owned))
}

fn spine<'m>(opf: &Element, manifest: &'m Manifest) -> Result<Vec<&'m Item>, FormatError> {
    let mut by_id = HashMap::new();
    for item in &manifest.items {
        by_id.insert(item.id.as_str(), item);
    }
    let spine = opf
        .descendant("spine")
        .ok_or_else(|| fail("package document has no spine"))?;
    let mut items = Vec::new();
    for reference in spine.named("itemref") {
        if reference
            .attribute("linear")
            .is_some_and(|linear| linear != "yes")
        {
            continue;
        }
        let id = reference.value("idref");
        let item = by_id
            .get(id)
            .ok_or_else(|| fail(format!("spine references missing manifest id {id:?}")))?;
        items.push(*item);
        if items.len() > MAX_SPINE_ITEMS {
            return Err(fail(format!("spine has more than {MAX_SPINE_ITEMS} items")));
        }
    }
    Ok(items)
}

fn read_chapters<'m>(
    spine: &[&'m Item],
    manifest: &Manifest,
    package: &mut Package<Cursor<&[u8]>>,
    allowance: NodeAllowance,
) -> Result<HashMap<&'m str, Vec<u8>>, FormatError> {
    let mut chapters = HashMap::new();
    let mut total = 0;
    let mut nodes = 0;
    for item in spine {
        if item.media_type != CHAPTER_TYPE {
            continue;
        }
        let href = item.href.as_str();
        if !chapters.contains_key(href) {
            let member = manifest
                .member(href)
                .filter(|member| package.contains(member))
                .ok_or_else(|| fail(format!("no entry on path {href:?}")))?;
            chapters.insert(href, package.read(&member).map_err(fail)?);
        }
        total += chapters[href].len();
        if total > MAX_CHAPTER_BYTES {
            return Err(fail("chapters exceed the total size limit"));
        }
        nodes += most_nodes(&chapters[href]);
        if nodes > allowance.for_package(package.total_read()) {
            return Err(fail("chapters hold more nodes than the limit allows"));
        }
    }
    Ok(chapters)
}

/// Nodes that a chapter can have at most: one for each tag, more for those of
/// headings and tables, and one for each word and each space.
fn most_nodes(chapter: &[u8]) -> usize {
    let tags = chapter
        .split(|byte| *byte == b'<')
        .skip(1)
        .map(|tag| {
            let name = tag.iter().take_while(|byte| byte.is_ascii_alphanumeric());
            1 + extra_markup_nodes(&name.take(8).map(u8::to_ascii_lowercase).collect::<Vec<_>>())
        })
        .sum::<usize>();
    let words = chapter
        .split(|byte| byte.is_ascii_whitespace() || *byte == b'<')
        .filter(|word| !word.is_empty())
        .count();
    tags + 2 * words
}

fn image(url: String) -> Block {
    Block::Para(vec![Inline::Image(
        Attr::empty(),
        Vec::new(),
        Target {
            url,
            title: String::new(),
        },
    )])
}

/// A target for links to a whole chapter.
fn chapter_start(file: &str) -> Block {
    let mut attr = Attr::empty();
    attr.identifier = file.to_owned();
    Block::Para(vec![Inline::Span(attr, Vec::new())])
}

/// Names that links to chapters start with.
struct Prefixes<'a> {
    names: HashSet<&'a str>,
    lengths: Vec<usize>,
}

impl<'a> Prefixes<'a> {
    fn new(files: &'a [String]) -> Self {
        let names = files.iter().map(String::as_str).collect::<HashSet<_>>();
        let mut lengths = names.iter().map(|name| name.len()).collect::<Vec<_>>();
        lengths.sort_unstable();
        lengths.dedup();
        Self { names, lengths }
    }

    fn matches(&self, url: &str) -> bool {
        self.lengths.iter().any(|length| {
            url.get(..*length)
                .is_some_and(|prefix| self.names.contains(prefix))
        })
    }
}

/// Makes identifiers unique in the whole book, and adapts references to them.
struct ChapterReferences<'a> {
    directory: &'a str,
    file: String,
    prefixes: &'a Prefixes<'a>,
}

impl ChapterReferences<'_> {
    fn attributes(&self, attr: &mut Attr) {
        attr.identifier = identifier(&self.file, &attr.identifier);
        attr.classes.retain(|class| !class.is_empty());
        attr.key_values
            .retain(|(name, _)| !name.starts_with("epub:"));
    }

    fn link(&self, url: &mut String) {
        if let Some((path, fragment)) = local_fragment(url) {
            let file = if path.is_empty() {
                &self.file
            } else {
                file_name(path)
            };
            let target = identifier(file, fragment);
            let marker = if path.is_empty() && !target.is_empty() {
                "#"
            } else {
                ""
            };
            *url = format!("{marker}{target}");
        }
        if self.prefixes.matches(url) {
            url.insert(0, '#');
        }
    }
}

impl Rewrite for ChapterReferences<'_> {
    fn block(&mut self, block: &mut Block) {
        if let Block::Div(attr, _) | Block::Header(_, attr, _) | Block::CodeBlock(attr, _) = block {
            self.attributes(attr);
        }
    }

    fn inline(&mut self, inline: &mut Inline) {
        match inline {
            Inline::Span(attr, _) | Inline::Code(attr, _) => self.attributes(attr),
            Inline::Link(attr, _, target) => {
                self.attributes(attr);
                self.link(&mut target.url);
            }
            Inline::Image(_, _, target) if !target.url.starts_with("data:") => {
                target.url = if target.url.starts_with('/') {
                    collapse_path(&target.url)
                } else {
                    collapse_path(&format!("{}{}", self.directory, target.url))
                };
            }
            _ => {}
        }
    }
}

fn identifier(file: &str, fragment: &str) -> String {
    if fragment.is_empty() {
        String::new()
    } else {
        format!("{file}_{fragment}")
    }
}

/// Split a reference that has a path or fragment only.
fn local_fragment(url: &str) -> Option<(&str, &str)> {
    let (path, fragment) = url.split_once('#')?;
    let has_valid_escapes = url.match_indices('%').all(|(index, _)| {
        url.as_bytes()
            .get(index + 1..index + 3)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    });
    let has_scheme = path
        .split('/')
        .next()
        .is_some_and(|segment| segment.contains(':'));
    (url.is_ascii()
        && has_valid_escapes
        && !has_scheme
        && !path.contains('?')
        && !path.starts_with("//")
        && !fragment.contains('#'))
    .then_some((path, fragment))
}

struct ImageUrls {
    urls: Vec<String>,
    seen: HashSet<String>,
}

impl Rewrite for ImageUrls {
    fn inline(&mut self, inline: &mut Inline) {
        if let Inline::Image(_, _, target) = inline
            && self.seen.insert(target.url.clone())
        {
            self.urls.push(target.url.clone());
        }
    }
}

fn load_images(
    document: &mut Document,
    manifest: &Manifest,
    package: &mut Package<Cursor<&[u8]>>,
    context: &mut ConversionContext,
) -> Result<(), FormatError> {
    let mut images = ImageUrls {
        urls: Vec::new(),
        seen: HashSet::new(),
    };
    walk::blocks(&mut document.blocks, &mut images);
    let media_types = manifest
        .items
        .iter()
        .map(|item| (item.href.as_str(), item.media_type.as_str()))
        .collect::<HashMap<_, _>>();
    for url in images.urls {
        let logical_path = unescape_uri(&url);
        if folio_core::resource::validate_media_name(&logical_path).is_err() {
            continue;
        }
        let Some(member) = manifest
            .member(&url)
            .filter(|member| package.contains(member))
        else {
            continue;
        };
        let media_type = media_types
            .get(url.as_str())
            .copied()
            .or_else(|| mime::from_path(&logical_path))
            .map(str::to_owned);
        let bytes = package.read(&member).map_err(fail)?;
        let asset = context
            .register_internal(logical_path.clone(), media_type, bytes)
            .map_err(fail)?;
        let digest = asset.digest;
        document.media.insert(asset).map_err(fail)?;
        document.media_references.push(MediaReference {
            logical_path,
            digest,
        });
    }
    Ok(())
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

/// Resolve `.` and `..` segments and repeated separators.
fn collapse_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    let is_absolute = path.starts_with('/');
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." if segments.last().is_some_and(|last| *last != "..") => {
                segments.pop();
            }
            ".." if is_absolute => {}
            _ => segments.push(segment),
        }
    }
    let collapsed = segments.join("/");
    if is_absolute {
        format!("/{collapsed}")
    } else {
        collapsed
    }
}

pub(super) fn unescape_uri(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut unescaped = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let escaped = bytes
            .get(index + 1..index + 3)
            .filter(|digits| byte == b'%' && digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        unescaped.push(escaped.unwrap_or(byte));
        index += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8(unescaped).unwrap_or_else(|_| uri.to_owned())
}

/// Escape what may not stand in an address, apart from other languages' letters.
fn escape_uri(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_whitespace()
            || matches!(
                character,
                '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`'
            )
        {
            let mut buffer = [0; 4];
            for byte in character.encode_utf8(&mut buffer).bytes() {
                escaped.push_str(&format!("%{byte:02X}"));
            }
        } else {
            escaped.push(character);
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::{collapse_path, local_fragment, unescape_uri};

    #[test]
    fn paths_collapse_without_leaving_the_root() {
        for (path, expected) in [
            ("text/../i/p.png", "i/p.png"),
            ("x/../../e.png", "../e.png"),
            ("./i//p.png", "i/p.png"),
            ("/../p.png", "/p.png"),
        ] {
            assert_eq!(collapse_path(path), expected);
        }
    }

    #[test]
    fn only_plain_references_are_local() {
        assert_eq!(local_fragment("a.xhtml#b"), Some(("a.xhtml", "b")));
        assert_eq!(local_fragment("#b"), Some(("", "b")));
        for url in [
            "a.xhtml",
            "http://h/#b",
            "//h#b",
            "a?q#b",
            "q:r#s",
            "%zz#a",
            "é#a",
        ] {
            assert_eq!(local_fragment(url), None, "{url}");
        }
    }

    #[test]
    fn invalid_escapes_stay() {
        assert_eq!(unescape_uri("a%20b%2"), "a b%2");
        assert_eq!(unescape_uri("%ff"), "%ff");
    }
}
