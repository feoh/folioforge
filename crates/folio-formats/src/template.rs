//! Pandoc's template language and the documents built with it.
//!
//! A writer renders the metadata of a document in its own markup, adds its
//! variables and hands over the body; see [`context`] and [`fill`].

mod parser;
mod render;
mod value;

use crate::layout::{Doc, Node, styles};
use crate::passes::SectionEntry;
use crate::registry::{FormatError, FormatOptions};
use folio_core::model::{Attr, Block, Document, Inline, MetaValue, Target};
use folio_core::named_file::{self, FetchError, NamedFile};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
pub use value::{FragmentWriter, TemplateContext, TemplateValue, words};

const MAX_TEMPLATE_BYTES: u64 = 16 * 1024 * 1024;

/// What is wrong with a template.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateFault {
    /// The template or a partial is not there.
    Missing,
    /// A file to include is not there.
    MissingInclude,
    Syntax,
    /// It would have to be fetched, which is never done.
    Remote,
    /// The file is not UTF-8.
    Encoding,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemplateError {
    pub message: String,
    pub fault: TemplateFault,
}

impl TemplateError {
    fn new(message: impl Into<String>) -> Self {
        Self::with_fault(TemplateFault::Other, message)
    }

    fn with_fault(fault: TemplateFault, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fault,
        }
    }
}

impl fmt::Display for TemplateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}
impl std::error::Error for TemplateError {}

/// A parsed template, with its partials.
#[derive(Clone, Debug)]
pub struct Template {
    parts: Vec<parser::Part>,
}

impl Template {
    /// Parse a template; `partial` finds the source of a partial by name.
    pub fn parse(
        source: &str,
        partial: &dyn Fn(&str) -> Result<String, TemplateError>,
    ) -> Result<Self, TemplateError> {
        Ok(Self {
            parts: parser::parse(source, partial)?,
        })
    }

    pub fn render(&self, context: TemplateContext) -> Result<Doc, TemplateError> {
        render::render(&self.parts, context.into_value())
    }
}

/// Pandoc's own templates and their partials, by file name.
pub(crate) const BUNDLED: &[(&str, &str)] = {
    macro_rules! templates {
        ($($name:literal),* $(,)?) => {
            &[$(($name, include_str!(concat!("../templates/", $name)))),*]
        };
    }
    templates![
        "affiliations.jats",
        "after-header-includes.latex",
        "article.jats_publishing",
        "default.chunkedhtml",
        "default.docbook4",
        "default.docbook5",
        "default.dzslides",
        "default.epub2",
        "default.epub3",
        "default.html4",
        "default.html5",
        "default.icml",
        "default.jats_archiving",
        "default.jats_articleauthoring",
        "default.jats_publishing",
        "default.opendocument",
        "default.openxml",
        "default.opml",
        "default.revealjs",
        "default.s5",
        "default.slideous",
        "default.slidy",
        "default.tei",
        "styles.citations.html",
        "styles.html",
        "common.latex",
        "default.ansi",
        "default.asciidoc",
        "default.bbcode",
        "default.beamer",
        "default.biblatex",
        "default.bibtex",
        "default.commonmark",
        "default.context",
        "default.djot",
        "default.dokuwiki",
        "default.haddock",
        "default.jira",
        "default.latex",
        "default.man",
        "default.markdown",
        "default.markua",
        "default.mediawiki",
        "default.ms",
        "default.muse",
        "default.org",
        "default.plain",
        "default.rst",
        "default.rtf",
        "default.t2t",
        "default.texinfo",
        "default.textile",
        "default.typst",
        "default.vimdoc",
        "default.xwiki",
        "default.zimwiki",
        "document-metadata.latex",
        "font-settings.latex",
        "fonts.latex",
        "hypersetup.latex",
        "passoptions.latex",
        "template.typst",
    ]
};

fn bundled(name: &str) -> Option<&'static str> {
    BUNDLED
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, text)| *text)
}

