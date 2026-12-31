//! Attribute names, dimensions and inline styles as HTML output uses them.

use super::markup::Attributes;
use folio_core::model::Attr;
use folio_core::resource::ConversionContext;
use std::cell::{Cell, RefCell};
use std::ops::Range;

/// Attribute names that HTML 5 output keeps as they are, sorted. Any other
/// name without a namespace gets a `data-` prefix.
#[rustfmt::skip]
const HTML5_ATTRIBUTES: &[&str] = &[
    "abbr", "about", "accept", "accept-charset", "accesskey", "action", "allow",
    "allowfullscreen", "allowpaymentrequest", "allowusermedia", "alt", "as", "async",
    "autocapitalize", "autocomplete", "autofocus", "autoplay", "charset", "checked", "cite",
    "class", "color", "cols", "colspan", "content", "contenteditable", "controls", "coords",
    "crossorigin", "data", "datatype", "datetime", "decoding", "default", "defer", "dir",
    "dirname", "disabled", "download", "draggable", "enctype", "enterkeyhint", "fetchpriority",
    "for", "form", "formaction", "formenctype", "formmethod", "formnovalidate", "formtarget",
    "headers", "height", "hidden", "high", "href", "hreflang", "http-equiv", "id", "imagesizes",
    "imagesrcset", "inputmode", "integrity", "is", "ismap", "itemid", "itemprop", "itemref",
    "itemscope", "itemtype", "kind", "lang", "list", "loading", "loop", "low", "manifest", "max",
    "maxlength", "media", "method", "min", "minlength", "multiple", "muted", "name", "nomodule",
    "nonce", "novalidate", "onabort", "onafterprint", "onauxclick", "onbeforeprint",
    "onbeforeunload", "onblur", "oncancel", "oncanplay", "oncanplaythrough", "onchange",
    "onclick", "onclose", "oncontextmenu", "oncopy", "oncuechange", "oncut", "ondblclick",
    "ondrag", "ondragend", "ondragenter", "ondragexit", "ondragleave", "ondragover",
    "ondragstart", "ondrop", "ondurationchange", "onemptied", "onended", "onerror", "onfocus",
    "onhashchange", "oninput", "oninvalid", "onkeydown", "onkeypress", "onkeyup",
    "onlanguagechange", "onload", "onloadeddata", "onloadedmetadata", "onloadend",
    "onloadstart", "onmessage", "onmessageerror", "onmousedown", "onmouseenter", "onmouseleave",
    "onmousemove", "onmouseout", "onmouseover", "onmouseup", "onoffline", "ononline",
    "onpagehide", "onpageshow", "onpaste", "onpause", "onplay", "onplaying", "onpopstate",
    "onprogress", "onratechange", "onrejectionhandled", "onreset", "onresize", "onscroll",
    "onsecuritypolicyviolation", "onseeked", "onseeking", "onselect", "onstalled", "onstorage",
    "onsubmit", "onsuspend", "ontimeupdate", "ontoggle", "onunhandledrejection", "onunload",
    "onvolumechange", "onwaiting", "onwheel", "open", "optimum", "pattern", "ping",
    "placeholder", "playsinline", "poster", "prefix", "preload", "property", "readonly",
    "referrerpolicy", "rel", "required", "resource", "rev", "reversed", "role", "rows",
    "rowspan", "sandbox", "scope", "selected", "shape", "size", "sizes", "slot", "span",
    "spellcheck", "src", "srcdoc", "srclang", "srcset", "start", "step", "style", "tabindex",
    "target", "title", "translate", "type", "typemustmatch", "typeof", "usemap", "value",
    "vocab", "width", "wrap",
];

