//! Strings that the writer of an intermediate copies as they are, as Pandoc
//! does. In a text file that is harmless, but an engine would execute them, so
//! the PDF route refuses, drops or rewrites what is more than plain data. The
//! writers themselves stay as they are.
//!
//! Raw nodes made here hold only fixed commands and escaped text.

use super::{EngineRoute, Intermediate};
use crate::layout::blocks::stringify;
use crate::registry::{FormatError, FormatOptions, SyntaxHighlighting};
use crate::template;
use folio_core::model::{Attr, Block, Caption, DiagnosticCode, Document, Inline, MetaValue, Row};
use folio_core::resource::ConversionContext;

/// Prose fields whose blocks are not the argument of a command.
const BODY_FIELDS: &[&str] = &[
    "abstract",
    "body",
    "header-includes",
    "include-after",
    "include-before",
];

/// What a default template names and does not print as text stands among
/// commands. A test compares these lists with the templates.
const LATEX_SETTINGS: &[&str] = &[
    "CJKmainfont",
    "CJKmonofont",
    "CJKoptions",
    "CJKsansfont",
    "babel-lang",
    "babel-otherlangs",
    "babelfonts",
    "babeloptions",
    "beamer",
    "beamerarticle",
    "biblatex",
    "biblatexoptions",
    "biblio-style",
    "bibliography",
    "block-headings",
    "boxlinks",
    "cancel",
    "citecolor",
    "classoption",
    "colorlinks",
    "csl-refs",
    "csquotes",
    "csquotesoptions",
    "deferred-notes",
    "dir",
    "documentclass",
    "filecolor",
    "fontenc",
    "fontfamilies",
    "fontfamily",
    "fontfamilyoptions",
    "fontsize",
    "geometry",
    "graphics",
    "has-chapters",
    "has-frontmatter",
    "highlighting-macros",
    "hyperrefoptions",
    "indent",
    "lang",
    "lhs",
    "linestretch",
    "linkcolor",
    "links-as-notes",
    "listings",
    "lof",
    "lot",
    "luatexjafontspecoptions",
    "luatexjapresetoptions",
    "mainfont",
    "mainfontfallback",
    "mainfontoptions",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "mathfont",
    "mathfontoptions",
    "mathspec",
    "microtypeoptions",
    "monofont",
    "monofontfallback",
    "monofontoptions",
    "multirow",
    "natbib",
    "natbiboptions",
    "nocite-ids",
    "numbersections",
    "pagestyle",
    "papersize",
    "pdf-trailer-id",
    "pdfstandard",
    "sansfont",
    "sansfontfallback",
    "sansfontoptions",
    "secnumdepth",
    "shorthands",
    "strikeout",
    "subfigure",
    "svg",
    "tables",
    "toc",
    "toc-depth",
    "toccolor",
    "urlcolor",
    "urlstyle",
    "verbatim-in-note",
    "zero-width-non-joiner",
];

/// What only the template for slides names.
const BEAMER_SETTINGS: &[&str] = &[
    "aspectratio",
    "background-image",
    "beameroption",
    "colortheme",
    "colorthemeoptions",
    "fonttheme",
    "fontthemeoptions",
    "handout",
    "innertheme",
    "innerthemeoptions",
    "logo",
    "logooptions",
    "navigation",
    "outertheme",
    "outerthemeoptions",
    "section-titles",
    "theme",
    "themeoptions",
    "titlegraphic",
    "titlegraphicoptions",
];

const CONTEXT_SETTINGS: &[&str] = &[
    "context-dir",
    "context-lang",
    "csl-hanging-indent",
    "csl-refs",
    "curdir",
    "emphasis-commands",
    "fontsize",
    "highlighting-commands",
    "includesource",
    "indenting",
    "interlinespace",
    "layout",
    "linkcolor",
    "linkcontrastcolor",
    "linkstyle",
    "lof",
    "lot",
    "mainfont",
    "mainfontfallback",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "mathfont",
    "monofont",
    "monofontfallback",
    "number-sections",
    "pagenumbering",
    "papersize",
    "pdfa",
    "pdfaiccprofile",
    "pdfaintent",
    "sansfont",
    "sansfontfallback",
    "sourcefile",
    "tagging",
    "toc",
    "urlstyle",
    "whitespace",
];

