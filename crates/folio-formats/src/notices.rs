//! What Pandoc says about a conversion at the level INFO: the raw text that a
//! writer leaves out, the images that it loads, and the language and title that
//! a page lacks; and its warnings of languages that are none.
//!
//! The writers do not record this themselves. Which raw text a format takes and
//! in which order its writer goes through a document is all that differs, so
//! both are described here for each writer.

use crate::extensions::Extensions;
use crate::registry::{FormatOptions, MathMethod};
use crate::writer::{self, InlineEnd, InlineEvent, InlineStart};
use folio_core::model::{Attr, Block, Caption, Cell, Document, Inline, MetaValue, Row, Table};
use folio_core::resource::{ConversionContext, decoded_path};
use std::collections::HashSet;
use std::convert::Infallible;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    /// Format and text of a raw block that is left out.
    RawBlock(String, String),
    RawInline(String, String),
    /// A table that is left out as a whole.
    Table(Box<Table>),
    /// An image that is left out.
    LeftOutImage(Box<Inline>),
    /// The address of an image that the writer looks for.
    Image(String),
    /// A file that an option names.
    File(String),
    /// A file or an archive that media is written to.
    Extracted(String),
    NoLanguage,
    /// The title that stands in for the missing one.
    NoTitle(String),
}

/// Where the images of a document come from.
#[derive(Debug, Default)]
pub struct ImageFiles {
    /// The directories in which an address is looked for, in order.
    pub directories: Vec<PathBuf>,
    /// The addresses of media that came with the document.
    pub carried: HashSet<String>,
    /// The addresses of files that the conversion writes, and then reads.
    pub extracted: HashSet<String>,
}

impl ImageFiles {
    /// What Pandoc calls the address, and the file that is read for it. `None`
    /// if there is no file.
    pub fn file(&self, address: &str) -> Option<(String, String)> {
        if self.extracted.contains(address) {
            return Some((address.to_owned(), address.to_owned()));
        }
        if self.carried.contains(address) || address.starts_with("data:") {
            return None;
        }
        let name = decoded_path(address);
        let mut directories = self.directories.iter();
        let directory = directories.find(|directory| directory.join(&name).is_file())?;
        let path = if directory == Path::new(".") {
            name.clone()
        } else {
            directory.join(&name).to_string_lossy().into_owned()
        };
        Some((name, path))
    }

    fn has(&self, address: &str) -> bool {
        self.carried.contains(address)
            || address.starts_with("data:")
            || self.file(address).is_some()
    }
}

/// Haskell's `show` of a table.
pub fn shown_table(table: &Table) -> String {
    without_layout(&crate::native::table_line(table))
}

/// Haskell's `show` of inline text.
pub fn shown_inline(inline: &Inline) -> String {
    without_layout(&crate::native::inline_line(inline))
}

/// The native format as Haskell's `show` writes it.
fn without_layout(source: &str) -> String {
    let mut shown = String::with_capacity(source.len());
    let mut in_string = false;
    let mut is_escaped = false;
    for ch in source.chars() {
        if in_string {
            shown.push(ch);
            in_string = is_escaped || ch != '"';
            is_escaped = !is_escaped && ch == '\\';
        } else if ch.is_whitespace() {
            if !shown.ends_with([' ', '[', '(', ',']) {
                shown.push(' ');
            }
        } else {
            if matches!(ch, ']' | ')' | ',') && shown.ends_with(' ') {
                shown.pop();
            }
            in_string = ch == '"';
            shown.push(ch);
        }
    }
    shown
}

/// Haskell's `show` of a string.
pub fn shown(text: &str) -> String {
    crate::native::quoted(text)
}

/// Whether Pandoc takes this for the tag of a language: letters that can be the
/// name of one, alone or before a separator.
fn is_language(tag: &str) -> bool {
    let letters = tag
        .find(|ch: char| !ch.is_ascii_alphabetic())
        .unwrap_or(tag.len());
    (2..=8).contains(&letters)
        && !tag[letters..].starts_with(|ch: char| !matches!(ch, '-' | '_') && !ch.is_whitespace())
}

/// The warning of a `lang` in the metadata that is no language.
pub fn invalid_language(value: &MetaValue) -> Option<String> {
    wrong_language(value).map(|tag| warning_of(&tag))
}

fn warning_of(tag: &str) -> String {
    format!("Invalid 'lang' value '{tag}'.\n  Use an IETF language tag like 'en-US'.")
}

/// A `lang` in the metadata that is no language.
fn wrong_language(value: &MetaValue) -> Option<String> {
    text_of(value).filter(|tag| !tag.is_empty() && !is_language(tag))
}

fn text_of(value: &MetaValue) -> Option<String> {
    Some(match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Inlines(content) => crate::passes::plain_text(content),
        MetaValue::Blocks(blocks) => match blocks.as_slice() {
            [Block::Para(content) | Block::Plain(content)] => crate::passes::plain_text(content),
            _ => return None,
        },
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::List(_) | MetaValue::Map(_) => return None,
    })
}

/// A tag as Pandoc writes it, and the language in it.
fn parts_of(tag: &str) -> (String, String) {
    let tag = tag.split_whitespace().next().unwrap_or_default();
    let mut parts = tag.split(['-', '_']).filter(|part| !part.is_empty());
    let primary = parts.next().unwrap_or_default().to_ascii_lowercase();
    let mut tag = primary.clone();
    for part in parts {
        tag.push('-');
        tag.push_str(part);
    }
    (tag, primary)
}

/// The tag and the language of a `lang` that is one.
pub(crate) fn language(value: &MetaValue) -> Option<(String, String)> {
    let value = match value {
        MetaValue::Bool(_) => return None,
        MetaValue::List(values) => match values.as_slice() {
            [value] => value,
            _ => return None,
        },
        value => value,
    };
    let tag = text_of(value).filter(|tag| is_language(tag))?;
    Some(parts_of(&tag))
}

/// The warnings of a language whose word for "Abstract" is not known.
fn missing_terms(value: &MetaValue) -> Vec<String> {
    let Some(tag) = text_of(value).filter(|tag| is_language(tag)) else {
        return Vec::new();
    };
    if !crate::html::terms::abstract_title(&tag).is_empty() {
        return Vec::new();
    }
    let (tag, primary) = parts_of(&tag);
    let missing = "The term Abstract has no translation defined.".to_owned();
    // Pandoc has other words of these languages.
    if matches!(primary.as_str(), "alt" | "gu") {
        return vec![missing];
    }
    let file = format!("Could not load translations for {tag}\n  translations/{primary}.yaml");
    vec![file, missing]
}

