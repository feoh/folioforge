//! Native LaTeX adapters for the modeled document tree.
pub mod reader;
use crate::registry::{
    ArtifactSink, FormatError, FormatOptions, SyntaxHighlighting, TopLevelDivision, Writer,
};
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    QuoteType, Table,
};
use folio_core::resource::ConversionContext;

pub struct LatexWriter;

impl Writer for LatexWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        validate_options(options)?;
        validate_standalone(document, options)?;
        validate_images(&document.blocks)?;
        validate_table_spans(&document.blocks)?;
        validate_notes(&document.blocks)?;
        validate_labels(&document.blocks)?;
        validate_list_nesting(&document.blocks, 0)?;
        let mut out = String::new();
        if options.standalone {
            let book = matches!(
                options.top_level_division,
                Some(TopLevelDivision::Part | TopLevelDivision::Chapter)
            );
            out.push_str(if book {
                "\\documentclass{book}\n"
            } else {
                "\\documentclass{article}\n"
            });
            out.push_str("\\usepackage{longtable,booktabs,hyperref,graphicx}\n\\usepackage[normalem]{ulem}\n\\providecommand{\\tightlist}{\\setlength{\\itemsep}{0pt}\\setlength{\\parskip}{0pt}}\n");
            if !matches!(options.syntax_highlighting, SyntaxHighlighting::None)
                && has_code_blocks(&document.blocks)
            {
                match &options.syntax_highlighting {
                    SyntaxHighlighting::Idiomatic => out.push_str("\\usepackage{listings}\n"),
                    SyntaxHighlighting::Default | SyntaxHighlighting::Style(_) => {
                        let style = match &options.syntax_highlighting {
                            SyntaxHighlighting::Style(style) => style.as_str(),
                            _ => "pygments",
                        };
                        out.push_str(&crate::highlight::latex_preamble(style));
                    }
                    SyntaxHighlighting::None => {}
                }
            }
            out.push_str(if options.number_sections {
                "\\setcounter{secnumdepth}{5}\n"
            } else {
                "\\setcounter{secnumdepth}{-\\maxdimen} % remove section numbering\n"
            });
            out.push_str("\\begin{document}\n");
            if book {
                out.push_str("\\frontmatter\n");
            }
            if options.list_of_figures {
                out.push_str("\\listoffigures\n");
            }
            if options.list_of_tables {
                out.push_str("\\listoftables\n");
            }
            if book {
                out.push_str("\\mainmatter\n");
            }
        }
        let mut notes = Vec::new();
        let mut highlight_error = None;
        blocks(
            &document.blocks,
            &mut out,
            &mut notes,
            options,
            ListDepth::default(),
            &mut highlight_error,
        );
        if let Some(error) = highlight_error {
            return Err(error);
        }
        if options.standalone {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            if matches!(
                options.top_level_division,
                Some(TopLevelDivision::Part | TopLevelDivision::Chapter)
            ) {
                out.push_str("\\backmatter\n");
            }
            out.push_str("\\end{document}\n");
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
        sink.write_main(out.as_bytes())
            .map_err(|error| FormatError::new("latex", format!("failed writing output: {error}")))
    }
}

fn validate_options(options: &FormatOptions) -> Result<(), FormatError> {
    if let SyntaxHighlighting::Style(style) = &options.syntax_highlighting {
        if !crate::highlight::is_supported_style(style) {
            return Err(FormatError::new(
                "latex",
                format!("unsupported syntax-highlighting style {style:?}"),
            ));
        }
    }
    if options.wrap != crate::writer::WrapMode::Auto
        || options.columns != 72
        || options.pdf_engine.is_some()
    {
        return Err(FormatError::new(
            "latex",
            "custom wrapping, columns, and PDF engine options are unsupported",
        ));
    }
    if options.template != crate::template::TemplateOptions::default() {
        return Err(FormatError::new(
            "latex",
            "template options are unsupported",
        ));
    }
    if options
        .extensions
        .iter()
        .any(|extension| extension.name != "raw_tex")
    {
        return Err(FormatError::new(
            "latex",
            "only the raw_tex extension override is supported",
        ));
    }
    Ok(())
}

fn validate_images(items: &[Block]) -> Result<(), FormatError> {
    for block in items {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                validate_image_inlines(inlines)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    validate_image_inlines(line)?;
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
            Block::BlockQuote(children) | Block::Div(_, children) => validate_images(children)?,
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    validate_images(item)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    validate_image_inlines(term)?;
                    for definition in definitions {
                        validate_images(definition)?;
                    }
                }
            }
            Block::Table(table) => {
                validate_images(&table.caption.long)?;
                if let Some(short) = &table.caption.short {
                    validate_image_inlines(short)?;
                }
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        validate_images(&cell.blocks)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                validate_images(&caption.long)?;
                if let Some(short) = &caption.short {
                    validate_image_inlines(short)?;
                }
                validate_images(content)?;
            }
        }
    }
    Ok(())
}

fn latex_image_dimensions(attr: &Attr) -> Result<(Option<String>, Option<String>), FormatError> {
    let mut width = None;
    let mut height = None;
    for (key, value) in &attr.key_values {
        let target = match key.as_str() {
            "width" => &mut width,
            "height" => &mut height,
            _ => {
                return Err(FormatError::new(
                    "latex",
                    "only width and height image attributes are supported",
                ));
            }
        };
        if target.is_some() {
            return Err(FormatError::new(
                "latex",
                "duplicate image dimensions are unsupported",
            ));
        }
        let dimension = latex_dimension(value, key == "width").map_err(|()| {
            FormatError::new(
                "latex",
                format!("unsupported LaTeX image {key} value {value:?}"),
            )
        })?;
        if let Some(dimension) = dimension {
            *target = Some(dimension);
        }
    }
    Ok((width, height))
}

fn latex_dimension(value: &str, is_width: bool) -> Result<Option<String>, ()> {
    if let Some(percentage) = value.strip_suffix('%') {
        let fraction = percentage_fraction(percentage).ok_or(())?;
        return Ok(Some(format!(
            "{fraction}\\{}",
            if is_width { "linewidth" } else { "textheight" }
        )));
    }
    let (number, unit) = value
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .map_or((value, ""), |index| value.split_at(index));
    if !is_decimal(number) || number.parse::<f64>().map_err(|_| ())?.is_sign_negative() {
        return Err(());
    }
    if matches!(unit, "" | "px") {
        let pixels = number.parse::<f64>().map_err(|_| ())?;
        let inches = pixels / 96.0;
        let rounded = format!("{inches:.5}");
        let normalized = if rounded.contains('.') {
            rounded
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        } else {
            rounded
        };
        return Ok(Some(format!("{normalized}in")));
    }
    if matches!(unit, "bp" | "dd" | "cc" | "sp" | "ex") {
        return Ok(None);
    }
    if !matches!(unit, "in" | "cm" | "mm" | "pt" | "pc" | "em") {
        return Err(());
    }
    Ok(Some(format!("{number}{unit}")))
}

