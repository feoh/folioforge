use folio_formats::registry::{
    ArtifactSink, BufferedOutput, Direction, FormatError, FormatOptions, FormatRegistry, Writer,
};
use std::io;

#[test]
fn live_registry_is_directional_and_does_not_advertise_the_reference_inventory() {
    let registry = FormatRegistry::builtins();
    assert_eq!(
        registry.names(Direction::Input),
        [
            "biblatex",
            "bibtex",
            "commonmark",
            "commonmark_x",
            "creole",
            "csljson",
            "csv",
            "dokuwiki",
            "gfm",
            "haddock",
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
            "org",
            "pod",
            "ris",
            "t2t",
            "textile",
            "tikiwiki",
            "tsv",
            "twiki",
            "vimwiki",
        ]
    );
    assert_eq!(
        registry.names(Direction::Output),
        [
            "ansi",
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
            "man",
            "markua",
            "mediawiki",
            "ms",
            "muse",
            "org",
            "plain",
            "rst",
            "rtf",
            "t2t",
            "texinfo",
            "textile",
            "typst",
            "vimdoc",
            "xwiki",
            "zimwiki"
        ]
    );
    assert!(registry.reader("json").is_ok());
    assert!(registry.reader("org").is_ok());
    assert!(registry.writer("org").is_ok());
    assert!(registry.writer("json").is_ok());
    for name in ["asciidoc", "asciidoc_legacy", "asciidoctor"] {
        assert!(registry.writer(name).is_err());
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
    assert!(registry.reader("org").is_ok());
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
    assert!(registry.writer("plain").is_ok());
    assert!(registry.writer("ansi").is_ok());
    assert!(registry.reader("markdown").is_ok());
    assert!(registry.reader("markdown_github").is_ok());
    for name in ["commonmark", "commonmark_x", "gfm"] {
        assert!(registry.reader(name).is_ok());
    }
    for name in ["csv", "tsv", "pod", "ris", "creole", "tikiwiki", "twiki"] {
        assert!(registry.reader(name).is_ok());
        assert!(registry.writer(name).is_err());
    }
    assert!(registry.reader("gfm").is_ok());
    assert!(registry.writer("pdf").is_err());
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
