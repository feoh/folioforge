//! Writer for HTML divided into linked pages.

use super::{
    chapters::{self, FileIndex},
    reader::unescape_uri,
    writer::{add_metadata_options, first_title},
};
use crate::{
    html::{
        HtmlWriter, RepeatedAttributes,
        book::{Book, BookNotes, LinkTargets, Place},
        contents::{self, Entry},
        flow::{Flow, FlowBuilder, Source, flatten},
        markup::{Markup, escape_text},
        page::define_variables,
        render::{Renderer, is_registered_uri, is_uri_reference},
    },
    layout::{Doc, blocks::wrap_columns, text},
    package::write_deterministic_with,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, SyntaxHighlighting, Writer},
    template::{self, Template, TemplateContext, TemplateValue},
    xml_doc::{text_of, walk_blocks},
};
use folio_core::{
    model::{Block, Document, Inline, MetaValue},
    resource::{ConversionContext, ResolvedResource, validate_media_name},
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{BTreeMap, HashMap},
};

const FORMAT: &str = "chunkedhtml";
const INDEX: &str = "index.html";
const DEFAULT_PATH: &str = "%s-%i.html";

pub struct ChunkedHtmlWriter;

fn fail(message: impl ToString) -> FormatError {
    FormatError::new(FORMAT, message.to_string())
}

/// A page and what links to it show.
struct Page {
    file: String,
    title: Vec<Inline>,
    level: i64,
    has_heading: bool,
    /// Position of the page above this one, if that is not the index.
    up: Option<usize>,
}

/// What a file of the archive holds.
enum Member {
    Bytes(Vec<u8>),
    /// The page at this position.
    Page(usize),
}