fn is_decimal(value: &str) -> bool {
    if value.is_empty() || value.len() > 24 {
        return false;
    }
    let mut periods = 0;
    let mut digits = 0;
    for ch in value.chars() {
        if ch == '.' {
            periods += 1;
            if periods > 1 {
                return false;
            }
        } else if ch.is_ascii_digit() {
            digits += 1;
        } else {
            return false;
        }
    }
    digits > 0
        && value
            .parse::<f64>()
            .is_ok_and(|number| number.is_finite() && number <= 1_000_000.0)
}

fn percentage_fraction(value: &str) -> Option<String> {
    if !is_decimal(value) || value.parse::<f64>().ok()? > 10_000.0 {
        return None;
    }
    let (whole, fractional) = value.split_once('.').unwrap_or((value, ""));
    let mut digits = format!("{whole}{fractional}");
    let mut decimal_position = whole.len() as isize - 2;
    while digits.starts_with('0') {
        digits.remove(0);
        decimal_position -= 1;
    }
    if digits.is_empty() {
        return Some("0".into());
    }
    let mut result = if decimal_position <= 0 {
        format!("0.{}{}", "0".repeat((-decimal_position) as usize), digits)
    } else if decimal_position as usize >= digits.len() {
        format!(
            "{}{}",
            digits,
            "0".repeat(decimal_position as usize - digits.len())
        )
    } else {
        let position = decimal_position as usize;
        format!("{}.{}", &digits[..position], &digits[position..])
    };
    if result.contains('.') {
        while result.ends_with('0') {
            result.pop();
        }
        if result.ends_with('.') {
            result.pop();
        }
    }
    Some(result)
}

fn validate_image_inlines(items: &[Inline]) -> Result<(), FormatError> {
    for inline in items {
        match inline {
            Inline::Image(attr, alt, target) => {
                validate_image_alt(alt)?;
                latex_image_dimensions(attr)?;
                if !safe_image_target(&target.url) {
                    return Err(FormatError::new(
                        "latex",
                        "image targets must be relative local paths containing only ASCII letters, digits, dot, underscore, hyphen, and slash",
                    ));
                }
            }
            Inline::Note(blocks) => validate_images(blocks)?,
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => validate_image_inlines(children)?,
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
    Ok(())
}

fn validate_image_alt(items: &[Inline]) -> Result<(), FormatError> {
    for item in items {
        match item {
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak => {}
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => validate_image_alt(children)?,
            _ => {
                return Err(FormatError::new(
                    "latex",
                    "image alternative text contains unsupported content",
                ));
            }
        }
    }
    Ok(())
}

fn image_alt_inlines(items: &[Inline], out: &mut String) {
    for item in items {
        match item {
            Inline::Str(text) | Inline::Code(_, text) => escape(text, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak | Inline::LineBreak => out.push('\n'),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => image_alt_inlines(children, out),
            _ => unreachable!("image alternative text validated before LaTeX rendering"),
        }
    }
}

fn wrapped_image_alt(items: &[Inline], out: &mut String) {
    let mut alt = String::new();
    image_alt_inlines(items, &mut alt);
    let mut column = out.rsplit('\n').next().unwrap_or_default().chars().count();
    let mut chars = alt.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == ' ' {
            let next_word_len = chars
                .clone()
                .take_while(|next| *next != ' ' && *next != '\n')
                .count();
            if column + 1 + next_word_len > 72 {
                out.push('\n');
                column = 0;
                continue;
            }
        }
        out.push(ch);
        if ch == '\n' {
            column = 0;
        } else {
            column += 1;
        }
    }
}

fn safe_image_target(target: &str) -> bool {
    !target.is_empty()
        && !target.starts_with('/')
        && !target
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        && target
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "/._-".contains(ch))
}

fn validate_standalone(document: &Document, options: &FormatOptions) -> Result<(), FormatError> {
    if options.standalone
        && (!document.metadata.is_empty()
            || options.template != crate::template::TemplateOptions::default())
    {
        return Err(FormatError::new(
            "latex",
            "standalone output with metadata or template options is unsupported",
        ));
    }
    Ok(())
}

fn blocks(
    items: &[Block],
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
    list_depth: ListDepth,
    highlight_error: &mut Option<FormatError>,
) {
    let mut previous = false;
    for block in items {
        if previous && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        let before = out.len();
        match block {
            Block::Plain(xs) | Block::Para(xs) => inlines(xs, out, notes, options),
            Block::Header(level, attr, xs) => heading(*level, attr, xs, out, notes, options),
            Block::CodeBlock(attr, text) => {
                if let Err(error) = code_block_with_options(attr, text, out, options) {
                    *highlight_error = Some(error);
                }
            }
            Block::RawBlock(format, text) => {
                if format.eq_ignore_ascii_case("latex") {
                    out.push_str(text);
                }
            }
            // On slides, quoting a lone list reverses its incremental setting.
            Block::BlockQuote(children)
                if options.incremental.is_some()
                    && matches!(
                        children.as_slice(),
                        [Block::BulletList(_)
                            | Block::OrderedList(_, _)
                            | Block::DefinitionList(_)]
                    ) =>
            {
                let inner = with_incremental(options, options.incremental != Some(true));
                blocks(children, out, notes, &inner, list_depth, highlight_error);
            }
            Block::BlockQuote(children) => {
                out.push_str("\\begin{quote}\n");
                if matches!(children.first(), Some(Block::Header(..))) {
                    out.push_str("\\mbox{}%\n");
                }
                blocks(children, out, notes, options, list_depth, highlight_error);
                out.push_str("\n\\end{quote}");
            }
            Block::Div(attr, children) => {
                let inner;
                let mut div_options = options;
                if let Some(outer) = options.incremental {
                    let incremental = crate::writer::div_incremental(attr, outer);
                    if incremental != outer {
                        inner = with_incremental(options, incremental);
                        div_options = &inner;
                    }
                }
                blocks(
                    children,
                    out,
                    notes,
                    div_options,
                    list_depth,
                    highlight_error,
                )
            }
            Block::BulletList(items) => list(
                items,
                None,
                list_depth,
                out,
                notes,
                options,
                highlight_error,
            ),
            Block::OrderedList(attributes, items) => list(
                items,
                Some(*attributes),
                list_depth,
                out,
                notes,
                options,
                highlight_error,
            ),
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\\\\\n");
                    }
                    inlines(line, out, notes, options);
                }
            }
            Block::DefinitionList(items) => {
                out.push_str("\\begin{description}");
                if options.incremental == Some(true) {
                    out.push_str("[<+->]");
                }
                out.push('\n');
                if items.iter().all(|(_, definitions)| {
                    definitions
                        .iter()
                        .flatten()
                        .all(|block| matches!(block, Block::Plain(_)))
                }) {
                    out.push_str("\\tightlist\n");
                }
                for (term, definitions) in items {
                    out.push_str("\\item[");
                    inlines(term, out, notes, options);
                    out.push_str("]\n");
                    for (i, d) in definitions.iter().enumerate() {
                        if i > 0 {
                            out.push_str("\n\n");
                        }
                        blocks(d, out, notes, options, list_depth, highlight_error);
                    }
                    out.push('\n');
                }
                out.push_str("\\end{description}");
            }
            Block::HorizontalRule => {
                out.push_str("\\begin{center}\\rule{0.5\\linewidth}{0.5pt}\\end{center}")
            }
            Block::Table(table) => {
                table_out(table, out, notes, options, list_depth, highlight_error)
            }
            Block::Figure(attr, caption, content) => {
                out.push_str("\\begin{figure}\n\\centering\n");
                blocks(content, out, notes, options, list_depth, highlight_error);
                out.push('\n');
                if !caption.long.is_empty() || caption.short.is_some() {
                    out.push_str("\\caption");
                    if let Some(short) = &caption.short {
                        out.push('[');
                        inlines(short, out, notes, options);
                        out.push(']');
                    }
                    out.push('{');
                    blocks(
                        &caption.long,
                        out,
                        notes,
                        options,
                        list_depth,
                        highlight_error,
                    );
                    out.push('}');
                }
                if !attr.identifier.is_empty() {
                    out.push_str("\\label{");
                    out.push_str(&attr.identifier);
                    out.push('}');
                }
                out.push_str("\n\\end{figure}");
            }
        }
        previous |= out.len() > before;
    }
}

