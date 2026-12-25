//! Runs, links, notes, comments and tracked changes.
use super::{BlockFormat, DocumentWriter, RunFormat, attribute, bookmark_name, package::folded};
use crate::docx::xml::escape;
use folio_core::model::{Attr, Block, DiagnosticCode, Inline, MathType, QuoteType, Target};

const NOTE_SPACE: &str = "<w:t xml:space=\"preserve\"> </w:t>";

/// Text that ends up in one run: words with the spaces between them.
fn leading_text(content: &[Inline]) -> Option<(String, usize)> {
    let Some(Inline::Str(first)) = content.first() else {
        return None;
    };
    let mut text = first.clone();
    let mut used = 1;
    loop {
        match &content[used..] {
            [Inline::Str(next), ..] => {
                text.push_str(next);
                used += 1;
            }
            [Inline::Space, Inline::Str(next), ..] => {
                text.push(' ');
                text.push_str(next);
                used += 2;
            }
            _ => return Some((text, used)),
        }
    }
}

impl DocumentWriter<'_> {
    pub(super) fn inlines(&mut self, content: &[Inline], run: &RunFormat) -> String {
        let mut output = String::new();
        let mut rest = content;
        while !rest.is_empty() {
            if let Some((text, used)) = leading_text(rest) {
                output.push_str(&self.text(&indent_lines(&text), run));
                rest = &rest[used..];
            } else {
                self.inline(&rest[0], run, &mut output);
                rest = &rest[1..];
            }
        }
        output
    }

    fn text(&self, text: &str, run: &RunFormat) -> String {
        run.text_runs(if self.in_deletion { "delText" } else { "t" }, text)
    }

    fn inline(&mut self, inline: &Inline, run: &RunFormat, output: &mut String) {
        let with = |change: fn(&mut RunFormat)| {
            let mut format = run.clone();
            change(&mut format);
            format
        };
        match inline {
            Inline::Str(text) => output.push_str(&self.text(&indent_lines(text), run)),
            // `--wrap=preserve` does not change what a package shows.
            Inline::Space | Inline::SoftBreak => output.push_str(&self.text(" ", run)),
            Inline::LineBreak => output.push_str("<w:r><w:br /></w:r>"),
            Inline::Emph(children) => {
                let run = with(|format| format.italic = !format.italic);
                output.push_str(&self.inlines(children, &run));
            }
            Inline::Strong(children) => {
                let run = with(|format| format.bold = true);
                output.push_str(&self.inlines(children, &run));
            }
            Inline::Underline(children) => {
                let run = with(|format| format.underline = true);
                output.push_str(&self.inlines(children, &run));
            }
            Inline::Strikeout(children) => {
                let run = with(|format| format.strike = true);
                output.push_str(&self.inlines(children, &run));
            }
            Inline::SmallCaps(children) => {
                let run = with(|format| format.small_caps = true);
                output.push_str(&self.inlines(children, &run));
            }
            Inline::Superscript(children) => {
                let run = with(|format| format.vertical = Some("superscript"));
                output.push_str(&self.inlines(children, &run));
            }
            Inline::Subscript(children) => {
                let run = with(|format| format.vertical = Some("subscript"));
                output.push_str(&self.inlines(children, &run));
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                let mut content = vec![Inline::Str(open.to_owned())];
                content.extend_from_slice(children);
                content.push(Inline::Str(close.to_owned()));
                output.push_str(&self.inlines(&content, run));
            }
            Inline::Cite(_, children) => output.push_str(&self.inlines(children, run)),
            Inline::Code(attr, code) => output.push_str(&self.code_runs(attr, code, run)),
            Inline::Math(kind, source) => match crate::texmath::tex_to_omml(source, *kind) {
                Ok(math) => output.push_str(&math),
                Err(error) => {
                    self.context.warn(
                        DiagnosticCode::MathConversionFallback,
                        format!("could not convert TeX math {source}, rendering as TeX"),
                        Some(error),
                    );
                    let delimiter = match kind {
                        MathType::InlineMath => "$",
                        MathType::DisplayMath => "$$",
                    };
                    let source = indent_lines(source);
                    let text = format!("{delimiter}{source}{delimiter}");
                    output.push_str(&self.text(&text, run));
                }
            },
            Inline::RawInline(format, content) => {
                if format == "openxml" {
                    output.push_str(content);
                } else {
                    self.warn_not_rendered("inline", format);
                }
            }
            Inline::Link(_, children, target) => self.link(children, target, run, output),
            Inline::Image(attr, alternate, target) => {
                self.image(attr, alternate, target, run, output);
            }
            Inline::Note(blocks) => self.note(blocks, output),
            Inline::Span(attr, children) => self.span(attr, children, run, output),
        }
    }

    fn link(&mut self, children: &[Inline], target: &Target, run: &RunFormat, output: &mut String) {
        let format = RunFormat {
            style: Some(self.character_style("Hyperlink")),
            ..run.clone()
        };
        let content = self.inlines(children, &format);
        let tooltip = if target.title.is_empty() {
            String::new()
        } else {
            let title = indent_lines(&target.title).replace('\n', " ");
            format!(" w:tooltip=\"{}\"", escape(&title))
        };
        if let Some(anchor) = target.url.strip_prefix('#') {
            output.push_str(&format!(
                "<w:hyperlink w:anchor=\"{}\"{tooltip}>{content}</w:hyperlink>",
                escape(&bookmark_name(anchor))
            ));
            return;
        }
        let id = match self.links.get(&target.url) {
            Some(id) => *id,
            None => {
                let id = self.unique_id();
                self.links.insert(target.url.clone(), id);
                id
            }
        };
        output.push_str(&format!(
            "<w:hyperlink r:id=\"rId{id}\"{tooltip}>{content}</w:hyperlink>"
        ));
    }

    fn note(&mut self, blocks: &[Block], output: &mut String) {
        let id = self.unique_id();
        // The text around the note only decides its direction and language, and
        // whether a tight first paragraph stays tight.
        let format = BlockFormat {
            right_to_left: self.note_context.0,
            in_table: self.note_context.2,
            ..BlockFormat::default()
        };
        let run = RunFormat {
            right_to_left: self.note_context.0,
            language: self.note_context.1.clone(),
            ..RunFormat::default()
        };
        let outer_note = std::mem::replace(&mut self.in_note, true);
        let outer_first = self.first_paragraph;
        let outer_item = std::mem::take(&mut self.item_starts);
        let content = self.blocks(blocks, &format, &run).concat();
        self.in_note = outer_note;
        self.first_paragraph = outer_first;
        self.item_starts = outer_item;
        let reference_style = escape(&self.character_style("Footnote Reference"));
        let mark = format!(
            "<w:r>\n  <w:rPr>\n    <w:rStyle w:val=\"{reference_style}\" />\n  </w:rPr>\n  <w:footnoteRef />\n</w:r>"
        );
        // The mark joins the first paragraph; anything else follows its own.
        let marked = match blocks.first() {
            Some(Block::Para(first) | Block::Plain(first)) if !splits(first) => {
                let start = content
                    .find("</w:pPr>")
                    .map_or(0, |index| index + "</w:pPr>".len());
                format!(
                    "{}{mark}{}{}",
                    &content[..start],
                    run.run(NOTE_SPACE),
                    &content[start..]
                )
            }
            _ => format!(
                "<w:p><w:pPr><w:pStyle w:val=\"{}\" /></w:pPr>{mark}</w:p>{content}",
                escape(&self.paragraph_style("Footnote Text"))
            ),
        };
        self.notes.insert(
            id,
            format!("<w:footnote w:id=\"{id}\">{marked}</w:footnote>"),
        );
        output.push_str(&format!(
            "<w:r><w:rPr><w:rStyle w:val=\"{reference_style}\" /></w:rPr><w:footnoteReference w:id=\"{id}\" /></w:r>"
        ));
    }

    fn span(&mut self, attr: &Attr, children: &[Inline], run: &RunFormat, output: &mut String) {
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        if has_class("comment-start") {
            self.comment(attr, children, run, output);
            return;
        }
        if has_class("comment-end") {
            let id = self.comment_id(attr);
            output.push_str(&format!(
                "<w:commentRangeEnd w:id=\"{id}\" /><w:r><w:rPr><w:rStyle w:val=\"CommentReference\" /></w:rPr><w:commentReference w:id=\"{id}\" /></w:r>"
            ));
            output.push_str(&self.inlines(children, run));
            return;
        }
        let mut format = run.clone();
        if let Some(style) = attribute(attr, "custom-style") {
            self.custom_character_styles
                .insert(folded(style), style.to_owned());
            format.style = Some(self.character_style(style));
        }
        // Pandoc marks RTL runs but does not emit an explicit LTR run override.
        match attribute(attr, "dir") {
            Some("rtl") => format.right_to_left = Some(true),
            Some("ltr") => format.right_to_left = None,
            _ => {}
        }
        if let Some(language) = attribute(attr, "lang") {
            format.language = Some(language.to_owned());
        }
        if attr.classes == ["mark"] && attr.identifier.is_empty() && attr.key_values.is_empty() {
            format.highlight = true;
        }
        if has_class("csl-right-inline") {
            output.push_str(&self.text("\t", run));
        }
        let is_deletion = has_class("deletion");
        let outer_deletion = self.in_deletion;
        self.in_deletion |= is_deletion;
        let mut content = self.inlines(children, &format);
        self.in_deletion = outer_deletion;
        for (tag, applies) in [("del", is_deletion), ("ins", has_class("insertion"))] {
            if !applies {
                continue;
            }
            let counter = if tag == "ins" {
                &mut self.insertions
            } else {
                &mut self.deletions
            };
            *counter += 1;
            let revision = *counter;
            let author = attribute(attr, "author").unwrap_or("unknown");
            let date = attribute(attr, "date")
                .map_or_else(String::new, |date| format!(" w:date=\"{}\"", escape(date)));
            content = format!(
                "<w:{tag} w:id=\"{revision}\" w:author=\"{}\"{date}>{content}</w:{tag}>",
                escape(author)
            );
        }
        self.bookmarked(&attr.identifier, &content, output);
    }

    /// Put a bookmark around runs when they have a name.
    pub(super) fn bookmarked(&mut self, identifier: &str, content: &str, output: &mut String) {
        if identifier.is_empty() {
            output.push_str(content);
            return;
        }
        let id = self.unique_id();
        output.push_str(&format!(
            "<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\" />{content}<w:bookmarkEnd w:id=\"{id}\" />",
            escape(&bookmark_name(identifier))
        ));
    }

    fn comment_id(&self, attr: &Attr) -> String {
        let id = if attr.identifier.is_empty() {
            attribute(attr, "comment-id").unwrap_or_default()
        } else {
            &attr.identifier
        };
        escape(id)
    }

    fn comment(&mut self, attr: &Attr, children: &[Inline], run: &RunFormat, output: &mut String) {
        let id = self.comment_id(attr);
        let mut attributes = format!(" w:id=\"{id}\"");
        for (key, name) in [("author", "w:author"), ("date", "w:date")] {
            if let Some(value) = attribute(attr, key) {
                attributes.push_str(&format!(" {name}=\"{}\"", escape(value)));
            }
        }
        let body_insertions = std::mem::replace(&mut self.insertions, self.comment_insertions);
        let body_deletions = std::mem::replace(&mut self.deletions, self.comment_deletions);
        let content = self.inlines(children, run);
        self.comment_insertions = self.insertions;
        self.comment_deletions = self.deletions;
        self.insertions = body_insertions;
        self.deletions = body_deletions;
        self.comments.push(format!(
            "<w:comment{attributes}><w:p><w:pPr><w:pStyle w:val=\"CommentText\" /></w:pPr><w:r><w:rPr><w:rStyle w:val=\"CommentReference\" /></w:rPr><w:annotationRef /></w:r>{content}</w:p></w:comment>"
        ));
        output.push_str(&format!("<w:commentRangeStart w:id=\"{id}\" />"));
    }

    /// Word writes the body before comments, so tracked-change IDs in comments follow body IDs.
    pub(super) fn finish_comment_revisions(&mut self) {
        for comment in &mut self.comments {
            for (tag, count, offset) in [
                ("ins", self.comment_insertions, self.insertions),
                ("del", self.comment_deletions, self.deletions),
            ] {
                for id in (1..=count).rev() {
                    let old = format!("<w:{tag} w:id=\"{id}\"");
                    let new = format!("<w:{tag} w:id=\"{}\"", id + offset);
                    *comment = comment.replace(&old, &new);
                }
            }
        }
    }
}

