//! Shared parts of the wiki and forum writers: line layout, table geometry,
//! image sizes and URI recognition. Markup and escaping stay in each adapter.

pub(crate) mod grid;
pub(crate) mod html;
pub(crate) mod layout;

use folio_core::model::{Attr, Inline, QuoteType};

/// Visible text of `inlines` with markup, notes and raw spans dropped.
pub(crate) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    stringify_into(inlines, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Quoted(kind, children) => {
                let (open, close) = curly_quotes(*kind);
                out.push(open);
                stringify_into(children, out);
                out.push(close);
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => stringify_into(children, out),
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

/// The label text when `inlines` is unformatted, so it can be compared with a
/// link target; `None` as soon as the label carries any markup.
pub(crate) fn unformatted_label(inlines: &[Inline]) -> Option<String> {
    let mut label = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) => label.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => label.push(' '),
            _ => return None,
        }
    }
    Some(label)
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
        "cm" => inches(number / 2.54),
        "mm" => inches(number / 25.4),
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
        let future = address.starts_with(['v', 'V']) && has_only_uri_characters(address);
        if !future && address.parse::<std::net::Ipv6Addr>().is_err() {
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
