use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{
    AdapterOptions, ArtifactSink, BufferedOutput, Direction, ExtensionOverride, FormatError,
    FormatOptions, FormatRegistry, PassOptions, ReaderOptions, Writer, WriterOptions,
};
use std::io;

fn input_context(max_resource_bytes: u64) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas {
            max_resource_bytes,
            ..ResourceQuotas::default()
        },
        source: None,
    })
    .unwrap()
}

#[test]
fn registered_readers_enforce_input_quota_at_exact_and_over_limit_sizes() {
    let registry = FormatRegistry::builtins();
    let cases: [(&str, &[u8]); 2] = [
        ("endnotexml", b"<xml><records><record/></records></xml>"),
        ("docbook", b"<book/>"),
    ];

    for (format, source) in cases {
        let exact_context = &mut input_context(source.len() as u64);
        registry
            .reader(format)
            .unwrap()
            .read(source, &FormatOptions::default(), exact_context)
            .unwrap_or_else(|error| panic!("{format} exact-limit input rejected: {error}"));

        let over_context = &mut input_context(source.len() as u64 - 1);
        let error = registry
            .reader(format)
            .unwrap()
            .read(source, &FormatOptions::default(), over_context)
            .unwrap_err();
        assert!(
            error.message.contains("resource byte limit exceeded"),
            "{format} over-limit error was {error}"
        );
    }
}