const MS_SETTINGS: &[&str] = &[
    "adjusting",
    "fontfamily",
    "has-inline-math",
    "highlighting-macros",
    "hyphenate",
    "indent",
    "lineheight",
    "pandoc-version",
    "papersize",
    "pdf-engine",
    "pointsize",
    "toc",
];

const TYPST_SETTINGS: &[&str] = &[
    "bibliography",
    "bibliographystyle",
    "citations",
    "citecolor",
    "codefont",
    "columns",
    "csl",
    "csl-entry-spacing",
    "csl-hanging-indent",
    "csl-settings",
    "figure-caption-position",
    "filecolor",
    "fontsize",
    "full-bibliography",
    "highlighting-definitions",
    "lang",
    "linestretch",
    "linkcolor",
    "mainfont",
    "margin",
    "mathfont",
    "nocite-ids",
    "page-numbering",
    "papersize",
    "region",
    "section-numbering",
    "smart",
    "table-caption-position",
    "template",
    "toc",
    "toc-depth",
];

fn is_setting_name(intermediate: Intermediate, name: &str) -> bool {
    settings(intermediate).contains(&name)
        || intermediate == Intermediate::Beamer && BEAMER_SETTINGS.contains(&name)
}

fn settings(intermediate: Intermediate) -> &'static [&'static str] {
    match intermediate {
        Intermediate::Latex | Intermediate::Beamer => LATEX_SETTINGS,
        Intermediate::Context => CONTEXT_SETTINGS,
        Intermediate::Ms => MS_SETTINGS,
        Intermediate::Typst => TYPST_SETTINGS,
        // Text and attributes are escaped, and `untrusted` checks the styles.
        Intermediate::Html => &[],
    }
}

/// Fields in attributes of the HTML template.
const HTML_ATTRIBUTE_FIELDS: &[&str] = &[
    "author-meta",
    "date-meta",
    "description-meta",
    "dir",
    "idprefix",
    "keywords",
    "lang",
    "pandoc-version",
];

/// Options of a listing that neither run code nor name a file.
const LISTING_OPTIONS: &[&str] = &[
    "aboveskip",
    "belowskip",
    "breakatwhitespace",
    "breaklines",
    "caption",
    "captionpos",
    "columns",
    "firstline",
    "firstnumber",
    "float",
    "frame",
    "gobble",
    "keepspaces",
    "lastline",
    "name",
    "numbers",
    "numbersep",
    "showspaces",
    "showstringspaces",
    "showtabs",
    "startFrom",
    "stepnumber",
    "tabsize",
    "title",
    "xleftmargin",
    "xrightmargin",
];

/// The document with nothing left that the writer would copy into a place
/// where the engine takes it for a command.
pub(super) fn guarded(
    document: &Document,
    options: &FormatOptions,
    route: EngineRoute,
    context: &mut ConversionContext,
) -> Result<Document, FormatError> {
    let mut document = document.clone();
    if route.intermediate.is_latex() {
        // The writer sets this when a note has code, which is not verbatim
        // without it.
        document.metadata.remove(VERBATIM_IN_NOTE);
    }
    let mut guard = Guard {
        options,
        route,
        has_verbatim_notes: has_verbatim_notes(options),
        in_argument: false,
        in_plain_note: false,
        has_inline_math: false,
        dropped: 0,
    };
    if route.intermediate == Intermediate::Ms {
        guard.has_inline_math = has_inline_math(&document);
        if route.engine == "pdfroff" {
            check_postscript_text(&document)?;
        }
    }
    for (name, value) in &mut document.metadata {
        let is_trusted = options
            .template
            .metadata
            .iter()
            .any(|(field, _)| field == name);
        if is_setting_name(route.intermediate, name) {
            if !is_trusted && !guard.is_setting(name, value) {
                return Err(refused(&format!("metadata field {name:?}")));
            }
            continue;
        }
        if is_quoted_field(route.intermediate, name) {
            markup_as_text(value);
            if route.intermediate == Intermediate::Html {
                quotation_marks_as_references(value);
            }
        }
        guard.in_argument = guard.is(Intermediate::Beamer) || !BODY_FIELDS.contains(&name.as_str());
        guard.metadata(value)?;
        if route.intermediate == Intermediate::Typst && name == "nocite" {
            check_uncited(value)?;
        }
    }
    // A frame reads its content as an argument unless it is marked as fragile,
    // a fragile one ends at the first line that looks like its end, and notes
    // are arguments in either.
    guard.in_argument = guard.is(Intermediate::Beamer);
    guard.blocks(&mut document.blocks)?;
    if guard.dropped > 0 {
        context.warn(
            DiagnosticCode::ResourceDenied,
            format!(
                "left out {} attribute(s), which the PDF engine could take for commands",
                guard.dropped
            ),
            None,
        );
    }
    Ok(document)
}

