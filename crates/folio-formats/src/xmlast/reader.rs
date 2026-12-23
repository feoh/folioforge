//! Reader for Pandoc's XML representation of its document model.

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use crate::xml_tree::{Content, Element, parse, words};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColumnSpec, DiagnosticCode,
    Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    MediaReference, MetaValue, QuoteType, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::BTreeMap;

pub struct XmlAstReader;

impl Reader for XmlAstReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source =
            std::str::from_utf8(source).map_err(|e| FormatError::new("xml", e.to_string()))?;
        let limit = usize::try_from(context.max_input_bytes()).unwrap_or(usize::MAX);
        let source = normalize_source(
            source,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            "xml",
            limit,
        )
        .map_err(|message| FormatError::new("xml", message))?;
        let content = parse(&source, context.validation_limits())
            .map_err(|message| FormatError::new("xml", message))?;
        let mut reader = XmlAst {
            metadata: BTreeMap::new(),
            spaces: 0,
            max_spaces: context.validation_limits().max_nodes,
        };
        let blocks = reader
            .blocks(&content)
            .map_err(|message| FormatError::new("xml", message))?;
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        document.metadata = reader.metadata;
        document.blocks = blocks;
        load_images(&mut document, context).map_err(|message| FormatError::new("xml", message))?;
        Ok(document)
    }
}

struct XmlAst {
    metadata: BTreeMap<String, MetaValue>,
    /// Spaces that `count` attributes asked for.
    spaces: usize,
    max_spaces: usize,
}

type Result<T, E = String> = std::result::Result<T, E>;

/// Load the images that the document shows. Those that are missing or not
/// allowed are left out with a warning.
fn load_images(document: &mut Document, context: &mut ConversionContext) -> Result<()> {
    let mut urls = Vec::new();
    crate::xml_doc::visit_images(&document.blocks, &mut |target| {
        urls.push(target.url.clone());
    });
    for url in urls {
        let asset = match context.resolve(&url) {
            Ok(ResolvedResource::Embedded { asset, .. }) => asset,
            Ok(ResolvedResource::Remote(_)) => continue,
            Err(error)
                if matches!(
                    error.code,
                    DiagnosticCode::ResourceNotFound | DiagnosticCode::ResourceDenied
                ) =>
            {
                context.warn(error.code, error.message, error.cause);
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        let digest = asset.digest;
        let logical_path = asset
            .logical_paths
            .first()
            .cloned()
            .ok_or("resolved image has no logical media path")?;
        document
            .media
            .insert(asset)
            .map_err(|error| error.to_string())?;
        document.media_references.push(MediaReference {
            logical_path,
            digest,
        });
    }
    Ok(())
}

fn is_blank(text: &str) -> bool {
    text.trim_matches([' ', '\t', '\n', '\r']).is_empty()
}

fn unexpected(element: &Element, place: &str) -> String {
    format!("unexpected element \"{}\" in {place}", element.name)
}

/// The elements where only blank text may stand between them.
fn elements<'a>(content: &'a [Content], place: &str) -> Result<Vec<&'a Element>> {
    content
        .iter()
        .filter_map(|content| match content {
            Content::Element(element) => Some(Ok(element)),
            Content::Text(text) if is_blank(text) => None,
            Content::Text(_) => Some(Err(format!("text outside of inline context in {place}"))),
        })
        .collect()
}

/// Split off the first element if it has this name. Blank text before it is
/// dropped either way.
fn split_first<'a>(content: &'a [Content], name: &str) -> (Option<&'a Element>, &'a [Content]) {
    let blank = content
        .iter()
        .take_while(|content| matches!(content, Content::Text(text) if is_blank(text)))
        .count();
    match content.get(blank) {
        Some(Content::Element(element)) if element.name == name => {
            (Some(element), &content[blank + 1..])
        }
        _ => (None, &content[blank..]),
    }
}

/// Names that XML does not allow are written with `_xHHHH_` escapes.
fn unescape_name(name: &str) -> String {
    let mut output = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(start) = rest.find("_x") {
        output.push_str(&rest[..start]);
        let escape = &rest[start..];
        let character = escape
            .get(2..6)
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .filter(|_| escape[6..].starts_with('_'))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .and_then(char::from_u32);
        if let Some(character) = character {
            output.push(character);
            rest = &escape[7..];
        } else {
            output.push_str("_x");
            rest = &escape[2..];
        }
    }
    output.push_str(rest);
    output
}

