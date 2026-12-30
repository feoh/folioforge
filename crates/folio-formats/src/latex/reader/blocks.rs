//! Blocks: paragraphs, headings, lists, environments and block commands.
use super::builder::{Inlines, attributes, class, string, trim, typewriter};
use super::names;
use super::parser::{Float, Miss, Mistake, Parsed, Parser, Scope, Theorem, TheoremStyle};
use super::tokens::{Kind, lex};
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MetaValue,
};

/// Metadata commands and the fields they set.
const METADATA: &[&str] = &[
    "address",
    "date",
    "dedication",
    "extratitle",
    "frontispiece",
    "lowertitleback",
    "publishers",
    "subject",
    "subtitle",
    "title",
    "titlehead",
    "uppertitleback",
];

pub(super) fn typewriter_block(block: Block) -> Block {
    match block {
        Block::Plain(inlines) => Block::Plain(typewriter(inlines)),
        Block::Para(inlines) => Block::Para(typewriter(inlines)),
        other => other,
    }
}

/// Commands that can hold text or blocks with a color.
fn is_colored(name: &str) -> bool {
    matches!(name, "textcolor" | "colorbox")
}

/// Commands that define something, also a switch.
fn may_define(name: &str) -> bool {
    super::macros::is_definition(name) || name == "newif"
}