/// The setting that keeps code in notes verbatim.
const VERBATIM_IN_NOTE: &str = "verbatim-in-note";

/// Whether the template surely lets notes have verbatim text. That of the user
/// may lack the command, and the user can switch it off.
fn has_verbatim_notes(options: &FormatOptions) -> bool {
    let settings = &options.template;
    settings.template.is_none()
        && settings.data_dir.is_none()
        && settings.variables.value(VERBATIM_IN_NOTE).is_none()
        && settings
            .metadata
            .iter()
            .all(|(name, _)| name != VERBATIM_IN_NOTE)
        // The listings package does not support its environment in a note,
        // unlike the one of fancyvrb.
        && options.syntax_highlighting != SyntaxHighlighting::Idiomatic
}

fn refused(what: &str) -> FormatError {
    FormatError::new(
        "pdf",
        format!("{what} is unsupported because the PDF engine could take it for commands"),
    )
}

struct Guard<'a> {
    options: &'a FormatOptions,
    route: EngineRoute,
    /// Inside the argument of a command, where verbatim text is not verbatim.
    in_argument: bool,
    /// Inside a note that cannot have verbatim text, highlighted or not.
    in_plain_note: bool,
    has_verbatim_notes: bool,
    has_inline_math: bool,
    dropped: usize,
}

