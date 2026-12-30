//! Shared parts of the wiki and forum writers: line layout, table geometry,
//! image sizes and URI recognition. Markup and escaping stay in each adapter.

pub(crate) mod grid;
pub(crate) mod html;
pub(crate) mod languages;
pub(crate) mod layout;

use folio_core::model::{Attr, Block, Inline, QuoteType};

/// Visible text of `inlines` with markup, notes and raw spans dropped.
pub(crate) fn stringify(inlines: &[Inline]) -> String {
    stringify_with(inlines, " ")
}

/// Like [`stringify`], with the text to use for soft breaks.
pub(crate) fn stringify_with(inlines: &[Inline], soft_break: &str) -> String {
    let mut out = String::new();
    stringify_into(inlines, soft_break, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], soft_break: &str, out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::LineBreak => out.push(' '),
            Inline::SoftBreak => out.push_str(soft_break),
            Inline::Quoted(kind, children) => {
                let (open, close) = curly_quotes(*kind);
                out.push(open);
                stringify_into(children, soft_break, out);
                out.push(close);
            }
            // Pandoc writes what belongs to each citation before their text.
            Inline::Cite(citations, children) => {
                for citation in citations {
                    stringify_into(&citation.prefix, soft_break, out);
                    stringify_into(&citation.suffix, soft_break, out);
                }
                stringify_into(children, soft_break, out);
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => stringify_into(children, soft_break, out),
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

pub(crate) fn curly_quotes(kind: QuoteType) -> (char, char) {
    match kind {
        QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
        QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
    }
}

/// `inlines` without the spaces at either end.
pub(crate) fn trim_spaces(mut inlines: &[Inline]) -> &[Inline] {
    while let [Inline::Space | Inline::SoftBreak, rest @ ..] = inlines {
        inlines = rest;
    }
    while let [rest @ .., Inline::Space | Inline::SoftBreak] = inlines {
        inlines = rest;
    }
    inlines
}

/// The label text when `inlines` is unformatted, so it can be compared with a
/// link target; `None` as soon as the label carries any markup.
pub(crate) fn unformatted_label(inlines: &[Inline]) -> Option<String> {
    let mut label = String::new();
    let mut after_space = false;
    for inline in inlines {
        let is_space = matches!(inline, Inline::Space | Inline::SoftBreak);
        match inline {
            Inline::Str(text) => label.push_str(text),
            // Neighbouring spaces are written as one.
            _ if is_space && after_space => {}
            _ if is_space => label.push(' '),
            _ => return None,
        }
        after_space = is_space;
    }
    Some(label)
}

/// Whether a link shows its own address: one word that spells `url`, before
/// or after percent-encoding.
pub(crate) fn is_autolink(label: &[Inline], url: &str) -> bool {
    match label {
        [Inline::Str(text)] => crate::dokuwiki::uri::escape_uri(text) == url,
        _ => false,
    }
}

/// A page name for a wiki link: URIs stay, local paths lose a leading slash.
pub(crate) fn page_target(url: &str) -> &str {
    if is_uri(url) {
        url
    } else {
        url.strip_prefix('/').unwrap_or(url)
    }
}

/// Blocks squeezed into one run of inlines, with a line break between blocks.
pub(crate) fn blocks_to_inlines(blocks: &[Block]) -> Vec<Inline> {
    let parts = blocks.iter().map(block_to_inlines).collect();
    join_lines(parts)
}

/// Join `lines` with line breaks, which absorb the spaces next to them.
fn join_lines(lines: Vec<Vec<Inline>>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    let mut out: Vec<Inline> = Vec::new();
    for (index, line) in lines.into_iter().enumerate() {
        let mut line = line.into_iter().peekable();
        if index > 0 {
            if out.last().is_some_and(is_space) {
                out.pop();
            }
            out.push(Inline::LineBreak);
            line.next_if(is_space);
        }
        out.extend(line);
    }
    out
}

fn block_to_inlines(block: &Block) -> Vec<Inline> {
    let mut out = Vec::new();
    match block {
        Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
            out.extend_from_slice(inlines);
        }
        Block::LineBlock(lines) => {
            return join_lines(lines.clone());
        }
        Block::CodeBlock(attr, code) => out.push(Inline::Code(attr.clone(), code.clone())),
        Block::RawBlock(format, text) => {
            out.push(Inline::RawInline(format.clone(), text.clone()));
        }
        Block::BlockQuote(children) | Block::Div(_, children) | Block::Figure(_, _, children) => {
            out.extend(blocks_to_inlines(children))
        }
        Block::OrderedList(_, items) | Block::BulletList(items) => {
            for item in items {
                out.extend(blocks_to_inlines(item));
            }
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                out.extend_from_slice(term);
                out.push(Inline::Str(":".to_owned()));
                out.push(Inline::Space);
                for definition in definitions {
                    out.extend(blocks_to_inlines(definition));
                }
            }
        }
        Block::HorizontalRule => {}
        Block::Table(table) => {
            let rows = table.head.rows.iter().chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
                    .chain(&table.foot.rows),
            );
            let lines = rows
                .map(|row| {
                    row.cells
                        .iter()
                        .flat_map(|cell| blocks_to_inlines(&cell.blocks))
                        .collect()
                })
                .collect();
            return join_lines(lines);
        }
    }
    out
}

