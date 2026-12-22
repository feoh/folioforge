//! Non-evaluating reader for the safe, tested Typst markup subset.
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, Document, Inline,
    ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType, MediaReference, MediaStore,
    MetaValue, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::BTreeMap;
use typst_syntax::ast::{self, AstNode, Expr};

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_NODES: usize = 200_000;
const MAX_DEPTH: usize = 128;
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "citations",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
    "smart",
];

pub struct TypstReader;

fn normalize_source(
    text: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut output = String::with_capacity(text.len());
    let mut column = 0;
    for ch in text.chars() {
        match ch {
            '\r' => continue,
            '\t' if preserve_tabs => output.push(ch),
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if width > MAX_SOURCE_BYTES.saturating_sub(output.len()) {
                    return Err(FormatError::new(
                        "typst",
                        "normalized input exceeds the 1 MiB reader limit",
                    ));
                }
                output.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                output.push(ch);
                column = 0;
            }
            _ => {
                output.push(ch);
                column += 1;
            }
        }
        if output.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "typst",
                "normalized input exceeds the 1 MiB reader limit",
            ));
        }
    }
    Ok(output)
}

impl Reader for TypstReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let text = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("typst", format!("input is not valid UTF-8: {error}"))
        })?;
        if text.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "typst",
                "input exceeds the 1 MiB reader limit",
            ));
        }
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "typst",
                "tab stop must be greater than zero",
            ));
        }
        let normalized = normalize_source(text, tab_stop, options.preserve_tabs)?;
        let root = typst_syntax::parse(&normalized);
        if let Some(error) = root.errors().first() {
            return Err(FormatError::new(
                "typst",
                format!("malformed Typst input: {error:?}"),
            ));
        }
        check_tree_limits(&root)?;
        let mut identifier_options = IdentifierOptions::default();
        for extension in &options.extensions {
            if !EXTENSIONS.contains(&extension.name.as_str()) {
                return Err(FormatError::new(
                    "typst",
                    format!("unknown extension {:?}", extension.name),
                ));
            }
            match extension.name.as_str() {
                "auto_identifiers" => identifier_options.auto = extension.enabled,
                "gfm_auto_identifiers" => identifier_options.gfm = extension.enabled,
                "ascii_identifiers" => identifier_options.ascii = extension.enabled,
                _ => {}
            }
        }
        let markup = ast::Markup::from_untyped(&root)
            .ok_or_else(|| FormatError::new("typst", "parser did not produce a markup root"))?;
        let mut parser = ReaderState {
            metadata: BTreeMap::new(),
            quotes: Vec::new(),
            identifier_options,
            identifiers: IdentifierRegistry::default(),
            context,
            media: MediaStore::default(),
            media_references: Vec::new(),
        };
        let blocks = parser.blocks(markup, 0)?;
        let document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata: parser.metadata,
            blocks,
            media: parser.media,
            media_references: parser.media_references,
            ..Document::empty()
        };
        if let Some(diagnostic) = context.validate_document(&document).first() {
            return Err(FormatError::new("typst", diagnostic.message.clone()));
        }
        Ok(document)
    }
}

struct ReaderState<'a> {
    metadata: BTreeMap<String, MetaValue>,
    quotes: Vec<folio_core::model::QuoteType>,
    identifier_options: IdentifierOptions,
    identifiers: IdentifierRegistry,
    context: &'a mut ConversionContext,
    media: MediaStore,
    media_references: Vec<MediaReference>,
}