impl Guard<'_> {
    fn is(&self, intermediate: Intermediate) -> bool {
        self.route.intermediate == intermediate
    }

    fn is_latex(&self) -> bool {
        self.route.intermediate.is_latex()
    }

    fn is_setting(&self, name: &str, value: &MetaValue) -> bool {
        if matches!(name, "sourcefile" | "curdir") && self.is(Intermediate::Context) {
            // The template attaches this file.
            return false;
        }
        let is_path = matches!(name, "bibliography" | "bibliographystyle");
        let is_plain = |text: &str| {
            text.chars().all(|ch| {
                ch.is_alphanumeric()
                    || " .,+-*_".contains(ch)
                    || match self.route.intermediate {
                        Intermediate::Typst => ch == '%',
                        _ => "=:@!()".contains(ch),
                    }
                    || is_path && "/:@~".contains(ch)
            }) && !(is_path && self.runs_bibliography_tools() && is_outside_path(text))
        };
        match value {
            MetaValue::Bool(_) => true,
            MetaValue::List(values) => values.iter().all(|value| self.is_setting(name, value)),
            MetaValue::Map(values) => values
                .iter()
                .all(|(key, value)| is_plain(key) && self.is_setting(name, value)),
            MetaValue::String(text) => is_plain(text),
            MetaValue::Inlines(content) => plain_text(content).is_some_and(|text| is_plain(&text)),
            MetaValue::Blocks(blocks) => match blocks.as_slice() {
                [] => true,
                [Block::Plain(content) | Block::Para(content)] => {
                    plain_text(content).is_some_and(|text| is_plain(&text))
                }
                _ => false,
            },
        }
    }

    /// These engines read the bibliography themselves.
    fn runs_bibliography_tools(&self) -> bool {
        matches!(self.route.engine, "latexmk" | "tectonic")
    }

    fn metadata(&mut self, value: &mut MetaValue) -> Result<(), FormatError> {
        if let MetaValue::String(text) = value
            && matches!(
                self.route.intermediate,
                Intermediate::Context | Intermediate::Typst
            )
        {
            // The template splits the text in the same way.
            *value = MetaValue::Inlines(template::words(text));
        }
        match value {
            MetaValue::Map(values) => values
                .values_mut()
                .try_for_each(|value| self.metadata(value)),
            MetaValue::List(values) => values.iter_mut().try_for_each(|value| self.metadata(value)),
            MetaValue::Inlines(content) => self.inlines(content),
            MetaValue::Blocks(content) => self.blocks(content),
            MetaValue::Bool(_) | MetaValue::String(_) => Ok(()),
        }
    }

    fn argument(
        &mut self,
        is_argument: bool,
        visit: impl FnOnce(&mut Self) -> Result<(), FormatError>,
    ) -> Result<(), FormatError> {
        let outer = self.in_argument;
        self.in_argument |= is_argument;
        let result = visit(self);
        self.in_argument = outer;
        result
    }

    fn blocks(&mut self, blocks: &mut [Block]) -> Result<(), FormatError> {
        blocks.iter_mut().try_for_each(|block| self.block(block))
    }

    fn items(&mut self, items: &mut [Vec<Block>]) -> Result<(), FormatError> {
        items.iter_mut().try_for_each(|item| self.blocks(item))
    }

    fn block(&mut self, block: &mut Block) -> Result<(), FormatError> {
        match block {
            Block::Plain(content) | Block::Para(content) => self.inlines(content),
            Block::LineBlock(lines) => lines.iter_mut().try_for_each(|line| self.inlines(line)),
            Block::Header(_, attr, content) => {
                self.attributes(attr)?;
                self.argument(true, |guard| guard.inlines(content))
            }
            Block::CodeBlock(attr, text) => {
                self.attributes(attr)?;
                if let Some(raw) = self.code_block(attr, text)? {
                    *block = raw;
                }
                Ok(())
            }
            Block::RawBlock(..) | Block::HorizontalRule => Ok(()),
            Block::BlockQuote(content) => self.blocks(content),
            Block::OrderedList(_, items) | Block::BulletList(items) => self.items(items),
            Block::DefinitionList(items) => items.iter_mut().try_for_each(|(term, definitions)| {
                self.argument(true, |guard| guard.inlines(term))?;
                self.items(definitions)
            }),
            Block::Div(attr, content) => {
                self.attributes(attr)?;
                if self.is(Intermediate::Typst)
                    && attr.key_values.iter().any(|(name, value)| {
                        name == "entry-spacing"
                            && !value
                                .chars()
                                .all(|ch| ch.is_ascii_digit() || "-.".contains(ch))
                    })
                {
                    return Err(refused("the spacing of the bibliography"));
                }
                self.blocks(content)
            }
            Block::Figure(attr, caption, content) => {
                self.attributes(attr)?;
                if self.is_latex()
                    && attr.key_values.iter().any(|(name, value)| {
                        name == "latex-placement" && !value.chars().all(|ch| "hbtpH!".contains(ch))
                    })
                {
                    return Err(refused("the placement of a figure"));
                }
                self.caption(caption)?;
                self.blocks(content)
            }
            Block::Table(table) => {
                self.attributes(&mut table.attr)?;
                self.caption(&mut table.caption)?;
                self.attributes(&mut table.head.attr)?;
                self.rows(&mut table.head.rows)?;
                for body in &mut table.bodies {
                    self.attributes(&mut body.attr)?;
                    self.rows(&mut body.intermediate_head)?;
                    self.rows(&mut body.body_rows)?;
                }
                self.attributes(&mut table.foot.attr)?;
                self.rows(&mut table.foot.rows)
            }
        }
    }

    fn caption(&mut self, caption: &mut Caption) -> Result<(), FormatError> {
        self.argument(true, |guard| {
            if let Some(short) = &mut caption.short {
                guard.inlines(short)?;
            }
            guard.blocks(&mut caption.long)
        })
    }

    fn rows(&mut self, rows: &mut [Row]) -> Result<(), FormatError> {
        for row in rows {
            self.attributes(&mut row.attr)?;
            for cell in &mut row.cells {
                self.attributes(&mut cell.attr)?;
                // The cells of natural tables are arguments.
                let is_argument = cell.row_span > 1
                    || cell.column_span > 1
                    || self.is(Intermediate::Context) && self.options.has_extension("ntb", false);
                self.argument(is_argument, |guard| guard.blocks(&mut cell.blocks))?;
            }
        }
        Ok(())
    }

    fn inlines(&mut self, content: &mut Vec<Inline>) -> Result<(), FormatError> {
        let mut result = Vec::with_capacity(content.len());
        for mut inline in std::mem::take(content) {
            match &mut inline {
                Inline::Str(text) => {
                    self.text(std::mem::take(text), &mut result);
                    continue;
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children) => {
                    self.argument(true, |guard| guard.inlines(children))?;
                }
                Inline::Span(attr, children) => {
                    self.attributes(attr)?;
                    self.argument(true, |guard| guard.inlines(children))?;
                }
                Inline::Cite(citations, children) => {
                    for citation in citations {
                        if self.is_latex()
                            && self.options.cite_method.is_some()
                            && !is_citation_key(&citation.id)
                        {
                            return Err(refused(&format!("citation key {:?}", citation.id)));
                        }
                        self.argument(true, |guard| {
                            guard.inlines(&mut citation.prefix)?;
                            guard.inlines(&mut citation.suffix)
                        })?;
                    }
                    self.inlines(children)?;
                }
                Inline::Link(attr, children, target) => {
                    self.attributes(attr)?;
                    // Text that repeats the address is not written.
                    let decoded = crate::latex::escape::percent_decode(&target.url);
                    let is_bare = matches!(
                        children.as_slice(),
                        [Inline::Str(text)] if *text == target.url || *text == decoded
                    );
                    target.url = self.address(&target.url);
                    if !is_bare {
                        self.argument(true, |guard| guard.inlines(children))?;
                    } else if self.is(Intermediate::Typst) {
                        // The writer compares with the address as it stands.
                        if !matches!(children.as_slice(), [Inline::Str(text)] if *text == target.url)
                        {
                            self.inlines(children)?;
                        }
                    }
                }
                Inline::Image(attr, children, _) => {
                    self.attributes(attr)?;
                    // The first one names a setup of figures in ConTeXt.
                    for class in &mut attr.classes {
                        *class = self.identifier(class);
                    }
                    self.argument(true, |guard| guard.inlines(children))?;
                }
                Inline::Note(blocks) => {
                    let is_argument = self.is_latex() && !self.has_verbatim_notes;
                    let outer = self.in_plain_note;
                    self.in_plain_note |= is_argument;
                    self.argument(is_argument, |guard| guard.blocks(blocks))?;
                    self.in_plain_note = outer;
                }
                Inline::Code(attr, text) => {
                    self.attributes(attr)?;
                    // Two of these in a row, or one before other code, would
                    // open a raw block in Typst.
                    if self.is(Intermediate::Typst) && text.is_empty() {
                        continue;
                    }
                    if self.is(Intermediate::Context) && self.is_unsafe_context_code(attr, text) {
                        inline = Inline::RawInline("context".into(), context_code(text));
                    }
                }
                Inline::Math(kind, source) => {
                    let is_display = *kind == folio_core::model::MathType::DisplayMath;
                    // The delimiter of inline formulae would end one early,
                    // and eqn would read the text that follows.
                    if self.is(Intermediate::Ms)
                        && crate::texmath::tex_to_eqn(source, is_display)
                            .is_ok_and(|formula| formula.contains('@'))
                    {
                        let mark = if is_display { "$$" } else { "$" };
                        inline = Inline::Str(format!("{mark}{source}{mark}"));
                    }
                }
                Inline::Space | Inline::SoftBreak | Inline::LineBreak | Inline::RawInline(..) => {}
            }
            result.push(inline);
        }
        *content = result;
        Ok(())
    }

    /// Text, whose first or only character the writer may leave as it is.
    fn text(&self, text: String, result: &mut Vec<Inline>) {
        let raw = |format: &str, source: &str| Inline::RawInline(format.into(), source.into());
        match self.route.intermediate {
            // `^^5c` is a backslash to TeX.
            Intermediate::Context if text.contains('^') => {
                for (index, part) in text.split('^').enumerate() {
                    if index > 0 {
                        result.push(raw("context", "\\letterhat{}"));
                    }
                    if !part.is_empty() {
                        result.push(Inline::Str(part.to_owned()));
                    }
                }
            }
            // The template puts some text between quotation marks, which the
            // writer escapes only when they could become curly ones.
            Intermediate::Typst
                if text.contains('"') && !self.options.has_extension("smart", true) =>
            {
                for (index, part) in text.split('"').enumerate() {
                    if index > 0 {
                        result.push(raw("typst", "\\\""));
                    }
                    if !part.is_empty() {
                        self.text(part.to_owned(), result);
                    }
                }
            }
            // After a call, a period would continue its expression.
            Intermediate::Typst if text == "." => result.push(raw("typst", "\\.")),
            // With a slash before it, a slash would start a comment.
            Intermediate::Typst if text.starts_with('/') => {
                let rest = text.trim_start_matches('/');
                for _ in 0..text.len() - rest.len() {
                    result.push(raw("typst", "\\/"));
                }
                if !rest.is_empty() {
                    self.text(rest.to_owned(), result);
                }
            }
            _ => result.push(Inline::Str(text)),
        }
    }

    /// The target of a link, with the same meaning.
    fn address(&self, url: &str) -> String {
        let is_encoded = |ch: char| match self.route.intermediate {
            Intermediate::Context => {
                ch.is_whitespace() || ch.is_control() || "\\{}[]()^$|~\"".contains(ch)
            }
            Intermediate::Ms => {
                self.has_inline_math && ch == '@'
                    || self.route.engine == "pdfroff" && "()".contains(ch)
            }
            _ => false,
        };
        if let Some(identifier) = url.strip_prefix('#') {
            return format!("#{}", self.identifier(identifier));
        }
        let mut out = String::with_capacity(url.len());
        for ch in url.chars() {
            if is_encoded(ch) {
                for byte in ch.encode_utf8(&mut [0; 4]).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    fn identifier(&self, identifier: &str) -> String {
        if self.is(Intermediate::Context) {
            identifier.replace('^', "ux5e")
        } else {
            identifier.to_owned()
        }
    }

    fn attributes(&mut self, attr: &mut Attr) -> Result<(), FormatError> {
        attr.identifier = self.identifier(&attr.identifier);
        let count = attr.key_values.len();
        if self.is(Intermediate::Typst) {
            attr.key_values
                .retain(|(name, value)| !name.starts_with("typst:") || is_typst_argument(value));
        }
        if self.is(Intermediate::Beamer) {
            attr.classes.retain(|class| class != "environment");
            attr.key_values.retain(is_frame_option);
        }
        self.dropped += count - attr.key_values.len();
        Ok(())
    }

    /// What to write instead of a code block, if the writer's form is unsafe.
    fn code_block(&mut self, attr: &mut Attr, text: &str) -> Result<Option<Block>, FormatError> {
        match self.route.intermediate {
            Intermediate::Latex | Intermediate::Beamer => {
                let highlighting = &self.options.syntax_highlighting;
                if *highlighting == SyntaxHighlighting::Idiomatic {
                    let count = attr.key_values.len();
                    attr.key_values.retain(is_listing_option);
                    self.dropped += count - attr.key_values.len();
                }
                let is_literate = self.options.has_extension("literate_haskell", false)
                    && ["haskell", "literate"]
                        .iter()
                        .all(|name| attr.classes.iter().any(|class| class == name));
                let is_verbatim = attr.classes.is_empty()
                    || is_literate
                    || matches!(
                        highlighting,
                        SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
                    )
                    // Code stays plain if the syntax definition has a fault.
                    || crate::highlight::definition_fault(
                        &self.options.syntax_definition,
                        &attr.classes,
                        text,
                    )
                    .is_some();
                let has_specials =
                    text.contains(['\\', '{', '}', '%', '#', '$', '^', '~', '&', '_']);
                let is_unsafe = self.in_plain_note
                    || (self.in_argument || is_literate && text.contains("\\end"))
                        && is_verbatim
                        && has_specials;
                Ok(is_unsafe.then(|| {
                    let lines = text.trim_end_matches('\n').split('\n').map(|line| {
                        let code = crate::latex::escape::Context::Code;
                        let line = crate::latex::escape::escape(line, code);
                        format!("\\texttt{{\\strut {line}}}")
                    });
                    Block::RawBlock("latex".into(), lines.collect::<Vec<_>>().join("\\\\\n"))
                }))
            }
            Intermediate::Context => {
                let is_numbered = attr
                    .classes
                    .iter()
                    .any(|class| matches!(class.as_str(), "numberLines" | "number-lines"));
                let is_unsafe = if self.highlights(attr, text) || is_numbered && self.has_style() {
                    text.contains('^')
                } else {
                    // The environment takes options after its first line end,
                    // and any `\stop...` could end what surrounds it.
                    text.contains("\\stop")
                        || text.trim_start().starts_with('[')
                        || self.in_argument && has_context_specials(text)
                };
                Ok(is_unsafe.then(|| {
                    let lines = text.trim_end_matches('\n').split('\n');
                    let lines = lines.map(context_code).collect::<Vec<_>>();
                    Block::RawBlock("context".into(), lines.join("\\crlf\n"))
                }))
            }
            Intermediate::Typst => {
                if attr.classes.first().is_some_and(|class| {
                    class.contains('`')
                        || class.contains(|ch: char| ch.is_control())
                        || class.contains(['\u{85}', '\u{2028}', '\u{2029}'])
                }) {
                    return Err(refused("the language of a code block"));
                }
                Ok(None)
            }
            Intermediate::Html | Intermediate::Ms => Ok(None),
        }
    }

    fn has_style(&self) -> bool {
        !matches!(
            self.options.syntax_highlighting,
            SyntaxHighlighting::None | SyntaxHighlighting::Idiomatic
        )
    }

    fn highlights(&self, attr: &Attr, text: &str) -> bool {
        let definitions = &self.options.syntax_definition;
        self.has_style()
            && crate::highlight::tokenize_classes(definitions, &attr.classes, text).is_some()
    }

    fn is_unsafe_context_code(&self, attr: &Attr, text: &str) -> bool {
        if self.highlights(attr, text) {
            text.contains('^')
        } else {
            has_context_specials(text)
        }
    }
}

fn has_context_specials(text: &str) -> bool {
    text.contains(['\\', '{', '}', '%', '#', '$', '^', '|', '~', '&'])
}

/// A line of code as escaped text.
fn context_code(text: &str) -> String {
    let text = crate::context::escape(text)
        .replace('^', "\\letterhat{}")
        .replace('&', "\\letterampersand{}")
        .replace(' ', "\\ ");
    format!("\\mono{{{text}}}")
}

fn is_listing_option((name, value): &(String, String)) -> bool {
    LISTING_OPTIONS.contains(&name.as_str())
        && (matches!(name.as_str(), "caption" | "title")
            || value
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ".-".contains(ch)))
}

/// Whether the frame of a slide may have this option. An option can say how
/// the frame reads verbatim text, or name an environment to look for.
fn is_frame_option((name, value): &(String, String)) -> bool {
    let is_word = |text: &str| {
        text.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || " .:_-".contains(ch))
    };
    match name.as_str() {
        "environment" | "fragile" => false,
        "allowdisplaybreaks" | "allowframebreaks" | "b" | "c" | "label" | "noframenumbering"
        | "plain" | "s" | "shrink" | "squeeze" | "standout" | "t" => is_word(value),
        "frameoptions" => value.split(',').all(|option| {
            let (name, value) = option.split_once('=').unwrap_or((option, ""));
            is_word(name)
                && is_word(value)
                && !matches!(
                    name.trim(),
                    "containsverbatim" | "environment" | "fragile" | "typeset second"
                )
        }),
        _ => true,
    }
}

