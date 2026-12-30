//! The variables that HTML writers add to their templates.

use super::markup::{Attributes, Markup};
use super::render::Renderer;
use crate::layout::{self, Doc, Node};
use crate::registry::{CaptionPosition, FormatError, MathMethod, SyntaxHighlighting};
use crate::slides::SlideFormat;
use crate::template::{self, FragmentWriter, TemplateContext, TemplateValue};
use folio_core::model::{Block, Document, Inline, MetaValue};

impl FragmentWriter for Renderer<'_> {
    fn keeps_last_space(&self) -> bool {
        true
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let mut out = Markup::default();
        Renderer::inlines(self, inlines, &mut out);
        let mut doc = out.into_doc(self.options.wrap);
        // One line feed before the text ends a line, but makes no empty one.
        let nodes = doc.nodes_mut();
        let start = nodes
            .iter()
            .take_while(|node| **node == Node::Space)
            .count();
        if nodes.get(start) == Some(&Node::NewLine) && nodes.get(start + 1) != Some(&Node::NewLine)
        {
            nodes[start] = Node::Cr;
        }
        Ok(doc)
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let mut out = Markup::default();
        Renderer::blocks(self, blocks, &mut out);
        Ok(out.into_doc(self.options.wrap))
    }
}

/// Where each slide format looks for its scripts unless told otherwise.
const FRAMEWORK_URLS: [(&str, &str); 4] = [
    ("slidy-url", "https://www.w3.org/Talks/Tools/Slidy2"),
    ("slideous-url", "slideous"),
    ("revealjs-url", "https://unpkg.com/reveal.js@^6"),
    ("s5-url", "s5/default"),
];

/// The reveal.js configuration, in the notation of its script.
const REVEALJS_SETTINGS: [(&str, &str); 42] = [
    ("controls", "true"),
    ("controlsTutorial", "true"),
    ("controlsLayout", "bottom-right"),
    ("controlsBackArrows", "faded"),
    ("progress", "true"),
    ("slideNumber", "false"),
    ("showSlideNumber", "all"),
    ("hash", "true"),
    ("hashOneBasedIndex", "false"),
    ("respondToHashChanges", "true"),
    ("history", "false"),
    ("keyboard", "true"),
    ("overview", "true"),
    ("disableLayout", "false"),
    ("center", "true"),
    ("touch", "true"),
    ("loop", "false"),
    ("rtl", "false"),
    ("navigationMode", "default"),
    ("shuffle", "false"),
    ("fragments", "true"),
    ("fragmentInURL", "true"),
    ("embedded", "false"),
    ("help", "true"),
    ("pause", "true"),
    ("showNotes", "false"),
    ("autoPlayMedia", "null"),
    ("preloadIframes", "null"),
    ("autoSlide", "0"),
    ("autoSlideStoppable", "true"),
    ("autoSlideMethod", "null"),
    ("defaultTiming", "null"),
    ("mouseWheel", "false"),
    ("display", "block"),
    ("hideInactiveCursor", "true"),
    ("hideCursorTime", "5000"),
    ("previewLinks", "false"),
    ("transition", "slide"),
    ("transitionSpeed", "default"),
    ("backgroundTransition", "fade"),
    ("viewDistance", "3"),
    ("mobileViewDistance", "2"),
];

