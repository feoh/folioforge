use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{
    AdapterOptions, ArtifactSink, BufferedOutput, Direction, ExtensionOverride, FormatError,
    FormatOptions, FormatRegistry, PassOptions, PdfEngineOption, ReaderOptions, TopLevelDivision,
    Writer, WriterOptions,
};
use std::io;

fn input_context(max_input_bytes: u64) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas {
            max_input_bytes,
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
            error.message.contains("input byte limit exceeded"),
            "{format} over-limit error was {error}"
        );
    }
}
/// The sorted, de-duplicated names in a registered-names file.
fn registered(list: &'static str) -> Vec<&'static str> {
    let mut names: Vec<&str> = list.lines().filter(|name| !name.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    names
}

#[test]
fn live_registry_is_directional_and_does_not_advertise_the_reference_inventory() {
    let registry = FormatRegistry::builtins();
    // One name per line; adding an adapter adds a line to these files.
    let readers = registered(include_str!("registered-readers.txt"));
    let writers = registered(include_str!("registered-writers.txt"));
    assert_eq!(registry.names(Direction::Input), readers);
    assert_eq!(registry.names(Direction::Output), writers);

    // Nothing may be registered that the pinned reference does not have.
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../compat/3.14/manifest.json")).unwrap();
    for (registered, inventory) in [(&readers, "reader_names"), (&writers, "writer_names")] {
        let reference: Vec<&str> = manifest["inventory"][inventory]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap())
            .collect();
        for name in registered {
            assert!(
                reference.contains(name),
                "{name} is registered but is not in Pandoc 3.14's {inventory}"
            );
        }
    }
    assert!(registry.reader("json").is_ok());
    assert!(registry.reader("org").is_ok());
    assert!(registry.writer("org").is_ok());
    assert!(registry.reader("jats").is_ok());
    assert!(registry.reader("bits").is_ok());
    assert_eq!(
        registry.canonical_name(Direction::Input, "bits"),
        Some("jats")
    );
    assert!(registry.writer("json").is_ok());
    assert!(registry.reader("latex").is_ok());
    assert!(registry.writer("latex").is_ok());
    assert_eq!(
        registry.output_kind("pdf").unwrap(),
        folio_formats::registry::OutputKind::Binary
    );
    for name in ["asciidoc", "asciidoc_legacy", "asciidoctor"] {
        assert!(registry.writer(name).is_ok());
    }
    assert!(registry.reader("asciidoc").is_ok());
    for name in ["asciidoc_legacy", "asciidoctor"] {
        assert!(registry.reader(name).is_err());
    }
    assert!(registry.writer("csljson").is_ok());
    assert!(registry.reader("csljson").is_ok());
    assert!(registry.writer("ipynb").is_ok());
    assert!(registry.reader("ipynb").is_ok());
    assert!(registry.writer("rtf").is_ok());
    assert!(registry.reader("rtf").is_ok());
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
    assert!(registry.reader("muse").is_ok());
    assert!(registry.writer("org").is_ok());
    assert!(registry.reader("org").is_ok());
    assert!(registry.writer("texinfo").is_ok());
    assert!(registry.reader("texinfo").is_err());
    assert!(registry.writer("typst").is_ok());
    assert!(registry.reader("typst").is_ok());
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
            file_access_denied: false,
            resource_missing: false,
            fetch_failed: false,
            engine_status: None,
        })
    }
}

