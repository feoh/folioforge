//! Inline rendering.
use super::blocks::{is_empty_attr, is_html, is_markdown, is_tex};
use super::{MAX_DEPTH, Renderer, Variant, escape, html};
use crate::creole::uri::is_haskell_space;
use crate::layout::references::continues_reference;
use crate::layout::{Doc, Node, blocks as shape, cat, cr, space, text};
use crate::plain::{shifted, subscript, superscript};
use crate::registry::{FormatError, MathMethod};
use crate::writer::{WrapMode, sanitize_terminal_text};
use folio_core::model::{Attr, Citation, CitationMode, Inline, MathType, QuoteType, Target};

fn backticks(code: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for ch in code.chars() {
        run = if ch == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    "`".repeat(longest + 1)
}

fn code_span(code: &str) -> String {
    let ticks = backticks(code);
    let gap = if ticks.len() > 1 { " " } else { "" };
    format!("{ticks}{gap}{code}{gap}{ticks}")
}

/// Text that could start a list or quote if a line break came before it.
/// `unescaped` is for writers that print `*` and `>` as they are.
pub(super) fn reads_as_marker(inline: &Inline, unescaped: bool) -> bool {
    match inline {
        Inline::Str(text) => {
            matches!(text.as_str(), "-" | "+" | "1." | "1)")
                || (unescaped && (text == "*" || text.starts_with('>')))
        }
        _ => false,
    }
}

/// How deep contents that Pandoc writes twice are written twice here: every
/// level doubles the work.
const MAX_REPEATED_DEPTH: usize = 4;

impl Renderer<'_> {
    pub(super) fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error(format!(
                "inline nesting exceeds the writer limit of {MAX_DEPTH}"
            )));
        }
        self.depth += 1;
        let unescaped = matches!(self.variant, Variant::Markua | Variant::Plain);
        let mut out = Doc::default();
        let paragraph = self.lead_depth == Some(self.depth);
        let mut dropped_marker = false;
        for (index, inline) in inlines.iter().enumerate() {
            if std::mem::take(&mut dropped_marker) && matches!(inline, Inline::Space) {
                continue;
            }
            if paragraph
                && let Inline::Str(source) = inline
                && index > 0
                && matches!(inlines[index - 1], Inline::LineBreak)
            {
                if escape::ordered_marker_length(source) == Some(source.len()) {
                    if self.variant == Variant::Markua {
                        dropped_marker = true;
                    } else {
                        out.push(escape::escape_marker(source));
                    }
                    continue;
                }
                // Where the text is escaped already, it does not start a block.
                if self.starts_block(&self.string(source).render(None)) {
                    out.push("\\");
                }
            }
            let next = inlines.get(index + 1);
            // A preserved line break stays where the source has it.
            let kept_break =
                matches!(inline, Inline::SoftBreak) && self.options.wrap == WrapMode::Preserve;
            if matches!(inline, Inline::Space | Inline::SoftBreak)
                && !kept_break
                && next.is_some_and(|next| reads_as_marker(next, unescaped))
                && matches!(
                    inlines.get(index + 2),
                    Some(Inline::Space | Inline::SoftBreak)
                )
            {
                out.push(" ");
                continue;
            }
            // `!` directly before brackets would turn them into an image.
            // Pandoc takes a variable of a formula in plain text for a span too.
            let is_bracketed = match next {
                Some(Inline::Link(..) | Inline::Span(..)) => true,
                Some(Inline::Emph(_)) => self.in_inline_math && self.variant == Variant::Plain,
                _ => false,
            };
            if is_bracketed
                && let Inline::Str(source) = inline
                && let Some(before) = source.strip_suffix('!')
            {
                out.push(self.string(before));
                out.push("\\!");
                continue;
            }
            if matches!(inline, Inline::Link(..)) {
                let shortcut = !continues_reference(&inlines[index + 1..]);
                let outer = std::mem::replace(&mut self.shortcut, shortcut);
                out.push(self.inline(inline)?);
                self.shortcut = outer;
            } else {
                out.push(self.inline(inline)?);
            }
            // A digit after `$` would keep it from closing the formula.
            if matches!(inline, Inline::Math(MathType::InlineMath, _))
                && let Some(Inline::Str(after)) = next
                && after.starts_with(|ch: char| ch.is_ascii_digit())
                && !unescaped
            {
                out.push(self.raw_inline("html", "<!-- -->"));
            }
        }
        self.depth -= 1;
        Ok(out)
    }

    fn string(&self, source: &str) -> Doc {
        let mut escaped = self.escape(source);
        if self.smart && self.variant != Variant::Markua {
            escaped = escape::unsmart(&escaped, self.on("old_dashes"));
        }
        if self.options.markup.ascii && self.variant != Variant::Markua {
            escaped = crate::ascii::entity_references(&escaped);
        }
        text(&escaped)
    }

    fn inline(&mut self, inline: &Inline) -> Result<Doc, FormatError> {
        let markua = self.variant == Variant::Markua;
        let plain = self.variant == Variant::Plain;
        Ok(match inline {
            Inline::Str(source) => self.string(source),
            Inline::Space | Inline::SoftBreak if self.escape_spaces => text("\\ "),
            Inline::Space => space(),
            Inline::SoftBreak => {
                if self.options.wrap == WrapMode::Preserve {
                    cr()
                } else {
                    space()
                }
            }
            Inline::LineBreak => {
                let mark = if markua || plain || self.on("hard_line_breaks") {
                    ""
                } else if self.variant == Variant::CommonMark || self.on("escaped_line_breaks") {
                    "\\"
                } else {
                    "  "
                };
                cat![mark, cr()]
            }
            Inline::Emph(inner) if plain => {
                if self.on("gutenberg") && !self.in_inline_math {
                    self.delimited("_", inner, "_")?
                } else {
                    self.inlines(inner)?
                }
            }
            Inline::Strong(inner) if plain => {
                if self.on("gutenberg") {
                    self.in_capitals(inner)?
                } else {
                    self.inlines(inner)?
                }
            }
            Inline::Underline(inner) if plain => self.inlines(inner)?,
            Inline::Emph(inner) => {
                // Emphasis within emphasis reads as none.
                if let [Inline::Emph(inner)] = inner.as_slice() {
                    self.inlines(inner)?
                } else {
                    self.delimited("*", inner, "*")?
                }
            }
            Inline::Strong(inner) => self.delimited("**", inner, "**")?,
            Inline::Underline(inner) => {
                if self.on("bracketed_spans") {
                    self.delimited("[", inner, "]{.underline}")?
                } else if !markua && self.on("native_spans") {
                    self.tagged("<span class=\"underline\">", inner, "</span>")?
                } else if !markua && self.on("raw_html") {
                    self.tagged("<u>", inner, "</u>")?
                } else {
                    self.underlined_as_emphasis(inner)?
                }
            }
            Inline::Strikeout(inner) => {
                if markua || self.on("strikeout") {
                    self.delimited("~~", inner, "~~")?
                } else if self.on("raw_html") {
                    self.tagged("<s>", inner, "</s>")?
                } else {
                    self.inlines(inner)?
                }
            }
            Inline::Superscript(inner) => self.script("^", "superscript", "sup", inner)?,
            Inline::Subscript(inner) => self.script("~", "subscript", "sub", inner)?,
            Inline::SmallCaps(inner) => {
                if markua || plain || !(self.on("native_spans") || self.on("raw_html")) {
                    self.in_capitals(inner)?
                } else if self.on("bracketed_spans") {
                    cat!["[", self.inlines(inner)?, "]{.smallcaps}"]
                } else {
                    self.tagged("<span class=\"smallcaps\">", inner, "</span>")?
                }
            }
            Inline::Quoted(kind, inner) => {
                let plain = markua || self.on("smart");
                let (open, close) = match (kind, plain) {
                    (QuoteType::SingleQuote, true) => ("'", "'"),
                    (QuoteType::DoubleQuote, true) => ("\"", "\""),
                    (QuoteType::SingleQuote, false) => ("\u{2018}", "\u{2019}"),
                    (QuoteType::DoubleQuote, false) => ("\u{201c}", "\u{201d}"),
                };
                let mark = |mark: &str| {
                    text(&if self.options.markup.ascii && !markua {
                        crate::ascii::entity_references(mark)
                    } else {
                        mark.to_owned()
                    })
                };
                let (open, close) = (mark(open), mark(close));
                cat![open, self.inlines(inner)?, close]
            }
            Inline::Code(_, code) if plain => text(&sanitize_terminal_text(code)),
            Inline::Code(attr, code) => {
                let mut out = text(&code_span(code));
                if markua {
                    out.push(escape::markua_attributes(
                        attr,
                        &self.options.identifier_prefix,
                    ));
                } else if !is_empty_attr(attr)
                    && (self.on("inline_code_attributes") || self.on("attributes"))
                {
                    out.push(escape::breakable_attributes(
                        attr,
                        &self.options.identifier_prefix,
                    ));
                }
                out
            }
            Inline::Math(kind, source) => self.math(*kind, source)?,
            Inline::RawInline(format, raw) => self.raw_inline(format, raw),
            Inline::Cite(citations, fallback) => self.cite(citations, fallback)?,
            Inline::Link(attr, label, target) => self.link(attr, label, target)?,
            Inline::Image(attr, label, target) => {
                let image = self.image(attr, label, target)?;
                if markua { cat![image, cr()] } else { image }
            }
            Inline::Note(blocks) => {
                self.notes.push(blocks.clone());
                let prefix = &self.options.identifier_prefix;
                let number = self.notes.len();
                text(&if self.on("footnotes") || markua {
                    format!("[^{prefix}{number}]")
                } else {
                    format!("[{prefix}{number}]")
                })
            }
            Inline::Span(attr, inner) => self.span(attr, inner)?,
        })
    }

    pub(super) fn in_capitals(&mut self, inner: &[Inline]) -> Result<Doc, FormatError> {
        let mut capitals = inner.to_vec();
        capitalize(&mut capitals);
        self.inlines(&capitals)
    }

    /// Markup around contents; spaces and line ends at the edges move outside it.
    fn delimited(&mut self, open: &str, inner: &[Inline], close: &str) -> Result<Doc, FormatError> {
        if inner.is_empty() {
            return Ok(Doc::default());
        }
        let outer = std::mem::replace(&mut self.in_delimited, true);
        let contents = self.inlines(inner);
        self.in_delimited = outer;
        let mut contents = contents?;
        let is_end = |node: &Node| {
            matches!(
                node,
                Node::Space | Node::Cr | Node::NewLine | Node::Blank(_)
            )
        };
        let nodes = contents.nodes_mut();
        let first = nodes.iter().position(|node| !is_end(node));
        let first = first.unwrap_or(nodes.len());
        let last = nodes.iter().rposition(|node| !is_end(node));
        let trailing = nodes.split_off(last.map_or(first, |last| last + 1));
        let leading: Vec<Node> = nodes.drain(..first).collect();
        let outside = |nodes: Vec<Node>| {
            let mut doc = Doc::default();
            nodes.into_iter().for_each(|node| doc.push(node));
            doc
        };
        Ok(cat![
            outside(leading),
            open,
            contents,
            close,
            outside(trailing),
        ])
    }

    fn tagged(&mut self, open: &str, inner: &[Inline], close: &str) -> Result<Doc, FormatError> {
        let contents = self.inlines(inner)?;
        Ok(if contents.is_empty() {
            contents
        } else {
            cat![open, contents, close]
        })
    }

    fn script(
        &mut self,
        mark: &str,
        extension: &str,
        tag: &str,
        inner: &[Inline],
    ) -> Result<Doc, FormatError> {
        // These marks may not enclose an unescaped space.
        let escapes = self.variant == Variant::Markdown;
        let outer = std::mem::replace(&mut self.escape_spaces, escapes);
        let native = self.variant == Variant::Markua || self.on(extension);
        let shift = if tag == "sup" { superscript } else { subscript };
        let direct = (!native && !self.on("raw_html"))
            .then(|| {
                if !(self.variant == Variant::Plain && self.in_inline_math) {
                    return shifted(inner, shift);
                }
                // Slanted letters are plain text here.
                let upright: Vec<Inline> = inner
                    .iter()
                    .map(|inline| match inline {
                        Inline::Emph(inner) => Inline::Span(Attr::empty(), inner.clone()),
                        other => other.clone(),
                    })
                    .collect();
                shifted(&upright, shift)
            })
            .flatten();
        let contents = if native {
            self.delimited(mark, inner, mark)
        } else if let Some(direct) = &direct {
            self.inlines(direct)
        } else {
            self.inlines(inner)
        };
        self.escape_spaces = outer;
        let mut contents = contents?;
        if self.variant == Variant::Plain && !native {
            // The plain script fallback drops leading layout and trailing breakable spaces.
            let leading = contents
                .nodes()
                .iter()
                .take_while(|node| {
                    matches!(
                        **node,
                        Node::Space | Node::Cr | Node::NewLine | Node::Blank(_)
                    )
                })
                .count();
            contents.nodes_mut().drain(..leading).for_each(drop);
            let trailing = contents
                .nodes()
                .iter()
                .rev()
                .take_while(|node| matches!(**node, Node::Space))
                .count();
            let keep = contents.nodes().len() - trailing;
            contents.nodes_mut().truncate(keep);
        }
        if native || direct.is_some() || contents.is_empty() {
            return Ok(contents);
        }
        Ok(if self.on("raw_html") {
            cat![format!("<{tag}>"), contents, format!("</{tag}>")]
        } else {
            // As in Pandoc, text with a style is raised also as a subscript.
            let rendered = contents.render(None);
            match rendered
                .chars()
                .map(superscript)
                .collect::<Option<String>>()
            {
                Some(shifted) => text(&shifted),
                None if tag == "sup" => cat!["^(", contents, ")"],
                None => cat!["_(", contents, ")"],
            }
        })
    }

    fn math(&mut self, kind: MathType, source: &str) -> Result<Doc, FormatError> {
        let display = kind == MathType::DisplayMath;
        if self.variant == Variant::Markua {
            return Ok(if display {
                cat![
                    crate::layout::blankline(),
                    "{format: latex}",
                    cr(),
                    "```",
                    cr(),
                    text(source),
                    cr(),
                    "```",
                    crate::layout::blankline(),
                ]
            } else {
                cat!["`", text(source), "`$"]
            });
        }
        if let Some(MathMethod::WebTeX { url }) = &self.options.math_method {
            let target = Target {
                url: format!("{url}{}", percent_encode(source)),
                title: source.to_owned(),
            };
            let label = [Inline::Str(source.to_owned())];
            let image = self.image(&Attr::empty(), &label, &target)?;
            return Ok(if display {
                cat![
                    crate::layout::blankline(),
                    image,
                    crate::layout::blankline()
                ]
            } else {
                image
            });
        }
        if self.on("tex_math_gfm") {
            return Ok(if display {
                cat![
                    if self.in_delimited {
                        Doc::default()
                    } else {
                        cr()
                    },
                    "``` math",
                    cr(),
                    text(source.trim_matches('\n')),
                    cr(),
                    "```",
                    if self.in_delimited {
                        Doc::default()
                    } else {
                        cr()
                    }
                ]
            } else {
                text(&format!("$`{}`$", source.trim()))
            });
        }
        for (extension, inline, block) in [
            ("tex_math_dollars", ("$", "$"), ("$$", "$$")),
            ("tex_math_single_backslash", ("\\(", "\\)"), ("\\[", "\\]")),
            (
                "tex_math_double_backslash",
                ("\\\\(", "\\\\)"),
                ("\\\\[", "\\\\]"),
            ),
        ] {
            if self.on(extension) {
                let ((open, close), source) = if display {
                    (block, source)
                } else {
                    (inline, source.trim())
                };
                return Ok(text(&format!("{open}{source}{close}")));
            }
        }
        let source = if display { source } else { source.trim() };
        match crate::texmath::tex_to_inlines(source) {
            Ok(inlines) => {
                let outer = std::mem::replace(&mut self.in_inline_math, !display);
                let contents = self.inlines(&inlines);
                self.in_inline_math = outer;
                let contents = contents?;
                Ok(if display {
                    cat![cr(), contents, cr()]
                } else {
                    contents
                })
            }
            Err(error) => {
                crate::math::warn_unconverted(self.context, source, error);
                let mark = if display { "$$" } else { "$" };
                let contents = self.string(&format!("{mark}{source}{mark}"));
                Ok(if display {
                    cat![cr(), contents, cr()]
                } else {
                    contents
                })
            }
        }
    }

    pub(super) fn raw_inline(&self, format: &str, raw: &str) -> Doc {
        if self.variant == Variant::Markua {
            return if format == "markua" {
                text(raw)
            } else {
                Doc::default()
            };
        }
        if is_markdown(format, self.variant) {
            return text(raw);
        }
        if self.on("raw_attribute") {
            return text(&format!("{0}{raw}{0}{{={format}}}", backticks(raw)));
        }
        let html = is_html(format) && self.on("raw_html");
        let tex = is_tex(format) && self.on("raw_tex");
        if html || tex {
            text(raw)
        } else {
            Doc::default()
        }
    }

    // Citations

    fn cite(&mut self, citations: &[Citation], fallback: &[Inline]) -> Result<Doc, FormatError> {
        let Some((first, rest)) = citations.split_first().filter(|_| {
            self.on("citations") && matches!(self.variant, Variant::Markdown | Variant::Plain)
        }) else {
            return self.inlines(fallback);
        };
        if first.mode == CitationMode::AuthorInText {
            let key = citation_key(first);
            let mut parts = Vec::new();
            let suffix_end = first
                .suffix
                .iter()
                .rposition(|inline| !matches!(inline, Inline::Space | Inline::SoftBreak))
                .map_or(0, |index| index + 1);
            let suffix = self.inlines(&first.suffix[..suffix_end])?;
            if !suffix.is_empty() {
                parts.push(suffix);
            }
            for citation in rest {
                parts.push(self.citation(citation)?);
            }
            if parts.is_empty() {
                return Ok(text(&key));
            }
            return Ok(cat![key, space(), "[", semicolons(parts), "]"]);
        }
        let parts = citations
            .iter()
            .map(|citation| self.citation(citation))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(cat!["[", semicolons(parts), "]"])
    }

    fn citation(&mut self, citation: &Citation) -> Result<Doc, FormatError> {
        let prefix = self.inlines(&citation.prefix)?;
        let suffix = self.inlines(&citation.suffix)?;
        let mut out = Doc::default();
        if !prefix.is_empty() {
            out = cat![prefix, space()];
        }
        out.push(citation_key(citation));
        let attached = matches!(
            citation.suffix.first(),
            Some(Inline::Str(text)) if text.starts_with([',', ';', ']', '@'])
        ) || matches!(citation.suffix.first(), None | Some(Inline::Space));
        if !attached {
            out.push(space());
        }
        out.push(suffix);
        Ok(out)
    }

    // Links, images and spans

    /// Attributes in the dialect's syntax, or `None` when it has none.
    fn link_attributes(&self, attr: &Attr) -> Option<Doc> {
        if is_empty_attr(attr) {
            Some(Doc::default())
        } else if self.on("link_attributes") || self.on("attributes") {
            Some(escape::breakable_attributes(
                attr,
                &self.options.identifier_prefix,
            ))
        } else {
            None
        }
    }

    fn link(&mut self, attr: &Attr, label: &[Inline], target: &Target) -> Result<Doc, FormatError> {
        let markua = self.variant == Variant::Markua;
        let shown = match label {
            [Inline::Str(text)] => Some(text.as_str()),
            _ => None,
        };
        let address = target.url.strip_prefix("mailto:").unwrap_or(&target.url);
        let marked_uri = attr.identifier.is_empty()
            && attr.key_values.is_empty()
            && matches!(attr.classes.as_slice(), [class] if class == "uri" || class == "email");
        let is_automatic = (is_empty_attr(attr) || marked_uri)
            && shape::is_uri(&target.url)
            && shown.is_some_and(|shown| shape::escape_uri(shown) == address);
        if self.variant == Variant::Plain {
            if is_automatic {
                return Ok(text(address));
            }
            let contents = self.inlines(label)?;
            if !(shape::is_uri(&target.url) && shown == Some(address)) {
                self.list_target(&contents, target, attr);
            }
            return Ok(contents);
        }
        if !markua && is_automatic {
            return Ok(text(&format!("<{address}>")));
        }
        if self.on_wikilinks() && attr.classes.iter().any(|class| class == "wikilink") {
            return Ok(text(&self.wikilink(label, &target.url)));
        }
        if markua {
            let contents = self.inlines(label)?;
            if !is_automatic {
                self.list_target(&contents, target, attr);
            }
            let mut attr = attr.clone();
            if !target.title.is_empty() {
                attr.key_values
                    .insert(0, ("title".into(), format!("\"{}\"", target.title)));
            }
            return Ok(cat![
                "[",
                contents,
                format!("]({})", target.url),
                escape::markua_attributes(&attr, &self.options.identifier_prefix),
            ]);
        }
        if self.options.markup.reference_links {
            let contents = self.inlines(label)?;
            return Ok(self.reference(attr, contents, target));
        }
        let Some(suffix) = self
            .link_attributes(attr)
            .or_else(|| (!self.on("raw_html")).then(Doc::default))
        else {
            let link = Inline::Link(attr.clone(), label.to_vec(), target.clone());
            return Ok(text(&html::inline(&link, self.options, self.context)?));
        };
        let contents = self.inlines(label)?;
        Ok(cat![
            "[",
            contents,
            format!("]({})", destination(target)),
            suffix,
        ])
    }

    fn on_wikilinks(&self) -> bool {
        self.on("wikilinks_title_after_pipe") || self.on("wikilinks_title_before_pipe")
    }

    fn wikilink(&self, label: &[Inline], url: &str) -> String {
        let label = shape::stringify(label);
        if label == url {
            format!("[[{url}]]")
        } else if self.on("wikilinks_title_after_pipe") {
            format!("[[{url}|{label}]]")
        } else {
            format!("[[{label}|{url}]]")
        }
    }

    /// List a link target to which the text does not refer.
    fn list_target(&mut self, contents: &Doc, target: &Target, attr: &Attr) {
        if self.options.markup.reference_links {
            self.references.label(&contents.render(None), target, attr);
        }
    }

    /// A link whose target is listed later.
    fn reference(&mut self, attr: &Attr, contents: Doc, target: &Target) -> Doc {
        let shown = contents.render(None);
        let name = self.references.label(&shown, target, attr);
        // Labels are the same in either case.
        let suffix = if name.to_lowercase() != shown.to_lowercase() {
            format!("[{name}]")
        // Formats without the extension still write shortcuts unless it is
        // turned off.
        } else if self.shortcut && self.options.has_extension("shortcut_reference_links", true) {
            String::new()
        } else {
            "[]".to_owned()
        };
        cat!["[", contents, "]", suffix]
    }

    pub(super) fn image(
        &mut self,
        attr: &Attr,
        label: &[Inline],
        target: &Target,
    ) -> Result<Doc, FormatError> {
        if self.variant == Variant::Markua {
            let contents = self.image_label(label)?;
            self.list_target(&contents, target, attr);
            let contents = contents.render(Some(self.options.columns));
            let mut attr = attr.clone();
            let mut keys = Vec::new();
            if !contents.is_empty() {
                keys.push(("alt".to_owned(), format!("\"{contents}\"")));
            }
            if !target.title.is_empty() {
                keys.push(("title".to_owned(), format!("\"{}\"", target.title)));
            }
            keys.append(&mut attr.key_values);
            attr.key_values = keys;
            let before = escape::markua_attributes(&attr, &self.options.identifier_prefix);
            return Ok(cat![cr(), before, cr(), format!("![]({})", target.url)]);
        }
        let Some(suffix) = self
            .link_attributes(attr)
            .or_else(|| (!self.on("raw_html")).then(Doc::default))
        else {
            let image = Inline::Image(attr.clone(), label.to_vec(), target.clone());
            return Ok(text(&html::inline(&image, self.options, self.context)?));
        };
        if self.variant == Variant::Plain {
            if matches!(label, [Inline::Str(shown)] if *shown == target.url) {
                return Ok("[]".into());
            }
            let contents = self.image_label(label)?;
            self.list_target(&contents, target, attr);
            return Ok(cat!["[", contents, "]"]);
        }
        if self.on_wikilinks() && attr.classes.iter().any(|class| class == "wikilink") {
            return Ok(text(&format!("!{}", self.wikilink(label, &target.url))));
        }
        let label = match label {
            [Inline::Str(shown)] if shown == &target.url => &[][..],
            _ => label,
        };
        let contents = self.image_label(label)?;
        if self.options.markup.reference_links {
            return Ok(cat!["!", self.reference(attr, contents, target)]);
        }
        Ok(cat![
            "![",
            contents,
            format!("]({})", destination(target)),
            suffix,
        ])
    }

    /// Pandoc writes the contents a first time to no purpose, so that notes in
    /// them are numbered and listed twice.
    fn underlined_as_emphasis(&mut self, inner: &[Inline]) -> Result<Doc, FormatError> {
        self.repeated_depth += 1;
        let unused = if self.repeated_depth <= MAX_REPEATED_DEPTH {
            self.inlines(inner)
        } else {
            Ok(Doc::default())
        };
        let written = self.delimited("*", inner, "*");
        self.repeated_depth -= 1;
        unused.and(written)
    }

    /// Pandoc writes the label of an image twice and keeps one, so that notes
    /// in it are numbered and listed twice.
    fn image_label(&mut self, label: &[Inline]) -> Result<Doc, FormatError> {
        let before = self.notes.len();
        self.repeated_depth += 1;
        let first = self.inlines(label);
        let again = (self.notes.len() > before && self.repeated_depth <= MAX_REPEATED_DEPTH)
            .then(|| self.inlines(label));
        self.repeated_depth -= 1;
        match again {
            Some(again) if self.variant == Variant::Markua => again,
            Some(again) => again.and(first),
            None => first,
        }
    }

    fn span(&mut self, attr: &Attr, inner: &[Inline]) -> Result<Doc, FormatError> {
        let contents = self.span_contents(attr, inner)?;
        // These parts of a bibliography entry start a line.
        let starts_line = matches!(
            attr.classes.as_slice(),
            [class] if matches!(class.as_str(), "csl-block" | "csl-left-margin" | "csl-indent")
        );
        Ok(if starts_line {
            cat![cr(), contents]
        } else {
            contents
        })
    }

    fn span_contents(&mut self, attr: &Attr, inner: &[Inline]) -> Result<Doc, FormatError> {
        if attr.classes == ["emoji"]
            && let Some((_, alias)) = attr.key_values.iter().find(|(key, _)| key == "data-emoji")
        {
            return if self.on("emoji") {
                Ok(text(&format!(":{alias}:")))
            } else {
                self.inlines(inner)
            };
        }
        if self.variant == Variant::Markua {
            let contents = self.inlines(inner)?;
            return Ok(cat![
                "`",
                contents,
                "`",
                escape::markua_attributes(attr, &self.options.identifier_prefix)
            ]);
        }
        let contents = self.inlines(inner)?;
        if is_empty_attr(attr) {
            return Ok(contents);
        }
        if self.on("mark") && attr.classes == ["mark"] && attr.key_values.is_empty() {
            return Ok(cat!["==", contents, "=="]);
        }
        if self.variant == Variant::Plain {
            return Ok(contents);
        }
        if self.on("bracketed_spans") {
            let attributes = if attr.identifier.chars().any(char::is_whitespace)
                || attr
                    .classes
                    .iter()
                    .any(|class| class.chars().any(char::is_whitespace))
            {
                text(&escape::attributes(attr, &self.options.identifier_prefix))
            } else {
                escape::breakable_attributes(attr, &self.options.identifier_prefix)
            };
            return Ok(cat!["[", contents, "]", attributes]);
        }
        if self.on("raw_html") || self.on("native_spans") {
            return Ok(cat![
                html::open_tag_doc("span", attr, false),
                contents,
                "</span>"
            ]);
        }
        Ok(contents)
    }
}

