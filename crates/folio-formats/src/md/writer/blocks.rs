//! Block rendering for every Markdown-family dialect.
use super::html;
use super::{MAX_DEPTH, Renderer, Variant, escape};
use crate::layout::{
    Doc, Node, blankline, blanklines, blocks as shape, cat, cr, hang, nest, prefixed, space, text,
};
use crate::registry::FormatError;
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
};

pub(super) fn is_empty_attr(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
}

/// Raw content in the writer's own family passes through.
pub(super) fn is_markdown(format: &str, variant: Variant) -> bool {
    let format = format.to_ascii_lowercase();
    format == "markdown"
        || (variant != Variant::CommonMark && format.starts_with("markdown_"))
        || (variant != Variant::Markdown && (format.starts_with("commonmark") || format == "gfm"))
}

pub(super) fn is_html(format: &str) -> bool {
    ["html", "html4", "html5"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

pub(super) fn is_tex(format: &str) -> bool {
    ["tex", "latex"]
        .iter()
        .any(|name| format.eq_ignore_ascii_case(name))
}

fn longest_run(source: &str, mark: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in source.chars() {
        current = if ch == mark { current + 1 } else { 0 };
        longest = longest.max(current);
    }
    longest
}

/// Number of divs inside, by which an outer fence is longer.
fn div_count(blocks: &[Block], budget: usize) -> usize {
    if budget == 0 {
        return 0;
    }
    let of = |blocks: &[Block]| div_count(blocks, budget - 1);
    blocks
        .iter()
        .map(|block| match block {
            Block::Div(_, inner) => 1 + of(inner),
            Block::BlockQuote(inner) => of(inner),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items.iter().map(|item| of(item)).sum()
            }
            Block::DefinitionList(items) => items
                .iter()
                .flat_map(|(_, definitions)| definitions)
                .map(|definition| of(definition))
                .sum(),
            Block::Figure(_, _, content) => of(content),
            _ => 0,
        })
        .sum()
}

/// Names the reference highlighter knows beyond `reference_language`; its
/// fences put a space before a known language only.
const FURTHER_LANGUAGES: &[&str] = &[
    "1",
    "2",
    "3",
    "actionscript",
    "ado",
    "adoc",
    "apache",
    "as",
    "c#",
    "c++",
    "cbl",
    "cfg",
    "cjs",
    "cl",
    "cljc",
    "cls",
    "cmakelists.txt",
    "cob",
    "commonlisp",
    "conf",
    "cr",
    "cts",
    "cu",
    "debiancontrol",
    "di",
    "djangotemplate",
    "do",
    "dosbat",
    "dtx",
    "ebuild",
    "elixireex",
    "elixirheex",
    "eps",
    "erb",
    "f",
    "f03",
    "for",
    "fortranfixed",
    "fortranfree",
    "frag",
    "fsi",
    "fsx",
    "gcc",
    "gd",
    "gdscript",
    "gemspec",
    "gnuassembler",
    "handlebars",
    "hbs",
    "hh",
    "hx",
    "hxx",
    "idr",
    "inc",
    "ino",
    "isocpp",
    "j2",
    "javascriptreact",
    "jinja2",
    "literatecurry",
    "literatehaskell",
    "log",
    "logfile",
    "ltx",
    "mandoc",
    "metafont",
    "mips",
    "mjs",
    "mod",
    "modula2",
    "modula3",
    "mts",
    "nasm",
    "objective-c",
    "objectivec",
    "objectivecpp",
    "ocaml",
    "ocamllex",
    "ocamlyacc",
    "org",
    "orgmode",
    "pde",
    "php",
    "pm",
    "povray",
    "pro",
    "ps",
    "purs",
    "pyi",
    "pyw",
    "qmd",
    "rake",
    "rdf",
    "rdoc",
    "rej",
    "relaxng",
    "relaxngcompact",
    "rest",
    "rmarkdown",
    "rmd",
    "rss",
    "spdxcomments",
    "sqlmysql",
    "sqlpostgresql",
    "sty",
    "svh",
    "tk",
    "tlaplus",
    "todo",
    "vert",
    "vhd",
    "xorg",
    "xsd",
    "xsl",
    "y",
    "yacc",
    "yy",
];

fn is_known_language(class: &str) -> bool {
    let name = class.strip_prefix('.').unwrap_or(class).to_lowercase();
    crate::highlight::reference_language(&name).is_some()
        || FURTHER_LANGUAGES.binary_search(&name.as_str()).is_ok()
}

/// Whether every item starts with plain text, looking into nested lists.
fn is_tight(items: &[Vec<Block>]) -> bool {
    items.iter().all(|item| match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(inner) | Block::OrderedList(_, inner)) => is_tight(inner),
        _ => false,
    })
}

