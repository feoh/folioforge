//! Recognize a small, closed formula grammar. This is not a TeX sanitizer.
//!
//! The caller checks the source the LaTeX writer will emit, under the standard
//! LaTeX math catcodes. No token may end the surrounding math, introduce a
//! comment or an active character escape, or scan arguments outside the
//! formula. The only control sequences are math symbols and fixed-arity math
//! macros whose arguments are complete, recursively checked groups. The
//! executable, command-line options, templates and includes remain trusted.

use crate::registry::FormatOptions;
use folio_core::model::{Attr, Block, Document, Inline, MetaValue};

const MAX_GROUP_DEPTH: u8 = 32;

/// Only use formulas with the reviewed bundled preamble. In particular, do
/// not interpret a document-supplied class, font/package name, language or
/// backend setting as template configuration. Prose fields may not contain
/// executable intermediates or even otherwise accepted formulas.
pub(super) fn reviewed_configuration(document: &Document, options: &FormatOptions) -> bool {
    let template = &options.template;
    if template.template.is_some()
        || template.data_dir.is_some()
        || std::env::var_os("PANDOC_DATA_DIRS").is_some_and(|dirs| !dirs.is_empty())
        || !template.in_header.is_empty()
        || !template.before_body.is_empty()
        || !template.after_body.is_empty()
        || template.language.is_some()
        || options.cite_method.is_some()
        || !template.variables.fields().keys().all(|name| {
            matches!(
                name.as_str(),
                "sourcefile" | "outputfile" | "curdir" | "pandoc-version" | "title-prefix"
            )
        })
        || !document
            .metadata
            .iter()
            .chain(template.metadata.iter().map(|(key, value)| (key, value)))
            .all(|(name, value)| prose_field(name, value))
    {
        return false;
    }
    // A lang attribute in the body can load Babel just like a template
    // variable. Keep local language switches out of this first subset.
    let changed_language = std::cell::Cell::new(false);
    let check_language = |attr: &Attr| {
        if attr.key_values.iter().any(|(name, _)| name == "lang") {
            changed_language.set(true);
        }
    };
    crate::xml_doc::walk_blocks(
        &document.blocks,
        &mut |block| {
            if let Block::Div(attr, _) | Block::Header(_, attr, _) = block {
                check_language(attr);
            }
        },
        &mut |inline| {
            if let Inline::Span(attr, _) = inline {
                check_language(attr);
            }
        },
    );
    !changed_language.get()
}

/// Whether a field is one whose text the template prints, and nothing else.
pub(super) fn prose_field(name: &str, value: &MetaValue) -> bool {
    if name == "lang" {
        // Babel makes no character active for these.
        return match value {
            MetaValue::String(language) => is_english(language),
            MetaValue::Inlines(inlines) => {
                matches!(inlines.as_slice(), [Inline::Str(language)] if is_english(language))
            }
            _ => false,
        };
    }
    matches!(
        name,
        "title"
            | "subtitle"
            | "author"
            | "date"
            | "abstract"
            | "keywords"
            | "description"
            | "subject"
    ) && plain_prose(value)
}

fn is_english(language: &str) -> bool {
    matches!(language, "en" | "en-GB" | "en-US")
}

fn text(inlines: &[Inline]) -> bool {
    inlines.iter().all(|inline| match inline {
        Inline::Str(_) | Inline::Space | Inline::SoftBreak | Inline::LineBreak => true,
        Inline::Emph(content)
        | Inline::Strong(content)
        | Inline::Superscript(content)
        | Inline::Subscript(content)
        | Inline::SmallCaps(content)
        | Inline::Quoted(_, content) => text(content),
        _ => false,
    })
}

fn plain_prose(value: &MetaValue) -> bool {
    match value {
        MetaValue::String(_) => true,
        MetaValue::Inlines(inlines) => text(inlines),
        MetaValue::List(values) => values.iter().all(plain_prose),
        MetaValue::Blocks(blocks) => blocks.iter().all(|block| match block {
            Block::Plain(inlines) | Block::Para(inlines) => text(inlines),
            _ => false,
        }),
        MetaValue::Bool(_) | MetaValue::Map(_) => false,
    }
}