/// Attributes other than those that belong to the constructor itself.
fn attr(element: &Element, own: &[&str]) -> Attr {
    let mut attr = Attr::empty();
    for (name, value) in &element.attributes {
        let name = name.rsplit(':').next().unwrap_or(name);
        match name {
            "id" => value.clone_into(&mut attr.identifier),
            "class" => attr.classes = value.split_whitespace().map(str::to_owned).collect(),
            _ if own.contains(&name) => {}
            _ => attr.key_values.push((unescape_name(name), value.clone())),
        }
    }
    attr
}

fn number(element: &Element, name: &str, default: i64) -> i64 {
    element
        .attribute(name)
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(default)
}

fn alignment(element: &Element) -> Alignment {
    match element.value("alignment") {
        "AlignLeft" => Alignment::Left,
        "AlignRight" => Alignment::Right,
        "AlignCenter" => Alignment::Center,
        _ => Alignment::Default,
    }
}

fn list_attributes(element: &Element) -> ListAttributes {
    ListAttributes {
        start: number(element, "start", 1),
        style: match element.value("number-style") {
            "Example" => ListNumberStyle::Example,
            "Decimal" => ListNumberStyle::Decimal,
            "LowerRoman" => ListNumberStyle::LowerRoman,
            "UpperRoman" => ListNumberStyle::UpperRoman,
            "LowerAlpha" => ListNumberStyle::LowerAlpha,
            "UpperAlpha" => ListNumberStyle::UpperAlpha,
            _ => ListNumberStyle::DefaultStyle,
        },
        delimiter: match element.value("number-delim") {
            "Period" => ListNumberDelimiter::Period,
            "OneParen" => ListNumberDelimiter::OneParen,
            "TwoParens" => ListNumberDelimiter::TwoParens,
            _ => ListNumberDelimiter::DefaultDelim,
        },
    }
}

impl XmlAst {
    fn blocks(&mut self, content: &[Content]) -> Result<Vec<Block>> {
        let mut blocks = Vec::new();
        for element in elements(content, "blocks")? {
            blocks.push(match element.name.as_str() {
                "Pandoc" | "blocks" => {
                    blocks.extend(self.blocks(&element.children)?);
                    continue;
                }
                "meta" => {
                    let entries = self.entries(element)?;
                    self.metadata.extend(entries);
                    continue;
                }
                "Para" => Block::Para(self.inlines(&element.children)?),
                "Plain" => Block::Plain(self.inlines(&element.children)?),
                "LineBlock" => Block::LineBlock(
                    element
                        .named("line")
                        .map(|line| self.inlines(&line.children))
                        .collect::<Result<_>>()?,
                ),
                "CodeBlock" => Block::CodeBlock(attr(element, &[]), element.text()),
                "RawBlock" => Block::RawBlock(element.value("format").to_owned(), element.text()),
                "BlockQuote" => Block::BlockQuote(self.blocks(&element.children)?),
                "BulletList" => Block::BulletList(self.items(element)?),
                "OrderedList" => Block::OrderedList(list_attributes(element), self.items(element)?),
                "DefinitionList" => Block::DefinitionList(
                    element
                        .named("item")
                        .map(|item| self.definition(item))
                        .collect::<Result<_>>()?,
                ),
                "Header" => Block::Header(
                    number(element, "level", 1),
                    attr(element, &["level"]),
                    self.inlines(&element.children)?,
                ),
                "HorizontalRule" => Block::HorizontalRule,
                "Div" => Block::Div(attr(element, &[]), self.blocks(&element.children)?),
                "Figure" => {
                    let (caption, content) = split_first(&element.children, "Caption");
                    Block::Figure(
                        attr(element, &[]),
                        self.caption(caption)?,
                        self.blocks(content)?,
                    )
                }
                // A table without column specifications is not a table.
                "Table" => match self.table(element)? {
                    Some(table) => table,
                    None => continue,
                },
                _ => return Err(unexpected(element, "blocks")),
            });
        }
        Ok(blocks)
    }

    fn items(&mut self, element: &Element) -> Result<Vec<Vec<Block>>> {
        element
            .named("item")
            .map(|item| self.blocks(&item.children))
            .collect()
    }