/// The warnings of a writer about languages, in Pandoc's order, each as often
/// as the writer looks at the language.
pub fn language_warnings(
    document: &Document,
    writer: &str,
    options: &FormatOptions,
) -> Vec<String> {
    let pages = match (Family::of(writer), writer) {
        (_, "chunkedhtml") => pages(document, options).len() + 2,
        (Family::Html | Family::Slides | Family::Epub | Family::Docx, _) | (_, "typst") => 1,
        _ => 0,
    };
    let terms = document.metadata.get("lang").map(missing_terms);
    let terms = vec![terms.unwrap_or_default(); pages].concat();
    let wrong = wrong_languages(document, writer, options);
    wrong
        .iter()
        .map(|tag| warning_of(tag))
        .chain(terms)
        .collect()
}

/// What is no language, as often as the writer looks at it.
fn wrong_languages(document: &Document, writer: &str, options: &FormatOptions) -> Vec<String> {
    let field = document.metadata.get("lang");
    let of_document = field.and_then(wrong_language);
    // A variable goes before the metadata, and only plain text counts.
    let of_page = match (options.template.variables.text("lang"), field) {
        (Some(text), _) => wrong_language(&MetaValue::String(text.plain_text())),
        (None, Some(MetaValue::String(text))) if text.is_empty() => Some(String::new()),
        (None, Some(MetaValue::Inlines(content)))
            if !matches!(content.as_slice(), [Inline::Str(_)]) =>
        {
            None
        }
        _ => of_document.clone(),
    };
    let in_text = || {
        let mut walk = Walk::new(writer, options);
        walk.blocks(&document.blocks);
        walk.finish_notes();
        walk.languages
    };
    let in_headings = || {
        let languages = document.blocks.iter().filter_map(|block| match block {
            Block::Header(_, attr, _) => language_of(attr),
            _ => None,
        });
        languages.filter(|tag| !is_language(tag)).map(str::to_owned)
    };
    match (Family::of(writer), writer) {
        (_, "chunkedhtml") => {
            let times = pages(document, options).len() + 2;
            of_document.map_or_else(Vec::new, |tag| vec![tag; times])
        }
        (Family::Html | Family::Slides | Family::Epub, _) | (_, "typst") => {
            of_document.into_iter().collect()
        }
        (Family::Docx, _) => [of_document.clone(), of_page, of_document]
            .into_iter()
            .flatten()
            .collect(),
        (Family::OpenDocument, "opendocument") => {
            of_document.into_iter().chain(in_text()).collect()
        }
        (Family::OpenDocument, _) => {
            let of_package = of_page.into_iter().chain(of_document);
            of_package.chain(in_text()).collect()
        }
        // The text is written first, and then searched for languages to load.
        (Family::Latex, _) => {
            let in_text = in_text();
            let written = in_text
                .iter()
                .filter(|tag| !tag.is_empty())
                .cloned()
                .chain(of_page);
            written
                .chain(in_text.iter().cloned())
                .chain(in_headings())
                .collect()
        }
        (_, "context") => in_text().into_iter().chain(of_page).collect(),
        _ => Vec::new(),
    }
}

fn language_of(attr: &Attr) -> Option<&str> {
    let mut fields = attr.key_values.iter();
    let (_, tag) = fields.find(|(name, _)| name == "lang")?;
    Some(tag)
}

/// The addresses of all images, each after those in its description.
fn addresses(document: &Document, with_metadata: bool) -> Vec<String> {
    let mut open = Vec::new();
    let mut found = Vec::new();
    let mut visit = |event: InlineEvent<'_>| {
        match event {
            InlineEvent::Start(InlineStart::Image(_, target)) => open.push(target.url.clone()),
            InlineEvent::End(InlineEnd::Image) => found.extend(open.pop()),
            _ => {}
        }
        Ok::<_, Infallible>(())
    };
    let Ok(()) = if with_metadata {
        let mut values = document.metadata.values();
        values.try_for_each(|value| writer::walk_meta(value, &mut visit))
    } else {
        Ok(())
    };
    let Ok(()) = writer::walk_blocks(&document.blocks, &mut visit);
    found
}