pub(super) fn supported(source: &str) -> bool {
    let mut input = source.as_bytes();
    formula(&mut input, false, 0)
}

fn formula(input: &mut &[u8], in_group: bool, depth: u8) -> bool {
    while let Some((&token, rest)) = input.split_first() {
        *input = rest;
        match token {
            b'}' => return in_group,
            b'{' if depth < MAX_GROUP_DEPTH => {
                if !formula(input, true, depth + 1) {
                    return false;
                }
            }
            b'^' | b'_' => {
                skip_spaces(input);
                match input.split_first() {
                    Some((b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z', rest)) => *input = rest,
                    _ if group(input, depth) => {}
                    _ => return false,
                }
            }
            b'\\' if command(input, depth) => {}
            b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
            | b' '
            | b'+'
            | b'-'
            | b'='
            | b'*'
            | b'/'
            | b'('
            | b')'
            | b','
            | b'.'
            | b'<'
            | b'>' => {}
            _ => return false,
        }
    }
    !in_group
}

fn skip_spaces(input: &mut &[u8]) {
    while let Some(rest) = input.strip_prefix(b" ") {
        *input = rest;
    }
}

fn group(input: &mut &[u8], depth: u8) -> bool {
    skip_spaces(input);
    if depth == MAX_GROUP_DEPTH {
        return false;
    }
    let Some(rest) = input.strip_prefix(b"{") else {
        return false;
    };
    *input = rest;
    formula(input, true, depth + 1)
}

fn command(input: &mut &[u8], depth: u8) -> bool {
    let end = input
        .iter()
        .position(|byte| !byte.is_ascii_alphabetic())
        .unwrap_or(input.len());
    let (name, rest) = input.split_at(end);
    *input = rest;
    match name {
        b"frac" => group(input, depth) && group(input, depth),
        b"sqrt" | b"mathrm" | b"mathbf" | b"mathit" | b"mathcal" | b"overline" => {
            group(input, depth)
        }
        b"alpha" | b"beta" | b"gamma" | b"delta" | b"epsilon" | b"theta" | b"lambda" | b"mu"
        | b"pi" | b"rho" | b"sigma" | b"phi" | b"psi" | b"omega" | b"Gamma" | b"Delta"
        | b"Theta" | b"Lambda" | b"Pi" | b"Sigma" | b"Phi" | b"Psi" | b"Omega" | b"sin"
        | b"cos" | b"tan" | b"log" | b"ln" | b"exp" | b"lim" | b"sum" | b"prod" | b"int"
        | b"infty" | b"partial" | b"nabla" | b"times" | b"cdot" | b"pm" | b"div" | b"leq"
        | b"geq" | b"neq" | b"approx" | b"to" | b"in" | b"notin" | b"cup" | b"cap" => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::supported;

    #[test]
    fn recognizes_basic_formulae() {
        for source in [
            "d = n / a",
            r"\frac{14}{0.25} = 56",
            r"\sum_{i=1}^{n} x_i^2",
            r"\sqrt {\alpha^2 + \frac{\beta}{2}}",
            r"\mathbf{A} \times \mathbf{B}",
        ] {
            assert!(supported(source), "{source:?}");
        }
    }

    #[test]
    fn declines_constructs_outside_the_grammar() {
        for source in [
            r"\unknown{x}",
            r"\input{private-file}",
            r"\sqrt[3]{8}",
            r"\frac{1}",
            r"\frac12",
            r"\alphaFoo",
            r"x^\alpha",
            "{x",
            "x}",
            "x_",
            "x^^2",
            "x $ y",
            "x % note",
            "x & y",
            "[x]",
            "x\n\ny",
            "café",
        ] {
            assert!(!supported(source), "{source:?}");
        }
        let nested = format!("{}x{}", "{".repeat(33), "}".repeat(33));
        assert!(!supported(&nested));
    }
}
