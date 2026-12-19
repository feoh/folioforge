use crate::markdown::{DeferredDefinitions, MarkdownError, MarkdownOptions, parse_attributes};
use folio_core::model::{
    Attr, Block, Citation, CitationMode, Inline, MathType, MetaValue, QuoteType, Target,
};
use std::collections::HashSet;

pub(super) fn resolve_document(
    document: &mut folio_core::model::Document,
    options: &MarkdownOptions,
    definitions: &DeferredDefinitions,
) -> Result<(), MarkdownError> {
    let mut definitions = definitions.clone();
    if options.extension_enabled("gfm_auto_identifiers")
        && options.extension_enabled("implicit_header_references")
    {
        let mut identifier_document = document.clone();
        let mut identifier_resolver = InlineResolver {
            options,
            definitions: &definitions,
            active_footnotes: HashSet::new(),
            next_citation_note_num: 1,
        };
        identifier_resolver.blocks(&mut identifier_document.blocks, 0)?;
        apply_block_extensions(&mut identifier_document.blocks, options);
        identifier_document = assign_header_ids(&identifier_document, options);
        add_implicit_heading_references(&identifier_document.blocks, &mut definitions);
    }
    let mut resolver = InlineResolver {
        options,
        definitions: &definitions,
        active_footnotes: HashSet::new(),
        next_citation_note_num: 1,
    };
    resolver.blocks(&mut document.blocks, 0)?;
    apply_block_extensions(&mut document.blocks, options);
    *document = assign_header_ids(document, options);
    for value in document.metadata.values_mut() {
        resolver.meta(value, 0)?;
    }
    Ok(())
}

fn assign_header_ids(
    document: &folio_core::model::Document,
    options: &MarkdownOptions,
) -> folio_core::model::Document {
    crate::passes::assign_header_ids(
        document,
        crate::passes::IdentifierOptions {
            enabled: options.extension_enabled("auto_identifiers")
                || options.extension_enabled("gfm_auto_identifiers"),
            // Pandoc resolves gfm_auto_identifiers to GitHub-style slugs even
            // when auto_identifiers is also enabled.
            gfm: options.extension_enabled("gfm_auto_identifiers"),
            ascii_only: options.extension_enabled("ascii_identifiers"),
        },
    )
}

fn add_implicit_heading_references(blocks: &[Block], definitions: &mut DeferredDefinitions) {
    for block in blocks {
        match block {
            Block::Header(_, attr, inlines) => {
                if attr.identifier.is_empty() {
                    continue;
                }
                let mut label = String::new();
                heading_label(inlines, &mut label);
                let key = normalize_label(&label);
                if !key.is_empty() && !definitions.links.contains_key(&key) {
                    definitions.links.insert(
                        key,
                        crate::markdown::LinkDefinition {
                            label,
                            target: Target {
                                url: format!("#{}", attr.identifier),
                                title: String::new(),
                            },
                            line: 0,
                        },
                    );
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                add_implicit_heading_references(children, definitions);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    add_implicit_heading_references(item, definitions);
                }
            }
            Block::DefinitionList(items) => {
                for (_, item_definitions) in items {
                    for item_blocks in item_definitions {
                        add_implicit_heading_references(item_blocks, definitions);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                add_implicit_heading_references(&caption.long, definitions);
                add_implicit_heading_references(content, definitions);
            }
            Block::Table(table) => {
                add_implicit_heading_references(&table.caption.long, definitions);
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(table.bodies.iter().flat_map(|body| {
                        body.intermediate_head.iter().chain(body.body_rows.iter())
                    }))
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        add_implicit_heading_references(&cell.blocks, definitions);
                    }
                }
            }
            _ => {}
        }
    }
}

fn heading_label(inlines: &[Inline], label: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                label.push_str(text)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => label.push(' '),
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
            | Inline::Image(_, children, _) => heading_label(children, label),
            _ => {}
        }
    }
}

fn apply_block_extensions(blocks: &mut Vec<Block>, options: &MarkdownOptions) {
    let mut rewritten = Vec::with_capacity(blocks.len());
    for mut block in std::mem::take(blocks) {
        match &mut block {
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    if options.extension_enabled("task_lists")
                        && let Some(Block::Plain(inlines) | Block::Para(inlines)) = item.first_mut()
                    {
                        mark_task_checkbox(inlines);
                    }
                    apply_block_extensions(item, options);
                }
            }
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                apply_inline_block_extensions(inlines, options);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    apply_inline_block_extensions(line, options);
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => {
                apply_block_extensions(inner, options);
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    apply_inline_block_extensions(term, options);
                    for definition in definitions {
                        apply_block_extensions(definition, options);
                    }
                }
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    apply_inline_block_extensions(short, options);
                }
                apply_block_extensions(&mut table.caption.long, options);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        apply_block_extensions(&mut cell.blocks, options);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    apply_inline_block_extensions(short, options);
                }
                apply_block_extensions(&mut caption.long, options);
                apply_block_extensions(content, options);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
        let figure = if options.extension_enabled("implicit_figures") {
            match block {
                Block::Para(mut inlines) | Block::Plain(mut inlines)
                    if inlines.len() == 1 && matches!(inlines[0], Inline::Image(..)) =>
                {
                    let Inline::Image(image_attr, alt, target) = inlines.pop().unwrap() else {
                        unreachable!();
                    };
                    Some(Block::Figure(
                        Attr::empty(),
                        folio_core::model::Caption {
                            short: None,
                            long: if alt.is_empty() {
                                Vec::new()
                            } else {
                                vec![Block::Plain(alt.clone())]
                            },
                        },
                        vec![Block::Plain(vec![Inline::Image(image_attr, alt, target)])],
                    ))
                }
                other => {
                    rewritten.push(other);
                    None
                }
            }
        } else {
            rewritten.push(block);
            None
        };
        if let Some(figure) = figure {
            rewritten.push(figure);
        }
    }
    *blocks = rewritten;
}