/// An address under which Pandoc keeps the file: without parts that lead back.
fn plain_path(address: &str) -> String {
    if address.starts_with("data:") {
        return address.to_owned();
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in address.split('/') {
        match part {
            "." => {}
            ".." if parts.last().is_some_and(|last| !matches!(*last, "" | "..")) => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// What Pandoc says as it reads the images of a document before it writes them,
/// also for `--extract-media`. Only those that it does not find are looked for
/// again.
pub fn of_kept_images(document: &Document, files: &ImageFiles) -> Vec<Notice> {
    let mut known = HashSet::new();
    let mut addresses = addresses(document, true);
    addresses.retain(|address| known.insert(plain_path(address)) || !files.has(address));
    addresses.into_iter().map(Notice::Image).collect()
}

/// The notices of a writer in Pandoc's order.
pub fn of_writer(
    document: &Document,
    writer: &str,
    options: &FormatOptions,
    context: &ConversionContext,
    files: &ImageFiles,
) -> Vec<Notice> {
    let family = Family::of(writer);
    // Files that were extracted are named where they are read, or not at all.
    let is_extracted = !files.extracted.is_empty();
    let mut notices = match writer {
        "docx" | "chunkedhtml" if is_extracted => Vec::new(),
        "docx" | "chunkedhtml" => of_kept_images(document, files),
        "epub" | "epub2" | "epub3" => {
            let mut known = HashSet::new();
            let mut addresses = addresses(document, true);
            addresses.retain(|address| known.insert(address.clone()) || !files.has(address));
            addresses.into_iter().map(Notice::Image).collect()
        }
        "odt" | "fodt" | "rtf" | "ipynb" => {
            let addresses = addresses(document, writer != "ipynb");
            addresses.into_iter().map(Notice::Image).collect()
        }
        _ => Vec::new(),
    };
    if writer == "chunkedhtml" {
        notices.append(&mut of_pages(document, options, context));
        return notices;
    }
    let mut walk = Walk::new(writer, options);
    walk.files = Some(files);
    notices.append(&mut match family {
        Family::Epub => walk.book(document),
        _ => walk.document(document),
    });
    let is_page = match family {
        Family::Html | Family::Slides => options.standalone,
        Family::Epub => true,
        _ => false,
    };
    if is_page && options.template.template.is_none() {
        if family != Family::Epub && !has_language(document, options) {
            notices.push(Notice::NoLanguage);
        }
        if !has_title(document, options) {
            notices.push(Notice::NoTitle(crate::epub::source_name(context)));
        }
    }
    notices
}

fn has_language(document: &Document, options: &FormatOptions) -> bool {
    document.metadata.contains_key("lang") || options.template.variables.value("lang").is_some()
}

fn has_title(document: &Document, options: &FormatOptions) -> bool {
    options.template.variables.is_set("pagetitle")
        || ["title", "pagetitle"].iter().any(|name| {
            document
                .metadata
                .get(*name)
                .is_some_and(|title| match title {
                    MetaValue::Inlines(content) => has_text(content),
                    title => text_of(title).is_none_or(|text| !text.is_empty()),
                })
        })
}

/// Whether there is more than raw text, which a page title leaves out.
fn has_text(content: &[Inline]) -> bool {
    content
        .iter()
        .any(|inline| !matches!(inline, Inline::RawInline(..)))
}

/// The pages of `chunkedhtml`: each starts with a heading that splits the text.
fn pages<'a>(document: &'a Document, options: &FormatOptions) -> Vec<&'a [Block]> {
    let split_level = options.book.split_level.unwrap_or(1);
    document
        .blocks
        .chunk_by(|_, next| !matches!(next, Block::Header(level, ..) if *level <= split_level))
        .collect()
}

/// The notices of `chunkedhtml`, which writes the whole text for the front page
/// and then each page.
fn of_pages(
    document: &Document,
    options: &FormatOptions,
    context: &ConversionContext,
) -> Vec<Notice> {
    let has_template = options.template.template.is_some();
    let says_language = !has_template && !has_language(document, options);
    let says_title = !has_template && !has_title(document, options);
    let mut walk = Walk::new("chunkedhtml", options);
    let depth = options.toc_depth;
    walk.headings(&document.blocks, depth);
    walk.fields(document, &[]);
    walk.headings(&document.blocks, depth);
    let finish_page = |walk: &mut Walk, is_titled: bool| {
        if says_language {
            walk.notices.push(Notice::NoLanguage);
        }
        if says_title && !is_titled {
            let name = crate::epub::source_name(context);
            walk.notices.push(Notice::NoTitle(name));
        }
    };
    walk.contents(&document.blocks);
    walk.blocks(&document.blocks);
    walk.fields(document, &[]);
    finish_page(&mut walk, false);
    for page in pages(document, options) {
        walk.fields(document, &[]);
        walk.contents(page);
        walk.blocks(page);
        finish_page(
            &mut walk,
            matches!(page, [Block::Header(_, _, heading), ..] if has_text(heading)),
        );
    }
    walk.notices
}

/// Writers that go through a document in the same way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Family {
    Html,
    Slides,
    Epub,
    Latex,
    Markdown,
    CommonMark,
    Plain,
    Markua,
    Ipynb,
    Docx,
    OpenDocument,
    Asciidoc,
    /// Any other writer, by its name.
    Other,
}

impl Family {
    fn of(writer: &str) -> Self {
        match writer {
            "html" | "html4" | "html5" | "chunkedhtml" => Self::Html,
            "s5" | "slidy" | "slideous" | "dzslides" | "revealjs" => Self::Slides,
            "epub" | "epub2" | "epub3" => Self::Epub,
            "latex" | "beamer" => Self::Latex,
            "commonmark" | "commonmark_x" | "gfm" => Self::CommonMark,
            "plain" => Self::Plain,
            "markua" => Self::Markua,
            "ipynb" => Self::Ipynb,
            "docx" => Self::Docx,
            "odt" | "fodt" | "opendocument" => Self::OpenDocument,
            "asciidoc" | "asciidoctor" | "asciidoc_legacy" => Self::Asciidoc,
            name if name.starts_with("markdown") => Self::Markdown,
            _ => Self::Other,
        }
    }
}

/// Where a writer puts the contents of a note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Notes {
    InPlace,
    AfterBlock,
    AtEnd,
    /// In place if it is one paragraph, otherwise nowhere.
    OneParagraph,
}

/// A step through a document.
#[derive(Clone, Copy, Debug)]
enum Step {
    Field(&'static str),
    /// All fields except these.
    Fields(&'static [&'static str]),
    Headings,
    /// The headings again if there is a table of contents.
    Contents,
    Body,
}

struct Walk<'a> {
    writer: &'a str,
    family: Family,
    options: &'a FormatOptions,
    extensions: Extensions,
    notes: Notes,
    waiting_notes: Vec<&'a [Block]>,
    /// Whether a Markdown writer writes HTML here.
    in_html: bool,
    /// The images of reStructuredText that stand in a line of text.
    replaced: Vec<&'a [Inline]>,
    defined: HashSet<*const Inline>,
    /// The images that are read after the text, the last one first.
    images: Vec<Notice>,
    /// Without these, no image is found.
    files: Option<&'a ImageFiles>,
    /// The images that are not looked for again.
    known: HashSet<&'a str>,
    notices: Vec<Notice>,
    /// What spans and divisions give as their language, but is none.
    languages: Vec<String>,
}

impl<'a> Walk<'a> {
    fn new(writer: &'a str, options: &'a FormatOptions) -> Self {
        let family = Family::of(writer);
        let notes = match (family, writer) {
            (
                Family::Markdown
                | Family::CommonMark
                | Family::Plain
                | Family::Markua
                | Family::Ipynb,
                _,
            )
            | (_, "rst" | "man" | "org" | "haddock" | "pptx") => Notes::AtEnd,
            (_, "ms") => Notes::AfterBlock,
            (Family::Asciidoc, _) => Notes::OneParagraph,
            _ => Notes::InPlace,
        };
        Self {
            writer,
            family,
            options,
            extensions: Extensions::of_writer(writer, options),
            notes,
            waiting_notes: Vec::new(),
            in_html: false,
            replaced: Vec::new(),
            defined: HashSet::new(),
            images: Vec::new(),
            files: None,
            known: HashSet::new(),
            notices: Vec::new(),
            languages: Vec::new(),
        }
    }

    fn document(mut self, document: &'a Document) -> Vec<Notice> {
        for step in self.steps() {
            match step {
                Step::Field(name) => {
                    if let Some(value) = document.metadata.get(name) {
                        self.metadata(value);
                    }
                }
                Step::Fields(except) => {
                    self.fields(document, except);
                }
                Step::Headings => self.headings(&document.blocks, usize::MAX),
                Step::Contents => self.contents(&document.blocks),
                Step::Body => {
                    for (index, block) in document.blocks.iter().enumerate() {
                        self.block_before(block, document.blocks.get(index + 1));
                        if self.notes == Notes::AfterBlock {
                            self.finish_notes();
                        }
                    }
                    self.finish_notes();
                    // The descriptions of the replacements for images.
                    for description in std::mem::take(&mut self.replaced) {
                        self.inlines(description);
                    }
                }
            }
        }
        self.notices.extend(self.images.into_iter().rev());
        self.notices
    }