fn is_citation_key(key: &str) -> bool {
    !key.chars()
        .any(|ch| ch.is_control() || "\\{}%#^$\"\u{2028}\u{2029}".contains(ch))
}

/// Typst puts keys that are only listed between quotation marks.
fn check_uncited(value: &MetaValue) -> Result<(), FormatError> {
    let mut document = Document::empty();
    document.metadata.insert("nocite".to_owned(), value.clone());
    let mut result = Ok(());
    crate::walk::document(&mut document, &mut |part| {
        if let crate::walk::Part::Inline(Inline::Cite(citations, _)) = part
            && let Some(citation) = citations
                .iter()
                .find(|citation| citation.id.contains(['"', '\\']))
        {
            result = Err(refused(&format!("citation key {:?}", citation.id)));
        }
    });
    result
}

/// The text of a setting, or `None` if it is more than words.
fn plain_text(content: &[Inline]) -> Option<String> {
    content
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => Some(text.as_str()),
            Inline::Space | Inline::SoftBreak => Some(" "),
            _ => None,
        })
        .collect()
}

fn is_outside_path(path: &str) -> bool {
    path.starts_with(['/', '~']) || path.contains(':') || path.split('/').any(|part| part == "..")
}

/// Fields that the template puts between quotation marks, which markup such as
/// a link would end.
fn is_quoted_field(intermediate: Intermediate, name: &str) -> bool {
    match intermediate {
        Intermediate::Typst => name == "keywords",
        Intermediate::Html => HTML_ATTRIBUTE_FIELDS.contains(&name),
        Intermediate::Latex | Intermediate::Beamer | Intermediate::Context | Intermediate::Ms => {
            false
        }
    }
}