/// `?20x30`, the size suffix DokuWiki and ZimWiki put on an image address.
pub(crate) fn image_query(attr: &Attr) -> String {
    match (
        image_query_pixels(attr, "width"),
        image_query_pixels(attr, "height"),
    ) {
        (Some(width), Some(height)) => format!("?{width}x{height}"),
        (Some(width), None) => format!("?{width}"),
        (None, Some(height)) => format!("?0x{height}"),
        (None, None) => String::new(),
    }
}

fn image_query_pixels(attr: &Attr, name: &str) -> Option<u64> {
    let value = &attr.key_values.iter().find(|(key, _)| key == name)?.1;
    if let Some(amount) = value
        .strip_suffix("cm")
        .and_then(|text| text.parse::<f64>().ok())
    {
        return Some((amount * 37.795) as u64);
    }
    if let Some(amount) = value
        .strip_suffix("mm")
        .and_then(|text| text.parse::<f64>().ok())
    {
        return Some((amount * 3.7795) as u64);
    }
    pixels(attr, name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Size {
    Pixels(u64),
    Percent(f64),
}

/// An image dimension attribute in whole pixels at 96 dpi, or a percentage.
pub(crate) fn image_size(attr: &Attr, name: &str) -> Option<Size> {
    let value = &attr.key_values.iter().find(|(key, _)| key == name)?.1;
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(value);
    if end == 0 {
        return None;
    }
    if value[end..].starts_with('.') {
        let fraction = digits(&value[end + 1..]);
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    let number: f64 = value[..end].parse().ok()?;
    let inches = |amount: f64| Some(Size::Pixels((amount * 96.0) as u64));
    match value[end..].trim() {
        "" | "px" => Some(Size::Pixels(number as u64)),
        "%" => Some(Size::Percent(number)),
        "in" | "inch" => inches(number),
        "cm" => Some(Size::Pixels((number * 37.795) as u64)),
        "mm" => Some(Size::Pixels((number * 3.7795) as u64)),
        "pt" => inches(number / 72.0),
        "pc" => inches(number / 6.0),
        "em" => inches(number * 11.0 / 64.0),
        _ => None,
    }
}

pub(crate) fn pixels(attr: &Attr, name: &str) -> Option<u64> {
    match image_size(attr, name) {
        Some(Size::Pixels(pixels)) => Some(pixels),
        _ => None,
    }
}

/// Whether `text` is a well-formed absolute URI with a registered scheme.
/// Everything after `#` is accepted; non-ASCII characters count as escaped.
pub(crate) fn is_uri(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    if !crate::creole::uri::is_registered_scheme(scheme) {
        return false;
    }
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let path = match rest.strip_prefix("//") {
        Some(rest) => {
            let end = rest.find(['/', '?']).unwrap_or(rest.len());
            if !is_authority(&rest[..end]) {
                return false;
            }
            &rest[end..]
        }
        None => rest,
    };
    has_only_uri_characters(path)
}

fn is_authority(authority: &str) -> bool {
    let host = match authority.split_once('@') {
        Some((user, host)) => {
            if !has_only_uri_characters(user) {
                return false;
            }
            host
        }
        None => authority,
    };
    let port = if let Some(literal) = host.strip_prefix('[') {
        let Some((address, port)) = literal.split_once(']') else {
            return false;
        };
        if !crate::vimwiki::uri::is_ip_literal(address) {
            return false;
        }
        port
    } else {
        let end = host.find(':').unwrap_or(host.len());
        if host[..end].contains('@') || !has_only_uri_characters(&host[..end]) {
            return false;
        }
        &host[end..]
    };
    port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|port| port.bytes().all(|byte| byte.is_ascii_digit()))
}

fn has_only_uri_characters(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().all(|(at, byte)| match byte {
        b'%' => bytes
            .get(at + 1..at + 3)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit)),
        b'"' | b'<' | b'>' | b'[' | b']' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}' => false,
        byte => *byte > b' ' && *byte != 0x7f,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_need_a_registered_scheme_and_valid_characters() {
        for uri in [
            "http://x.y/a%41",
            "http://[::1]:80/a",
            "mailto:q",
            "http:///x",
            "http://x/#a b|c",
            "isbn:1",
            "HTTP://\u{e9}.c",
        ] {
            assert!(is_uri(uri), "{uri}");
        }
        for text in [
            "page",
            "foo://x",
            "http://x/a b",
            "http://x/%zz",
            "http://x/[a]",
            "http://x:12a",
            "http://a@b@c/",
            "http://[zz]/",
            "C:/x",
        ] {
            assert!(!is_uri(text), "{text}");
        }
    }

    #[test]
    fn image_sizes_are_whole_pixels() {
        let size = |value: &str| {
            let attr = Attr {
                key_values: vec![("width".into(), value.into())],
                ..Attr::empty()
            };
            image_size(&attr, "width")
        };
        assert_eq!(size("3.7"), Some(Size::Pixels(3)));
        assert_eq!(size("3em"), Some(Size::Pixels(49)));
        assert_eq!(size("1.5cm"), Some(Size::Pixels(56)));
        assert_eq!(size("50%"), Some(Size::Percent(50.0)));
        for invalid in ["", "-3px", ".5in", "3.", "1e2px", "3PX", " 3px"] {
            assert_eq!(size(invalid), None, "{invalid:?}");
        }
    }
}
