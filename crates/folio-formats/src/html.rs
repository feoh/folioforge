//! HTML 4/5 writers and the HTML5-tree-based reader.

mod reader;
use crate::registry::{
    ArtifactSink, FormatError, FormatOptions, MathMethod, SyntaxHighlighting, Writer,
};
use folio_core::model::{
    Alignment, Attr, Block, Caption, DiagnosticCode, Document, Inline, ListAttributes,
    ListNumberStyle, MathType, MetaValue, QuoteType, Table,
};
use folio_core::resource::ConversionContext;
pub use reader::HtmlReader;

#[derive(Clone, Debug)]
enum Node {
    Text(String),
    Raw(String),
    Element {
        name: &'static str,
        attrs: Vec<(String, String)>,
        children: Vec<Node>,
        void: bool,
    },
}
impl Node {
    fn text(s: impl Into<String>) -> Self {
        Self::Text(s.into())
    }
    fn element(name: &'static str, attrs: Vec<(String, String)>, children: Vec<Node>) -> Self {
        Self::Element {
            name,
            attrs,
            children,
            void: false,
        }
    }
    fn void(name: &'static str, attrs: Vec<(String, String)>) -> Self {
        Self::Element {
            name,
            attrs,
            children: Vec::new(),
            void: true,
        }
    }
    fn serialize(&self, out: &mut String, _html5: bool) {
        match self {
            Self::Text(s) => text_escape(s, out),
            Self::Raw(s) => out.push_str(s),
            Self::Element {
                name,
                attrs,
                children,
                void,
            } => {
                out.push('<');
                out.push_str(name);
                for (key, value) in attrs {
                    out.push(' ');
                    out.push_str(key);
                    out.push_str("=\"");
                    attr_escape(value, out);
                    out.push('"');
                }
                if *void {
                    out.push_str(" />");
                    if matches!(*name, "br" | "hr") {
                        out.push('\n');
                    }
                } else {
                    out.push('>');
                    for child in children {
                        child.serialize(out, _html5);
                    }
                    out.push_str("</");
                    out.push_str(name);
                    out.push('>');
                }
            }
        }
    }
}

struct SectionFrame {
    level: u8,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
}

fn sectionize(nodes: Vec<Node>) -> Vec<Node> {
    fn close_section(frame: SectionFrame, parents: &mut [SectionFrame], root: &mut Vec<Node>) {
        let section = Node::element("section", frame.attributes, frame.children);
        if let Some(parent) = parents.last_mut() {
            parent.children.push(section);
        } else {
            root.push(section);
        }
    }

    fn heading_level(node: &Node) -> Option<u8> {
        match node {
            Node::Element { name: "h1", .. } => Some(1),
            Node::Element { name: "h2", .. } => Some(2),
            Node::Element { name: "h3", .. } => Some(3),
            Node::Element { name: "h4", .. } => Some(4),
            Node::Element { name: "h5", .. } => Some(5),
            Node::Element { name: "h6", .. } => Some(6),
            _ => None,
        }
    }

    let mut root = Vec::new();
    let mut sections: Vec<SectionFrame> = Vec::new();
    for node in nodes {
        if let Some(level) = heading_level(&node) {
            while sections
                .last()
                .is_some_and(|section| section.level >= level)
            {
                let section = sections.pop().expect("checked section stack");
                close_section(section, &mut sections, &mut root);
            }
            let Node::Element {
                name,
                mut attrs,
                children,
                void,
            } = node
            else {
                unreachable!("heading level comes from an element")
            };
            let mut section_attrs = vec![("class".into(), format!("level{level}"))];
            if let Some((_, classes)) = attrs.iter().find(|(key, _)| key == "class") {
                section_attrs[0].1.push(' ');
                section_attrs[0].1.push_str(classes);
            }
            if let Some((_, number)) = attrs.iter().find(|(key, _)| key == "data-number") {
                section_attrs.push(("data-number".into(), number.clone()));
            }
            if let Some(id_index) = attrs.iter().position(|(key, _)| key == "id") {
                section_attrs.insert(0, attrs.remove(id_index));
            }
            let heading = Node::Element {
                name,
                attrs,
                children,
                void,
            };
            sections.push(SectionFrame {
                level,
                attributes: section_attrs,
                children: vec![heading],
            });
        } else if let Some(section) = sections.last_mut() {
            section.children.push(node);
        } else {
            root.push(node);
        }
    }
    while let Some(section) = sections.pop() {
        close_section(section, &mut sections, &mut root);
    }
    root
}