    fn definition(&mut self, item: &Element) -> Result<(Vec<Inline>, Vec<Vec<Block>>)> {
        let definitions = item
            .named("def")
            .map(|definition| self.blocks(&definition.children))
            .collect::<Result<_>>()?;
        Ok((self.all_inlines(item, "term")?, definitions))
    }

    /// The content of every child with this name.
    fn all_inlines(&mut self, element: &Element, name: &str) -> Result<Vec<Inline>> {
        let mut inlines = Vec::new();
        for child in element.named(name) {
            inlines.extend(self.inlines(&child.children)?);
        }
        Ok(inlines)
    }

    fn caption(&mut self, element: Option<&Element>) -> Result<Caption> {
        let content = element.map_or(&[][..], |element| &element.children);
        let (short, long) = split_first(content, "ShortCaption");
        Ok(Caption {
            short: short
                .map(|short| self.inlines(&short.children))
                .transpose()?,
            long: self.blocks(long)?,
        })
    }

    fn table(&mut self, element: &Element) -> Result<Option<Block>> {
        let specifications = element.child("colspecs");
        let columns = specifications
            .into_iter()
            .flat_map(|specifications| specifications.named("ColSpec"))
            .map(|column| ColumnSpec {
                alignment: alignment(column),
                width: column
                    .attribute("col-width")
                    .and_then(|width| width.trim().parse().ok())
                    .filter(|width: &f64| width.is_finite() && *width > 0.0),
            })
            .collect();
        let head = element.child("TableHead");
        let foot = element.child("TableFoot");
        let section_attr = |section: Option<&Element>| {
            section.map_or_else(Attr::empty, |section| attr(section, &[]))
        };
        let table = Table {
            attr: attr(element, &[]),
            caption: self.caption(element.child("Caption"))?,
            columns,
            head: TableHead {
                attr: section_attr(head),
                rows: self.rows(head)?,
            },
            bodies: element
                .named("TableBody")
                .map(|body| {
                    Ok(TableBody {
                        attr: attr(body, &["row-head-columns"]),
                        row_head_columns: number(body, "row-head-columns", 0),
                        intermediate_head: self.rows(body.named("header"))?,
                        body_rows: self.rows(body.named("body"))?,
                    })
                })
                .collect::<Result<_>>()?,
            foot: TableFoot {
                attr: section_attr(foot),
                rows: self.rows(foot)?,
            },
        };
        Ok(specifications.map(|_| Block::Table(Box::new(table))))
    }

