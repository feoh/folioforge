//! Writer for HTML divided into linked pages.

use super::{
    chapters::{self, Entry, FileIndex},
    metadata::{normalize_date, plain_text, values},
    reader::unescape_uri,
    walk::{self, Rewrite},
    writer::{first_title, with_metadata_options},
};
use crate::{
    html::{
        book::{Book, BookNotes},
        flow::{Flow, FlowBuilder, Source, flatten},
        markup::{Markup, escape_text},
        render::Renderer,
        toc_list,
    },
    package::write_deterministic,
    passes::SectionEntry,
    registry::{ArtifactSink, FormatError, FormatOptions, OutputKind, SyntaxHighlighting, Writer},
    template::{TemplateContext, TemplateResolver, TemplateValue},
    writer::WrapMode,
    xml_doc::text_of,
};
use folio_core::{
    model::{Block, Document, Inline, MetaValue},
    resource::{ConversionContext, ResolvedResource, validate_media_name},
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{cmp::Ordering, collections::BTreeMap};

const FORMAT: &str = "chunkedhtml";
const INDEX: &str = "index.html";
const DEFAULT_PATH: &str = "%s-%i.html";
const DEFAULT_TEMPLATE: &str = include_str!("../../templates/chunkedhtml.template");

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

impl Writer for ChunkedHtmlWriter {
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
            return Err(fail(format!(
                "unsupported syntax-highlighting style {style:?}"
            )));
        }
        let document = &with_metadata_options(document, options);
        crate::html::warn_about_math(document, options, context);
        let mut blocks = document.blocks.clone();
        chapters::identify_inner_sections_first(&mut blocks);
        let title = document
            .metadata
            .get("title")
            .filter(|title| !matches!(title, MetaValue::List(_) | MetaValue::Map(_)))
            .map(first_title)
            .unwrap_or_default();

        // The pages start at level 1, whatever the document starts with.
        let shallowest = crate::passes::shallowest_heading(&blocks).map(|shallowest| {
            shift_headings(&mut blocks, 1_i64.saturating_sub(shallowest));
            1
        });
        let flows = FlowBuilder::new(i64::MAX)
            .number_from(&[], shallowest)
            .build(blocks.iter().map(Source::Block))
            .map_err(fail)?;
        let entries = chapters::outline(&flows);
        let split_level = options.book.split_level.unwrap_or(1);
        let chunks = chapters::split(flows, split_level);
        let pages = pages(&chunks, &title, options, split_level)?;
        let mut index = FileIndex::default();
        for (chunk, page) in chunks.iter().zip(&pages) {
            index.add_chapter(chunk, &page.file);
        }

        let site = Site::new(document, options, &title, context)?;
        let mut files = BTreeMap::new();
        let contents = options
            .table_of_contents
            .then(|| site.contents(&entries, &index));
        files.insert(
            INDEX.to_owned(),
            site.page(&PageParts {
                contents: contents.as_deref(),
                next: pages.first().map(link),
                ..PageParts::default()
            })?,
        );
        let home = (INDEX, title.as_slice());
        for (position, chunk) in chunks.into_iter().enumerate() {
            let page = &pages[position];
            let chunk = if options.section_divs {
                chunk
            } else {
                flatten(chunk)
            };
            let mut renderer = site.renderer();
            renderer.book = Some(Book {
                files: &index.files,
                notes: BookNotes::Web,
                hides_section_numbers: !options.number_sections,
            });
            let mut out = Markup::default();
            renderer.flows(&chunk, &mut out);
            let mut footnotes = Markup::default();
            renderer.last_footnotes(&mut footnotes);
            if !footnotes.is_empty() {
                out.newline();
                out.append(footnotes);
            }
            if let Some(error) = renderer.error.take() {
                return Err(error);
            }
            let previous = position.checked_sub(1).map(|before| &pages[before]);
            let html = site.page(&PageParts {
                title: page.has_heading.then_some(page.title.as_slice()),
                body: &out.render(options.wrap, options.columns),
                highlighting: renderer.has_highlight,
                citations: renderer.bibliography,
                contents: None,
                up: Some(page.up.map_or(home, |up| link(&pages[up]))),
                top: Some(home),
                previous: Some(previous.map_or(home, link)),
                next: pages.get(position + 1).map(link),
            })?;
            files.insert(page.file.clone(), html);
        }
        let map = json!({
            "section": {
                "id": "", "level": "0", "number": null, "path": INDEX, "title": text_of(&title),
            },
            "subsections": site_map(&entries, &index),
        });
        let mut members = files
            .into_iter()
            .map(|(name, html)| (name, html.into_bytes()))
            .collect::<BTreeMap<_, _>>();
        members.insert("sitemap.json".into(), map.to_string().into_bytes());
        add_images(document, context, &mut members)?;
        let archive = write_deterministic(&members).map_err(fail)?;
        sink.write_main(&archive).map_err(fail)
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Binary
    }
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
                    section.heading.number.as_deref().unwrap_or_default(),
                    &text_of(section.heading.title),
                    chapters::section_identifier(section),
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