impl ReaderState<'_> {
    fn blocks(&mut self, markup: ast::Markup<'_>, depth: usize) -> Result<Vec<Block>, FormatError> {
        self.check_depth(depth)?;
        let mut blocks = Vec::new();
        let mut paragraph = Vec::new();
        for expression in markup.exprs() {
            match expression {
                Expr::Parbreak(_) => self.flush_paragraph(&mut paragraph, &mut blocks),
                Expr::List(item) => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    let item_blocks = self.blocks(item.body(), depth + 1)?;
                    if let Some(Block::BulletList(items)) = blocks.last_mut() {
                        items.push(item_blocks);
                    } else {
                        blocks.push(Block::BulletList(vec![item_blocks]));
                    }
                }
                Expr::Enum(item) => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    let explicit_number = item.number();
                    let attributes = ListAttributes {
                        start: explicit_number.unwrap_or(1) as i64,
                        style: ListNumberStyle::DefaultStyle,
                        delimiter: ListNumberDelimiter::DefaultDelim,
                    };
                    let item_blocks = self.blocks(item.body(), depth + 1)?;
                    if let Some(Block::OrderedList(existing, items)) = blocks.last_mut()
                        && existing.style == attributes.style
                        && existing.delimiter == attributes.delimiter
                        && explicit_number
                            .is_none_or(|_| existing.start + items.len() as i64 == attributes.start)
                    {
                        items.push(item_blocks);
                    } else {
                        blocks.push(Block::OrderedList(attributes, vec![item_blocks]));
                    }
                }
                Expr::Heading(heading) => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    let contents = self.inlines(heading.body(), depth + 1)?;
                    self.quotes.clear();
                    let identifier = self
                        .identifiers
                        .register(self.identifier_options, &contents);
                    blocks.push(Block::Header(
                        heading.depth().get() as i64,
                        Attr {
                            identifier,
                            ..Attr::empty()
                        },
                        contents,
                    ));
                }
                Expr::Raw(raw) if raw.block() => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    let language = raw.lang().map(|lang| lang.get().to_string());
                    let code = raw
                        .lines()
                        .map(|line| line.get().as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let mut attr = Attr::empty();
                    if let Some(language) = language {
                        attr.classes.push(language);
                    }
                    blocks.push(Block::CodeBlock(attr, code));
                }
                Expr::Set(rule) => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    self.document_metadata(rule)?;
                }
                Expr::Code(code) => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    return Err(unsupported(code.to_untyped().text()));
                }
                Expr::FuncCall(call) if call_name(call) == Some("link") => {
                    paragraph.extend(self.link_call(call, depth + 1)?);
                }
                Expr::FuncCall(call) if call_name(call) == Some("image") => {
                    paragraph.extend(self.image_call(call)?);
                }
                Expr::FuncCall(call) => {
                    self.flush_paragraph(&mut paragraph, &mut blocks);
                    match call_name(call) {
                        Some("figure") => blocks.push(self.figure(call, depth + 1)?),
                        Some("table") => {
                            blocks.push(Block::Table(Box::new(self.table(call, depth + 1)?)))
                        }
                        _ => return Err(unsupported(call.to_untyped().text())),
                    }
                }
                _ => paragraph.extend(self.inline(expression, depth + 1)?),
            }
        }
        self.flush_paragraph(&mut paragraph, &mut blocks);
        Ok(blocks)
    }

    fn inlines(
        &mut self,
        markup: ast::Markup<'_>,
        depth: usize,
    ) -> Result<Vec<Inline>, FormatError> {
        self.check_depth(depth)?;
        let mut output = Vec::new();
        for expression in markup.exprs() {
            output.extend(self.inline(expression, depth + 1)?);
        }
        coalesce_text(&mut output);
        Ok(output)
    }

    fn inline(&mut self, expression: Expr<'_>, depth: usize) -> Result<Vec<Inline>, FormatError> {
        self.check_depth(depth)?;
        let inline = match expression {
            Expr::Text(text) => return Ok(text_inlines(text.get().as_str())),
            Expr::Space(space) => {
                if space.to_untyped().text().contains('\n') {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                }
            }
            Expr::Linebreak(_) => Inline::LineBreak,
            Expr::Escape(escape) => Inline::Str(escape.get().to_string()),
            Expr::Shorthand(shorthand) => Inline::Str(shorthand.get().to_string()),
            Expr::SmartQuote(quote) => {
                let quote_type = if quote.double() {
                    folio_core::model::QuoteType::DoubleQuote
                } else {
                    folio_core::model::QuoteType::SingleQuote
                };
                let closing = self.quotes.last() == Some(&quote_type);
                if closing {
                    self.quotes.pop();
                } else {
                    self.quotes.push(quote_type);
                }
                Inline::Str(
                    match (quote_type, closing) {
                        (folio_core::model::QuoteType::DoubleQuote, false) => "“",
                        (folio_core::model::QuoteType::DoubleQuote, true) => "”",
                        (folio_core::model::QuoteType::SingleQuote, false) => "‘",
                        (folio_core::model::QuoteType::SingleQuote, true) => "’",
                    }
                    .to_owned(),
                )
            }
            Expr::Strong(strong) => Inline::Strong(self.inlines(strong.body(), depth + 1)?),
            Expr::Emph(emph) => Inline::Emph(self.inlines(emph.body(), depth + 1)?),
            Expr::Raw(raw) if !raw.block() => {
                let code = raw
                    .lines()
                    .map(|line| line.get().as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let mut attr = Attr::empty();
                if let Some(language) = raw.lang() {
                    attr.classes.push(language.get().to_string());
                }
                Inline::Code(attr, code)
            }
            Expr::Link(link) => {
                let url = link.get().to_string();
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str(url.clone())],
                    Target {
                        url,
                        title: String::new(),
                    },
                )
            }
            Expr::Label(label) => Inline::Span(
                Attr {
                    identifier: label.get().to_owned(),
                    ..Attr::empty()
                },
                Vec::new(),
            ),
            Expr::Ref(reference) => {
                let id = reference.target().to_owned();
                Inline::Cite(
                    vec![Citation {
                        id: id.clone(),
                        mode: CitationMode::NormalCitation,
                        prefix: Vec::new(),
                        suffix: Vec::new(),
                        note_number: 0,
                        hash: 0,
                    }],
                    vec![Inline::Str(format!("[{id}]"))],
                )
            }
            Expr::Equation(equation) => Inline::Math(
                if equation.block() {
                    MathType::DisplayMath
                } else {
                    MathType::InlineMath
                },
                normalize_math(&syntax_text(equation.body().to_untyped()))?,
            ),
            Expr::FuncCall(call) if call_name(call) == Some("link") => {
                return self.link_call(call, depth + 1);
            }
            Expr::FuncCall(call) if call_name(call) == Some("image") => {
                return self.image_call(call);
            }
            Expr::Content(content) => {
                return self.inlines(content.body(), depth + 1);
            }
            other => return Err(unsupported(other.to_untyped().text())),
        };
        Ok(vec![inline])
    }

    fn link_call(
        &mut self,
        call: ast::FuncCall<'_>,
        depth: usize,
    ) -> Result<Vec<Inline>, FormatError> {
        let mut url = None;
        let mut label = None;
        for arg in call.args().items() {
            if let ast::Arg::Pos(Expr::Str(value)) = arg {
                if url.is_none() {
                    url = Some(value.get().to_string());
                }
            } else if let ast::Arg::Pos(Expr::Content(content)) = arg {
                label = Some(self.inlines(content.body(), depth + 1)?);
            } else {
                return Err(unsupported(call.to_untyped().text()));
            }
        }
        let url = url.ok_or_else(|| unsupported(call.to_untyped().text()))?;
        Ok(vec![Inline::Link(
            Attr::empty(),
            label.unwrap_or_else(|| vec![Inline::Str(url.clone())]),
            Target {
                url,
                title: String::new(),
            },
        )])
    }

    fn image_call(&mut self, call: ast::FuncCall<'_>) -> Result<Vec<Inline>, FormatError> {
        let mut path = None;
        for arg in call.args().items() {
            match arg {
                ast::Arg::Pos(Expr::Str(value)) if path.is_none() => {
                    path = Some(value.get().to_string())
                }
                _ => return Err(unsupported(syntax_text(call.to_untyped()).as_str())),
            }
        }
        let uri = path.ok_or_else(|| unsupported(syntax_text(call.to_untyped()).as_str()))?;
        let target = match self.context.resolve(&uri).map_err(|error| {
            FormatError::new(
                "typst",
                format!("image resource could not be resolved: {error}"),
            )
        })? {
            ResolvedResource::Remote(reference) => Target {
                url: reference.uri,
                title: String::new(),
            },
            ResolvedResource::Embedded { asset, fragment } => {
                let logical_path = asset.logical_paths.first().cloned().ok_or_else(|| {
                    FormatError::new("typst", "resolved image has no logical media path")
                })?;
                self.media
                    .insert(asset.clone())
                    .map_err(|error| FormatError::new("typst", error.to_string()))?;
                self.media_references.push(MediaReference {
                    logical_path: logical_path.clone(),
                    digest: asset.digest,
                });
                Target {
                    url: match fragment {
                        Some(fragment) => format!("{logical_path}#{fragment}"),
                        None => logical_path,
                    },
                    title: String::new(),
                }
            }
        };
        Ok(vec![Inline::Image(Attr::empty(), Vec::new(), target)])
    }

    fn figure(&mut self, call: ast::FuncCall<'_>, depth: usize) -> Result<Block, FormatError> {
        let mut content = None;
        let mut caption = Caption {
            short: None,
            long: Vec::new(),
        };
        for arg in call.args().items() {
            match arg {
                ast::Arg::Pos(Expr::Content(block)) => {
                    content = Some(self.blocks(block.body(), depth + 1)?)
                }
                ast::Arg::Pos(Expr::FuncCall(image)) if call_name(image) == Some("image") => {
                    content = Some(vec![Block::Para(self.image_call(image)?)]);
                }
                ast::Arg::Named(named) if named.name().get().as_str() == "caption" => {
                    if let Expr::Content(block) = named.expr() {
                        caption.long = self.blocks(block.body(), depth + 1)?;
                    } else {
                        return Err(unsupported(call.to_untyped().text()));
                    }
                }
                _ => return Err(unsupported(call.to_untyped().text())),
            }
        }
        let content = content.ok_or_else(|| unsupported(call.to_untyped().text()))?;
        if caption.long.is_empty() {
            return Err(unsupported("figure without a caption"));
        }
        Ok(Block::Figure(Attr::empty(), caption, content))
    }

    fn table(&mut self, call: ast::FuncCall<'_>, _depth: usize) -> Result<Table, FormatError> {
        let mut columns = None;
        let mut values = Vec::new();
        for arg in call.args().items() {
            match arg {
                ast::Arg::Named(named) if named.name().get().as_str() == "columns" => {
                    if let Expr::Int(integer) = named.expr() {
                        columns = integer.get().try_into().ok();
                    } else {
                        return Err(unsupported(call.to_untyped().text()));
                    }
                }
                ast::Arg::Pos(Expr::Content(content)) => {
                    values.push(vec![Block::Plain(self.inlines(content.body(), 1)?)]);
                }
                _ => return Err(unsupported(call.to_untyped().text())),
            }
        }
        let column_count = columns.ok_or_else(|| unsupported(call.to_untyped().text()))?;
        if column_count == 0 || values.len() < column_count || values.len() % column_count != 0 {
            return Err(unsupported(call.to_untyped().text()));
        }
        let rows: Vec<Row> = values
            .chunks(column_count)
            .map(|cells| Row {
                attr: Attr::empty(),
                cells: cells
                    .iter()
                    .map(|blocks| Cell {
                        attr: Attr::empty(),
                        alignment: Alignment::Default,
                        row_span: 1,
                        column_span: 1,
                        blocks: blocks.clone(),
                    })
                    .collect(),
            })
            .collect();
        Ok(Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: (0..column_count)
                .map(|_| ColumnSpec {
                    alignment: Alignment::Default,
                    width: None,
                })
                .collect(),
            head: TableHead {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: rows,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        })
    }

    fn document_metadata(&mut self, rule: ast::SetRule<'_>) -> Result<(), FormatError> {
        let Expr::Ident(target) = rule.target() else {
            return Err(unsupported(rule.to_untyped().text()));
        };
        if target.get().as_str() != "document" {
            return Err(unsupported(rule.to_untyped().text()));
        }
        for arg in rule.args().items() {
            let ast::Arg::Named(named) = arg else {
                return Err(unsupported(rule.to_untyped().text()));
            };
            let key = named.name().get().to_string();
            let value = match named.expr() {
                Expr::Str(value) => value.get().to_string(),
                _ => return Err(unsupported(rule.to_untyped().text())),
            };
            let meta = MetaValue::Inlines(text_inlines(&value));
            if key == "author" {
                self.metadata.insert(key, MetaValue::List(vec![meta]));
            } else if matches!(key.as_str(), "title" | "date") {
                self.metadata.insert(key, meta);
            } else {
                return Err(unsupported(rule.to_untyped().text()));
            }
        }
        Ok(())
    }

    fn flush_paragraph(&mut self, paragraph: &mut Vec<Inline>, blocks: &mut Vec<Block>) {
        coalesce_text(paragraph);
        while matches!(paragraph.first(), Some(Inline::Space | Inline::SoftBreak)) {
            paragraph.remove(0);
        }
        while matches!(paragraph.last(), Some(Inline::Space | Inline::SoftBreak)) {
            paragraph.pop();
        }
        if !paragraph.is_empty() {
            blocks.push(Block::Para(std::mem::take(paragraph)));
        }
        self.quotes.clear();
    }

    fn check_depth(&self, depth: usize) -> Result<(), FormatError> {
        if depth > MAX_DEPTH {
            Err(FormatError::new(
                "typst",
                "document nesting exceeds the 128-level reader limit",
            ))
        } else {
            Ok(())
        }
    }
}