fn apply_inline_block_extensions(inlines: &mut [Inline], options: &MarkdownOptions) {
    for inline in inlines {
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
            | Inline::Image(_, children, _) => {
                apply_inline_block_extensions(children, options);
            }
            Inline::Cite(citations, children) => {
                apply_inline_block_extensions(children, options);
                for citation in citations {
                    apply_inline_block_extensions(&mut citation.prefix, options);
                    apply_inline_block_extensions(&mut citation.suffix, options);
                }
            }
            Inline::Note(blocks) => apply_block_extensions(blocks, options),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn mark_task_checkbox(inlines: &mut Vec<Inline>) {
    if inlines.len() >= 3
        && matches!(&inlines[0], Inline::Str(open) if open == "[")
        && inlines[1] == Inline::Space
        && matches!(&inlines[2], Inline::Str(close) if close == "]")
    {
        inlines[0] = Inline::Str("☐".into());
        inlines.drain(1..3);
        return;
    }
    if let Some(Inline::Str(marker)) = inlines.first_mut()
        && matches!(marker.as_str(), "[x]" | "[X]")
    {
        *marker = "☒".into();
    }
}

struct InlineResolver<'a> {
    options: &'a MarkdownOptions,
    definitions: &'a DeferredDefinitions,
    active_footnotes: HashSet<String>,
    next_citation_note_num: i64,
}

impl InlineResolver<'_> {
    fn meta(&mut self, value: &mut MetaValue, depth: usize) -> Result<(), MarkdownError> {
        match value {
            MetaValue::Map(values) => {
                for value in values.values_mut() {
                    self.meta(value, depth + 1)?;
                }
            }
            MetaValue::List(values) => {
                for value in values {
                    self.meta(value, depth + 1)?;
                }
            }
            MetaValue::Inlines(inlines) => self.inlines(inlines, depth + 1)?,
            MetaValue::Blocks(blocks) => self.blocks(blocks, depth + 1)?,
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
        Ok(())
    }

    fn blocks(&mut self, blocks: &mut [Block], depth: usize) -> Result<(), MarkdownError> {
        self.check_depth(depth)?;
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                    self.inlines(inlines, depth + 1)?;
                }
                Block::LineBlock(lines) => {
                    for line in lines {
                        self.inlines(line, depth + 1)?;
                    }
                }
                Block::BlockQuote(inner) | Block::Div(_, inner) => {
                    self.blocks(inner, depth + 1)?;
                }
                Block::OrderedList(_, items) | Block::BulletList(items) => {
                    for item in items {
                        self.blocks(item, depth + 1)?;
                    }
                }
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        self.inlines(term, depth + 1)?;
                        for definition in definitions {
                            self.blocks(definition, depth + 1)?;
                        }
                    }
                }
                Block::Table(table) => {
                    self.caption(&mut table.caption, depth + 1)?;
                    self.rows(&mut table.head.rows, depth + 1)?;
                    for body in &mut table.bodies {
                        self.rows(&mut body.intermediate_head, depth + 1)?;
                        self.rows(&mut body.body_rows, depth + 1)?;
                    }
                    self.rows(&mut table.foot.rows, depth + 1)?;
                }
                Block::Figure(_, caption, content) => {
                    self.caption(caption, depth + 1)?;
                    self.blocks(content, depth + 1)?;
                }
                Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
            }
        }
        Ok(())
    }

    fn caption(
        &mut self,
        caption: &mut folio_core::model::Caption,
        depth: usize,
    ) -> Result<(), MarkdownError> {
        if let Some(short) = &mut caption.short {
            self.inlines(short, depth + 1)?;
        }
        self.blocks(&mut caption.long, depth + 1)
    }

    fn rows(
        &mut self,
        rows: &mut [folio_core::model::Row],
        depth: usize,
    ) -> Result<(), MarkdownError> {
        for row in rows {
            for cell in &mut row.cells {
                self.blocks(&mut cell.blocks, depth + 1)?;
            }
        }
        Ok(())
    }

    fn inlines(&mut self, inlines: &mut Vec<Inline>, depth: usize) -> Result<(), MarkdownError> {
        self.check_depth(depth)?;
        let mut resolved = Vec::new();
        for inline in std::mem::take(inlines) {
            match inline {
                Inline::Str(text) => resolved.extend(self.parse(&text, depth + 1)?),
                Inline::Emph(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Emph(children));
                }
                Inline::Underline(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Underline(children));
                }
                Inline::Strong(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Strong(children));
                }
                Inline::Strikeout(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Strikeout(children));
                }
                Inline::Superscript(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Superscript(children));
                }
                Inline::Subscript(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Subscript(children));
                }
                Inline::SmallCaps(mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::SmallCaps(children));
                }
                Inline::Span(attr, mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Span(attr, children));
                }
                Inline::Quoted(kind, mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Quoted(kind, children));
                }
                Inline::Link(attr, mut children, target) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Link(attr, children, target));
                }
                Inline::Image(attr, mut children, target) => {
                    self.inlines(&mut children, depth + 1)?;
                    resolved.push(Inline::Image(attr, children, target));
                }
                Inline::Cite(mut citations, mut children) => {
                    self.inlines(&mut children, depth + 1)?;
                    for citation in &mut citations {
                        self.inlines(&mut citation.prefix, depth + 1)?;
                        self.inlines(&mut citation.suffix, depth + 1)?;
                    }
                    resolved.push(Inline::Cite(citations, children));
                }
                Inline::Note(mut blocks) => {
                    self.blocks(&mut blocks, depth + 1)?;
                    resolved.push(Inline::Note(blocks));
                }
                other => resolved.push(other),
            }
        }
        *inlines = resolved;
        Ok(())
    }

    fn parse(&mut self, source: &str, depth: usize) -> Result<Vec<Inline>, MarkdownError> {
        self.check_depth(depth)?;
        let mut parser = InlineParser {
            source,
            cursor: 0,
            no_single_quote_closer: false,
            options: self.options,
            definitions: self.definitions,
            depth,
        };
        parser.parse(self)
    }

    fn check_depth(&self, depth: usize) -> Result<(), MarkdownError> {
        if depth > self.options.max_depth {
            Err(MarkdownError {
                line: 0,
                message: format!(
                    "Markdown inline nesting exceeds the limit of {}",
                    self.options.max_depth
                ),
            })
        } else {
            Ok(())
        }
    }
}

