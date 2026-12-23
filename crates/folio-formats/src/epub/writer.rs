//! Writer for EPUB 2 and EPUB 3 packages.

use super::{
    chapters::{self, FileIndex},
    html4::Html4Attributes,
    media::{Media, MediaFile},
    metadata::{Metadata, Version},
    mime,
    navigation::{Contents, landmarks},
    page::{Page, PageStyle},
    walk,
    xml::{Node, element},
};
use crate::{
    html::{
        book::{Book, BookNotes},
        flow::{FlowBuilder, Source},
        markup::Markup,
    },
    image_size::ImageSize,
    package::write_deterministic_with_first_stored,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, SyntaxHighlighting, Writer},
    writer::WrapMode,
};
use folio_core::{
    model::{Document, MetaValue},
    resource::{ConversionContext, ResolvedResource},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const DEFAULT_STYLESHEET: &[u8] = include_bytes!("../../reference/epub.css");
const CONTAINER_NAMESPACE: &str = "urn:oasis:names:tc:opendocument:xmlns:container";
const XHTML: &str = "application/xhtml+xml";

pub struct EpubWriter {
    format: &'static str,
    version: Version,
}

impl EpubWriter {
    pub const fn epub2(format: &'static str) -> Self {
        Self {
            format,
            version: Version::Epub2,
        }
    }

    pub const fn epub3(format: &'static str) -> Self {
        Self {
            format,
            version: Version::Epub3,
        }
    }

    fn fail(&self, message: impl ToString) -> FormatError {
        FormatError::new(self.format, message.to_string())
    }

    fn included(&self, paths: &[PathBuf]) -> Result<String, FormatError> {
        let mut markup = Vec::with_capacity(paths.len());
        for path in paths {
            let source = std::fs::read_to_string(path)
                .map_err(|error| self.fail(format!("cannot read {}: {error}", path.display())))?;
            markup.push(source.trim_end_matches('\n').to_owned());
        }
        Ok(markup.join("\n"))
    }

    fn stylesheets(
        &self,
        metadata: &Metadata,
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Vec<Vec<u8>>, FormatError> {
        let mut stylesheets = Vec::new();
        for path in &metadata.stylesheets {
            match context.resolve(path) {
                Ok(ResolvedResource::Embedded { asset, .. }) => {
                    stylesheets.push(asset.bytes.to_vec());
                }
                Ok(ResolvedResource::Remote(_)) => {
                    return Err(self.fail(format!("remote stylesheet {path:?} is not fetched")));
                }
                Err(error) => {
                    return Err(self.fail(format!("cannot read stylesheet {path:?}: {error}")));
                }
            }
        }
        stylesheets.extend(options.book.stylesheets.iter().cloned());
        if stylesheets.is_empty() {
            stylesheets.push(DEFAULT_STYLESHEET.to_vec());
        }
        Ok(stylesheets)
    }
}

impl Writer for EpubWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if let SyntaxHighlighting::Style(style) = &options.syntax_highlighting
            && !crate::highlight::is_supported_style(style)
        {
            return Err(self.fail(format!("unsupported syntax-highlighting style {style:?}")));
        }
        let document = &with_metadata_options(document, options);
        let timestamp = crate::opendocument::utc_timestamp(source_seconds());
        let mut metadata = Metadata::from_document(document);
        if let Some(elements) = &options.book.metadata {
            metadata
                .merge_elements(elements, context.validation_limits())
                .map_err(|message| self.fail(format!("invalid EPUB metadata: {message}")))?;
        }
        let identifier = if metadata.has_identifier() {
            String::new()
        } else {
            random_identifier(document)
        };
        metadata.complete(identifier, environment_language(), &timestamp);
        let stylesheets = self.stylesheets(&metadata, options, context)?;
        crate::html::warn_about_math(document, options, context);

        let mut blocks = document.blocks.clone();
        let title = match document.metadata.get("title") {
            Some(MetaValue::Inlines(title)) => title.clone(),
            Some(value) => first_title(value),
            None => Vec::new(),
        };
        let plain_title = Some(crate::xml_doc::text_of(&title)).filter(|title| !title.is_empty());
        chapters::add_first_heading(&mut blocks, title);
        chapters::identify_sections(&mut blocks);
        if self.version == Version::Epub2 {
            walk::blocks(&mut blocks, &mut Html4Attributes);
        }
        let mut media = Media::new(document, context, self.format);
        media.collect(&mut blocks)?;
        let cover = match (&options.book.cover_image, &metadata.cover_image) {
            (Some((name, bytes)), _) => Some((name.clone(), media.add(name, bytes)?)),
            (None, Some(url)) => media.new_file(url)?.map(|index| (url.clone(), index)),
            (None, None) => None,
        };
        let files = media.files;

        let mut builder = FlowBuilder::new(i64::MAX);
        // Pandoc ignores number offsets in books.
        if options.number_sections {
            let shallowest = crate::passes::shallowest_heading(&blocks);
            builder = builder.number_from(&[], shallowest);
        }
        let flows = builder
            .build(blocks.iter().map(Source::Block))
            .map_err(|message| self.fail(message))?;
        let entries = chapters::outline(&flows);
        let chapters = chapters::split(flows, options.book.split_level.unwrap_or(1));
        let names = (1..=chapters.len())
            .map(|number| format!("ch{number:03}.xhtml"))
            .collect::<Vec<_>>();
        let mut index = FileIndex::default();
        for (chapter, name) in chapters.iter().zip(&names) {
            index.add_chapter(chapter, name);
        }

        let stylesheet_paths = (1..=stylesheets.len())
            .map(|number| format!("styles/stylesheet{number}.css"))
            .collect::<Vec<_>>();
        let style = PageStyle {
            version: self.version,
            language: &metadata.language,
            stylesheets: &stylesheet_paths,
            options,
            head: options
                .template
                .variables
                .iter()
                .filter(|(name, _)| name == "header-includes")
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>()
                .join("\n  "),
            before: self.included(&options.template.before_body)?,
            after: self.included(&options.template.after_body)?,
        };
        let title = plain_title
            .as_deref()
            .or_else(|| metadata.title())
            .unwrap_or("UNTITLED");
        let mut package = PackageFiles::new(options.book.directory.as_deref().unwrap_or("EPUB"));
        let mut pages = Vec::new();

        if let Some((_, file)) = &cover {
            let body = cover_body(&files[*file]);
            let page = style.page(&Page {
                title,
                body_id: "cover",
                root: "../",
                body: &body,
                ..Page::default()
            });
            pages.push(("cover.xhtml".to_owned(), page));
        }
        let has_title_page = !options.book.omit_title_page;
        if has_title_page {
            let page = style.page(&Page {
                title,
                body_type: "frontmatter",
                root: "../",
                direction: match document.metadata.get("dir") {
                    Some(direction) => Some(super::metadata::plain_text(direction)),
                    None => None,
                }
                .as_deref(),
                // Variables take the place of metadata.
                head: &if style.head.is_empty() {
                    style.document_head(document)
                } else {
                    String::new()
                },
                body: &style.title_page_body(document, "Abstract"),
                ..Page::default()
            });
            pages.push(("title_page.xhtml".to_owned(), page));
        }
        let notes = match self.version {
            Version::Epub2 => BookNotes::Epub2,
            Version::Epub3 => BookNotes::Epub3,
        };
        for (chapter, name) in chapters.iter().zip(&names) {
            let mut renderer = style.renderer();
            renderer.book = Some(Book {
                files: &index.files,
                notes,
                hides_section_numbers: false,
            });
            let mut out = Markup::default();
            renderer.flows(chapter, &mut out);
            let mut footnotes = Markup::default();
            renderer.last_footnotes(&mut footnotes);
            if !footnotes.is_empty() {
                out.newline();
                out.append(footnotes);
            }
            if let Some(error) = renderer.error.take() {
                return Err(error);
            }
            let page = style.page(&Page {
                title: name,
                body_type: "bodymatter",
                has_includes: true,
                root: "../",
                highlighting: renderer.has_highlight,
                citations: renderer
                    .bibliography
                    .map(crate::html::citations::stylesheet),
                body: &out.render(WrapMode::Auto, usize::MAX),
                ..Page::default()
            });
            pages.push((name.clone(), page));
        }

        let contents_title = document
            .metadata
            .get("toc-title")
            .map_or_else(|| title.to_owned(), super::metadata::plain_text);
        let contents = Contents {
            entries: &entries,
            depth: i64::try_from(options.toc_depth).unwrap_or(i64::MAX),
            files: &index,
        };
        let marks = landmarks(has_title_page, options.table_of_contents, cover.is_some());
        // Pandoc names an untitled book after its input file here.
        let source_name = source_name(context);
        let navigation = style.page(&Page {
            title: plain_title.as_deref().unwrap_or(&source_name),
            body_type: "frontmatter",
            has_includes: true,
            body: &contents.navigation(&style, &contents_title, &marks),
            ..Page::default()
        });
        let cover_source = cover.as_ref().map(|(source, _)| item_id(source));
        let ncx = contents.ncx(
            metadata.identifier(),
            title,
            has_title_page.then(|| plain_title.as_deref().unwrap_or_default()),
            cover_source.as_deref(),
        );
        let package_document = PackageDocument {
            version: self.version,
            metadata: &metadata,
            timestamp: &timestamp,
            stylesheets: &stylesheet_paths,
            pages: &pages,
            media: &files,
            cover: cover.map(|(_, file)| file),
            fonts: &options.book.fonts,
            contents_title: &contents_title,
            contents_in_spine: options.table_of_contents,
            has_title: plain_title.is_some(),
        };
        package.add("content.opf", package_document.node().document());
        package.add("toc.ncx", ncx.document());
        let escaped = |page: &str| {
            if options.markup.ascii {
                crate::ascii::character_references(page)
            } else {
                page.to_owned()
            }
        };
        package.add("nav.xhtml", escaped(&navigation));
        for (path, bytes) in stylesheet_paths.iter().zip(stylesheets) {
            package.add(path, bytes);
        }
        for (name, page) in &pages {
            package.add(&format!("text/{name}"), escaped(page).as_bytes());
        }
        for file in &files {
            package.add(&file.path, file.asset.bytes.to_vec());
        }
        for (name, bytes) in &options.book.fonts {
            package.add(&format!("fonts/{name}"), bytes.as_slice());
        }
        let bytes = package.write().map_err(|error| self.fail(error))?;
        sink.write_main(&bytes).map_err(|error| self.fail(error))
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

/// The document with the metadata set on the command line.
pub(super) fn with_metadata_options(document: &Document, options: &FormatOptions) -> Document {
    let mut document = document.clone();
    for (name, value) in &options.template.metadata {
        document.metadata.insert(name.clone(), value.clone());
    }
    document
}

pub(super) fn first_title(value: &MetaValue) -> Vec<folio_core::model::Inline> {
    match value {
        MetaValue::List(values) => match values.first() {
            Some(title @ MetaValue::Map(_)) => first_title(title),
            _ => values
                .iter()
                .filter(|title| !matches!(title, MetaValue::Map(_)))
                .flat_map(first_title)
                .collect(),
        },
        MetaValue::Map(fields) => fields.get("text").map(first_title).unwrap_or_default(),
        MetaValue::Inlines(inlines) => inlines.clone(),
        MetaValue::Blocks(blocks) => crate::xml_doc::blocks_to_inlines(blocks),
        MetaValue::String(text) => crate::xml_tree::words(text),
        MetaValue::Bool(_) => Vec::new(),
    }
}

/// The input file without its extension, or `-` when there is none.
pub(super) fn source_name(context: &ConversionContext) -> String {
    context.source_path().map_or_else(
        || "-".to_owned(),
        |path| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        },
    )
}

fn source_seconds() -> u64 {
    std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs())
        })
        // The last second of the year 9999.
        .min(253_402_300_799)
}