/// Set what a page needs besides the document's own metadata, unless the
/// document or the user already did. `renderer` has rendered the page.
pub(crate) fn define_variables(
    context: &mut TemplateContext,
    document: &Document,
    renderer: &Renderer<'_>,
    source_name: &str,
) {
    let options = renderer.options;
    let slides = renderer.slides;
    let field = |name: &str| document.metadata.get(name);
    if renderer.has_highlight {
        let rules = match &options.syntax_highlighting {
            SyntaxHighlighting::Style(style) => crate::highlight::css::rules(style),
            SyntaxHighlighting::Theme(theme) => crate::highlight::css::theme_rules(theme),
            _ => crate::highlight::css::rules("pygments"),
        };
        context.define("highlighting-css", rules.trim_end());
    }
    if let Some(spacing) = renderer.bibliography {
        context.define("csl-css", true);
        if let Some(spacing) = spacing {
            context.define("csl-entry-spacing", format!("{spacing}em"));
        }
    }
    if options.markup.table_caption_position == Some(CaptionPosition::Below) {
        context.define("table-caption-below", true);
    }
    define_math(context, renderer);
    context.define("quotes", renderer.has_q_tags);
    if slides == Some(SlideFormat::RevealJs) {
        for (name, value) in REVEALJS_SETTINGS {
            context.define(
                name,
                match value {
                    "true" => TemplateValue::Bool(true),
                    "false" => TemplateValue::Bool(false),
                    text => text.into(),
                },
            );
        }
        context.define("scrollActivationWidth", "0");
        context.define("scrollLayout", "full");
        context.define("scrollSnap", "mandatory");
        if !matches!(field("scrollProgress"), Some(MetaValue::Bool(_))) {
            context.define("scrollProgressAuto", true);
        }
        if options.syntax_highlighting == SyntaxHighlighting::Idiomatic {
            context.define("highlight-js", true);
            context.define("highlightjs-theme", "monokai");
        }
    }
    if slides == Some(SlideFormat::DzSlides) {
        context.define(
            "dzslides-core",
            include_str!("../../templates/dzslides-core.html"),
        );
    }
    for (name, url) in FRAMEWORK_URLS {
        context.define(name, url);
    }
    context.define(
        "author-meta",
        author_lines(document)
            .iter()
            .map(|author| attribute_text(&crate::xml_doc::text_of(author)))
            .collect::<Vec<_>>(),
    );
    if let Some(date) = field("date").and_then(date_of) {
        context.define("date-meta", date);
    }
    match field("description") {
        Some(MetaValue::Bool(value)) => {
            context.define("description-meta", if *value { "True" } else { "False" });
        }
        Some(description) => {
            context.define("description-meta", attribute_text(&plain_text(description)));
        }
        None => {}
    }
    let title = crate::xml_doc::text_of(&template::line_field(document, "title"));
    context.define(
        "pagetitle",
        // The template drops one line feed at the end.
        attribute_text(if matches!(title.as_str(), "" | "\n") {
            source_name
        } else {
            &title
        }),
    );
    if !options.identifier_prefix.is_empty() {
        context.define("idprefix", options.identifier_prefix.as_str());
    }
    context.define("html5", renderer.html5);
    if slides.is_none() {
        let has_stylesheet = matches!(
            context.value("css"),
            Some(TemplateValue::Text(_) | TemplateValue::List(_))
        );
        context.define("document-css", !has_stylesheet);
    } else {
        context.define("document-css", false);
    }
    context.define(
        "abstract-title",
        super::terms::abstract_title(&field("lang").map(plain_text).unwrap_or_default()),
    );
}

fn define_math(context: &mut TemplateContext, renderer: &Renderer<'_>) {
    let method = renderer.options.math_method.as_ref();
    if let Some(MathMethod::MathJax { url }) = method {
        let url = mathjax_url(url);
        context.define("mathjax", true);
        context.define("mathjaxurl", url.split('?').next().unwrap_or_default());
    } else {
        context.define("mathjax", false);
    }
    if matches!(method, Some(MathMethod::Plain | MathMethod::WebTeX { .. })) {
        context.define("displaymath-css", true);
    }
    if !renderer.has_math {
        return;
    }
    if let Some(markup) = math_scripts(method, renderer.slides) {
        let options = renderer.options;
        let markup = if renderer.format == "chunkedhtml" {
            // The reference lays this out before it is put in place.
            layout::text(&markup.render(options.wrap, options.columns))
        } else {
            markup.into_doc(options.wrap)
        };
        context.define("math", markup);
    }
}

fn mathjax_url(url: &str) -> &str {
    if url.is_empty() {
        "https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js"
    } else {
        url
    }
}