impl Parser<'_> {
    /// Blocks up to something that ends them, which is not consumed.
    pub(super) fn blocks(&mut self) -> Parsed<Vec<Block>> {
        let mut out = Vec::new();
        loop {
            self.skip_white()?;
            if !self
                .attempt(|parser| parser.block(&mut out))?
                .unwrap_or_default()
            {
                return Ok(out);
            }
        }
    }

    fn block(&mut self, out: &mut Vec<Block>) -> Parsed<bool> {
        let Some(token) = self.peek()? else {
            return Ok(false);
        };
        if token.is(&self.text, '}') {
            return Ok(false);
        }
        let name = self.name(token).to_owned();
        match name.as_str() {
            "end" => return Ok(false),
            "egroup" if self.scope.marked_blocks => return Ok(false),
            "item" if self.scope.list => return Ok(false),
            "begin" => {
                if let Some(blocks) = self.attempt(Self::environment)? {
                    out.extend(blocks);
                    return Ok(true);
                }
                if let Some(block) = self.attempt(Self::unknown_environment)? {
                    out.extend(block);
                    return Ok(true);
                }
            }
            _ if self.is_raw_definition(&name) => {
                let ((), source) = self.recorded(|parser| parser.skip_definition(&name))?;
                out.push(Block::RawBlock("latex".to_owned(), source));
                return Ok(true);
            }
            _ if super::macros::is_definition(&name) => {
                let ((), source) = self.recorded(Self::definition)?;
                if !self.extensions.macros {
                    out.push(Block::RawBlock("latex".to_owned(), source));
                }
                return Ok(true);
            }
            _ if names::is_block(&name) => {
                out.extend(self.block_command(&name)?);
                return Ok(true);
            }
            "" => {}
            // Before a line end it is a block of its own, whose `\egroup` has no
            // partner then. Before text it starts a paragraph.
            "bgroup" if self.starts_raw_block()? => {
                if self.records_skipped() {
                    self.note_commands_before_text()?;
                    self.recall_first_reading();
                }
                self.met_marks = true;
                let ((), tokens) = self.recorded_tokens(|parser| {
                    parser.next_raw()?;
                    parser.groups_of_mark()
                })?;
                let source = self.source(&tokens);
                if self.extensions.raw_tex {
                    out.push(Block::RawBlock("latex".to_owned(), source));
                } else {
                    self.skip(source, tokens.last().copied());
                }
                return Ok(true);
            }
            _ if self.extensions.raw_tex => {
                if let Some(source) = self.attempt(|parser| parser.raw_block(&name))? {
                    out.push(Block::RawBlock("latex".to_owned(), source));
                    return Ok(true);
                }
                if self.notes_skipped && self.is_noted_before_text(&name) {
                    self.note_commands_before_text()?;
                }
            }
            _ if self.records_skipped() && self.is_noted_before_text(&name) => {
                self.note_commands_before_text()?;
            }
            _ => {}
        }
        if name == "hypertarget"
            && let Some(division) = self.attempt(Self::target_division)?
        {
            out.push(division);
            return Ok(true);
        }
        if let Some(paragraph) = self.attempt(Self::paragraph)? {
            out.extend(paragraph);
            return Ok(true);
        }
        if is_colored(&name)
            && let Some(division) = self.attempt(|parser| parser.colored_division(&name))?
        {
            out.push(division);
            return Ok(true);
        }
        if !token.is(&self.text, '{') {
            return self.unexpected();
        }
        // Pandoc says what is in it before it finds that it is no text.
        let place = self.reading_place();
        if let Some((_, notes)) = self.failed_group.take_if(|(failed, _)| *failed == place) {
            self.keep_notes(notes);
        }
        self.next_raw()?;
        let scope = Scope {
            marked_blocks: self.mixes_marks,
            ..self.group_scope()
        };
        let blocks = self.with_local_macros(|parser| parser.scoped(scope, |p| p.blocks()))?;
        self.close_group()?;
        out.extend(blocks);
        Ok(true)
    }

    fn target_division(&mut self) -> Parsed<Block> {
        self.next_raw()?;
        let identifier = self.group_text()?;
        let attr = Attr {
            identifier,
            ..Attr::empty()
        };
        Ok(Block::Div(attr, self.block_argument()?))
    }

    /// Text with a color that cannot be read as inline text.
    fn colored_division(&mut self, name: &str) -> Parsed<Block> {
        self.next_raw()?;
        let attr = self.color(name)?;
        // Pandoc says what is in it before it finds that it is no text.
        let place = self.reading_place();
        if let Some(notes) = self.colored_blocks.get_mut(&place).map(std::mem::take) {
            self.keep_notes(notes);
        }
        Ok(Block::Div(attr, self.block_argument()?))
    }

    fn paragraph(&mut self) -> Parsed<Option<Block>> {
        let mut out = Inlines::default();
        if self.inlines(&mut out)? == 0 {
            return self.unexpected();
        }
        let inlines = out.trimmed();
        Ok((!inlines.is_empty()).then_some(Block::Para(inlines)))
    }

    /// An unknown command with nothing but such commands and block commands up to
    /// the end of its line, or one that always forms a block.
    fn raw_block(&mut self, name: &str) -> Parsed<String> {
        if !self.may_be_raw_block(name) {
            return self.unexpected();
        }
        if !names::is_leading_raw_block(name) && !self.starts_raw_block()? {
            return self.unexpected();
        }
        let ((), source) = self.recorded(|parser| parser.skip_command(name))?;
        Ok(source)
    }

    /// Pandoc reads commands at the start of a line of commands as blocks
    /// first, up to the first text, and so passes over them twice.
    fn note_commands_before_text(&mut self) -> Parsed<()> {
        let position = self.save();
        let noted = self.mistakes.len();
        loop {
            let name = self.peek_name()?;
            let start = self.reading_place();
            if !self.is_noted_before_text(&name) || self.read_twice.contains_key(&start) {
                break;
            }
            let forms_block = names::is_leading_raw_block(&name) || self.starts_raw_block()?;
            loop {
                let name = self.peek_name()?;
                let next = self.reading_place();
                if next != start {
                    // The text that follows goes on from here.
                    self.read_twice.entry(next).or_default();
                }
                if is_colored(&name) {
                    // Pandoc looks whether it holds blocks before it reads it.
                    self.attempt(Self::colored_group)?;
                    break;
                }
                let is_definition = super::macros::is_definition(&name);
                if !is_definition && !self.is_noted_before_text(&name)
                    || self
                        .attempt(|parser| {
                            if name == "def" {
                                parser.pass_over_definition()
                            } else {
                                parser.pass_over(&name)
                            }
                        })?
                        .is_none()
                {
                    break;
                }
            }
            let notes = self.take_skipped(noted);
            if !forms_block {
                self.read_twice.insert(start, notes);
                break;
            }
            // The next line can start with commands before a text.
            self.skip_spaces()?;
            if self.reading_place() == start {
                break;
            }
        }
        self.restore(position);
        Ok(())
    }

    fn is_noted_before_text(&self, name: &str) -> bool {
        self.may_be_raw_block(name) || matches!(name, "bgroup" | "newif") || is_colored(name)
    }

    fn colored_group(&mut self) -> Parsed<()> {
        self.next_raw()?;
        self.option_tokens()?;
        self.group_text()?;
        self.skip_spaces()?;
        self.group().map(drop)
    }

    /// Take note of a definition without making it.
    fn pass_over_definition(&mut self) -> Parsed<()> {
        let (_, tokens) =
            self.with_local_macros(|parser| parser.recorded_tokens(Self::definition))?;
        let source = self.source(&tokens);
        self.skip(source, tokens.last().copied());
        Ok(())
    }

    /// Skip a command and take note of it.
    pub(super) fn pass_over(&mut self, name: &str) -> Parsed<()> {
        let ((), tokens) = self.recorded_tokens(|parser| parser.skip_command(name))?;
        let source = self.source(&tokens);
        self.skip(source, tokens.last().copied());
        Ok(())
    }

    fn may_be_raw_block(&self, name: &str) -> bool {
        !name.is_empty()
            && name != "end"
            && name != "begin"
            && !names::is_block(name)
            && !super::macros::is_definition(name)
            && !names::is_raw_inline(name)
            && !self.is_known_inline(name)
    }

    /// Whether nothing but unknown and block commands follows up to the end of
    /// the line, looked up once for all of them.
    fn starts_raw_block(&mut self) -> Parsed<bool> {
        let place = self.reading_place();
        if let Some(known) = self.raw_blocks.get(&place) {
            return Ok(*known);
        }
        let position = self.save();
        let mut starts = Vec::new();
        let verdict = loop {
            let Some(token) = self.peek()? else {
                break !self.scope.cell;
            };
            let name = self.name(token).to_owned();
            if token.kind == Kind::Newline {
                break true;
            }
            if token.kind == Kind::Space {
                self.next_raw()?;
                break match self.peek()? {
                    None => !self.scope.cell,
                    Some(token) => token.kind == Kind::Newline,
                };
            }
            if !starts.is_empty() && names::is_block(&name) {
                let passed = self.attempt(|parser| parser.look_past_block_command(&name))?;
                if passed.is_none() {
                    break false;
                }
                continue;
            }
            let defines = !starts.is_empty() && self.extensions.raw_tex && may_define(&name);
            if name != "bgroup" && !defines && !self.may_be_raw_block(&name) {
                break false;
            }
            starts.push(self.reading_place());
            if self
                .attempt(|parser| parser.skip_definition(&name))?
                .is_none()
            {
                break false;
            }
        };
        self.restore(position);
        for start in starts {
            self.raw_blocks.insert(start, verdict);
        }
        Ok(verdict)
    }

    /// Whether a definition here is one of the commands of a line that starts
    /// with a raw block. Pandoc then keeps it as a raw block and does not make it.
    fn is_raw_definition(&mut self, name: &str) -> bool {
        self.extensions.raw_tex && may_define(name) && {
            let place = self.reading_place();
            self.raw_blocks.get(&place).copied().unwrap_or_default()
        }
    }

    /// Consume a command, or a definition without making it. Of all definitions
    /// only `\def` is more than a command with arguments.
    fn skip_definition(&mut self, name: &str) -> Parsed<()> {
        if name == "def" {
            self.with_local_macros(Self::definition)
        } else {
            self.skip_command(name)
        }
    }

    /// Consume a block command without reading what its arguments hold.
    fn look_past_block_command(&mut self, name: &str) -> Parsed<()> {
        if names::is_raw_block(name) {
            return self.skip_command(name);
        }
        self.next_raw()?;
        if heading_level(name).is_some() {
            self.accept('*')?;
            self.skip_overlay()?;
            self.option_tokens()?;
            self.raw_group_or_token()?;
            self.attempt(Self::heading_label)?;
            return Ok(());
        }
        if name == "newtheorem" {
            self.accept('*')?;
            for _ in 0..2 {
                self.group_tokens()?;
                self.option_tokens()?;
            }
            return Ok(());
        }
        let arguments = match name {
            "hrule" | "par" | "pfbreak" | "raggedright" | "strut" => 0,
            "item" if !self.scope.list => 0,
            "blockquote" | "caption" => {
                self.accept('*')?;
                1
            }
            "author" | "bibliography" | "centerline" => 1,
            "epigraph" | "parbox" | "rule" => 2,
            _ if METADATA.contains(&name) => 1,
            _ => return self.unexpected(),
        };
        if arguments > 0 || name == "item" {
            self.option_tokens()?;
        }
        for _ in 0..arguments {
            self.raw_group_or_token()?;
        }
        Ok(())
    }

    /// The `\label` after a heading.
    fn heading_label(&mut self) -> Parsed<String> {
        self.skip_white()?;
        if self.accept_name("label")? {
            self.group_text()
        } else {
            self.unexpected()
        }
    }

    /// The content of a `{...}` group as blocks.
    pub(super) fn block_argument(&mut self) -> Parsed<Vec<Block>> {
        self.skip_spaces()?;
        self.open_group()?;
        let doubled = self.peek_is('{')? || self.peek_mark("bgroup")?;
        let scope = Scope {
            marked_blocks: self.mixes_marks,
            ..self.group_scope()
        };
        let mut blocks = self.with_local_macros(|parser| parser.scoped(scope, |p| p.blocks()))?;
        let doubled = doubled && self.after_brace;
        self.close_group()?;
        if doubled
            && let [Block::Para(inlines)] = blocks.as_mut_slice()
            && let [Inline::Span(attr, children)] = inlines.as_mut_slice()
            && *attr == Attr::empty()
        {
            *inlines = std::mem::take(children);
        }
        if self.scope.typewriter {
            return Ok(blocks.into_iter().map(typewriter_block).collect());
        }
        Ok(blocks)
    }

    pub(super) fn add_metadata(&mut self, key: &str, value: MetaValue) {
        self.metadata.push((key.to_owned(), value));
    }

    fn metadata_command(&mut self, name: &str) -> Parsed<()> {
        self.next_raw()?;
        match name {
            "author" | "signature" => {
                self.option_tokens()?;
                self.skip_spaces()?;
                self.expect('{')?;
                let scope = self.group_scope();
                let mut authors = Vec::new();
                loop {
                    let blank = self.peek_is('}')? || self.peek_name()? == "and";
                    self.skip_white()?;
                    let mut author = Inlines::default();
                    self.scoped(scope, |parser| parser.inlines(&mut author))?;
                    if !blank {
                        authors.push(MetaValue::Inlines(author.trimmed()));
                    }
                    self.skip_white()?;
                    if self.accept('}')? {
                        break;
                    }
                    if !self.accept_name("and")? {
                        return self.unexpected();
                    }
                }
                self.add_metadata("author", MetaValue::List(authors));
            }
            "bibliography" | "addbibresource" => {
                self.option_tokens()?;
                let files = self.group_text()?;
                let files = files
                    .split(',')
                    .map(str::trim)
                    .filter(|file| !file.is_empty())
                    .map(|file| {
                        let suffix = if name == "bibliography" && !file.ends_with(".bib") {
                            ".bib"
                        } else {
                            ""
                        };
                        MetaValue::Inlines(vec![string(format!("{file}{suffix}"))])
                    })
                    .collect();
                self.add_metadata("bibliography", MetaValue::List(files));
            }
            "setmainlanguage" | "setdefaultlanguage" => {
                let options = self.option_pairs()?;
                let language = self.group_text()?;
                if let Some(tag) = names::polyglossia_language(&language, &options) {
                    self.metadata.retain(|(key, _)| key != "lang");
                    self.add_metadata("lang", MetaValue::Inlines(vec![string(tag)]));
                }
            }
            _ => {
                self.option_tokens()?;
                let value = match self.attempt(Self::argument)? {
                    Some(inlines) => MetaValue::Inlines(inlines),
                    // Of all fields only the title can hold blocks in Pandoc.
                    None if name == "title" => MetaValue::Blocks(self.block_argument()?),
                    None => return self.unexpected(),
                };
                self.add_metadata(name, value);
            }
        }
        Ok(())
    }

    pub(super) fn block_command(&mut self, name: &str) -> Parsed<Vec<Block>> {
        if METADATA.contains(&name)
            || matches!(
                name,
                "author"
                    | "signature"
                    | "bibliography"
                    | "addbibresource"
                    | "setmainlanguage"
                    | "setdefaultlanguage"
            )
        {
            self.metadata_command(name)?;
            return Ok(Vec::new());
        }
        if let Some(level) = heading_level(name) {
            return Ok(vec![self.heading(name, level)?]);
        }
        if names::is_raw_block(name) {
            if !self.extensions.raw_tex && matches!(name, "include" | "subfile" | "usepackage") {
                self.next_raw()?;
                self.include_file(name)?;
                return Ok(Vec::new());
            }
            let ((), tokens) = self.recorded_tokens(|parser| parser.skip_command(name))?;
            let source = self.source(&tokens);
            return Ok(if self.extensions.raw_tex {
                vec![Block::RawBlock("latex".to_owned(), source)]
            } else {
                self.skip(source, tokens.last().copied());
                Vec::new()
            });
        }
        self.next_raw()?;
        Ok(match name {
            "item" => {
                self.option_tokens()?;
                self.skip_overlay()?;
                Vec::new()
            }
            "hrule" | "pfbreak" => vec![Block::HorizontalRule],
            "fancybreak" | "plainbreak" => {
                self.accept('*')?;
                self.group_tokens()?;
                vec![Block::HorizontalRule]
            }
            "rule" => {
                self.option_tokens()?;
                self.raw_group_or_token()?;
                self.raw_group_or_token()?;
                vec![Block::HorizontalRule]
            }
            "caption" => {
                self.accept('*')?;
                let short = self.option()?;
                let caption = self.argument()?;
                self.float.caption = Some((short, caption));
                while self
                    .attempt(|parser| {
                        parser.skip_spaces()?;
                        if !parser.accept_name("label")? {
                            return parser.unexpected();
                        }
                        let label = parser.group_text()?;
                        parser.float.label = Some(label);
                        Ok(())
                    })?
                    .is_some()
                {}
                Vec::new()
            }
            "centerline" | "opening" | "closing" => {
                let inlines = trim(self.argument()?);
                vec![Block::Para(inlines)]
            }
            "epigraph" => {
                let text = trim(self.argument()?);
                let source = trim(self.argument()?);
                vec![Block::Div(
                    class("epigraph"),
                    vec![Block::Para(text), Block::Para(source)],
                )]
            }
            "blockquote" | "foreignblockquote" | "hyphenblockquote" => {
                self.accept('*')?;
                let language = if name == "blockquote" {
                    None
                } else {
                    let language = self.group_text()?;
                    names::babel_language(&language)
                };
                let source = self.option()?;
                let mut blocks = self.block_argument()?;
                if let Some(tag) = language {
                    blocks = vec![Block::Div(attributes(&[("lang", tag)]), blocks)];
                }
                blocks.extend(source.map(Block::Para));
                vec![Block::BlockQuote(blocks)]
            }
            "blockcquote" => {
                use folio_core::model::CitationMode::NormalCitation;
                let citations = self.cite_group(NormalCitation)?;
                let mut blocks = self.block_argument()?;
                blocks.push(Block::Para(vec![Inline::Cite(citations, Vec::new())]));
                vec![Block::BlockQuote(blocks)]
            }
            "parbox" => {
                while self.option_tokens()?.is_some() {}
                self.raw_group_or_token()?;
                let scope = Scope {
                    cell: false,
                    ..self.scope
                };
                self.scoped(scope, Self::block_argument)?
            }
            "lstinputlisting" => {
                let at = self.next_place();
                let options = self.option_pairs()?;
                let path = self.group_text()?;
                let has_language = options.iter().any(|(key, _)| key == "language");
                let class = (!has_language)
                    .then(|| crate::highlight::class_of_file(&path))
                    .flatten();
                let code = selected_lines(&self.included_code(path, at), &options);
                let mut attr = listing_attributes(options, None);
                attr.classes.splice(..0, class);
                vec![Block::CodeBlock(attr, code)]
            }
            "inputminted" => {
                let at = self.next_place();
                let options = self.option_pairs()?;
                let language = self.group_text()?;
                let attr = listing_attributes(options, Some(language));
                let path = self.group_text()?;
                vec![Block::CodeBlock(attr, self.included_code(path, at))]
            }
            "newtheorem" => {
                self.new_theorem()?;
                Vec::new()
            }
            "theoremstyle" => {
                self.theorem_style = match self.group_text()?.as_str() {
                    "definition" => TheoremStyle::Definition,
                    "remark" => TheoremStyle::Remark,
                    _ => TheoremStyle::Plain,
                };
                Vec::new()
            }
            "documentclass" => {
                self.option_tokens()?;
                self.group_tokens()?;
                self.preamble()?
            }
            "endinput" => {
                self.input = super::input::Input::new(Vec::new());
                Vec::new()
            }
            _ => Vec::new(),
        })
    }

    fn raw_group_or_token(&mut self) -> Parsed<()> {
        self.skip_spaces()?;
        if self.peek_is('{')? {
            self.group_tokens()?;
        } else {
            self.single_token()?;
        }
        Ok(())
    }

    /// Read definitions and metadata before `\begin{document}`, which stays,
    /// and skip everything else.
    /// Read what matters of a preamble. Definitions are kept in the document
    /// where they are not applied.
    fn preamble(&mut self) -> Parsed<Vec<Block>> {
        let mut definitions = Vec::new();
        let mut open_groups = 0usize;
        // Up to where the commands are noted.
        let mut noted = 0;
        loop {
            self.skip_white()?;
            let Some(token) = self.peek()? else {
                return Ok(definitions);
            };
            let name = self.name(token).to_owned();
            if name == "begin" {
                let position = self.save();
                self.next_raw()?;
                let environment = self.attempt(Self::group_text)?;
                if environment.as_deref() == Some("document") {
                    self.restore(position);
                    return Ok(definitions);
                }
                continue;
            }
            let relevant = METADATA.contains(&name.as_str())
                || super::macros::is_definition(&name)
                || matches!(
                    name.as_str(),
                    "author"
                        | "signature"
                        | "bibliography"
                        | "addbibresource"
                        | "setmainlanguage"
                        | "setdefaultlanguage"
                        | "newtheorem"
                        | "theoremstyle"
                        | "usepackage"
                        | "endinput"
                        | "newif"
                        | "newtoggle"
                        | "toggletrue"
                        | "togglefalse"
                        | "input"
                        | "include"
                        | "nocite"
                );
            let found = self.mistakes.len();
            let read = relevant
                && self
                    .attempt(|parser| {
                        if super::macros::is_definition(&name) {
                            let ((), source) = parser.recorded(Self::definition)?;
                            if !parser.extensions.macros && open_groups == 0 {
                                definitions.push(Block::RawBlock("latex".to_owned(), source));
                            }
                            Ok(())
                        } else if names::is_block(&name) {
                            parser.block_command(&name).map(drop)
                        } else {
                            parser.command(&name, &mut Inlines::default()).map(drop)
                        }
                    })?
                    .is_some();
            if read && token.start() < noted {
                // The package belongs to a command that is passed over.
                let packages = self.mistakes.split_off(found);
                let is_package = |mistake: &Mistake| matches!(mistake, Mistake::MissingPackage(_));
                let others = packages
                    .into_iter()
                    .filter(|(_, mistake)| !is_package(mistake));
                self.mistakes.extend(others);
            }
            if !read
                && self.notes_skipped
                && token.start() >= noted
                && !matches!(name.as_str(), "" | "documentclass")
            {
                // The arguments are read below, for what matters in them.
                let position = self.save();
                let found = self.mistakes.len();
                self.attempt(|parser| parser.pass_over(&name))?;
                noted = self.last_place();
                let found = self.mistakes.split_off(found);
                self.restore(position);
                self.mistakes.extend(found);
            }
            if !read && let Some(token) = self.next_raw()? {
                match token.text(&self.text) {
                    "{" => open_groups += 1,
                    "}" => open_groups = open_groups.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }

    fn heading(&mut self, name: &str, level: i64) -> Parsed<Block> {
        self.next_raw()?;
        let mut attr = Attr::empty();
        if name == "minisec" {
            attr.classes = vec!["unnumbered".to_owned(), "unlisted".to_owned()];
        } else if self.accept('*')? {
            attr.classes.push("unnumbered".to_owned());
        }
        self.skip_overlay()?;
        self.option_tokens()?;
        let title = self.argument()?;
        let label = self.attempt(Self::heading_label)?;
        self.counters.has_chapters |= level == 0;
        if attr.classes.is_empty() {
            self.number_heading(level, label.as_deref());
        }
        if let Some(label) = label {
            attr.identifier = label;
        }
        Ok(Block::Header(level, attr, title))
    }

    fn number_heading(&mut self, level: i64, label: Option<&str>) {
        let has_chapters = self.counters.has_chapters;
        let depth = usize::try_from(level + i64::from(has_chapters)).unwrap_or(0);
        let heading = &mut self.counters.heading;
        let depth = depth.min(heading.len());
        if let Some(last) = depth.checked_sub(1) {
            heading[last] += 1;
        }
        heading[depth..].fill(0);
        self.counters.heading_depth = depth;
        let number = self.counters.heading[..depth]
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(".");
        if let Some(label) = label {
            self.labels.push((label.to_owned(), number));
        }
    }

    fn new_theorem(&mut self) -> Parsed<()> {
        self.accept('*')?;
        let environment = self.group_text()?;
        let shared = self.option_text()?;
        let name = self.argument()?;
        self.option_tokens()?;
        self.theorems.insert(
            environment.clone(),
            Theorem {
                name,
                style: self.theorem_style,
                counter: shared.unwrap_or(environment),
            },
        );
        Ok(())
    }

    /// The name of the environment that begins at the front of the input.
    pub(super) fn begin(&mut self) -> Parsed<String> {
        if !self.accept_name("begin")? {
            return self.unexpected();
        }
        self.group_text()
    }

    pub(super) fn end(&mut self, name: &str) -> Parsed<()> {
        self.skip_white()?;
        if self.peek_name()? != "end" {
            return self.miss(format!("expected \\end{{{name}}}"));
        }
        let position = self.save();
        self.next_raw()?;
        if self.group_text()? == name {
            Ok(())
        } else {
            self.restore(position);
            self.miss(format!("expected \\end{{{name}}}"))
        }
    }

    /// The blocks of an environment, up to and including its end.
    pub(super) fn body(&mut self, name: &str, scope: Scope) -> Parsed<Vec<Block>> {
        let blocks = self.with_local_macros(|parser| parser.scoped(scope, |p| p.blocks()))?;
        self.end(name)?;
        Ok(blocks)
    }

    /// An environment with a meaning of its own.
    fn environment(&mut self) -> Parsed<Vec<Block>> {
        let name = self.begin()?;
        let scope = self.group_scope();
        Ok(match name.as_str() {
            "document" => {
                let blocks = self.scoped(scope, |parser| parser.blocks())?;
                self.end(&name)?;
                self.input = super::input::Input::new(Vec::new());
                blocks
            }
            "itemize" => vec![self.bullet_list(&name)?],
            "enumerate" => vec![self.ordered_list(&name)?],
            "description" => vec![self.definition_list(&name)?],
            "quote" | "quotation" | "verse" => {
                vec![Block::BlockQuote(self.body(&name, scope)?)]
            }
            "letter" | "sloppypar" => self.body(&name, scope)?,
            "center" => vec![Block::Div(class("center"), self.body(&name, scope)?)],
            "minipage" => {
                while self.option_tokens()?.is_some() {}
                self.group_tokens()?;
                vec![Block::Div(class("minipage"), self.body(&name, scope)?)]
            }
            "abstract" => {
                self.option_tokens()?;
                let blocks = self.body(&name, scope)?;
                self.add_metadata("abstract", MetaValue::Blocks(blocks));
                Vec::new()
            }
            "comment" => {
                self.verbatim_body(&name)?;
                Vec::new()
            }
            "verbatim" => {
                let code = self.verbatim_body(&name)?;
                vec![Block::CodeBlock(Attr::empty(), code)]
            }
            "Verbatim" | "lstlisting" => {
                let options = if self.peek_is('[')? {
                    let options = self.option_pairs()?;
                    self.skip_spaces()?;
                    options
                } else {
                    Vec::new()
                };
                let code = self.verbatim_body(&name)?;
                vec![Block::CodeBlock(listing_attributes(options, None), code)]
            }
            "code" if self.extensions.literate_haskell => {
                let code = self.verbatim_body(&name)?;
                let mut attr = class("haskell");
                attr.classes.push("literate".to_owned());
                vec![Block::CodeBlock(attr, code)]
            }
            "minted" => {
                let options = self.option_pairs()?;
                let language = self.group_text()?;
                let code = self.verbatim_body(&name)?;
                vec![Block::CodeBlock(
                    listing_attributes(options, Some(language)),
                    code,
                )]
            }
            "alltt" => {
                let scope = Scope {
                    typewriter: true,
                    ..scope
                };
                let blocks = self.body(&name, scope)?;
                blocks.into_iter().map(alltt_block).collect()
            }
            "figure" | "figure*" | "subfigure" => vec![self.figure(&name)?],
            "table" => self.table_float(&name)?,
            "tabular" | "tabular*" | "tabularx" | "longtable" | "supertabular" => {
                vec![self.table(&name)?]
            }
            "tikzpicture" if !self.extensions.raw_tex => {
                self.environment_tokens(&name)?;
                Vec::new()
            }
            "proof" => vec![self.proof(&name)?],
            "otherlanguage" => {
                self.option_tokens()?;
                let language = self.group_text()?;
                let blocks = self.body(&name, scope)?;
                match names::babel_language(&language) {
                    Some(tag) => vec![Block::Div(attributes(&[("lang", tag)]), blocks)],
                    None => blocks,
                }
            }
            _ => {
                if let Some(theorem) = self.theorems.get(&name).cloned() {
                    return Ok(vec![self.theorem(&name, &theorem)?]);
                }
                let Some(tag) = names::babel_language(&name) else {
                    return self.unexpected();
                };
                let blocks = self.body(&name, scope)?;
                vec![Block::Div(attributes(&[("lang", tag)]), blocks)]
            }
        })
    }

    /// An environment without a meaning of its own: its source with
    /// `raw_tex`, else a division.
    fn unknown_environment(&mut self) -> Parsed<Option<Block>> {
        let position = self.save();
        let name = self.begin()?;
        // These fail as they are, together with the environment around them.
        if super::math::is_math_environment(&name)
            || names::babel_language(&name).is_some()
            || self.theorems.contains_key(&name)
            || matches!(
                name.as_str(),
                "abstract"
                    | "alltt"
                    | "center"
                    | "document"
                    | "figure"
                    | "figure*"
                    | "letter"
                    | "minipage"
                    | "proof"
                    | "quotation"
                    | "quote"
                    | "sloppypar"
                    | "subfigure"
                    | "table"
                    | "verse"
            )
        {
            return self.unexpected();
        }
        self.restore(position);
        if self.extensions.raw_tex {
            let name = self.begin()?;
            let ((), options) = self.recorded(|parser| {
                while parser.peek_is('[')? && parser.option_tokens()?.is_some() {}
                Ok(())
            })?;
            let symbol_follows = self.input.clone().symbol_follows(&self.text);
            if !options.is_empty() && !symbol_follows {
                self.skip_spaces()?;
            }
            // Reading the content applies macros and sets metadata; content
            // that cannot be read stays exactly as written.
            let scope = self.group_scope();
            let noted = self.mistakes.len();
            let mut notes = Vec::new();
            let read = self.attempt(|parser| {
                let read = parser.recorded(|p| p.body(&name, scope));
                if read.is_err() {
                    notes = parser.take_skipped(noted);
                }
                read
            })?;
            self.keep_notes(notes);
            let body = match read {
                Some((_, body)) => body,
                None => self.recorded(|parser| parser.verbatim_body(&name))?.1,
            };
            let source = format!("\\begin{{{name}}}{options}{body}");
            return Ok(Some(Block::RawBlock("latex".to_owned(), source)));
        }
        let name = self.begin()?;
        let begin_end = self.last_place();
        let noted = self.mistakes.len();
        let mut notes = Vec::new();
        let division = self.attempt(|parser| {
            let ((), options) = parser.recorded_tokens(|parser| {
                while parser.option_tokens()?.is_some() {}
                Ok(())
            })?;
            let options_end = if options.is_empty() {
                begin_end
            } else {
                // Blanks and a line end belong to the options.
                let position = parser.save();
                parser.skip_spaces()?;
                let end = parser.next_place();
                parser.restore(position);
                end
            };
            let options = parser.source(&options);
            let scope = parser.group_scope();
            let blocks = parser.body(&name, scope);
            if blocks.is_err() {
                notes = parser.take_skipped(noted);
            }
            let blocks = blocks?;
            parser.skip_at(format!("\\begin{{{name}}}{options}"), options_end);
            parser.skip(format!("\\end{{{name}}}"), None);
            Ok(blocks)
        })?;
        // Pandoc says what is in it before it finds that it cannot be read.
        self.keep_notes(notes);
        if division.is_none() {
            // What cannot be read is left out with its environment.
            let ((), tokens) = self.recorded_tokens(|parser| {
                parser.with_local_macros(|parser| parser.tokens_to_end(&name, false).map(drop))
            })?;
            let body = self.source(&tokens);
            self.left_out.insert(begin_end, body.len());
            self.skip_at(format!("\\begin{{{name}}}{body}"), begin_end);
        }
        Ok(division.map(|blocks| Block::Div(class(&name), blocks)))
    }

    /// Text up to `\end{name}` as written.
    pub(super) fn verbatim_body(&mut self, name: &str) -> Parsed<String> {
        let mut code = String::new();
        loop {
            let Some(token) = self.next_raw()? else {
                return self.miss("");
            };
            if self.name(token) == "end" {
                let position = self.save();
                let end = self.attempt(Self::verbatim_group)?;
                if end.as_deref() == Some(name) {
                    break;
                }
                self.restore(position);
            } else if token.kind == Kind::Comment {
                // The end may stand after a percent sign.
                let text = token.text(&self.text);
                let end = format!("\\end{{{name}}}");
                if let Some(at) = text.find(&end) {
                    code.push_str(&text[..at]);
                    let rest = lex(&self.text, token.start() + at + end.len(), token.end());
                    self.input.push(rest);
                    break;
                }
            }
            code.push_str(token.text(&self.text));
        }
        let blank = |ch: char| ch == ' ' || ch == '\t';
        let code = match code.split_once('\n') {
            Some((first, rest)) if first.trim_matches(blank).is_empty() => rest,
            _ => &code,
        };
        let code = match code.rsplit_once('\n') {
            Some((rest, last)) if last.trim_matches(blank).is_empty() => rest,
            _ => code,
        };
        Ok(code.to_owned())
    }

    /// The items of a list and whether each has a `[label]`.
    fn items(&mut self, name: &str) -> Parsed<Vec<Item>> {
        let scope = Scope {
            list: true,
            ..self.group_scope()
        };
        let empty = self.peek_name()? == "end";
        let items = self.with_local_macros(|parser| {
            parser.scoped(scope, |parser| {
                parser.blocks()?;
                let mut items = Vec::new();
                while parser.accept_name("item")? {
                    let label = parser.item_text()?;
                    parser.skip_overlay()?;
                    items.push((label, parser.blocks()?));
                }
                Ok(items)
            })
        })?;
        self.end(name)?;
        if items.is_empty() && !empty && name != "enumerate" {
            return self.miss("expected an item");
        }
        Ok(items)
    }

    fn bullet_list(&mut self, name: &str) -> Parsed<Block> {
        self.option_tokens()?;
        let items = self.items(name)?;
        Ok(Block::BulletList(
            items.into_iter().map(|(_, blocks)| blocks).collect(),
        ))
    }

    /// The text before an item. Pandoc drops what it cannot read of it, so the
    /// text of a group without an end is read without its braces.
    fn item_text(&mut self) -> Parsed<Option<Vec<Inline>>> {
        let Some(tokens) = self.option_tokens()? else {
            return Ok(None);
        };
        if let Some(inlines) = self.attempt(|parser| parser.inlines_of(tokens.clone()))? {
            return Ok(Some(inlines));
        }
        let mut text = tokens.clone();
        text.retain(|token| {
            !token.is(&self.text, '{')
                && !token.is(&self.text, '}')
                && !matches!(self.name(*token), "bgroup" | "egroup")
        });
        if let Some(inlines) = self.attempt(|parser| parser.inlines_of(text))? {
            return Ok(Some(inlines));
        }
        let scope = self.group_scope();
        self.parse_tokens(tokens, scope, |parser| {
            let mut out = Inlines::default();
            parser.inlines(&mut out)?;
            while parser.next_raw()?.is_some() {}
            Ok(Some(out.0))
        })
    }

    fn definition_list(&mut self, name: &str) -> Parsed<Block> {
        self.option_tokens()?;
        self.skip_white()?;
        if !matches!(self.peek_name()?.as_str(), "item" | "end") {
            return self.unexpected();
        }
        let items = self.items(name)?;
        if items.is_empty() {
            return Ok(Block::Div(class(name), Vec::new()));
        }
        let mut definitions = Vec::new();
        for (label, blocks) in items {
            let Some(label) = label else {
                return self.miss("expected an item label");
            };
            definitions.push((label, vec![blocks]));
        }
        Ok(Block::DefinitionList(definitions))
    }

    fn ordered_list(&mut self, name: &str) -> Parsed<Block> {
        let mut attributes = ListAttributes {
            start: 1,
            style: ListNumberStyle::DefaultStyle,
            delimiter: ListNumberDelimiter::DefaultDelim,
        };
        if let Some(option) = self.option_tokens()?.map(|tokens| self.source(&tokens)) {
            match item_label(option.split(',').next().unwrap_or("")) {
                Some((style, delimiter)) => {
                    attributes.style = style;
                    attributes.delimiter = delimiter;
                }
                None => self.skip(format!("[{option}]"), None),
            }
        }
        let start = self.attempt(|parser| {
            parser.skip_white()?;
            if !parser.accept_name("setcounter")? || !parser.group_text()?.starts_with("enum") {
                return parser.unexpected();
            }
            let value = parser.group_text()?;
            match value.parse::<i64>().ok().and_then(|n| n.checked_add(1)) {
                Some(start) => Ok(start),
                None => parser.miss("expected a number"),
            }
        })?;
        attributes.start = start.unwrap_or(1);
        let items = self.items(name)?;
        Ok(Block::OrderedList(
            attributes,
            items.into_iter().map(|(_, blocks)| blocks).collect(),
        ))
    }

    /// Run `parse` with its own caption and label.
    fn floating<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<(T, Float)> {
        let outer = std::mem::take(&mut self.float);
        let result = parse(self);
        let float = std::mem::replace(&mut self.float, outer);
        result.map(|value| (value, float))
    }

    fn figure(&mut self, name: &str) -> Parsed<Block> {
        let placement = self.option_text()?;
        if name == "subfigure" {
            // The width is no length that Pandoc reads.
            for token in self.group_tokens()? {
                if token.kind == Kind::Control {
                    self.skip(token.text(&self.text).to_owned(), Some(token));
                }
            }
        }
        let scope = self.group_scope();
        let outer = std::mem::replace(&mut self.in_figure, true);
        let parsed = self.floating(|parser| parser.body(name, scope));
        self.in_figure = outer;
        let (blocks, float) = parsed?;
        let mut attr = Attr::empty();
        if let Some(placement) = placement.filter(|_| name != "subfigure") {
            attr = attributes(&[("latex-placement", &placement)]);
        }
        if let Some(label) = float.label {
            let number = self.counters.next_figure();
            self.labels.push((label.clone(), number));
            attr.identifier = label;
        }
        let content = blocks.into_iter().filter_map(figure_block).collect();
        Ok(Block::Figure(attr, caption(float.caption), content))
    }

    fn table_float(&mut self, name: &str) -> Parsed<Vec<Block>> {
        self.option_tokens()?;
        let scope = self.group_scope();
        let (mut blocks, float) = self.floating(|parser| parser.body(name, scope))?;
        if self.caption_tables(&mut blocks, &float) {
            self.count_table(&float);
        }
        Ok(blocks)
    }

    fn count_table(&mut self, float: &Float) {
        if let Some(label) = &float.label {
            let number = self.counters.next_table();
            self.labels.push((label.clone(), number));
        }
    }

    /// Give the tables of a float its caption and label. Returns whether
    /// there are any.
    fn caption_tables(&mut self, blocks: &mut [Block], float: &Float) -> bool {
        let mut found = false;
        for block in blocks {
            match block {
                Block::Table(table) => {
                    found = true;
                    if table.caption.long.is_empty() && float.caption.is_some() {
                        table.caption = caption(float.caption.clone());
                    }
                    if let Some(label) = &float.label {
                        if table.attr.identifier.is_empty() {
                            table.attr.identifier.clone_from(label);
                        }
                        super::finish::remove_table_label(table, label);
                    }
                }
                Block::Div(_, blocks) | Block::BlockQuote(blocks) => {
                    found |= self.caption_tables(blocks, float);
                }
                _ => {}
            }
        }
        found
    }

    fn table(&mut self, name: &str) -> Parsed<Block> {
        let (table, float) = self.floating(|parser| parser.tabular(name))?;
        let mut blocks = [Block::Table(Box::new(table))];
        if name == "longtable" {
            // The caption of a surrounding float does not reach this table.
            self.float = Float::default();
            self.caption_tables(&mut blocks, &float);
            self.count_table(&float);
        } else {
            if float.caption.is_some() {
                self.float.caption = float.caption;
            }
            if float.label.is_some() {
                self.float.label = float.label;
            }
        }
        let [table] = blocks;
        Ok(table)
    }

    fn proof(&mut self, name: &str) -> Parsed<Block> {
        let title = self.option()?.unwrap_or_else(|| vec![string("Proof")]);
        let scope = self.group_scope();
        let mut blocks = self.body(name, scope)?;
        let mut heading = Inlines(title);
        heading.0.push(string("."));
        if let [.., Inline::Str(_), Inline::Str(_)] = heading.0.as_slice() {
            heading.0.pop();
            heading.text(".");
        }
        let mut lead = vec![Inline::Emph(heading.0)];
        match blocks.first_mut() {
            Some(Block::Para(first)) => {
                lead.push(Inline::Space);
                lead.append(first);
                *first = lead;
            }
            _ => blocks.insert(0, Block::Para(lead)),
        }
        let mark = string("\u{a0}◻");
        match blocks.last_mut() {
            Some(Block::Para(last)) => last.push(mark),
            _ => blocks.push(Block::Para(vec![mark])),
        }
        Ok(Block::Div(class("proof"), blocks))
    }

    fn theorem(&mut self, name: &str, theorem: &Theorem) -> Parsed<Block> {
        let title = self.option()?;
        let scope = self.group_scope();
        let mut blocks = self.body(name, scope)?;
        // The first label of its paragraphs names the theorem.
        let mut label = None;
        for block in &mut blocks {
            let Block::Para(inlines) = block else {
                continue;
            };
            label = inlines.iter().find_map(|inline| match inline {
                Inline::Span(attr, _) if super::finish::is_label_span(inline) => {
                    Some(attr.identifier.clone())
                }
                _ => None,
            });
            if let Some(label) = &label {
                super::finish::remove_label(inlines, label);
                let leading = inlines
                    .iter()
                    .take_while(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
                    .count();
                inlines.drain(..leading);
                break;
            }
        }
        let count = self
            .theorem_counts
            .entry(theorem.counter.clone())
            .or_default();
        let number = self.counters.next_theorem(count);
        if theorem.style == TheoremStyle::Plain {
            super::finish::emphasize(&mut blocks);
        }
        let mut heading = theorem.name.clone();
        heading.push(Inline::Space);
        heading.push(string(number.clone()));
        let mut lead = vec![if theorem.style == TheoremStyle::Remark {
            Inline::Emph(heading)
        } else {
            Inline::Strong(heading)
        }];
        match title {
            Some(title) => {
                lead.push(Inline::Space);
                let mut shown = Inlines::default();
                shown.text("(");
                shown.append(title);
                shown.text(").");
                lead.extend(shown.0);
            }
            None => lead.push(string(".")),
        }
        lead.push(Inline::Space);
        match blocks.first_mut() {
            Some(Block::Para(first)) => {
                lead.push(Inline::Space);
                lead.append(first);
                *first = lead;
            }
            _ => blocks.insert(0, Block::Para(lead)),
        }
        let mut attr = class(name);
        if let Some(label) = label {
            self.labels.push((label.clone(), number));
            attr.identifier = label;
        }
        Ok(Block::Div(attr, blocks))
    }

    /// Insert the tokens of the files that a command such as `include` names.
    pub(super) fn include_file(&mut self, command: &str) -> Parsed<()> {
        self.option_tokens()?;
        self.skip_spaces()?;
        let names = if self.peek_is('{')? {
            self.group_text()?
        } else {
            let mut name = String::new();
            while let Some(token) = self.peek_raw().filter(|token| {
                !matches!(token.kind, Kind::Space | Kind::Newline | Kind::Comment)
                    && token.kind != Kind::Control
            }) {
                name.push_str(token.text(&self.text));
                self.next_raw()?;
            }
            if name.is_empty() {
                return self.unexpected();
            }
            name
        };
        if self.include_depth >= super::MAX_INCLUDES {
            return Err(Miss::Fatal(super::error("too many included files")));
        }
        let at = self.next_place();
        for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let has_extension = name.rsplit('/').next().is_some_and(|n| n.contains('.'));
            let path = match command {
                "usepackage" => format!("{name}.sty"),
                "include" if !name.ends_with(".tex") => format!("{name}.tex"),
                _ if !has_extension => format!("{name}.tex"),
                _ => name.to_owned(),
            };
            let text = (self.include)(&path);
            if text.is_none() {
                let missing = if command == "usepackage" {
                    Mistake::MissingPackage(path.clone())
                } else {
                    Mistake::MissingInclude(path.clone())
                };
                self.mistakes.push((at, missing));
            }
            if let Some(text) = text {
                self.include_depth += 1;
                let start = self.text.len();
                let tokens = self.synthesize(&text);
                self.included_files.push((start, self.text.len(), path));
                self.input.push(tokens);
            }
        }
        Ok(())
    }

    /// The text of a listing whose command ends at `at`.
    fn included_code(&mut self, path: String, at: usize) -> String {
        (self.include)(&path).unwrap_or_else(|| {
            self.mistakes.push((at, Mistake::MissingInclude(path)));
            String::new()
        })
    }
}

type Item = (Option<Vec<Inline>>, Vec<Block>);

fn heading_level(name: &str) -> Option<i64> {
    Some(match name {
        "part" => -1,
        "chapter" => 0,
        "section" => 1,
        "subsection" => 2,
        "subsubsection" | "frametitle" => 3,
        "paragraph" | "framesubtitle" => 4,
        "subparagraph" => 5,
        "minisec" => 6,
        _ => return None,
    })
}

/// The style and delimiter an `enumerate` label such as `(a)` asks for.
fn item_label(label: &str) -> Option<(ListNumberStyle, ListNumberDelimiter)> {
    let (opened, rest) = match label.strip_prefix('(') {
        Some(rest) => (true, rest),
        None => (false, label),
    };
    let (number, delimiter) = if let Some(number) = rest.strip_suffix(')') {
        let delimiter = if opened {
            ListNumberDelimiter::TwoParens
        } else {
            ListNumberDelimiter::OneParen
        };
        (number, delimiter)
    } else {
        (
            rest.strip_suffix('.').filter(|_| !opened)?,
            ListNumberDelimiter::Period,
        )
    };
    let all = |digits: &str| !number.is_empty() && number.chars().all(|ch| digits.contains(ch));
    let single = number.len() == 1;
    let style = if all("0123456789") {
        ListNumberStyle::Decimal
    } else if number == "i" || !single && all("ivxlcdm") {
        ListNumberStyle::LowerRoman
    } else if number == "I" || !single && all("IVXLCDM") {
        ListNumberStyle::UpperRoman
    } else if single && number.bytes().all(|byte| byte.is_ascii_lowercase()) {
        ListNumberStyle::LowerAlpha
    } else if single && number.bytes().all(|byte| byte.is_ascii_uppercase()) {
        ListNumberStyle::UpperAlpha
    } else {
        return None;
    };
    Some((style, delimiter))
}

/// The lines of a listing from `firstline` to `lastline`.
fn selected_lines(code: &str, options: &[(String, String)]) -> String {
    let option = |name: &str| {
        let (_, value) = options.iter().find(|(key, _)| key == name)?;
        value.trim().parse::<i64>().ok()
    };
    let count = |lines: i64| usize::try_from(lines).unwrap_or(0);
    let first = count(option("firstline").unwrap_or(1).saturating_sub(1));
    let last = option("lastline").map_or(usize::MAX, count);
    let lines = code.strip_suffix('\n').unwrap_or(code).split('\n');
    let lines: Vec<&str> = lines.take(last).skip(first).collect();
    lines.join("\n")
}

/// Attributes of a code block from the options of `listings`, `minted` and
/// `fancyvrb`.
fn listing_attributes(options: Vec<(String, String)>, language: Option<String>) -> Attr {
    let mut attr = Attr::empty();
    attr.classes.extend(language);
    for (key, value) in options {
        match key.as_str() {
            "numbers" if value == "left" => attr.classes.insert(0, "numberLines".to_owned()),
            "language" => attr.classes.push(names::listings_class(&value)),
            "label" => attr.identifier.clone_from(&value),
            _ => {}
        }
        let key = if key == "firstnumber" {
            "startFrom".to_owned()
        } else {
            key
        };
        attr.key_values.push((key, value));
    }
    attr
}

fn caption(caption: Option<(Option<Vec<Inline>>, Vec<Inline>)>) -> Caption {
    match caption {
        Some((short, long)) => Caption {
            short,
            long: vec![Block::Plain(long)],
        },
        None => Caption {
            short: None,
            long: Vec::new(),
        },
    }
}

/// A paragraph that is only an image without its own description becomes plain
/// content of the figure; labels beside it name the figure instead.
fn figure_block(block: Block) -> Option<Block> {
    match block {
        Block::Para(mut inlines) => {
            let mut content = inlines
                .iter()
                .filter(|inline| !super::finish::is_label_span(inline));
            match (content.next(), content.next()) {
                (None, _) => return None,
                (Some(Inline::Image(attr, alternative, target)), None) if matches!(alternative.as_slice(), [Inline::Str(text)] if text == "image") =>
                {
                    let image = Inline::Image(attr.clone(), Vec::new(), target.clone());
                    inlines = vec![image];
                    return Some(Block::Plain(inlines));
                }
                _ => {}
            }
            Some(Block::Para(inlines))
        }
        Block::Div(attr, blocks) => Some(Block::Div(
            attr,
            blocks.into_iter().filter_map(figure_block).collect(),
        )),
        other => Some(other),
    }
}

/// `alltt` keeps blanks as raw spaces and line ends as breaks.
fn alltt_block(block: Block) -> Block {
    match block {
        Block::Para(inlines) => Block::Para(alltt(inlines)),
        other => other,
    }
}

fn alltt(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();
    for inline in inlines {
        match inline {
            Inline::Space => out.push(Inline::RawInline("latex".to_owned(), "\\ ".to_owned())),
            Inline::SoftBreak => out.push(Inline::LineBreak),
            Inline::Str(text) => out.push(Inline::Code(Attr::empty(), text)),
            Inline::Emph(children) => out.push(Inline::Emph(alltt(children))),
            Inline::Strong(children) => out.push(Inline::Strong(alltt(children))),
            Inline::Span(attr, children) => out.push(Inline::Span(attr, alltt(children))),
            other => out.push(other),
        }
    }
    out
}