/// An identifier for a book that has none. It only depends on the book when
/// `SOURCE_DATE_EPOCH` asks for reproducible output.
fn random_identifier(document: &Document) -> String {
    let mut hash = Sha256::new();
    hash.update(format!("{:?}{:?}", document.metadata, document.blocks));
    if std::env::var_os("SOURCE_DATE_EPOCH").is_none() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        hash.update(now.to_le_bytes());
        hash.update(std::process::id().to_le_bytes());
    } else {
        hash.update(source_seconds().to_le_bytes());
    }
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&hash.finalize()[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let digits = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..]
    )
}

/// The language of the user's environment, for books that name none.
fn environment_language() -> String {
    std::env::var("LANG")
        .ok()
        .map(|language| {
            language
                .split('.')
                .next()
                .unwrap_or_default()
                .replace('_', "-")
        })
        .filter(|language| !language.is_empty())
        .unwrap_or_else(|| "en-US".into())
}

/// A manifest identifier for a file.
fn item_id(path: &str) -> String {
    path.rsplit('/')
        .next()
        .unwrap_or_default()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn cover_body(file: &MediaFile) -> String {
    let (width, height) =
        ImageSize::read(&file.asset.bytes).map_or((100.0, 100.0), |size| (size.width, size.height));
    format!(
        "<div id=\"cover-image\">\n<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" version=\"1.1\" width=\"100%\" height=\"100%\" viewBox=\"0 0 {width} {height}\" preserveAspectRatio=\"xMidYMid\">\n<image width=\"{width}\" height=\"{height}\" xlink:href=\"../{}\" />\n</svg>\n</div>",
        file.path
    )
}

struct PackageDocument<'a> {
    version: Version,
    metadata: &'a Metadata,
    timestamp: &'a str,
    stylesheets: &'a [String],
    pages: &'a [(String, String)],
    media: &'a [MediaFile],
    cover: Option<usize>,
    fonts: &'a [(String, Vec<u8>)],
    contents_title: &'a str,
    contents_in_spine: bool,
    has_title: bool,
}

