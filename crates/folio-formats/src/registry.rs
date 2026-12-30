//! Direction-aware registry of implemented format adapters.
//!
//! The Pandoc 3.14 inventory is a compatibility target, not a list of working
//! adapters. Only formats registered here are advertised as available.
use crate::highlight::HighlightTheme;
use crate::json::{self, JsonCodecError};
use crate::repetition::CopyBudget;
use crate::table_fill::CellBudget;
use folio_core::model::Document;
use folio_core::resource::ConversionContext;
use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::{Component, Path};

mod registration_entries;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Input,
    Output,
}
impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Input => "input",
            Self::Output => "output",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputKind {
    Text,
    Binary,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtensionOverride {
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterOptions {
    /// Adapter-owned extension overrides, in command-line order.
    pub extensions: Vec<ExtensionOverride>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackChanges {
    Accept,
    Reject,
    All,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReaderOptions {
    /// Reader-specific flags, distinct from syntax-independent settings.
    pub adapter: AdapterOptions,
    /// Reader modes that depend on a standalone input document, such as a txt2tags header.
    pub standalone: bool,
    /// Preserve literal input tabs in readers that support it.
    pub preserve_tabs: bool,
    /// Tab expansion/indentation width where the reader exposes this setting.
    pub tab_stop: Option<usize>,
    /// Revision policy for supported Office readers.
    pub track_changes: Option<TrackChanges>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WriterOptions {
    /// Writer-specific flags, distinct from syntax-independent settings.
    pub math_method: Option<MathMethod>,
    pub adapter: AdapterOptions,
    /// Request a complete output document where supported.
    pub standalone: bool,
    /// Text wrapping policy.
    pub wrap: crate::writer::WrapMode,
    /// Output text width.
    pub columns: usize,
    /// Width of the indentation of lists and code in Markdown and Haddock.
    pub tab_stop: Option<usize>,
    /// Engine-specific output behavior for adapters that support it.
    pub pdf_engine: Option<String>,
    /// Syntax-highlighting policy shared by code-rendering writers.
    pub syntax_highlighting: SyntaxHighlighting,
    /// Bounded local Skylighting XML definitions, in command-line order.
    pub syntax_definition: Vec<crate::highlight::CustomSyntaxDefinition>,
    /// Include a table of contents where supported by the writer.
    pub table_of_contents: bool,
    /// Maximum heading level included in a writer-generated table of contents.
    pub toc_depth: usize,
    /// Explicit slide split level; `None` selects the format's Pandoc default.
    pub slide_level: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassOptions {
    /// Template context applied after reading and before writing.
    pub template: crate::template::TemplateOptions,
    /// Shift document heading levels after reading and before writing.
    pub shift_heading_level_by: i64,
}

/// Explicit PDF-engine options supported by a typed, non-shell allowlist.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfEngineOption {
    FileLineError,
    Synctex(bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TopLevelDivision {
    Default,
    Part,
    Chapter,
    Section,
}

impl TopLevelDivision {
    /// Position of a heading in the hierarchy part (-1), chapter (0),
    /// section (1), subsection (2) and so on, when level-one headings use
    /// this division.
    pub fn depth(self, level: i64) -> i64 {
        match self {
            Self::Part => level.max(1) - 2,
            // A level above the chapters is a part.
            Self::Chapter => level.max(0) - 1,
            Self::Section | Self::Default => level.max(1),
        }
    }
}

/// Target-specific math rendering requested for HTML and Markdown writers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MathMethod {
    Plain,
    MathML,
    WebTeX { url: String },
    Katex { url: String },
    MathJax { url: String },
    GladTeX { url: String },
}

/// Shared syntax-highlighting mode requested for code blocks.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum SyntaxHighlighting {
    /// Use the native token highlighter and the target's native code renderer.
    #[default]
    Default,
    /// Emit code without syntax highlighting or line-number decoration.
    None,
    /// Request a format's idiomatic highlighter where one is implemented.
    Idiomatic,
    /// Select one supported built-in color style.
    Style(String),
    /// Use a parsed KDE theme file.
    Theme(HighlightTheme),
}
/// Compatibility envelope used by the current adapter traits.
///
/// The CLI keeps effective settings separated as [`ReaderOptions`],
/// [`WriterOptions`] and [`PassOptions`] and projects them into this envelope
/// only at the existing adapter boundary.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IpynbOutput {
    #[default]
    Best,
    All,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormatOptions {
    /// Overrides are retained in the order supplied by the user.
    pub extensions: Vec<ExtensionOverride>,
    /// Request standalone output where the format supports it.
    pub standalone: bool,
    /// Preserve literal input tabs in readers that support it.
    pub preserve_tabs: bool,
    /// Tab expansion/indentation width where the format exposes this setting.
    pub tab_stop: Option<usize>,
    /// Wrap HTML headings and following blocks in nested section elements.
    pub section_divs: bool,
    /// Top-level division style requested for supporting writers.
    pub top_level_division: Option<TopLevelDivision>,
    /// Request Pandoc-style section numbering from supporting writers.
    pub number_sections: bool,
    /// Initial section counters, one per heading level.
    pub number_offset: Vec<i64>,
    /// Reveal list items one at a time. `None` means the target has no such
    /// notion; writers that do may also toggle it from document classes.
    pub incremental: Option<bool>,
    /// Include a list of figures in standalone output.
    pub list_of_figures: bool,
    /// Include a list of tables in standalone output.
    pub list_of_tables: bool,
    /// Jupyter notebook output MIME selection.
    pub ipynb_output: IpynbOutput,
    /// Target format used by the notebook reader's `best` MIME selection.
    pub ipynb_target_format: Option<String>,
    /// Line wrapping policy for text writers.
    pub wrap: crate::writer::WrapMode,
    /// Target terminal width for automatic wrapping.
    pub columns: usize,
    /// PDF engine selected for writers whose output changes for PDF routing.
    pub pdf_engine: Option<String>,
    /// Writer to make the engine's input with, if not the engine's usual one.
    /// The extensions are those of this writer.
    pub pdf_intermediate: Option<String>,
    /// Target-specific math rendering method.
    pub math_method: Option<MathMethod>,
    /// Explicit safe options for supported PDF engine routes.
    pub pdf_engine_options: Vec<PdfEngineOption>,
    /// Syntax-highlighting policy shared by code-rendering writers.
    pub syntax_highlighting: SyntaxHighlighting,
    /// Include a table of contents where supported by the writer.
    pub table_of_contents: bool,
    /// Maximum heading level included in a writer-generated table of contents.
    pub toc_depth: usize,
    /// Explicit slide split level; `None` selects the format's Pandoc default.
    pub slide_level: Option<u8>,
    /// Bounded local Skylighting XML definitions, in command-line order.
    pub syntax_definition: Vec<crate::highlight::CustomSyntaxDefinition>,
    /// Explicitly selected bounded local reference document for supported Office writers.
    pub reference_doc: Option<Vec<u8>>,
    /// Revision policy for supported Office readers.
    pub track_changes: Option<TrackChanges>,
    /// The LaTeX package whose commands stand for citations. Without one they
    /// are written as their text.
    pub cite_method: Option<CiteMethod>,
    /// Template, metadata, variable and include inputs for template-capable writers.
    pub template: crate::template::TemplateOptions,
    /// Settings of the formats that divide a document into several pages.
    pub book: BookOptions,
    /// The input is a bibliography for citations, so a date given as text
    /// stays apart from other dates in the metadata of the references. This is
    /// the language of the citations, which entries without one are taken in.
    pub bibliography_language: Option<String>,
    /// Put before the identifiers in HTML, DocBook, JATS, TEI and Markdown
    /// output, and before the note labels of plain text and Haddock.
    pub identifier_prefix: String,
    pub email_obfuscation: EmailObfuscation,
    /// Mark quotations up as `<q>` elements.
    pub html_q_tags: bool,
    pub reading: ReadingOptions,
    pub markup: MarkupOptions,
}

/// How HTML writers hide mail addresses from address harvesters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EmailObfuscation {
    #[default]
    None,
    /// Assemble the link in a script.
    JavaScript,
    /// Write every character as a character reference.
    References,
}

/// Settings of the readers of lightweight markup.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReadingOptions {
    /// Extension for image paths that have none.
    pub default_image_extension: String,
    /// Classes of Markdown code blocks marked by indentation.
    pub indented_code_classes: Vec<String>,
    /// Words after which a space does not break; the built-in list if `None`.
    pub abbreviations: Option<std::collections::BTreeSet<String>>,
    /// Drop HTML comments instead of keeping them as raw HTML.
    pub strip_comments: bool,
}

/// Where notes and link references go in text and HTML output.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlockPosition {
    /// After the block that refers to them.
    Block,
    /// Before the next heading.
    Section,
    #[default]
    Document,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptionPosition {
    Above,
    Below,
}

/// Choices between equivalent forms of output markup.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkupOptions {
    /// Write characters outside ASCII as escapes where the format has them.
    pub ascii: bool,
    /// Collect link targets instead of writing them in the text.
    pub reference_links: bool,
    pub reference_location: BlockPosition,
    /// `None` is the default of the format.
    pub figure_caption_position: Option<CaptionPosition>,
    /// `None` is the default of the format.
    pub table_caption_position: Option<CaptionPosition>,
    /// Underline Markdown headings of level one and two.
    pub setext_headings: bool,
    /// Write reStructuredText tables as `list-table` directives.
    pub list_tables: bool,
    /// Pixels per inch of vector images. The document's own image sizes are
    /// already adapted; see [`crate::walk::apply_dpi`].
    pub dpi: u32,
    /// Refer to images from OpenDocument packages instead of including them.
    pub link_images: bool,
}

impl Default for MarkupOptions {
    fn default() -> Self {
        Self {
            ascii: false,
            reference_links: false,
            reference_location: BlockPosition::default(),
            figure_caption_position: None,
            table_caption_position: None,
            setext_headings: false,
            list_tables: false,
            dpi: 96,
            link_images: false,
        }
    }
}

/// LaTeX packages that format citations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CiteMethod {
    Natbib,
    Biblatex,
}

impl CiteMethod {
    /// The package name, which is also its variable in templates.
    pub fn package(self) -> &'static str {
        match self {
            Self::Natbib => "natbib",
            Self::Biblatex => "biblatex",
        }
    }
}