fn text_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}
fn attr_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
}
fn attrs(a: &Attr) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if !a.identifier.is_empty() {
        v.push(("id".into(), a.identifier.clone()));
    }
    if !a.classes.is_empty() {
        v.push(("class".into(), a.classes.join(" ")));
    }
    v.extend(
        a.key_values
            .iter()
            .filter(|(name, _)| valid_attribute_name(name))
            .cloned(),
    );
    v
}
fn valid_attribute_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':'))
}
fn append_math_bootstrap(out: &mut String, method: Option<&MathMethod>) {
    match method {
        Some(MathMethod::Katex { url }) => {
            let base = if url.is_empty() {
                "https://cdn.jsdelivr.net/npm/katex@latest/dist/".to_owned()
            } else {
                url.clone()
            };
            let mut script_url = String::new();
            attr_escape(&format!("{base}katex.min.js"), &mut script_url);
            let mut style_url = String::new();
            attr_escape(&format!("{base}katex.min.css"), &mut style_url);
            out.push_str(&format!(
                "<script defer=\"\" src=\"{script_url}\"></script><script>document.addEventListener(\"DOMContentLoaded\", function () {{\n var mathElements = document.getElementsByClassName(\"math\");\n var macros = [];\n for (var i = 0; i < mathElements.length; i++) {{\n  var texText = mathElements[i].firstChild;\n  if (mathElements[i].tagName == \"SPAN\") {{\n   katex.render(texText.data, mathElements[i], {{\n    displayMode: mathElements[i].classList.contains('display'),\n    throwOnError: false,\n    macros: macros,\n    fleqn: false\n   }});\n}}}});\n</script><link rel=\"stylesheet\" href=\"{style_url}\" />"
            ));
        }
        Some(MathMethod::MathJax { url }) => {
            let src = if url.is_empty() {
                "https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js"
            } else {
                url
            };
            let mut escaped = String::new();
            attr_escape(src, &mut escaped);
            out.push_str(&format!(
                "<script defer=\"\" src=\"{escaped}\" type=\"text/javascript\"></script>"
            ));
        }
        _ => {}
    }
}

fn math_output_html(source: &str, kind: MathType, method: &MathMethod) -> String {
    let display = kind == MathType::DisplayMath;
    match method {
        MathMethod::Plain => match crate::math::tex_to_plain_html(source) {
            Ok(rendered) => format!(
                "<span class=\"math {}\">{rendered}</span>",
                if display { "display" } else { "inline" }
            ),
            Err(_) => {
                let mut escaped = String::new();
                text_escape(source, &mut escaped);
                format!(
                    "<span class=\"math {}\">{}{escaped}{}</span>",
                    if display { "display" } else { "inline" },
                    if display { "$$" } else { "$" },
                    if display { "$$" } else { "$" }
                )
            }
        },
        MathMethod::MathML => match crate::math::tex_to_mathml(source, kind) {
            Ok(mathml) => mathml,
            Err(_) => {
                let mut escaped = String::new();
                text_escape(source, &mut escaped);
                format!(
                    "<span class=\"math {}\">{}{escaped}{}</span>",
                    if display { "display" } else { "inline" },
                    if display { "$$" } else { "$" },
                    if display { "$$" } else { "$" }
                )
            }
        },
        MathMethod::WebTeX { url } => {
            let style = if display {
                "\\displaystyle "
            } else {
                "\\textstyle "
            };
            let query = format!("{style}{source}");
            let encoded = query
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>();
            let mut alt = String::new();
            attr_escape(source, &mut alt);
            let mut escaped_url = String::new();
            attr_escape(url, &mut escaped_url);
            format!(
                "<img style=\"vertical-align:middle\" src=\"{}{encoded}\" alt=\"{alt}\" title=\"{alt}\" class=\"math {}\" />",
                escaped_url,
                if display { "display" } else { "inline" }
            )
        }
        MathMethod::Katex { .. } => {
            let mut escaped = String::new();
            text_escape(source, &mut escaped);
            format!(
                "<span class=\"math {}\">{escaped}</span>",
                if display { "display" } else { "inline" }
            )
        }
        MathMethod::MathJax { .. } => {
            let mut escaped = String::new();
            text_escape(source, &mut escaped);
            if display {
                format!("<span class=\"math display\">\\[{escaped}\\]</span>")
            } else {
                format!("<span class=\"math inline\">\\({escaped}\\)</span>")
            }
        }
        MathMethod::GladTeX { .. } => {
            let mut escaped = String::new();
            text_escape(source, &mut escaped);
            format!(
                "<eq env=\"{}\">{escaped}</eq>",
                if display { "displaymath" } else { "math" }
            )
        }
    }
}