/// The elements that load the scripts of a math method.
fn math_scripts(method: Option<&MathMethod>, slides: Option<SlideFormat>) -> Option<Markup> {
    let script = |url: String, kind: Option<&str>| {
        let mut attributes: Attributes = vec![("defer".into(), String::new()), ("src".into(), url)];
        attributes.extend(kind.map(|kind| ("type".into(), kind.into())));
        attributes
    };
    let mut out = Markup::default();
    match method? {
        // reveal.js loads MathJax itself.
        MathMethod::MathJax { url } if slides != Some(SlideFormat::RevealJs) => {
            let attributes = script(mathjax_url(url).to_owned(), Some("text/javascript"));
            out.open("script", &attributes);
            if slides == Some(SlideFormat::Slideous) {
                out.raw("MathJax.Hub.Queue([\"Typeset\",MathJax.Hub]);");
            }
            out.close("script");
        }
        MathMethod::Katex { url } => {
            let base = if url.is_empty() {
                "https://cdn.jsdelivr.net/npm/katex@latest/dist/"
            } else {
                url
            };
            out.open("script", &script(format!("{base}katex.min.js"), None));
            out.close("script");
            out.newline();
            out.raw("<script>");
            out.verbatim(KATEX_SCRIPT);
            out.raw("</script>");
            out.newline();
            out.void(
                "link",
                &[
                    ("rel".into(), "stylesheet".into()),
                    ("href".into(), format!("{base}katex.min.css")),
                ],
            );
        }
        _ => return None,
    }
    Some(out)
}

const KATEX_SCRIPT: &str = "document.addEventListener(\"DOMContentLoaded\", function () {
 var mathElements = document.getElementsByClassName(\"math\");
 var macros = [];
 for (var i = 0; i < mathElements.length; i++) {
  var texText = mathElements[i].firstChild;
  if (mathElements[i].tagName == \"SPAN\") {
   katex.render(texText.data, mathElements[i], {
    displayMode: mathElements[i].classList.contains('display'),
    throwOnError: false,
    macros: macros,
    fleqn: false
   });
}}});
";