/// Enclosing lists: all of them for indentation, ordered ones for counters.
#[derive(Clone, Copy, Default)]
struct ListDepth {
    lists: usize,
    ordered: usize,
}

fn with_incremental(options: &FormatOptions, incremental: bool) -> FormatOptions {
    FormatOptions {
        incremental: Some(incremental),
        ..options.clone()
    }
}

fn heading(
    level: i64,
    attr: &Attr,
    title: &[Inline],
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
) {
    let division = options
        .top_level_division
        .unwrap_or(TopLevelDivision::Default);
    let on_slides = options.incremental.is_some();
    let depth = match division {
        // Beamer has parts but no chapters.
        TopLevelDivision::Part | TopLevelDivision::Chapter if on_slides => {
            if level <= 1 {
                -1
            } else {
                level - 1
            }
        }
        _ => division.depth(level),
    };
    let command = match depth {
        ..=-1 => "part",
        0 => "chapter",
        1 => "section",
        2 => "subsection",
        3 => "subsubsection",
        4 => "paragraph",
        5 => "subparagraph",
        // LaTeX has no deeper division, so the title becomes a paragraph.
        _ => {
            inlines(title, out, notes, options);
            return;
        }
    };
    let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
    let unnumbered = has_class("unnumbered");
    let mut rendered = String::new();
    inlines(title, &mut rendered, notes, options);
    let rendered = rendered.replace("\\pandocbounded{", "\\protect\\pandocbounded{");
    let mut bookmark = String::new();
    bookmark_text(title, &mut bookmark);
    out.push('\\');
    out.push_str(command);
    if unnumbered {
        out.push('*');
    } else if contains_note_or_image(title) {
        // The contents and running heads must not repeat notes and images.
        out.push('[');
        inlines(&contents_title(title, false), out, notes, options);
        out.push(']');
    }
    // PDF bookmarks cannot hold markup, so give them the plain title.
    if rendered.replace('\n', " ") == bookmark {
        out.push_str(&format!("{{{rendered}}}"));
    } else {
        out.push_str(&format!("{{\\texorpdfstring{{{rendered}}}{{{bookmark}}}}}"));
    }
    if !attr.identifier.is_empty() {
        out.push_str(&format!("\\label{{{}}}", attr.identifier));
    }
    if unnumbered && !has_class("unlisted") {
        out.push_str(&format!("\n\\addcontentsline{{toc}}{{{command}}}{{"));
        inlines(&contents_title(title, true), out, notes, options);
        out.push('}');
    }
}

fn contains_note_or_image(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Note(_) | Inline::Image(..) => true,
        other => inline_children(other).is_some_and(|children| contains_note_or_image(children)),
    })
}

fn inline_children(inline: &Inline) -> Option<&Vec<Inline>> {
    match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Cite(_, children) => Some(children),
        _ => None,
    }
}

/// A title without notes and images and, for `\addcontentsline`, with links
/// reduced to a group around their text.
fn contents_title(title: &[Inline], unlink: bool) -> Vec<Inline> {
    let mut result = Vec::new();
    for inline in title {
        let mut inline = inline.clone();
        match &mut inline {
            Inline::Note(_) | Inline::Image(..) => continue,
            Inline::Link(_, children, _) if unlink => {
                let group = |brace: &str| Inline::RawInline("latex".into(), brace.into());
                result.push(group("{"));
                result.extend(contents_title(children, unlink));
                result.push(group("}"));
                continue;
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Cite(_, children) => *children = contents_title(children, unlink),
            _ => {}
        }
        result.push(inline);
    }
    result
}

/// Title text for a PDF bookmark: no markup, but with LaTeX quotation marks.
fn bookmark_text(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Quoted(kind, children) => {
                let (open, close) = if *kind == QuoteType::DoubleQuote {
                    ("``", "''")
                } else {
                    ("`", "'")
                };
                out.push_str(open);
                bookmark_text(children, out);
                out.push_str(close);
            }
            Inline::Image(_, children, _) => bookmark_text(children, out),
            other => match inline_children(other) {
                Some(children) => bookmark_text(children, out),
                None => escape(&crate::passes::plain_text(std::slice::from_ref(other)), out),
            },
        }
    }
}