fn inline(
    nodes: &[Inline],
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
    math_method: Option<&MathMethod>,
) -> Vec<Node> {
    nodes
        .iter()
        .flat_map(|i| match i {
            Inline::Str(s) => vec![Node::text(s)],
            Inline::Space => vec![Node::text(" ")],
            Inline::SoftBreak => vec![Node::text("\n")],
            Inline::LineBreak => vec![Node::void("br", vec![])],
            Inline::Emph(x) => wrap("em", inline(x, notes, html5, math_method)),
            Inline::Underline(x) => wrap("u", inline(x, notes, html5, math_method)),
            Inline::Strong(x) => wrap("strong", inline(x, notes, html5, math_method)),
            Inline::Strikeout(x) => wrap("del", inline(x, notes, html5, math_method)),
            Inline::Superscript(x) => wrap("sup", inline(x, notes, html5, math_method)),
            Inline::Subscript(x) => wrap("sub", inline(x, notes, html5, math_method)),
            Inline::SmallCaps(x) => vec![Node::element(
                "span",
                vec![("style".into(), "font-variant:small-caps".into())],
                inline(x, notes, html5, math_method),
            )],
            Inline::Quoted(q, x) => {
                let mut c = vec![Node::text(if *q == QuoteType::SingleQuote {
                    "‘"
                } else {
                    "“"
                })];
                c.extend(inline(x, notes, html5, math_method));
                c.push(Node::text(if *q == QuoteType::SingleQuote {
                    "’"
                } else {
                    "”"
                }));
                c
            }
            Inline::Code(a, s) => vec![Node::element("code", attrs(a), vec![Node::text(s)])],
            Inline::Math(kind, source) => vec![Node::Raw(math_output_html(
                source,
                *kind,
                math_method.unwrap_or(&MathMethod::MathML),
            ))],
            Inline::RawInline(fmt, s) => {
                if fmt.eq_ignore_ascii_case("html")
                    || fmt.eq_ignore_ascii_case("html4")
                    || fmt.eq_ignore_ascii_case("html5")
                {
                    vec![Node::Raw(s.clone())]
                } else {
                    vec![]
                }
            }
            Inline::Link(a, x, t) => {
                let mut at = attrs(a);
                at.push(("href".into(), t.url.clone()));
                if !t.title.is_empty() {
                    at.push(("title".into(), t.title.clone()));
                }
                vec![Node::element("a", at, inline(x, notes, html5, math_method))]
            }
            Inline::Image(a, x, t) => {
                let mut at = attrs(a);
                at.push(("src".into(), t.url.clone()));
                at.push(("alt".into(), inline_plain(x)));
                if !t.title.is_empty() {
                    at.push(("title".into(), t.title.clone()));
                }
                vec![Node::void("img", at)]
            }
            Inline::Span(a, x) => vec![Node::element(
                "span",
                attrs(a),
                inline(x, notes, html5, math_method),
            )],
            Inline::Cite(_, x) => inline(x, notes, html5, math_method),
            Inline::Note(blocks) => {
                let n = notes.len() + 1;
                notes.push(blocks.clone());
                let mut attrs = vec![
                    ("href".into(), format!("#fn{n}")),
                    ("class".into(), "footnote-ref".into()),
                    ("id".into(), format!("fnref{n}")),
                ];
                if html5 {
                    attrs.push(("role".into(), "doc-noteref".into()));
                }
                vec![Node::element(
                    "a",
                    attrs,
                    vec![Node::element(
                        "sup",
                        vec![],
                        vec![Node::text(n.to_string())],
                    )],
                )]
            }
        })
        .collect()
}
fn wrap(name: &'static str, children: Vec<Node>) -> Vec<Node> {
    vec![Node::element(name, vec![], children)]
}

fn toc_list(
    entries: &[crate::passes::SectionEntry],
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
    math_method: Option<&MathMethod>,
) -> Option<Node> {
    if entries.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        let mut end = index + 1;
        while end < entries.len() && entries[end].level > entry.level {
            end += 1;
        }
        let mut title = Vec::new();
        if let Some(number) = &entry.number {
            title.push(Node::element(
                "span",
                vec![("class".into(), "toc-section-number".into())],
                vec![Node::text(crate::passes::number_text(number))],
            ));
            title.push(Node::text(" "));
        }
        title.extend(inline(&entry.title, notes, html5, math_method));
        let label = if entry.identifier.is_empty() {
            title
        } else {
            // Pandoc 3.14's html, html4 and html5 writers all stamp the TOC
            // anchor with its own toc- identifier.
            let attrs = vec![
                ("href".into(), format!("#{}", entry.identifier)),
                ("id".into(), format!("toc-{}", entry.identifier)),
            ];
            vec![Node::element("a", attrs, title)]
        };
        let mut children = label;
        if let Some(nested) = toc_list(&entries[index + 1..end], notes, html5, math_method) {
            children.push(nested);
        }
        items.push(Node::element("li", vec![], children));
        index = end;
    }
    Some(Node::element("ul", vec![], items))
}
fn metadata_plain(value: &MetaValue) -> String {
    match value {
        MetaValue::String(value) => value.clone(),
        MetaValue::Inlines(inlines) => inline_plain(inlines),
        MetaValue::List(values) => values
            .iter()
            .map(metadata_plain)
            .collect::<Vec<_>>()
            .join(", "),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::Map(_) | MetaValue::Blocks(_) => String::new(),
    }
}
fn inline_plain(v: &[Inline]) -> String {
    let mut s = String::new();
    for i in v {
        match i {
            Inline::Str(x) | Inline::Code(_, x) | Inline::Math(_, x) => s.push_str(x),
            Inline::Space | Inline::SoftBreak => s.push(' '),
            Inline::LineBreak => s.push('\n'),
            Inline::Emph(x)
            | Inline::Underline(x)
            | Inline::Strong(x)
            | Inline::Strikeout(x)
            | Inline::Superscript(x)
            | Inline::Subscript(x)
            | Inline::SmallCaps(x)
            | Inline::Quoted(_, x)
            | Inline::Span(_, x)
            | Inline::Link(_, x, _)
            | Inline::Image(_, x, _)
            | Inline::Cite(_, x) => s.push_str(&inline_plain(x)),
            Inline::Note(_) | Inline::RawInline(_, _) => (),
        }
    }
    s
}
struct HtmlCodeState<'a> {
    /// Whether headings here open sections: not in lists or quotations.
    in_sections: bool,
    /// Whether lists here are revealed one item at a time.
    incremental: bool,
    options: &'a FormatOptions,
    next_id: usize,
    has_highlight: bool,
    error: Option<FormatError>,
}

