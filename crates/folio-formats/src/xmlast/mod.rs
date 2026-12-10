//! Native Pandoc XML AST writer.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::{model::*, resource::ConversionContext};
#[derive(Clone)]
struct N {
    tag: String,
    attrs: Vec<(String, String)>,
    kids: Vec<N>,
    text: Option<String>,
}
impl N {
    fn n(t: &str, k: Vec<N>) -> Self {
        Self {
            tag: t.into(),
            attrs: vec![],
            kids: k,
            text: None,
        }
    }
    fn t(t: &str, s: &str) -> Self {
        Self {
            tag: t.into(),
            attrs: vec![],
            kids: vec![],
            text: Some(s.into()),
        }
    }
    fn a(mut self, k: &str, v: impl Into<String>) -> Self {
        self.attrs.push((k.into(), v.into()));
        self
    }
}
fn esc(s: &str, o: &mut String, a: bool) {
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' if a => o.push_str("&quot;"),
            '\'' if a => o.push_str("&apos;"),
            _ => o.push(c),
        }
    }
}
fn emit(n: &N, o: &mut String) {
    if n.tag.is_empty() {
        if let Some(s) = &n.text {
            esc(s, o, false)
        } else {
            for x in &n.kids {
                emit(x, o)
            }
        }
        return;
    }
    o.push('<');
    o.push_str(&n.tag);
    for (k, v) in &n.attrs {
        o.push(' ');
        o.push_str(k);
        o.push_str("=\"");
        esc(v, o, true);
        o.push('"')
    }
    if n.kids.is_empty() && n.text.as_deref().unwrap_or("").is_empty() {
        o.push_str(" />");
        return;
    }
    o.push('>');
    if let Some(s) = &n.text {
        esc(s, o, false)
    }
    for x in &n.kids {
        emit(x, o)
    }
    o.push_str("</");
    o.push_str(&n.tag);
    o.push('>')
}
fn at(mut n: N, a: &Attr) -> N {
    if !a.identifier.is_empty() {
        n.attrs.push(("id".into(), a.identifier.clone()))
    }
    if !a.classes.is_empty() {
        n.attrs.push(("class".into(), a.classes.join(" ")))
    }
    for (k, v) in &a.key_values {
        n.attrs.push((k.clone(), v.clone()))
    }
    n
}
fn is(xs: &[Inline]) -> Vec<N> {
    xs.iter()
        .map(|x| match x {
            Inline::Str(s) => {
                if s.chars().any(char::is_whitespace) {
                    N::t("Str", "").a("content", s)
                } else {
                    N::t("", s)
                }
            }
            Inline::Emph(v) => N::n("Emph", is(v)),
            Inline::Underline(v) => N::n("Underline", is(v)),
            Inline::Strong(v) => N::n("Strong", is(v)),
            Inline::Strikeout(v) => N::n("Strikeout", is(v)),
            Inline::Superscript(v) => N::n("Superscript", is(v)),
            Inline::Subscript(v) => N::n("Subscript", is(v)),
            Inline::SmallCaps(v) => N::n("SmallCaps", is(v)),
            Inline::Quoted(q, v) => N::n("Quoted", is(v)).a(
                "quote-type",
                if *q == QuoteType::SingleQuote {
                    "SingleQuote"
                } else {
                    "DoubleQuote"
                },
            ),
            Inline::Code(a, s) => at(N::t("Code", s), a),
            Inline::Space => N::t("", " "),
            Inline::SoftBreak => N::t("SoftBreak", ""),
            Inline::LineBreak => N::t("LineBreak", ""),
            Inline::Math(t, s) => N::t("Math", s).a(
                "math-type",
                if *t == MathType::InlineMath {
                    "InlineMath"
                } else {
                    "DisplayMath"
                },
            ),
            Inline::RawInline(f, s) => N::t("RawInline", s).a("format", f),
            Inline::Link(a, v, t) => {
                let mut n = at(N::n("Link", is(v)), a).a("href", &t.url);
                if !t.title.is_empty() {
                    n = n.a("title", &t.title)
                }
                n
            }
            Inline::Image(a, v, t) => {
                let mut n = at(N::n("Image", is(v)), a).a("src", &t.url);
                if !t.title.is_empty() {
                    n = n.a("title", &t.title)
                }
                n
            }
            Inline::Note(b) => N::n("Note", bs(b)),
            Inline::Span(a, v) => at(N::n("Span", is(v)), a),
            Inline::Cite(cs, v) => N::n(
                "Cite",
                vec![
                    N::n(
                        "citations",
                        cs.iter()
                            .map(|c| {
                                N::n(
                                    "Citation",
                                    vec![
                                        N::n("prefix", is(&c.prefix)),
                                        N::n("suffix", is(&c.suffix)),
                                    ],
                                )
                                .a("id", &c.id)
                                .a(
                                    "mode",
                                    match c.mode {
                                        CitationMode::AuthorInText => "AuthorInText",
                                        CitationMode::SuppressAuthor => "SuppressAuthor",
                                        CitationMode::NormalCitation => "NormalCitation",
                                    },
                                )
                                .a("note-num", c.note_number.to_string())
                                .a("hash", c.hash.to_string())
                            })
                            .collect(),
                    ),
                    N::n("", is(v)),
                ],
            ),
        })
        .collect()
}
fn sty(s: ListNumberStyle) -> &'static str {
    match s {
        ListNumberStyle::DefaultStyle => "DefaultStyle",
        ListNumberStyle::Example => "Example",
        ListNumberStyle::Decimal => "Decimal",
        ListNumberStyle::LowerRoman => "LowerRoman",
        ListNumberStyle::UpperRoman => "UpperRoman",
        ListNumberStyle::LowerAlpha => "LowerAlpha",
        ListNumberStyle::UpperAlpha => "UpperAlpha",
    }
}
fn dlim(s: ListNumberDelimiter) -> &'static str {
    match s {
        ListNumberDelimiter::DefaultDelim => "DefaultDelim",
        ListNumberDelimiter::Period => "Period",
        ListNumberDelimiter::OneParen => "OneParen",
        ListNumberDelimiter::TwoParens => "TwoParens",
    }
}
fn bs(xs: &[Block]) -> Vec<N> {
    xs.iter()
        .map(|b| match b {
            Block::Plain(x) => N::n("Plain", is(x)),
            Block::Para(x) => N::n("Para", is(x)),
            Block::LineBlock(ls) => N::n(
                "LineBlock",
                ls.iter().map(|l| N::n("line", is(l))).collect(),
            ),
            Block::CodeBlock(a, s) => at(N::t("CodeBlock", s), a),
            Block::RawBlock(f, s) => N::t("RawBlock", s).a("format", f),
            Block::BlockQuote(b) => N::n("BlockQuote", bs(b)),
            Block::OrderedList(a, it) => N::n(
                "OrderedList",
                it.iter().map(|i| N::n("item", bs(i))).collect(),
            )
            .a("start", a.start.to_string())
            .a("number-style", sty(a.style))
            .a("number-delim", dlim(a.delimiter)),
            Block::BulletList(it) => N::n(
                "BulletList",
                it.iter().map(|i| N::n("item", bs(i))).collect(),
            ),
            Block::DefinitionList(ds) => N::n(
                "DefinitionList",
                ds.iter()
                    .map(|(term, defs)| {
                        N::n(
                            "DefinitionListItem",
                            vec![
                                N::n("term", is(term)),
                                N::n(
                                    "definitions",
                                    defs.iter().map(|d| N::n("definition", bs(d))).collect(),
                                ),
                            ],
                        )
                    })
                    .collect(),
            ),
            Block::Header(l, a, x) => at(N::n("Header", is(x)), a).a("level", l.to_string()),
            Block::HorizontalRule => N::t("HorizontalRule", ""),
            Block::Div(a, b) => at(N::n("Div", bs(b)), a),
            Block::Table(_) => N::t("Table", ""),
            Block::Figure(_, _, _) => N::t("Figure", ""),
        })
        .collect()
}
fn meta(v: &MetaValue) -> N {
    match v {
        MetaValue::Map(m) => N::n(
            "MetaMap",
            m.iter()
                .map(|(k, v)| N::n("entry", vec![N::t("key", k), meta(v)]))
                .collect(),
        ),
        MetaValue::List(v) => N::n("MetaList", v.iter().map(meta).collect()),
        MetaValue::Bool(v) => N::t("MetaBool", if *v { "true" } else { "false" }),
        MetaValue::String(v) => N::t("MetaString", v),
        MetaValue::Inlines(v) => N::n("MetaInlines", is(v)),
        MetaValue::Blocks(v) => N::n("MetaBlocks", bs(v)),
    }
}
fn reject_unimplemented(nodes: &[N]) -> Result<(), FormatError> {
    for node in nodes {
        if matches!(node.tag.as_str(), "Table" | "Figure") {
            return Err(FormatError::new(
                "xml",
                format!("{} XML AST encoding is not implemented", node.tag),
            ));
        }
        reject_unimplemented(&node.kids)?;
    }
    Ok(())
}
pub struct XmlAstWriter;
impl Writer for XmlAstWriter {
    fn write(
        &self,
        d: &Document,
        o: &FormatOptions,
        _: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let block_nodes = bs(&d.blocks);
        reject_unimplemented(&block_nodes)?;
        for value in d.metadata.values() {
            reject_unimplemented(&[meta(value)])?;
        }
        let mut out = String::new();
        if o.standalone {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Pandoc api-version=\"");
            out.push_str(
                &d.api_version
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            );
            out.push_str("\">\n  <meta>");
            for (k, v) in &d.metadata {
                let mut n = N::n("entry", vec![meta(v)]);
                n.attrs.push(("key".into(), k.clone()));
                emit(&n, &mut out)
            }
            out.push_str("</meta>\n  <blocks>");
            for b in &block_nodes {
                emit(b, &mut out)
            }
            out.push_str("</blocks>\n</Pandoc>\n")
        } else {
            for b in &block_nodes {
                emit(b, &mut out)
            }
            if !d.blocks.is_empty() {
                out.push('\n');
            }
        }
        s.write_main(out.as_bytes())
            .map_err(|e| FormatError::new("xml", format!("failed writing output: {e}")))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::BufferedOutput;
    use folio_core::resource::{ResourceOptions, ResourceQuotas};
    use std::path::PathBuf;
    #[test]
    fn field_note_matches_oracle() {
        let d = crate::json::decode(include_bytes!(
            "../../tests/compat/xmlast/writer/field-note.json"
        ))
        .unwrap();
        let mut c = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let mut out = BufferedOutput::default();
        XmlAstWriter
            .write(&d, &FormatOptions::default(), &mut c, &mut out)
            .unwrap();
        assert_eq!(
            out.main,
            include_bytes!("../../tests/compat/xmlast/writer/field-note.xml")
        );
    }
}
