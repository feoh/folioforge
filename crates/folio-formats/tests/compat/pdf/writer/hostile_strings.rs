//! Puts hostile text into every string of a document, one at a time, and looks
//! for a place where the engine would execute it. A writer that starts to copy
//! another string fails here.

use super::super::{Intermediate, images, render_intermediate, resolve_route, untrusted};
use super::is_setting_name;
use crate::json;
use crate::registry::{
    CiteMethod, ExtensionOverride, FormatError, FormatOptions, SyntaxHighlighting,
};
use folio_core::model::{
    Attr, Block, Document, Inline, MathType, MediaReference, MetaValue, QuoteType, Target,
};
use folio_core::resource::{ConversionContext, ResourceOptions};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// What the default templates print as text. Everything else is a setting.
const PROSE_FIELDS: &[&str] = &[
    "abstract",
    "abstract-title",
    "author",
    "author-meta",
    "biblio-title",
    "body",
    "date",
    "footertext",
    "header-includes",
    "headertext",
    "include-after",
    "include-before",
    "institute",
    "keywords",
    "shortauthor",
    "shortdate",
    "shortinstitute",
    "shortsubtitle",
    "shorttitle",
    "subject",
    "subtitle",
    "subtitle-meta",
    "thanks",
    "title",
    "title-meta",
    "toc-title",
];

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn source_for(
    document: &Document,
    options: &FormatOptions,
    engine: &str,
) -> Result<String, FormatError> {
    let route = resolve_route(Some(engine), options.pdf_intermediate.as_deref()).unwrap();
    let mut context = context();
    let mut source = document.clone();
    let asset = context
        .register_internal(
            "swatch.png".to_owned(),
            None,
            include_bytes!("raster-swatch.png").to_vec(),
        )
        .unwrap();
    source.media_references.push(MediaReference {
        logical_path: "swatch.png".to_owned(),
        digest: asset.digest,
    });
    source.media.insert(asset).unwrap();
    let mut document =
        untrusted::without_outside_references(&source, &[], route.intermediate, &mut context);
    images::stage(&mut document, &source, route, &mut context)?;
    render_intermediate(&document, options, route, &mut context)
        .map(|source| String::from_utf8(source).unwrap())
}

fn str(text: &str) -> Value {
    json!({"t": "Str", "c": text})
}

fn para(content: Value) -> Value {
    json!({"t": "Para", "c": content})
}

/// Attributes with every name that a writer looks at.
fn attr(id: &str, classes: &[&str]) -> Value {
    json!([
        id,
        classes,
        [
            ["latex-placement", "htbp"],
            ["startFrom", "3"],
            ["escapechar", "Q"],
            ["mathescape", "true"],
            ["caption", "Tide"],
            ["entry-spacing", "0"],
            ["typst:fill", "red"],
            ["typst:text:size", "8pt"],
            ["width", "50%"],
            ["style", "color: red"],
            ["lang", "de"],
            ["dir", "rtl"],
            ["onfocus", "x"],
            ["rel", "attachment"],
            ["totalwidth", "4cm"],
            ["align", "top"],
            ["key", "value"]
        ]
    ])
}

fn citation(id: &str, mode: &str) -> Value {
    json!({
        "citationId": id, "citationPrefix": [str("see")], "citationSuffix": [str("p. 3")],
        "citationMode": {"t": mode}, "citationNoteNum": 1, "citationHash": 0
    })
}

fn cell(content: Value, span: i64) -> Value {
    json!([["c1", [], [["typst:fill", "red"]]], {"t": "AlignDefault"}, span, 1, content])
}