/// The authors with a line of text each. In a list of mixed kinds the
/// reference takes one kind after the other.
pub(crate) fn author_lines(document: &Document) -> Vec<Vec<Inline>> {
    let mut authors = match document.metadata.get("author") {
        Some(MetaValue::List(authors)) => authors.iter().collect(),
        Some(MetaValue::Blocks(_)) | None => Vec::new(),
        Some(author) => vec![author],
    };
    authors.sort_by_key(|author| match author {
        MetaValue::Inlines(_) => 0,
        MetaValue::Blocks(blocks) if matches!(blocks.as_slice(), [Block::Plain(_)]) => 1,
        MetaValue::Blocks(_) => 2,
        _ => 3,
    });
    authors
        .into_iter()
        .filter_map(|author| match author {
            MetaValue::String(text) => Some(vec![Inline::Str(text.clone())]),
            MetaValue::Inlines(inlines) => Some(inlines.clone()),
            MetaValue::Blocks(blocks) => match blocks.as_slice() {
                [Block::Plain(inlines) | Block::Para(inlines)] => Some(inlines.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The complete date that a metadata value names.
pub(crate) fn date_of(value: &MetaValue) -> Option<String> {
    match value {
        MetaValue::Blocks(blocks) if blocks.len() != 1 => None,
        value => full_date(&plain_text(value)),
    }
}

/// A date for the head of a page. Dates without a day are left out, except
/// for whole years.
fn full_date(text: &str) -> Option<String> {
    let date = crate::epub::normalize_date(text)?;
    match date.len() {
        4 => Some(format!("{date}-01-01")),
        7 => None,
        _ => Some(date),
    }
}

fn attribute_text(text: &str) -> Doc {
    // Apostrophes stay, as in the reference.
    layout::text(&crate::xml_doc::escape(text))
}

/// A metadata value without its markup. Lists and maps have no text.
pub(crate) fn plain_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(text) => text.clone(),
        MetaValue::Inlines(inlines) => crate::xml_doc::text_of(inlines),
        MetaValue::Blocks(blocks) => blocks.iter().map(block_text).collect(),
        MetaValue::Bool(_) | MetaValue::List(_) | MetaValue::Map(_) => String::new(),
    }
}

/// The words of a block, without those of notes.
fn block_text(block: &Block) -> String {
    let all = |blocks: &[Block]| blocks.iter().map(block_text).collect::<String>();
    match block {
        Block::Para(inlines) | Block::Plain(inlines) | Block::Header(_, _, inlines) => {
            crate::xml_doc::text_of(inlines)
        }
        Block::LineBlock(lines) => lines
            .iter()
            .map(|line| crate::xml_doc::text_of(line))
            .collect(),
        Block::BlockQuote(blocks) | Block::Div(_, blocks) | Block::Figure(_, _, blocks) => {
            all(blocks)
        }
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().map(|item| all(item)).collect()
        }
        Block::DefinitionList(items) => items
            .iter()
            .map(|(term, definitions)| {
                let definitions = definitions.iter().map(|blocks| all(blocks));
                crate::xml_doc::text_of(term) + &definitions.collect::<String>()
            })
            .collect(),
        Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule | Block::Table(_) => {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{author_lines, date_of, math_scripts};
    use crate::registry::MathMethod;
    use crate::slides::SlideFormat;
    use crate::writer::WrapMode;
    use crate::xml_doc::text_of;
    use folio_core::model::{Block, Document, Inline, MetaValue};

    fn scripts(method: MathMethod, slides: Option<SlideFormat>) -> Option<String> {
        math_scripts(Some(&method), slides).map(|markup| markup.render(WrapMode::None, 0))
    }

    #[test]
    fn script_addresses_have_defaults_and_are_escaped() {
        let mathjax = |url: &str| MathMethod::MathJax { url: url.into() };
        assert!(
            scripts(mathjax(""), None)
                .unwrap()
                .contains("src=\"https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js\"")
        );
        assert!(
            scripts(mathjax("https://example.test/m.js?a=\"b\"&c"), None)
                .unwrap()
                .contains("src=\"https://example.test/m.js?a=&quot;b&quot;&amp;c\"")
        );
        let katex = MathMethod::Katex {
            url: "https://example.test/\"k\"/".into(),
        };
        let katex = scripts(katex, None).unwrap();
        assert!(katex.contains("src=\"https://example.test/&quot;k&quot;/katex.min.js\""));
        assert!(katex.contains("href=\"https://example.test/&quot;k&quot;/katex.min.css\""));
        assert_eq!(scripts(mathjax(""), Some(SlideFormat::RevealJs)), None);
        assert_eq!(scripts(MathMethod::MathML, None), None);
    }

    #[test]
    fn authors_are_lines_of_text_with_marked_up_ones_first() {
        let text = |text: &str| vec![Inline::Str(text.into())];
        let mut document = Document::empty();
        let authors = vec![
            MetaValue::Bool(true),
            MetaValue::String("plain".into()),
            MetaValue::Blocks(vec![Block::Para(text("one"))]),
            MetaValue::Blocks(vec![Block::Para(text("two")), Block::Para(text("more"))]),
            MetaValue::Inlines(text("marked")),
        ];
        document
            .metadata
            .insert("author".into(), MetaValue::List(authors));
        let lines = author_lines(&document);
        let lines = lines.iter().map(|line| text_of(line)).collect::<Vec<_>>();
        assert_eq!(lines, ["marked", "one", "plain"]);
    }

    #[test]
    fn dates_name_a_day_or_a_whole_year() {
        let date = |text: &str| date_of(&MetaValue::String(text.into()));
        assert_eq!(date("2020").as_deref(), Some("2020-01-01"));
        assert_eq!(date("3 March 2020").as_deref(), Some("2020-03-03"));
        assert_eq!(date("04/03/2020").as_deref(), Some("2020-04-03"));
        for incomplete in ["2020-03", "March 2020", "2020-02-30", "today", ""] {
            assert_eq!(date(incomplete), None, "{incomplete}");
        }
    }
}