/// Contents that continue a line after a list marker: a quote mark is printed
/// beside the marker, while an indented table starts on the next line.
fn begin_beside(mut contents: Doc, blocks: &[Block]) -> Doc {
    match (blocks.first(), contents.nodes_mut().first()) {
        (Some(Block::BlockQuote(_)), Some(Node::Prefixed(prefix, _))) => {
            cat![prefix.clone(), contents]
        }
        (Some(Block::Table(_)), Some(Node::Prefixed(..))) => cat![cr(), contents],
        _ => contents,
    }
}

impl Renderer<'_> {
    /// Render a block sequence, keeping adjacent lists and code apart.
    pub(super) fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        self.blocks_in(blocks, 0..blocks.len())
    }

    /// Render part of a block sequence, with what follows it in view.
    pub(super) fn blocks_in(
        &mut self,
        blocks: &[Block],
        range: std::ops::Range<usize>,
    ) -> Result<Doc, FormatError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error(format!(
                "block nesting exceeds the writer limit of {MAX_DEPTH}"
            )));
        }
        self.depth += 1;
        let mut out = Doc::default();
        for (index, block) in blocks.iter().enumerate().take(range.end).skip(range.start) {
            let next = blocks.get(index + 1);
            let part = match (block, next) {
                // Text before a list or other block still needs its blank line,
                // except inside an item, where both stay tight.
                (Block::Plain(inlines), Some(next))
                    if !self.in_list && !matches!(next, Block::RawBlock(..)) =>
                {
                    self.paragraph(inlines)?
                }
                _ => self.block(block)?,
            };
            let written = !part.is_empty();
            out.push(part);
            if written
                && matches!(block, Block::RawBlock(format, _)
                if !self.fences_raw(format) && self.variant != Variant::Markua)
                && next.is_some_and(|next| !matches!(next, Block::RawBlock(..) | Block::Plain(_)))
            {
                out.push(blankline());
            }
            if let Some(next) = next
                && self.needs_separator(block, next)
            {
                out.push(cat![self.separator(), blankline()]);
            }
        }
        self.depth -= 1;
        Ok(out)
    }

    fn needs_separator(&self, block: &Block, next: &Block) -> bool {
        if self.variant == Variant::Markua {
            return false;
        }
        match (block, next) {
            (Block::BulletList(_), Block::BulletList(_))
            | (Block::OrderedList(..), Block::OrderedList(..))
            | (Block::DefinitionList(_), Block::DefinitionList(_)) => true,
            (
                Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_),
                Block::CodeBlock(attr, _),
            ) => self.indents_code(attr),
            _ => false,
        }
    }

    fn separator(&self) -> Doc {
        text(if self.on("raw_html") {
            "<!-- -->"
        } else {
            "&nbsp;"
        })
    }

    fn block(&mut self, block: &Block) -> Result<Doc, FormatError> {
        Ok(match block {
            Block::Plain(inlines) => cat![self.lead(inlines)?, cr()],
            Block::Para(inlines) => self.paragraph(inlines)?,
            Block::LineBlock(lines) => self.line_block(lines)?,
            Block::CodeBlock(attr, code) => self.code_block(attr, code),
            Block::RawBlock(format, raw) => self.raw_block(format, raw),
            Block::BlockQuote(inner) => {
                let outer = std::mem::replace(&mut self.in_list, false);
                let contents = self.blocks(inner)?;
                self.in_list = outer;
                let contents = contents.chomp();
                if contents.is_empty() {
                    return Ok(cat!["> ", blankline()]);
                }
                // The break that opens such a block is kept.
                let markua = self.variant == Variant::Markua;
                let opens_blank = match inner.first() {
                    Some(Block::DefinitionList(_)) => self.on("definition_lists") || markua,
                    Some(Block::CodeBlock(..)) => markua,
                    Some(Block::Para(inlines) | Block::Plain(inlines)) => {
                        markua && matches!(inlines.first(), Some(Inline::Image(..)))
                    }
                    _ => false,
                };
                let contents = if opens_blank {
                    cat![Node::Text(String::new()), contents]
                } else {
                    contents
                };
                cat![prefixed("> ", contents), blankline()]
            }
            Block::BulletList(items) => self.bullet_list(items)?,
            Block::OrderedList(attributes, items) => self.ordered_list(*attributes, items)?,
            Block::DefinitionList(items) => self.definition_list(items)?,
            Block::Header(level, attr, inlines) => self.header(*level, attr, inlines)?,
            Block::HorizontalRule => {
                let rule = if self.variant == Variant::Markua {
                    "* * *".to_owned()
                } else {
                    "-".repeat(self.options.columns.max(3))
                };
                cat![blankline(), rule, blankline()]
            }
            Block::Table(table) => self.table(table)?,
            Block::Figure(attr, caption, content) => self.figure(attr, caption, content)?,
            Block::Div(attr, inner) => self.div(attr, inner)?,
        })
    }

    fn paragraph(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let contents = self.lead(inlines)?;
        Ok(if contents.is_empty() {
            contents
        } else {
            cat![contents, blankline()]
        })
    }

    /// Inlines that start a line, escaped so they do not read as a block.
    fn lead(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let inlines = shape::trim_inlines(inlines);
        let mut contents = self.inlines(inlines)?;
        let first_line = contents.render(None);
        let first_line = first_line.split('\n').next().unwrap_or_default();
        let marker = escape::ordered_marker_length(first_line);
        if let Some(length) = marker {
            if self.variant == Variant::Markua {
                escape::drop_text(&mut contents, length);
                contents.trim_start();
            } else {
                let escaped = escape::escape_marker(&first_line[..length]);
                escape::drop_text(&mut contents, length);
                contents = cat![escaped, contents];
            }
        } else if self.variant != Variant::Markua {
            let mut chars = first_line.chars();
            let first = chars.next();
            let alone = chars.next().is_none_or(|ch| ch == ' ');
            let special = match first {
                Some('+' | '-') => alone,
                Some('%') => {
                    alone && self.on("pandoc_title_block") && self.on("all_symbols_escapable")
                }
                _ => false,
            };
            if special {
                contents = cat!["\\", contents];
            }
        }
        Ok(contents)
    }

    fn line_block(&mut self, lines: &[Vec<Inline>]) -> Result<Doc, FormatError> {
        if lines.is_empty() {
            return Ok(Doc::default());
        }
        if self.on("line_blocks") {
            let mut out = Doc::default();
            for line in lines {
                let contents = self.inlines(line)?;
                out.push(if contents.is_empty() {
                    cat!["| ", cr()]
                } else {
                    cat![hang(2, "| ", contents), cr()]
                });
            }
            return Ok(cat![out, blankline()]);
        }
        let mut inlines = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                inlines.push(Inline::LineBreak);
            }
            inlines.extend(line.iter().cloned());
        }
        let contents = self.inlines(&inlines)?;
        Ok(cat![contents, blankline()])
    }

    // Code and raw blocks

    fn indents_code(&self, attr: &Attr) -> bool {
        self.variant != Variant::Markua
            && (is_empty_attr(attr)
                || !(self.variant == Variant::CommonMark
                    || self.on("backtick_code_blocks")
                    || self.on("fenced_code_blocks")))
    }

    fn code_block(&mut self, attr: &Attr, code: &str) -> Doc {
        if self.indents_code(attr) {
            let code = code.trim_matches('\n');
            let mut out = Doc::default();
            for (index, line) in code.split('\n').enumerate() {
                if index > 0 {
                    out.push(Node::NewLine);
                }
                if !line.is_empty() {
                    out.push(format!("    {line}"));
                }
            }
            return cat![out, blankline()];
        }
        let mark = if self.variant == Variant::Markdown && !self.on("backtick_code_blocks") {
            '~'
        } else {
            '`'
        };
        let run = code
            .lines()
            .map(|line| {
                let line = line.trim();
                if line.chars().all(|ch| ch == mark) {
                    line.len()
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0);
        let fence = mark.to_string().repeat(3.max(run + 1));
        let (before, info) = if self.variant == Variant::Markua {
            (
                cat![blankline(), self.markua_attr(attr), cr()],
                String::new(),
            )
        } else {
            (Doc::default(), self.fence_info(attr))
        };
        let mut out = cat![before, fence.as_str(), info, cr()];
        if !code.is_empty() {
            out.push(text(code));
            out.push(cr());
        }
        cat![out, fence, blankline()]
    }

    fn fence_info(&self, attr: &Attr) -> String {
        if self.on("fenced_code_attributes") || self.on("attributes") {
            return match (attr.classes.as_slice(), attr.identifier.is_empty()) {
                ([class], true) if attr.key_values.is_empty() => format!(" {class}"),
                _ => format!(
                    " {}",
                    escape::attributes(attr, &self.options.identifier_prefix)
                ),
            };
        }
        match attr.classes.iter().find(|class| is_known_language(class)) {
            Some(language) => format!(" {language}"),
            None => attr.classes.first().cloned().unwrap_or_default(),
        }
    }

    /// Whether raw content is kept only through the `raw_attribute` syntax.
    fn fences_raw(&self, format: &str) -> bool {
        self.on("raw_attribute")
            && !is_markdown(format, self.variant)
            && !(is_html(format) && self.on("raw_html"))
            && !(is_tex(format) && self.on("raw_tex"))
    }

    fn raw_block(&mut self, format: &str, raw: &str) -> Doc {
        let content = raw.trim_end_matches('\n');
        let newlines = raw.len() - content.len();
        if self.variant == Variant::Markua {
            return if format == "markua" {
                cat![text(content), cr()]
            } else {
                Doc::default()
            };
        }
        let end = match newlines {
            _ if self.variant == Variant::CommonMark => blankline(),
            0 => cr(),
            count => blanklines(count),
        };
        if is_markdown(format, self.variant) {
            let end = if newlines > 0 { blankline() } else { end };
            return cat![text(content), end];
        }
        if is_html(format) && self.on("raw_html") {
            // CommonMark writes a trailing blank line as a reference.
            let raw = if self.variant == Variant::CommonMark && newlines > 1 {
                raw.to_owned()
            } else {
                content.to_owned()
            };
            let raw = if self.on("markdown_attribute") {
                html::with_markdown_attribute(&raw)
            } else {
                raw
            };
            return cat![self.html_block(&raw), end];
        }
        if is_tex(format) && self.on("raw_tex") {
            return cat![text(content), end];
        }
        if self.on("raw_attribute") {
            let fence = "`".repeat(3.max(longest_run(content, '`') + 1));
            return cat![
                format!("{fence}{{={format}}}"),
                cr(),
                text(content),
                if newlines > 1 {
                    blanklines(newlines - 1)
                } else {
                    cr()
                },
                fence,
                cr(),
            ];
        }
        Doc::default()
    }

    // Lists

    fn bullet_list(&mut self, items: &[Vec<Block>]) -> Result<Doc, FormatError> {
        let marker = if self.variant == Variant::Markua {
            "* "
        } else {
            "- "
        };
        let tight = is_tight(items);
        let mut out = Doc::default();
        for item in items {
            let contents = self.item(item)?;
            out.push(self.list_item(marker, item, contents, tight));
        }
        Ok(cat![out, blankline()])
    }

    fn item(&mut self, item: &[Block]) -> Result<Doc, FormatError> {
        let outer = std::mem::replace(&mut self.in_list, true);
        let task = self
            .on("task_lists")
            .then(|| match item.first() {
                Some(Block::Plain(inlines) | Block::Para(inlines)) => shape::task_item(inlines),
                _ => None,
            })
            .flatten();
        let contents = if let Some((done, rest)) = task {
            let mut blocks = item.to_vec();
            if let Some(Block::Plain(inlines) | Block::Para(inlines)) = blocks.first_mut() {
                *inlines = rest.to_vec();
            }
            cat![
                if done { "[x]" } else { "[ ]" },
                space(),
                self.blocks(&blocks)?
            ]
        } else {
            self.blocks(item)?
        };
        self.in_list = outer;
        Ok(contents)
    }

    fn list_item(&self, marker: &str, item: &[Block], contents: Doc, tight: bool) -> Doc {
        let contents = contents.chomp();
        // Markua puts attributes and fences on a line of their own.
        let contents = if self.variant == Variant::Markua {
            match item.first() {
                Some(Block::Header(_, attr, _)) if is_empty_attr(attr) => cat![cr(), contents],
                Some(Block::BlockQuote(_)) => begin_beside(contents, item),
                _ => contents,
            }
        } else {
            begin_beside(contents, item)
        };
        cat![
            hang(marker.len(), marker, contents),
            if tight { cr() } else { blankline() },
        ]
    }

    fn ordered_list(
        &mut self,
        attributes: ListAttributes,
        items: &[Vec<Block>],
    ) -> Result<Doc, FormatError> {
        let markua = self.variant == Variant::Markua;
        let commonmark = self.variant == Variant::CommonMark;
        let fancy = self.on("fancy_lists") || markua;
        let attributes = ListAttributes {
            start: if self.on("startnum") || commonmark || markua {
                attributes.start
            } else {
                1
            },
            style: if fancy {
                attributes.style
            } else {
                ListNumberStyle::Decimal
            },
            delimiter: match attributes.delimiter {
                delimiter if self.on("fancy_lists") => delimiter,
                ListNumberDelimiter::OneParen | ListNumberDelimiter::TwoParens
                    if commonmark || markua =>
                {
                    ListNumberDelimiter::OneParen
                }
                _ => ListNumberDelimiter::Period,
            },
        };
        let tight = is_tight(items);
        let mut out = Doc::default();
        for (marker, item) in shape::list_markers(attributes, items.len())
            .into_iter()
            .zip(items)
        {
            let gap = if markua {
                1
            } else {
                self.tab_stop().saturating_sub(marker.len()).max(1)
            };
            let marker = format!("{marker}{}", " ".repeat(gap));
            let contents = self.item(item)?;
            out.push(self.list_item(&marker, item, contents, tight));
        }
        Ok(cat![out, blankline()])
    }

    fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
    ) -> Result<Doc, FormatError> {
        let native = self.on("definition_lists") || self.variant == Variant::Markua;
        let outer = std::mem::replace(&mut self.in_list, native);
        let mut out = Doc::default();
        for (term, definitions) in items {
            let label = self.lead(term)?;
            if native {
                let tight = matches!(
                    definitions.first().and_then(|blocks| blocks.first()),
                    Some(Block::Plain(_))
                );
                out.push(label);
                out.push(if tight { cr() } else { blankline() });
                for definition in definitions {
                    let contents = self.blocks(definition)?.chomp();
                    out.push(hang(2, ": ", begin_beside(contents, definition)));
                    out.push(if tight { cr() } else { blankline() });
                }
                out.push(blankline());
            } else {
                out.push(cat![label, "  ", Node::NewLine]);
                for definition in definitions {
                    out.push(self.blocks(definition)?);
                    out.push(blankline());
                }
            }
        }
        self.in_list = outer;
        let before = if native { blankline() } else { Doc::default() };
        Ok(cat![before, out, blankline()])
    }

    // Headings

    fn header(&mut self, level: i64, attr: &Attr, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let level = usize::try_from(level).unwrap_or(1).clamp(1, 1024);
        let automatic = self.automatic_identifier(inlines, &attr.identifier);
        let keeps_breaks =
            self.variant == Variant::CommonMark && level < 3 && shape::contains_line_break(inlines);
        let flattened;
        let inlines = if keeps_breaks {
            inlines
        } else {
            flattened = inlines
                .iter()
                .map(|inline| match inline {
                    Inline::LineBreak | Inline::SoftBreak => Inline::Space,
                    other => other.clone(),
                })
                .collect::<Vec<_>>();
            &flattened
        };
        let contents = self.inlines(inlines)?.nowrap();
        let setext = level < 3 && self.options.markup.setext_headings;
        let plain = attr.classes.is_empty() && attr.key_values.is_empty();
        let implied = plain && automatic;
        let suffix = if self.variant == Variant::Markua && setext {
            escape::markua_attributes(attr, &self.options.identifier_prefix)
        } else if is_empty_attr(attr) || implied || self.variant == Variant::Markua {
            String::new()
        } else if self.on("header_attributes") || self.on("attributes") {
            format!(
                " {}",
                escape::attributes(attr, &self.options.identifier_prefix)
            )
        } else if self.on("mmd_header_identifiers") {
            format!(" [{}]", attr.identifier)
        } else {
            String::new()
        };
        if keeps_breaks || setext {
            let mark = if level == 1 { "=" } else { "-" };
            let width = contents.offset();
            let suffix = if setext { suffix } else { String::new() };
            return Ok(cat![
                contents,
                suffix,
                cr(),
                mark.repeat(width),
                blankline()
            ]);
        }
        let before = if self.variant == Variant::Markua && !is_empty_attr(attr) {
            cat![self.markua_attr(attr), cr()]
        } else {
            Doc::default()
        };
        Ok(cat![
            before,
            "#".repeat(level),
            " ",
            contents,
            suffix,
            blankline(),
        ])
    }

    // Figures and divs

    fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        content: &[Block],
    ) -> Result<Doc, FormatError> {
        let keeps_attributes = self.on("link_attributes") || self.on("attributes");
        if let [Block::Plain(inlines)] = content
            && let [Inline::Image(image, alt, target)] = inlines.as_slice()
            && self.on("implicit_figures")
            && self.variant != Variant::Markua
            && image.identifier.is_empty()
            && attr.classes.is_empty()
            && attr.key_values.is_empty()
            && (keeps_attributes || (attr.identifier.is_empty() && is_empty_attr(image)))
            && let [] | [Block::Plain(_) | Block::Para(_)] = caption.long.as_slice()
        {
            let label: &[Inline] = match caption.long.first() {
                Some(Block::Plain(inlines) | Block::Para(inlines)) => inlines,
                _ => &[],
            };
            let mut combined = Attr {
                identifier: attr.identifier.clone(),
                ..image.clone()
            };
            let alt = shape::stringify(alt);
            if !alt.is_empty() && alt != shape::stringify(label) {
                combined.key_values.insert(0, ("alt".into(), alt));
            }
            if is_empty_attr(&combined) || keeps_attributes || !self.on("raw_html") {
                let image = self.image(&combined, label, target)?;
                return Ok(cat![image, blankline()]);
            }
            // The caption is lost where only the image itself can be written.
            let inline = Inline::Image(image.clone(), inlines_alt(inlines), target.clone());
            let html = html::inline(&inline, self.options, self.context)?;
            return Ok(cat![self.html_block(&html), blankline()]);
        }
        if self.on("raw_html") && self.variant != Variant::Markua {
            let figure = Block::Figure(attr.clone(), caption.clone(), content.to_vec());
            let html = html::block(&figure, self.options, self.context)?;
            return Ok(cat![self.html_block(&html), blankline()]);
        }
        let mut blocks = content.to_vec();
        for block in &mut blocks {
            if let Block::Plain(inlines) = block {
                *block = Block::Para(std::mem::take(inlines));
            }
        }
        let class = |name: &str| Attr {
            classes: vec![name.to_owned()],
            ..Attr::empty()
        };
        if !caption.long.is_empty() {
            blocks.push(Block::Div(class("caption"), caption.long.clone()));
        }
        let mut attr = attr.clone();
        attr.classes.insert(0, "figure".to_owned());
        self.div(&attr, &blocks)
    }

    /// `> [!NOTE]` for a div shaped like the one readers make of an alert.
    fn alert(&mut self, attr: &Attr, inner: &[Block]) -> Result<Option<Doc>, FormatError> {
        let kind = attr.classes.first().map_or("", String::as_str);
        let Some((Block::Div(title, _), body)) = inner.split_first() else {
            return Ok(None);
        };
        if !self.on("alerts")
            || !matches!(kind, "note" | "tip" | "important" | "warning" | "caution")
            || title.classes != ["title"]
        {
            return Ok(None);
        }
        let mark = format!("[!{}]", kind.to_uppercase());
        let contents = self.blocks(body)?.chomp();
        Ok(Some(cat![
            prefixed("> ", cat![mark, cr(), contents]),
            blankline(),
        ]))
    }

    fn div(&mut self, attr: &Attr, inner: &[Block]) -> Result<Doc, FormatError> {
        if let Some(alert) = self.alert(attr, inner)? {
            return Ok(alert);
        }
        let outer = std::mem::replace(&mut self.in_list, false);
        let contents = self.blocks(inner)?.chomp();
        self.in_list = outer;
        if self.on("fenced_divs") {
            let fence = ":".repeat(3 + div_count(inner, MAX_DEPTH));
            let info = match (attr.classes.as_slice(), attr.identifier.is_empty()) {
                ([class], true)
                    if attr.key_values.is_empty()
                        && self.variant == Variant::Markdown
                        && !class.contains(char::is_whitespace) =>
                {
                    class.clone()
                }
                _ => escape::attributes(attr, &self.options.identifier_prefix),
            };
            return Ok(cat![
                format!("{fence} {info}"),
                cr(),
                contents,
                cr(),
                fence,
                blankline(),
            ]);
        }
        let tagged = self.on("native_divs")
            || (self.on("raw_html")
                && (self.variant == Variant::CommonMark || self.on("markdown_attribute")));
        if tagged && self.variant != Variant::Markua {
            let open = html::open_tag_doc("div", attr, self.on("markdown_attribute"));
            return Ok(cat![
                open,
                blankline(),
                contents,
                blankline(),
                "</div>",
                blankline(),
            ]);
        }
        Ok(cat![contents, blankline()])
    }

    // Notes

    /// Render collected notes; notes found while rendering join the queue.
    pub(super) fn notes(&mut self) -> Result<Doc, FormatError> {
        let mut out = Doc::default();
        while let Some(note) = self.notes.get(self.written_notes).cloned() {
            self.written_notes += 1;
            let index = self.written_notes;
            let prefix = &self.options.identifier_prefix;
            let contents = self.blocks(&note)?.chomp();
            let code = matches!(note.first(), Some(Block::CodeBlock(..)));
            let gap = if !code {
                Doc::from(" ")
            } else if self.variant == Variant::Markua {
                blankline()
            } else {
                cr()
            };
            if self.on("footnotes") || self.variant == Variant::Markua {
                let tab = self.tab_stop();
                out.push(cat![
                    format!("[^{prefix}{index}]:"),
                    gap,
                    nest(tab, contents)
                ]);
            } else {
                out.push(cat![format!("[{prefix}{index}]"), gap, contents]);
            }
            out.push(blankline());
        }
        Ok(if out.is_empty() {
            out
        } else {
            cat![blanklines(1), out]
        })
    }
}

fn inlines_alt(inlines: &[Inline]) -> Vec<Inline> {
    match inlines {
        [Inline::Image(_, alt, _)] => alt.clone(),
        _ => Vec::new(),
    }
}