fn check_tree_limits(root: &typst_syntax::SyntaxNode) -> Result<(), FormatError> {
    let mut stack = vec![(root, 0usize)];
    let mut count = 0usize;
    while let Some((node, depth)) = stack.pop() {
        count += 1;
        if count > MAX_NODES {
            return Err(FormatError::new(
                "typst",
                "syntax tree exceeds the 200000-node reader limit",
            ));
        }
        if depth > MAX_DEPTH {
            return Err(FormatError::new(
                "typst",
                "syntax nesting exceeds the 128-level reader limit",
            ));
        }
        stack.extend(node.children().map(|child| (child, depth + 1)));
    }
    Ok(())
}

fn coalesce_text(inlines: &mut Vec<Inline>) {
    let mut output: Vec<Inline> = Vec::with_capacity(inlines.len());
    for inline in std::mem::take(inlines) {
        if let Inline::Str(text) = inline {
            if let Some(Inline::Str(previous)) = output.last_mut() {
                previous.push_str(&text);
            } else {
                output.push(Inline::Str(text));
            }
        } else {
            output.push(inline);
        }
    }
    *inlines = output;
}

fn text_inlines(text: &str) -> Vec<Inline> {
    let mut output = Vec::new();
    for (index, word) in text.split(' ').enumerate() {
        if index > 0 {
            output.push(Inline::Space);
        }
        if !word.is_empty() {
            output.push(Inline::Str(word.to_owned()));
        }
    }
    output
}