#[test]
fn live_registry_is_directional_and_does_not_advertise_the_reference_inventory() {
    let registry = FormatRegistry::builtins();
    assert_eq!(
        registry.names(Direction::Input),
        [
            "biblatex",
            "bibtex",
            "bits",
            "commonmark",
            "commonmark_x",
            "creole",
            "csljson",
            "csv",
            "docbook",
            "dokuwiki",
            "endnotexml",
            "fb2",
            "gfm",
            "haddock",
            "html",
            "jats",
            "jira",
            "json",
            "man",
            "markdown",
            "markdown_github",
            "markdown_mmd",
            "markdown_phpextra",
            "markdown_strict",
            "mdoc",
            "mediawiki",
            "native",
            "opml",
            "pod",
            "ris",
            "rst",
            "t2t",
            "textile",
            "tikiwiki",
            "tsv",
            "twiki",
            "vimwiki",
            "xml",
        ]
    );
    assert_eq!(
        registry.names(Direction::Output),
        [
            "ansi",
            "asciidoc",
            "asciidoc_legacy",
            "asciidoctor",
            "bbcode",
            "bbcode_fluxbb",
            "bbcode_hubzilla",
            "bbcode_phpbb",
            "bbcode_steam",
            "bbcode_xenforo",
            "biblatex",
            "bibtex",
            "commonmark",
            "commonmark_x",
            "context",
            "csljson",
            "djot",
            "dokuwiki",
            "gfm",
            "haddock",
            "html",
            "html4",
            "html5",
            "ipynb",
            "jira",
            "json",
            "latex",
            "man",
            "markdown",
            "markdown_github",
            "markdown_mmd",
            "markdown_phpextra",
            "markdown_strict",
            "markua",
            "mediawiki",
            "ms",
            "muse",
            "native",
            "opml",
            "org",
            "pdf",
            "plain",
            "rst",
            "rtf",
            "t2t",
            "tei",
            "texinfo",
            "textile",
            "typst",
            "vimdoc",
            "xml",
            "xwiki",
            "zimwiki"
        ]
    );
    assert!(registry.reader("json").is_ok());
    assert!(registry.reader("jats").is_ok());
    assert!(registry.reader("bits").is_ok());
    assert_eq!(
        registry.canonical_name(Direction::Input, "bits"),
        Some("jats")
    );
    assert!(registry.writer("json").is_ok());
    assert_eq!(
        registry.output_kind("pdf").unwrap(),
        folio_formats::registry::OutputKind::Binary
    );
    for name in ["asciidoc", "asciidoc_legacy", "asciidoctor"] {
        assert!(registry.writer(name).is_ok());
        assert!(registry.reader(name).is_err());
    }
    assert!(registry.writer("csljson").is_ok());
    assert!(registry.reader("csljson").is_ok());
    assert!(registry.writer("ipynb").is_ok());
    assert!(registry.reader("ipynb").is_err());
    assert!(registry.writer("rtf").is_ok());
    assert!(registry.reader("rtf").is_err());
    assert!(registry.writer("bibtex").is_ok());
    assert!(registry.reader("bibtex").is_ok());
    assert!(registry.writer("textile").is_ok());
    assert!(registry.reader("textile").is_ok());
    assert!(registry.writer("biblatex").is_ok());
    assert!(registry.reader("biblatex").is_ok());
    assert!(registry.writer("man").is_ok());
    assert!(registry.writer("haddock").is_ok());
    assert!(registry.reader("haddock").is_ok());
    assert!(registry.writer("t2t").is_ok());
    assert!(registry.reader("t2t").is_ok());
    assert!(registry.writer("ms").is_ok());
    assert!(registry.reader("ms").is_err());
    for name in [
        "bbcode",
        "bbcode_fluxbb",
        "bbcode_hubzilla",
        "bbcode_phpbb",
        "bbcode_steam",
        "bbcode_xenforo",
    ] {
        assert!(registry.writer(name).is_ok());
        assert!(registry.reader(name).is_err());
    }
    assert!(registry.writer("markua").is_ok());
    assert!(registry.reader("markua").is_err());
    assert!(registry.writer("muse").is_ok());
    assert!(registry.reader("muse").is_err());
    assert!(registry.writer("org").is_ok());
    assert!(registry.reader("org").is_err());
    assert!(registry.writer("texinfo").is_ok());
    assert!(registry.reader("texinfo").is_err());
    assert!(registry.writer("typst").is_ok());
    assert!(registry.reader("typst").is_err());
    assert!(registry.writer("vimdoc").is_ok());
    assert!(registry.reader("vimdoc").is_err());
    assert!(registry.writer("dokuwiki").is_ok());
    assert!(registry.reader("dokuwiki").is_ok());
    assert!(registry.writer("jira").is_ok());
    assert!(registry.reader("jira").is_ok());
    assert!(registry.writer("mediawiki").is_ok());
    assert!(registry.reader("mediawiki").is_ok());
    assert!(registry.writer("xwiki").is_ok());
    assert!(registry.writer("zimwiki").is_ok());
    assert!(registry.reader("zimwiki").is_err());
    assert!(registry.writer("native").is_ok());
    assert!(registry.writer("plain").is_ok());
    assert!(registry.writer("ansi").is_ok());
    assert!(registry.reader("markdown").is_ok());
    assert!(registry.reader("markdown_github").is_ok());
    for name in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        assert!(registry.writer(name).is_ok());
    }
    for name in ["commonmark", "commonmark_x", "gfm"] {
        assert!(registry.reader(name).is_ok());
    }
    for name in ["csv", "tsv", "pod", "ris", "creole", "tikiwiki", "twiki"] {
        assert!(registry.reader(name).is_ok());
        assert!(registry.writer(name).is_err());
    }
    assert!(registry.reader("gfm").is_ok());
    assert!(registry.writer("pdf").is_ok());
}

struct TestWriter;
impl Writer for TestWriter {
    fn write(
        &self,
        _document: &folio_core::model::Document,
        _options: &FormatOptions,
        _context: &mut folio_formats::ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        sink.write_main(b"test").map_err(|error| FormatError {
            format: "test".into(),
            message: error.to_string(),
        })
    }
}