fn markup_as_text(value: &mut MetaValue) {
    match value {
        MetaValue::List(values) => values.iter_mut().for_each(markup_as_text),
        MetaValue::Inlines(content) => *content = template::words(&stringify(content)),
        MetaValue::Blocks(blocks) => {
            let content = crate::xml_doc::blocks_to_inlines(blocks);
            *value = MetaValue::Inlines(template::words(&stringify(&content)));
        }
        MetaValue::Map(_) => *value = MetaValue::Bool(true),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

/// The HTML writer leaves the marks in text as they are.
fn quotation_marks_as_references(value: &mut MetaValue) {
    match value {
        MetaValue::List(values) => values.iter_mut().for_each(quotation_marks_as_references),
        MetaValue::String(text) if text.contains('"') => {
            *value = MetaValue::Inlines(template::words(text));
            quotation_marks_as_references(value);
        }
        MetaValue::Inlines(content) => {
            let mut result = Vec::with_capacity(content.len());
            for inline in std::mem::take(content) {
                let Inline::Str(text) = inline else {
                    result.push(inline);
                    continue;
                };
                for (index, part) in text.split('"').enumerate() {
                    if index > 0 {
                        result.push(Inline::RawInline("html".into(), "&quot;".into()));
                    }
                    result.push(Inline::Str(part.to_owned()));
                }
            }
            *content = result;
        }
        _ => {}
    }
}

fn has_inline_math(document: &Document) -> bool {
    let mut found = document.metadata.contains_key("has-inline-math");
    crate::walk::document(&mut document.clone(), &mut |part| {
        found |= matches!(
            part,
            crate::walk::Part::Inline(Inline::Math(folio_core::model::MathType::InlineMath, _))
        );
    });
    found
}

/// The macros of pdfroff put titles into PostScript strings, which only a
/// parenthesis without its partner ends.
fn check_postscript_text(document: &Document) -> Result<(), FormatError> {
    let is_balanced = |content: &[Inline]| {
        let mut depth = 0i64;
        crate::passes::plain_text(content).chars().all(|ch| {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth >= 0
        }) && depth == 0
    };
    let mut balanced = is_balanced(&template::line_field(document, "title"))
        && template::authors(document)
            .iter()
            .all(|author| is_balanced(author));
    crate::xml_doc::walk_blocks(
        &document.blocks,
        &mut |block| {
            if let Block::Header(_, _, title) = block {
                balanced &= is_balanced(title);
            }
        },
        &mut |_| {},
    );
    if balanced {
        Ok(())
    } else {
        Err(refused("a title with a parenthesis that has no partner"))
    }
}

/// Whether the value of a `typst:` attribute is one value: a word, a number, a
/// string, a color, or these in parentheses. The writer drops calls of other
/// functions, but not what lacks a quotation mark or a parenthesis.
fn is_typst_argument(value: &str) -> bool {
    let mut depth = 0i64;
    let mut in_string = false;
    let mut word = String::new();
    for ch in value.chars() {
        if ch == '"' {
            in_string = !in_string;
        }
        if in_string || ch == '"' {
            continue;
        }
        if ch.is_alphanumeric() || "-_".contains(ch) {
            word.push(ch);
            continue;
        }
        if is_typst_keyword(&word) {
            return false;
        }
        word.clear();
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            // Outside a string these begin code or markup.
            '#' | '\\' | '[' | ']' | '{' | '}' | '$' | ';' | '/' | '`' => return false,
            _ if ch.is_control() => return false,
            // More arguments would follow a comma at the top.
            ',' if depth == 0 => return false,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0 && !in_string && !is_typst_keyword(&word) && !value.trim().is_empty()
}

fn is_typst_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "break"
            | "context"
            | "continue"
            | "else"
            | "for"
            | "if"
            | "import"
            | "in"
            | "include"
            | "let"
            | "return"
            | "set"
            | "show"
            | "while"
    )
}

#[cfg(test)]
#[path = "../../tests/compat/pdf/writer/hostile_strings.rs"]
mod tests;