fn call_name(call: ast::FuncCall<'_>) -> Option<&str> {
    match call.callee() {
        Expr::Ident(name) => Some(name.get().as_str()),
        _ => None,
    }
}

fn syntax_text(node: &typst_syntax::SyntaxNode) -> String {
    let mut output = String::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current.children().len() == 0 {
            output.push_str(current.text());
        } else {
            stack.extend(current.children().rev());
        }
    }
    output
}

fn normalize_math(source: &str) -> Result<String, FormatError> {
    let source = source.trim();
    if source
        .chars()
        .any(|character| matches!(character, '#' | '$' | '%' | '&' | '{' | '}' | '\\'))
    {
        return Err(unsupported(source));
    }
    let mut output = String::with_capacity(source.len() + 8);
    let mut chars = source.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '^' || character == '_' {
            let Some(next) = chars.next() else {
                return Err(unsupported(source));
            };
            if !next.is_ascii_alphanumeric() {
                return Err(unsupported(source));
            }
            output.push(character);
            output.push('{');
            output.push(next);
            output.push('}');
        } else {
            output.push(character);
        }
    }
    Ok(output)
}

fn unsupported(source: &str) -> FormatError {
    let source = if source.is_empty() {
        "<unsupported expression>"
    } else {
        source
    };
    FormatError::new(
        "typst",
        format!("unsupported or unsafe Typst syntax: {source:?}"),
    )
}