/// A document with every constructor that holds a string.
fn sample() -> Value {
    let none = json!(["", [], []]);
    let code = |id: &str, classes: &[&str]| json!({"t": "CodeBlock", "c": [attr(id, classes), "wind\ntide"]});
    let plain_code = json!({"t": "CodeBlock", "c": [none, "wind"]});
    let note = json!({"t": "Note", "c": [para(json!([str("note")])), plain_code]});
    let inline_code = json!({"t": "Code", "c": [none, "wind"]});
    let image = json!({"t": "Image", "c": [
        attr("picture", &["photo"]), [str("picture"), note, inline_code], ["swatch.png", "title"]
    ]});
    let row = |span| {
        json!([
            none,
            [
                cell(json!([plain_code]), span),
                cell(json!([para(json!([str("cell")]))]), 1)
            ]
        ])
    };
    json!({
        "pandoc-api-version": [1, 23, 1],
        "meta": {
            "title": {"t": "MetaInlines", "c": [str("Title"), note, inline_code, image]},
            "subtitle": {"t": "MetaString", "c": "Subtitle words"},
            "author": {"t": "MetaList", "c": [
                {"t": "MetaInlines", "c": [str("Author")]}, {"t": "MetaString", "c": "Author two"}
            ]},
            "date": {"t": "MetaInlines", "c": [str("Date")]},
            "keywords": {"t": "MetaList", "c": [
                {"t": "MetaInlines", "c": [str("one"), {"t": "Quoted", "c": [{"t": "DoubleQuote"}, [str("two")]]}]},
                {"t": "MetaInlines", "c": [{"t": "Link", "c": [none, [str("three")], ["address", ""]]}]}
            ]},
            "abstract": {"t": "MetaBlocks", "c": [para(json!([str("Abstract")])), plain_code]},
            "thanks": {"t": "MetaInlines", "c": [str("Thanks")]},
            "toc-title": {"t": "MetaString", "c": "Contents"},
            "nocite": {"t": "MetaInlines", "c": [
                {"t": "Cite", "c": [[citation("uncited", "NormalCitation")], [str("uncited")]]}
            ]}
        },
        "blocks": [
            {"t": "Header", "c": [1, attr("first", &["unnumbered"]), [str("Heading"), note, inline_code, image]]},
            para(json!([
                str("text"), {"t": "Space"}, str("."),
                {"t": "Emph", "c": [str("emph"), note]}, str("after"),
                {"t": "Quoted", "c": [{"t": "SingleQuote"}, [str("quoted")]]},
                {"t": "Underline", "c": [str("under"), inline_code]},
                {"t": "Span", "c": [attr("span", &["mark"]), [str("span")]]},
                {"t": "Span", "c": [["", ["csl-left-margin"], []], [str("margin")]]},
                {"t": "Code", "c": [attr("", &["python"]), "x = 1"]}, inline_code,
                {"t": "Link", "c": [attr("link", &[]), [str("link")], ["http://host.example/a", "title"]]},
                {"t": "Link", "c": [none, [str("inner")], ["#first", "title"]]},
                {"t": "Link", "c": [["", [], [["reference-type", "ref"]]], [str("inner")], ["#first", ""]]},
                image, note
            ])),
            para(json!([
                {"t": "Cite", "c": [[citation("one", "NormalCitation")], [str("One")]]},
                {"t": "Cite", "c": [[citation("two", "AuthorInText"), citation("three", "SuppressAuthor")], [str("Two")]]}
            ])),
            code("code1", &[]), code("code2", &["python", "numberLines"]), code("code3", &["tide"]), code("code4", &["haskell", "literate"]),
            {"t": "LineBlock", "c": [[str("line")], [str("line")]]},
            {"t": "BlockQuote", "c": [para(json!([str("quote")]))]},
            {"t": "BulletList", "c": [[{"t": "Plain", "c": [str("item")]}, plain_code]]},
            {"t": "OrderedList", "c": [[2, {"t": "LowerRoman"}, {"t": "TwoParens"}], [[para(json!([str("item")]))]]]},
            {"t": "DefinitionList", "c": [[[str("term"), note], [[para(json!([str("definition")]))]]]]},
            {"t": "Figure", "c": [attr("figure", &[]), [[str("short")], [{"t": "Plain", "c": [str("caption"), note]}]],
                [{"t": "Plain", "c": [str("figure")]}]]},
            {"t": "Figure", "c": [attr("photo", &[]), [null, [{"t": "Plain", "c": [str("caption")]}]],
                [{"t": "Plain", "c": [image]}]]},
            {"t": "Table", "c": [attr("table", &[]), [null, [{"t": "Plain", "c": [str("caption")]}]],
                [[{"t": "AlignLeft"}, {"t": "ColWidth", "c": 0.5}], [{"t": "AlignDefault"}, {"t": "ColWidthDefault"}]],
                [none, [row(1)]], [[none, 0, [], [row(2), row(1)]]], [none, []]]},
            {"t": "Div", "c": [attr("div", &["column"]), [para(json!([str("div")]))]]},
            {"t": "Div", "c": [attr("refs", &["csl-bib-body", "hanging-indent"]), [
                {"t": "Div", "c": [["ref-one", ["csl-entry"], []], [para(json!([str("entry")]))]]}
            ]]}
        ]
    })
}

/// JSON pointers to all strings but the names of constructors.
fn strings(value: &Value, path: &str, found: &mut Vec<String>) {
    match value {
        Value::String(_) => found.push(path.to_owned()),
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                strings(value, &format!("{path}/{index}"), found);
            }
        }
        Value::Object(fields) => {
            for (name, value) in fields.iter().filter(|(name, _)| *name != "t") {
                strings(value, &format!("{path}/{name}"), found);
            }
        }
        _ => {}
    }
}

fn variants(intermediate: Intermediate) -> Vec<(&'static str, FormatOptions)> {
    let with = |change: fn(&mut FormatOptions)| {
        let mut options = FormatOptions::default();
        change(&mut options);
        options
    };
    let mut variants = vec![
        (
            "--number-sections --toc",
            with(|options| {
                options.number_sections = true;
                options.table_of_contents = true;
            }),
        ),
        (
            "--syntax-highlighting=none",
            with(|options| options.syntax_highlighting = SyntaxHighlighting::None),
        ),
        (
            "--syntax-highlighting=idiomatic",
            with(|options| options.syntax_highlighting = SyntaxHighlighting::Idiomatic),
        ),
        (
            "--syntax-highlighting=tango",
            with(|options| {
                options.syntax_highlighting = SyntaxHighlighting::Style("tango".into());
            }),
        ),
    ];
    // Extensions come with a format that is asked for by name.
    for (name, enabled) in match intermediate {
        Intermediate::Latex | Intermediate::Beamer => {
            &[("literate_haskell", true), ("smart", false)][..]
        }
        Intermediate::Context => &[("ntb", true), ("tagging", true)],
        Intermediate::Typst => &[("citations", false), ("smart", false)],
        Intermediate::Html | Intermediate::Ms => &[],
    } {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: (*name).to_owned(),
                enabled: *enabled,
            }],
            ..FormatOptions::default()
        };
        variants.push((name, options));
    }
    if intermediate.is_latex() {
        for method in [CiteMethod::Natbib, CiteMethod::Biblatex] {
            let options = FormatOptions {
                cite_method: Some(method),
                ..FormatOptions::default()
            };
            variants.push(("--natbib or --biblatex", options));
        }
    }
    variants
}