fn site_map(entries: &[Entry], index: &FileIndex) -> Vec<Value> {
    entries
        .iter()
        .map(|entry| {
            json!({
                "section": {
                    "id": entry.identifier,
                    "level": entry.level.to_string(),
                    "number": entry.number,
                    "path": format!("{}#{}", index.entry_file(entry), entry.identifier),
                    "title": text_of(&entry.title),
                },
                "subsections": site_map(&entry.children, index),
            })
        })
        .collect()
}

/// Copy the local images that the pages show. Those outside the document's
/// directory get a name made from their content.
fn add_images(
    document: &Document,
    context: &mut ConversionContext,
    members: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), FormatError> {
    let mut urls = Vec::new();
    crate::xml_doc::visit_images(&document.blocks, &mut |target| urls.push(&target.url));
    for url in urls {
        if url.starts_with("data:") {
            continue;
        }
        let path = unescape_uri(url);
        // Files outside the output directory stay where they are.
        if path.starts_with('/') || path.split('/').any(|part| part == "..") {
            continue;
        }
        let stored = document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == *url || reference.logical_path == path)
            .and_then(|reference| document.media.get(&reference.digest))
            .cloned();
        let asset = match stored {
            Some(asset) => asset,
            None if has_scheme(url) => continue,
            None => match context.resolve(url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => asset,
                Ok(ResolvedResource::Remote(_)) => continue,
                Err(error) => return Err(fail(format!("cannot read {url:?}: {error}"))),
            },
        };
        let relative = path.trim_start_matches("./");
        let name = if validate_media_name(relative).is_ok() && !url.contains('%') {
            relative.to_owned()
        } else {
            let digest = Sha1::digest(&asset.bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let suffix = path
                .rsplit('/')
                .next()
                .and_then(|name| name.rsplit_once('.'))
                .map(|(_, suffix)| format!(".{suffix}"))
                .unwrap_or_default();
            format!("{digest}{suffix}")
        };
        members.entry(name).or_insert_with(|| asset.bytes.to_vec());
    }
    Ok(())
}

fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    })
}

type Link<'a> = (&'a str, &'a [Inline]);

fn link(page: &Page) -> Link<'_> {
    (&page.file, &page.title)
}

#[derive(Default)]
struct PageParts<'a> {
    /// The title of a page that has its own.
    title: Option<&'a [Inline]>,
    body: &'a str,
    highlighting: bool,
    /// The entry spacing of the page's bibliography, if it has one.
    citations: Option<Option<i64>>,
    contents: Option<&'a str>,
    up: Option<Link<'a>>,
    top: Option<Link<'a>>,
    previous: Option<Link<'a>>,
    next: Option<Link<'a>>,
}

/// What all pages have in common.
struct Site<'a> {
    options: &'a FormatOptions,
    template: String,
    engine: crate::template::TemplateEngine,
    /// Template variables other than those of a single page.
    context: TemplateContext,
    page_title: String,
}