/// Text without markup, with quotation marks and without notes.
pub(crate) fn stringify(content: &[Inline]) -> String {
    let mut output = String::new();
    for inline in content {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::Quoted(kind, children) => {
                let (open, close) = quotation_marks(*kind);
                output.push_str(&format!("{open}{}{close}", stringify(children)));
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => output.push_str(&stringify(children)),
            Inline::RawInline(..) | Inline::Note(_) => {}
        }
    }
    output
}

fn quotation_marks(kind: QuoteType) -> (&'static str, &'static str) {
    match kind {
        QuoteType::SingleQuote => ("\u{2018}", "\u{2019}"),
        QuoteType::DoubleQuote => ("\u{201c}", "\u{201d}"),
    }
}

/// Whether a paragraph falls apart around its displayed formulas.
fn splits(content: &[Inline]) -> bool {
    let displayed = content
        .iter()
        .filter(|inline| matches!(inline, Inline::Math(MathType::DisplayMath, _)))
        .count();
    displayed > 0 && displayed < content.len()
}

/// Text as Pandoc lays it out inside an element: every line but the first is
/// indented, unless it is empty. Markup follows the last one, so that is not.
fn indent_lines(text: &str) -> String {
    let lines = text.split('\n').collect::<Vec<_>>();
    let mut output = lines[0].to_owned();
    for (index, line) in lines.iter().enumerate().skip(1) {
        output.push('\n');
        if !line.is_empty() || index + 1 == lines.len() {
            output.push_str("    ");
            output.push_str(line);
        }
    }
    output
}