/// Strings that are hostile at the same time. Set it to 1 for an exhaustive
/// run, which takes minutes.
const GROUP: usize = 16;

fn attack(engine: &str, payloads: &[&str], is_live: &dyn Fn(&str) -> Option<String>) {
    attack_format(engine, None, payloads, is_live);
}

fn attack_format(
    engine: &str,
    format: Option<&str>,
    payloads: &[&str],
    is_live: &dyn Fn(&str) -> Option<String>,
) {
    let sample = sample();
    let mut paths = Vec::new();
    strings(&sample["meta"], "/meta", &mut paths);
    strings(&sample["blocks"], "/blocks", &mut paths);
    assert!(paths.len() > 150, "{}", paths.len());
    let mut failures = Vec::new();
    for (name, options) in variants(resolve_route(Some(engine), format).unwrap().intermediate) {
        let options = FormatOptions {
            pdf_intermediate: format.map(str::to_owned),
            ..options
        };
        let source = |sample: &Value| {
            let document = json::decode(sample.to_string().as_bytes()).unwrap();
            source_for(&document, &options, engine)
        };
        let harmless = source(&sample).unwrap_or_else(|error| panic!("{engine} {name}: {error}"));
        assert_eq!(is_live(&harmless), None, "{engine} {name}: {harmless}");
        for payload in payloads {
            let live = |paths: &[String]| {
                let mut hostile = sample.clone();
                for path in paths {
                    *hostile.pointer_mut(path).unwrap() = (*payload).into();
                }
                source(&hostile).map(|source| is_live(&source))
            };
            // Most strings are only escaped, so a few at a time will do; one
            // that is refused must not hide the others. Metadata has more
            // kinds of places, so its strings go one by one.
            let (metadata, blocks) = paths.split_at(
                paths
                    .iter()
                    .filter(|path| path.starts_with("/meta"))
                    .count(),
            );
            for group in metadata.chunks(1).chain(blocks.chunks(GROUP)) {
                let together = live(group);
                if together.as_ref().is_ok_and(Option::is_none) {
                    continue;
                }
                let count = failures.len();
                for path in group {
                    if let Ok(Some(place)) = live(std::slice::from_ref(path)) {
                        failures.push(format!("{name} {path} {payload:?}: {place}"));
                    }
                }
                if let Ok(Some(place)) = together
                    && failures.len() == count
                {
                    failures.push(format!("{name} {group:?} {payload:?}: {place}"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{engine}: {} live:\n{}",
        failures.len(),
        failures[..failures.len().min(25)].join("\n")
    );
}

fn around(source: &str, at: usize) -> String {
    let start = source[..at]
        .char_indices()
        .rev()
        .nth(60)
        .map_or(0, |(at, _)| at);
    source[start..].chars().take(100).collect()
}

/// Where TeX would execute `\hostile`. Verbatim text is only that outside the
/// arguments of commands.
fn live_tex(source: &str, body: &str, environments: &[(&str, &str)]) -> Option<String> {
    let (preamble, _) = source.split_once(body).unwrap();
    let mut at = 0;
    let mut braces: Vec<bool> = Vec::new();
    while at < source.len() {
        let rest = &source[at..];
        for (open, close) in environments {
            if at > preamble.len() && rest.starts_with(open) {
                let content = &rest[open.len()..];
                let Some(end) = content.find(close) else {
                    return Some(format!("unclosed: {}", around(source, at)));
                };
                if content[..end]
                    .split_once('\n')
                    .is_some_and(|(_, text)| text.contains("hostile"))
                    && braces.iter().any(|allowed| !allowed)
                {
                    return Some(format!("in an argument: {}", around(source, at)));
                }
                if *open == "\\starttyping" && content[..end].trim_start().starts_with('[') {
                    return Some(format!("options: {}", around(source, at)));
                }
                let options = content.lines().next().unwrap_or_default();
                if ["escape", "texcl", "moredelim"]
                    .iter()
                    .any(|name| options.contains(name))
                {
                    return Some(format!("options: {options}"));
                }
                at += open.len() + end + close.len();
            }
        }
        let rest = &source[at..];
        let Some(ch) = rest.chars().next() else { break };
        if rest.starts_with("^^5c") || rest.starts_with("\\hostile") {
            return Some(around(source, at));
        }
        match ch {
            '\\' => at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
            '%' => at += rest.find('\n').unwrap_or(rest.len()),
            '{' => {
                let before = &source[..at];
                braces.push(
                    before.ends_with("\\footnote")
                        || before.ends_with('}') && before.contains("\\pandocfootnotetext")
                        || rest.starts_with("{\\def\\LTcaptype"),
                );
                at += 1;
            }
            '}' => {
                braces.pop();
                at += 1;
            }
            _ => at += ch.len_utf8(),
        }
    }
    None
}

#[test]
fn no_string_of_a_document_reaches_latex_as_a_command() {
    let environments = [
        ("\\begin{verbatim}", "\\end{verbatim}"),
        ("\\begin{Verbatim}", "\\end{Verbatim}"),
        ("\\begin{lstlisting}", "\\end{lstlisting}"),
        ("\\begin{code}", "\\end{code}"),
    ];
    // The source is the same for all TeX engines.
    attack(
        "pdflatex",
        &[
            "x\\hostile",
            "}\\hostile{",
            "]\\hostile[",
            "%\n\\hostile",
            "^^5chostile",
            "\\end{verbatim}\n\\end{Verbatim}\n\\end{lstlisting}\n\\end{code}\n\\hostile",
        ],
        &|source| live_tex(source, "\\begin{document}", &environments),
    );
}

/// What the attacks on pdflatex show then holds for the others as well.
#[test]
fn a_dev_engine_gets_the_same_source_as_the_engine_it_is_named_after() {
    assert_same_source(&[("pdflatex", "pdflatex-dev"), ("lualatex", "lualatex-dev")]);
}

#[test]
fn every_latex_engine_gets_the_source_of_pdflatex() {
    assert_same_source(&[
        ("pdflatex", "xelatex"),
        ("pdflatex", "lualatex"),
        ("pdflatex", "latexmk"),
        ("pdflatex", "tectonic"),
    ]);
}

fn assert_same_source(pairs: &[(&str, &str)]) {
    let hostile = sample()
        .to_string()
        .replace("\"wind\"", "\"}\\\\hostile{\"");
    let samples = [sample().to_string(), hostile];
    assert_ne!(samples[0], samples[1]);
    for &(engine, other) in pairs {
        for format in ["latex", "beamer"] {
            let intermediate = resolve_route(Some(other), Some(format))
                .unwrap()
                .intermediate;
            for (name, options) in variants(intermediate) {
                let options = FormatOptions {
                    pdf_intermediate: Some(format.to_owned()),
                    ..options
                };
                for sample in &samples {
                    let document = json::decode(sample.as_bytes()).unwrap();
                    let source = |engine| {
                        source_for(&document, &options, engine).map_err(|error| error.to_string())
                    };
                    assert_eq!(source(other), source(engine), "{other} {format} {name}");
                }
            }
        }
    }
}

/// The content of a slide is an argument, even where it has verbatim text.
#[test]
fn no_string_of_a_document_reaches_a_slide_as_a_command() {
    let environments = [
        ("\\begin{verbatim}", "\\end{verbatim}"),
        ("\\begin{Verbatim}", "\\end{Verbatim}"),
        ("\\begin{lstlisting}", "\\end{lstlisting}"),
        ("\\begin{code}", "\\end{code}"),
    ];
    attack_format(
        "pdflatex",
        Some("beamer"),
        &[
            "x\\hostile",
            "}\\hostile{",
            "]\\hostile[",
            "%\n\\hostile",
            "^^5chostile",
            "<x>\\hostile",
            "\\end{frame}\n\\end{code}\n\\end{verbatim}\n\\end{lstlisting}\n\\hostile",
        ],
        &|source| {
            live_tex(source, "\\begin{document}", &environments).or_else(|| {
                environments.iter().find_map(|(open, close)| {
                    source
                        .split(open)
                        .skip(1)
                        .filter_map(|rest| rest.split(close).next()?.split_once('\n'))
                        .map(|(_, code)| code)
                        .find(|code| code.contains("hostile"))
                        .map(|code| format!("verbatim: {code}"))
                })
            })
        },
    );
}

#[test]
fn a_slide_keeps_only_harmless_frame_options() {
    let mut attr = Attr::empty();
    attr.classes = ["plain", "environment", "fragile"]
        .map(str::to_owned)
        .into();
    attr.key_values = [
        ("shrink", "10"),
        ("fragile", "false"),
        ("environment", "hostile"),
        ("label", "x]\\hostile"),
        ("frameoptions", "t,environment=hostile"),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .into();
    let mut document = Document::empty();
    document.blocks = vec![
        Block::Header(1, attr, vec![Inline::Str("Slide".into())]),
        Block::Para(vec![Inline::Str("[environment=x]".into())]),
    ];
    let options = FormatOptions {
        pdf_intermediate: Some("beamer".into()),
        ..FormatOptions::default()
    };
    let source = source_for(&document, &options, "pdflatex").unwrap();
    assert!(source.contains("\\begin{frame}[plain,fragile,shrink=10]{Slide}"));
    assert!(source.contains("{[}environment=x{]}"));
}

#[test]
fn no_string_of_a_document_reaches_context_as_a_command() {
    attack(
        "context",
        &[
            "x\\hostile",
            ")]}\\hostile{",
            "%\n\\hostile",
            "^^5chostile",
            "\\stoptyping\n\\stopbuffer\n\\hostile",
            "[escape=yes]\n/BTEX\\hostile/ETEX",
        ],
        &|source| live_tex(source, "\\starttext", &[("\\starttyping", "\\stoptyping")]),
    );
}

#[test]
fn no_string_of_a_document_becomes_a_groff_request() {
    let options = variants(Intermediate::Ms).remove(0).1;
    let document = json::decode(sample().to_string().as_bytes()).unwrap();
    let source = source_for(&document, &options, "groff").unwrap();
    assert!(source.contains(".pdfhref"));
    for engine in ["groff", "pdfroff"] {
        attack(
            engine,
            &[
                ".hostile",
                "'hostile",
                "x\n.hostile",
                "x\n'hostile",
                "\" \n.  hostile",
                "\u{1}.hostile",
                "\\*[hostile]",
                "\\hostile",
            ],
            &|source| {
                let is_request = source.lines().any(|line| {
                    line.strip_prefix(['.', '\''])
                        .is_some_and(|line| line.trim_start().starts_with("hostile"))
                });
                let is_escape = ["\\*[hostile", "\\hostile"].iter().any(|escape| {
                    source.match_indices(escape).any(|(at, _)| {
                        let before = &source[..at];
                        (before.len() - before.trim_end_matches('\\').len()) % 2 == 0
                    })
                });
                (is_request || is_escape)
                    .then(|| around(source, source.find("hostile").unwrap_or_default()))
            },
        );
    }
}

/// An `@` ends an inline formula, after which eqn reads text, and it includes
/// files.
#[test]
fn only_formulae_have_the_delimiter_of_eqn() {
    let link = |url: &str| {
        Inline::Link(
            Attr::empty(),
            vec![Inline::Str("link".into())],
            Target {
                url: url.into(),
                title: String::new(),
            },
        )
    };
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Math(MathType::InlineMath, "x".into()),
        Inline::Math(MathType::InlineMath, "a @ b".into()),
        Inline::Str("include @ hostile".into()),
        link("http://host.example/@include~hostile~@"),
        link("#@include"),
    ]));
    let source = source_for(&document, &FormatOptions::default(), "groff").unwrap();
    let body = source.split_once("delim @@").unwrap().1;
    assert_eq!(body.matches('@').count(), 2, "{body}");
    assert!(body.contains("@x@") && body.contains("$a \\(at b$"));
}

/// Reads Typst source as far as needed to tell text from code.
struct Typst<'a> {
    source: &'a [char],
    at: usize,
}

type Scan = Result<(), String>;

impl Typst<'_> {
    fn check(source: &str) -> Option<String> {
        let source = source.chars().collect::<Vec<_>>();
        let mut scanner = Typst {
            source: &source,
            at: 0,
        };
        let result = scanner.markup(false);
        result.err().map(|problem| {
            let start = scanner.at.saturating_sub(80);
            let end = source.len().min(scanner.at + 30);
            let near = source[start..end].iter().collect::<String>();
            format!("{problem}: {near:?}")
        })
    }

    fn peek(&self, ahead: usize) -> char {
        self.source.get(self.at + ahead).copied().unwrap_or('\0')
    }

    fn is_done(&self) -> bool {
        self.at >= self.source.len()
    }

    /// Skip a comment or a raw block, if there is one here.
    fn skip(&mut self) -> Result<bool, String> {
        match (self.peek(0), self.peek(1)) {
            ('/', '/') => {
                while !self.is_done() && self.peek(0) != '\n' {
                    self.at += 1;
                }
            }
            // Only the definitions for highlighted code have one.
            ('/', '*') => {
                let rest = self.source[self.at..].iter().collect::<String>();
                if !rest.starts_with("/* Function definitions for syntax highlighting") {
                    return Err("block comment".into());
                }
                self.at += rest.chars().count().min(
                    rest[..rest.find("*/").unwrap_or(rest.len())]
                        .chars()
                        .count()
                        + 2,
                );
            }
            ('`', _) => {
                let mut fence = 0;
                while self.peek(0) == '`' {
                    fence += 1;
                    self.at += 1;
                }
                if fence == 2 {
                    return Ok(true);
                }
                let mut run = 0;
                while run < fence {
                    if self.is_done() {
                        return Err("raw text without an end".into());
                    }
                    run = if self.peek(0) == '`' { run + 1 } else { 0 };
                    self.at += 1;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn markup(&mut self, is_nested: bool) -> Scan {
        let mut depth = 0;
        while !self.is_done() {
            if self.skip()? {
                continue;
            }
            let ch = self.peek(0);
            self.at += 1;
            match ch {
                '\\' => self.at += 1,
                '#' => self.expression()?,
                '$' => self.math()?,
                '[' => depth += 1,
                ']' if depth > 0 => depth -= 1,
                ']' if is_nested => return Ok(()),
                ']' => return Err("bracket without its partner".into()),
                _ => {}
            }
        }
        if is_nested {
            Err("content without an end".into())
        } else {
            Ok(())
        }
    }

    fn word(&mut self) -> Result<String, String> {
        let mut word = String::new();
        while self.peek(0).is_alphanumeric() || matches!(self.peek(0), '_' | '-') {
            word.push(self.peek(0));
            self.at += 1;
        }
        if word.contains("hostile") {
            return Err("code".into());
        }
        Ok(word)
    }

    /// What follows a `#` in text.
    fn expression(&mut self) -> Scan {
        let word = self.word()?;
        if matches!(word.as_str(), "let" | "set" | "show" | "import" | "include") {
            return self.code('\n');
        }
        loop {
            match self.peek(0) {
                '(' => {
                    self.at += 1;
                    self.code(')')?;
                }
                '{' if word.is_empty() => {
                    self.at += 1;
                    self.code('}')?;
                }
                '[' => {
                    self.at += 1;
                    self.markup(true)?;
                }
                '.' if self.peek(1).is_alphabetic() => {
                    self.at += 1;
                    self.word()?;
                }
                _ => return Ok(()),
            }
        }
    }

    fn code(&mut self, end: char) -> Scan {
        while !self.is_done() {
            if self.skip()? {
                continue;
            }
            let ch = self.peek(0);
            if ch.is_alphabetic() {
                self.word()?;
                continue;
            }
            self.at += 1;
            match ch {
                _ if ch == end || end == '\n' && ch == ';' => return Ok(()),
                '"' => self.string()?,
                '(' => self.code(')')?,
                '{' => self.code('}')?,
                '[' => self.markup(true)?,
                '$' => self.math()?,
                ')' | '}' | ']' => return Err(format!("{ch} instead of {end}")),
                _ => {}
            }
        }
        Err("code without an end".into())
    }

    fn string(&mut self) -> Scan {
        while !self.is_done() {
            let ch = self.peek(0);
            self.at += 1;
            match ch {
                '\\' => self.at += 1,
                '"' => return Ok(()),
                _ => {}
            }
        }
        Err("string without an end".into())
    }

    fn math(&mut self) -> Scan {
        while !self.is_done() {
            if self.peek(0) != '`' && self.skip()? {
                continue;
            }
            let ch = self.peek(0);
            self.at += 1;
            match ch {
                '\\' => self.at += 1,
                '"' => self.string()?,
                '#' => self.expression()?,
                '$' => return Ok(()),
                _ => {}
            }
        }
        Err("formula without an end".into())
    }
}

#[test]
fn no_string_of_a_document_reaches_typst_as_code() {
    attack(
        "typst",
        &[
            "#hostile()",
            "hostile(1)",
            ".hostile(1)",
            "]#hostile()[",
            "x```\n#hostile()\n```",
            "\")#hostile(\"",
            "\", hostile(1), \"",
            "(1",
            "\"",
            "//",
            "",
        ],
        &Typst::check,
    );
}

/// Harmless pieces of text must not become code when they meet.
#[test]
fn neighbours_in_typst_do_not_combine_to_code() {
    let text = |text: &str| Inline::Str(text.into());
    let code = |text: &str| Inline::Code(Attr::empty(), text.into());
    let formula = |text: &str| Inline::Math(MathType::InlineMath, text.into());
    let pieces = [
        text("."),
        text("/"),
        text("*"),
        text("("),
        text("a/"),
        text("hostile(1)"),
        text("(hostile)"),
        text("[hostile]"),
        text(""),
        code(""),
        code("a"),
        code("#hostile()"),
        code("`"),
        formula("a//b"),
        formula("\\text{/}/"),
        Inline::Space,
        Inline::Emph(vec![text("/")]),
        Inline::Span(Attr::empty(), vec![text("hostile(1)")]),
        Inline::Note(vec![Block::CodeBlock(Attr::empty(), "#hostile()".into())]),
    ];
    let options = FormatOptions::default();
    for first in &pieces {
        for second in &pieces {
            for third in &pieces {
                let mut document = Document::empty();
                document.blocks = vec![
                    Block::Para(vec![
                        Inline::Strong(vec![text("start")]),
                        first.clone(),
                        second.clone(),
                        third.clone(),
                    ]),
                    Block::CodeBlock(Attr::empty(), "#hostile()".into()),
                ];
                let route = resolve_route(Some("typst"), None).unwrap();
                let guarded = super::guarded(&document, &options, route, &mut context()).unwrap();
                let mut output = crate::registry::BufferedOutput::default();
                crate::registry::FormatRegistry::builtins()
                    .writer("typst")
                    .unwrap()
                    .write(&guarded, &options, &mut context(), &mut output)
                    .unwrap();
                let source = String::from_utf8(output.main).unwrap();
                assert_eq!(Typst::check(&source), None, "{source}");
            }
        }
    }
}

#[test]
fn html_attributes_neither_run_scripts_nor_name_files() {
    attack(
        "weasyprint",
        &[
            "\"><script>hostile()</script>",
            "</style><script>hostile()</script>",
            "1px;background:url(file:///hostile)",
            "file:///hostile",
            "x onfocus=hostile()",
        ],
        &|source| {
            let mut rest = source;
            while let Some(at) = rest.find('<') {
                let tag = &rest[at + 1..];
                let mut in_value = false;
                let end = tag
                    .find(|ch| {
                        in_value ^= ch == '"';
                        ch == '>' && !in_value
                    })
                    .unwrap_or(tag.len());
                rest = &tag[end..];
                let tag = &tag[..end];
                let names = tag
                    .split('"')
                    .step_by(2)
                    .flat_map(str::split_whitespace)
                    .map(|name| name.trim_end_matches('='));
                let is_link = tag.split_whitespace().next() == Some("a");
                let is_active = tag.starts_with("script")
                    || names.clone().any(|name| name.starts_with("on"))
                    || is_link && names.clone().any(|name| name == "rel")
                    || !is_link && names.clone().any(|name| name == "href")
                    // Images are part of the source.
                    || names.clone().filter(|name| *name == "src").count()
                        > tag.matches("src=\"data:image/png;base64,").count()
                    || tag
                        .split("style=\"")
                        .skip(1)
                        .any(|style| style.split('"').next().unwrap_or_default().contains("url("));
                if is_active {
                    return Some(tag.to_owned());
                }
            }
            None
        },
    );
}

#[test]
fn markup_in_metadata_cannot_end_an_html_attribute() {
    let link = Inline::Link(
        Attr::empty(),
        vec![Inline::Str("kept".into())],
        Target {
            url: " http-equiv=refresh content=0;url=file:///hostile".into(),
            title: String::new(),
        },
    );
    let mut fields = template_variables(&["default.html5", "styles.html"]);
    assert!(fields.iter().any(|name| name == "lang"));
    fields.retain(|name| name != "body");
    let mark = Inline::Str("\" http-equiv=refresh".into());
    let values = fields
        .iter()
        .flat_map(|field| [(field, &link), (field, &mark)]);
    for (field, inline) in values {
        let mut document = Document::empty();
        let value = MetaValue::Inlines(vec![inline.clone()]);
        document.metadata.insert(field.clone(), value);
        let source = source_for(&document, &FormatOptions::default(), "wkhtmltopdf").unwrap();
        for tag in source.split('<').skip(1) {
            // An even number of quotation marks before the text: not in a value.
            let is_outside = tag.split_once("http-equiv").is_some_and(|(before, _)| {
                before.matches('"').count() % 2 == 0 && !before.contains('>')
            });
            assert!(!is_outside, "{field}: {tag}");
        }
        let nested = source
            .split("content=\"")
            .chain(source.split("lang=\""))
            .skip(1)
            .any(|value| value.split('"').next().unwrap_or_default().contains("<a"));
        assert!(!nested, "{field}: {source}");
    }
}

/// All fields of the metadata that a template names, in turn.
fn template_variables(names: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for name in names {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("templates")
            .join(name);
        let source = std::fs::read_to_string(path).unwrap();
        for line in source.lines().filter(|line| !line.starts_with("$--")) {
            for directive in line.split('$').skip(1).step_by(2) {
                let name = directive
                    .strip_prefix("if(")
                    .or_else(|| directive.strip_prefix("elseif("))
                    .or_else(|| directive.strip_prefix("for("))
                    .unwrap_or(directive);
                let end = name
                    .find(|ch: char| !(ch.is_ascii_alphanumeric() || "-_".contains(ch)))
                    .unwrap_or(name.len());
                let (name, rest) = name.split_at(end);
                let is_name = matches!(rest.chars().next(), None | Some('.' | ')' | '/'))
                    && !rest.ends_with("()")
                    && name.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && !matches!(name, "it" | "sep" | "else" | "endif" | "endfor");
                if is_name && !found.iter().any(|other| other == name) {
                    found.push(name.to_owned());
                }
            }
        }
    }
    found
}

const TEMPLATES: [(Intermediate, &str, &[&str]); 5] = [
    (
        Intermediate::Beamer,
        "pdflatex",
        &[
            "default.beamer",
            "passoptions.latex",
            "fonts.latex",
            "font-settings.latex",
            "common.latex",
            "after-header-includes.latex",
            "hypersetup.latex",
        ],
    ),
    (
        Intermediate::Latex,
        "lualatex",
        &[
            "default.latex",
            "document-metadata.latex",
            "passoptions.latex",
            "fonts.latex",
            "font-settings.latex",
            "common.latex",
            "after-header-includes.latex",
            "hypersetup.latex",
        ],
    ),
    (Intermediate::Context, "context", &["default.context"]),
    (Intermediate::Ms, "groff", &["default.ms"]),
    (Intermediate::Typst, "typst", &["default.typst"]),
];

#[test]
fn every_variable_of_a_template_is_text_or_a_setting() {
    for (intermediate, _, templates) in TEMPLATES {
        let variables = template_variables(templates);
        assert!(variables.iter().any(|name| name == "title"));
        for name in &variables {
            let is_setting = is_setting_name(intermediate, name);
            let is_prose = PROSE_FIELDS.contains(&name.as_str());
            assert!(is_setting ^ is_prose, "{intermediate:?}: {name}");
        }
    }
}

#[test]
fn metadata_reaches_the_places_of_settings_only_as_plain_words() {
    let text = |text: &str| MetaValue::Inlines(vec![Inline::Str(text.into())]);
    for (intermediate, engine, templates) in TEMPLATES {
        for name in template_variables(templates) {
            let mut hostile = vec![
                text("read(str.from-unicode(47))"),
                text("x]\\hostile"),
                text("/etc/hostile"),
                text("../hostile"),
                text("x\n.hostile"),
                MetaValue::Inlines(vec![Inline::Code(Attr::empty(), "hostile".into())]),
                MetaValue::Map([("a]\\hostile".to_owned(), text("x"))].into()),
            ];
            if !is_setting_name(intermediate, &name) {
                continue;
            }
            if name == "bibliography" || name == "bibliographystyle" {
                hostile.drain(2..4);
            }
            if intermediate != Intermediate::Typst {
                hostile.remove(0);
            }
            for value in hostile {
                let mut document = Document::empty();
                document.metadata.insert(name.clone(), value.clone());
                // `untrusted` drops a few of these fields.
                let options = FormatOptions {
                    pdf_intermediate: Some(intermediate.writer().to_owned()),
                    ..FormatOptions::default()
                };
                if let Ok(source) = source_for(&document, &options, engine) {
                    assert!(
                        !source.contains("hostile") && !source.contains("from-unicode"),
                        "{engine} {name} {value:?}"
                    );
                }
            }
        }
    }
}

/// Babel takes the backticks of TeX quotes for commands in Hungarian.
#[test]
fn tex_gets_quotes_and_dashes_as_characters_unless_its_path_is_given() {
    let quoted = Inline::Quoted(QuoteType::DoubleQuote, vec![Inline::Str("a—b".into())]);
    let document = Document {
        blocks: vec![Block::Para(vec![quoted])],
        ..Document::empty()
    };
    for (engine, path, expected) in [
        ("pdflatex", None, "“a—b”"),
        ("xelatex", Some("xelatex"), "“a—b”"),
        ("xelatex", Some("/usr/bin/xelatex"), "``a---b''"),
        ("context", Some("context"), "\\quotation{a—b}"),
        ("context", Some("/usr/bin/context"), "\\quotation{a---b}"),
    ] {
        let options = FormatOptions {
            pdf_engine: path.map(str::to_owned),
            ..FormatOptions::default()
        };
        let source = source_for(&document, &options, engine).unwrap();
        assert!(source.contains(expected), "{engine} {path:?}: {source}");
    }
}

#[test]
fn ordinary_documents_pass() {
    let text = |text: &str| MetaValue::Inlines(crate::template::words(text));
    for (engine, fields) in [
        (
            "xelatex",
            &[
                ("documentclass", "scrartcl"),
                ("geometry", "margin=1in, top=2cm"),
                ("fontsize", "12pt"),
                ("mainfont", "TeX Gyre Pagella"),
                ("mainfontoptions", "ItalicFont=*-Italic"),
                ("linkcolor", "blue!50!black"),
                ("bibliography", "../my_refs/sea.bib"),
                ("lang", "en-GB"),
            ][..],
        ),
        (
            "typst",
            &[
                ("fontsize", "12pt"),
                ("linestretch", "1.25"),
                ("papersize", "a4"),
                ("mainfont", "Libertinus Serif"),
                ("bibliography", "refs/sea.bib"),
            ],
        ),
        (
            "context",
            &[
                ("papersize", "A4"),
                ("fontsize", "12pt"),
                ("margin-left", "2cm"),
            ],
        ),
        ("groff", &[("pointsize", "12p"), ("fontfamily", "P")]),
    ] {
        let mut document = Document::empty();
        for (name, value) in fields {
            document.metadata.insert((*name).into(), text(value));
        }
        let mut classed = Attr::empty();
        classed.classes = vec!["rust,ignore".into(), "numberLines".into()];
        classed.key_values = vec![
            ("startFrom".into(), "3".into()),
            ("filename".into(), "a_b.rs".into()),
        ];
        let mut placed = Attr::empty();
        placed.key_values = vec![("latex-placement".into(), "H!".into())];
        let link = |url: &str| {
            Inline::Link(
                Attr::empty(),
                vec![Inline::Str("link".into())],
                Target {
                    url: url.into(),
                    title: String::new(),
                },
            )
        };
        document.blocks = vec![
            Block::CodeBlock(classed, "fn main() {}\n".into()),
            Block::Figure(
                placed,
                folio_core::model::Caption {
                    short: None,
                    long: Vec::new(),
                },
                vec![Block::Plain(vec![Inline::Str("figure".into())])],
            ),
            Block::Para(vec![link("http://host.example/a%20b?c=d&e=f_g#h")]),
        ];
        for highlighting in [SyntaxHighlighting::Default, SyntaxHighlighting::Idiomatic] {
            let options = FormatOptions {
                syntax_highlighting: highlighting,
                cite_method: (engine == "xelatex").then_some(CiteMethod::Natbib),
                ..FormatOptions::default()
            };
            let source = source_for(&document, &options, engine)
                .unwrap_or_else(|error| panic!("{engine}: {error}"));
            assert!(
                source.contains("%20b?c=d&e=f_g") || engine == "groff",
                "{engine}"
            );
            assert!(engine != "xelatex" || source.contains("\\begin{figure}[H!]"));
            for (_, value) in fields.iter().filter(|(name, _)| *name != "margin-left") {
                let value = value.replace('_', "\\_");
                assert!(
                    source.contains(&value) || source.contains(&value.to_lowercase()),
                    "{engine} {value}"
                );
            }
        }
    }
}

#[test]
fn citation_keys_are_plain() {
    for key in [
        "doe99",
        "Doe:2020_a.b",
        "müller+2001",
        "10.1000/182",
        "a-b/c?d",
        "*",
    ] {
        assert!(super::is_citation_key(key), "{key}");
    }
    for key in ["a}\\input{b", "a%", "^^5cinput", "a\nb", "#1"] {
        assert!(!super::is_citation_key(key), "{key}");
    }
}

#[test]
fn attributes_for_typst_hold_one_value() {
    for value in [
        "red",
        "8pt",
        "50%",
        "rgb(\"#ff0000\")",
        "(top: 1pt, x: 2pt)",
        "1pt + red",
    ] {
        assert!(super::is_typst_argument(value), "{value}");
    }
    for value in [
        "\"",
        "(1",
        "1)",
        "1, 2",
        "include \"a.typ\"",
        "(import \"a\")",
        "",
    ] {
        assert!(!super::is_typst_argument(value), "{value}");
    }
}

/// A document cannot switch off what keeps code in its notes verbatim. Where
/// the user may have done so, the code is escaped.
#[test]
fn code_in_notes_is_never_read_as_commands() {
    let field = "verbatim-in-note";
    let code = json!({"t": "CodeBlock", "c": [["", [], []], "a \\qq{b} #1"]});
    let marked = json!({"t": "CodeBlock", "c": [["", ["python"], []], "z ^^5cqq"]});
    let blocks = json!([para(
        json!([str("x"), {"t": "Note", "c": [para(json!([str("n")])), code, marked]}])
    )]);
    let document = |meta: Value| {
        let text = json!({"pandoc-api-version": [1, 23, 1], "meta": meta, "blocks": blocks});
        json::decode(text.to_string().as_bytes()).unwrap()
    };
    for engine in ["pdflatex", "pdflatex-dev", "xelatex", "lualatex-dev"] {
        for value in [json!(false), json!(true)] {
            let meta = json!({field: {"t": "MetaBool", "c": value}});
            let source = source_for(&document(meta), &FormatOptions::default(), engine).unwrap();
            assert!(source.contains("\\VerbatimFootnotes"), "{source}");
            assert!(
                source.contains("\\begin{Verbatim}\na \\qq{b} #1"),
                "{source}"
            );
        }
        let mut by_variable = FormatOptions::default();
        by_variable.template.variables.define(field, false);
        let mut by_metadata = FormatOptions::default();
        by_metadata
            .template
            .metadata
            .push((field.into(), MetaValue::Bool(false)));
        for options in [by_variable, by_metadata] {
            let source = source_for(&document(json!({})), &options, engine).unwrap();
            assert!(
                !source.contains("\\qq") && !source.contains("^^"),
                "{source}"
            );
        }
    }
}
