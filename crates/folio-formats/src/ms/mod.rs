//! A native, partial writer for the groff ms macro package.
//!
//! It emits fragment requests directly from the typed document tree. Pandoc is
//! used only by the conformance tests; no roff or PDF program is invoked here.
use crate::layout::blocks::stringify;
use crate::math::UnconvertedMath;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff};
use crate::template::{self, FragmentWriter};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

pub struct MsWriter;

impl Writer for MsWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        crate::highlight::validate_style(&options.syntax_highlighting, "ms")?;
        let unconverted_math = UnconvertedMath::default();
        let mut writer = Roff::new(options, Dialect::Ms, &unconverted_math).with_outline(context);
        // The title comes before the other metadata and the body, also where a
        // fragment does not show it: its notes decide how the next paragraph
        // starts, and the reference warns about its formulas.
        let title = template::line_field(document, "title");
        let title_text = FragmentWriter::inlines(&mut writer, &title)?;
        let recorded = unconverted_math.len();
        let mut variables = template::begin(document, options, &mut writer)?;
        if let Some(variables) = &mut variables {
            // The title is among the metadata once more.
            unconverted_math.remove_first(recorded);
            if !title.is_empty() {
                variables.insert("title", title_text);
            } else {
                variables.remove("title");
            }
            variables.define("title-meta", writer.escape(&stringify(&title)));
            let authors = template::authors(document)
                .iter()
                .map(|author| stringify(author))
                .collect::<Vec<_>>();
            variables.define("author-meta", writer.escape(&authors.join("; ")));
        }
        let (body, features) = writer.body(&document.blocks)?;
        unconverted_math.warn(context);
        if let Some(variables) = &mut variables {
            variables.define("has-inline-math", features.inline_math);
            variables.define("hyphenate", true);
            if let Some(engine) = &options.pdf_engine {
                variables.define("pdf-engine", engine.as_str());
            }
            if features.highlighting {
                let palette = crate::highlight::looks::Palette::of(&options.syntax_highlighting);
                let macros = crate::highlight::preamble::ms(&palette);
                variables.define("highlighting-macros", macros);
            }
        }
        let output = template::finish("ms", options, variables, body.into())?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("ms", format!("failed writing output: {error}")))
    }
}