impl<'a> Site<'a> {
    fn new(
        document: &Document,
        options: &'a FormatOptions,
        title: &[Inline],
        context: &ConversionContext,
    ) -> Result<Self, FormatError> {
        let settings = &options.template;
        let mut resolver = TemplateResolver::new();
        if let Some(directory) = &settings.data_dir {
            resolver = resolver.user_data_dir(directory);
        }
        resolver.add_bundled("default.chunkedhtml", DEFAULT_TEMPLATE);
        let template = resolver
            .resolve(settings.template.as_deref(), "default", FORMAT)
            .map_err(fail)?;
        let engine = resolver.engine_for(&template, FORMAT).map_err(fail)?;
        let page_title = match text_of(title) {
            title if !title.is_empty() => title,
            _ => super::writer::source_name(context),
        };
        let mut site = Self {
            options,
            template,
            engine,
            context: TemplateContext::new(),
            page_title,
        };
        for (name, value) in &document.metadata {
            let value = site.value(value);
            site.context.insert(name.clone(), value);
        }
        site.add_document_variables(document)?;
        for (name, value) in &settings.variables {
            site.context.insert_variable(name.clone(), value.clone());
        }
        Ok(site)
    }

    fn add_document_variables(&mut self, document: &Document) -> Result<(), FormatError> {
        let options = self.options;
        let field = |name: &str| document.metadata.get(name);
        let text = |value: &MetaValue| TemplateValue::String(escape(&plain_text(value)));
        let list = |values: Vec<TemplateValue>| TemplateValue::List(values);
        let authors = values(field("author"))
            .into_iter()
            .filter(|author| !matches!(author, MetaValue::Map(_) | MetaValue::List(_)))
            .map(text)
            .collect();
        self.context.insert("author-meta", list(authors));
        if let Some(date) = field("date").and_then(|date| normalize_date(&plain_text(date))) {
            // A date in the head of a page is complete.
            let missing = 10_usize.saturating_sub(date.len()) / 3;
            let date = format!("{date}{}", "-01".repeat(missing));
            self.context
                .insert("date-meta", TemplateValue::String(date));
        }
        if let Some(description) = field("description") {
            self.context.insert("description-meta", text(description));
        }
        if let Some(language) = &options.template.language {
            self.context.insert_variable("lang", language.clone());
        }
        let mut stylesheets = values(field("css"))
            .into_iter()
            .map(text)
            .collect::<Vec<_>>();
        stylesheets.extend(
            options
                .book
                .stylesheet_names
                .iter()
                .map(|name| TemplateValue::String(escape(name))),
        );
        self.context.insert("css", list(stylesheets));
        let mut has_math = false;
        crate::xml_doc::walk_blocks(&document.blocks, &mut |_| {}, &mut |inline| {
            has_math |= matches!(inline, Inline::Math(..));
        });
        if has_math {
            let mut math = String::new();
            crate::html::append_math_bootstrap(&mut math, options.math_method.as_ref());
            self.context.insert("math", TemplateValue::String(math));
        }
        self.context.insert("html5", TemplateValue::Bool(true));
        for (name, paths) in [
            ("include-before", &options.template.before_body),
            ("include-after", &options.template.after_body),
        ] {
            if paths.is_empty() {
                continue;
            }
            let mut included = Vec::with_capacity(paths.len());
            for path in paths {
                let source = std::fs::read_to_string(path)
                    .map_err(|error| fail(format!("cannot read {}: {error}", path.display())))?;
                included.push(TemplateValue::String(
                    source.trim_end_matches('\n').to_owned(),
                ));
            }
            self.context.insert(name, list(included));
        }
        Ok(())
    }