impl Writer for ChunkedHtmlWriter {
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
            return Err(fail(format!(
                "unsupported syntax-highlighting style {style:?}"
            )));
        }
        add_metadata_options(&mut document, options);
        crate::html::warn_about_math(&document, true, options, context);
        let images = image_urls(&document);
        let has_math = has_math(&document.blocks);
        chapters::identify_inner_sections_first(&mut document.blocks);
        let title = document
            .metadata
            .get("title")
            .filter(|title| !matches!(title, MetaValue::List(_) | MetaValue::Map(_)))
            .map(first_title)
            .unwrap_or_default();

        // The pages start at level 1, whatever the document starts with.
        let shallowest = shallowest_heading(&document.blocks);
        let shift = shallowest.map_or(0, |shallowest| 1_i64.saturating_sub(shallowest));
        shift_headings(&mut document.blocks, shift);
        let document = &document;
        let shallowest = shallowest.map(|_| 1);
        let flows = sections(document, shallowest)?;
        let entries = contents::outline(&flows);
        let split_level = options.book.split_level.unwrap_or(1);
        let mut chunks = chapters::split(flows, split_level);
        let pages = pages(&chunks, &title, options, split_level)?;
        let texts = chunks.iter().map(Vec::as_slice);
        let index = FileIndex::new(texts.zip(pages.iter().map(|page| page.file.as_str())));

        // The archive does not take the pages in their order.
        let on_index = RepeatedAttributes::default();
        let on_pages: Vec<RepeatedAttributes> = pages
            .iter()
            .map(|_| RepeatedAttributes::default())
            .collect();
        let site = Site::new(document, has_math, &index, options, context)?;
        // Every page can show the contents, but only the index does by itself.
        let is_custom = options.template.template.is_some();
        let in_titles = RepeatedAttributes::default();
        let contents = (options.table_of_contents || is_custom).then(|| {
            let contents = site.contents(&entries, &in_titles);
            contents.into_doc(options.wrap)
        });
        let (mut renderer, variables) = site.begin(&title, INDEX, &on_index)?;
        let mut body = Markup::default();
        renderer.append_footnotes(&mut body);
        let index_page = PageParts {
            file: INDEX,
            body,
            contents: contents.as_ref(),
            is_index: true,
            next: pages.first().map(link),
            ..PageParts::default()
        };
        let index_page = site.page(&renderer, variables, index_page)?;
        let map = json!({
            "section": {
                "id": "", "level": "0", "number": null, "path": INDEX, "title": site_map_title(&title),
            },
            "subsections": site_map(&entries, &index, &options.identifier_prefix),
        });
        drop(entries);
        let mut members = BTreeMap::from([(INDEX.to_owned(), Member::Bytes(index_page.into()))]);
        for (position, page) in pages.iter().enumerate() {
            // Of pages with one name, Pandoc keeps the first. It also keeps the
            // top page before one named like it, which has more to lose.
            if !matches!(members.get(&page.file), Some(Member::Page(_))) {
                members.insert(page.file.clone(), Member::Page(position));
            }
        }
        let map = map.to_string().into_bytes();
        members.insert("sitemap.json".into(), Member::Bytes(map));
        add_images(document, &images, context, &mut members)?;

        let page_body = |position: usize, chunk: Vec<Flow<'_>>| {
            let page_entries = options.table_of_contents.then(|| contents::outline(&chunk));
            let chunk = if options.section_divs {
                chunk
            } else {
                flatten(chunk)
            };
            let page = &pages[position];
            let heading = if page.has_heading {
                &page.title
            } else {
                &title
            };
            let repeated = &on_pages[position];
            let (mut renderer, variables) = site.begin(heading, &page.file, repeated)?;
            renderer.link_targets = Some(site.link_targets(&page.file));
            renderer.book = Some(Book {
                notes: BookNotes::Web,
                hides_section_numbers: !options.number_sections,
            });
            let mut out = Markup::default();
            let ((), in_body) = repeated.during(|| {
                renderer.flows(&chunk, &mut out);
                renderer.append_footnotes(&mut out);
            });
            // Pandoc makes the contents of each page before its text, but no
            // page has them. They repeat only what a heading in the text does.
            if let Some(entries) = page_entries.filter(|_| !in_body.is_empty()) {
                site.contents(&entries, repeated);
                repeated.move_to_end(in_body);
            }
            Ok::<_, FormatError>((renderer, variables, out))
        };
        let home = (INDEX, title.as_slice());
        // There can be a page for every heading, so each is only made when the
        // archive takes it.
        let archive = write_deterministic_with(&members, fail, |member| {
            let position = match member {
                Member::Bytes(bytes) => return Ok(Cow::Borrowed(bytes.as_slice())),
                Member::Page(position) => *position,
            };
            let page = &pages[position];
            let chunk = std::mem::take(&mut chunks[position]);
            let (renderer, variables, out) = page_body(position, chunk)?;
            let previous = position.checked_sub(1).map(|before| &pages[before]);
            let html = site.page(
                &renderer,
                variables,
                PageParts {
                    file: &page.file,
                    body: out,
                    contents: contents.as_ref().filter(|_| is_custom),
                    is_index: false,
                    up: Some(page.up.map_or(home, |up| link(&pages[up]))),
                    top: Some(home),
                    previous: Some(previous.map_or(home, link)),
                    next: pages.get(position + 1).map(link),
                },
            )?;
            Ok(Cow::Owned(html.into_bytes()))
        })?;
        // A page whose file another one took is not in the archive, but
        // Pandoc warns of what it repeats all the same.
        for (position, page) in pages.iter().enumerate() {
            let is_kept = matches!(
                members.get(&page.file),
                Some(Member::Page(kept)) if *kept == position
            );
            if !is_kept {
                page_body(position, std::mem::take(&mut chunks[position]))?;
            }
        }
        // Every page was made by now, so if none repeats an attribute or left
        // out a role, the whole text has nothing to warn of either. Only the
        // field pagetitle is not on the pages, which have titles of their own.
        if document.metadata.contains_key("pagetitle")
            || on_index.has_any()
            || on_pages.iter().any(RepeatedAttributes::has_any)
        {
            repeated_in_whole_text(document, options, shallowest, shift)?.warn(context);
        }
        on_index.warn(context);
        for repeated in on_pages {
            repeated.warn(context);
        }
        sink.write_main(&archive).map_err(fail)
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
}

/// The numbered sections of the document.
fn sections(document: &Document, shallowest: Option<i64>) -> Result<Vec<Flow<'_>>, FormatError> {
    FlowBuilder::new(i64::MAX)
        .number_from(&[], shallowest)
        .build(document.blocks.iter().map(Source::Block))
        .map_err(fail)
}