/// How the EPUB and chunked HTML writers build their packages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BookOptions {
    /// Deepest heading level that starts a new page; 1 unless set.
    pub split_level: Option<i64>,
    /// Contents of the stylesheets, after those the document names.
    pub stylesheets: Vec<Vec<u8>>,
    /// File name pattern of the pages of chunked HTML.
    pub chunk_template: Option<String>,
    /// File name and content of the cover image.
    pub cover_image: Option<(String, Vec<u8>)>,
    /// Dublin Core elements to add to the metadata.
    pub metadata: Option<String>,
    pub omit_title_page: bool,
    /// File names and contents of fonts to embed.
    pub fonts: Vec<(String, Vec<u8>)>,
    /// Names of fonts for which there is no file.
    pub missing_fonts: Vec<String>,
    /// Directory of the package's content, `EPUB` unless set.
    pub directory: Option<String>,
}

impl FormatOptions {
    /// Whether an extension is on, given whether the format has it on by default.
    pub fn has_extension(&self, name: &str, default: bool) -> bool {
        self.extensions
            .iter()
            .rev()
            .find(|extension| extension.name == name)
            .map_or(default, |extension| extension.enabled)
    }

    /// Most formats have no highlighting of their own, and write plain code
    /// when asked for the idiomatic form.
    pub fn project_highlighting(&mut self, writer: &str) {
        // ansi has no such style either, but says so.
        let has_own = matches!(writer, "ansi" | "beamer" | "latex" | "pdf" | "revealjs");
        if self.syntax_highlighting != SyntaxHighlighting::Idiomatic || has_own {
            return;
        }
        self.syntax_highlighting = if writer == "typst" {
            SyntaxHighlighting::Default
        } else {
            SyntaxHighlighting::None
        };
    }

