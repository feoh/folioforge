//! A native writer for the man output format.

use crate::math::UnconvertedMath;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff};
use crate::template::{self, FragmentWriter, TemplateContext};
use folio_core::model::{Block, Document};
use folio_core::resource::ConversionContext;

pub struct ManWriter;

impl Writer for ManWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let unconverted_math = UnconvertedMath::default();
        let mut writer = Roff::new(options, Dialect::Man, &unconverted_math);
        let title = template::line_field(document, "title");
        let title = FragmentWriter::inlines(&mut writer, &title)?;
        // The title starts a line of its own before the template takes it.
        let title = crate::layout::text(&title.render(None));
        let template_wanted = template::is_wanted(options);
        let mut variables = None;
        if template_wanted {
            // The title comes first, also with its notes, and what it gives is
            // not part of `meta-json`.
            let mut others = Document {
                metadata: document.metadata.clone(),
                ..Document::empty()
            };
            let had_title = others.metadata.remove("title").is_some();
            let mut metadata = template::metadata_context(&others, options, &mut writer)?;
            let mut fields = TemplateContext::new();
            if metadata.remove("title").is_some() || had_title {
                fields.insert("title", title);
            }
            split_title(&mut fields);
            let mut metadata = template::with_user_variables(metadata, options)?;
            for (name, value) in fields.fields() {
                metadata.define(name, value.clone());
            }
            metadata.define(
                "has-tables",
                writer.has_tables() || has_tables(&document.blocks),
            );
            variables = Some(metadata);
        }
        let body = writer.render(&document.blocks)?;
        unconverted_math.warn(context);
        let output = template::finish_text("man", options, variables, &body, Default::default())?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("man", format!("failed writing output: {error}")))
    }
}

/// Take a title such as `name(1) footer | header` apart.
fn split_title(metadata: &mut TemplateContext) {
    let Some(title) = metadata.text("title") else {
        return;
    };
    let title = title.render(None);
    let (command, rest) = title.split_once(' ').unwrap_or((title.as_str(), ""));
    let Some((name, section)) = command
        .strip_suffix(')')
        .and_then(|command| command.rsplit_once('('))
    else {
        return;
    };
    let mut parts = rest.split('|');
    let footer = parts.next().unwrap_or_default().trim().to_owned();
    let header = parts.collect::<String>().trim().to_owned();
    let fields = [
        ("section", section),
        ("footer", &footer),
        ("header", &header),
    ];
    for (field, text) in fields {
        if !text.is_empty() {
            metadata.insert(field, text);
        }
    }
    let name = name.to_owned();
    metadata.insert("title", name);
}

fn has_tables(blocks: &[Block]) -> bool {
    let mut found = false;
    crate::xml_doc::walk_blocks(
        blocks,
        &mut |block| found |= matches!(block, Block::Table(_)),
        &mut |_| {},
    );
    found
}