/// Attribute names that EPUB 2 output keeps, sorted: those of HTML 4, RDFa and
/// XML that Pandoc knows.
#[rustfmt::skip]
const EPUB2_ATTRIBUTES: &[&str] = &[
    "abbr", "accept", "accept-charset", "accesskey", "action", "align", "alink", "alt", "archive",
    "axis", "background", "bgcolor", "border", "cellpadding", "cellspacing", "char", "charoff",
    "charset", "checked", "cite", "class", "classid", "clear", "code", "codebase", "codetype",
    "color", "cols", "colspan", "compact", "content", "coords", "data", "datetime", "declare",
    "defer", "dir", "disabled", "enctype", "face", "for", "frame", "frameborder", "headers",
    "height", "href", "hreflang", "hspace", "http-equiv", "id", "ismap", "label", "lang",
    "language", "link", "longdesc", "marginheight", "marginwidth", "maxlength", "media", "method",
    "multiple", "name", "nohref", "noresize", "noshade", "nowrap", "object", "onblur", "onchange",
    "onclick", "ondblclick", "onfocus", "onkeydown", "onkeypress", "onkeyup", "onload",
    "onmousedown", "onmousemove", "onmouseout", "onmouseover", "onmouseup", "onreset", "onselect",
    "onsubmit", "onunload", "prefix", "profile", "prompt", "readonly", "rel", "rev", "rows",
    "rowspan",
    "rules", "scheme", "scope", "scrolling", "selected", "shape", "size", "span", "src", "standby",
    "start", "style", "summary", "tabindex", "target", "text", "title", "usemap", "valign",
    "value", "valuetype", "version", "vlink", "vocab", "vspace", "width", "xml:base",
    "xml:lang", "xml:space",
];

/// Attributes that are left out because their element already has one of that
/// name, in the order in which Pandoc warns of them.
#[derive(Default)]
pub(crate) struct RepeatedAttributes {
    attributes: RefCell<Vec<String>>,
    /// Whether a section left out a role of its heading, of which the part of a
    /// book says nothing.
    left_out_role: Cell<bool>,
}

impl RepeatedAttributes {
    fn record(&self, name: &str, value: &str) {
        let attribute = format!("{name}={}", crate::native::quoted(value));
        self.attributes.borrow_mut().push(attribute);
    }

    pub(super) fn leave_out_role(&self) {
        self.left_out_role.set(true);
    }

    /// Whether any element repeats an attribute, also one that is not named.
    pub fn has_any(&self) -> bool {
        self.left_out_role.get() || !self.attributes.borrow().is_empty()
    }

    /// Make the attributes of an element, and tell where those that it repeats
    /// are recorded.
    pub fn during<T>(&self, make: impl FnOnce() -> T) -> (T, Range<usize>) {
        let start = self.attributes.borrow().len();
        let made = make();
        (made, start..self.attributes.borrow().len())
    }

    /// Put what an element repeats behind what was recorded since. Pandoc looks
    /// at the content of an element before its attributes.
    pub fn move_to_end(&self, own: Range<usize>) {
        self.attributes.borrow_mut()[own.start..].rotate_left(own.len());
    }

    pub fn warn(&self, context: &mut ConversionContext) {
        for attribute in self.attributes.take() {
            context.warn_of_mistake(format!("Ignoring duplicate attribute {attribute}."));
        }
    }
}

/// How a page writes identifiers and attribute names.
#[derive(Clone, Copy)]
pub(super) struct Naming<'a> {
    pub html5: bool,
    /// Whether only the attributes that EPUB 2 knows are written.
    pub epub2: bool,
    /// Whether identifiers are written as they are.
    pub keeps_identifiers: bool,
    /// Put before every identifier, so that pages can be combined.
    pub prefix: &'a str,
    pub repeated: &'a RepeatedAttributes,
}

impl Naming<'_> {
    pub fn identifier(self, identifier: &str) -> String {
        format!(
            "{}{}",
            self.prefix,
            output_identifier(identifier, self.keeps_identifiers)
        )
    }
}

