//! Fixed vocabularies used by the MediaWiki reader: tag classes, behavior
//! switches, URI schemes and named character references.
//!
//! The tag classes were captured from the pinned Pandoc 3.14 reader (see
//! `docs/mediawiki-reader.md`); tags outside every class are literal text.

/// Characters that end a plain `Str` run so another inline rule may start.
pub(super) const SPECIAL_CHARS: &[char] = &[
    '"', '&', '\'', '*', ':', '<', '=', '[', '\\', ']', '_', '{', '|', '}',
];

/// HTML/MediaWiki tags handled at block level. Open and close forms both end a
/// paragraph; tags without a dedicated rule become raw HTML blocks.
const BLOCK_TAGS: &[&str] = &[
    "blockquote",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "div",
    "dl",
    "dt",
    "gallery",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "haskell",
    "hr",
    "li",
    "meta",
    "ol",
    "p",
    "pre",
    "references",
    "rp",
    "source",
    "syntaxhighlight",
    "table",
    "td",
    "th",
    "time",
    "tr",
    "ul",
];

/// MediaWiki extension tags whose stray closing form ends a paragraph without
/// being accepted by any block rule (Pandoc reports a parse error).
const BLOCK_ONLY_CLOSE_TAGS: &[&str] = &["hask", "nowiki", "ref"];

/// Inline HTML tags kept as raw HTML when no dedicated rule applies.
const RAW_INLINE_TAGS: &[&str] = &[
    "abbr", "b", "bdi", "bdo", "big", "br", "cite", "code", "data", "del", "dfn", "em", "font",
    "i", "ins", "kbd", "link", "mark", "q", "rb", "rt", "rtc", "ruby", "s", "samp", "small",
    "span", "strike", "strong", "sub", "sup", "tt", "u", "var", "wbr",
];

/// Inline MediaWiki extension tags that have a dedicated rule but are never
/// emitted as raw HTML.
const EXTENSION_INLINE_TAGS: &[&str] = &["hask", "nowiki", "ref"];

pub(super) fn is_block_tag(name: &str) -> bool {
    BLOCK_TAGS.contains(&name)
}

/// The tag test `special` uses: a block tag, or a stray closing extension tag.
pub(super) fn ends_inline_run(name: &str, closing: bool) -> bool {
    is_block_tag(name) || (closing && BLOCK_ONLY_CLOSE_TAGS.contains(&name))
}

pub(super) fn is_raw_inline_tag(name: &str) -> bool {
    RAW_INLINE_TAGS.contains(&name)
}

pub(super) fn is_inline_rule_tag(name: &str) -> bool {
    is_raw_inline_tag(name) || EXTENSION_INLINE_TAGS.contains(&name)
}

/// Double-underscore behavior switches that MediaWiki renders as nothing.
pub(super) const BEHAVIOR_SWITCHES: &[&str] = &[
    "ARCHIVEDTALK",
    "DISAMBIG",
    "EXPECTUNUSEDCATEGORY",
    "FORCETOC",
    "HIDDENCAT",
    "INDEX",
    "NEWSECTIONLINK",
    "NOCC",
    "NOCONTENTCONVERT",
    "NOEDITSECTION",
    "NOGALLERY",
    "NOGLOBAL",
    "NOINDEX",
    "NONEWSECTIONLINK",
    "NOTALK",
    "NOTC",
    "NOTITLECONVERT",
    "NOTOC",
    "STATICREDIRECT",
    "TOC",
];

/// Namespaces that make `[[...]]` an image rather than an internal link.
pub(super) const IMAGE_NAMESPACES: &[&str] =
    &["File:", "Image:", "Archivo:", "Datei:", "Fichier:", "Bild:"];

/// Image options that are skipped without contributing to the caption.
pub(super) const IMAGE_OPTIONS: &[&str] = &[
    "border",
    "thumbnail",
    "frameless",
    "thumb",
    "upright",
    "left",
    "right",
    "center",
    "none",
    "baseline",
    "sub",
    "super",
    "top",
    "text-top",
    "middle",
    "bottom",
    "text-bottom",
];

/// Image options that take a value up to the next `|` or `]`.
pub(super) const IMAGE_VALUE_OPTIONS: &[&str] = &["link=", "alt=", "page=", "class="];
