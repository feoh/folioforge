//! A native, partial writer for the groff ms macro package.
//!
//! It emits fragment requests directly from the typed document tree. Pandoc is
//! used only by the conformance tests; no roff or PDF program is invoked here.
use crate::layout::blocks::stringify;
use crate::layout::{Doc, Node, cat};
use crate::math::UnconvertedMath;
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Features, Roff};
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
        let mut variables = template::begin(document, options, &mut writer)?;
        if let Some(variables) = &mut variables {
            let title = template::line_field(document, "title");
            let recorded = unconverted_math.len();
            let title_text = FragmentWriter::inlines(&mut writer, &title)?;
            // The other metadata came with a first rendering.
            unconverted_math.truncate(recorded);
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
        } else {
            // A fragment does not show the title, but the reference warns
            // about its formulas.
            let title = template::line_field(document, "title");
            let mut unused = Roff::new(options, Dialect::Ms, &unconverted_math);
            FragmentWriter::inlines(&mut unused, &title)?;
        }
        let mut features = Features::default();
        let body = writer.render_with(&document.blocks, &mut features)?;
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
        let ending = if features.ends_in_space_line {
            // The space keeps the line end before it apart from the template's.
            cat![Node::NewLine, Node::Space]
        } else {
            Doc::default()
        };
        let output = template::finish_text("ms", options, variables, &body, ending)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("ms", format!("failed writing output: {error}")))
    }
}