/// Whether a name can be written without breaking out of the tag.
pub(super) fn is_writable_name(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(|character| {
            character.is_whitespace()
                || character.is_control()
                || matches!(character, '"' | '\'' | '<' | '>' | '/' | '=')
        })
}

pub(crate) fn is_html5_attribute(name: &str) -> bool {
    HTML5_ATTRIBUTES.binary_search(&name).is_ok()
}

fn output_name(name: &str, html5: bool) -> String {
    if html5
        && !name.contains(':')
        && !name.starts_with("data-")
        && !name.starts_with("aria-")
        && !is_html5_attribute(name)
    {
        format!("data-{name}")
    } else {
        name.to_owned()
    }
}

/// Key-value attributes in order. A repeated name keeps its first value.
pub(super) fn key_values<'a>(
    pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
    naming: Naming<'_>,
) -> Attributes {
    let mut seen = std::collections::HashSet::new();
    let mut output = Attributes::new();
    for (name, value) in pairs {
        if !seen.insert(name) {
            naming.repeated.record(name, value);
        } else if is_writable_name(name)
            && (!naming.epub2 || EPUB2_ATTRIBUTES.binary_search(&name).is_ok())
        {
            output.push((output_name(name, naming.html5), value.to_owned()));
        }
    }
    output
}

pub(super) fn borrow_pairs(
    attr: &Attr,
) -> impl DoubleEndedIterator<Item = (&str, &str)> + ExactSizeIterator {
    attr.key_values
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
}

pub(super) fn identifier_and_classes(attr: &Attr, naming: Naming<'_>) -> Attributes {
    let mut output = Attributes::new();
    push_identifier(&mut output, naming, &attr.identifier);
    push_classes(&mut output, attr.classes.iter().map(String::as_str));
    output
}

/// HTML 4 identifiers have to start with a letter.
pub(crate) fn output_identifier(identifier: &str, keep: bool) -> String {
    let needs_prefix = !keep
        && identifier
            .chars()
            .next()
            .is_some_and(|first| !first.is_alphabetic());
    if needs_prefix {
        format!("id_{identifier}")
    } else {
        identifier.to_owned()
    }
}

pub(super) fn push_identifier(output: &mut Attributes, naming: Naming<'_>, identifier: &str) {
    if !identifier.is_empty() {
        output.push(("id".into(), naming.identifier(identifier)));
    }
}

/// Class names in their order, without those that came before.
pub(super) fn each_once<'a>(classes: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = std::collections::HashSet::new();
    classes
        .into_iter()
        .filter(|class| seen.insert(*class))
        .collect()
}

/// Add a class attribute that names each class once and leaves out empty names.
pub(super) fn push_classes<'a>(
    output: &mut Attributes,
    classes: impl IntoIterator<Item = &'a str>,
) {
    let named = classes.into_iter().filter(|class| !class.is_empty());
    let classes = each_once(named).join(" ");
    if !classes.is_empty() {
        output.push(("class".into(), classes));
    }
}

pub(super) fn attributes(attr: &Attr, naming: Naming<'_>) -> Attributes {
    let mut output = identifier_and_classes(attr, naming);
    output.extend(key_values(borrow_pairs(attr), naming));
    output
}

/// An image size, as a CSS length or a whole number of pixels.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum Dimension {
    Pixels(String),
    Css(String),
}

pub(super) fn dimension(source: &str) -> Option<Dimension> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(source);
    if whole == 0 {
        return None;
    }
    let mut end = whole;
    if source[end..].starts_with('.') {
        let fraction = digits(&source[end + 1..]);
        if fraction == 0 {
            return None;
        }
        end += 1 + fraction;
    }
    let number = &source[..end];
    match source[end..].trim_start_matches(' ') {
        "" | "px" => {
            let pixels = source[..whole].trim_start_matches('0');
            Some(Dimension::Pixels(
                if pixels.is_empty() { "0" } else { pixels }.to_owned(),
            ))
        }
        "%" => {
            let value: f64 = number.parse().ok()?;
            Some(Dimension::Css(format!("{}%", show_double(value))))
        }
        unit @ ("in" | "cm" | "mm" | "em" | "pt" | "pc") => {
            let value: f64 = number.parse().ok()?;
            let rounded = format!("{value:.5}");
            let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
            Some(Dimension::Css(format!("{trimmed}{unit}")))
        }
        _ => None,
    }
}

