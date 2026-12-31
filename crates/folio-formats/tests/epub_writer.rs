use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry, OutputKind};
use folio_formats::{ConversionContext, ResourceOptions};
use std::collections::BTreeMap;
use std::io::Cursor;

const ORDINARY: &str = include_str!("compat/epub/writer/ordinary.json");
const TWO_CHAPTERS: &str = include_str!("compat/epub/writer/two-chapters-cross-link.json");

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn package(json: &str, writer: &str, options: &FormatOptions) -> BTreeMap<String, String> {
    let document = folio_formats::json::decode(json.as_bytes()).unwrap();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer(writer)
        .unwrap()
        .write(&document, options, &mut context(), &mut output)
        .unwrap();
    assert!(output.named.is_empty());
    let mut package =
        folio_formats::package::Package::open(Cursor::new(output.main), Default::default())
            .unwrap();
    let names = package.names().map(str::to_owned).collect::<Vec<_>>();
    names
        .into_iter()
        .map(|name| {
            let bytes = package.read(&name).unwrap();
            (name, String::from_utf8_lossy(&bytes).into_owned())
        })
        .collect()
}

#[test]
fn book_formats_are_registered_as_packages() {
    let registry = FormatRegistry::builtins();
    for writer in ["epub", "epub2", "epub3", "chunkedhtml"] {
        assert_eq!(registry.output_kind(writer).unwrap(), OutputKind::Binary);
    }
}

#[test]
fn text_without_a_heading_gets_an_untitled_chapter() {
    let members = package(ORDINARY, "epub", &FormatOptions::default());
    assert_eq!(members["mimetype"], "application/epub+zip");
    let chapter = &members["EPUB/text/ch001.xhtml"];
    assert!(chapter.contains(
        "<section id=\"section\" class=\"level1 unnumbered\">\n<h1 class=\"unnumbered\"></h1>\n<p>"
    ));
    let opf = &members["EPUB/content.opf"];
    assert!(opf.contains("<package version=\"3.0\""));
    assert!(opf.contains("<itemref idref=\"title_page_xhtml\" linear=\"no\" />"));
    assert!(opf.contains("properties=\"nav\""));
}

#[test]
fn links_between_chapters_name_the_file_of_their_target() {
    for writer in ["epub2", "epub3"] {
        let members = package(TWO_CHAPTERS, writer, &FormatOptions::default());
        assert!(members["EPUB/text/ch001.xhtml"].contains("href=\"ch002.xhtml#second\""));
        assert!(members["EPUB/nav.xhtml"].contains("href=\"text/ch002.xhtml#second\""));
        assert!(members["EPUB/toc.ncx"].contains("src=\"text/ch002.xhtml#second\""));
    }
    let pages = package(TWO_CHAPTERS, "chunkedhtml", &FormatOptions::default());
    let linking = pages
        .values()
        .filter(|page| page.contains("#second\""))
        .count();
    assert_eq!(linking, 2, "the linking page and the site map");
}

#[test]
fn missing_media_and_raw_markup_keep_their_text() {
    let json = r##"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[
        {"t":"Header","c":[1,["_x",[],[]],[{"t":"Str","c":"A"}]]},
        {"t":"Para","c":[
            {"t":"Image","c":[["",[],[]],[],["no\"ne.png",""]]},
            {"t":"RawInline","c":["html","<img src='gone.png' alt='&lt;'>"]},
            {"t":"Link","c":[["",[],[]],[{"t":"Str","c":"l"}],["#_x",""]]}
        ]}
    ]}"##;
    let members = package(json, "epub3", &FormatOptions::default());
    let chapter = &members["EPUB/text/ch001.xhtml"];
    assert!(chapter.contains("<img src=\"../no&quot;ne.png\" alt=\"\" />"));
    assert!(chapter.contains("<img alt=\"&lt;\" src=\"../gone.png\">"));
    assert!(chapter.contains("<a href=\"ch001.xhtml#id__x\">l</a>"));
}

#[test]
fn page_names_stay_in_the_directory() {
    let json = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[
        {"t":"Header","c":[1,["../../x",[],[]],[{"t":"Str","c":"A"}]]}
    ]}"#;
    let mut options = FormatOptions::default();
    options.book.chunk_template = Some("%i".into());
    let members = package(json, "chunkedhtml", &options);
    assert!(members.contains_key("....x"), "{:?}", members.keys());
    options.book.chunk_template = Some("..".into());
    let document = folio_formats::json::decode(json.as_bytes()).unwrap();
    let result = FormatRegistry::builtins()
        .writer("chunkedhtml")
        .unwrap()
        .write(
            &document,
            &options,
            &mut context(),
            &mut BufferedOutput::default(),
        );
    assert!(result.is_err());
}