    /// An EPUB: its chapters, then its contents.
    fn book(mut self, document: &'a Document) -> Vec<Notice> {
        self.fields(document, &[]);
        let title = document.metadata.get("title");
        // The title is the heading of a book that starts without one.
        let is_untitled = !matches!(document.blocks.first(), Some(Block::Header(..)));
        for (index, page) in pages(document, self.options).into_iter().enumerate() {
            if let Some(title) = title.filter(|_| index == 0 && is_untitled) {
                let times = if self.options.table_of_contents { 3 } else { 2 };
                (0..times).for_each(|_| self.metadata(title));
            }
            if let Some(Block::Header(_, _, heading)) = page.first() {
                self.inlines(heading);
            }
            self.contents(page);
            self.blocks(page);
        }
        if let Some(title) = title.filter(|_| is_untitled) {
            self.metadata(title);
        }
        self.nested_headings(&document.blocks);
        if let Some(title) = title {
            self.metadata(title);
        }
        self.notices
    }

    /// The headings of the contents, each after those below it.
    fn nested_headings(&mut self, blocks: &'a [Block]) {
        let mut open: Vec<(i64, &[Inline])> = Vec::new();
        for block in blocks {
            let Block::Header(level, _, heading) = block else {
                continue;
            };
            if usize::try_from(*level).is_ok_and(|level| level > self.options.toc_depth) {
                continue;
            }
            let kept = open
                .iter()
                .rposition(|(above, _)| above < level)
                .map_or(0, |last| last + 1);
            for (_, heading) in open.split_off(kept).into_iter().rev() {
                self.inlines(heading);
            }
            open.push((*level, heading));
        }
        while let Some((_, heading)) = open.pop() {
            self.inlines(heading);
        }
    }

    fn steps(&self) -> Vec<Step> {
        use Step::{Body, Contents, Field, Fields, Headings};
        // The parts of a package and the page around them are always there.
        let is_standalone = self.options.standalone
            || self.options.template.template.is_some()
            || matches!(self.writer, "odt" | "fodt" | "docx" | "pptx" | "fb2");
        match (self.family, self.writer) {
            (Family::Ipynb, _) => vec![Contents, Body],
            // The text itself is Markdown, which takes everything.
            (_, "opml") => vec![Headings],
            (_, "texinfo") if !is_standalone => vec![Headings, Field("title"), Body],
            (_, "rtf") if !is_standalone => vec![Body, Headings],
            // These write some fields before they ask for a template.
            (_, "man" | "ms" | "rst") if !is_standalone => vec![Field("title"), Body],
            (_, "docbook" | "docbook4" | "docbook5") if !is_standalone => {
                vec![Field("author"), Body]
            }
            (_, "vimdoc") if !is_standalone => vec![Body, Field("title"), Field("author")],
            (_, name) if name.starts_with("jats") && !is_standalone => {
                vec![Body, Field("title")]
            }
            (Family::Markdown | Family::CommonMark | Family::Plain | Family::Markua, _)
                if !is_standalone =>
            {
                vec![Fields(&[]), Body]
            }
            _ if !is_standalone => vec![Body],
            (Family::Docx, _) => vec![
                Field("title"),
                Field("date"),
                Field("author"),
                Body,
                Fields(&[]),
            ],
            (Family::OpenDocument, _) => vec![
                Field("author"),
                Field("date"),
                Field("title"),
                Fields(&["abstract", "author", "date", "title"]),
                Field("abstract"),
                Body,
            ],
            (_, "pptx") => vec![
                Field("title"),
                Field("author"),
                Field("date"),
                Body,
                Contents,
            ],
            (_, "fb2") => vec![Field("title"), Field("date"), Field("title"), Body],
            (_, "rst" | "ms") => vec![Field("title"), Fields(&[]), Body],
            (_, "man") => vec![Field("title"), Fields(&["title"]), Body],
            (_, "docbook" | "docbook4" | "docbook5") => {
                vec![Field("author"), Fields(&["author"]), Body]
            }
            (_, "texinfo") => vec![Headings, Fields(&[]), Field("title"), Body],
            (_, "rtf") => vec![Fields(&[]), Body, Headings],
            (_, "haddock") => vec![Body, Fields(&[])],
            (_, "vimdoc") => vec![Fields(&[]), Body, Field("title"), Field("author")],
            (_, name) if name.starts_with("jats") => vec![Fields(&[]), Body, Field("title")],
            (_, name) if name.starts_with("bbcode") => vec![Body, Fields(&[])],
            (
                Family::Html
                | Family::Markdown
                | Family::CommonMark
                | Family::Plain
                | Family::Markua,
                _,
            )
            | (_, "revealjs" | "slidy" | "slideous" | "dzslides") => {
                vec![Fields(&[]), Contents, Body]
            }
            _ => vec![Fields(&[]), Body],
        }
    }