    fn renderer(&self) -> Renderer<'a> {
        Renderer::new(FORMAT, true, None, self.options)
    }

    fn inlines(&self, inlines: &[Inline]) -> String {
        self.blocks(&[Block::Plain(inlines.to_vec())])
    }

    fn blocks(&self, blocks: &[Block]) -> String {
        let mut out = Markup::default();
        self.renderer().blocks(blocks, &mut out);
        out.render(WrapMode::Auto, usize::MAX)
    }

    /// The title of a linked page. Its notes come along, as in Pandoc.
    fn link_title(&self, title: &[Inline]) -> String {
        let mut renderer = self.renderer();
        let mut out = Markup::default();
        renderer.inlines(title, &mut out);
        let mut footnotes = Markup::default();
        renderer.last_footnotes(&mut footnotes);
        if !footnotes.is_empty() {
            out.newline();
            out.append(footnotes);
        }
        out.render(self.options.wrap, self.options.columns)
    }

    fn value(&self, value: &MetaValue) -> TemplateValue {
        match value {
            MetaValue::Bool(value) => TemplateValue::Bool(*value),
            MetaValue::String(text) => TemplateValue::String(escape(text)),
            MetaValue::Inlines(inlines) => TemplateValue::String(self.inlines(inlines)),
            MetaValue::Blocks(blocks) => TemplateValue::String(self.blocks(blocks)),
            MetaValue::List(values) => {
                TemplateValue::List(values.iter().map(|value| self.value(value)).collect())
            }
            MetaValue::Map(values) => TemplateValue::Map(
                values
                    .iter()
                    .map(|(name, value)| (name.clone(), self.value(value)))
                    .collect(),
            ),
        }
    }

    fn contents(&self, entries: &[Entry], index: &FileIndex) -> String {
        fn collect(
            entries: &[Entry],
            depth: i64,
            nesting: i64,
            numbered: bool,
            output: &mut Vec<SectionEntry>,
        ) {
            for entry in entries.iter().filter(|entry| entry.level <= depth) {
                output.push(SectionEntry {
                    level: nesting,
                    identifier: entry.identifier.clone(),
                    title: entry.title.clone(),
                    unnumbered: entry.number.is_none(),
                    number: entry.number.as_deref().filter(|_| numbered).map(|number| {
                        number
                            .split('.')
                            .filter_map(|part| part.parse().ok())
                            .collect()
                    }),
                });
                collect(&entry.children, depth, nesting + 1, numbered, output);
            }
        }
        let mut sections = Vec::new();
        collect(
            entries,
            i64::try_from(self.options.toc_depth).unwrap_or(i64::MAX),
            1,
            self.options.number_sections,
            &mut sections,
        );
        if sections.is_empty() {
            // Pandoc takes a list without items for a task list.
            return "<ul class=\"task-list\">\n</ul>".into();
        }
        let mut renderer = self.renderer();
        renderer.book = Some(Book {
            files: &index.sections,
            notes: BookNotes::Web,
            hides_section_numbers: false,
        });
        let mut out = Markup::default();
        toc_list(&mut renderer, &sections, &mut out);
        out.render(self.options.wrap, self.options.columns)
    }

    fn page(&self, parts: &PageParts<'_>) -> Result<String, FormatError> {
        let mut context = self.context.clone();
        let title = parts
            .title
            .map(text_of)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| self.page_title.clone());
        context.insert(
            "pagetitle",
            TemplateValue::String(escape_text(&single_spaces(&title))),
        );
        context.insert("body", TemplateValue::String(parts.body.to_owned()));
        for (name, link) in [
            ("up", parts.up),
            ("top", parts.top),
            ("previous", parts.previous),
            ("next", parts.next),
        ] {
            let Some((url, title)) = link else {
                continue;
            };
            let fields = [("url", escape_url(url)), ("title", self.link_title(title))];
            context.insert(
                name,
                TemplateValue::Map(
                    fields
                        .into_iter()
                        .map(|(name, value)| (name.to_owned(), TemplateValue::String(value)))
                        .collect(),
                ),
            );
        }
        if let Some(contents) = parts.contents {
            context.insert("toc", TemplateValue::Bool(true));
            context.insert(
                "table-of-contents",
                TemplateValue::String(contents.to_owned()),
            );
        }
        if let Some(spacing) = parts.citations {
            context.insert("csl-css", TemplateValue::Bool(true));
            if let Some(spacing) = spacing {
                context.insert(
                    "csl-entry-spacing",
                    TemplateValue::String(format!("{spacing}em")),
                );
            }
        }
        if parts.highlighting {
            let css = crate::highlight::css::rules(super::highlighting::style(self.options));
            let css = css.trim_end().to_owned();
            context.insert("highlighting-css", TemplateValue::String(css));
        }
        let mut page = self
            .engine
            .render(&self.template, &context, escape)
            .map_err(fail)?;
        page.truncate(page.trim_end_matches('\n').len());
        page.push('\n');
        Ok(page)
    }
}

fn shift_headings(blocks: &mut [Block], shift: i64) {
    struct Shift(i64);
    impl Rewrite for Shift {
        fn block(&mut self, block: &mut Block) {
            if let Block::Header(level, _, _) = block {
                *level = level.saturating_add(self.0);
            }
        }
    }
    if shift != 0 {
        walk::blocks(blocks, &mut Shift(shift));
    }
}

fn single_spaces(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if character != ' ' || !output.ends_with(' ') {
            output.push(character);
        }
    }
    output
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