#[test]
fn deeply_nested_sections_are_refused_or_written() {
    let mut blocks = String::new();
    for level in 1..=600 {
        blocks.push_str(&format!(
            r#"{{"t":"Header","c":[{level},["",[],[]],[{{"t":"Str","c":"x"}}]]}},"#
        ));
    }
    let json = format!(
        r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{}]}}"#,
        blocks.trim_end_matches(',')
    );
    let document = folio_formats::json::decode(json.as_bytes()).unwrap();
    for writer in ["epub2", "epub3", "chunkedhtml"] {
        let result = FormatRegistry::builtins().writer(writer).unwrap().write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut BufferedOutput::default(),
        );
        assert!(result.unwrap_err().to_string().contains("nesting exceeds"));
    }
}

/// The attributes of a wrapper go to the element in it. The element keeps its
/// own value of each name that both have.
#[test]
fn a_wrapper_repeats_no_attribute_of_the_element_in_it() {
    let json = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Div","c":[["outer",["b"],[["wrapper","1"],["data-pos","2"],["title","kept"]]],[{"t":"Plain","c":[{"t":"Span","c":[["inner",["a"],[["data-pos","1"]]],[{"t":"Str","c":"text"}]]}]}]]}]}"#;
    let expected = r#"<span id="inner" class="a" data-pos="1" title="kept">text</span>"#;
    for writer in ["html4", "html5", "revealjs"] {
        let document = folio_formats::json::decode(json.as_bytes()).unwrap();
        let mut output = BufferedOutput::default();
        FormatRegistry::builtins()
            .writer(writer)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        let page = String::from_utf8(output.main).unwrap();
        assert!(page.contains(expected), "{writer}: {page}");
    }
    for writer in ["chunkedhtml", "epub3"] {
        let members = package(json, writer, &FormatOptions::default());
        assert!(
            members.values().any(|page| page.contains(expected)),
            "{writer}: {members:?}"
        );
    }
}

#[test]
fn the_title_of_the_title_page_has_no_forbidden_characters() {
    let title_page = |title: &str| {
        let document = serde_json::json!({
            "pandoc-api-version": [1, 23, 1, 2],
            "meta": {"title": {"t": "MetaInlines", "c": [{"t": "Str", "c": title}]}},
            "blocks": [],
        });
        let files = package(&document.to_string(), "epub3", &FormatOptions::default());
        files["EPUB/text/title_page.xhtml"].clone()
    };
    assert!(title_page("T\u{1b}i\u{7}de \"↔\"").contains("<title>Tide &quot;↔&quot;</title>"));
}

/// The repeated attributes of which chunked HTML warns, without the value `2`.
fn repeated_attributes(json: &str, options: &FormatOptions) -> String {
    let document = folio_formats::json::decode(json.as_bytes()).unwrap();
    let mut context = context();
    FormatRegistry::builtins()
        .writer("chunkedhtml")
        .unwrap()
        .write(
            &document,
            options,
            &mut context,
            &mut BufferedOutput::default(),
        )
        .unwrap();
    let warnings = context.take_warnings();
    let names = warnings.iter().map(|warning| {
        let attribute = warning
            .message
            .strip_prefix("Ignoring duplicate attribute ")
            .unwrap();
        attribute.trim_end_matches("=\"2\".")
    });
    names.collect::<Vec<_>>().join(" ")
}

/// Pandoc 3.14 names what repeats in the contents, the title and the whole text
/// before it does so for each page.
#[test]
fn chunked_html_names_repeated_attributes_in_pandocs_order() {
    let json = include_str!("compat/html/writer/repeated-attributes-on-pages.json");
    let warnings = |table_of_contents| {
        let options = FormatOptions {
            table_of_contents,
            toc_depth: 3,
            ..FormatOptions::default()
        };
        repeated_attributes(json, &options)
    };
    assert_eq!(
        warnings(false),
        "tb ta td title tb ta td tb tc role=\"b2\". ta pa td \
         title title tb tc title ta pa td"
    );
    assert_eq!(
        warnings(true),
        "tb ta td title tb ta tb ta td tb tc role=\"b2\". ta pa td \
         title title tb tb tc title ta td ta pa td"
    );
}

