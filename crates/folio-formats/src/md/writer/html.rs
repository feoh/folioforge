//! HTML fallbacks for constructs a dialect cannot express itself.
use crate::html::HtmlWriter;
use crate::layout::{Doc, space};
use crate::registry::{BufferedOutput, FormatError, FormatOptions, Writer};
use crate::writer::WrapMode;
use folio_core::model::{Attr, Block, Document, Inline};
use folio_core::resource::ConversionContext;

fn render(
    blocks: Vec<Block>,
    options: &FormatOptions,
    wrap: WrapMode,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let mut document = Document::empty();
    document.blocks = blocks;
    let options = FormatOptions {
        wrap,
        columns: options.columns,
        syntax_highlighting: options.syntax_highlighting.clone(),
        syntax_definition: options.syntax_definition.clone(),
        math_method: options.math_method.clone(),
        markup: options.markup.clone(),
        identifier_prefix: options.identifier_prefix.clone(),
        email_obfuscation: options.email_obfuscation,
        html_q_tags: options.html_q_tags,
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    HtmlWriter::new("html").write(&document, &options, context, &mut output)?;
    String::from_utf8(output.main)
        .map(|html| {
            if options.markup.ascii {
                crate::ascii::character_references(html.trim())
            } else {
                html.trim().to_owned()
            }
        })
        .map_err(|error| FormatError::new("markdown", error.to_string()))
}

pub(super) fn block(
    block: &Block,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    render(vec![block.clone()], options, options.wrap, context)
}

/// An inline element, wrapped as if it had lines of its own.
pub(super) fn inline(
    inline: &Inline,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    render(
        vec![Block::Plain(vec![inline.clone()])],
        options,
        options.wrap,
        context,
    )
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Attribute names HTML defines; others are written as `data-` attributes.
fn is_html_attribute(name: &str) -> bool {
    name.contains(':')
        || name.starts_with("data-")
        || name.starts_with("aria-")
        || matches!(
            name,
            "accesskey"
                | "markdown"
                | "alt"
                | "autoplay"
                | "border"
                | "charset"
                | "cite"
                | "color"
                | "cols"
                | "content"
                | "controls"
                | "coords"
                | "datetime"
                | "default"
                | "dir"
                | "disabled"
                | "download"
                | "draggable"
                | "for"
                | "form"
                | "headers"
                | "height"
                | "hidden"
                | "href"
                | "hreflang"
                | "itemid"
                | "itemprop"
                | "itemref"
                | "itemscope"
                | "itemtype"
                | "kind"
                | "label"
                | "lang"
                | "list"
                | "loop"
                | "max"
                | "media"
                | "method"
                | "min"
                | "muted"
                | "name"
                | "onclick"
                | "open"
                | "pattern"
                | "poster"
                | "preload"
                | "property"
                | "rel"
                | "required"
                | "reversed"
                | "role"
                | "rows"
                | "sandbox"
                | "scope"
                | "shape"
                | "size"
                | "sizes"
                | "span"
                | "spellcheck"
                | "src"
                | "srcdoc"
                | "srclang"
                | "srcset"
                | "start"
                | "step"
                | "style"
                | "tabindex"
                | "target"
                | "title"
                | "translate"
                | "type"
                | "typeof"
                | "usemap"
                | "value"
                | "width"
                | "wrap"
                | "xmlns"
        )
}

/// `<name ...>` with Pandoc's attribute order.
pub(super) fn open_tag(name: &str, attr: &Attr, markdown: bool) -> String {
    let mut out = format!("<{name}");
    let mut push = |key: &str, value: &str| {
        out.push_str(&format!(" {key}=\"{}\"", escape(value)));
    };
    if !attr.identifier.is_empty() {
        push("id", &attr.identifier);
    }
    if !attr.classes.is_empty() {
        push("class", &attr.classes.join(" "));
    }
    if markdown {
        push("markdown", "1");
    }
    for (key, value) in &attr.key_values {
        let valid = !key.is_empty()
            && key
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'));
        if !valid {
            continue;
        }
        if is_html_attribute(key) {
            push(key, value);
        } else {
            push(&format!("data-{key}"), value);
        }
    }
    out.push('>');
    out
}

/// The opening tag with breakable spaces between its attributes.
pub(super) fn open_tag_doc(name: &str, attr: &Attr, markdown: bool) -> Doc {
    breakable(&open_tag(name, attr, markdown))
}

/// HTML whose tags may be broken between attributes, but not directly after
/// the element name or before `/>`.
pub(super) fn breakable(html: &str) -> Doc {
    let mut out = Doc::default();
    let mut word = String::new();
    let mut in_tag = false;
    let mut quoted = false;
    let mut first = false;
    for (index, ch) in html.char_indices() {
        match ch {
            '<' if !in_tag => {
                in_tag = true;
                first = true;
            }
            '>' if !quoted => in_tag = false,
            '"' if in_tag => quoted = !quoted,
            _ => {}
        }
        if ch == ' '
            && !quoted
            && (!in_tag || !std::mem::take(&mut first))
            && !html[index + 1..].starts_with("/>")
        {
            out.push(std::mem::take(&mut word));
            out.push(space());
            continue;
        }
        word.push(ch);
    }
    out.push(word);
    out
}

/// Add `markdown="1"` to raw HTML that is a single opening tag.
pub(super) fn with_markdown_attribute(raw: &str) -> String {
    let start = raw.len() - raw.trim_start().len();
    let tag = &raw[start..];
    let name = tag
        .strip_prefix('<')
        .map(|rest| rest.trim_start_matches('?'))
        .filter(|rest| rest.starts_with(|ch: char| ch.is_ascii_alphabetic()))
        .and_then(|rest| rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-')))
        .map(|length| length + tag.find(|ch: char| ch.is_ascii_alphabetic()).unwrap_or(1));
    let alone = tag.trim_end().find('>') == Some(tag.trim_end().len().saturating_sub(1));
    match name {
        Some(end) if alone && !tag.trim_end().ends_with("/>") && !tag.contains("markdown=") => {
            let end = start + end;
            format!("{} markdown=\"1\"{}", &raw[..end], &raw[end..])
        }
        _ => raw.to_owned(),
    }
}
