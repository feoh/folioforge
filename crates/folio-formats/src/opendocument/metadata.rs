//! Document properties (`meta.xml`).
use super::content::{escape, split_language};
use folio_core::model::*;
use std::time::{SystemTime, UNIX_EPOCH};

const GENERATOR: &str = "Pandoc/3.14";

fn inline_text(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                out.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ('‘', '’'),
                    QuoteType::DoubleQuote => ('“', '”'),
                };
                out.push(open);
                inline_text(children, out);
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
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => inline_text(children, out),
            Inline::RawInline(..) | Inline::Note(_) => {}
        }
    }
}

fn block_text(block: &Block, out: &mut String) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
            inline_text(inlines, out);
        }
        Block::LineBlock(lines) => lines.iter().for_each(|line| inline_text(line, out)),
        Block::CodeBlock(_, text) => out.push_str(text),
        Block::BlockQuote(blocks) | Block::Div(_, blocks) | Block::Figure(_, _, blocks) => {
            blocks.iter().for_each(|block| block_text(block, out));
        }
        Block::OrderedList(_, items) | Block::BulletList(items) => {
            items
                .iter()
                .flatten()
                .for_each(|block| block_text(block, out));
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                inline_text(term, out);
                definitions
                    .iter()
                    .flatten()
                    .for_each(|block| block_text(block, out));
            }
        }
        Block::RawBlock(..) | Block::HorizontalRule | Block::Table(_) => {}
    }
}

fn plain(value: &MetaValue) -> String {
    let mut text = String::new();
    match value {
        MetaValue::String(value) => text.push_str(value),
        MetaValue::Bool(true) => text.push_str("True"),
        MetaValue::Bool(false) => text.push_str("False"),
        MetaValue::Inlines(inlines) => inline_text(inlines, &mut text),
        MetaValue::Blocks(blocks) => blocks.iter().for_each(|block| block_text(block, &mut text)),
        MetaValue::List(_) | MetaValue::Map(_) => {}
    }
    text
}

fn plain_list(value: Option<&MetaValue>) -> Vec<String> {
    match value {
        Some(MetaValue::List(values)) => values.iter().map(plain).collect(),
        Some(value @ (MetaValue::Inlines(_) | MetaValue::String(_) | MetaValue::Blocks(_))) => {
            vec![plain(value)]
        }
        _ => Vec::new(),
    }
}

/// The language and country the document declares, if they are valid.
pub(super) fn language(document: &Document) -> Option<(String, Option<String>)> {
    document
        .metadata
        .get("lang")
        .and_then(|value| split_language(&plain(value)))
}

/// The `office:meta` element, two spaces deep.
pub(super) fn office_meta(document: &Document) -> String {
    let field = |name: &str| document.metadata.get(name).map(plain).unwrap_or_default();
    let timestamp = utc_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    );
    let description = match document.metadata.get("description") {
        Some(MetaValue::Blocks(blocks)) => blocks
            .iter()
            .map(|block| {
                let mut text = String::new();
                block_text(block, &mut text);
                text
            })
            .collect::<Vec<_>>()
            .join("\n    "),
        _ => field("description"),
    };
    let keywords = match document.metadata.get("keywords") {
        Some(MetaValue::List(values)) => values
            .iter()
            .map(|value| match value {
                MetaValue::String(_) => String::new(),
                value => plain(value),
            })
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let authors = plain_list(document.metadata.get("author")).join("; ");
    let mut lines = vec![
        format!("<meta:generator>{GENERATOR}</meta:generator>"),
        format!("<dc:title>{}</dc:title>", escape(&field("title"))),
        format!("<dc:description>{}</dc:description>", escape(&description)),
        format!("<dc:subject>{}</dc:subject>", escape(&field("subject"))),
        format!("<meta:keyword>{}</meta:keyword>", escape(&keywords)),
    ];
    if let Some((language, country)) = language(document) {
        let tag = country.map_or(language.clone(), |country| format!("{language}-{country}"));
        lines.push(format!("<dc:language>{}</dc:language>", escape(&tag)));
    }
    lines.extend([
        format!(
            "<meta:initial-creator>{}</meta:initial-creator>",
            escape(&authors)
        ),
        format!("<dc:creator>{}</dc:creator>", escape(&authors)),
        format!("<meta:creation-date>{timestamp}</meta:creation-date>"),
        format!("<dc:date>{timestamp}</dc:date>"),
    ]);
    for (name, value) in &document.metadata {
        if matches!(
            name.as_str(),
            "title" | "description" | "subject" | "keywords" | "lang" | "author"
        ) {
            continue;
        }
        lines.push(format!(
            "<meta:user-defined meta:name=\"{}\" meta:value-type=\"string\">{}</meta:user-defined>",
            escape(name),
            escape(&plain(value))
        ));
    }
    let mut meta = String::from("<office:meta>\n");
    for line in lines {
        meta.push_str("    ");
        meta.push_str(&line);
        meta.push('\n');
    }
    meta.push_str("  </office:meta>");
    meta
}

pub(super) fn document_meta(document: &Document) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:ooo=\"http://openoffice.org/2004/office\" xmlns:grddl=\"http://www.w3.org/2003/g/data-view#\" office:version=\"1.3\">\n  {}\n</office:document-meta>",
        office_meta(document)
    )
}

pub(crate) fn utc_timestamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let seconds_of_day = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds_of_day / 3_600,
        seconds_of_day % 3_600 / 60,
        seconds_of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::utc_timestamp;

    #[test]
    fn timestamps_are_utc_iso8601_seconds() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_798_761_599), "2026-12-31T23:59:59Z");
    }
}