impl PackageDocument<'_> {
    fn node(&self) -> Node {
        let mut attributes = vec![
            (
                "version",
                match self.version {
                    Version::Epub2 => "2.0",
                    Version::Epub3 => "3.0",
                },
            ),
            ("xmlns", "http://www.idpf.org/2007/opf"),
        ];
        if self.version == Version::Epub3 {
            attributes.push(("xml:lang", &self.metadata.language));
        }
        attributes.push(("unique-identifier", "epub-id-1"));
        if self.version == Version::Epub3 {
            attributes.push((
                "prefix",
                "ibooks: http://vocabulary.itunes.apple.com/rdf/ibooks/vocabulary-extensions-1.0/",
            ));
        }
        let cover_id = self.cover.map(|index| item_id(&self.media[index].path));
        let reference = |kind: &str, title: &str, href: &str| {
            element(
                "reference",
                &[("type", kind), ("title", title), ("href", href)],
                Vec::new(),
            )
        };
        let mut guide = vec![reference("toc", self.contents_title, "nav.xhtml")];
        if self.cover.is_some() {
            guide.push(reference("cover", "Cover", "text/cover.xhtml"));
        }
        element(
            "package",
            &attributes,
            vec![
                self.metadata
                    .element(self.version, self.timestamp, cover_id.as_deref()),
                element("manifest", &[], self.manifest()),
                self.spine(),
                element("guide", &[], guide),
            ],
        )
    }

    fn manifest(&self) -> Vec<Node> {
        let item = |id: &str, href: &str, media_type: &str, properties: &str| {
            let mut attributes = vec![("id", id), ("href", href), ("media-type", media_type)];
            if self.version == Version::Epub3 && !properties.is_empty() {
                attributes.push(("properties", properties));
            }
            element("item", &attributes, Vec::new())
        };
        let mut items = vec![
            item("ncx", "toc.ncx", "application/x-dtbncx+xml", ""),
            item("nav", "nav.xhtml", XHTML, "nav"),
        ];
        for (index, path) in self.stylesheets.iter().enumerate() {
            items.push(item(
                &format!("stylesheet{}", index + 1),
                path,
                "text/css",
                "",
            ));
        }
        for (name, page) in self.pages {
            let properties = [("<math", "mathml"), ("<svg", "svg")]
                .into_iter()
                .filter(|(tag, _)| page.contains(tag))
                .map(|(_, property)| property)
                .collect::<Vec<_>>()
                .join(" ");
            items.push(item(
                &item_id(name),
                &format!("text/{name}"),
                XHTML,
                &properties,
            ));
        }
        for (index, file) in self.media.iter().enumerate().rev() {
            let id = item_id(&file.path);
            let media_type = file
                .media_type
                .as_deref()
                .unwrap_or("application/octet-stream");
            if self.version == Version::Epub3 && self.cover == Some(index) {
                items.push(element(
                    "item",
                    &[
                        ("properties", "cover-image"),
                        ("id", &id),
                        ("href", &file.path),
                        ("media-type", media_type),
                    ],
                    Vec::new(),
                ));
            } else {
                items.push(item(&id, &file.path, media_type, ""));
            }
        }
        for (name, _) in self.fonts {
            items.push(item(
                &item_id(name),
                &format!("fonts/{name}"),
                mime::from_path(name).unwrap_or("application/octet-stream"),
                "",
            ));
        }
        items
    }

    fn spine(&self) -> Node {
        let mut attributes = vec![("toc", "ncx")];
        if self.version == Version::Epub3
            && let Some(direction) = self.metadata.page_direction
        {
            attributes.push(("page-progression-direction", direction));
        }
        let mut references = Vec::new();
        let mut contents = self
            .contents_in_spine
            .then(|| element("itemref", &[("idref", "nav")], Vec::new()));
        for (name, _) in self.pages {
            let id = item_id(name);
            if name == "title_page.xhtml" {
                let linear = if self.has_title { "yes" } else { "no" };
                references.push(element(
                    "itemref",
                    &[("idref", &id), ("linear", linear)],
                    Vec::new(),
                ));
                references.extend(contents.take());
                continue;
            }
            if name != "cover.xhtml" {
                references.extend(contents.take());
            }
            references.push(element("itemref", &[("idref", &id)], Vec::new()));
        }
        element("spine", &attributes, references)
    }
}

