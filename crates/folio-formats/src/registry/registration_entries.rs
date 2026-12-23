//! Built-in format registrations, kept outside the registry implementation.
//!
//! Each registration contribution is isolated in a small module so concurrent
//! adapter additions can merge here without editing the shared registry logic.
use super::FormatRegistry;

mod json {
    use super::super::{FormatRegistry, JsonAdapter};

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "json",
                &[],
                &[],
                Some(Box::new(JsonAdapter)),
                Some(Box::new(JsonAdapter)),
            )
            .expect("built-in format names are unique");
    }
}

mod csljson {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "csljson",
                &[],
                &[],
                Some(Box::new(crate::csl::CslJsonReader)),
                Some(Box::new(crate::csl::CslJsonWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod epub {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "epub",
                &[],
                &["epub"],
                Some(Box::new(crate::epub::EpubReader)),
                Some(Box::new(crate::epub::writer::EpubWriter::epub3("epub"))),
            )
            .expect("built-in EPUB reader name is unique");
        for writer in [
            ("epub2", crate::epub::writer::EpubWriter::epub2("epub2")),
            ("epub3", crate::epub::writer::EpubWriter::epub3("epub3")),
        ] {
            registry
                .register(writer.0, &[], &[], None, Some(Box::new(writer.1)))
                .expect("built-in EPUB writer names are unique");
        }
        registry
            .register(
                "chunkedhtml",
                &[],
                &[],
                None,
                Some(Box::new(crate::epub::chunked_html::ChunkedHtmlWriter)),
            )
            .expect("built-in chunked HTML writer name is unique");
    }
}

mod docx {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "docx",
                &[],
                &["docx"],
                Some(Box::new(crate::docx::DocxReader)),
                Some(Box::new(crate::docx::writer::DocxWriter)),
            )
            .expect("built-in DOCX name is unique");
    }
}

mod pptx {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "pptx",
                &[],
                &["pptx"],
                Some(Box::new(crate::pptx::PptxReader)),
                Some(Box::new(crate::pptx::PptxWriter)),
            )
            .expect("built-in PPTX name is unique");
    }
}

mod docbook {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod docbook4 {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod docbook5 {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod bibtex {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "bibtex",
                &[],
                &[],
                Some(Box::new(crate::bib::BibtexReader)),
                Some(Box::new(crate::bib::BibtexWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod biblatex {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "biblatex",
                &[],
                &[],
                Some(Box::new(crate::bib::BiblatexReader)),
                Some(Box::new(crate::bib::BiblatexWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod ipynb {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "ipynb",
                &[],
                &[],
                Some(Box::new(crate::ipynb::IpynbReader)),
                Some(Box::new(crate::ipynb::IpynbWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod djot {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "djot",
                &[],
                &[],
                Some(Box::new(crate::djot::DjotReader)),
                Some(Box::new(crate::djot::DjotWriter)),
            )
            .expect("built-in Djot writer name is unique");
    }
}

mod rtf {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "rtf",
                &[],
                &[],
                Some(Box::new(crate::rtf::RtfReader)),
                Some(Box::new(crate::rtf::RtfWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod asciidoc {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod asciidoc_legacy {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "asciidoc_legacy",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::asciidoc::AsciiDocLegacyWriter)),
            )
            .expect("built-in legacy AsciiDoc writer name is unique");
    }
}

mod asciidoctor {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "asciidoctor",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::asciidoc::AsciidoctorWriter)),
            )
            .expect("built-in Asciidoctor writer name is unique");
    }
}

mod xlsx {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "xlsx",
                &[],
                &["east_asian_line_breaks"],
                Some(Box::new(crate::xlsx::XlsxReader)),
                None,
            )
            .expect("built-in XLSX reader name is unique");
    }
}

mod jats {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod bits {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "bits",
                &[],
                &[],
                Some(Box::new(crate::jats::JatsReader)),
                None,
            )
            .expect("built-in BITS reader name is unique");
    }
}

mod jats_profiles {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod html_profiles {
    use super::super::{FormatRegistry, Reader};

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod html_slides {
    use super::super::FormatRegistry;
    use crate::slides::{SlideFormat, SlideWriter};

    pub(super) fn register(registry: &mut FormatRegistry) {
        for format in SlideFormat::ALL {
            registry
                .register(
                    format.name(),
                    &[],
                    &[],
                    None,
                    Some(Box::new(SlideWriter::new(format))),
                )
                .expect("built-in slide writer names are unique");
        }
    }
}

mod tei {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "tei",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::tei::TeiWriter)),
            )
            .expect("built-in TEI writer name is unique");
    }
}

mod pdf {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register("pdf", &[], &[], None, Some(Box::new(crate::pdf::PdfWriter)))
            .expect("built-in PDF writer name is unique");
    }
}

mod haddock {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "haddock",
                &[],
                &[],
                Some(Box::new(crate::haddock::HaddockReader)),
                Some(Box::new(crate::haddock::HaddockWriter)),
            )
            .expect("built-in Haddock writer name is unique");
    }
}