fn list(
    items: &[Vec<Block>],
    numbering: Option<ListAttributes>,
    list_depth: ListDepth,
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
    highlight_error: &mut Option<FormatError>,
) {
    let ordered = numbering.is_some();
    let env = if ordered { "enumerate" } else { "itemize" };
    let list_start = out.len();
    out.push_str("\\begin{");
    out.push_str(env);
    out.push('}');
    if options.incremental == Some(true) {
        out.push_str("[<+->]");
    }
    out.push('\n');
    if let Some(attributes) = numbering {
        let counter = ["enumi", "enumii", "enumiii", "enumiv"][list_depth.ordered];
        let (command, prefix, suffix) = numbering_format(attributes);
        if options.incremental.is_some() {
            // Beamer takes a sample label instead of a label definition.
            let sample = match command {
                "alph" => "a",
                "Alph" => "A",
                "roman" => "i",
                "Roman" => "I",
                _ => "1",
            };
            if (prefix, sample, suffix) != ("", "1", ".") {
                out.push_str(&format!("[{prefix}{sample}{suffix}]\n"));
            }
        } else {
            out.push_str(&format!(
                "\\def\\label{counter}{{{prefix}\\{command}{{{counter}}}{suffix}}}\n"
            ));
        }
        if attributes.start != 1 {
            out.push_str(&format!(
                "\\setcounter{{{counter}}}{{{}}}\n",
                attributes.start - 1
            ));
        }
    }
    if items.iter().all(|item| {
        item.iter()
            .all(|block| !matches!(block, Block::Para(_) | Block::Header(..)))
    }) {
        out.push_str("\\tightlist\n");
    }
    let inner_depth = ListDepth {
        lists: list_depth.lists + 1,
        ordered: list_depth.ordered + usize::from(ordered),
    };
    for item in items {
        out.push_str(if matches!(item.first(), Some(Block::Header(..))) {
            "\\item ~\n  "
        } else {
            "\\item\n  "
        });
        blocks(item, out, notes, options, inner_depth, highlight_error);
        out.push('\n');
    }
    out.push_str("\\end{");
    out.push_str(env);
    out.push('}');
    if list_depth.lists > 0 {
        let rendered = out.split_off(list_start);
        let indent = "  ".repeat(list_depth.lists);
        for (index, line) in rendered.split('\n').enumerate() {
            if index > 0 {
                out.push('\n');
            }
            if !line.is_empty() {
                out.push_str(&indent);
                out.push_str(line);
            }
        }
    }
}

fn numbering_format(attributes: ListAttributes) -> (&'static str, &'static str, &'static str) {
    let command = match attributes.style {
        ListNumberStyle::LowerRoman => "roman",
        ListNumberStyle::UpperRoman => "Roman",
        ListNumberStyle::LowerAlpha => "alph",
        ListNumberStyle::UpperAlpha => "Alph",
        ListNumberStyle::DefaultStyle | ListNumberStyle::Example | ListNumberStyle::Decimal => {
            "arabic"
        }
    };
    let (prefix, suffix) = match attributes.delimiter {
        ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => ("", "."),
        ListNumberDelimiter::OneParen => ("", ")"),
        ListNumberDelimiter::TwoParens => ("(", ")"),
    };
    (command, prefix, suffix)
}

fn table_out(
    table: &Table,
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
    list_depth: ListDepth,
    highlight_error: &mut Option<FormatError>,
) {
    let cols = table
        .columns
        .iter()
        .map(|c| match c.alignment {
            folio_core::model::Alignment::Left => "l",
            folio_core::model::Alignment::Right => "r",
            folio_core::model::Alignment::Center => "c",
            _ => "l",
        })
        .collect::<String>();
    out.push_str("\\begin{longtable}[]{@{}");
    out.push_str(&cols);
    out.push_str("@{}}\n");
    if !table.caption.long.is_empty() || table.caption.short.is_some() {
        out.push_str("\\caption");
        if let Some(short) = &table.caption.short {
            out.push('[');
            inlines(short, out, notes, options);
            out.push(']');
        }
        out.push('{');
        blocks(
            &table.caption.long,
            out,
            notes,
            options,
            list_depth,
            highlight_error,
        );
        out.push('}');
        if !table.attr.identifier.is_empty() {
            out.push_str("\\label{");
            out.push_str(&table.attr.identifier);
            out.push('}');
        }
        out.push_str("\\tabularnewline\n");
    } else if !table.attr.identifier.is_empty() {
        out.push_str("\\label{");
        out.push_str(&table.attr.identifier);
        out.push_str("}\\tabularnewline\n");
    }

    table_rule("\\toprule", out);
    rows_out(
        &table.head.rows,
        out,
        notes,
        options,
        list_depth,
        highlight_error,
    );
    table_rule("\\midrule", out);
    out.push_str("\\endfirsthead\n");
    table_rule("\\toprule", out);
    rows_out(
        &table.head.rows,
        out,
        notes,
        options,
        list_depth,
        highlight_error,
    );
    table_rule("\\midrule", out);
    out.push_str("\\endhead\n");
    table_rule("\\bottomrule", out);
    out.push_str("\\endlastfoot\n");
    for body in &table.bodies {
        rows_out(
            &body.intermediate_head,
            out,
            notes,
            options,
            list_depth,
            highlight_error,
        );
        rows_out(
            &body.body_rows,
            out,
            notes,
            options,
            list_depth,
            highlight_error,
        );
    }
    rows_out(
        &table.foot.rows,
        out,
        notes,
        options,
        list_depth,
        highlight_error,
    );
    out.push_str("\\end{longtable}");
}

fn table_rule(rule: &str, out: &mut String) {
    out.push_str(rule);
    out.push_str("\\noalign{}\n");
}

fn rows_out(
    rows: &[folio_core::model::Row],
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
    list_depth: ListDepth,
    highlight_error: &mut Option<FormatError>,
) {
    for row in rows {
        for (i, cell) in row.cells.iter().enumerate() {
            if i > 0 {
                out.push_str(" & ");
            }
            blocks(
                &cell.blocks,
                out,
                notes,
                options,
                list_depth,
                highlight_error,
            );
        }
        out.push_str(" \\\\\n");
    }
}

fn has_code_blocks(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::CodeBlock(_, _) => true,
        Block::BlockQuote(children) | Block::Div(_, children) => has_code_blocks(children),
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter().any(|item| has_code_blocks(item))
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions)
            .any(|definition| has_code_blocks(definition)),
        Block::Table(table) => {
            has_code_blocks(&table.caption.long)
                || table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                    .flat_map(|row| row.cells.iter())
                    .any(|cell| has_code_blocks(&cell.blocks))
        }
        Block::Figure(_, caption, content) => {
            has_code_blocks(&caption.long) || has_code_blocks(content)
        }
        Block::Plain(_)
        | Block::Para(_)
        | Block::Header(_, _, _)
        | Block::LineBlock(_)
        | Block::RawBlock(_, _)
        | Block::HorizontalRule => false,
    })
}