struct PackageFiles {
    directory: String,
    members: BTreeMap<String, Vec<u8>>,
}

impl PackageFiles {
    fn new(directory: &str) -> Self {
        let mut members = BTreeMap::new();
        let directory = if directory.is_empty() {
            String::new()
        } else {
            format!("{directory}/")
        };
        let package_document = format!("{directory}content.opf");
        let container = element(
            "container",
            &[("version", "1.0"), ("xmlns", CONTAINER_NAMESPACE)],
            vec![element(
                "rootfiles",
                &[],
                vec![element(
                    "rootfile",
                    &[
                        ("full-path", &package_document),
                        ("media-type", "application/oebps-package+xml"),
                    ],
                    Vec::new(),
                )],
            )],
        );
        members.insert(
            "META-INF/container.xml".into(),
            container.document().into_bytes(),
        );
        let options = element(
            "display_options",
            &[],
            vec![element(
                "platform",
                &[("name", "*")],
                vec![super::xml::text_element(
                    "option",
                    &[("name", "specified-fonts")],
                    "true",
                )],
            )],
        );
        members.insert(
            "META-INF/com.apple.ibooks.display-options.xml".into(),
            options.document().into_bytes(),
        );
        Self { directory, members }
    }

    fn add(&mut self, path: &str, bytes: impl Into<Vec<u8>>) {
        self.members
            .insert(format!("{}{path}", self.directory), bytes.into());
    }

    fn write(&self) -> Result<Vec<u8>, crate::package::PackageError> {
        write_deterministic_with_first_stored("mimetype", b"application/epub+zip", &self.members)
    }
}