    /// Drop section and slide options that have no effect on `writer`, as
    /// Pandoc does. For PDF they depend on the format that the engine reads.
    pub fn project_section_options(&mut self, writer: &str) {
        if writer == "pdf" {
            return;
        }
        let html = matches!(writer, "html" | "html4" | "html5" | "chunkedhtml" | "json");
        let epub = matches!(writer, "epub" | "epub2" | "epub3");
        let slides = matches!(
            writer,
            "dzslides" | "revealjs" | "s5" | "slideous" | "slidy"
        );
        let docx = writer == "docx";
        // Templates can use these settings in any format.
        let template =
            crate::template::is_wanted(self) && !matches!(writer, "odt" | "fodt" | "opendocument");
        let jats = writer.starts_with("jats");
        let beamer = writer == "beamer";
        let latex = writer == "latex";
        let docbook = matches!(writer, "docbook" | "docbook4" | "docbook5");

        if self.number_sections {
            self.number_sections = html
                || template
                || slides
                || epub
                || jats
                || matches!(writer, "ansi" | "ms" | "docx" | "pptx");
        }
        if !self.number_sections {
            self.number_offset.clear();
        }
        if self.section_divs {
            self.section_divs = html || slides;
        }
        if !(docx || docbook || latex || beamer || matches!(writer, "context" | "tei")) {
            self.top_level_division = None;
        }
        if !(html || epub || beamer || slides || writer == "pptx") {
            self.incremental = None;
        }
        if !(docx || template) {
            self.list_of_figures = false;
            self.list_of_tables = false;
        }
        if self.slide_level.is_some() && !(beamer || slides || writer == "pptx") {
            self.slide_level = None;
        }
    }