    fn metadata(&mut self, value: &'a MetaValue) {
        match value {
            MetaValue::Map(fields) => fields.values().for_each(|value| self.metadata(value)),
            MetaValue::List(values) => values.iter().for_each(|value| self.metadata(value)),
            MetaValue::Inlines(content) => self.inlines(content),
            MetaValue::Blocks(content) => self.blocks(content),
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
        self.finish_notes();
    }

    fn fields(&mut self, document: &'a Document, except: &[&str]) {
        for (name, value) in &document.metadata {
            if !except.contains(&name.as_str()) {
                self.metadata(value);
            }
        }
    }

    /// The headings again if there is a table of contents.
    fn contents(&mut self, blocks: &'a [Block]) {
        if self.options.table_of_contents {
            self.headings(blocks, self.options.toc_depth);
        }
    }

    fn headings(&mut self, blocks: &'a [Block], depth: usize) {
        for block in blocks {
            match block {
                Block::Header(level, _, content) => {
                    if usize::try_from(*level).is_ok_and(|level| level <= depth) {
                        self.inlines(content);
                    }
                }
                Block::Div(_, content) => self.headings(content, depth),
                _ => {}
            }
        }
    }

    fn finish_notes(&mut self) {
        let mut next = 0;
        // A note can have notes of its own.
        while let Some(note) = self.waiting_notes.get(next).copied() {
            self.blocks(note);
            next += 1;
        }
        self.waiting_notes.clear();
    }

    fn blocks(&mut self, blocks: &'a [Block]) {
        for (index, block) in blocks.iter().enumerate() {
            self.block_before(block, blocks.get(index + 1));
        }
    }

    fn block_before(&mut self, block: &'a Block, next: Option<&Block>) {
        let Block::RawBlock(format, text) = block else {
            self.block(block);
            return;
        };
        if self.keeps_block(format, text) {
            return;
        }
        // The Markdown writers end raw text with a line end, unless what
        // follows can go on in the same line.
        let is_markdown = matches!(
            self.family,
            Family::Markdown | Family::CommonMark | Family::Plain | Family::Markua | Family::Ipynb
        );
        let ends_line = is_markdown
            && !text.ends_with('\n')
            && next.is_some_and(|next| !matches!(next, Block::Plain(_) | Block::RawBlock(..)));
        let end = if ends_line { "\n" } else { "" };
        self.notices
            .push(Notice::RawBlock(format.clone(), format!("{text}{end}")));
    }

    fn block(&mut self, block: &'a Block) {
        match block {
            Block::Plain(content) | Block::Para(content) => self.inlines(content),
            Block::LineBlock(lines) => lines.iter().for_each(|line| self.inlines(line)),
            Block::RawBlock(..) => self.block_before(block, None),
            Block::Div(attr, content) => {
                self.language(attr);
                self.blocks(content);
            }
            Block::BlockQuote(content) => self.blocks(content),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter().for_each(|item| self.blocks(item));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    if self.writer != "fb2" {
                        self.inlines(term);
                    }
                    definitions
                        .iter()
                        .for_each(|definition| self.blocks(definition));
                    if self.writer == "fb2" {
                        self.inlines(term);
                    }
                }
            }
            Block::Header(_, _, content) => {
                let times = match self.writer {
                    "dokuwiki" | "t2t" => 0,
                    "ms" | "texinfo" => 2,
                    _ => 1,
                };
                (0..times).for_each(|_| self.inlines(content));
            }
            Block::Table(table) => self.table(table),
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content),
            Block::CodeBlock(..) | Block::HorizontalRule => {}
        }
    }

    /// Do this by the rules of the HTML writer.
    fn as_html(&mut self, write: impl FnOnce(&mut Self)) {
        let outer = (self.in_html, self.notes);
        (self.in_html, self.notes) = (true, Notes::InPlace);
        write(self);
        (self.in_html, self.notes) = outer;
    }

    /// Whether the writer has no figure of its own for this one.
    fn is_html_figure(&self, attr: &Attr, content: &[Block]) -> bool {
        let image = single_image(content);
        let has_attributes = || *attr != Attr::empty() || image != Some(&Attr::empty());
        self.extensions.has("raw_html")
            && match self.writer {
                "commonmark_x" => true,
                "markdown_mmd" => has_attributes(),
                "markdown" | "markdown_strict" | "ipynb" | "gfm" | "commonmark" => image.is_none(),
                _ => false,
            }
    }

    fn figure(&mut self, attr: &'a Attr, caption: &'a Caption, content: &'a [Block]) {
        if !self.in_html && self.is_html_figure(attr, content) {
            self.as_html(|walk| walk.figure(attr, caption, content));
            return;
        }
        // `c` is the caption, `a` the content with the description of its
        // image, `x` the content without it and `n` the content as it would
        // be written outside a figure.
        let is_image = single_image(content).is_some();
        let order = match (self.family, self.writer) {
            (_, "rst") if !is_image => "a",
            (Family::Docx, _)
            | (_, "odt" | "fodt" | "rst" | "man" | "dokuwiki" | "tei" | "zimwiki" | "t2t") => "ac",
            (Family::Asciidoc, _)
            | (_, "texinfo" | "textile" | "docbook" | "docbook4" | "docbook5" | "bbcode_fluxbb") => {
                "ca"
            }
            (Family::Plain, _) if !is_image => "n",
            (Family::Markua, _) if !is_image => "nc",
            (_, "pptx") if content.len() != 1 => "ac",
            (_, "ms") if !is_image => "x",
            (_, "mediawiki" | "xwiki" | "pptx") => "a",
            (Family::Latex, _) | (_, "context" | "org" | "typst" | "ansi") => "cx",
            (_, name) if name.starts_with("jats") || name.starts_with("bbcode") => "cx",
            (Family::Plain, _) => "xcc",
            (Family::Markua, _) => "aac",
            (_, "fb2") => "x",
            (_, "vimdoc") if is_image => "",
            (_, "vimdoc") => "x",
            _ => "xc",
        };
        for part in order.chars() {
            if part == 'c' {
                self.blocks(&caption.long);
                continue;
            }
            if part == 'n' {
                self.blocks(content);
                continue;
            }
            for block in content {
                match block {
                    Block::Plain(inlines) | Block::Para(inlines) => match inlines.as_slice() {
                        [Inline::Image(_, description, target)] => {
                            self.load(&target.url);
                            self.leave_out(&inlines[0], &target.url);
                            if part == 'a' && !self.hides_description(&target.url) {
                                self.inlines(description);
                                if !is_image {
                                    self.replace(description);
                                }
                            }
                        }
                        inlines => self.inlines(inlines),
                    },
                    block => self.block(block),
                }
            }
        }
    }

    fn table(&mut self, table: &'a Table) {
        let is_simple = cells(table).all(|cell| is_line(&cell.blocks));
        let has_spans = cells(table).any(|cell| cell.row_span > 1 || cell.column_span > 1);
        match self.writer {
            _ if self.in_html => {}
            "bbcode" | "bbcode_steam" | "bbcode_hubzilla" | "bbcode_xenforo" | "markua"
                if !is_simple =>
            {
                self.blocks(&table.caption.long);
                self.notices.push(Notice::Table(Box::new(table.clone())));
                return;
            }
            "commonmark_x" | "markdown_mmd" if !is_simple || has_spans => {
                self.as_html(|walk| walk.table(table));
                return;
            }
            "commonmark" | "markdown_strict" => {
                self.blocks(&table.caption.long);
                self.as_html(|walk| walk.table(table));
                return;
            }
            "markdown_phpextra" | "gfm" if !is_simple || has_spans => {
                self.blocks(&table.caption.long);
                self.as_html(|walk| walk.table(table));
                return;
            }
            _ => {}
        }
        // Caption, head, bodies, foot, and all rows column by column.
        let order = match (self.family, self.writer) {
            // A caption is on the first page only, so the head is there twice.
            (Family::Latex, _) if !table.caption.long.is_empty() => "chhbf",
            // Without widths, the columns are measured after the rows.
            (_, "texinfo") if table.columns.iter().all(|column| column.width.is_none()) => "hcbfw",
            (_, "bbcode_fluxbb" | "bbcode_phpbb") => "c",
            (Family::Plain, _) | (_, "typst" | "haddock") => "chfb",
            (_, "icml" | "fb2") => "hbfc",
            (_, name) if name.starts_with("jats") => "hbfc",
            (Family::Asciidoc, _) => "cbhf",
            (_, "tei" | "xwiki") => "hbf",
            (_, "zimwiki") => "cbf",
            _ => "chbf",
        };
        for part in order.chars() {
            match part {
                'c' => self.blocks(&table.caption.long),
                'h' => self.rows(&table.head.rows),
                'b' => {
                    for body in &table.bodies {
                        self.rows(&body.intermediate_head);
                        self.rows(&body.body_rows);
                    }
                }
                'f' => self.rows(&table.foot.rows),
                _ => self.columns(table),
            }
        }
        // Vimdoc writes the cells, and then finds that it has no such table.
        let has_blocks = cells(table).any(|cell| {
            let is_plain = |block: &Block| matches!(block, Block::Plain(_));
            !cell.blocks.iter().all(is_plain) && !matches!(cell.blocks.as_slice(), [Block::Para(_)])
        });
        if self.writer == "vimdoc" && (has_spans || has_blocks) {
            self.notices.push(Notice::Table(Box::new(table.clone())));
        }
    }

    fn columns(&mut self, table: &'a Table) {
        let rows: Vec<&Row> = table
            .head
            .rows
            .iter()
            .chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
            )
            .chain(&table.foot.rows)
            .collect();
        for column in 0..table.columns.len() {
            for cell in rows.iter().filter_map(|row| row.cells.get(column)) {
                self.blocks(&cell.blocks);
            }
        }
    }

    fn rows(&mut self, rows: &'a [Row]) {
        for cell in rows.iter().flat_map(|row| &row.cells) {
            self.blocks(&cell.blocks);
        }
    }

    fn inlines(&mut self, inlines: &'a [Inline]) {
        for inline in inlines {
            match inline {
                Inline::Underline(content) => {
                    let times = if self.family == Family::Markua { 2 } else { 1 };
                    (0..times).for_each(|_| self.inlines(content));
                }
                Inline::Emph(content)
                | Inline::Strong(content)
                | Inline::Strikeout(content)
                | Inline::Superscript(content)
                | Inline::Subscript(content)
                | Inline::SmallCaps(content)
                | Inline::Quoted(_, content) => self.inlines(content),
                Inline::Span(attr, content) => {
                    self.language(attr);
                    self.inlines(content);
                }
                Inline::Link(_, content, _) => {
                    if !matches!(self.writer, "zimwiki" | "haddock") {
                        self.inlines(content);
                    }
                }
                Inline::Cite(citations, content) => match self.writer {
                    "typst" | "org" => {
                        for citation in citations {
                            if self.writer == "org" {
                                self.inlines(&citation.prefix);
                            }
                            self.inlines(&citation.suffix);
                        }
                    }
                    _ => self.inlines(content),
                },
                Inline::Image(_, description, target) => {
                    self.load(&target.url);
                    self.leave_out(inline, &target.url);
                    if !self.hides_description(&target.url) {
                        (0..self.descriptions()).for_each(|_| self.inlines(description));
                    }
                    self.replace(description);
                }
                Inline::Note(content) => match self.notes {
                    Notes::InPlace => self.blocks(content),
                    Notes::OneParagraph => {
                        if let [Block::Para(_) | Block::Plain(_)] = content.as_slice() {
                            self.blocks(content);
                        }
                    }
                    Notes::AtEnd | Notes::AfterBlock => self.waiting_notes.push(content),
                },
                Inline::RawInline(format, text) => {
                    if !self.keeps_inline(format, text) {
                        self.notices
                            .push(Notice::RawInline(format.clone(), text.clone()));
                    }
                }
                Inline::Str(_)
                | Inline::Code(..)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Math(..) => {}
            }
        }
    }

    /// Remember an image that reStructuredText defines below the text, once
    /// also if the text around it is written twice.
    fn replace(&mut self, description: &'a [Inline]) {
        if self.writer == "rst" && self.defined.insert(description.as_ptr()) {
            self.replaced.push(description);
        }
    }

    /// How often the description of an image in the text is written.
    fn descriptions(&self) -> usize {
        if self.in_html {
            return 0;
        }
        match (self.family, self.writer) {
            (
                Family::Markdown
                | Family::CommonMark
                | Family::Plain
                | Family::Markua
                | Family::Ipynb,
                _,
            ) => 2,
            (Family::Docx | Family::Asciidoc, _)
            | (
                _,
                "odt" | "fodt" | "rst" | "man" | "texinfo" | "mediawiki" | "textile" | "ansi"
                | "dokuwiki" | "tei" | "xwiki" | "zimwiki" | "pptx" | "t2t" | "bbcode_fluxbb",
            ) => 1,
            _ => 0,
        }
    }

    fn language(&mut self, attr: &Attr) {
        if let Some(tag) = language_of(attr)
            && !is_language(tag)
        {
            self.languages.push(tag.to_owned());
        }
    }

    fn has_file(&self, address: &str) -> bool {
        self.files.is_some_and(|files| files.has(address))
    }

    /// Whether the writer shows the image and so leaves its description out.
    fn hides_description(&self, address: &str) -> bool {
        matches!(self.writer, "docx" | "odt" | "fodt") && self.has_file(address)
    }

    /// TeX reads no image from its address.
    fn leave_out(&mut self, image: &Inline, address: &str) {
        if self.family == Family::Latex && address.starts_with("data:") {
            self.notices
                .push(Notice::LeftOutImage(Box::new(image.clone())));
        }
    }

    fn load(&mut self, address: &'a str) {
        let notice = || Notice::Image(address.to_owned());
        match self.writer {
            "fb2" => self.images.push(notice()),
            "icml" => self.notices.push(notice()),
            // Extracted files are not read before the text.
            "docx"
                if self
                    .files
                    .is_some_and(|files| files.extracted.contains(address))
                    && self.known.insert(address) =>
            {
                self.notices.push(notice());
            }
            _ => {}
        }
    }

    fn keeps_block(&self, format: &str, text: &str) -> bool {
        // These leave raw blocks out without a word.
        matches!(self.writer, "rst" | "docx" | "fb2")
            || self.keeps(format, text)
            || self.writer == "org" && format.eq_ignore_ascii_case("html")
            || self.family == Family::CommonMark && is_html(format)
    }

    fn keeps_inline(&self, format: &str, text: &str) -> bool {
        let is_reference = matches!(self.options.math_method, Some(MathMethod::MathJax { .. }))
            && matches!(self.family, Family::Html | Family::Slides | Family::Epub)
            && is_tex(format)
            && (text.starts_with("\\ref{") || text.starts_with("\\eqref{"));
        is_reference || self.keeps(format, text)
    }

    /// Whether the writer takes raw text of this format.
    fn keeps(&self, format: &str, text: &str) -> bool {
        let format = format.to_ascii_lowercase();
        let format = format.as_str();
        let is_on = |name: &str| self.extensions.has(name);
        let (family, writer) = if self.in_html {
            (Family::Html, "html")
        } else {
            (self.family, self.writer)
        };
        match (family, writer) {
            (Family::Html | Family::Slides | Family::Epub, writer) => match format {
                "html" | "html4" | "s5" | "slidy" | "slideous" | "dzslides" | "revealjs" => true,
                "html5" => !matches!(writer, "html4" | "s5" | "slidy" | "slideous" | "epub2"),
                "epub" => self.family == Family::Epub,
                "epub2" | "epub3" => format == writer || format == "epub3" && writer == "epub",
                _ => {
                    !matches!(self.options.math_method, Some(MathMethod::GladTeX { .. }))
                        && crate::html::is_math_environment(format, text)
                }
            },
            (Family::Latex, writer) => is_tex(format) || format == "beamer" && writer == "beamer",
            (_, "context") => matches!(format, "tex" | "context"),
            (_, "texinfo") => is_tex(format) || format == "texinfo",
            (_, "org") => is_tex(format) || format == "org",
            (_, "rst") => is_tex(format) || format == "rst",
            (Family::Markdown | Family::CommonMark | Family::Ipynb | Family::Plain, _)
                if is_on("raw_attribute") =>
            {
                true
            }
            (Family::Markdown | Family::Ipynb, _) => {
                is_on("raw_html") && is_html(format)
                    || is_on("raw_tex") && is_tex(format)
                    || format.starts_with("markdown")
            }
            (Family::Plain, _) => {
                is_on("raw_html") && is_html(format)
                    || is_on("raw_tex") && is_tex(format)
                    || format == "plain"
            }
            (Family::CommonMark, _) => {
                is_on("raw_html") && is_html(format)
                    || matches!(format, "markdown" | "commonmark" | "commonmark_x" | "gfm")
            }
            (Family::Asciidoc, _) => format == "asciidoc",
            (Family::OpenDocument, _) => format == "opendocument",
            (Family::Docx, _) | (_, "pptx") => format == "openxml",
            (_, "docbook" | "docbook4" | "docbook5") => matches!(format, "docbook" | "html"),
            (_, "mediawiki" | "textile" | "zimwiki") => format == self.writer || format == "html",
            (_, "t2t") => matches!(format, "html" | "txt2tags"),
            (_, "opml") => {
                is_html(format)
                    || matches!(
                        format,
                        "s5" | "slidy" | "slideous" | "dzslides" | "revealjs"
                    )
            }
            (
                _,
                "typst" | "icml" | "man" | "ms" | "rtf" | "dokuwiki" | "tei" | "vimdoc" | "xwiki"
                | "haddock",
            ) => format == self.writer,
            (_, name) if name.starts_with("jats") => format == "jats",
            (_, name) if name.starts_with("bbcode") => format == "bbcode",
            (Family::Markua, _) | (_, "ansi" | "fb2") => false,
            // Interchange formats take everything.
            _ => true,
        }
    }
}