mod man {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "man",
                &[],
                &[],
                Some(Box::new(crate::roff::ManReader)),
                Some(Box::new(crate::man::ManWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod ms {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register("ms", &[], &[], None, Some(Box::new(crate::ms::MsWriter)))
            .expect("built-in format names are unique");
    }
}

mod markua {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "markua",
                &[],
                &[],
                None,
                Some(Box::new(
                    crate::md::writer::MarkdownWriter::new("markua")
                        .expect("built-in Markua writer profile exists"),
                )),
            )
            .expect("built-in format names are unique");
    }
}

mod t2t {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "t2t",
                &[],
                &[],
                Some(Box::new(crate::t2t::T2tReader)),
                Some(Box::new(crate::t2t::T2tWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod muse {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "muse",
                &[],
                &["amuse"],
                Some(Box::new(crate::muse::MuseReader)),
                Some(Box::new(crate::muse::MuseWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod context {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "context",
                &[],
                &["ctx"],
                None,
                Some(Box::new(crate::context::ContextWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod org {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "org",
                &[],
                &[
                    "citations",
                    "fancy_lists",
                    "smart",
                    "smart_quotes",
                    "special_strings",
                    "task_lists",
                ],
                Some(Box::new(crate::org::OrgReader)),
                Some(Box::new(crate::org::OrgWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod texinfo {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "texinfo",
                &[],
                &[],
                None,
                Some(Box::new(crate::texinfo::TexinfoWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod typst {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "typst",
                &[],
                &[],
                Some(Box::new(crate::typst::TypstReader)),
                Some(Box::new(crate::typst::TypstWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod beamer {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "beamer",
                &[],
                &[],
                None,
                Some(Box::new(crate::beamer::BeamerWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod latex {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "latex",
                &[],
                &["latex_macros", "raw_tex"],
                Some(Box::new(crate::latex::reader::LatexReader)),
                Some(Box::new(crate::latex::LatexWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod rst {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "rst",
                &[],
                &["smart", "literate_haskell"],
                Some(Box::new(crate::rst::RstReader)),
                Some(Box::new(crate::rst::RstWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod vimdoc {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "vimdoc",
                &[],
                &[],
                None,
                Some(Box::new(crate::vimdoc::VimdocWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod dokuwiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "dokuwiki",
                &[],
                &[
                    "ascii_identifiers",
                    "auto_identifiers",
                    "east_asian_line_breaks",
                    "gfm_auto_identifiers",
                    "raw_html",
                    "smart",
                    "tex_math_dollars",
                ],
                Some(Box::new(crate::dokuwiki::DokuWikiReader)),
                Some(Box::new(crate::dokuwiki::DokuWikiWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod mediawiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "mediawiki",
                &[],
                &[
                    "ascii_identifiers",
                    "auto_identifiers",
                    "east_asian_line_breaks",
                    "gfm_auto_identifiers",
                    "smart",
                ],
                Some(Box::new(crate::mediawiki::MediaWikiReader)),
                Some(Box::new(crate::mediawiki::MediaWikiWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod jira {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "jira",
                &[],
                &["east_asian_line_breaks"],
                Some(Box::new(crate::jira::JiraReader)),
                Some(Box::new(crate::jira::JiraWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod xwiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "xwiki",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::xwiki::XwikiWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod zimwiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "zimwiki",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::zimwiki::ZimWikiWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod textile {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "textile",
                &[],
                &["smart"],
                Some(Box::new(crate::textile::TextileReader)),
                Some(Box::new(crate::textile::TextileWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod fb2 {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "fb2",
                &[],
                &["fb2"],
                Some(Box::new(crate::fb2::Fb2Reader)),
                Some(Box::new(crate::fb2::writer::Fb2Writer)),
            )
            .expect("built-in format names are unique");
    }
}

mod opendocument {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "opendocument",
                &[],
                &["empty_paragraphs", "native_numbering"],
                // Pandoc 3.14 has no `opendocument` reader; only `odt` and `fodt` read.
                None,
                Some(Box::new(crate::opendocument::OpenDocumentWriter)),
            )
            .expect("built-in OpenDocument adapter names are unique");
    }
}

mod fodt {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "fodt",
                &[],
                &["empty_paragraphs", "native_numbering"],
                Some(Box::new(crate::opendocument::OpenDocumentReader)),
                Some(Box::new(crate::opendocument::FodtWriter)),
            )
            .expect("built-in FODT writer name is unique");
    }
}

mod odt {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "odt",
                &[],
                &["empty_paragraphs", "native_numbering"],
                Some(Box::new(crate::opendocument::OpenDocumentReader)),
                Some(Box::new(crate::odt::OdtWriter)),
            )
            .expect("built-in ODT writer name is unique");
    }
}

mod opml {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "opml",
                &[],
                &[],
                Some(Box::new(crate::opml::OpmlReader)),
                Some(Box::new(crate::opml::OpmlWriter)),
            )
            .expect("built-in OPML reader and writer names are unique");
    }
}

mod native {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "native",
                &[],
                &["east_asian_line_breaks"],
                Some(Box::new(crate::native::NativeReader)),
                Some(Box::new(crate::native::NativeWriter)),
            )
            .expect("built-in format names are unique");
    }
}

mod xml {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "xml",
                &[],
                &[],
                Some(Box::new(crate::xmlast::reader::XmlAstReader)),
                Some(Box::new(crate::xmlast::XmlAstWriter)),
            )
            .expect("built-in XML AST reader and writer names are unique");
    }
}

mod bbcode_profiles {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
                    &["east_asian_line_breaks"],
                    None,
                    Some(Box::new(crate::bbcode::BbcodeWriter::for_name(name))),
                )
                .expect("built-in BBCode writer names are unique");
        }
    }
}

mod plain_ansi {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod commonmark_profiles {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
                    Some(Box::new(
                        crate::md::writer::MarkdownWriter::new(name)
                            .expect("built-in CommonMark writer profile exists"),
                    )),
                )
                .expect("built-in CommonMark writer names are unique");
        }
    }
}

mod markdown_profiles {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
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
    }
}

mod icml {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "icml",
                &[],
                &["east_asian_line_breaks"],
                None,
                Some(Box::new(crate::icml::IcmlWriter)),
            )
            .expect("built-in ICML writer name is unique");
    }
}

mod csv {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "csv",
                &[],
                &["csv"],
                Some(Box::new(crate::delim::DelimitedReader::csv())),
                None,
            )
            .expect("built-in CSV reader name is unique");
    }
}

mod tsv {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "tsv",
                &[],
                &["tsv"],
                Some(Box::new(crate::delim::DelimitedReader::tsv())),
                None,
            )
            .expect("built-in TSV reader name is unique");
    }
}

mod pod {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "pod",
                &[],
                &["pod"],
                Some(Box::new(crate::pod::PodReader)),
                None,
            )
            .expect("built-in POD reader name is unique");
    }
}

mod endnotexml {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "endnotexml",
                &[],
                &["xml"],
                Some(Box::new(crate::endnote::EndNoteXmlReader)),
                None,
            )
            .expect("built-in EndNote XML reader name is unique");
    }
}

mod ris {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "ris",
                &[],
                &["ris"],
                Some(Box::new(crate::ris::RisReader)),
                None,
            )
            .expect("built-in RIS reader name is unique");
    }
}

mod creole {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "creole",
                &[],
                &[],
                Some(Box::new(crate::creole::CreoleReader)),
                None,
            )
            .expect("built-in Creole reader name is unique");
    }
}

mod tikiwiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "tikiwiki",
                &[],
                crate::tiki::EXTENSIONS,
                Some(Box::new(crate::tiki::TikiWikiReader)),
                None,
            )
            .expect("built-in TikiWiki reader name is unique");
    }
}

mod vimwiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "vimwiki",
                &[],
                crate::vimwiki::EXTENSIONS,
                Some(Box::new(crate::vimwiki::VimwikiReader)),
                None,
            )
            .expect("built-in vimwiki reader name is unique");
    }
}

