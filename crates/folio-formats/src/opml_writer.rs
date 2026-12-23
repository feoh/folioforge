//! OPML outline writer: sections become outline items, with their content as
//! Markdown notes.
use crate::html::HtmlWriter;
use crate::registry::{
    ArtifactSink, BufferedOutput, FormatError, FormatOptions, FormatRegistry, Writer,
};
use crate::xml_doc::{section_parts, sections};
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

pub struct OpmlWriter;

impl Writer for OpmlWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let registry = FormatRegistry::builtins();
        let markdown = registry
            .writer("markdown")
            .map_err(|e| error(e.to_string()))?;
        let mut outlines = Outlines {
            markdown,
            output: String::new(),
            context,
        };
        let content = sections(&document.blocks).map_err(error)?;
        for block in &content {
            outlines.section(block, 0)?;
        }
        let body = outlines.output;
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
            output.push_str(&body);
            output.push_str("  </body>\n</opml>\n");
        } else if body.is_empty() {
            output.push('\n');
        } else {
            output = body;
        }
        sink.write_main(output.as_bytes())
            .map_err(|e| error(format!("failed writing output: {e}")))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("opml", message)
}

struct Outlines<'a> {
    output: String,
    context: &'a mut ConversionContext,
    markdown: &'a dyn Writer,
}

impl Outlines<'_> {
    /// One outline item. Its note holds the blocks before its first
    /// subsection; blocks that belong to no section are left out.
    fn section(&mut self, block: &Block, depth: usize) -> Result<(), FormatError> {
        let Some((_, _, _, title, content)) = section_parts(block) else {
            return Ok(());
        };
        let end = content
            .iter()
            .position(|block| section_parts(block).is_some())
            .unwrap_or(content.len());
        let (text, subsections) = content.split_at(end);
        indent(&mut self.output, depth);
        self.output.push_str("<outline text=\"");
        let title = self.render(
            &HtmlWriter::new("html5"),
            vec![Block::Plain(title.to_vec())],
        )?;
        attribute(&title, &mut self.output);
        if !text.is_empty() {
            self.output.push_str("\" _note=\"");
            let note = self.render(self.markdown, text.to_vec())?;
            attribute(&note, &mut self.output);
        }
        self.output.push_str("\">\n");
        for block in subsections {
            self.section(block, depth + 1)?;
        }
        indent(&mut self.output, depth);
        self.output.push_str("</outline>\n");
        Ok(())
    }

    fn render(&mut self, writer: &dyn Writer, blocks: Vec<Block>) -> Result<String, FormatError> {
        let document = Document {
            api_version: vec![1, 23, 1, 2],
            blocks,
            ..Document::empty()
        };
        let mut output = BufferedOutput::default();
        writer.write(
            &document,
            &FormatOptions::default(),
            self.context,
            &mut output,
        )?;
        let text = String::from_utf8(output.main).map_err(|e| error(e.to_string()))?;
        Ok(text.trim_end().to_owned())
    }
}

/// An attribute value on one line of output.
fn attribute(value: &str, output: &mut String) {
    output.push_str(&crate::xml_doc::escape(value).replace('\n', "&#10;"));
}

fn inline_text(inlines: &[Inline]) -> String {
    crate::xml_doc::text_of(inlines)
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

fn indent(output: &mut String, depth: usize) {
    output.push_str(&"  ".repeat(depth));
}