    /// Project the shared adapter settings to the reader-owned option surface.
    pub fn reader_options(&self) -> ReaderOptions {
        ReaderOptions {
            adapter: AdapterOptions {
                extensions: self.extensions.clone(),
            },
            standalone: self.standalone,
            preserve_tabs: self.preserve_tabs,
            tab_stop: self.tab_stop,
            track_changes: self.track_changes,
        }
    }

    /// Project the shared adapter settings to the writer-owned option surface.
    pub fn writer_options(&self) -> WriterOptions {
        WriterOptions {
            adapter: AdapterOptions {
                extensions: self.extensions.clone(),
            },
            standalone: self.standalone,
            wrap: self.wrap,
            columns: self.columns,
            tab_stop: self.tab_stop,
            pdf_engine: self.pdf_engine.clone(),
            math_method: self.math_method.clone(),
            syntax_highlighting: self.syntax_highlighting.clone(),
            syntax_definition: self.syntax_definition.clone(),
            table_of_contents: self.table_of_contents,
            toc_depth: self.toc_depth,
            slide_level: self.slide_level,
        }
    }

    /// Project template context to the pass-owned option surface.
    pub fn pass_options(&self) -> PassOptions {
        PassOptions {
            template: self.template.clone(),
            shift_heading_level_by: 0,
        }
    }
}

impl From<ReaderOptions> for FormatOptions {
    fn from(options: ReaderOptions) -> Self {
        Self {
            extensions: options.adapter.extensions,
            standalone: options.standalone,
            preserve_tabs: options.preserve_tabs,
            tab_stop: options.tab_stop,
            track_changes: options.track_changes,
            ..Self::default()
        }
    }
}