/// What the document repeats as one page of HTML. Pandoc makes that page and
/// its contents before the others, only to warn of it once more. The levels of
/// the headings were changed by `shift`.
fn repeated_in_whole_text(
    document: &Document,
    options: &FormatOptions,
    shallowest: Option<i64>,
    shift: i64,
) -> Result<RepeatedAttributes, FormatError> {
    const PAGE: &str = "html5";
    let repeated = RepeatedAttributes::default();
    let mut renderer = Renderer::new(PAGE, true, None, options, &repeated);
    let entries = contents::outline(&sections(document, shallowest)?);
    contents::render(&mut renderer, &entries);
    template::metadata_context(document, options, &mut renderer)?;
    if options.table_of_contents {
        // These go as deep as the levels that the headings had before, and
        // only the option numbers the headings.
        let depth = i64::try_from(options.toc_depth).unwrap_or(i64::MAX);
        let options = FormatOptions {
            toc_depth: usize::try_from(depth.saturating_add(shift)).unwrap_or(0),
            ..options.clone()
        };
        let mut renderer = Renderer::new(PAGE, true, None, &options, &repeated);
        if options.number_sections {
            contents::render(&mut renderer, &entries);
        } else {
            let flows = FlowBuilder::new(i64::MAX)
                .build(document.blocks.iter().map(Source::Block))
                .map_err(fail)?;
            contents::render(&mut renderer, &contents::outline(&flows));
        }
    }
    contents::render(&mut renderer, &entries);
    HtmlWriter::new(PAGE).body(document, options, &mut renderer, false)?;
    Ok(repeated)
}

/// Name the pages. A page without a heading takes the name of the document.
fn pages(
    chunks: &[Vec<Flow<'_>>],
    title: &[Inline],
    options: &FormatOptions,
    split_level: i64,
) -> Result<Vec<Page>, FormatError> {
    let template = options
        .book
        .chunk_template
        .as_deref()
        .unwrap_or(DEFAULT_PATH);
    let mut pages: Vec<Page> = Vec::with_capacity(chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
        let position = index + 1;
        let mut page = if let Some(Flow::Section(section)) = chunk.first()
            && section.heading.level <= split_level
        {
            Page {
                file: chunk_file(
                    template,
                    position,
                    section.file_number().unwrap_or_default(),
                    &text_of(section.heading.title),
                    section.identifier(),
                ),
                title: section.heading.title.to_vec(),
                level: section.heading.level,
                has_heading: true,
                up: None,
            }
        } else {
            let identifier = format!("{}-{position}", chapters::title_identifier(title));
            Page {
                file: chunk_file(template, position, "0", &text_of(title), &identifier),
                title: title.to_vec(),
                level: 0,
                has_heading: false,
                up: None,
            }
        };
        if !is_usable_name(&page.file) {
            return Err(fail(format!("page name {:?} is not usable", page.file)));
        }
        // Like Pandoc, only compare a page with the one before it.
        if let Some(before) = pages.last() {
            page.up = match page.level.cmp(&before.level) {
                Ordering::Greater => Some(index - 1),
                Ordering::Equal => before.up,
                Ordering::Less => None,
            };
        }
        pages.push(page);
    }
    Ok(pages)
}

/// Whether a file with this name stays in the directory of the pages.
fn is_usable_name(name: &str) -> bool {
    let is_drive =
        name.as_bytes().get(1) == Some(&b':') && name.as_bytes()[0].is_ascii_alphabetic();
    !(name.is_empty() || is_drive || matches!(name, "." | "..") || name.contains('\0'))
}

/// Fill in a file name pattern. Slashes would make directories.
fn chunk_file(
    template: &str,
    position: usize,
    number: &str,
    heading: &str,
    identifier: &str,
) -> String {
    let mut file = String::new();
    let mut characters = template.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            file.push(character);
            continue;
        }
        match characters.next() {
            Some('s') => file.push_str(number),
            Some('h') => file.push_str(heading),
            Some('i') => file.push_str(identifier),
            Some('n') => file.push_str(&format!("{position:03}")),
            Some(other) => file.extend(['%', other]),
            None => file.push('%'),
        }
    }
    file.retain(|character| !matches!(character, '/' | '\\'));
    file
}

/// The text of a title, laid out by itself: of the line feeds at its end one
/// goes, but not the only one.
fn site_map_title(title: &[Inline]) -> String {
    text(&text_of(title)).render(None)
}

fn site_map(entries: &[Entry], index: &FileIndex, prefix: &str) -> Vec<Value> {
    entries
        .iter()
        .map(|entry| {
            json!({
                "section": {
                    "id": entry.identifier,
                    "level": entry.level.to_string(),
                    "number": entry.number,
                    "path": format!("{}#{prefix}{}", index.entry_file(entry), entry.identifier),
                    "title": site_map_title(&entry.title),
                },
                "subsections": site_map(&entry.children, index, prefix),
            })
        })
        .collect()
}