struct InlineParser<'a> {
    source: &'a str,
    cursor: usize,
    no_single_quote_closer: bool,
    options: &'a MarkdownOptions,
    definitions: &'a DeferredDefinitions,
    depth: usize,
}

impl InlineParser<'_> {
    fn parse(&mut self, resolver: &mut InlineResolver<'_>) -> Result<Vec<Inline>, MarkdownError> {
        let mut out = Vec::new();
        let mut plain = String::new();
        while self.cursor < self.source.len() {
            if self.options.extension_enabled("escaped_line_breaks")
                && self.source[self.cursor..].starts_with("\\\n")
            {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(Inline::LineBreak);
                self.cursor += 2;
                continue;
            }
            if let Some((consumed, inlines)) = self.try_code_span()? {
                flush_plain(&mut plain, &mut out, self.options);
                out.extend(inlines);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_footnote(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_inline_note(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inlines)) = self.try_link(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.extend(inlines);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inlines)) = self.try_span(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.extend(inlines);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_citation(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_math()? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_native_span(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_bare_autolink() {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_autolink() {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_raw_inline()? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_raw_tex()? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inlines)) = self.try_delimiter(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.extend(inlines);
                self.cursor += consumed;
                continue;
            }
            if let Some((consumed, inline)) = self.try_quote(resolver)? {
                flush_plain(&mut plain, &mut out, self.options);
                out.push(inline);
                self.cursor += consumed;
                continue;
            }
            let ch = self.source[self.cursor..].chars().next().unwrap();
            if ch == '\\'
                && let Some(next) = self.source[self.cursor + 1..].chars().next()
                && (self.options.extension_enabled("all_symbols_escapable")
                    && next.is_ascii_punctuation()
                    || markdown_escapable(next))
            {
                plain.push(next);
                self.cursor += 1 + next.len_utf8();
                continue;
            }
            // Escaped quotes take the literal path above.
            plain.push(if self.options.extension_enabled("smart") {
                match ch {
                    '\'' => '’',
                    '"' if can_open_quote(self.source, self.cursor) => '“',
                    '"' => '”',
                    _ => ch,
                }
            } else {
                ch
            });
            self.cursor += ch.len_utf8();
        }
        flush_plain(&mut plain, &mut out, self.options);
        Ok(out)
    }

    fn try_code_span(&self) -> Result<Option<(usize, Vec<Inline>)>, MarkdownError> {
        let bytes = self.source.as_bytes();
        if bytes[self.cursor] != b'`' {
            return Ok(None);
        }
        let run = bytes[self.cursor..]
            .iter()
            .take_while(|byte| **byte == b'`')
            .count();
        let content_start = self.cursor + run;
        let Some(close) = find_code_span_close(self.source, content_start, run) else {
            return Ok(None);
        };
        let raw = &self.source[content_start..close];
        // Unlike CommonMark, Pandoc's Markdown trims all ASCII whitespace
        // at the edges, including a newline before a closing backtick run.
        let text = raw
            .trim_matches(|ch: char| ch.is_ascii_whitespace())
            .replace('\n', " ");
        let consumed = close + run - self.cursor;
        let (attr, suffix) = if self.options.extension_enabled("inline_code_attributes") {
            parse_inline_attr_suffix(&self.source[self.cursor + consumed..])
        } else {
            (Attr::empty(), 0)
        };
        let consumed = consumed + suffix;
        Ok(Some((consumed, vec![Inline::Code(attr, text)])))
    }

    fn try_footnote(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("footnotes")
            || !self.source[self.cursor..].starts_with("[^")
        {
            return Ok(None);
        }
        let Some(close) = self.source[self.cursor + 2..].find(']') else {
            return Ok(None);
        };
        let label = normalize_label(&self.source[self.cursor + 2..self.cursor + 2 + close]);
        let Some(definition) = self.definitions.footnotes.get(&label) else {
            return Ok(None);
        };
        if !resolver.active_footnotes.insert(label.clone()) {
            return Err(MarkdownError {
                line: definition.line,
                message: format!("recursive footnote reference '{label}'"),
            });
        }
        let mut blocks = definition.blocks.clone();
        resolver.blocks(&mut blocks, self.depth + 1)?;
        resolver.active_footnotes.remove(&label);
        Ok(Some((close + 3, Inline::Note(blocks))))
    }

    fn try_inline_note(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("inline_notes")
            || !self.source[self.cursor..].starts_with("^[")
        {
            return Ok(None);
        }
        let Some(close) = matching_delimiter(self.source, self.cursor + 1, '[', ']') else {
            return Ok(None);
        };
        let content = &self.source[self.cursor + 2..close];
        let inlines = resolver.parse(content, self.depth + 1)?;
        Ok(Some((
            close + 1 - self.cursor,
            Inline::Note(vec![Block::Para(inlines)]),
        )))
    }

    fn try_link(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Vec<Inline>)>, MarkdownError> {
        let image = self.source[self.cursor..].starts_with("![");
        let open = self.cursor + usize::from(image);
        if self.source.as_bytes().get(open) != Some(&b'[') {
            return Ok(None);
        }
        let Some(close) = matching_delimiter(self.source, open, '[', ']') else {
            return Ok(None);
        };
        let label_text = &self.source[open + 1..close];
        let after = close + 1;
        let target;
        let mut consumed_end = after;
        if self.source[after..].starts_with('(') {
            let Some(paren_close) = matching_delimiter(self.source, after, '(', ')') else {
                return Ok(None);
            };
            let Some(parsed_target) = parse_target(&self.source[after + 1..paren_close]) else {
                return Ok(None);
            };
            target = parsed_target;
            consumed_end = paren_close + 1;
        } else {
            let mut reference_label = label_text;
            if self.source[after..].starts_with('[') {
                let Some(ref_close) = matching_delimiter(self.source, after, '[', ']') else {
                    return Ok(None);
                };
                let explicit = &self.source[after + 1..ref_close];
                if !explicit.is_empty() {
                    reference_label = explicit;
                }
                consumed_end = ref_close + 1;
            } else if !self.options.extension_enabled("shortcut_reference_links") {
                return Ok(None);
            }
            let key = normalize_label(reference_label);
            let Some(definition) = self.definitions.links.get(&key) else {
                return Ok(None);
            };
            target = definition.target.clone();
        }
        let mut attr = Attr::empty();
        if self.options.extension_enabled("link_attributes")
            && let Some((parsed, suffix)) = parse_attribute_suffix(&self.source[consumed_end..])
        {
            attr = parsed;
            consumed_end += suffix;
        }
        let label = resolver.parse(label_text, self.depth + 1)?;
        Ok(Some((
            consumed_end - self.cursor,
            vec![if image {
                Inline::Image(attr, label, target)
            } else {
                Inline::Link(attr, label, target)
            }],
        )))
    }

    fn try_span(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Vec<Inline>)>, MarkdownError> {
        if self.source.as_bytes()[self.cursor] != b'[' {
            return Ok(None);
        }
        let Some(close) = matching_delimiter(self.source, self.cursor, '[', ']') else {
            return Ok(None);
        };
        let label = &self.source[self.cursor + 1..close];
        let Some((attr, suffix)) = parse_attribute_suffix(&self.source[close + 1..]) else {
            return Ok(None);
        };
        let consumed = close + 1 + suffix - self.cursor;
        if attr.key_values.iter().any(|(key, _)| key.is_empty()) {
            return Ok(None);
        }
        if attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty() {
            return Ok(None);
        }
        if !self.options.extension_enabled("bracketed_spans") {
            return Ok(Some((consumed, vec![Inline::Str(format!("[{label}]"))])));
        }
        let children = resolver.parse(label, self.depth + 1)?;
        Ok(Some((consumed, vec![Inline::Span(attr, children)])))
    }

    fn try_citation(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("citations")
            || !(self.source[self.cursor..].starts_with("[@")
                || self.source[self.cursor..].starts_with("[-@"))
        {
            return Ok(None);
        }
        let Some(close) = matching_delimiter(self.source, self.cursor, '[', ']') else {
            return Ok(None);
        };
        let body = &self.source[self.cursor + 1..close];
        if !body.starts_with('@') && !body.starts_with("-@") && !body.contains("; @") {
            return Ok(None);
        }
        let mut citations = Vec::new();
        let note_number = resolver.next_citation_note_num;
        resolver.next_citation_note_num += 1;
        for item in body.split(';') {
            let item = item.trim();
            let mode = if item.starts_with("-@") {
                CitationMode::SuppressAuthor
            } else if item.starts_with('@') {
                CitationMode::NormalCitation
            } else {
                return Ok(None);
            };
            let id_start = if mode == CitationMode::SuppressAuthor {
                2
            } else {
                1
            };
            let id = item[id_start..]
                .split([',', ' '])
                .next()
                .unwrap_or_default()
                .to_owned();
            if id.is_empty() {
                return Ok(None);
            }
            let suffix_text = &item[id_start + id.len()..];
            let suffix_text = suffix_text
                .replace("pp. ", "pp.\u{00a0}")
                .replace("p. ", "p.\u{00a0}");
            let suffix = if suffix_text.is_empty() {
                Vec::new()
            } else {
                resolver.parse(&suffix_text, self.depth + 1)?
            };
            citations.push(Citation {
                id,
                mode,
                prefix: Vec::new(),
                suffix,
                note_number,
                hash: 0,
            });
        }
        let consumed = close + 1 - self.cursor;
        let mut source_text = self.source[self.cursor..=close].to_owned();
        let mut citation_inlines = Vec::new();
        let mut citation_options = self.options.clone();
        let _ = citation_options.set_extension("smart", false);
        flush_plain(&mut source_text, &mut citation_inlines, &citation_options);
        Ok(Some((consumed, Inline::Cite(citations, citation_inlines))))
    }

    fn try_math(&self) -> Result<Option<(usize, Inline)>, MarkdownError> {
        let rest = &self.source[self.cursor..];
        let (open, close, math_type, enabled) = if rest.starts_with("$$") {
            (
                "$$",
                "$$",
                MathType::DisplayMath,
                self.options.extension_enabled("tex_math_dollars"),
            )
        } else if rest.starts_with('$') {
            (
                "$",
                "$",
                MathType::InlineMath,
                self.options.extension_enabled("tex_math_dollars"),
            )
        } else if rest.starts_with("\\\\[") {
            (
                "\\\\[",
                "\\\\]",
                MathType::DisplayMath,
                self.options.extension_enabled("tex_math_double_backslash"),
            )
        } else if rest.starts_with("\\\\(") {
            (
                "\\\\(",
                "\\\\)",
                MathType::InlineMath,
                self.options.extension_enabled("tex_math_double_backslash"),
            )
        } else if rest.starts_with("\\[") {
            (
                "\\[",
                "\\]",
                MathType::DisplayMath,
                self.options.extension_enabled("tex_math_double_backslash"),
            )
        } else if rest.starts_with("\\(") {
            (
                "\\(",
                "\\)",
                MathType::InlineMath,
                self.options.extension_enabled("tex_math_double_backslash"),
            )
        } else {
            return Ok(None);
        };
        if !enabled {
            return Ok(None);
        }
        let start = self.cursor + open.len();
        let Some(offset) = self.source[start..].find(close) else {
            return Ok(None);
        };
        let end = start + offset;
        let text = self.source[start..end].trim().to_owned();
        Ok(Some((
            end + close.len() - self.cursor,
            Inline::Math(math_type, text),
        )))
    }

    fn try_native_span(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("native_spans")
            || !self.source[self.cursor..].starts_with("<span")
        {
            return Ok(None);
        }
        let Some(tag_end) = self.source[self.cursor..].find('>') else {
            return Ok(None);
        };
        let tag_end = self.cursor + tag_end;
        let Some(close_offset) = self.source[tag_end + 1..].find("</span>") else {
            return Ok(None);
        };
        let close = tag_end + 1 + close_offset;
        let attributes = &self.source[self.cursor + 5..tag_end];
        let attr = parse_html_attributes(attributes);
        let content = &self.source[tag_end + 1..close];
        let children = resolver.parse(content, self.depth + 1)?;
        Ok(Some((
            close + "</span>".len() - self.cursor,
            Inline::Span(attr, children),
        )))
    }

    fn try_bare_autolink(&self) -> Option<(usize, Inline)> {
        if !self.options.extension_enabled("autolink_bare_uris")
            || self.source[..self.cursor]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
        {
            return None;
        }
        let rest = &self.source[self.cursor..];
        if !rest.starts_with("http://") && !rest.starts_with("https://") {
            return None;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let mut label = &rest[..end];
        while label
            .chars()
            .next_back()
            .is_some_and(|ch| matches!(ch, '.' | ',' | '!' | '?' | ';' | ':'))
        {
            label = &label[..label.len() - 1];
        }
        if label.is_empty() {
            return None;
        }
        let url = label.to_owned();
        Some((
            label.len(),
            Inline::Link(
                Attr::empty(),
                vec![Inline::Str(label.to_owned())],
                Target {
                    url,
                    title: String::new(),
                },
            ),
        ))
    }

    fn try_autolink(&self) -> Option<(usize, Inline)> {
        if self.source.as_bytes()[self.cursor] != b'<' {
            return None;
        }
        let close = self.source[self.cursor..].find('>')?;
        let end = self.cursor + close + 1;
        let label = &self.source[self.cursor + 1..end - 1];
        let (scheme, _) = label.split_once(':')?;
        if scheme.len() < 2
            || label.chars().any(char::is_whitespace)
            || !scheme.as_bytes()[0].is_ascii_alphabetic()
            || !scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        {
            return None;
        }
        let url = label.to_owned();
        Some((
            end - self.cursor,
            Inline::Link(
                Attr::empty(),
                vec![Inline::Str(label.to_owned())],
                Target {
                    url,
                    title: String::new(),
                },
            ),
        ))
    }

    fn try_raw_inline(&self) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("raw_html")
            || self.source.as_bytes()[self.cursor] != b'<'
        {
            return Ok(None);
        }
        let Some(close) = self.source[self.cursor..].find('>') else {
            return Ok(None);
        };
        let end = self.cursor + close + 1;
        let tag = &self.source[self.cursor..end];
        if tag.len() > 1 && (tag.as_bytes()[1].is_ascii_alphabetic() || tag.starts_with("</")) {
            Ok(Some((
                end - self.cursor,
                Inline::RawInline("html".into(), tag.into()),
            )))
        } else {
            Ok(None)
        }
    }

    fn try_raw_tex(&self) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("raw_tex")
            || self.source.as_bytes()[self.cursor] != b'\\'
        {
            return Ok(None);
        }
        let rest = &self.source[self.cursor..];
        let Some(end) = rest[1..]
            .char_indices()
            .find_map(|(offset, ch)| (!ch.is_alphanumeric()).then_some(offset + 1))
            .or(Some(rest.len()))
        else {
            return Ok(None);
        };
        if end <= 1 {
            return Ok(None);
        }
        Ok(Some((
            end,
            Inline::RawInline("tex".into(), rest[..end].into()),
        )))
    }

    fn try_delimiter(
        &self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Vec<Inline>)>, MarkdownError> {
        let rest = &self.source[self.cursor..];
        if rest.starts_with("~~")
            && !self.options.extension_enabled("strikeout")
            && self.options.extension_enabled("subscript")
            && let Some(close) = self.source[self.cursor + 2..].find("~~")
        {
            let content_start = self.cursor + 2;
            let content_end = content_start + close;
            let content = &self.source[content_start..content_end];
            if !content.is_empty() {
                let mut inlines = vec![Inline::Subscript(Vec::new())];
                inlines.extend(resolver.parse(content, self.depth + 1)?);
                inlines.push(Inline::Subscript(Vec::new()));
                return Ok(Some((content_end + 2 - self.cursor, inlines)));
            }
        }
        let candidates = [
            ("***", "strong_emph"),
            ("___", "strong_emph"),
            ("**", "strong"),
            ("__", "strong"),
            ("~~", "strikeout"),
            ("*", "emph"),
            ("_", "emph"),
            ("^", "superscript"),
            ("~", "subscript"),
            ("==", "mark"),
        ];
        for (delimiter, kind) in candidates {
            if !rest.starts_with(delimiter) || !delimiter_enabled(kind, self.options) {
                continue;
            }
            if delimiter == "_" && self.options.extension_enabled("intraword_underscores") {
                let before = self.source[..self.cursor].chars().next_back();
                let after = self.source[self.cursor + delimiter.len()..].chars().next();
                if before.is_some_and(char::is_alphanumeric)
                    && after.is_some_and(char::is_alphanumeric)
                {
                    continue;
                }
            }
            let Some(offset) = find_closing_delimiter(
                self.source,
                self.cursor + delimiter.len(),
                delimiter,
                self.options.extension_enabled("intraword_underscores"),
            ) else {
                continue;
            };
            let content_start = self.cursor + delimiter.len();
            let content = &self.source[content_start..offset];
            if content.is_empty()
                || content.starts_with(char::is_whitespace)
                || content.ends_with(char::is_whitespace)
            {
                continue;
            }
            let children = resolver.parse(content, self.depth + 1)?;
            let inline = match kind {
                "strong_emph" => Inline::Strong(vec![Inline::Emph(children)]),
                "strong" => Inline::Strong(children),
                "strikeout" => Inline::Strikeout(children),
                "emph" => Inline::Emph(children),
                "superscript" => Inline::Superscript(children),
                "subscript" => Inline::Subscript(children),
                "mark" => Inline::Span(
                    Attr {
                        identifier: String::new(),
                        classes: vec!["mark".into()],
                        key_values: Vec::new(),
                    },
                    children,
                ),
                _ => continue,
            };
            let consumed = offset + delimiter.len() - self.cursor;
            return Ok(Some((consumed, vec![inline])));
        }
        Ok(None)
    }

    fn try_quote(
        &mut self,
        resolver: &mut InlineResolver<'_>,
    ) -> Result<Option<(usize, Inline)>, MarkdownError> {
        if !self.options.extension_enabled("smart") {
            return Ok(None);
        }
        let ch = self.source[self.cursor..].chars().next().unwrap();
        let kind = match ch {
            '"' => QuoteType::DoubleQuote,
            '\'' => QuoteType::SingleQuote,
            _ => return Ok(None),
        };
        if (ch == '\'' && self.no_single_quote_closer) || !can_open_quote(self.source, self.cursor)
        {
            return Ok(None);
        }
        let content_start = self.cursor + 1;
        let Some(offset) = find_closing_quote(self.source, content_start, ch) else {
            // The cursor only moves forward. Don't repeatedly scan a suffix
            // where every remaining apostrophe is followed by a word.
            if ch == '\'' {
                self.no_single_quote_closer = true;
            }
            return Ok(None);
        };
        let children = resolver.parse(
            self.source[content_start..offset].trim_end(),
            self.depth + 1,
        )?;
        Ok(Some((
            offset + 1 - self.cursor,
            Inline::Quoted(kind, children),
        )))
    }
}

fn delimiter_enabled(kind: &str, options: &MarkdownOptions) -> bool {
    match kind {
        "strong" | "strong_emph" | "emph" => true,
        "strikeout" => options.extension_enabled("strikeout"),
        "superscript" => options.extension_enabled("superscript"),
        "subscript" => options.extension_enabled("subscript"),
        "mark" => options.extension_enabled("mark"),
        _ => false,
    }
}

fn markdown_escapable(ch: char) -> bool {
    matches!(
        ch,
        '\\' | '`'
            | '*'
            | '_'
            | '{'
            | '}'
            | '['
            | ']'
            | '('
            | ')'
            | '>'
            | '|'
            | '#'
            | '+'
            | '-'
            | '.'
            | '!'
    )
}

fn flush_plain(plain: &mut String, out: &mut Vec<Inline>, options: &MarkdownOptions) {
    if plain.is_empty() {
        return;
    }
    let smart = options.extension_enabled("smart");
    let transformed = if smart {
        plain
            .replace("---", "—")
            .replace("--", "–")
            .replace("...", "…")
    } else {
        std::mem::take(plain)
    };
    let mut current = String::new();
    let mut pending_space = false;
    let mut chars = transformed.chars().peekable();
    while let Some(ch) = chars.next() {
        if smart && matches!(ch, ' ' | '\t') && ends_with_abbreviation(&current) {
            current.push('\u{00a0}');
            while matches!(chars.peek(), Some(' ' | '\t')) {
                chars.next();
            }
        } else if ch.is_whitespace() && ch != '\u{00a0}' {
            if !current.is_empty() {
                push_string(out, std::mem::take(&mut current));
            }
            if ch == '\n' && !options.extension_enabled("ignore_line_breaks") {
                if options.extension_enabled("hard_line_breaks") {
                    out.push(Inline::LineBreak);
                } else {
                    out.push(Inline::SoftBreak);
                }
                pending_space = false;
            } else {
                pending_space = ch != '\n' && !out.is_empty();
            }
        } else {
            if pending_space {
                out.push(Inline::Space);
                pending_space = false;
            }
            current.push(ch);
        }
    }
    if !current.is_empty() {
        push_string(out, current);
    }
    if pending_space && !out.is_empty() {
        out.push(Inline::Space);
    }
    plain.clear();
}

fn ends_with_abbreviation(text: &str) -> bool {
    // Periods can occur inside an abbreviation, but a suffix of a word
    // (e.g. `stop.` or `app.`) must not bind to the following word.
    if !text.ends_with('.') {
        return false;
    }
    matches!(
        text.rsplit(|ch: char| !ch.is_alphanumeric() && ch != '.')
            .next()
            .unwrap_or_default(),
        "Mr."
            | "Mrs."
            | "Ms."
            | "Dr."
            | "Prof."
            | "St."
            | "Sr."
            | "Jr."
            | "Rev."
            | "Hon."
            | "e.g."
            | "i.e."
            | "cf."
            | "vs."
            | "No."
            | "ff."
            | "p."
            | "pp."
            | "ed."
            | "al."
    )
}

fn push_string(out: &mut Vec<Inline>, value: String) {
    if let Some(Inline::Str(last)) = out.last_mut() {
        last.push_str(&value);
    } else {
        out.push(Inline::Str(value));
    }
}

fn find_code_span_close(source: &str, start: usize, expected_run: usize) -> Option<usize> {
    let mut cursor = start;
    while let Some(offset) = source[cursor..].find('`') {
        let position = cursor + offset;
        let run = source.as_bytes()[position..]
            .iter()
            .take_while(|byte| **byte == b'`')
            .count();
        if run == expected_run {
            return Some(position);
        }
        cursor = position + run;
        if cursor >= source.len() {
            return None;
        }
    }
    None
}

fn parse_target(source: &str) -> Option<Target> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    let (url, rest) = if let Some(after) = source.strip_prefix('<') {
        let close = after.find('>')?;
        (&after[..close], after[close + 1..].trim())
    } else {
        let split = source.find(char::is_whitespace).unwrap_or(source.len());
        (&source[..split], source[split..].trim())
    };
    let title = if rest.len() >= 2 {
        let first = rest.chars().next()?;
        let last = rest.chars().next_back()?;
        if matches!((first, last), ('"', '"') | ('\'', '\'') | ('(', ')')) {
            rest[1..rest.len() - 1].to_owned()
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    Some(Target {
        url: unescape(url),
        title,
    })
}

fn parse_inline_attr_suffix(source: &str) -> (Attr, usize) {
    if let Some((attr, consumed)) = parse_attribute_suffix(source) {
        (attr, consumed)
    } else {
        (Attr::empty(), 0)
    }
}

fn parse_attribute_suffix(source: &str) -> Option<(Attr, usize)> {
    let leading = source.len() - source.trim_start().len();
    let trimmed = &source[leading..];
    if !trimmed.starts_with('{') {
        return None;
    }
    let end = trimmed.find('}')?;
    Some((parse_attributes(&trimmed[1..end]), leading + end + 1))
}

fn parse_html_attributes(source: &str) -> Attr {
    let mut attr = Attr::empty();
    let mut rest = source.trim();
    while !rest.is_empty() {
        let name_end = rest
            .find(|ch: char| ch.is_whitespace() || ch == '=')
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        if name.is_empty() {
            break;
        }
        if let Some(value) = rest.strip_prefix('=') {
            rest = value.trim_start();
            let (parsed, remaining) = if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
                let after = &rest[quote.len_utf8()..];
                if let Some(end) = after.find(quote) {
                    (&after[..end], &after[end + quote.len_utf8()..])
                } else {
                    (after, "")
                }
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                (&rest[..end], &rest[end..])
            };
            match name.to_ascii_lowercase().as_str() {
                "id" => attr.identifier = parsed.to_owned(),
                "class" => attr
                    .classes
                    .extend(parsed.split_whitespace().map(str::to_owned)),
                _ => attr.key_values.push((name.to_owned(), parsed.to_owned())),
            }
            rest = remaining.trim_start();
        }
    }
    attr
}

fn matching_delimiter(source: &str, start: usize, open: char, close: char) -> Option<usize> {
    if source[start..].chars().next()? != open {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (relative, ch) in source[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(start + relative);
            }
        }
    }
    None
}