mod twiki {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "twiki",
                &[],
                &[],
                Some(Box::new(crate::twiki::TwikiReader)),
                None,
            )
            .expect("built-in TWiki reader name is unique");
    }
}

mod mdoc {
    use super::super::FormatRegistry;

    pub(super) fn register(registry: &mut FormatRegistry) {
        registry
            .register(
                "mdoc",
                &[],
                crate::mdoc::EXTENSIONS,
                Some(Box::new(crate::mdoc::MdocReader)),
                None,
            )
            .expect("built-in mdoc reader name is unique");
    }
}

type RegistrationFn = fn(&mut FormatRegistry);

const REGISTRATION_FUNCTIONS: &[RegistrationFn] = &[
    json::register,
    csljson::register,
    docx::register,
    epub::register,
    pptx::register,
    docbook::register,
    docbook4::register,
    docbook5::register,
    bibtex::register,
    biblatex::register,
    ipynb::register,
    djot::register,
    rtf::register,
    asciidoc::register,
    asciidoc_legacy::register,
    asciidoctor::register,
    xlsx::register,
    jats::register,
    bits::register,
    jats_profiles::register,
    html_profiles::register,
    html_slides::register,
    tei::register,
    pdf::register,
    haddock::register,
    man::register,
    ms::register,
    markua::register,
    t2t::register,
    muse::register,
    context::register,
    org::register,
    texinfo::register,
    typst::register,
    beamer::register,
    latex::register,
    rst::register,
    vimdoc::register,
    dokuwiki::register,
    mediawiki::register,
    jira::register,
    xwiki::register,
    zimwiki::register,
    textile::register,
    fb2::register,
    opendocument::register,
    fodt::register,
    odt::register,
    opml::register,
    native::register,
    xml::register,
    bbcode_profiles::register,
    plain_ansi::register,
    commonmark_profiles::register,
    markdown_profiles::register,
    icml::register,
    csv::register,
    tsv::register,
    pod::register,
    endnotexml::register,
    ris::register,
    creole::register,
    tikiwiki::register,
    vimwiki::register,
    twiki::register,
    mdoc::register,
];

pub(super) fn register_all(registry: &mut FormatRegistry) {
    for register in REGISTRATION_FUNCTIONS {
        register(registry);
    }
}