/// The contents of a page can have a heading that those of the site leave out,
/// and no page shows the field `pagetitle`. Pandoc 3.14 warns of both.
#[test]
fn chunked_html_names_repeated_attributes_that_the_site_does_not_show() {
    let span = |name: &str| {
        format!(
            r#"{{"t":"Span","c":[["",[],[["{name}","1"],["{name}","2"]]],[{{"t":"Str","c":"x"}}]]}}"#
        )
    };
    let plain = r#"{"t":"Str","c":"P"}"#;
    let json = |meta: &str, blocks: &str| {
        format!(r#"{{"pandoc-api-version":[1,23,1],"meta":{{{meta}}},"blocks":[{blocks}]}}"#)
    };
    let heading = |level: u8, class: &str, title: &str| {
        format!(r#"{{"t":"Header","c":[{level},["",[{class}],[]],[{title}]]}}"#)
    };
    let mut options = FormatOptions {
        table_of_contents: true,
        toc_depth: 3,
        ..FormatOptions::default()
    };
    options.book.split_level = Some(2);
    let unlisted = [
        heading(1, r#""unlisted""#, plain),
        heading(2, "", &span("h")),
    ];
    let unlisted = json("", &unlisted.join(","));
    assert_eq!(repeated_attributes(&unlisted, &options), "h h h h h");
    let field = format!(r#""pagetitle":{{"t":"MetaInlines","c":[{}]}}"#, span("m"));
    let field = json(&field, &heading(1, "", plain));
    assert_eq!(repeated_attributes(&field, &options), "m");
}

/// A page can have the file name of a later page or of the site map, which then
/// takes its place. Pandoc 3.14 warns of what it repeats all the same.
#[test]
fn chunked_html_names_repeated_attributes_of_replaced_pages() {
    let span = |name: &str, text: &str| {
        format!(
            r#"{{"t":"Span","c":[["",[],[["{name}","1"],["{name}","2"]]],[{{"t":"Str","c":"{text}"}}]]}}"#
        )
    };
    let heading = |title: &str| format!(r#"{{"t":"Header","c":[1,["",[],[]],[{title}]]}}"#);
    let plain = |text: &str| heading(&format!(r#"{{"t":"Str","c":"{text}"}}"#));
    let paragraph = format!(r#"{{"t":"Para","c":[{}]}}"#, span("p", "x"));
    let warnings = |blocks: [&str; 3], template: &str, table_of_contents| {
        let json = format!(
            r#"{{"pandoc-api-version":[1,23,1],"meta":{{}},"blocks":[{}]}}"#,
            blocks.join(",")
        );
        let mut options = FormatOptions {
            table_of_contents,
            toc_depth: 3,
            ..FormatOptions::default()
        };
        options.book.chunk_template = Some(template.into());
        repeated_attributes(&json, &options)
    };
    let in_title = [&*heading(&span("h", "A")), &plain("A"), &plain("B")];
    assert_eq!(warnings(in_title, "%h.html", false), "h h h h");
    assert_eq!(warnings(in_title, "%h.html", true), "h h h h h h");
    let in_text = [&*plain("A"), &paragraph, &plain("A")];
    assert_eq!(warnings(in_text, "%h.html", false), "p p");
    assert_eq!(warnings(in_text, "%h.html", true), "p p");
    let as_site_map = [&*plain("sitemap"), &paragraph, &plain("B")];
    assert_eq!(warnings(as_site_map, "%h.json", false), "p p");
}

/// Makes documents whose blocks share a few identifiers and link to them.
struct Repeating(u64);

impl Repeating {
    fn below(&mut self, limit: u64) -> u64 {
        // The constants of Knuth's MMIX generator.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }

    fn attributes(&mut self) -> serde_json::Value {
        let identifiers = ["", "a", "a", "b", "tide", "tide-1", "section"];
        let classes: [&[&str]; 6] = [&[], &[], &[], &["section"], &["columns"], &["unnumbered"]];
        let identifier = identifiers[self.below(7) as usize];
        serde_json::json!([identifier, classes[self.below(6) as usize], []])
    }

    fn inlines(&mut self, in_note: bool) -> serde_json::Value {
        let text = |text: &str| serde_json::json!({"t": "Str", "c": text});
        let mut inlines = vec![text("tide")];
        for _ in 0..=self.below(3) {
            let attributes = self.attributes();
            let content = serde_json::json!([attributes, [text("x")]]);
            inlines.push(match self.below(if in_note { 6 } else { 8 }) {
                0..=2 => {
                    let target = ["#a", "#b", "#tide", "#tide-1"][self.below(4) as usize];
                    let content = [attributes, serde_json::json!([text("x")])];
                    serde_json::json!({"t": "Link", "c": [content[0], content[1], [target, ""]]})
                }
                3 => serde_json::json!({"t": "Span", "c": content}),
                4 => serde_json::json!({"t": "Code", "c": [attributes, "x"]}),
                5 => serde_json::json!({"t": "RawInline", "c": ["html", "<i id=\"b\"></i>"]}),
                _ => serde_json::json!({"t": "Note", "c": self.blocks(3, true)}),
            });
        }
        inlines.into()
    }

    fn blocks(&mut self, depth: u64, in_note: bool) -> serde_json::Value {
        let count = 1 + self.below(if depth == 0 { 9 } else { 3 });
        let block = |this: &mut Self| {
            let attributes = this.attributes();
            match this.below(if depth < 3 { 10 } else { 5 }) {
                0..=2 => serde_json::json!({"t": "Para", "c": this.inlines(in_note)}),
                3 => serde_json::json!({"t": "CodeBlock", "c": [attributes, "x"]}),
                4..=6 => {
                    let level = 1 + this.below(3);
                    serde_json::json!({"t": "Header", "c": [level, attributes, this.inlines(in_note)]})
                }
                7 => serde_json::json!({"t": "BlockQuote", "c": this.blocks(depth + 1, in_note)}),
                8 => serde_json::json!({
                    "t": "Figure",
                    "c": [attributes, [null, []], this.blocks(depth + 1, in_note)],
                }),
                _ => {
                    serde_json::json!({"t": "Div", "c": [attributes, this.blocks(depth + 1, in_note)]})
                }
            }
        };
        (0..count).map(|_| block(self)).collect()
    }
}

/// The values between `before` and the next quotation mark.
fn quoted<'a>(text: &'a str, before: &str) -> Vec<&'a str> {
    text.split(before)
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect()
}

#[test]
fn every_link_in_a_book_with_repeated_identifiers_has_a_target() {
    let mut random = Repeating(1);
    let mut checked = 0;
    for round in 0..200 {
        let document = serde_json::json!({
            "pandoc-api-version": [1, 23, 1],
            "meta": {"title": {"t": "MetaString", "c": "Book"}},
            "blocks": random.blocks(0, false),
        })
        .to_string();
        let mut options = FormatOptions {
            table_of_contents: round % 2 == 0,
            ..FormatOptions::default()
        };
        options.book.split_level = Some(1 + round % 3);
        if round % 5 == 0 {
            options.identifier_prefix = "x-".into();
        }
        for writer in ["epub2", "epub3", "chunkedhtml"] {
            let mut members = package(&document, writer, &options);
            // Tags can have line breaks between their attributes.
            for text in members.values_mut() {
                *text = text.replace('\n', " ");
            }
            let identifiers = members
                .iter()
                .map(|(name, text)| (name.as_str(), quoted(text, " id=\"")))
                .collect::<BTreeMap<_, _>>();
            for (name, text) in &members {
                let links = [" href=\"", "<content src=\"", "\"path\":\""];
                for link in links.iter().flat_map(|before| quoted(text, before)) {
                    let Some((file, identifier)) = link.split_once('#') else {
                        continue;
                    };
                    let directory = name.rsplit_once('/').map_or("", |(before, _)| before);
                    let target = match (file, directory) {
                        ("", _) => name.clone(),
                        (_, "") => file.to_owned(),
                        _ => format!("{directory}/{file}"),
                    };
                    let is_known = |identifiers: &Vec<&str>| identifiers.contains(&identifier);
                    // Nothing can be done about a link to a name that is nowhere.
                    let is_nowhere = file.is_empty() && !identifiers.values().any(is_known);
                    assert!(
                        is_nowhere || identifiers.get(target.as_str()).is_some_and(is_known),
                        "{writer}: {link} in {name} of {document}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 5_000, "{checked}");
}