/// The text of the default template of a format, with its partials unresolved.
/// `is_writer` tells whether there is such a writer.
pub fn default_template(format: &str, is_writer: bool) -> Result<&'static str, TemplateError> {
    let own = bundled(&format!("default.{format}"));
    let shared = || bundled(&format!("default.{}", template_format(format)));
    own.or_else(|| shared().filter(|_| is_writer))
        .ok_or_else(|| {
            let name = match format {
                "" => "default".to_owned(),
                _ => format!("default.{format}"),
            };
            TemplateError::with_fault(
                TemplateFault::Missing,
                format!("Could not find data file 'templates/{name}'"),
            )
        })
}

/// The format whose default template `format` uses.
fn template_format(format: &str) -> &str {
    match format {
        "html" => "html5",
        "docbook" => "docbook5",
        "epub" => "epub3",
        "docx" => "openxml",
        "odt" | "fodt" => "opendocument",
        "jats" => "jats_archiving",
        "gfm" | "commonmark_x" => "commonmark",
        "asciidoctor" | "asciidoc_legacy" => "asciidoc",
        _ if format.starts_with("markdown") => "markdown",
        _ if format.starts_with("bbcode") => "bbcode",
        _ => format,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateOptions {
    pub template: Option<PathBuf>,
    /// The text of `template` if that is a pipe, which can be read only once.
    pub piped_template: Option<String>,
    pub data_dir: Option<PathBuf>,
    /// Metadata that replaces the document's.
    pub metadata: Vec<(String, MetaValue)>,
    pub variables: TemplateContext,
    pub in_header: Vec<PathBuf>,
    pub before_body: Vec<PathBuf>,
    pub after_body: Vec<PathBuf>,
    /// Directories to look in for the template and the included files before
    /// the working directory.
    pub resource_paths: Vec<PathBuf>,
    pub language: Option<String>,
}

impl TemplateOptions {
    /// Whether the chosen template, or the default one that a `standalone`
    /// document in the format uses, and the included files can be loaded.
    pub fn check(&self, format: &str, standalone: bool) -> Result<(), TemplateError> {
        let has_template = self.template.is_some()
            || standalone && self.read(&default_path(format), false)?.is_some();
        if has_template {
            self.load(format)?;
        }
        let included = self.before_body.iter();
        let included = included.chain(&self.after_body).chain(&self.in_header);
        for name in included.filter(|name| !self.is_piped(name)) {
            self.read_included(name)?;
        }
        Ok(())
    }

    /// Whether the file can be read only once.
    fn is_piped(&self, name: &Path) -> bool {
        let NamedFile::Path(path) = NamedFile::of_option(name) else {
            return false;
        };
        fs::metadata(path).is_ok_and(|file| !file.is_file() && !file.is_dir())
    }

    /// Read the template now if it is a pipe, as in `--template <(COMMAND)`.
    pub fn read_piped_template(&mut self) -> Result<(), TemplateError> {
        if let Some(name) = &self.template
            && self.is_piped(name)
        {
            self.piped_template = self.read(name, true)?;
        }
        Ok(())
    }

    /// The template the user chose, or the default one of the format. One with
    /// a mistake counts as missing if its name lacks an extension: Pandoc then
    /// tries the name with that of the format.
    pub fn load(&self, format: &str) -> Result<Template, TemplateError> {
        let Some(chosen) = &self.template else {
            return self.load_named(&default_path(format), format);
        };
        self.load_named(chosen, format).or_else(|error| {
            if chosen.extension().is_some() {
                return Err(error);
            }
            let mut name = chosen.clone().into_os_string();
            name.push(format!(".{format}"));
            self.load_named(Path::new(&name), format)
                .map_err(|second| match error.fault {
                    TemplateFault::Syntax if second.fault == TemplateFault::Missing => {
                        TemplateError::with_fault(
                            TemplateFault::Missing,
                            format!("Error compiling template {}: {error}", chosen.display()),
                        )
                    }
                    _ => second,
                })
        })
    }

    fn load_named(&self, name: &Path, format: &str) -> Result<Template, TemplateError> {
        let own_text = |source: String| match format {
            "ansi" => styles::neutral(&source),
            _ => source,
        };
        let is_chosen = self.template.is_some();
        let source = self.read(name, is_chosen)?.ok_or_else(|| not_found(name))?;
        Template::parse(&own_text(source), &|partial| {
            let mut path = name.with_file_name(partial);
            if path.extension().is_none()
                && let Some(extension) = name.extension()
            {
                path.set_extension(extension);
            }
            self.read(&path, is_chosen)?
                .map(own_text)
                .ok_or_else(|| not_found(&path))
        })
    }

    /// A partial for a template that is not a file.
    pub fn partial(&self, name: &str) -> Result<String, TemplateError> {
        self.read(Path::new(name), false)?
            .ok_or_else(|| not_found(Path::new(name)))
    }

    /// Look for a template at its own path or address if `local`, then by its
    /// file name in the data directories and among Pandoc's templates.
    fn read(&self, path: &Path, local: bool) -> Result<Option<String>, TemplateError> {
        if local
            && let Some(text) = &self.piped_template
            && self.template.as_deref() == Some(path)
        {
            return Ok(Some(text.clone()));
        }
        if local {
            match named_file::fetch(path, &self.resource_paths, MAX_TEMPLATE_BYTES) {
                Err(FetchError::Missing(_)) => {}
                result => return text_of(path, result).map(Some),
            }
        }
        let Some(name) = path.file_name() else {
            return Ok(None);
        };
        let shared = std::env::var_os("PANDOC_DATA_DIRS").unwrap_or_default();
        let directories = self
            .data_dir
            .iter()
            .cloned()
            .chain(std::env::split_paths(&shared).filter(|path| path.is_absolute()));
        for directory in directories {
            let candidate = directory.join("templates").join(name);
            if candidate.is_file() {
                return read_text(&candidate).map(Some);
            }
        }
        Ok(name.to_str().and_then(bundled).map(str::to_owned))
    }

    /// The options for a writer that puts marks of styles into the text: those
    /// of the user hold none. Included files become variables.
    pub(crate) fn without_marks(&self) -> Result<Self, TemplateError> {
        let neutral = |mut doc: Doc| {
            for node in doc.nodes_mut() {
                if let Node::Text(text) = node {
                    *text = styles::neutral(text);
                }
            }
            doc
        };
        Ok(Self {
            variables: self.user_variables()?.map_text(&neutral),
            in_header: Vec::new(),
            before_body: Vec::new(),
            after_body: Vec::new(),
            ..self.clone()
        })
    }

    fn read_included(&self, name: &Path) -> Result<String, TemplateError> {
        let content = named_file::fetch(name, &self.resource_paths, MAX_TEMPLATE_BYTES);
        text_of(name, content)
    }

    fn user_variables(&self) -> Result<TemplateContext, TemplateError> {
        let mut variables = self.variables.clone();
        for (name, paths) in [
            ("header-includes", &self.in_header),
            ("include-before", &self.before_body),
            ("include-after", &self.after_body),
        ] {
            let mut included = Vec::with_capacity(paths.len());
            for path in paths {
                included.push(self.read_included(path)?);
            }
            if !included.is_empty() {
                variables.extend(name, included);
            }
        }
        if let Some(language) = &self.language {
            variables.insert("lang", language.as_str());
        }
        Ok(variables)
    }
}

fn not_found(path: &Path) -> TemplateError {
    let name = path.file_name().unwrap_or(path.as_os_str());
    TemplateError::with_fault(
        TemplateFault::Missing,
        format!(
            "Could not find data file 'templates/{}'",
            name.to_string_lossy()
        ),
    )
}

fn default_path(format: &str) -> PathBuf {
    PathBuf::from(format!("default.{}", template_format(format)))
}

/// Read a file of the user's data directories.
fn read_text(path: &Path) -> Result<String, TemplateError> {
    text_of(path, named_file::read(path, MAX_TEMPLATE_BYTES))
}

/// The text of a file that was read.
fn text_of(path: &Path, content: Result<Vec<u8>, FetchError>) -> Result<String, TemplateError> {
    let name = path.display();
    let bytes = content.map_err(|error| match error {
        FetchError::Remote => TemplateError::with_fault(
            TemplateFault::Remote,
            format!("Could not fetch {name}: only local files are read"),
        ),
        // Pandoc opens an absolute path itself, so that is an ordinary failure.
        FetchError::Missing(path) if path.is_absolute() || path.starts_with("/") => {
            TemplateError::new(format!("{}: there is no such file", path.display()))
        }
        FetchError::Missing(path) => TemplateError::with_fault(
            TemplateFault::MissingInclude,
            format!("File '{}' not found in resource path", path.display()),
        ),
        FetchError::TooLarge => TemplateError::new(format!("{name} is too large")),
        FetchError::Unreadable(error) => TemplateError::new(format!("cannot read {name}: {error}")),
    })?;
    let text = String::from_utf8(bytes).map_err(|error| {
        let start = error.utf8_error().valid_up_to();
        // A byte that can start a character is not wrong itself, but the one
        // that does not continue it.
        let is_lead = matches!(error.as_bytes()[start], 0xc2..=0xf4);
        let cut_short = error.utf8_error().error_len().filter(|_| is_lead);
        let offset = start + cut_short.unwrap_or(0);
        TemplateError::with_fault(
            TemplateFault::Encoding,
            format!(
                "UTF-8 decoding error in '{}' at byte offset {offset} ({:x}).\n\
                 The input must be a UTF-8 encoded text.",
                path.display(),
                error.as_bytes()[offset]
            ),
        )
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(text.replace("\r\n", "\n"))
}

/// Whether the output is a complete document made from a template.
pub fn is_wanted(options: &FormatOptions) -> bool {
    let template = &options.template;
    options.standalone
        || template.template.is_some()
        || !template.in_header.is_empty()
        || !template.before_body.is_empty()
        || !template.after_body.is_empty()
}

/// Implement [`FragmentWriter`] with the `inlines` and `blocks` methods that a
/// renderer already has, which return a `Doc` or, for `text`, a string.
macro_rules! fragment_writer {
    ($renderer:ty) => {
        $crate::template::fragment_writer!($renderer, $crate::layout::Doc::from);
    };
    ($renderer:ty, text) => {
        $crate::template::fragment_writer!($renderer, |text: String| $crate::layout::text(&text));
    };
    ($renderer:ty, $convert:expr) => {
        impl $crate::template::FragmentWriter for $renderer {
            fn inlines(
                &mut self,
                inlines: &[folio_core::model::Inline],
            ) -> Result<$crate::layout::Doc, $crate::registry::FormatError> {
                Ok($convert(<$renderer>::inlines(self, inlines)))
            }
            fn blocks(
                &mut self,
                blocks: &[folio_core::model::Block],
            ) -> Result<$crate::layout::Doc, $crate::registry::FormatError> {
                Ok($convert(<$renderer>::blocks(self, blocks)))
            }
        }
    };
}
pub(crate) use fragment_writer;

/// The variables for a document that is made from a template; `None` if only
/// its body is wanted.
pub fn begin(
    document: &Document,
    options: &FormatOptions,
    writer: &mut dyn FragmentWriter,
) -> Result<Option<TemplateContext>, FormatError> {
    is_wanted(options)
        .then(|| context(document, options, writer))
        .transpose()
}

/// Fill the template in if there are variables for it; otherwise lay out the
/// body and end it with one line end.
pub fn finish(
    format: &str,
    options: &FormatOptions,
    variables: Option<TemplateContext>,
    body: Doc,
) -> Result<String, FormatError> {
    if let Some(variables) = variables {
        return fill(format, options, variables, body);
    }
    let mut output = body.render(crate::layout::blocks::wrap_columns(options));
    if !output.ends_with('\n') {
        output.push('\n');
    }
    Ok(output)
}

/// A metadata field that is text of a single paragraph.
pub fn line_field(document: &Document, name: &str) -> Vec<Inline> {
    document
        .metadata
        .get(name)
        .and_then(value_line)
        .unwrap_or_default()
}

/// The authors that are text. A lone author given as blocks is none, though
/// a list may have authors of a single paragraph.
pub fn authors(document: &Document) -> Vec<Vec<Inline>> {
    let Some(value) = document.metadata.get("author") else {
        return Vec::new();
    };
    let is_listed = matches!(value, MetaValue::List(_));
    author_values(value)
        .into_iter()
        .filter_map(value_line)
        .filter(|author| is_listed || !author.is_empty() || matches!(value, MetaValue::String(_)))
        .collect()
}

/// The values that are names of authors, in the order of Pandoc, which goes by
/// the kind of value first. A name is a single line of text, and a block counts
/// only inside a list.
pub(crate) fn author_values(value: &MetaValue) -> Vec<&MetaValue> {
    let values = match value {
        MetaValue::List(values) => values.as_slice(),
        MetaValue::Blocks(_) => &[],
        other => std::slice::from_ref(other),
    };
    let kind = |value: &MetaValue| match value {
        MetaValue::Inlines(_) => Some(0),
        MetaValue::Blocks(blocks) => match blocks.as_slice() {
            [Block::Plain(_)] => Some(1),
            [Block::Para(_)] => Some(2),
            _ => None,
        },
        MetaValue::String(_) => Some(3),
        MetaValue::Bool(_) | MetaValue::List(_) | MetaValue::Map(_) => None,
    };
    let mut names: Vec<_> = values
        .iter()
        .filter(|value| kind(value).is_some())
        .collect();
    names.sort_by_key(|value| kind(value));
    names
}

fn value_line(value: &MetaValue) -> Option<Vec<Inline>> {
    match value {
        // Pandoc takes the string for a single word, with its spaces.
        MetaValue::String(text) => Some(vec![Inline::Str(text.clone())]),
        MetaValue::Inlines(inlines) => Some(inlines.clone()),
        MetaValue::Blocks(blocks) => match blocks.as_slice() {
            [Block::Plain(inlines) | Block::Para(inlines)] => Some(inlines.clone()),
            _ => None,
        },
        MetaValue::Bool(_) | MetaValue::List(_) | MetaValue::Map(_) => None,
    }
}

/// Links to the headings of the document, as nested lists. Headings of the
/// class `unlisted`, what is below them and those deeper than `--toc-depth` are left out.
pub fn table_of_contents(document: &Document, options: &FormatOptions) -> Block {
    // Pandoc numbers these contents without the offset of `--number-offset`.
    let mut entries = crate::passes::build_section_outline(document, options.number_sections);
    let mut hidden = i64::MAX;
    entries.retain(|entry| {
        // An unlisted heading takes those below it along. A number brings it
        // back.
        if entry.level > hidden {
            return false;
        }
        let is_hidden = entry.unlisted && entry.number.is_none();
        hidden = if is_hidden { entry.level } else { i64::MAX };
        !is_hidden && usize::try_from(entry.level).is_ok_and(|level| level <= options.toc_depth)
    });
    Block::BulletList(contents_items(&entries))
}

fn contents_items(entries: &[SectionEntry]) -> Vec<Vec<Block>> {
    let mut items = Vec::new();
    let mut rest = entries;
    while let Some((entry, after)) = rest.split_first() {
        let count = after
            .iter()
            .take_while(|other| other.level > entry.level)
            .count();
        let (inner, following) = after.split_at(count);
        rest = following;
        let mut label = Vec::new();
        if let Some(number) = entry.number.as_ref().filter(|number| !number.is_empty()) {
            let number = number.iter().map(i64::to_string).collect::<Vec<_>>();
            let attr = Attr {
                classes: vec!["toc-section-number".to_owned()],
                ..Attr::empty()
            };
            label.push(Inline::Span(attr, vec![Inline::Str(number.join("."))]));
            label.push(Inline::Space);
        }
        label.extend(crate::html::without_links_and_notes(&entry.title));
        if !entry.identifier.is_empty() {
            let attr = Attr {
                identifier: format!("toc-{}", entry.identifier),
                ..Attr::empty()
            };
            let target = Target {
                url: format!("#{}", entry.identifier),
                title: String::new(),
            };
            label = vec![Inline::Link(attr, label, target)];
        }
        let mut item = vec![Block::Plain(label)];
        if !inner.is_empty() {
            item.push(Block::BulletList(contents_items(inner)));
        }
        items.push(item);
    }
    items
}

/// The variables from the document's metadata, in the markup of the writer,
/// and from the user. The latter win.
pub fn context(
    document: &Document,
    options: &FormatOptions,
    writer: &mut dyn FragmentWriter,
) -> Result<TemplateContext, FormatError> {
    let context = metadata_context(document, options, writer)?;
    with_user_variables(context, options)
}

/// The variables from the document's metadata alone.
pub fn metadata_context(
    document: &Document,
    options: &FormatOptions,
    writer: &mut dyn FragmentWriter,
) -> Result<TemplateContext, FormatError> {
    let mut metadata = document.metadata.clone();
    metadata.extend(options.template.metadata.iter().cloned());
    TemplateContext::from_metadata(&metadata, writer)
}

pub fn with_user_variables(
    mut context: TemplateContext,
    options: &FormatOptions,
) -> Result<TemplateContext, FormatError> {
    let json = context.json();
    let variables = options
        .template
        .user_variables()
        .map_err(|error| FormatError::new("template", error.to_string()))?;
    context.replace(variables);
    context.insert("meta-json", json);
    Ok(context)
}

/// Formats that make a table of contents by themselves when `toc` is set.
const HAVE_CONTENTS: [&str; 15] = [
    "asciidoc",
    "asciidoc_legacy",
    "asciidoctor",
    "beamer",
    "context",
    "dokuwiki",
    "latex",
    "mediawiki",
    "ms",
    "rst",
    "t2t",
    "texinfo",
    "typst",
    "xwiki",
    "zimwiki",
];

/// Formats that never wrap text, not even the breakable parts of a template.
fn wraps(format: &str) -> bool {
    !format.starts_with("bbcode")
        && !matches!(
            format,
            "dokuwiki" | "jira" | "mediawiki" | "rtf" | "t2t" | "textile" | "xwiki" | "zimwiki"
        )
}

/// Put the body and the variables into the template of the format.
pub fn fill(
    format: &str,
    options: &FormatOptions,
    mut context: TemplateContext,
    body: impl Into<Doc>,
) -> Result<String, FormatError> {
    if HAVE_CONTENTS.contains(&format) {
        context.define("toc", options.table_of_contents);
    }
    let template = options
        .template
        .load(format)
        .map_err(|error| FormatError::new(format, error.to_string()))?;
    context.define("body", body.into());
    template
        .render(context)
        .map(|doc| {
            let columns = crate::layout::blocks::wrap_columns(options);
            doc.render(columns.filter(|_| wraps(format)))
        })
        .map_err(|error| FormatError::new(format, error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{TemplateFault, TemplateOptions, TemplateValue, read_text};

    #[test]
    fn variables_and_templates_cannot_mark_styles() {
        let mut options = TemplateOptions {
            template: Some("x.ansi".into()),
            piped_template: Some("\u{1}$x$\u{6}".to_owned()),
            ..TemplateOptions::default()
        };
        options
            .variables
            .insert("x", vec!["A\u{1}B\n\n", "\u{3}\u{7}"]);
        let options = options.without_marks().unwrap();
        let expected = vec!["A\u{2401}B\n\n", "\u{2403}\u{7}"];
        assert_eq!(options.variables.value("x"), Some(&expected.into()));
        let template = options.load("ansi").unwrap();
        let mut variables = options.variables.clone();
        variables.insert("x", TemplateValue::from("y"));
        assert_eq!(
            template.render(variables).unwrap().render(None),
            "\u{2401}y\u{2406}"
        );
    }

    #[test]
    fn the_byte_that_breaks_a_character_is_named() {
        let cases: [(&[u8], &str); 9] = [
            (b"a\x80b", "1 (80)"),
            (b"caf\xe9 x", "4 (20)"),
            (b"a\xf0\x9f\x98 b", "4 (20)"),
            (b"a\xe2\x82", "1 (e2)"),
            (b"a\xc0\x80", "1 (c0)"),
            (b"a\xe0\x80\x80", "2 (80)"),
            (b"a\xed\xa0\x80", "2 (a0)"),
            (b"a\xf5\x80", "1 (f5)"),
            (b"a\xff", "1 (ff)"),
        ];
        let path = std::env::temp_dir().join(format!("folioforge-bytes-{}", std::process::id()));
        for (bytes, place) in cases {
            std::fs::write(&path, bytes).unwrap();
            let error = read_text(&path).unwrap_err();
            assert_eq!(error.fault, TemplateFault::Encoding);
            let expected = format!("at byte offset {place}.");
            assert!(error.message.contains(&expected), "{bytes:x?}: {error}");
        }
        std::fs::remove_file(path).unwrap();
    }
}