/// The attributes of an image that is all the content of a figure.
fn single_image(content: &[Block]) -> Option<&Attr> {
    match content {
        [Block::Plain(content) | Block::Para(content)] => match content.as_slice() {
            [Inline::Image(attr, ..)] => Some(attr),
            _ => None,
        },
        _ => None,
    }
}

fn cells(table: &Table) -> impl Iterator<Item = &Cell> {
    let bodies = table.bodies.iter();
    let bodies = bodies.flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows));
    let rows = table.head.rows.iter().chain(bodies).chain(&table.foot.rows);
    rows.flat_map(|row| &row.cells)
}

/// Whether a cell is at most one line of text.
fn is_line(blocks: &[Block]) -> bool {
    match blocks {
        [] => true,
        [Block::Plain(content) | Block::Para(content)] => !content.contains(&Inline::LineBreak),
        _ => false,
    }
}

fn is_html(format: &str) -> bool {
    ["html", "html4", "html5"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

fn is_tex(format: &str) -> bool {
    ["tex", "latex"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::{
        HashSet, ImageFiles, Notice, Walk, invalid_language, language_warnings, of_writer,
        shown_table,
    };
    use crate::registry::FormatOptions;
    use folio_core::model::{
        Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, MetaValue, Row, Table,
        TableBody, TableFoot, TableHead, Target,
    };
    use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};

    fn raw(name: &str) -> Inline {
        Inline::RawInline("foo".into(), name.into())
    }

    fn document() -> Document {
        let note = vec![
            Block::Para(vec![raw("note")]),
            Block::RawBlock("foo".into(), "block".into()),
        ];
        let target = Target {
            url: "u".into(),
            title: String::new(),
        };
        let mut document = Document {
            blocks: vec![
                Block::RawBlock("html".into(), "kept".into()),
                Block::Header(1, Attr::empty(), vec![raw("heading")]),
                Block::Para(vec![
                    Inline::Note(note),
                    raw("text"),
                    Inline::Image(Attr::empty(), vec![raw("label")], target),
                ]),
            ],
            ..Document::empty()
        };
        document
            .metadata
            .insert("title".into(), MetaValue::Inlines(vec![raw("title")]));
        document
    }

    fn context() -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: ResourceQuotas::default(),
            source: None,
        })
        .unwrap()
    }

    fn order_with(
        document: &Document,
        writer: &str,
        options: &FormatOptions,
        files: &ImageFiles,
    ) -> String {
        let notices = of_writer(document, writer, options, &context(), files);
        let names = notices.iter().map(|notice| match notice {
            Notice::RawBlock(_, text) | Notice::RawInline(_, text) => text.as_str(),
            Notice::Image(address) => address,
            Notice::NoLanguage => "<lang>",
            Notice::NoTitle(_) => "<title>",
            _ => unreachable!(),
        });
        names.collect::<Vec<_>>().join(" ")
    }

    fn order(writer: &str, options: &FormatOptions) -> String {
        order_with(&document(), writer, options, &ImageFiles::default())
    }

    #[test]
    fn raw_text_is_named_in_the_order_of_the_writer() {
        let part = FormatOptions::default();
        for (writer, expected) in [
            ("html", "heading note block text"),
            ("latex", "kept heading note block text"),
            ("man", "title kept heading text label note block"),
            ("ms", "title kept heading heading text note block"),
            ("rst", "title heading text label note label"),
            ("odt", "u title kept heading note block text label"),
            ("docx", "u title heading note text label title"),
            ("asciidoc", "kept heading text label"),
            ("fb2", "title title heading note text u"),
            ("json", ""),
        ] {
            assert_eq!(order(writer, &part), expected, "{writer}");
        }
        let page = FormatOptions {
            standalone: true,
            table_of_contents: true,
            ..FormatOptions::default()
        };
        assert_eq!(
            order("html", &page),
            "title heading heading note block text <lang> <title>"
        );
    }

    #[test]
    fn an_image_that_is_shown_has_no_description() {
        let options = FormatOptions::default();
        let carried = ImageFiles {
            carried: HashSet::from(["u".to_owned()]),
            ..ImageFiles::default()
        };
        assert_eq!(
            order_with(&document(), "odt", &options, &carried),
            "u title kept heading note block text"
        );
        assert_eq!(carried.file("u"), None);
        let extracted = ImageFiles {
            extracted: HashSet::from(["u".to_owned()]),
            ..carried
        };
        assert_eq!(
            order_with(&document(), "docx", &options, &extracted),
            "title heading note text u title"
        );
        assert_eq!(extracted.file("u"), Some(("u".into(), "u".into())));
    }

    #[test]
    fn images_are_read_in_the_order_of_the_document() {
        let image = |address: &str, description| {
            let target = Target {
                url: address.into(),
                title: String::new(),
            };
            Inline::Image(Attr::empty(), description, target)
        };
        let mut document = Document::empty();
        document.blocks = vec![Block::Para(vec![
            image("outer", vec![image("inner", Vec::new())]),
            image("./sub/../title", Vec::new()),
            image("outer", Vec::new()),
        ])];
        let title = MetaValue::Inlines(vec![image("title", Vec::new())]);
        document.metadata.insert("title".into(), title);
        let options = FormatOptions::default();
        let files = ImageFiles {
            carried: ["outer", "inner", "title", "./sub/../title"]
                .map(str::to_owned)
                .into(),
            ..ImageFiles::default()
        };
        let order = |writer| order_with(&document, writer, &options, &files);
        assert_eq!(order("docx"), "title inner outer");
        assert_eq!(order("epub"), "title inner outer ./sub/../title");
        assert_eq!(order("odt"), "title inner outer ./sub/../title outer");
        assert_eq!(order("ipynb"), "inner outer ./sub/../title outer");
        assert_eq!(order("fb2"), "outer ./sub/../title outer title title");
    }

    #[test]
    fn languages_that_are_none_or_have_no_terms_get_a_warning() {
        let tag = |tag: &str| MetaValue::String(tag.into());
        for valid in ["en", "en_US", "abcdefgh", "en-", "en US", "xx-YY", ""] {
            assert_eq!(invalid_language(&tag(valid)), None, "{valid}");
        }
        for wrong in ["e", "x-foo", "abcdefghi", "en.UTF-8", "en1", " en"] {
            let warning = invalid_language(&tag(wrong)).unwrap();
            assert!(warning.starts_with(&format!("Invalid 'lang' value '{wrong}'.\n")));
        }
        let counts = |lang: &str| {
            let mut document = Document::empty();
            document.metadata.insert("lang".into(), tag(lang));
            ["html", "docx", "odt", "latex", "chunkedhtml", "plain"]
                .map(|writer| language_warnings(&document, writer, &FormatOptions::default()).len())
        };
        assert_eq!(counts("de"), [0; 6]);
        assert_eq!(counts("e"), [1, 3, 2, 1, 2, 0]);
        assert_eq!(counts("english"), [2, 2, 0, 0, 4, 0]);
        assert_eq!(counts("gu"), [1, 1, 0, 0, 2, 0]);
    }

    #[test]
    fn books_name_the_raw_text_of_each_page() {
        let heading = |level, name| Block::Header(level, Attr::empty(), vec![raw(name)]);
        let mut document = Document::empty();
        document.blocks = vec![
            Block::Para(vec![raw("p")]),
            heading(1, "a"),
            heading(2, "b"),
            Block::Para(vec![raw("q")]),
        ];
        let title = MetaValue::Inlines(vec![Inline::Str("T".into()), raw("title")]);
        document.metadata.insert("title".into(), title);
        let options = FormatOptions {
            toc_depth: 3,
            ..FormatOptions::default()
        };
        let order = |writer| order_with(&document, writer, &options, &ImageFiles::default());
        assert_eq!(order("epub"), "title title title p a a b q title b a title");
        assert_eq!(
            order("chunkedhtml"),
            "a b title a b p a b q title <lang> title p <lang> title a b q <lang>"
        );
    }

    #[test]
    fn a_table_that_a_writer_cannot_hold_is_named_in_one_line() {
        let cell = |blocks| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks,
        };
        let row = Row {
            attr: Attr::empty(),
            cells: vec![cell(vec![
                Block::Para(vec![raw("x")]),
                Block::Para(vec![Inline::Str("a, [b] \"  c".into())]),
            ])],
        };
        let table = Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: vec![ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            }],
            head: TableHead {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: vec![row],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        };
        let mut document = Document::empty();
        document.blocks = vec![Block::Table(Box::new(table))];
        let options = FormatOptions::default();
        let notices = |writer| Walk::new(writer, &options).document(&document);
        let raw_text = Notice::RawInline("foo".into(), "x".into());
        assert_eq!(notices("commonmark_x"), std::slice::from_ref(&raw_text));
        assert_eq!(notices("markdown"), []);
        let markua = notices("markua");
        let [Notice::Table(table)] = markua.as_slice() else {
            panic!("{markua:?}");
        };
        assert_eq!(
            shown_table(table),
            "Table (\"\",[],[]) (Caption Nothing []) [(AlignDefault,ColWidthDefault)] \
             (TableHead (\"\",[],[]) []) [TableBody (\"\",[],[]) (RowHeadColumns 0) [] \
             [Row (\"\",[],[]) [Cell (\"\",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) \
             [Para [RawInline (Format \"foo\") \"x\"],Para [Str \"a, [b] \\\"  c\"]]]]] \
             (TableFoot (\"\",[],[]) [])"
        );
        assert_eq!(notices("vimdoc").len(), 2);
    }

    #[test]
    fn markdown_ends_a_raw_block_before_another_paragraph() {
        let raw_block = || Block::RawBlock("foo".into(), "x".into());
        let document = Document {
            blocks: vec![raw_block(), raw_block(), Block::Para(vec![])],
            ..Document::empty()
        };
        let options = FormatOptions::default();
        let notice = |text: &str| Notice::RawBlock("foo".into(), text.into());
        assert_eq!(
            Walk::new("gfm", &options).document(&document),
            [notice("x"), notice("x\n")]
        );
        assert_eq!(Walk::new("markdown", &options).document(&document), []);
    }
}