    fn rows<'a>(&mut self, sections: impl IntoIterator<Item = &'a Element>) -> Result<Vec<Row>> {
        let mut rows = Vec::new();
        for section in sections {
            for row in section.named("Row") {
                let cells = row
                    .named("Cell")
                    .map(|cell| {
                        Ok(Cell {
                            attr: attr(cell, &["alignment", "row-span", "col-span"]),
                            alignment: alignment(cell),
                            row_span: number(cell, "row-span", 1),
                            column_span: number(cell, "col-span", 1),
                            blocks: self.blocks(&cell.children)?,
                        })
                    })
                    .collect::<Result<_>>()?;
                rows.push(Row {
                    attr: attr(row, &[]),
                    cells,
                });
            }
        }
        Ok(rows)
    }

    fn inlines(&mut self, content: &[Content]) -> Result<Vec<Inline>> {
        let mut inlines = Vec::new();
        for content in content {
            match content {
                Content::Text(text) => inlines.extend(words(text)),
                Content::Element(element) if element.name == "Space" => {
                    let count = usize::try_from(number(element, "count", 1)).unwrap_or(0);
                    self.spaces = self.spaces.saturating_add(count);
                    if self.spaces > self.max_spaces {
                        return Err(format!("more than {} spaces", self.max_spaces));
                    }
                    inlines.extend(std::iter::repeat_n(Inline::Space, count));
                }
                Content::Element(element) if element.name == "Cite" => {
                    let (citations, content) = split_first(&element.children, "citations");
                    let content = self.inlines(content)?;
                    match citations {
                        Some(citations) => {
                            inlines.push(Inline::Cite(self.citations(citations)?, content));
                        }
                        None => inlines.extend(content),
                    }
                }
                Content::Element(element) => inlines.push(self.inline(element)?),
            }
        }
        Ok(inlines)
    }

    fn inline(&mut self, element: &Element) -> Result<Inline> {
        let content = &element.children;
        let value = |name: &str| element.value(name).to_owned();
        Ok(match element.name.as_str() {
            "Str" => Inline::Str(value("content")),
            "SoftBreak" => Inline::SoftBreak,
            "LineBreak" => Inline::LineBreak,
            "Emph" => Inline::Emph(self.inlines(content)?),
            "Underline" => Inline::Underline(self.inlines(content)?),
            "Strong" => Inline::Strong(self.inlines(content)?),
            "Strikeout" => Inline::Strikeout(self.inlines(content)?),
            "Superscript" => Inline::Superscript(self.inlines(content)?),
            "Subscript" => Inline::Subscript(self.inlines(content)?),
            "SmallCaps" => Inline::SmallCaps(self.inlines(content)?),
            "Quoted" => {
                let kind = match element.value("quote-type") {
                    "SingleQuote" => QuoteType::SingleQuote,
                    _ => QuoteType::DoubleQuote,
                };
                Inline::Quoted(kind, self.inlines(content)?)
            }
            "Math" => {
                let kind = match element.value("math-type") {
                    "DisplayMath" => MathType::DisplayMath,
                    _ => MathType::InlineMath,
                };
                Inline::Math(kind, element.text())
            }
            "Code" => Inline::Code(attr(element, &[]), element.text()),
            "RawInline" => Inline::RawInline(value("format"), element.text()),
            "Link" => Inline::Link(
                attr(element, &["href", "title"]),
                self.inlines(content)?,
                Target {
                    url: value("href"),
                    title: value("title"),
                },
            ),
            "Image" => Inline::Image(
                attr(element, &["src", "title"]),
                self.inlines(content)?,
                Target {
                    url: value("src"),
                    title: value("title"),
                },
            ),
            "Span" => Inline::Span(attr(element, &[]), self.inlines(content)?),
            "Note" => Inline::Note(self.blocks(content)?),
            _ => return Err(unexpected(element, "inline context")),
        })
    }

    fn citations(&mut self, element: &Element) -> Result<Vec<Citation>> {
        element
            .named("Citation")
            .map(|citation| {
                Ok(Citation {
                    id: citation.value("id").to_owned(),
                    prefix: self.all_inlines(citation, "prefix")?,
                    suffix: self.all_inlines(citation, "suffix")?,
                    mode: match citation.value("mode") {
                        "AuthorInText" => CitationMode::AuthorInText,
                        "SuppressAuthor" => CitationMode::SuppressAuthor,
                        _ => CitationMode::NormalCitation,
                    },
                    note_number: number(citation, "note-num", 0),
                    hash: number(citation, "hash", 0),
                })
            })
            .collect()
    }

    /// Entries that have a key and a value.
    fn entries(&mut self, element: &Element) -> Result<BTreeMap<String, MetaValue>> {
        let mut entries = BTreeMap::new();
        for entry in element.named("entry") {
            let Some(key) = entry.attribute("key") else {
                continue;
            };
            let value = match elements(&entry.children, "metadata")?.first() {
                Some(value) => self.meta_value(value)?,
                None => None,
            };
            if let Some(value) = value {
                entries.insert(key.to_owned(), value);
            }
        }
        Ok(entries)
    }

    /// A map without entries counts as missing.
    fn meta_value(&mut self, element: &Element) -> Result<Option<MetaValue>> {
        Ok(Some(match element.name.as_str() {
            "MetaBool" => MetaValue::Bool(element.value("value") == "true"),
            "MetaString" => MetaValue::String(element.own_text()),
            "MetaInlines" => MetaValue::Inlines(self.inlines(&element.children)?),
            "MetaBlocks" => MetaValue::Blocks(self.blocks(&element.children)?),
            "MetaList" => {
                let mut values = Vec::new();
                for value in elements(&element.children, "metadata")? {
                    values.extend(self.meta_value(value)?);
                }
                MetaValue::List(values)
            }
            "MetaMap" => {
                let entries = self.entries(element)?;
                if entries.is_empty() {
                    return Ok(None);
                }
                MetaValue::Map(entries)
            }
            _ => return Err(unexpected(element, "metadata")),
        }))
    }
}