/// A percentage in the reference's notation: always a fraction digit, and an
/// exponent outside 0.1 to 10^7.
fn show_double(value: f64) -> String {
    let with_fraction = |text: String| {
        if text.contains('.') {
            text
        } else {
            format!("{text}.0")
        }
    };
    if value == 0.0 || (0.1..1e7).contains(&value) {
        return with_fraction(value.to_string());
    }
    let scientific = format!("{value:e}");
    match scientific.split_once('e') {
        Some((mantissa, exponent)) => format!("{}e{exponent}", with_fraction(mantissa.to_owned())),
        None => scientific,
    }
}

/// Set one property in an inline style. A malformed style is replaced.
pub(super) fn merge_style(style: &str, property: &str, value: &str) -> String {
    let mut declarations = parse_style(style).unwrap_or_default();
    match declarations.iter_mut().find(|(key, _)| *key == property) {
        Some(declaration) => declaration.1 = value,
        None => declarations.insert(0, (property, value)),
    }
    declarations
        .iter()
        .map(|(key, value)| format!("{key}: {value};"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_style(style: &str) -> Option<Vec<(&str, &str)>> {
    let mut declarations = Vec::new();
    let mut rest = style;
    while !rest.is_empty() && !rest.starts_with(':') {
        let (key, after_key) = rest.split_once(':')?;
        let end = after_key.find([':', ';']).unwrap_or(after_key.len());
        if end == 0 {
            return None;
        }
        declarations.push((key.trim(), after_key[..end].trim()));
        rest = &after_key[end..];
        rest = rest.strip_prefix(';').unwrap_or(rest).trim_start();
    }
    Some(declarations)
}

#[cfg(test)]
mod tests {
    use super::{Dimension, EPUB2_ATTRIBUTES, HTML5_ATTRIBUTES, dimension, merge_style};

    #[test]
    fn known_attribute_names_are_sorted_for_binary_search() {
        assert!(HTML5_ATTRIBUTES.is_sorted());
        assert!(EPUB2_ATTRIBUTES.is_sorted());
    }

    #[test]
    fn dimensions_follow_the_reference_notation() {
        let css = |text: &str| Some(Dimension::Css(text.into()));
        let pixels = |text: &str| Some(Dimension::Pixels(text.into()));
        assert_eq!(dimension("5%"), css("5.0%"));
        assert_eq!(dimension("12.50%"), css("12.5%"));
        assert_eq!(dimension("1234567890123%"), css("1.234567890123e12%"));
        assert_eq!(dimension("2.50cm"), css("2.5cm"));
        assert_eq!(dimension("3 in"), css("3in"));
        assert_eq!(dimension("5.7"), pixels("5"));
        assert_eq!(dimension("0px"), pixels("0"));
        for rejected in ["", ".5in", "5.", "3rem", "+3", "3em5", "50%%", "é"] {
            assert_eq!(dimension(rejected), None, "{rejected}");
        }
    }

    #[test]
    fn alignment_replaces_or_precedes_existing_declarations() {
        let right = |style| merge_style(style, "text-align", "right");
        assert_eq!(
            right("b:c;text-align:center;d:e"),
            "b: c; text-align: right; d: e;"
        );
        assert_eq!(right("a:b ;"), "text-align: right; a: b;");
        assert_eq!(right("a:b;;c:d"), "text-align: right; a: b; ;c: d;");
        assert_eq!(right("a:b;c"), "text-align: right;");
        assert_eq!(right("a:b:c"), "text-align: right; a: b;");
    }
}