fn capitalize(inlines: &mut Vec<Inline>) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => *text = text.to_uppercase(),
            Inline::Note(blocks) => shape::edit_inline_lists(blocks, &mut capitalize),
            inline => {
                if let Some(inner) = shape::children_mut(inline) {
                    capitalize(inner);
                }
            }
        }
    }
}

fn citation_key(citation: &Citation) -> String {
    let id = &citation.id;
    let word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut following = id.chars();
    // Behind the first character, punctuation stands alone between other characters.
    let simple = following.next().is_some_and(|ch| word(ch) || ch == '*') && {
        let rest: Vec<char> = following.collect();
        rest.iter().enumerate().all(|(at, ch)| {
            word(*ch)
                || ":.#$%&-+?<>~/".contains(*ch) && rest.get(at + 1).is_some_and(|next| word(*next))
        })
    };
    let dash = if citation.mode == CitationMode::SuppressAuthor {
        "-"
    } else {
        ""
    };
    if simple {
        format!("{dash}@{id}")
    } else {
        format!("{dash}@{{{id}}}")
    }
}

fn semicolons(parts: Vec<Doc>) -> Doc {
    let mut out = Doc::default();
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            out.push("; ");
        }
        out.push(part);
    }
    out
}

fn destination(target: &Target) -> String {
    let url = if target.url.contains(is_haskell_space) {
        let url = target.url.replace('<', "\\<").replace('>', "\\>");
        format!("<{url}>")
    } else {
        target.url.clone()
    };
    if target.title.is_empty() {
        url
    } else {
        format!("{url} \"{}\"", target.title)
    }
}

fn percent_encode(source: &str) -> String {
    source
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