fn image_urls(document: &Document) -> Vec<String> {
    let mut urls = Vec::new();
    crate::xml_doc::visit_images(&document.blocks, &mut |target| {
        urls.push(target.url.clone());
    });
    for value in document.metadata.values() {
        metadata_image_urls(value, &mut urls);
    }
    urls
}

fn metadata_image_urls(value: &MetaValue, urls: &mut Vec<String>) {
    match value {
        MetaValue::Map(entries) => {
            for value in entries.values() {
                metadata_image_urls(value, urls);
            }
        }
        MetaValue::List(values) => {
            for value in values {
                metadata_image_urls(value, urls);
            }
        }
        MetaValue::Blocks(blocks) => {
            crate::xml_doc::visit_images(blocks, &mut |target| {
                urls.push(target.url.clone());
            });
        }
        MetaValue::Inlines(inlines) => {
            let blocks = [Block::Plain(inlines.clone())];
            crate::xml_doc::visit_images(&blocks, &mut |target| {
                urls.push(target.url.clone());
            });
        }
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

fn has_math(blocks: &[Block]) -> bool {
    let mut found = false;
    walk_blocks(blocks, &mut |_| {}, &mut |inline| {
        found |= matches!(inline, Inline::Math(..));
    });
    found
}

/// Copy the local images that the pages show. Those outside the document's
/// directory get a name made from their content.
fn add_images(
    document: &Document,
    urls: &[String],
    context: &mut ConversionContext,
    members: &mut BTreeMap<String, Member>,
) -> Result<(), FormatError> {
    for url in urls {
        if url.is_empty() {
            return Err(FormatError::missing_resource(FORMAT, "."));
        }
        let address = Address::of(url);
        if url.starts_with("data:") || address == Address::Known {
            continue;
        }
        // Files outside the output directory stay where they are. Escaped
        // addresses of such files are for the context to refuse.
        if url.starts_with('/') || url.split(['/', '\\', ':']).any(|part| part == "..") {
            continue;
        }
        // Pandoc takes two dots in a name for the parent directory, too, so
        // such a file may be missing.
        let may_be_missing = url.contains("..");
        let path = unescape_uri(url);
        let stored = document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == *url || reference.logical_path == path)
            .and_then(|reference| document.media.get(&reference.digest))
            .cloned();
        let asset = match stored {
            Some(asset) => asset,
            None if address == Address::Unknown && may_be_missing => continue,
            None if address == Address::Unknown => {
                return Err(FormatError::missing_resource(FORMAT, url));
            }
            None => match context.resolve(url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => asset,
                // No valid URI, so Pandoc looks for a file of that name.
                Ok(ResolvedResource::Remote(_)) if may_be_missing => continue,
                Ok(ResolvedResource::Remote(_)) => {
                    return Err(FormatError {
                        resource_missing: true,
                        ..fail(format!("file '{url}' not found in resource path"))
                    });
                }
                Err(error) if error.code == folio_core::model::DiagnosticCode::ResourceNotFound => {
                    if may_be_missing {
                        continue;
                    }
                    let name = match path.strip_prefix("file:") {
                        Some(name) => name.replace('\\', "/"),
                        None => path,
                    };
                    return Err(FormatError::missing_resource(FORMAT, &name));
                }
                Err(error) if error.code == folio_core::model::DiagnosticCode::ResourceDenied => {
                    context.warn(
                        error.code,
                        format!("could not fetch resource {url}: {}", error.message),
                        None,
                    );
                    continue;
                }
                Err(error) => return Err(fail(format!("cannot read {url:?}: {error}"))),
            },
        };
        let relative = path.trim_start_matches("./");
        // A colon may be part of a name, but not after the letter of a drive.
        let has_drive = relative.as_bytes().get(1) == Some(&b':')
            && relative.starts_with(|first: char| first.is_ascii_alphabetic());
        let name = if validate_media_name(&relative.replace(':', "_")).is_ok()
            && !has_drive
            && !url.contains('%')
        {
            relative.replace('\\', "/")
        } else {
            let digest = Sha1::digest(&asset.bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let suffix = path
                .rsplit(['/', '\\', ':'])
                .next()
                .and_then(|name| name.rsplit_once('.'))
                .map(|(_, suffix)| format!(".{suffix}"))
                .unwrap_or_default();
            format!("{digest}{suffix}")
        };
        members
            .entry(name)
            .or_insert_with(|| Member::Bytes(asset.bytes.to_vec()));
    }
    // Media that the document contains goes along even if no page shows it.
    for reference in &document.media_references {
        let name = reference.logical_path.trim_start_matches("./");
        // Images that are part of their address have a made-up name.
        let is_data = name.starts_with("data-") && !name.contains('.');
        if let Some(asset) = document.media.get(&reference.digest)
            && !is_data
            && validate_media_name(name).is_ok()
        {
            members
                .entry(name.to_owned())
                .or_insert_with(|| Member::Bytes(asset.bytes.to_vec()));
        }
    }
    Ok(())
}

/// What Pandoc takes the address of an image for.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Address {
    /// A valid URI with a registered scheme. It stays as it is.
    Known,
    /// Another URI, which Pandoc tries to fetch and fails.
    Unknown,
    /// The name of a file.
    File,
}

impl Address {
    fn of(url: &str) -> Self {
        let Some((scheme, _)) = url.split_once(':') else {
            return Self::File;
        };
        if is_registered_uri(url) {
            return Self::Known;
        }
        // Pandoc escapes these before it looks at the address again. One
        // letter is a drive, not a scheme.
        let escaped = url
            .replace(|ch: char| !ch.is_ascii(), "-")
            .replace([' ', '<', '>', '|', '"', '{', '}', '^', '`', '\\'], "-");
        if scheme.len() > 1
            && !scheme.eq_ignore_ascii_case("file")
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
            && is_uri_reference(&escaped)
        {
            return Self::Unknown;
        }
        Self::File
    }
}

type Link<'a> = (&'a str, &'a [Inline]);

fn link(page: &Page) -> Link<'_> {
    (&page.file, &page.title)
}