fn validate_table_spans(blocks: &[Block]) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Table(table) => {
                if table.columns.is_empty() {
                    return Err(FormatError::new(
                        "latex",
                        "tables without declared columns are unsupported",
                    ));
                }
                if table.columns.iter().any(|column| column.width.is_some()) {
                    return Err(FormatError::new(
                        "latex",
                        "explicit table column widths are unsupported",
                    ));
                }
                let rows = table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter());
                for body in &table.bodies {
                    if body.row_head_columns != 0 {
                        return Err(FormatError::new(
                            "latex",
                            "table row-header columns are unsupported",
                        ));
                    }
                }
                for row in rows {
                    if row.cells.len() != table.columns.len() {
                        return Err(FormatError::new(
                            "latex",
                            "table rows whose cell count differs from declared columns are unsupported",
                        ));
                    }
                    for cell in &row.cells {
                        if cell.alignment != folio_core::model::Alignment::Default {
                            return Err(FormatError::new(
                                "latex",
                                "per-cell table alignment is unsupported",
                            ));
                        }
                        if cell.row_span != 1 || cell.column_span != 1 {
                            return Err(FormatError::new(
                                "latex",
                                "table cell row/column spans are unsupported",
                            ));
                        }
                        validate_table_spans(&cell.blocks)?;
                    }
                }
                validate_table_spans(&table.caption.long)?;
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                validate_table_spans(children)?
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    validate_table_spans(item)?;
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        validate_table_spans(definition)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                validate_table_spans(&caption.long)?;
                validate_table_spans(content)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_safe_label(identifier: &str) -> bool {
    !identifier.is_empty()
        && identifier
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ":._-".contains(ch))
}