impl From<WriterOptions> for FormatOptions {
    fn from(options: WriterOptions) -> Self {
        Self {
            extensions: options.adapter.extensions,
            standalone: options.standalone,
            wrap: options.wrap,
            columns: options.columns,
            tab_stop: options.tab_stop,
            pdf_engine: options.pdf_engine,
            math_method: options.math_method,
            syntax_highlighting: options.syntax_highlighting,
            syntax_definition: options.syntax_definition,
            table_of_contents: options.table_of_contents,
            toc_depth: options.toc_depth,
            slide_level: options.slide_level,
            ..Self::default()
        }
    }
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            extensions: Vec::new(),
            standalone: false,
            preserve_tabs: false,
            tab_stop: None,
            section_divs: false,
            top_level_division: None,
            number_sections: false,
            number_offset: Vec::new(),
            incremental: None,
            list_of_figures: false,
            list_of_tables: false,
            ipynb_output: IpynbOutput::default(),
            ipynb_target_format: None,
            wrap: crate::writer::WrapMode::Auto,
            columns: 72,
            pdf_engine: None,
            pdf_intermediate: None,
            math_method: None,
            pdf_engine_options: Vec::new(),
            syntax_highlighting: SyntaxHighlighting::default(),
            syntax_definition: Vec::new(),
            reference_doc: None,
            track_changes: None,
            table_of_contents: false,
            toc_depth: 3,
            slide_level: None,
            cite_method: None,
            template: crate::template::TemplateOptions::default(),
            book: BookOptions::default(),
            bibliography_language: None,
            identifier_prefix: String::new(),
            email_obfuscation: EmailObfuscation::default(),
            html_q_tags: false,
            reading: ReadingOptions::default(),
            markup: MarkupOptions::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatError {
    pub format: String,
    pub message: String,
    /// The reader refused to open a file that the input names. Pandoc exits 1,
    /// not with the reader's status, when it cannot open such a file.
    pub file_access_denied: bool,
    /// The conversion needs a file that the document names and that is not there.
    /// Pandoc exits 99.
    pub resource_missing: bool,
    /// The writer needs a file behind a URL, which is never fetched. Pandoc
    /// exits 61 when it cannot fetch one.
    pub fetch_failed: bool,
    /// Pandoc's exit status if a PDF engine is missing or fails, or if a
    /// citation style or a reference document cannot be used.
    pub engine_status: Option<i32>,
}
impl FormatError {
    pub(crate) fn new(format: &str, message: impl Into<String>) -> Self {
        Self {
            format: format.to_owned(),
            message: message.into(),
            file_access_denied: false,
            resource_missing: false,
            fetch_failed: false,
            engine_status: None,
        }
    }

    pub(crate) fn missing_resource(format: &str, name: &str) -> Self {
        // One letter before the colon is a Windows drive.
        let is_url = name.split_once(':').is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && !scheme.eq_ignore_ascii_case("file")
                && !scheme.eq_ignore_ascii_case("data")
                && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
        });
        if is_url {
            return Self {
                fetch_failed: true,
                ..Self::new(format, format!("could not fetch {name}"))
            };
        }
        let path = name.strip_prefix("file:").unwrap_or(name);
        Self {
            // Pandoc opens an absolute path itself, so its absence is an
            // ordinary failure.
            resource_missing: !(path.starts_with('/') || std::path::Path::new(path).is_absolute()),
            ..Self::new(format, format!("file '{name}' not found in resource path"))
        }
    }
}
impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.format, self.message)
    }
}
impl std::error::Error for FormatError {}
impl From<JsonCodecError> for FormatError {
    fn from(error: JsonCodecError) -> Self {
        Self::new("json", error.to_string())
    }
}

/// A format reader. Calling an adapter's `read` method directly does not
/// enforce the source-byte quota; callers should use `FormatRegistry::reader`
/// (which returns a quota-enforcing wrapper) or call `check_input_size` first.
pub trait Reader: Send + Sync {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError>;
}

pub trait ArtifactSink {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn write_named(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BufferedOutput {
    pub main: Vec<u8>,
    pub named: std::collections::BTreeMap<String, Vec<u8>>,
}
impl ArtifactSink for BufferedOutput {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.main.extend_from_slice(bytes);
        Ok(())
    }

    fn write_named(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = Path::new(name);
        if name.is_empty()
            || name.contains('\\')
            || (name.as_bytes().get(1) == Some(&b':')
                && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
            || path.is_absolute()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsafe named artifact path {name:?}"),
            ));
        }
        if self.named.contains_key(name) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("duplicate named artifact {name:?}"),
            ));
        }
        self.named.insert(name.to_owned(), bytes.to_vec());
        Ok(())
    }
}

