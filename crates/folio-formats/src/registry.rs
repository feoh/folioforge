//! Direction-aware registry of implemented format adapters.
//!
//! The Pandoc 3.14 inventory is a compatibility target, not a list of working
//! adapters. Only formats registered here are advertised as available.
use crate::json::{self, JsonCodecError};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;
use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::{Component, Path};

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReaderOptions {
    /// Reader-specific flags, distinct from syntax-independent settings.
    pub adapter: AdapterOptions,
    /// Reader modes that depend on a standalone input document, such as a txt2tags header.
    pub standalone: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WriterOptions {
    /// Writer-specific flags, distinct from syntax-independent settings.
    pub adapter: AdapterOptions,
    /// Request a complete output document where supported.
    pub standalone: bool,
    /// Text wrapping policy.
    pub wrap: crate::writer::WrapMode,
    /// Output text width.
    pub columns: usize,
    /// Engine-specific output behavior for adapters that support it.
    pub pdf_engine: Option<String>,
    /// Syntax-highlighting policy shared by code-rendering writers.
    pub syntax_highlighting: SyntaxHighlighting,
    /// Include a table of contents where supported by the writer.
    pub table_of_contents: bool,
    /// Maximum heading level included in a writer-generated table of contents.
    pub toc_depth: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassOptions {
    /// Template context applied after reading and before writing.
    pub template: crate::template::TemplateOptions,
    /// Shift document heading levels after reading and before writing.
    pub shift_heading_level_by: i64,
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
}
/// Compatibility envelope used by the current adapter traits.
///
/// The CLI keeps effective settings separated as [`ReaderOptions`],
/// [`WriterOptions`] and [`PassOptions`] and projects them into this envelope
/// only at the existing adapter boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatOptions {
    /// Overrides are retained in the order supplied by the user.
    pub extensions: Vec<ExtensionOverride>,
    /// Request standalone output where the format supports it.
    pub standalone: bool,
    /// Line wrapping policy for text writers.
    pub wrap: crate::writer::WrapMode,
    /// Target terminal width for automatic wrapping.
    pub columns: usize,
    /// PDF engine selected for writers whose output changes for PDF routing.
    pub pdf_engine: Option<String>,
    /// Syntax-highlighting policy shared by code-rendering writers.
    pub syntax_highlighting: SyntaxHighlighting,
    /// Include a table of contents where supported by the writer.
    pub table_of_contents: bool,
    /// Maximum heading level included in a writer-generated table of contents.
    pub toc_depth: usize,
    /// Template, metadata, variable and include inputs for template-capable writers.
    pub template: crate::template::TemplateOptions,
}
impl FormatOptions {
    /// Project the shared adapter settings to the reader-owned option surface.
    pub fn reader_options(&self) -> ReaderOptions {
        ReaderOptions {
            adapter: AdapterOptions {
                extensions: self.extensions.clone(),
            },
            standalone: self.standalone,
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
            pdf_engine: self.pdf_engine.clone(),
            syntax_highlighting: self.syntax_highlighting.clone(),
            table_of_contents: self.table_of_contents,
            toc_depth: self.toc_depth,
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
            pdf_engine: options.pdf_engine,
            syntax_highlighting: options.syntax_highlighting,
            table_of_contents: options.table_of_contents,
            toc_depth: options.toc_depth,
            ..Self::default()
        }
    }
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            extensions: Vec::new(),
            standalone: false,
            wrap: crate::writer::WrapMode::Auto,
            columns: 72,
            pdf_engine: None,
            syntax_highlighting: SyntaxHighlighting::default(),
            table_of_contents: false,
            toc_depth: 3,
            template: crate::template::TemplateOptions::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatError {
    pub format: String,
    pub message: String,
}
impl FormatError {
    pub(crate) fn new(format: &str, message: impl Into<String>) -> Self {
        Self {
            format: format.to_owned(),
            message: message.into(),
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
    fn supports_extension(&self, _name: &str) -> bool {
        false
    }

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

struct QuotaReader {
    name: &'static str,
    inner: Box<dyn Reader>,
}
impl Reader for QuotaReader {
    fn supports_extension(&self, name: &str) -> bool {
        self.inner.supports_extension(name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new(self.name, error.to_string()))?;
        self.inner.read(source, options, context)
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
        registry
            .register(
                "json",
                &[],
                &[],
                Some(Box::new(JsonAdapter)),
                Some(Box::new(JsonAdapter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "csljson",
                &[],
                &[],
                Some(Box::new(crate::csl::CslJsonReader)),
                Some(Box::new(crate::csl::CslJsonWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "docx",
                &[],
                &["docx"],
                Some(Box::new(crate::docx::DocxReader)),
                None,
            )
            .expect("built-in DOCX reader name is unique");
        registry
            .register(
                "docbook",
                &[],
                &[],
                Some(Box::new(crate::docbook::DocBookReader)),
                Some(Box::new(crate::docbook::writer::DocBookWriter(
                    crate::docbook::writer::DocBookVersion::V5,
                ))),
            )
            .expect("built-in DocBook reader and writer name is unique");
        registry
            .register(
                "docbook4",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::docbook::writer::DocBookWriter(
                    crate::docbook::writer::DocBookVersion::V4,
                ))),
            )
            .expect("built-in DocBook 4 writer name is unique");
        registry
            .register(
                "docbook5",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::docbook::writer::DocBookWriter(
                    crate::docbook::writer::DocBookVersion::V5,
                ))),
            )
            .expect("built-in DocBook 5 writer name is unique");
        registry
            .register(
                "bibtex",
                &[],
                &[],
                Some(Box::new(crate::bib::BibtexReader)),
                Some(Box::new(crate::bib::BibtexWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "biblatex",
                &[],
                &[],
                Some(Box::new(crate::bib::BiblatexReader)),
                Some(Box::new(crate::bib::BiblatexWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "ipynb",
                &[],
                &[],
                Some(Box::new(crate::ipynb::IpynbReader)),
                Some(Box::new(crate::ipynb::IpynbWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "djot",
                &[],
                &[],
                Some(Box::new(crate::djot::DjotReader)),
                Some(Box::new(crate::djot::DjotWriter)),
            )
            .expect("built-in Djot writer name is unique");
        registry
            .register(
                "rtf",
                &[],
                &[],
                Some(Box::new(crate::rtf::RtfReader)),
                Some(Box::new(crate::rtf::RtfWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "asciidoc",
                &[],
                &[
                    "ascii_identifiers",
                    "auto_identifiers",
                    "east_asian_line_breaks",
                    "gfm_auto_identifiers",
                ],
                Some(Box::new(crate::asciidoc::AsciiDocReader)),
                Some(Box::new(crate::asciidoc::AsciiDocWriter)),
            )
            .expect("built-in AsciiDoc writer name is unique");
        registry
            .register(
                "asciidoc_legacy",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::asciidoc::AsciiDocLegacyWriter)),
            )
            .expect("built-in legacy AsciiDoc writer name is unique");
        registry
            .register(
                "asciidoctor",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::asciidoc::AsciidoctorWriter)),
            )
            .expect("built-in Asciidoctor writer name is unique");
        registry
            .register(
                "xlsx",
                &[],
                &["east_asian_line_breaks"],
                Some(Box::new(crate::xlsx::XlsxReader)),
                None,
            )
            .expect("built-in XLSX reader name is unique");
        registry
            .register(
                "jats",
                &[],
                &[],
                Some(Box::new(crate::jats::JatsReader)),
                Some(Box::new(crate::jats::JatsWriter {
                    profile: crate::jats::JatsProfile::Archiving,
                })),
            )
            .expect("built-in JATS profile name is unique");
        registry
            .register(
                "bits",
                &[],
                &[],
                Some(Box::new(crate::jats::JatsReader)),
                None,
            )
            .expect("built-in BITS reader name is unique");
        for (name, profile) in [
            ("jats_archiving", crate::jats::JatsProfile::Archiving),
            (
                "jats_articleauthoring",
                crate::jats::JatsProfile::ArticleAuthoring,
            ),
            ("jats_publishing", crate::jats::JatsProfile::Publishing),
        ] {
            registry
                .register(
                    name,
                    &[],
                    &[
                        "auto_identifiers",
                        "east_asian_line_breaks",
                        "element_citations",
                    ],
                    None,
                    Some(Box::new(crate::jats::JatsWriter { profile })),
                )
                .expect("built-in JATS profile name is unique");
        }
        for name in ["html", "html4", "html5"] {
            let reader: Option<Box<dyn Reader>> =
                (name == "html").then(|| Box::new(crate::html::HtmlReader) as Box<dyn Reader>);
            registry
                .register(
                    name,
                    &[],
                    &[],
                    reader,
                    Some(Box::new(crate::html::HtmlWriter::new(name))),
                )
                .expect("built-in HTML adapter names are unique");
        }
        registry
            .register(
                "tei",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::tei::TeiWriter)),
            )
            .expect("built-in TEI writer name is unique");
        registry
            .register("pdf", &[], &[], None, Some(Box::new(crate::pdf::PdfWriter)))
            .expect("built-in PDF writer name is unique");
        registry
            .register(
                "haddock",
                &[],
                &[],
                Some(Box::new(crate::haddock::HaddockReader)),
                Some(Box::new(crate::haddock::HaddockWriter)),
            )
            .expect("built-in Haddock writer name is unique");
        registry
            .register(
                "man",
                &[],
                &[],
                Some(Box::new(crate::roff::ManReader)),
                Some(Box::new(crate::man::ManWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register("ms", &[], &[], None, Some(Box::new(crate::ms::MsWriter)))
            .expect("built-in format names are unique");
        registry
            .register(
                "markua",
                &[],
                &[],
                None,
                Some(Box::new(crate::markua::MarkuaWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "t2t",
                &[],
                &[],
                Some(Box::new(crate::t2t::T2tReader)),
                Some(Box::new(crate::t2t::T2tWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "muse",
                &[],
                &["amuse"],
                Some(Box::new(crate::muse::MuseReader)),
                Some(Box::new(crate::muse::MuseWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "context",
                &[],
                &["ctx"],
                None,
                Some(Box::new(crate::context::ContextWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "org",
                &[],
                &["org"],
                Some(Box::new(crate::org::OrgReader)),
                Some(Box::new(crate::org::OrgWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "texinfo",
                &[],
                &[],
                None,
                Some(Box::new(crate::texinfo::TexinfoWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "typst",
                &[],
                &[],
                Some(Box::new(crate::typst::TypstReader)),
                Some(Box::new(crate::typst::TypstWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "latex",
                &[],
                &["latex_macros", "raw_tex"],
                Some(Box::new(crate::latex::reader::LatexReader)),
                Some(Box::new(crate::latex::LatexWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "rst",
                &[],
                &[],
                Some(Box::new(crate::rst::RstReader)),
                Some(Box::new(crate::rst::RstWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "vimdoc",
                &[],
                &[],
                None,
                Some(Box::new(crate::vimdoc::VimdocWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "dokuwiki",
                &[],
                &[],
                Some(Box::new(crate::dokuwiki::DokuWikiReader)),
                Some(Box::new(crate::dokuwiki::DokuWikiWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "mediawiki",
                &[],
                &[],
                Some(Box::new(crate::mediawiki::MediaWikiReader)),
                Some(Box::new(crate::mediawiki::MediaWikiWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "jira",
                &[],
                &[],
                Some(Box::new(crate::jira::JiraReader)),
                Some(Box::new(crate::jira::JiraWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "xwiki",
                &[],
                &[],
                None,
                Some(Box::new(crate::xwiki::XwikiWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "zimwiki",
                &[],
                &[],
                None,
                Some(Box::new(crate::zimwiki::ZimWikiWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "textile",
                &[],
                &[],
                Some(Box::new(crate::textile::TextileReader)),
                Some(Box::new(crate::textile::TextileWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "fb2",
                &[],
                &["fb2"],
                Some(Box::new(crate::fb2::Fb2Reader)),
                Some(Box::new(crate::fb2::writer::Fb2Writer)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "opendocument",
                &[],
                &["fodt"],
                // Pandoc 3.14 has no `opendocument` reader; only `odt` and `fodt` read.
                None,
                Some(Box::new(crate::opendocument::OpenDocumentWriter)),
            )
            .expect("built-in OpenDocument adapter names are unique");
        registry
            .register(
                "fodt",
                &[],
                &[],
                Some(Box::new(crate::opendocument::OpenDocumentReader)),
                Some(Box::new(crate::opendocument::FodtWriter)),
            )
            .expect("built-in FODT writer name is unique");
        registry
            .register(
                "odt",
                &[],
                &["odt"],
                Some(Box::new(crate::opendocument::OpenDocumentReader)),
                Some(Box::new(crate::opendocument::OdtWriter)),
            )
            .expect("built-in ODT writer name is unique");
        registry
            .register(
                "opml",
                &[],
                &[],
                Some(Box::new(crate::opml::OpmlReader)),
                Some(Box::new(crate::opml::OpmlWriter)),
            )
            .expect("built-in OPML reader and writer names are unique");
        registry
            .register(
                "native",
                &[],
                &["east_asian_line_breaks"],
                Some(Box::new(crate::native::NativeReader)),
                Some(Box::new(crate::native::NativeWriter)),
            )
            .expect("built-in format names are unique");
        registry
            .register(
                "xml",
                &[],
                &[],
                Some(Box::new(crate::xmlast::reader::XmlAstReader)),
                Some(Box::new(crate::xmlast::XmlAstWriter)),
            )
            .expect("built-in XML AST reader and writer names are unique");
        for name in [
            "bbcode",
            "bbcode_fluxbb",
            "bbcode_hubzilla",
            "bbcode_phpbb",
            "bbcode_steam",
            "bbcode_xenforo",
        ] {
            registry
                .register(
                    name,
                    &[],
                    &[],
                    None,
                    Some(Box::new(crate::bbcode::BbcodeWriter::for_name(name))),
                )
                .expect("built-in BBCode writer names are unique");
        }
        for (name, ansi) in [("plain", false), ("ansi", true)] {
            registry
                .register(
                    name,
                    &[],
                    &[],
                    None,
                    Some(Box::new(crate::plain::PlainWriter::new(ansi))),
                )
                .expect("plain-text writer names are unique");
        }
        for (name, profile) in [
            ("commonmark", crate::common::Profile::CommonMark),
            ("commonmark_x", crate::common::Profile::CommonMarkX),
            ("gfm", crate::common::Profile::Gfm),
        ] {
            let extensions = match profile {
                crate::common::Profile::CommonMark => &["raw_html"][..],
                crate::common::Profile::CommonMarkX => &[
                    "attributes",
                    "definition_lists",
                    "fenced_divs",
                    "footnotes",
                    "implicit_header_references",
                    "pipe_tables",
                    "raw_attribute",
                    "raw_html",
                    "strikeout",
                    "subscript",
                    "superscript",
                    "task_lists",
                    "tex_math_dollars",
                ][..],
                crate::common::Profile::Gfm => &[
                    "autolink_bare_uris",
                    "footnotes",
                    "pipe_tables",
                    "raw_attribute",
                    "raw_html",
                    "strikeout",
                    "task_lists",
                    "tex_math_gfm",
                ][..],
            };
            registry
                .register(
                    name,
                    &[],
                    extensions,
                    Some(Box::new(crate::common::CommonMarkReader(profile))),
                    Some(Box::new(crate::common::CommonMarkWriter(profile))),
                )
                .expect("built-in CommonMark writer names are unique");
        }
        for name in [
            "markdown",
            "markdown_strict",
            "markdown_mmd",
            "markdown_phpextra",
            "markdown_github",
        ] {
            registry
                .register(
                    name,
                    &[],
                    &[],
                    Some(Box::new(crate::md::MarkdownReader::new(name))),
                    Some(Box::new(
                        crate::md::writer::MarkdownWriter::new(name)
                            .expect("built-in Markdown writer profile exists"),
                    )),
                )
                .expect("built-in Markdown reader names are unique");
        }
        registry
            .register(
                "icml",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::icml::IcmlWriter)),
            )
            .expect("built-in ICML writer name is unique");
        registry
            .register(
                "csv",
                &[],
                &["csv"],
                Some(Box::new(crate::delim::DelimitedReader::csv())),
                None,
            )
            .expect("built-in CSV reader name is unique");
        registry
            .register(
                "tsv",
                &[],
                &["tsv"],
                Some(Box::new(crate::delim::DelimitedReader::tsv())),
                None,
            )
            .expect("built-in TSV reader name is unique");
        registry
            .register(
                "pod",
                &[],
                &["pod"],
                Some(Box::new(crate::pod::PodReader)),
                None,
            )
            .expect("built-in POD reader name is unique");
        registry
            .register(
                "endnotexml",
                &[],
                &["xml"],
                Some(Box::new(crate::endnote::EndNoteXmlReader)),
                None,
            )
            .expect("built-in EndNote XML reader name is unique");
        registry
            .register(
                "ris",
                &[],
                &["ris"],
                Some(Box::new(crate::ris::RisReader)),
                None,
            )
            .expect("built-in RIS reader name is unique");
        registry
            .register(
                "creole",
                &[],
                &[],
                Some(Box::new(crate::creole::CreoleReader)),
                None,
            )
            .expect("built-in Creole reader name is unique");
        registry
            .register(
                "tikiwiki",
                &[],
                crate::tiki::EXTENSIONS,
                Some(Box::new(crate::tiki::TikiWikiReader)),
                None,
            )
            .expect("built-in TikiWiki reader name is unique");
        registry
            .register(
                "vimwiki",
                &[],
                crate::vimwiki::EXTENSIONS,
                Some(Box::new(crate::vimwiki::VimwikiReader)),
                None,
            )
            .expect("built-in vimwiki reader name is unique");
        registry
            .register(
                "twiki",
                &[],
                &[],
                Some(Box::new(crate::twiki::TwikiReader)),
                None,
            )
            .expect("built-in TWiki reader name is unique");
        registry
            .register(
                "mdoc",
                &[],
                crate::mdoc::EXTENSIONS,
                Some(Box::new(crate::mdoc::MdocReader)),
                None,
            )
            .expect("built-in mdoc reader name is unique");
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
            let supported_by_reader = direction == Direction::Input
                && registration
                    .reader
                    .as_ref()
                    .is_some_and(|reader| reader.supports_extension(&extension.name));
            if !registration.extensions.contains(&extension.name.as_str()) && !supported_by_reader {
                return Err(FormatError::new(
                    registration.name,
                    format!("unknown extension {:?}", extension.name),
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