#[derive(Default)]
struct PageParts<'a> {
    file: &'a str,
    body: Markup,
    contents: Option<&'a Doc>,
    is_index: bool,
    up: Option<Link<'a>>,
    top: Option<Link<'a>>,
    previous: Option<Link<'a>>,
    next: Option<Link<'a>>,
}

/// What all pages have in common.
struct Site<'a> {
    document: &'a Document,
    index: &'a FileIndex,
    /// The identifiers in the metadata, which the first page shows.
    in_metadata: HashMap<String, Place>,
    options: &'a FormatOptions,
    template: Template,
    has_math: bool,
    source_name: String,
}

impl<'a> Site<'a> {
    fn new(
        document: &'a Document,
        has_math: bool,
        index: &'a FileIndex,
        options: &'a FormatOptions,
        context: &ConversionContext,
    ) -> Result<Self, FormatError> {
        Ok(Self {
            document,
            index,
            in_metadata: FileIndex::of_metadata(&document.metadata),
            options,
            template: options.template.load(FORMAT).map_err(fail)?,
            has_math,
            source_name: super::writer::source_name(context),
        })
    }

    /// The targets of links in the text of a page.
    fn link_targets<'r>(&'r self, page: &'r str) -> LinkTargets<'r> {
        LinkTargets {
            places: &self.index.places,
            nearby: None,
            page,
            names_page: true,
        }
    }