pub trait Writer: Send + Sync {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError>;

    /// Write a document that is not needed afterwards. Writers that change
    /// the document first do without a copy of it.
    fn write_owned(
        &self,
        document: Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        self.write(&document, options, context, sink)
    }

    fn output_kind(&self) -> OutputKind {
        OutputKind::Text
    }
}

struct JsonAdapter;
impl Reader for JsonAdapter {
    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        json::decode(source).map_err(Into::into)
    }
}
struct MainOutputWriter<'a>(&'a mut dyn ArtifactSink);

impl io::Write for MainOutputWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write_main(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Writer for JsonAdapter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        // Serialize directly into the output sink rather than materializing a
        // second full JSON byte buffer. The document-to-JSON value is still
        // owned, but the final encoded representation is streamed.
        json::encode_to_writer(document, &mut MainOutputWriter(sink)).map_err(FormatError::from)?;
        // Pandoc ends only non-standalone text output with a newline.
        let ending: &[u8] = if options.standalone { b"" } else { b"\n" };
        sink.write_main(ending)
            .map_err(|error| FormatError::new("json", format!("failed writing output: {error}")))
    }
}

#[cfg(test)]
mod repetition_tests;

struct QuotaReader {
    name: &'static str,
    inner: Box<dyn Reader>,
}
impl Reader for QuotaReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        self.read_with_budget(
            source,
            options,
            context,
            CopyBudget::for_input(source.len()),
        )
    }
}

impl QuotaReader {
    fn read_with_budget(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
        copies: CopyBudget,
    ) -> Result<Document, FormatError> {
        let supplied = if source.starts_with(b"PK") {
            context.supply_package(source.len())
        } else {
            context.supply_input(source.len())
        };
        supplied.map_err(|error| FormatError::new(self.name, error.to_string()))?;
        let cells = CellBudget::new(context.node_allowance().for_filled_table());
        let read = || self.inner.read(source, options, context);
        // Keep a reader's own error when it can identify where expansion stopped.
        let mut document = copies.clone().within(|| cells.clone().within(read))?;
        if copies.is_exceeded() {
            return Err(FormatError::new(
                self.name,
                "definitions that are used many times take more memory than the limit allows",
            ));
        }
        if cells.is_exceeded() {
            return Err(FormatError::new(
                self.name,
                "tables have more cells than the limit allows",
            ));
        }
        if options.has_extension("east_asian_line_breaks", false) {
            crate::common::east_asian::remove_soft_breaks(&mut document);
        }
        Ok(document)
    }
}

struct Registration {
    name: &'static str,
    aliases: &'static [&'static str],
    extensions: &'static [&'static str],
    reader: Option<Box<dyn Reader>>,
    writer: Option<Box<dyn Writer>>,
}

pub struct FormatRegistry {
    registrations: Vec<Registration>,
}
impl Default for FormatRegistry {
    fn default() -> Self {
        Self::builtins()
    }
}
impl FormatRegistry {
    pub fn empty() -> Self {
        Self {
            registrations: Vec::new(),
        }
    }

    pub fn builtins() -> Self {
        let mut registry = Self::empty();
        registration_entries::register_all(&mut registry);
        registry
    }