fn find_closing_delimiter(
    source: &str,
    start: usize,
    delimiter: &str,
    protect_intraword_underscore: bool,
) -> Option<usize> {
    let mut cursor = start;
    while let Some(offset) = source[cursor..].find(delimiter) {
        let position = cursor + offset;
        let marker = delimiter.as_bytes()[0];
        let run_start = source[..position]
            .bytes()
            .rev()
            .take_while(|byte| *byte == marker)
            .count();
        let run_end = position
            + source[position..]
                .bytes()
                .take_while(|byte| *byte == marker)
                .count();
        let exact_delimiter_run = run_start + run_end - position == delimiter.len();
        let intraword_underscore = delimiter == "_"
            && protect_intraword_underscore
            && source[..position]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            && source[position + delimiter.len()..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        if position > start
            && exact_delimiter_run
            && !source[..position].ends_with('\\')
            && !intraword_underscore
        {
            return Some(position);
        }
        cursor = position + delimiter.len();
        if cursor >= source.len() {
            return None;
        }
    }
    None
}

fn can_open_quote(source: &str, at: usize) -> bool {
    !source[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
        && source[at + 1..]
            .chars()
            .next()
            .is_some_and(|ch| !ch.is_whitespace())
}

fn find_closing_quote(source: &str, start: usize, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (offset, ch) in source[start..].char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote
            && offset > 0
            // An apostrophe followed by a letter or digit is part of the
            // quoted text (e.g. 'don't'), not its closing delimiter.
            && !(quote == '\''
                && source[start + offset + 1..].chars().next().is_some_and(char::is_alphanumeric))
        {
            return Some(start + offset);
        }
    }
    None
}

fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn unescape(source: &str) -> String {
    let mut out = String::new();
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek().is_some_and(|next| next.is_ascii_punctuation()) {
            out.push(chars.next().unwrap());
        } else {
            out.push(ch);
        }
    }
    out
}
