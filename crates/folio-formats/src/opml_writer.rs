//! OPML outline writer for heading-structured documents.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

pub struct OpmlWriter;

impl Writer for OpmlWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let outlines = collect_outlines(document)?;
        let mut output = String::new();
        if options.standalone {
            output.push_str(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n",
            );
            output.push_str("    <title>");
            xml_text(&meta_text(document, "title"), &mut output);
            output.push_str("</title>\n    <dateModified>");
            xml_text(&opml_date(&meta_text(document, "date")), &mut output);
            output.push_str("</dateModified>\n    <ownerName>");
            xml_text(&meta_text(document, "author"), &mut output);
            output.push_str("</ownerName>\n  </head>\n  <body>\n");
        }
        let mut depth = 0usize;
        let mut levels = Vec::new();
        for outline in &outlines {
            while levels.last().is_some_and(|level| *level >= outline.level) {
                levels.pop();
                depth -= 1;
                indent(&mut output, depth);
                output.push_str("</outline>\n");
            }
            indent(&mut output, depth);
            output.push_str("<outline text=\"");
            let mut escaped = String::new();
            opml_title(&outline.title, &mut escaped);
            xml_attribute(&escaped, &mut output);
            output.push('\"');
            if !outline.body.is_empty() {
                output.push_str(" _note=\"");
                let mut escaped = String::new();
                opml_note(&outline.body, &mut escaped);
                xml_attribute(&escaped, &mut output);
                output.push('\"');
            }
            output.push_str(">\n");
            depth += 1;
            levels.push(outline.level);
        }
        while depth > 0 {
            depth -= 1;
            levels.pop();
            indent(&mut output, depth);
            output.push_str("</outline>\n");
        }
        if options.standalone {
            output.push_str("  </body>\n</opml>\n");
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("opml", format!("failed writing output: {error}")))
    }
}

struct Outline {
    level: i64,
    title: String,
    body: String,
}

fn collect_outlines(document: &Document) -> Result<Vec<Outline>, FormatError> {
    let mut outlines: Vec<Outline> = Vec::new();
    for block in &document.blocks {
        match block {
            Block::Header(level, _, inlines) => outlines.push(Outline {
                level: (*level).max(1),
                title: inline_text(inlines),
                body: String::new(),
            }),
            Block::Plain(inlines) | Block::Para(inlines) => {
                if let Some(outline) = outlines.last_mut() {
                    if !outline.body.is_empty() {
                        outline.body.push('\n');
                    }
                    outline.body.push_str(&inline_text(inlines));
                }
            }
            _ => {}
        }
    }
    Ok(outlines)
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut output = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) => output.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::Emph(items)
            | Inline::Underline(items)
            | Inline::Strong(items)
            | Inline::Strikeout(items)
            | Inline::Superscript(items)
            | Inline::Subscript(items)
            | Inline::SmallCaps(items)
            | Inline::Quoted(_, items)
            | Inline::Cite(_, items)
            | Inline::Span(_, items) => output.push_str(&inline_text(items)),
            Inline::Code(_, text) | Inline::Math(_, text) => output.push_str(text),
            Inline::Link(_, label, _) | Inline::Image(_, label, _) => {
                output.push_str(&inline_text(label))
            }
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Note(_) => {}
        }
    }
    output
}

fn meta_text(document: &Document, key: &str) -> String {
    document
        .metadata
        .get(key)
        .map(meta_value_text)
        .unwrap_or_default()
}

fn opml_date(value: &str) -> String {
    let components: Vec<_> = value.split('-').collect();
    if components.is_empty() || components.len() > 3 {
        return value.to_owned();
    }
    let Ok(year) = components[0].parse::<i64>() else {
        return value.to_owned();
    };
    let month = components
        .get(1)
        .and_then(|part| part.parse().ok())
        .unwrap_or(1);
    let day = components
        .get(2)
        .and_then(|part| part.parse().ok())
        .unwrap_or(1);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return value.to_owned();
    }
    let leap_year =
        year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0);
    let days_in_month = [
        31,
        if leap_year { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if day > days_in_month[(month - 1) as usize] {
        return value.to_owned();
    }
    let shifted_year = year - i64::from(month <= 2);
    let era = shifted_year.div_euclid(400);
    let year_of_era = shifted_year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let weekday = (era * 146_097 + day_of_era - 719_468 + 4).rem_euclid(7) as usize;
    let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {:02} {} {} 00:00:00 UTC",
        weekdays[weekday],
        day,
        months[(month - 1) as usize],
        year
    )
}

fn meta_value_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(value) => value.clone(),
        MetaValue::Inlines(value) => inline_text(value),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::List(values) => values
            .iter()
            .map(meta_value_text)
            .collect::<Vec<_>>()
            .join(", "),
        MetaValue::Map(_) | MetaValue::Blocks(_) => String::new(),
    }
}

fn opml_title(value: &str, output: &mut String) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            other => output.push(other),
        }
    }
}

fn opml_note(value: &str, output: &mut String) {
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            other => output.push(other),
        }
    }
}

fn xml_text(value: &str, output: &mut String) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            other => output.push(other),
        }
    }
}

fn xml_attribute(value: &str, output: &mut String) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '"' => output.push_str("&quot;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            other => output.push(other),
        }
    }
}

fn indent(output: &mut String, depth: usize) {
    output.push_str(&"  ".repeat(depth));
}