#[test]
fn latex_writer_is_registered_with_only_its_tested_extension() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("latex").is_ok());
    assert!(registry.reader("latex").is_err());
    assert!(
        registry
            .validate_options(
                Direction::Output,
                "latex",
                &FormatOptions {
                    extensions: vec![ExtensionOverride {
                        name: "raw_tex".into(),
                        enabled: true,
                    }],
                    ..Default::default()
                },
            )
            .is_ok()
    );
    assert!(
        registry
            .validate_options(
                Direction::Output,
                "latex",
                &FormatOptions {
                    extensions: vec![ExtensionOverride {
                        name: "unknown".into(),
                        enabled: true,
                    }],
                    ..Default::default()
                },
            )
            .is_err()
    );
}

#[test]
fn registrations_resolve_aliases_and_extensions_by_direction() {
    let mut registry = FormatRegistry::empty();
    registry
        .register(
            "test",
            &["t"],
            &["feature"],
            None,
            Some(Box::new(TestWriter)),
        )
        .unwrap();
    assert_eq!(
        registry.canonical_name(Direction::Output, "t"),
        Some("test")
    );
    assert_eq!(registry.canonical_name(Direction::Input, "t"), None);
    assert!(
        registry
            .validate_options(
                Direction::Output,
                "test",
                &FormatOptions {
                    extensions: vec![folio_formats::registry::ExtensionOverride {
                        name: "feature".into(),
                        enabled: true,
                    }],
                    ..Default::default()
                },
            )
            .is_ok()
    );
    assert!(
        registry
            .register("other", &["t"], &[], None, Some(Box::new(TestWriter)))
            .is_err()
    );
}

#[test]
fn shared_options_project_to_direction_and_pass_owned_types() {
    let shared = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "smart".into(),
            enabled: false,
        }],
        standalone: true,
        wrap: folio_formats::writer::WrapMode::Preserve,
        columns: 48,
        pdf_engine: Some("groff".into()),
        template: folio_formats::template::TemplateOptions {
            language: Some("en-GB".into()),
            variables: vec![("title".into(), "A test".into())],
            ..Default::default()
        },
    };

    let reader = shared.reader_options();
    assert_eq!(reader.adapter.extensions, shared.extensions);
    assert!(reader.standalone);
    let reader_adapter = FormatOptions::from(reader);
    assert_eq!(reader_adapter.extensions, shared.extensions);
    assert!(reader_adapter.standalone);
    assert_eq!(reader_adapter.wrap, folio_formats::writer::WrapMode::Auto);
    assert_eq!(reader_adapter.columns, 72);

    let writer = shared.writer_options();
    assert_eq!(writer.adapter.extensions, shared.extensions);
    assert!(writer.standalone);
    assert_eq!(writer.wrap, folio_formats::writer::WrapMode::Preserve);
    assert_eq!(writer.columns, 48);
    assert_eq!(writer.pdf_engine.as_deref(), Some("groff"));
    let writer_adapter = FormatOptions::from(writer);
    assert_eq!(writer_adapter.wrap, shared.wrap);
    assert_eq!(writer_adapter.columns, shared.columns);
    assert_eq!(writer_adapter.pdf_engine, shared.pdf_engine);

    let passes: PassOptions = shared.pass_options();
    assert_eq!(passes.template, shared.template);
    let default_reader = ReaderOptions {
        adapter: AdapterOptions {
            extensions: Vec::new(),
        },
        standalone: false,
    };
    let default_writer: WriterOptions = FormatOptions::default().writer_options();
    assert_eq!(default_writer.columns, 72);
    assert_eq!(default_writer.wrap, folio_formats::writer::WrapMode::Auto);
    assert!(!FormatOptions::from(default_reader).standalone);
}

#[test]
fn named_artifact_sink_rejects_traversal_and_duplicate_paths() {
    let mut output = BufferedOutput::default();
    output
        .write_named("EPUB/text/chapter.xhtml", b"chapter")
        .unwrap();
    assert_eq!(output.named["EPUB/text/chapter.xhtml"], b"chapter");
    assert_eq!(
        output.write_named("../escape", b"bad").unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        output
            .write_named("EPUB/text/chapter.xhtml", b"overwrite")
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(output.named["EPUB/text/chapter.xhtml"], b"chapter");
}
