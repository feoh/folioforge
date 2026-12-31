//! Writer for EPUB 2 and EPUB 3 packages.

use super::{
    chapters::{self, FileIndex},
    media::{Media, MediaFile},
    metadata::{Metadata, Version},
    navigation::{Contents, landmarks},
    page::PageStyle,
    walk,
    xml::{Node, element},
};
use crate::{
    html::{
        RepeatedAttributes,
        flow::{Flow, FlowBuilder, Source},
    },
    image_size::ImageSize,
    package::write_deterministic_with_first_stored,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, SyntaxHighlighting, Writer},
    template::{TemplateOptions, TemplateValue},
    writer::WrapMode,
};
use folio_core::{
    model::{Block, Document, Inline, MetaValue},
    resource::{ConversionContext, ResolvedResource},
};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::{
    collections::BTreeMap,
    fmt::Write,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const DEFAULT_STYLESHEET: &str = include_str!("../../reference/epub.css");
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
            stylesheets.push(DEFAULT_STYLESHEET.into());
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
        self.write_owned(document.clone(), options, context, sink)
    }

    fn write_owned(
        &self,
        mut document: Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if let SyntaxHighlighting::Style(style) = &options.syntax_highlighting
            && !crate::highlight::is_supported_style(style)
        {
            return Err(self.fail(format!("unsupported syntax-highlighting style {style:?}")));
        }
        add_metadata_options(&mut document, options);
        let timestamp = crate::opendocument::utc_timestamp(source_seconds());
        let mut metadata = Metadata::from_document(&document);
        if let Some(elements) = &options.book.metadata {
            metadata
                .merge_elements(elements, context.validation_limits())
                .map_err(|message| self.fail(format!("invalid EPUB metadata: {message}")))?;
        }
        let identifier = if metadata.has_identifier() {
            String::new()
        } else {
            random_identifier(&document)
        };
        if metadata.language.is_empty()
            && let Some(TemplateValue::Text(language)) = options.template.variables.value("lang")
        {
            metadata.language = language.render(None);
        }
        let language = environment_language(context.is_sandboxed());
        metadata.complete(identifier, language, &timestamp);
        let stylesheets = self.stylesheets(&metadata, options, context)?;
        crate::html::warn_about_math(&document, true, options, context);

        let mut blocks = std::mem::take(&mut document.blocks);
        // From here on the document has no metadata; `front` gets it below.
        let mut fields = std::mem::take(&mut document.metadata);
        let document = &document;
        let mut media = Media::new(document, context, self.format);
        // This looks at attributes that HTML 4 does not have. The title becomes
        // a heading later, so that its images are only looked for once.
        media.collect(&mut fields, &mut blocks)?;
        let title = match fields.get("title") {
            Some(MetaValue::Inlines(title)) => title.clone(),
            Some(value) => first_title(value),
            None => Vec::new(),
        };
        let plain_title = Some(crate::xml_doc::text_of(&title)).filter(|title| !title.is_empty());
        let title_inlines = without_notes(&title);
        chapters::add_first_heading(&mut blocks, title);
        chapters::identify_sections(&mut blocks, options);
        let cover = match (&options.book.cover_image, &metadata.cover_image) {
            (Some((name, bytes)), _) => Some((name.clone(), media.add(name, bytes)?)),
            (None, Some(url)) => media.new_file(url)?.map(|index| (url.clone(), index)),
            (None, None) => None,
        };
        let files = media.files;
        for name in &options.book.missing_fonts {
            context.warn_of_mistake(format!(
                "Could not fetch resource {name}: glob did not match any font files"
            ));
        }

        let mut builder = FlowBuilder::new(i64::MAX);
        // Pandoc ignores number offsets in books.
        if options.number_sections {
            let shallowest = crate::passes::shallowest_heading(&blocks);
            builder = builder.number_from(&[], shallowest);
        }
        let flows = builder
            .build(blocks.iter().map(Source::Block))
            .map_err(|message| self.fail(message))?;
        let entries = crate::html::contents::outline(&flows);
        let split_level = options.book.split_level.unwrap_or(1);
        let chapters = chapters::split(flows, split_level);
        let names = (1..=chapters.len())
            .map(|number| format!("ch{number:03}.xhtml"))
            .collect::<Vec<_>>();
        let texts = chapters.iter().map(Vec::as_slice);
        let index = FileIndex::new(texts.zip(names.iter().map(String::as_str)));
        let in_metadata = FileIndex::of_metadata(&fields);

        let stylesheet_paths = (1..=stylesheets.len())
            .map(|number| format!("styles/stylesheet{number}.css"))
            .collect::<Vec<_>>();
        let page_options = FormatOptions {
            template: TemplateOptions {
                metadata: Vec::new(),
                ..options.template.clone()
            },
            // Pages are not wrapped, but runs of spaces still become one.
            wrap: WrapMode::Auto,
            ..options.clone()
        };
        // Pandoc names an untitled book after its input file in some places.
        let source_name = source_name(context);
        let repeated = RepeatedAttributes::default();
        let style = PageStyle {
            version: self.version,
            language: &metadata.language,
            stylesheets: &stylesheet_paths,
            options: &page_options,
            repeated: &repeated,
            template: options
                .template
                .load(self.format)
                .map_err(|error| self.fail(error))?,
            places: &index.places,
            in_metadata: &in_metadata,
            source_name: &source_name,
        };
        let title = plain_title
            .as_deref()
            .or_else(|| metadata.title())
            .unwrap_or("UNTITLED");
        let mut package = PackageFiles::new(options.book.directory.as_deref().unwrap_or("EPUB"));
        let mut pages = Vec::new();

        // Characters that XML forbids are not a title, nor is the line feed
        // that the template drops.
        let page_title = Some(crate::xml_doc::escape(title))
            .filter(|title| !matches!(title.as_str(), "" | "\n"))
            .unwrap_or_else(|| crate::xml_doc::escape(&source_name));
        let mut front = Document::empty();
        front.metadata = fields;
        if let Some((_, file)) = &cover {
            let mut page = style.page(&front, "../", "cover.xhtml")?;
            let file = &files[*file];
            let (width, height) = ImageSize::read(&file.asset.bytes)
                .map_or((100.0, 100.0), |size| (size.width, size.height));
            page.set("coverpage", true);
            page.set("pagetitle", page_title.as_str());
            page.set("cover-image", file.path.trim_start_matches("media/"));
            page.set("cover-image-width", width.to_string());
            page.set("cover-image-height", height.to_string());
            pages.push(("cover.xhtml".to_owned(), style.finish_front(page)?));
        }
        let has_title_page = !options.book.omit_title_page;
        // Pandoc renders this page also for a book without it, and warns of what is
        // wrong in the metadata.
        let mut page = style.page(&front, "../", "title_page.xhtml")?;
        if has_title_page {
            page.set("titlepage", true);
            page.set("pagetitle", page_title.as_str());
            page.set("body-type", "frontmatter");
            pages.push(("title_page.xhtml".to_owned(), style.finish_front(page)?));
        }
        for (chapter, name) in chapters.iter().zip(&names) {
            let heading = match chapter.first() {
                Some(Flow::Section(section)) if section.heading.level <= split_level => {
                    without_notes(section.heading.title)
                }
                _ => Vec::new(),
            };
            let mut page = style.titled_page(heading, "../", name)?;
            page.set("pagetitle", name.as_str());
            page.set("body-type", "bodymatter");
            let page = style.finish_chapter(page, chapter)?;
            pages.push((name.clone(), page));
        }

        let contents_title = front
            .metadata
            .get("toc-title")
            .map_or_else(|| title.to_owned(), super::metadata::plain_text);
        let contents = Contents {
            entries: &entries,
            depth: i64::try_from(options.toc_depth).unwrap_or(i64::MAX),
            files: &index,
            identifier_prefix: &options.identifier_prefix,
        };
        let marks = landmarks(has_title_page, options.table_of_contents, cover.is_some());
        let navigation = contents.navigation(&style, &contents_title, &marks);
        let mut page = style.titled_page(title_inlines, "", "nav.xhtml")?;
        page.set("body-type", "frontmatter");
        let navigation = style.finish_navigation(page, &navigation)?;
        repeated.warn(context);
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
            has_title: front.metadata.contains_key("title"),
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

fn without_notes(inlines: &[Inline]) -> Vec<Inline> {
    struct Notes;
    impl walk::Rewrite for Notes {
        fn inline(&mut self, inline: &mut Inline) {
            if matches!(inline, Inline::Note(_)) {
                *inline = Inline::Str(String::new());
            }
        }
    }
    let mut blocks = vec![Block::Plain(inlines.to_vec())];
    walk::blocks(&mut blocks, &mut Notes);
    match blocks.pop() {
        Some(Block::Plain(inlines)) => inlines,
        _ => Vec::new(),
    }
}

/// Add the metadata set on the command line.
pub(super) fn add_metadata_options(document: &mut Document, options: &FormatOptions) {
    for (name, value) in &options.template.metadata {
        document.metadata.insert(name.clone(), value.clone());
    }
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
        MetaValue::Blocks(blocks) => match blocks.as_slice() {
            [Block::Plain(inlines) | Block::Para(inlines)] => inlines.clone(),
            _ => Vec::new(),
        },
        MetaValue::String(text) => vec![folio_core::model::Inline::Str(text.clone())],
        MetaValue::Bool(_) => Vec::new(),
    }
}

/// The input file without its extension, or `-` when there is none.
pub(crate) fn source_name(context: &ConversionContext) -> String {
    let name = Path::new(context.source().unwrap_or("-")).file_stem();
    name.unwrap_or_default().to_string_lossy().into_owned()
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
    struct Hashed(Sha256);
    impl std::fmt::Write for Hashed {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.update(text);
            Ok(())
        }
    }
    let mut hash = Hashed(Sha256::new());
    // Hashing the text piece by piece cannot fail.
    let _ = write!(hash, "{:?}{:?}", document.metadata, document.blocks);
    let Hashed(mut hash) = hash;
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
fn environment_language(sandboxed: bool) -> String {
    std::env::var("LANG")
        .ok()
        .filter(|_| !sandboxed)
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
                folio_core::media_types::of_path(name)
                    .as_deref()
                    .unwrap_or("application/octet-stream"),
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
