//! OPML outline writer: sections become outline items, with their content as
//! Markdown notes.
use crate::html::{HtmlWriter, page::date_of};
use crate::layout::{Doc, text};
use crate::registry::{ArtifactSink, BufferedOutput, FormatError, FormatOptions, Writer};
use crate::template::{self, FragmentWriter};
use crate::xml_doc::{section_parts, sections, shallowest_heading};
use folio_core::model::{Block, Document, Inline};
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
        // Everything but the outline is laid out on its own.
        let inner = FormatOptions {
            wrap: options.wrap,
            columns: options.columns,
            ..FormatOptions::default()
        };
        let mut outlines = Outlines {
            output: String::new(),
            heading_shift: 1_i64.saturating_sub(shallowest_heading(&document.blocks)),
            options: &inner,
            context,
        };
        let variables = if template::is_wanted(options) {
            let mut metadata = template::metadata_context(document, options, &mut outlines)?;
            let date = document.metadata.get("date").and_then(date_of);
            metadata.insert("date", date.as_deref().map(opml_date).unwrap_or_default());
            Some(template::with_user_variables(metadata, options)?)
        } else {
            None
        };
        let content = sections(&document.blocks).map_err(error)?;
        for block in &content {
            outlines.section(block, 0)?;
        }
        let mut output = outlines.output;
        if let Some(variables) = variables {
            output = template::fill(
                "opml",
                options,
                variables,
                text(output.strip_suffix('\n').unwrap_or(&output)),
            )?;
        } else if output.is_empty() {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|e| error(format!("failed writing output: {e}")))
    }
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("opml", message)
}

/// Move the headings of sections and divisions, but not those in other blocks.
fn shift_div_headings(blocks: &mut [Block], shift: i64) {
    for block in blocks {
        match block {
            Block::Header(level, _, _) => *level = level.saturating_add(shift),
            Block::Div(_, nested) => shift_div_headings(nested, shift),
            _ => {}
        }
    }
}

struct Outlines<'a> {
    output: String,
    options: &'a FormatOptions,
    /// Makes the shallowest heading of the document a first-level one.
    heading_shift: i64,
    context: &'a mut ConversionContext,
}

impl FragmentWriter for Outlines<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let source = self.markdown(&[Block::Plain(inlines.to_vec())])?;
        Ok(text(source.trim_end()))
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        // The template drops the line end of the last line, but no other.
        let source = crate::md::writer::fragment_with_line_ends(
            "markdown",
            blocks,
            self.options,
            self.context,
        )?;
        Ok(text(&source))
    }
}

impl Outlines<'_> {
    fn markdown(&mut self, blocks: &[Block]) -> Result<String, FormatError> {
        self.render_markdown(blocks)
    }

    fn note_markdown(&mut self, blocks: &[Block]) -> Result<String, FormatError> {
        let mut blocks = blocks.to_vec();
        shift_div_headings(&mut blocks, self.heading_shift);
        self.render_markdown(&blocks)
    }

    fn render_markdown(&mut self, blocks: &[Block]) -> Result<String, FormatError> {
        crate::md::writer::fragment("markdown", blocks, self.options, self.context)
    }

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
        let title = self.title(title)?;
        attribute(&title, &mut self.output);
        if !text.is_empty() {
            self.output.push_str("\" _note=\"");
            // A bibliography at the end comes back from the citations.
            let text = match text.split_last() {
                Some((Block::Div(attr, _), before)) if attr.identifier == "refs" => before,
                _ => text,
            };
            let note = self.note_markdown(text)?;
            attribute(note.trim_end(), &mut self.output);
        }
        self.output.push_str("\">\n");
        for block in subsections {
            self.section(block, depth + 1)?;
        }
        indent(&mut self.output, depth);
        self.output.push_str("</outline>\n");
        Ok(())
    }

    fn title(&mut self, inlines: &[Inline]) -> Result<String, FormatError> {
        let document = Document {
            blocks: vec![Block::Plain(inlines.to_vec())],
            ..Document::empty()
        };
        let mut output = BufferedOutput::default();
        HtmlWriter::new("html5").write(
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

/// A complete date in the form of an email.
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

fn indent(output: &mut String, depth: usize) {
    output.push_str(&"  ".repeat(depth));
}