fn code_block(attr: &Attr, source: &str, state: &mut HtmlCodeState<'_>) -> Node {
    state.next_id += 1;
    let code_index = state.next_id;
    let disabled = matches!(state.options.syntax_highlighting, SyntaxHighlighting::None)
        || attr
            .classes
            .iter()
            .any(|class| matches!(class.as_str(), "nohighlight" | "no-highlight"));
    let language = attr.classes.iter().find(|class| {
        !matches!(
            class.as_str(),
            "numberLines"
                | "number-lines"
                | "lineAnchors"
                | "line-anchors"
                | "nohighlight"
                | "no-highlight"
        )
    });
    if disabled || language.is_none() {
        return Node::element(
            "pre",
            code_attrs(attr),
            wrap("code", vec![Node::text(source)]),
        );
    }

    let Some(language) = language else {
        return Node::element(
            "pre",
            code_attrs(attr),
            wrap("code", vec![Node::text(source)]),
        );
    };
    let highlighted = match crate::highlight::tokenize_custom_definitions(
        &state.options.syntax_definition,
        language,
        source,
    ) {
        Ok(Some(tokens)) => Ok(Some(tokens)),
        Ok(None) => crate::highlight::tokenize(language, source),
        Err(error) => Err(error),
    };
    let tokens = match highlighted {
        Ok(tokens) => tokens,
        Err(message) => {
            state.error = Some(FormatError::new("html", message));
            None
        }
    };
    let known_language = tokens.is_some();
    let code_id = if attr.identifier.is_empty() {
        format!("cb{code_index}")
    } else {
        attr.identifier.clone()
    };
    state.has_highlight |= known_language;

    let number_lines = attr
        .classes
        .iter()
        .any(|class| matches!(class.as_str(), "numberLines" | "number-lines"));
    let start_from = if number_lines {
        match crate::highlight::start_line(attr) {
            Ok(line) => line,
            Err(message) => {
                state.error = Some(FormatError::new("html", message));
                return Node::element(
                    "pre",
                    code_attrs(attr),
                    wrap("code", vec![Node::text(source)]),
                );
            }
        }
    } else {
        1
    };

    let mut wrapper_attrs = vec![
        ("class".into(), "sourceCode".into()),
        ("id".into(), code_id.clone()),
    ];
    wrapper_attrs.extend(
        attr.key_values
            .iter()
            .filter(|(key, _)| valid_attribute_name(key))
            .map(|(key, value)| (format!("data-{key}"), value.clone())),
    );
    let mut pre_classes = vec!["sourceCode".to_owned()];
    if number_lines {
        pre_classes.push("numberSource".into());
    }
    pre_classes.extend(attr.classes.iter().cloned());
    let pre_attrs = vec![("class".into(), pre_classes.join(" "))];
    let code_class = if known_language {
        format!("sourceCode {language}")
    } else {
        "sourceCode".to_owned()
    };
    let mut code_attrs = vec![("class".into(), code_class)];
    if known_language && number_lines {
        code_attrs.push((
            "style".into(),
            format!(
                "counter-reset: source-line {};",
                start_from.saturating_sub(1)
            ),
        ));
    }

    let tokens = tokens.unwrap_or_else(|| {
        vec![crate::highlight::Token {
            kind: crate::highlight::TokenKind::Normal,
            text: source.to_owned(),
        }]
    });
    let lines = token_lines(&tokens, source.ends_with('\n'));
    let line_nodes = lines
        .into_iter()
        .enumerate()
        .map(|(index, tokens)| {
            let line_id = format!("{code_id}-{}", start_from + index);
            let mut anchor_attrs = vec![("href".into(), format!("#{line_id}"))];
            if number_lines {
                anchor_attrs.push(("aria-label".into(), (start_from + index).to_string()));
            } else {
                anchor_attrs.push(("aria-hidden".into(), "true".into()));
                anchor_attrs.push(("tabindex".into(), "-1".into()));
            }
            let mut children = vec![Node::element("a", anchor_attrs, Vec::new())];
            for token in tokens {
                if let Some(class) = token.kind.html_class() {
                    children.push(Node::element(
                        "span",
                        vec![("class".into(), class.into())],
                        vec![Node::text(token.text)],
                    ));
                } else {
                    children.push(Node::text(token.text));
                }
            }
            Node::element("span", vec![("id".into(), line_id)], children)
        })
        .collect::<Vec<_>>();
    let mut code_children = Vec::new();
    for (index, line) in line_nodes.into_iter().enumerate() {
        if index > 0 {
            code_children.push(Node::text("\n"));
        }
        code_children.push(line);
    }
    let pre = Node::element(
        "pre",
        pre_attrs,
        vec![Node::element("code", code_attrs, code_children)],
    );
    Node::element("div", wrapper_attrs, vec![pre])
}

fn code_attrs(attr: &Attr) -> Vec<(String, String)> {
    let mut values = Vec::new();
    if !attr.identifier.is_empty() {
        values.push(("id".into(), attr.identifier.clone()));
    }
    if !attr.classes.is_empty() {
        values.push(("class".into(), attr.classes.join(" ")));
    }
    values.extend(
        attr.key_values
            .iter()
            .filter(|(key, _)| valid_attribute_name(key))
            .map(|(key, value)| (format!("data-{key}"), value.clone())),
    );
    values
}