    /// Start a page with the metadata, whose notes come first. The name of the
    /// page is part of it.
    fn begin<'r>(
        &'r self,
        title: &[Inline],
        file: &'r str,
        repeated: &'r RepeatedAttributes,
    ) -> Result<(Renderer<'r>, TemplateContext), FormatError>
    where
        'a: 'r,
    {
        let mut renderer = Renderer::new(FORMAT, true, None, self.options, repeated);
        renderer.link_targets = Some(LinkTargets {
            nearby: Some(&self.in_metadata),
            names_page: false,
            ..self.link_targets(file)
        });
        let title = text_of(title);
        let mut page = Document::empty();
        page.metadata.clone_from(&self.document.metadata);
        page.metadata.insert(
            "pagetitle".into(),
            MetaValue::Inlines(template::words(&title)),
        );
        let mut variables = template::context(&page, self.options, &mut renderer)?;
        if title.trim().is_empty() && !self.options.template.variables.is_set("pagetitle") {
            variables.insert("pagetitle", escape_text(&self.source_name));
        }
        // The scripts are the same on every page.
        renderer.has_math |= self.has_math;
        Ok((renderer, variables))
    }

    /// The title of a linked page, as `page` shows it. Its notes come along, as
    /// in Pandoc, and its lines are broken before it is put in place.
    fn link_title(&self, title: &[Inline], page: &str) -> Doc {
        let nearby = FileIndex::of_title(title);
        // What is wrong in it was reported where the title stands.
        let repeated = RepeatedAttributes::default();
        let mut renderer = Renderer::new(FORMAT, true, None, self.options, &repeated);
        renderer.link_targets = Some(LinkTargets {
            nearby: Some(&nearby),
            names_page: false,
            ..self.link_targets(page)
        });
        let mut out = Markup::default();
        renderer.inlines(title, &mut out);
        renderer.append_footnotes(&mut out);
        let title = out.render_with_last_line_feeds(self.options.wrap, self.options.columns);
        let title = text(&title).render(None);
        // The template drops one line end in front of the text, but not two.
        match title.strip_prefix('\n') {
            Some(rest) if !rest.starts_with('\n') => text(rest),
            _ => text(&title),
        }
    }

    fn contents(&self, outline: &[Entry], repeated: &RepeatedAttributes) -> Markup {
        let mut renderer = Renderer::new(FORMAT, true, None, self.options, repeated);
        renderer.book = Some(Book {
            notes: BookNotes::Web,
            hides_section_numbers: false,
        });
        renderer.link_targets = Some(LinkTargets {
            places: &self.index.sections,
            nearby: None,
            page: "",
            names_page: true,
        });
        contents::render(&mut renderer, outline).unwrap_or_else(|| {
            // Pandoc takes a list without items for a task list.
            let mut out = Markup::default();
            out.raw("<ul class=\"task-list\">\n</ul>");
            out
        })
    }

    fn page(
        &self,
        renderer: &Renderer<'_>,
        mut variables: TemplateContext,
        parts: PageParts<'_>,
    ) -> Result<String, FormatError> {
        for (name, link) in [
            ("up", parts.up),
            ("top", parts.top),
            ("previous", parts.previous),
            ("next", parts.next),
        ] {
            if let Some((url, title)) = link {
                let fields = [
                    ("url".to_owned(), escape_url(url).into()),
                    (
                        "title".to_owned(),
                        self.link_title(title, parts.file).into(),
                    ),
                ];
                variables.insert(name, TemplateValue::Map(fields.into_iter().collect()));
            }
        }
        if let Some(contents) = parts.contents {
            variables.define("table-of-contents", contents.clone());
        }
        if parts.is_index && self.options.table_of_contents {
            variables.define("toc", true);
        } else if self.options.template.variables.value("toc").is_none() {
            variables.insert("toc", false);
        }
        define_variables(&mut variables, self.document, renderer, &self.source_name);
        variables.define("body", parts.body.into_doc(self.options.wrap));
        let page = self.template.render(variables).map_err(fail)?;
        let page = page.render(wrap_columns(self.options));
        Ok(if self.options.markup.ascii {
            crate::ascii::character_references(&page)
        } else {
            page
        })
    }
}

/// Headings inside quotes, lists and notes count too, although they do not
/// start a section.
fn shallowest_heading(blocks: &[Block]) -> Option<i64> {
    let mut shallowest: Option<i64> = None;
    crate::xml_doc::walk_blocks(
        blocks,
        &mut |block| {
            if let Block::Header(level, _, _) = block {
                shallowest = Some(shallowest.map_or(*level, |least| least.min(*level)));
            }
        },
        &mut |_| {},
    );
    shallowest
}

fn shift_headings(blocks: &mut [Block], shift: i64) {
    if shift == 0 {
        return;
    }
    for block in blocks {
        match block {
            Block::Header(level, _, _) => *level = level.saturating_add(shift),
            Block::Div(_, children) => shift_headings(children, shift),
            Block::Figure(_, _, children) => shift_headings(children, shift),
            _ => {}
        }
    }
}

/// File names keep their ampersands, as in Pandoc.
fn escape_url(url: &str) -> String {
    escape(url).replace("&amp;", "&")
}

fn escape(text: &str) -> String {
    crate::html::markup::escape_attribute(text)
}

#[cfg(test)]
mod tests {
    use super::chunk_file;

    #[test]
    fn file_names_follow_the_pattern() {
        let file = |template| chunk_file(template, 3, "1.2", "A/b", "ab");
        assert_eq!(file("%s-%i.html"), "1.2-ab.html");
        assert_eq!(file("%n-%h.htm"), "003-Ab.htm");
        assert_eq!(file("sub/%i%"), "subab%");
    }
}