fn validate_list_nesting(items: &[Block], list_depth: usize) -> Result<(), FormatError> {
    for block in items {
        match block {
            Block::BulletList(items) => {
                if list_depth >= 4 {
                    return Err(FormatError::new(
                        "latex",
                        "lists nested deeper than four levels are unsupported",
                    ));
                }
                for item in items {
                    validate_list_nesting(item, list_depth + 1)?;
                }
            }
            Block::OrderedList(attributes, items) => {
                if list_depth >= 4 {
                    return Err(FormatError::new(
                        "latex",
                        "lists nested deeper than four levels are unsupported",
                    ));
                }
                if attributes.start != 1
                    && attributes
                        .start
                        .checked_sub(1)
                        .and_then(|start| i32::try_from(start).ok())
                        .is_none()
                {
                    return Err(FormatError::new(
                        "latex",
                        "ordered-list start values outside the LaTeX counter range are unsupported",
                    ));
                }
                for item in items {
                    validate_list_nesting(item, list_depth + 1)?;
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                validate_list_nesting(children, list_depth)?
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        validate_list_nesting(definition, list_depth)?;
                    }
                }
            }
            Block::Table(table) => {
                validate_list_nesting(&table.caption.long, list_depth)?;
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        validate_list_nesting(&cell.blocks, list_depth)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                validate_list_nesting(&caption.long, list_depth)?;
                validate_list_nesting(content, list_depth)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_labels(items: &[Block]) -> Result<(), FormatError> {
    for block in items {
        match block {
            Block::Header(_, attr, _) if !attr.identifier.is_empty() => {
                if !is_safe_label(&attr.identifier) {
                    return Err(FormatError::new(
                        "latex",
                        "header identifiers may contain only ASCII letters, digits, colon, period, underscore, or hyphen",
                    ));
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => validate_labels(children)?,
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    validate_labels(item)?;
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        validate_labels(definition)?;
                    }
                }
            }
            Block::Table(table) => {
                if !table.attr.identifier.is_empty() && !is_safe_label(&table.attr.identifier) {
                    return Err(FormatError::new(
                        "latex",
                        "table identifiers may contain only ASCII letters, digits, colon, period, underscore, or hyphen",
                    ));
                }
                validate_labels(&table.caption.long)?;
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        validate_labels(&cell.blocks)?;
                    }
                }
            }
            Block::Figure(attr, caption, content) => {
                if !attr.identifier.is_empty() && !is_safe_label(&attr.identifier) {
                    return Err(FormatError::new(
                        "latex",
                        "figure identifiers may contain only ASCII letters, digits, colon, period, underscore, or hyphen",
                    ));
                }
                validate_labels(&caption.long)?;
                validate_labels(content)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_notes(items: &[Block]) -> Result<(), FormatError> {
    for block in items {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                validate_note_inlines(inlines)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    validate_note_inlines(line)?;
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => validate_notes(children)?,
            Block::BulletList(list) | Block::OrderedList(_, list) => {
                for item in list {
                    validate_notes(item)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    validate_note_inlines(term)?;
                    for definition in definitions {
                        validate_notes(definition)?;
                    }
                }
            }
            Block::Table(table) => {
                validate_notes(&table.caption.long)?;
                if let Some(caption) = &table.caption.short {
                    validate_note_inlines(caption)?;
                }
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        validate_notes(&cell.blocks)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                validate_notes(&caption.long)?;
                if let Some(caption) = &caption.short {
                    validate_note_inlines(caption)?;
                }
                validate_notes(content)?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn validate_note_inlines(items: &[Inline]) -> Result<(), FormatError> {
    for item in items {
        match item {
            Inline::Note(content) => {
                let [Block::Para(note)] = content.as_slice() else {
                    return Err(FormatError::new(
                        "latex",
                        "notes must contain exactly one plain-text paragraph",
                    ));
                };
                if note
                    .iter()
                    .any(|inline| !matches!(inline, Inline::Str(_) | Inline::Space))
                {
                    return Err(FormatError::new(
                        "latex",
                        "notes must contain exactly one plain-text paragraph",
                    ));
                }
            }
            Inline::Cite(citations, children) => {
                if !citations.is_empty() {
                    return Err(FormatError::new(
                        "latex",
                        "citation rendering is unsupported",
                    ));
                }
                validate_note_inlines(children)?;
            }
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Underline(children)
            | Inline::Strikeout(children)
            | Inline::SmallCaps(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => validate_note_inlines(children)?,
            _ => {}
        }
    }
    Ok(())
}

fn inlines(
    items: &[Inline],
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
) {
    for item in items {
        match item {
            Inline::Str(s) => escape(s, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str("\\\\\n"),
            Inline::Emph(xs) => wrapped("emph", xs, out, notes, options),
            Inline::Strong(xs) => wrapped("textbf", xs, out, notes, options),
            Inline::Underline(xs) => wrapped("underline", xs, out, notes, options),
            Inline::Strikeout(xs) => wrapped("sout", xs, out, notes, options),
            Inline::SmallCaps(xs) => wrapped("textsc", xs, out, notes, options),
            Inline::Superscript(xs) => {
                out.push_str("\\textsuperscript{");
                inlines(xs, out, notes, options);
                out.push('}');
            }
            Inline::Subscript(xs) => {
                out.push_str("\\textsubscript{");
                inlines(xs, out, notes, options);
                out.push('}');
            }
            Inline::Quoted(kind, xs) => {
                out.push_str(if *kind == QuoteType::DoubleQuote {
                    "``"
                } else {
                    "`"
                });
                inlines(xs, out, notes, options);
                out.push_str(if *kind == QuoteType::DoubleQuote {
                    "''"
                } else {
                    "'"
                });
            }
            Inline::Code(_, text) => inline_code(text, out),
            Inline::Math(kind, text) => {
                if *kind == MathType::DisplayMath {
                    out.push_str("\\[");
                } else {
                    out.push_str("\\(");
                }
                out.push_str(text);
                if *kind == MathType::DisplayMath {
                    out.push_str("\\]");
                } else {
                    out.push_str("\\)");
                }
            }
            Inline::RawInline(format, text) => {
                if format.eq_ignore_ascii_case("latex") {
                    out.push_str(text);
                }
            }
            Inline::Link(_, label, target) => {
                if let Some(identifier) = target
                    .url
                    .strip_prefix('#')
                    .filter(|identifier| is_safe_label(identifier))
                {
                    out.push_str("\\hyperref[");
                    out.push_str(identifier);
                    out.push_str("]{");
                } else {
                    out.push_str("\\href{");
                    escape_url(&target.url, out);
                    out.push_str("}{");
                }
                inlines(label, out, notes, options);
                out.push('}');
            }
            Inline::Image(attr, alt, target) => {
                let (width, height) = latex_image_dimensions(attr)
                    .expect("image dimensions validated before LaTeX rendering");
                let bounded = width.is_none() && height.is_none();
                if bounded {
                    out.push_str("\\pandocbounded{");
                }
                out.push_str("\\includegraphics[");
                let mut has_option = false;
                if let Some(width) = width.as_deref() {
                    out.push_str("width=");
                    out.push_str(width);
                    has_option = true;
                } else if height.is_some() {
                    out.push_str("width=\\linewidth");
                    has_option = true;
                }
                if let Some(height) = height.as_deref() {
                    if has_option {
                        out.push(',');
                    }
                    out.push_str("height=");
                    out.push_str(height);
                    has_option = true;
                } else if width.is_some() {
                    if has_option {
                        out.push(',');
                    }
                    out.push_str("height=\\textheight");
                    has_option = true;
                }
                let keep_aspect_ratio = width.is_none() || height.is_none();
                if keep_aspect_ratio {
                    if has_option {
                        out.push(',');
                    }
                    out.push_str("keepaspectratio");
                    has_option = true;
                }
                if !alt.is_empty() {
                    if has_option {
                        out.push(',');
                    }
                    out.push_str("alt={");
                    wrapped_image_alt(alt, out);
                    out.push('}');
                }
                out.push_str("]{");
                out.push_str(&target.url);
                out.push('}');
                if bounded {
                    out.push('}');
                }
            }
            Inline::Note(content) => {
                out.push_str("\\footnote{");
                if let [Block::Para(note)] = content.as_slice() {
                    inlines(note, out, notes, options);
                }
                out.push('}');
            }
            Inline::Span(_, xs) => inlines(xs, out, notes, options),
            Inline::Cite(_, xs) => inlines(xs, out, notes, options),
        }
    }
}
fn code_block_with_options(
    attr: &Attr,
    text: &str,
    out: &mut String,
    options: &FormatOptions,
) -> Result<(), FormatError> {
    let mode = &options.syntax_highlighting;
    let special = |class: &str| {
        matches!(
            class,
            "numberLines"
                | "number-lines"
                | "lineAnchors"
                | "line-anchors"
                | "nohighlight"
                | "no-highlight"
        )
    };
    let language = attr.classes.iter().find(|class| !special(class));
    let disabled = matches!(mode, SyntaxHighlighting::None)
        || attr
            .classes
            .iter()
            .any(|class| matches!(class.as_str(), "nohighlight" | "no-highlight"));
    if disabled {
        code_block(text, out);
        return Ok(());
    }
    let Some(language) = language else {
        code_block(text, out);
        return Ok(());
    };
    if matches!(mode, SyntaxHighlighting::Idiomatic) {
        let listings_language = match language.to_ascii_lowercase().as_str() {
            "rust" => Some("Rust"),
            "python" | "py" => Some("Python"),
            "c" => Some("C"),
            "c++" | "cpp" => Some("C++"),
            "java" => Some("Java"),
            "javascript" | "js" => Some("JavaScript"),
            "bash" | "sh" => Some("bash"),
            "html" => Some("HTML"),
            "sql" => Some("SQL"),
            _ => None,
        };
        if listings_language.is_some() {
            if text.contains("\\end{lstlisting}") {
                return Err(FormatError::new(
                    "latex",
                    "code block contains the listings environment terminator",
                ));
            }
            out.push_str("\\begin{lstlisting}");
            if has_number_lines(attr) {
                out.push_str(&format!(
                    "[numbers=left, firstnumber={}]",
                    crate::highlight::start_line(attr)
                        .map_err(|message| FormatError::new("latex", message))?
                ));
            }
            out.push('\n');
            out.push_str(text);
            if !text.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("\\end{lstlisting}");
            return Ok(());
        }
        code_block(text, out);
        return Ok(());
    }

    let custom =
        crate::highlight::tokenize_custom_definitions(&options.syntax_definition, language, text)
            .map_err(|message| FormatError::new("latex", message))?;
    let highlighted = match custom {
        Some(tokens) => Some(tokens),
        None => crate::highlight::tokenize(language, text)
            .map_err(|message| FormatError::new("latex", message))?,
    };
    let Some(mut tokens) = highlighted else {
        code_block(text, out);
        return Ok(());
    };
    if let Some(last) = tokens.last_mut() {
        if last.text.ends_with('\n') {
            last.text.pop();
        }
    }
    out.push_str("\\begin{Shaded}\n\\begin{Highlighting}[");
    if has_number_lines(attr) {
        out.push_str(&format!(
            "numbers=left,,firstnumber={},",
            crate::highlight::start_line(attr)
                .map_err(|message| FormatError::new("latex", message))?
        ));
    }
    out.push_str("]\n");
    let mut line_start = true;
    for token in tokens {
        for part in token.text.split_inclusive('\n') {
            let (content, has_newline) = part
                .strip_suffix('\n')
                .map_or((part, false), |content| (content, true));
            if !content.is_empty() {
                if token.kind == crate::highlight::TokenKind::Normal
                    && content.chars().all(char::is_whitespace)
                {
                    out.push_str(content);
                } else {
                    let (indent, content) = if line_start
                        && token.kind == crate::highlight::TokenKind::Normal
                    {
                        let indent_bytes = content.len() - content.trim_start_matches(' ').len();
                        content.split_at(indent_bytes)
                    } else {
                        ("", content)
                    };
                    out.push_str(indent);
                    if !content.is_empty() {
                        out.push('\\');
                        out.push_str(token.kind.latex_macro());
                        out.push('{');
                        escape(content, out);
                        out.push('}');
                    }
                }
                line_start = false;
            }
            if has_newline {
                out.push('\n');
                line_start = true;
            }
        }
    }
    out.push_str("\n\\end{Highlighting}\n\\end{Shaded}");
    Ok(())
}

fn has_number_lines(attr: &Attr) -> bool {
    attr.classes
        .iter()
        .any(|class| matches!(class.as_str(), "numberLines" | "number-lines"))
}

fn code_block(text: &str, out: &mut String) {
    if text.contains("\\end{verbatim}") {
        out.push_str("\\begin{quote}\\ttfamily\n");
        escape(text, out);
        out.push_str("\n\\end{quote}");
    } else {
        out.push_str("\\begin{verbatim}\n");
        out.push_str(text);
        if !text.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\\end{verbatim}");
    }
}

fn inline_code(text: &str, out: &mut String) {
    const DELIMITERS: [char; 8] = ['|', '+', '!', '/', ';', ':', '@', '?'];
    if !text.contains('\n')
        && !text.contains('\r')
        && let Some(delimiter) = DELIMITERS.iter().copied().find(|ch| !text.contains(*ch))
    {
        out.push_str("\\verb");
        out.push(delimiter);
        out.push_str(text);
        out.push(delimiter);
    } else {
        out.push_str("\\texttt{");
        escape(text, out);
        out.push('}');
    }
}

fn wrapped(
    command: &str,
    xs: &[Inline],
    out: &mut String,
    notes: &mut Vec<Vec<Block>>,
    options: &FormatOptions,
) {
    out.push('\\');
    out.push_str(command);
    out.push('{');
    inlines(xs, out, notes, options);
    out.push('}');
}
fn escape_url(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\textbackslash{}"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '$' => out.push_str("\\$"),
            '%' => out.push_str("\\%"),
            '#' => out.push_str("\\#"),
            '_' => out.push_str("\\_"),
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            _ => out.push(ch),
        }
    }
}

fn escape(text: &str, out: &mut String) {
    let mut characters = text.chars().peekable();
    while let Some(ch) = characters.next() {
        match ch {
            // Brackets would end an optional argument such as an item label.
            '[' => out.push_str("{[}"),
            ']' => out.push_str("{]}"),
            '\u{2026}' => out.push_str(if characters.peek().is_some_and(|c| c.is_alphabetic()) {
                "\\ldots "
            } else {
                "\\ldots{}"
            }),
            '\u{2013}' => out.push_str("--"),
            '\u{2014}' => out.push_str("---"),
            '\u{2018}' => out.push('`'),
            '\u{2019}' => out.push('\''),
            '\u{201c}' => out.push_str("``"),
            '\u{201d}' => out.push_str("''"),
            '\\' => out.push_str("\\textbackslash{}"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '$' => out.push_str("\\$"),
            '&' => out.push_str("\\&"),
            '%' => out.push_str("\\%"),
            '#' => out.push_str("\\#"),
            '_' => out.push_str("\\_"),
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            _ => out.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{BufferedOutput, FormatOptions};
    use folio_core::model::{Attr, Citation, CitationMode, MetaValue};
    use folio_core::resource::ResourceOptions;

    fn write(document: &Document, options: &FormatOptions) -> String {
        let mut ctx = ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut output = BufferedOutput::default();
        LatexWriter
            .write(document, options, &mut ctx, &mut output)
            .unwrap();
        String::from_utf8(output.main).unwrap()
    }

    #[test]
    fn horizontal_rule_matches_pandoc_314_output() {
        let mut document = Document::empty();
        document.blocks.push(Block::HorizontalRule);
        assert_eq!(
            write(&document, &FormatOptions::default()),
            "\\begin{center}\\rule{0.5\\linewidth}{0.5pt}\\end{center}\n"
        );
    }

    #[test]
    fn rejects_citations_instead_of_rendering_only_their_text() {
        let citation = Inline::Cite(
            vec![Citation {
                id: "example2025".into(),
                mode: CitationMode::NormalCitation,
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: 0,
                hash: 0,
            }],
            vec![Inline::Str("Author 2025".into())],
        );
        let error = validate_note_inlines(&[citation]).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("citation rendering is unsupported")
        );
    }

    #[test]
    fn rejects_unsupported_writer_options_instead_of_ignoring_them() {
        let wrap = FormatOptions {
            wrap: crate::writer::WrapMode::None,
            ..FormatOptions::default()
        };
        assert!(validate_options(&wrap).is_err());

        let columns = FormatOptions {
            columns: 40,
            ..FormatOptions::default()
        };
        assert!(validate_options(&columns).is_err());

        let template = FormatOptions {
            template: crate::template::TemplateOptions {
                template: Some("custom.tex".into()),
                ..Default::default()
            },
            ..FormatOptions::default()
        };
        assert!(validate_options(&template).is_err());
    }

    #[test]
    fn standalone_rejects_metadata_and_custom_template_options() {
        let mut document = Document::empty();
        document.metadata.insert(
            "title".into(),
            MetaValue::String("An unrendered title".into()),
        );
        let options = FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        };
        assert!(validate_standalone(&document, &options).is_err());

        document.metadata.clear();
        let options = FormatOptions {
            standalone: true,
            template: crate::template::TemplateOptions {
                template: Some("custom.tex".into()),
                ..Default::default()
            },
            ..FormatOptions::default()
        };
        assert!(validate_standalone(&document, &options).is_err());
    }

    #[test]
    fn rejects_lists_beyond_tex_counter_depth_and_range() {
        let mut blocks = vec![Block::Plain(vec![Inline::Str("item".into())])];
        for _ in 0..5 {
            blocks = vec![Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::Decimal,
                    delimiter: ListNumberDelimiter::Period,
                },
                vec![blocks],
            )];
        }
        assert!(validate_list_nesting(&blocks, 0).is_err());

        let out_of_range = vec![Block::OrderedList(
            ListAttributes {
                start: i64::MAX,
                style: ListNumberStyle::Decimal,
                delimiter: ListNumberDelimiter::Period,
            },
            vec![],
        )];
        assert!(validate_list_nesting(&out_of_range, 0).is_err());
    }

    #[test]
    fn rejects_unsupported_table_widths_row_headers_and_cell_alignment() {
        let mut document = crate::json::decode(include_bytes!(
            "../tests/compat/latex/writer/captioned-tabular.json"
        ))
        .unwrap();
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture must contain a table");
        };
        table.columns[0].width = Some(0.5);
        assert!(validate_table_spans(&document.blocks).is_err());

        let mut document = crate::json::decode(include_bytes!(
            "../tests/compat/latex/writer/captioned-tabular.json"
        ))
        .unwrap();
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture must contain a table");
        };
        table.bodies[0].row_head_columns = 1;
        assert!(validate_table_spans(&document.blocks).is_err());

        let mut document = crate::json::decode(include_bytes!(
            "../tests/compat/latex/writer/captioned-tabular.json"
        ))
        .unwrap();
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture must contain a table");
        };
        table.bodies[0].body_rows[0].cells[0].alignment = folio_core::model::Alignment::Center;
        assert!(validate_table_spans(&document.blocks).is_err());
    }

    #[test]
    fn rejects_tex_metacharacters_in_header_labels() {
        let mut document = Document::empty();
        document.blocks.push(Block::Header(
            1,
            Attr {
                identifier: "bad}\\input{secret".into(),
                classes: Vec::new(),
                key_values: Vec::new(),
            },
            vec![Inline::Str("Heading".into())],
        ));
        assert!(validate_labels(&document.blocks).is_err());
    }

    #[test]
    fn rejects_tex_metacharacters_in_table_labels() {
        let mut document = crate::json::decode(include_bytes!(
            "../tests/compat/latex/writer/captioned-tabular.json"
        ))
        .unwrap();
        let Block::Table(table) = &mut document.blocks[0] else {
            panic!("fixture must contain a table");
        };
        table.attr.identifier = "bad}\\input{secret".into();
        assert!(validate_labels(&document.blocks).is_err());
    }

    #[test]
    fn escapes_latex_metacharacters_and_writes_nested_blocks() {
        let mut d = Document::empty();
        d.blocks = vec![Block::BlockQuote(vec![Block::Para(vec![Inline::Str(
            "100% & {safe}".into(),
        )])])];
        let text = write(&d, &FormatOptions::default());
        assert!(text.contains("\\begin{quote}"));
        assert!(text.contains("100\\% \\& \\{safe\\}"));
    }

    #[test]
    fn code_block_content_cannot_close_its_verbatim_environment() {
        let mut output = String::new();
        code_block("safe\\end{verbatim}\\input{secret}", &mut output);
        assert!(output.starts_with("\\begin{quote}\\ttfamily"));
        assert!(output.contains("\\textbackslash{}end\\{verbatim\\}"));
        assert!(!output.contains("\\begin{verbatim}"));
    }

    #[test]
    fn inline_code_chooses_a_nonconflicting_delimiter() {
        let mut output = String::new();
        inline_code("code|with bars", &mut output);
        assert_eq!(output, "\\verb+code|with bars+");

        let mut output = String::new();
        inline_code("|+!/;:@?", &mut output);
        assert_eq!(output, "\\texttt{|+!/;:@?}");
    }

    #[test]
    fn plain_text_notes_use_inline_footnotes() {
        let mut document = Document::empty();
        document
            .blocks
            .push(Block::Para(vec![Inline::Note(vec![Block::Para(vec![
                Inline::Str("note text".into()),
            ])])]));
        let output = write(&document, &FormatOptions::default());
        assert!(output.contains("\\footnote{note text}"));
        assert!(!output.contains("\\footnotetext"));
    }

    #[test]
    fn image_projection_matches_pandoc_wrapper_and_rejects_unsafe_paths() {
        let image = Inline::Image(
            Attr::empty(),
            Vec::new(),
            folio_core::model::Target {
                url: "images/chart_1.png".into(),
                title: String::new(),
            },
        );
        validate_image_inlines(std::slice::from_ref(&image)).unwrap();
        let mut output = String::new();
        inlines(
            &[image],
            &mut output,
            &mut Vec::new(),
            &FormatOptions::default(),
        );
        assert_eq!(
            output,
            "\\pandocbounded{\\includegraphics[keepaspectratio]{images/chart_1.png}}"
        );

        let with_alt = Inline::Image(
            Attr::empty(),
            vec![Inline::Str("Chart".into())],
            folio_core::model::Target {
                url: "images/chart.png".into(),
                title: String::new(),
            },
        );
        validate_image_inlines(std::slice::from_ref(&with_alt)).unwrap();
        let mut output = String::new();
        inlines(
            &[with_alt],
            &mut output,
            &mut Vec::new(),
            &FormatOptions::default(),
        );
        assert_eq!(
            output,
            "\\pandocbounded{\\includegraphics[keepaspectratio,alt={Chart}]{images/chart.png}}"
        );

        let with_traversal = Inline::Image(
            Attr::empty(),
            Vec::new(),
            folio_core::model::Target {
                url: "../secret.png".into(),
                title: String::new(),
            },
        );
        assert!(validate_image_inlines(&[with_traversal]).is_err());
    }

    #[test]
    fn raw_tex_is_preserved_by_the_writer_and_standalone_has_a_document_wrapper() {
        let mut d = Document::empty();
        d.blocks
            .push(Block::RawBlock("latex".into(), "\\input{secret}".into()));
        let fragment = write(&d, &FormatOptions::default());
        assert!(fragment.contains("\\input{secret}"));
        let options = FormatOptions {
            standalone: true,
            ..FormatOptions::default()
        };
        let standalone = write(&d, &options);
        assert!(standalone.starts_with("\\documentclass{article}"));
        assert!(standalone.contains("\\input{secret}"));
        assert!(standalone.ends_with("\\end{document}\n"));
    }

    #[test]
    fn unsupported_raw_formats_follow_the_reference_omission() {
        let mut d = Document::empty();
        d.blocks
            .push(Block::RawBlock("html".into(), "<b>drop</b>".into()));
        d.blocks
            .push(Block::Para(vec![Inline::Str("after".into())]));
        assert_eq!(write(&d, &FormatOptions::default()), "after\n");
    }
}