#[test]
fn latex_writer_and_reader_are_registered_directionally() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("latex").is_ok());
    assert!(registry.reader("latex").is_ok());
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
fn beamer_writer_is_registered_without_a_reader() {
    let registry = FormatRegistry::builtins();
    assert!(registry.writer("beamer").is_ok());
    assert!(registry.reader("beamer").is_err());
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
        cite_method: None,
        standalone: true,
        preserve_tabs: true,
        tab_stop: Some(8),
        section_divs: true,
        top_level_division: Some(TopLevelDivision::Chapter),
        number_sections: true,
        number_offset: vec![-2, 4],
        incremental: Some(true),
        list_of_figures: true,
        list_of_tables: true,
        ipynb_output: folio_formats::registry::IpynbOutput::All,
        ipynb_target_format: Some("html".into()),
        wrap: folio_formats::writer::WrapMode::Preserve,
        columns: 48,
        pdf_engine: Some("groff".into()),
        pdf_intermediate: None,
        math_method: Some(folio_formats::registry::MathMethod::WebTeX {
            url: "https://example.test/?".into(),
        }),
        pdf_engine_options: vec![PdfEngineOption::FileLineError],
        syntax_highlighting: folio_formats::registry::SyntaxHighlighting::Default,
        syntax_definition: Vec::new(),
        reference_doc: None,
        track_changes: Some(folio_formats::registry::TrackChanges::Reject),
        table_of_contents: true,
        toc_depth: 2,
        slide_level: Some(3),
        book: Default::default(),
        bibliography_language: None,
        identifier_prefix: String::new(),
        email_obfuscation: folio_formats::registry::EmailObfuscation::None,
        html_q_tags: false,
        reading: Default::default(),
        markup: Default::default(),
        template: folio_formats::template::TemplateOptions {
            language: Some("en-GB".into()),
            before_body: vec!["before".into()],
            ..Default::default()
        },
    };

    let reader = shared.reader_options();
    assert_eq!(reader.adapter.extensions, shared.extensions);
    assert!(reader.standalone);
    assert!(reader.preserve_tabs);
    assert_eq!(reader.tab_stop, Some(8));
    assert_eq!(reader.track_changes, shared.track_changes);
    let reader_adapter = FormatOptions::from(reader);
    assert_eq!(reader_adapter.extensions, shared.extensions);
    assert!(reader_adapter.standalone);
    assert!(reader_adapter.preserve_tabs);
    assert_eq!(reader_adapter.tab_stop, Some(8));
    assert_eq!(reader_adapter.track_changes, shared.track_changes);
    assert_eq!(reader_adapter.wrap, folio_formats::writer::WrapMode::Auto);
    assert_eq!(reader_adapter.columns, 72);

    let writer = shared.writer_options();
    assert_eq!(writer.adapter.extensions, shared.extensions);
    assert!(writer.standalone);
    assert_eq!(writer.wrap, folio_formats::writer::WrapMode::Preserve);
    assert_eq!(writer.columns, 48);
    assert_eq!(writer.pdf_engine.as_deref(), Some("groff"));
    assert_eq!(writer.math_method, shared.math_method);
    assert!(writer.table_of_contents);
    assert_eq!(writer.toc_depth, 2);
    assert_eq!(writer.slide_level, Some(3));
    let writer_adapter = FormatOptions::from(writer);
    assert_eq!(writer_adapter.wrap, shared.wrap);
    assert_eq!(writer_adapter.columns, shared.columns);
    assert_eq!(writer_adapter.pdf_engine, shared.pdf_engine);
    assert_eq!(writer_adapter.math_method, shared.math_method);
    assert!(writer_adapter.table_of_contents);
    assert_eq!(writer_adapter.toc_depth, 2);
    assert_eq!(writer_adapter.slide_level, Some(3));

    let passes: PassOptions = shared.pass_options();
    assert_eq!(passes.template, shared.template);
    let default_reader = ReaderOptions {
        adapter: AdapterOptions {
            extensions: Vec::new(),
        },
        standalone: false,
        preserve_tabs: false,
        tab_stop: None,
        track_changes: None,
    };
    let default_writer: WriterOptions = FormatOptions::default().writer_options();
    assert_eq!(default_writer.columns, 72);
    assert_eq!(default_writer.wrap, folio_formats::writer::WrapMode::Auto);
    assert!(!FormatOptions::from(default_reader).standalone);
}

#[derive(Default)]
struct TrackingMainSink {
    bytes: Vec<u8>,
    writes: Vec<usize>,
}
impl ArtifactSink for TrackingMainSink {
    fn write_main(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writes.push(bytes.len());
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn write_named(&mut self, _name: &str, _bytes: &[u8]) -> io::Result<()> {
        unreachable!("JSON writes no named artifacts")
    }
}

#[test]
fn json_writer_streams_large_output_in_multiple_bounded_writes() {
    let registry = FormatRegistry::builtins();
    let writer = registry.writer("json").unwrap();
    let mut document = folio_core::model::Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    for index in 0..2_000 {
        document.metadata.insert(
            format!("field-{index:04}"),
            folio_core::model::MetaValue::String("x".repeat(32)),
        );
    }
    let mut context = folio_formats::ConversionContext::new(folio_formats::ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut sink = TrackingMainSink::default();
    writer
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut sink,
        )
        .unwrap();

    assert!(sink.bytes.len() > 100_000);
    assert!(sink.writes.len() > 2, "writes: {:?}", sink.writes.len());
    assert!(
        sink.writes.iter().all(|size| *size <= 4_096),
        "expected bounded chunks, largest write: {}",
        sink.writes.iter().copied().max().unwrap_or_default()
    );
    assert!(sink.bytes.ends_with(b"\n"));
}

struct FailingMainSink;
impl ArtifactSink for FailingMainSink {
    fn write_main(&mut self, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "test sink failure",
        ))
    }

    fn write_named(&mut self, _name: &str, _bytes: &[u8]) -> io::Result<()> {
        unreachable!("JSON writes no named artifacts")
    }
}

#[test]
fn json_writer_propagates_a_failed_output_sink() {
    let registry = FormatRegistry::builtins();
    let writer = registry.writer("json").unwrap();
    let document = folio_core::model::Document::empty();
    let mut context = folio_formats::ConversionContext::new(folio_formats::ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut sink = FailingMainSink;
    let error = writer
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut sink,
        )
        .unwrap_err();
    assert!(!error.message.is_empty());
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
            .write_named("C:/outside.txt", b"bad")
            .unwrap_err()
            .kind(),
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