fn token_lines(
    tokens: &[crate::highlight::Token],
    source_ends_with_newline: bool,
) -> Vec<Vec<crate::highlight::Token>> {
    let mut lines = vec![Vec::new()];
    for token in tokens {
        let mut remaining = token.text.as_str();
        while let Some(newline) = remaining.find('\n') {
            if newline > 0 {
                lines
                    .last_mut()
                    .expect("line exists")
                    .push(crate::highlight::Token {
                        kind: token.kind,
                        text: remaining[..newline].to_owned(),
                    });
            }
            remaining = &remaining[newline + 1..];
            lines.push(Vec::new());
        }
        if !remaining.is_empty() {
            lines
                .last_mut()
                .expect("line exists")
                .push(crate::highlight::Token {
                    kind: token.kind,
                    text: remaining.to_owned(),
                });
        }
    }
    if source_ends_with_newline && lines.len() > 1 && lines.last().is_some_and(Vec::is_empty) {
        lines.pop();
    }
    lines
}

/// Merge a Div with the one section inside it.
fn div_section(div: &Attr, level: i64, mut children: Vec<Node>, section_divs: bool) -> Node {
    let heading = children.first_mut();
    let mut heading_attributes = Vec::new();
    if let Some(Node::Element { attrs, .. }) = heading {
        if div.identifier.is_empty() {
            heading_attributes.clone_from(attrs);
            attrs.retain(|(name, _)| name != "id");
        } else {
            heading_attributes.extend(attrs.iter().filter(|(name, _)| name != "id").cloned());
        }
    }
    let take = |attributes: &mut Vec<(String, String)>, name: &str| {
        attributes
            .iter()
            .position(|(key, _)| key == name)
            .map(|index| attributes.remove(index).1)
    };
    let mut div_attributes = attrs(div);
    let identifier =
        take(&mut div_attributes, "id").or_else(|| take(&mut heading_attributes, "id"));
    let classes = [
        section_divs.then(|| format!("level{level}")),
        take(&mut heading_attributes, "class"),
        take(&mut div_attributes, "class"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let mut attributes = Vec::new();
    if let Some(identifier) = identifier {
        attributes.push(("id".into(), identifier));
    }
    if !classes.is_empty() {
        attributes.push(("class".into(), classes));
    }
    attributes.extend(div_attributes);
    attributes.extend(heading_attributes);
    if section_divs {
        let rest = children.split_off(children.len().min(1));
        children.extend(sectionize(rest));
    }
    Node::element("section", attributes, children)
}

fn ordered_list_attributes(attributes: ListAttributes, incremental: bool) -> Vec<(String, String)> {
    let mut classes = Vec::new();
    if incremental {
        classes.push("incremental");
    }
    if attributes.style == ListNumberStyle::Example {
        classes.push("example");
    }
    let mut result = Vec::new();
    if !classes.is_empty() {
        result.push(("class".into(), classes.join(" ")));
    }
    if attributes.start != 1 {
        result.push(("start".into(), attributes.start.to_string()));
    }
    let marker = match attributes.style {
        ListNumberStyle::DefaultStyle => return result,
        ListNumberStyle::Decimal | ListNumberStyle::Example => "1",
        ListNumberStyle::LowerAlpha => "a",
        ListNumberStyle::UpperAlpha => "A",
        ListNumberStyle::LowerRoman => "i",
        ListNumberStyle::UpperRoman => "I",
    };
    result.push(("type".into(), marker.into()));
    result
}

fn incremental_class(code_state: &HtmlCodeState<'_>) -> Vec<(String, String)> {
    if code_state.incremental {
        vec![("class".into(), "incremental".into())]
    } else {
        Vec::new()
    }
}

fn blocks(
    bs: &[Block],
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
    code_state: &mut HtmlCodeState<'_>,
) -> Vec<Node> {
    let outer_sections = code_state.in_sections;
    let nodes = bs
        .iter()
        .flat_map(|b| {
            code_state.in_sections = outer_sections && matches!(b, Block::Div(..));
            block_nodes(b, notes, html5, code_state)
        })
        .collect();
    code_state.in_sections = outer_sections;
    nodes
}

fn block_nodes(
    b: &Block,
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
    code_state: &mut HtmlCodeState<'_>,
) -> Vec<Node> {
    match b {
        Block::Plain(x) => inline(x, notes, html5, code_state.options.math_method.as_ref()),
        Block::Para(x) => wrap(
            "p",
            inline(x, notes, html5, code_state.options.math_method.as_ref()),
        ),
        Block::Header(level, a, x) => {
            let name = match level {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            };
            let mut attributes = attrs(a);
            // HTML stops at h6; deeper headings are marked paragraphs.
            let name = if *level > 6 {
                match attributes.iter_mut().find(|(key, _)| key == "class") {
                    Some((_, classes)) => classes.insert_str(0, "heading "),
                    None => {
                        let after_id = usize::from(!a.identifier.is_empty());
                        attributes.insert(after_id, ("class".into(), "heading".into()));
                    }
                }
                "p"
            } else {
                name
            };
            vec![Node::element(
                name,
                attributes,
                inline(x, notes, html5, code_state.options.math_method.as_ref()),
            )]
        }
        Block::CodeBlock(attr, source) => vec![code_block(attr, source, code_state)],
        Block::RawBlock(fmt, s) => {
            if fmt.eq_ignore_ascii_case("html")
                || fmt.eq_ignore_ascii_case("html4")
                || fmt.eq_ignore_ascii_case("html5")
            {
                vec![Node::Raw(s.clone())]
            } else {
                vec![]
            }
        }
        Block::HorizontalRule => vec![Node::void("hr", vec![])],
        Block::BlockQuote(x) => {
            vec![Node::element(
                "blockquote",
                vec![],
                blocks(x, notes, html5, code_state),
            )]
        }
        Block::Div(a, x) => {
            let outer = code_state.incremental;
            code_state.incremental = crate::writer::div_incremental(a, outer);
            let mut children = blocks(x, notes, html5, code_state);
            code_state.incremental = outer;
            let section_divs = code_state.options.section_divs;
            // A Div that holds exactly one section becomes that section.
            if let Some((Block::Header(level, _, _), rest)) = x.split_first()
                && code_state.in_sections
                && !rest
                    .iter()
                    .any(|block| matches!(block, Block::Header(other, _, _) if other <= level))
            {
                return vec![div_section(a, *level, children, section_divs)];
            }
            if section_divs && code_state.in_sections {
                children = sectionize(children);
            }
            vec![Node::element("div", attrs(a), children)]
        }
        Block::BulletList(items) => vec![Node::element(
            "ul",
            incremental_class(code_state),
            items
                .iter()
                .map(|item| {
                    Node::element(
                        "li",
                        vec![],
                        list_item_blocks(item, notes, html5, code_state),
                    )
                })
                .collect(),
        )],
        Block::OrderedList(attributes, items) => vec![Node::element(
            "ol",
            ordered_list_attributes(*attributes, code_state.incremental),
            items
                .iter()
                .map(|item| {
                    Node::element(
                        "li",
                        vec![],
                        list_item_blocks(item, notes, html5, code_state),
                    )
                })
                .collect(),
        )],
        Block::LineBlock(lines) => vec![Node::element(
            "div",
            vec![("class".into(), "line-block".into())],
            lines
                .iter()
                .map(|x| {
                    let mut n = inline(x, notes, html5, code_state.options.math_method.as_ref());
                    n.push(Node::void("br", vec![]));
                    Node::element("p", vec![], n)
                })
                .collect(),
        )],
        Block::DefinitionList(items) => vec![Node::element(
            "dl",
            incremental_class(code_state),
            items
                .iter()
                .flat_map(|(term, defs)| {
                    let mut v = vec![Node::element(
                        "dt",
                        vec![],
                        inline(term, notes, html5, code_state.options.math_method.as_ref()),
                    )];
                    v.extend(defs.iter().map(|d| {
                        Node::element("dd", vec![], definition_blocks(d, notes, html5, code_state))
                    }));
                    v
                })
                .collect(),
        )],
        Block::Figure(a, caption, content) => {
            let mut children = blocks(content, notes, html5, code_state);
            if !caption.long.is_empty() || caption.short.is_some() {
                children.push(Node::element(
                    if html5 { "figcaption" } else { "div" },
                    if html5 {
                        vec![]
                    } else {
                        vec![("class".into(), "figcaption".into())]
                    },
                    caption_nodes(caption, notes, html5, code_state),
                ));
            }
            vec![Node::element(
                if html5 { "figure" } else { "div" },
                if html5 {
                    attrs(a)
                } else {
                    let mut at = attrs(a);
                    at.push(("class".into(), "float".into()));
                    at
                },
                children,
            )]
        }
        Block::Table(t) => vec![table(t, notes, html5, code_state)],
    }
}
fn definition_blocks(
    definition: &[Block],
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
    code_state: &mut HtmlCodeState<'_>,
) -> Vec<Node> {
    let mut nodes = Vec::new();
    for block in definition {
        let children = blocks(std::slice::from_ref(block), notes, html5, code_state);
        if matches!(block, Block::Plain(_)) {
            nodes.push(Node::text("\n"));
            nodes.extend(children);
            nodes.push(Node::text("\n"));
        } else {
            nodes.extend(children);
        }
    }
    nodes
}

fn list_item_blocks(
    bs: &[Block],
    notes: &mut Vec<Vec<Block>>,
    html5: bool,
    code_state: &mut HtmlCodeState<'_>,
) -> Vec<Node> {
    let mut nodes = Vec::new();
    for (index, block) in bs.iter().enumerate() {
        match block {
            Block::Plain(content) => {
                nodes.extend(inline(
                    content,
                    notes,
                    html5,
                    code_state.options.math_method.as_ref(),
                ));
                if matches!(
                    bs.get(index + 1),
                    Some(Block::BulletList(_) | Block::OrderedList(_, _))
                ) {
                    nodes.push(Node::text(" "));
                }
            }
            _ => nodes.extend(blocks(
                std::slice::from_ref(block),
                notes,
                html5,
                code_state,
            )),
        }
    }
    nodes
}
fn caption_nodes(
    c: &Caption,
    n: &mut Vec<Vec<Block>>,
    h: bool,
    code_state: &mut HtmlCodeState<'_>,
) -> Vec<Node> {
    match c.long.as_slice() {
        [Block::Plain(content)] | [Block::Para(content)] => {
            inline(content, n, h, code_state.options.math_method.as_ref())
        }
        [] => inline(
            c.short.as_deref().unwrap_or(&[]),
            n,
            h,
            code_state.options.math_method.as_ref(),
        ),
        _ => blocks(&c.long, n, h, code_state),
    }
}
fn table(t: &Table, n: &mut Vec<Vec<Block>>, h: bool, code_state: &mut HtmlCodeState<'_>) -> Node {
    let mut children = Vec::new();
    if !t.caption.long.is_empty() || t.caption.short.is_some() {
        children.push(Node::element(
            "caption",
            vec![],
            caption_nodes(&t.caption, n, h, code_state),
        ));
    }
    let mut head = Vec::new();
    for r in &t.head.rows {
        head.push(row(r, true, n, h, &t.columns, code_state));
    }
    if !head.is_empty() {
        children.push(Node::element("thead", vec![], head));
    }
    let mut body = Vec::new();
    for b in &t.bodies {
        for r in b.intermediate_head.iter().chain(&b.body_rows) {
            body.push(row(r, false, n, h, &t.columns, code_state));
        }
    }
    if !body.is_empty() {
        children.push(Node::element("tbody", vec![], body));
    }
    if !t.foot.rows.is_empty() {
        children.push(Node::element(
            "tfoot",
            vec![],
            t.foot
                .rows
                .iter()
                .map(|r| row(r, false, n, h, &t.columns, code_state))
                .collect(),
        ));
    }
    Node::element("table", attrs(&t.attr), children)
}
fn row(
    r: &folio_core::model::Row,
    header: bool,
    n: &mut Vec<Vec<Block>>,
    h: bool,
    columns: &[folio_core::model::ColumnSpec],
    code_state: &mut HtmlCodeState<'_>,
) -> Node {
    Node::element(
        "tr",
        attrs(&r.attr),
        r.cells
            .iter()
            .enumerate()
            .map(|(index, c)| {
                let tag = if header { "th" } else { "td" };
                let mut a = attrs(&c.attr);
                if c.row_span > 1 {
                    a.push(("rowspan".into(), c.row_span.to_string()));
                }
                if c.column_span > 1 {
                    a.push(("colspan".into(), c.column_span.to_string()));
                }
                let alignment = columns
                    .get(index)
                    .map(|column| column.alignment)
                    .filter(|alignment| *alignment != Alignment::Default)
                    .unwrap_or(c.alignment);
                let align = match alignment {
                    Alignment::Default => None,
                    Alignment::Left => Some("left"),
                    Alignment::Right => Some("right"),
                    Alignment::Center => Some("center"),
                };
                if let Some(x) = align {
                    a.push((
                        if h { "style".into() } else { "align".into() },
                        if h {
                            format!("text-align: {x};")
                        } else {
                            x.into()
                        },
                    ));
                }
                let cell_blocks = if c.blocks.len() == 1 {
                    match &c.blocks[0] {
                        Block::Plain(content) | Block::Para(content) => {
                            inline(content, n, h, code_state.options.math_method.as_ref())
                        }
                        _ => blocks(&c.blocks, n, h, code_state),
                    }
                } else {
                    blocks(&c.blocks, n, h, code_state)
                };
                Node::element(tag, a, cell_blocks)
            })
            .collect(),
    )
}

pub struct HtmlWriter {
    format: &'static str,
}
impl HtmlWriter {
    pub const fn new(format: &'static str) -> Self {
        Self { format }
    }
}
impl Writer for HtmlWriter {
    fn write(
        &self,
        doc: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if let SyntaxHighlighting::Style(style) = &options.syntax_highlighting {
            if !crate::highlight::is_supported_style(style) {
                return Err(FormatError::new(
                    self.format,
                    format!("unsupported syntax-highlighting style {style:?}"),
                ));
            }
        }
        let html5 = self.format != "html4";
        let numbered_document;
        let rendered_document = if options.number_sections {
            numbered_document = crate::passes::number_sections(doc, &options.number_offset);
            &numbered_document
        } else {
            doc
        };
        let mut notes = Vec::new();
        let mut code_state = HtmlCodeState {
            options,
            in_sections: true,
            incremental: options.incremental.unwrap_or(false),
            next_id: 0,
            has_highlight: false,
            error: None,
        };
        let mut nodes = blocks(
            &rendered_document.blocks,
            &mut notes,
            html5,
            &mut code_state,
        );
        if options.section_divs {
            nodes = sectionize(nodes);
        }
        if options
            .math_method
            .as_ref()
            .is_none_or(|method| matches!(method, MathMethod::MathML))
        {
            for (source, error) in crate::math::conversion_warnings(doc) {
                context.warn(
                    DiagnosticCode::MathConversionFallback,
                    format!("Could not convert TeX math {source:?}; rendering as TeX"),
                    Some(error),
                );
            }
        } else if options
            .math_method
            .as_ref()
            .is_some_and(|method| matches!(method, MathMethod::Plain))
        {
            for (source, error) in crate::math::plain_html_conversion_warnings(doc) {
                context.warn(
                    DiagnosticCode::MathConversionFallback,
                    format!("Could not convert TeX math {source}, rendering as TeX"),
                    Some(error),
                );
            }
        }
        let mut root = String::new();
        if options.standalone && options.table_of_contents {
            let entries = crate::passes::build_section_outline_with_offset(
                doc,
                options.number_sections,
                &options.number_offset,
            )
            .into_iter()
            .filter(|entry| {
                usize::try_from(entry.level).is_ok_and(|level| level <= options.toc_depth)
            })
            .collect::<Vec<_>>();
            if let Some(list) = toc_list(
                &entries,
                &mut Vec::new(),
                html5,
                options.math_method.as_ref(),
            ) {
                let toc = if html5 {
                    Node::element(
                        "nav",
                        vec![
                            ("id".into(), "TOC".into()),
                            ("role".into(), "doc-toc".into()),
                        ],
                        vec![list],
                    )
                } else {
                    Node::element("div", vec![("id".into(), "TOC".into())], vec![list])
                };
                toc.serialize(&mut root, html5);
            }
        }
        for node in &nodes {
            node.serialize(&mut root, html5);
        }
        if !notes.is_empty() {
            root.push_str(if html5 {
                "<section id=\"footnotes\" class=\"footnotes footnotes-end-of-document\" role=\"doc-endnotes\"><hr/><ol>"
            } else {
                "<div class=\"footnotes footnotes-end-of-document\"><hr/><ol>"
            });
            for (i, note) in notes.iter().enumerate() {
                root.push_str(&format!("<li id=\"fn{}\">", i + 1));
                let mut note_nodes = blocks(note, &mut Vec::new(), html5, &mut code_state);
                let mut back_attrs = vec![
                    ("href".into(), format!("#fnref{}", i + 1)),
                    ("class".into(), "footnote-back".into()),
                ];
                if html5 {
                    back_attrs.push(("role".into(), "doc-backlink".into()));
                }
                let backlink = Node::element("a", back_attrs, vec![Node::text("↩︎")]);
                if let Some(Node::Element {
                    name: "p",
                    children,
                    ..
                }) = note_nodes.last_mut()
                {
                    children.push(backlink);
                } else {
                    note_nodes.push(backlink);
                }
                for node in note_nodes {
                    node.serialize(&mut root, html5);
                }
                root.push_str("</li>");
            }
            root.push_str(if html5 {
                "</ol></section>"
            } else {
                "</ol></div>"
            });
        }
        if !root.is_empty() || !options.standalone {
            root.push('\n');
        }
        if let Some(error) = code_state.error.take() {
            return Err(error);
        }
        let mut out = String::new();
        if options.standalone {
            let title = doc
                .metadata
                .get("title")
                .map(metadata_plain)
                .unwrap_or_default();
            if html5 {
                out.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>");
                text_escape(&title, &mut out);
                out.push_str("</title>");
                if code_state.has_highlight {
                    let style = match &options.syntax_highlighting {
                        SyntaxHighlighting::Style(style) => style.as_str(),
                        _ => "pygments",
                    };
                    out.push_str("<style>");
                    out.push_str(crate::highlight::html_stylesheet(style));
                    out.push_str("</style>");
                }
                append_math_bootstrap(&mut out, options.math_method.as_ref());
                out.push_str("</head><body>");
            } else {
                out.push_str("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\" /><title>");
                text_escape(&title, &mut out);
                out.push_str("</title>");
                if code_state.has_highlight {
                    let style = match &options.syntax_highlighting {
                        SyntaxHighlighting::Style(style) => style.as_str(),
                        _ => "pygments",
                    };
                    out.push_str("<style>");
                    out.push_str(crate::highlight::html_stylesheet(style));
                    out.push_str("</style>");
                }
                append_math_bootstrap(&mut out, options.math_method.as_ref());
                out.push_str("</head><body>");
            }
        }
        out.push_str(&root);
        if options.standalone {
            out.push_str("</body></html>");
        }
        sink.write_main(out.as_bytes())
            .map_err(|e| FormatError::new(self.format, format!("failed writing output: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::append_math_bootstrap;
    use crate::registry::MathMethod;

    #[test]
    fn katex_bootstrap_uses_pinned_default_resources() {
        let mut html = String::new();
        append_math_bootstrap(&mut html, Some(&MathMethod::Katex { url: String::new() }));
        assert!(html.contains("https://cdn.jsdelivr.net/npm/katex@latest/dist/katex.min.js"));
        assert!(html.contains("https://cdn.jsdelivr.net/npm/katex@latest/dist/katex.min.css"));
        assert!(html.contains("katex.render(texText.data, mathElements[i]"));
    }

    #[test]
    fn mathjax_bootstrap_uses_pinned_default_resource() {
        let mut html = String::new();
        append_math_bootstrap(&mut html, Some(&MathMethod::MathJax { url: String::new() }));
        assert!(html.contains("src=\"https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js\""));
    }

    #[test]
    fn mathjax_bootstrap_preserves_safe_custom_url() {
        let mut html = String::new();
        append_math_bootstrap(
            &mut html,
            Some(&MathMethod::MathJax {
                url: "https://example.test/math.js?theme=light&v=1".into(),
            }),
        );
        assert!(html.contains("src=\"https://example.test/math.js?theme=light&amp;v=1\""));
        assert!(html.contains("type=\"text/javascript\""));
    }

    #[test]
    fn katex_bootstrap_escapes_custom_resource_urls() {
        let mut html = String::new();
        append_math_bootstrap(
            &mut html,
            Some(&MathMethod::Katex {
                url: "https://example.test/katex?theme=\"dark\"&v=1/".into(),
            }),
        );
        assert!(
            html.contains("https://example.test/katex?theme=&quot;dark&quot;&amp;v=1/katex.min.js")
        );
    }
}