    /// Register exactly the directions implemented by an adapter. Aliases and
    /// names share one canonical registration; the reference inventory is not
    /// consulted here and therefore cannot make a missing adapter appear live.
    pub fn register(
        &mut self,
        name: &'static str,
        aliases: &'static [&'static str],
        extensions: &'static [&'static str],
        reader: Option<Box<dyn Reader>>,
        writer: Option<Box<dyn Writer>>,
    ) -> Result<(), FormatError> {
        if name.is_empty() || (reader.is_none() && writer.is_none()) {
            return Err(FormatError::new(
                "registry",
                "a registration needs a name and at least one direction",
            ));
        }
        let mut names = BTreeSet::from([name]);
        for alias in aliases {
            if alias.is_empty() || !names.insert(alias) {
                return Err(FormatError::new(
                    "registry",
                    format!("duplicate or empty alias {alias:?} for {name:?}"),
                ));
            }
        }
        if self.registrations.iter().any(|registration| {
            names.contains(registration.name)
                || registration
                    .aliases
                    .iter()
                    .any(|alias| names.contains(alias))
        }) {
            return Err(FormatError::new(
                "registry",
                format!("format name or alias conflicts with existing registration: {name:?}"),
            ));
        }
        let mut extension_names = BTreeSet::new();
        if extensions
            .iter()
            .any(|extension| extension.is_empty() || !extension_names.insert(extension))
        {
            return Err(FormatError::new(
                "registry",
                format!("duplicate or empty extension for {name:?}"),
            ));
        }
        self.registrations.push(Registration {
            name,
            aliases,
            extensions,
            reader: reader.map(|inner| Box::new(QuotaReader { name, inner }) as Box<dyn Reader>),
            writer,
        });
        Ok(())
    }

    pub fn names(&self, direction: Direction) -> Vec<&'static str> {
        let mut names = BTreeSet::new();
        for registration in &self.registrations {
            if match direction {
                Direction::Input => registration.reader.is_some(),
                Direction::Output => registration.writer.is_some(),
            } {
                names.insert(registration.name);
                names.extend(registration.aliases.iter().copied());
            }
        }
        names.into_iter().collect()
    }

    pub fn canonical_name(&self, direction: Direction, requested: &str) -> Option<&'static str> {
        if direction == Direction::Input
            && requested == "bits"
            && self
                .registrations
                .iter()
                .any(|registration| registration.name == "jats" && registration.reader.is_some())
        {
            return Some("jats");
        }
        self.registrations.iter().find_map(|registration| {
            let implemented = match direction {
                Direction::Input => registration.reader.is_some(),
                Direction::Output => registration.writer.is_some(),
            };
            (implemented
                && (registration.name == requested || registration.aliases.contains(&requested)))
            .then_some(registration.name)
        })
    }

    pub fn validate_options(
        &self,
        direction: Direction,
        format: &str,
        options: &FormatOptions,
    ) -> Result<(), FormatError> {
        let registration = self.registration(direction, format)?;
        for extension in &options.extensions {
            let name = extension.name.as_str();
            if !registration.extensions.contains(&name)
                && !crate::extensions::accepts(direction, format, name)
            {
                return Err(FormatError::new(
                    format,
                    format!("unknown extension {name:?}"),
                ));
            }
        }
        Ok(())
    }

    pub fn reader(&self, format: &str) -> Result<&dyn Reader, FormatError> {
        self.registration(Direction::Input, format)?
            .reader
            .as_deref()
            .ok_or_else(|| FormatError::new(format, "no reader is registered"))
    }

    pub fn writer(&self, format: &str) -> Result<&dyn Writer, FormatError> {
        self.registration(Direction::Output, format)?
            .writer
            .as_deref()
            .ok_or_else(|| FormatError::new(format, "no writer is registered"))
    }

    pub fn output_kind(&self, format: &str) -> Result<OutputKind, FormatError> {
        Ok(self.writer(format)?.output_kind())
    }

    fn registration(
        &self,
        direction: Direction,
        format: &str,
    ) -> Result<&Registration, FormatError> {
        self.registrations
            .iter()
            .find(|registration| {
                let implemented = match direction {
                    Direction::Input => registration.reader.is_some(),
                    Direction::Output => registration.writer.is_some(),
                };
                implemented
                    && (registration.name == format || registration.aliases.contains(&format))
            })
            .ok_or_else(|| {
                FormatError::new(
                    format,
                    format!("no {direction} adapter is registered for {format:?}"),
                )
            })
    }
}
