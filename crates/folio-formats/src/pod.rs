//! Reader for Perl Plain Old Documentation (POD).
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::inline_list_to_identifier;
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, Target,
};
use folio_core::resource::ConversionContext;

const MAX_SOURCE_BYTES: usize = folio_core::resource::MAX_INPUT_BYTES as usize;

pub struct PodReader;

impl Reader for PodReader {
    fn supports_extension(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("pod")
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new("pod", "input exceeds the 128 MiB limit"));
        }
        let input = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("pod", format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        let normalized = normalize_source(input, tab_stop, options.preserve_tabs)?;
        let mut parser = Parser {
            lines: normalized.lines().collect(),
            at: 0,
            depth: 0,
        };
        parser.skip_to_command();
        let blocks = parser.blocks()?;
        if parser.at < parser.lines.len() {
            return Err(parser.error("unexpected command"));
        }
        Ok(Document {
            api_version: vec![1, 23, 1, 2],
            blocks,
            ..Document::empty()
        })
    }
}

fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "pod",
            "tab stop must be greater than zero",
        ));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        let additional = if ch == '\t' && !preserve_tabs {
            tab_stop - column % tab_stop
        } else {
            ch.len_utf8()
        };
        if normalized.len().saturating_add(additional) > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "pod",
                "expanded input exceeds the 128 MiB limit",
            ));
        }
        if ch == '\t' && !preserve_tabs {
            normalized.extend(std::iter::repeat_n(' ', additional));
            column = column.saturating_add(additional);
        } else {
            normalized.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column = column.saturating_add(1);
            }
        }
    }
    Ok(normalized)
}

/// Lists and formatting codes nested deeper than this are rejected.
const MAX_DEPTH: usize = 128;

struct Parser<'a> {
    lines: Vec<&'a str>,
    at: usize,
    depth: usize,
}

/// How the items of a list are introduced.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Marker {
    Bullet,
    Number,
    Term,
}

impl Parser<'_> {
    fn error(&self, message: &str) -> FormatError {
        FormatError::new("pod", format!("line {}: {message}", self.at + 1))
    }

    /// Text outside commands is program source.
    fn skip_to_command(&mut self) {
        while self
            .lines
            .get(self.at)
            .is_some_and(|line| command(line).is_none())
        {
            self.at += 1;
        }
    }

    fn skip_blank(&mut self) {
        while self
            .lines
            .get(self.at)
            .is_some_and(|line| line.trim().is_empty())
        {
            self.at += 1;
        }
    }

    /// The rest of a paragraph, from `first` to the next blank line.
    fn paragraph(&mut self, first: &str) -> String {
        let mut text = first.to_owned();
        self.at += 1;
        while let Some(line) = self
            .lines
            .get(self.at)
            .filter(|line| !line.trim().is_empty())
        {
            text.push('\n');
            text.push_str(line);
            self.at += 1;
        }
        text
    }

    /// Blocks up to a command that ends the enclosing structure.
    fn blocks(&mut self) -> Result<Vec<Block>, FormatError> {
        let mut blocks = Vec::new();
        loop {
            self.skip_blank();
            let Some(&line) = self.lines.get(self.at) else {
                return Ok(blocks);
            };
            if line.starts_with([' ', '\t']) {
                blocks.push(self.verbatim());
                continue;
            }
            let Some((name, argument)) = command(line) else {
                let text = self.paragraph(line);
                blocks.push(Block::Para(trim_start(inlines(&text)?)));
                continue;
            };
            match name {
                "item" | "back" | "end" => return Ok(blocks),
                "cut" => {
                    self.at += 1;
                    self.skip_to_command();
                }
                "pod" | "encoding" => {
                    self.paragraph(argument);
                }
                "head1" | "head2" | "head3" | "head4" | "head5" | "head6" => {
                    let level = i64::from(name.as_bytes()[4] - b'0');
                    let mut title = self.paragraph(argument.trim_start());
                    if title.is_empty() {
                        // The title may follow a blank line.
                        self.skip_blank();
                        if let Some(&line) = self.lines.get(self.at) {
                            title = format!(" {}", self.paragraph(line));
                        }
                    }
                    blocks.push(Block::Header(level, Attr::empty(), inlines(&title)?));
                }
                "over" => {
                    self.paragraph(argument);
                    blocks.push(self.nested(Self::list)?);
                }
                "begin" => {
                    let format = argument.split_whitespace().next().unwrap_or("").to_owned();
                    if format.is_empty() || format == ":" {
                        return Err(self.error("=begin requires a format"));
                    }
                    self.paragraph(argument);
                    blocks.push(match format.strip_prefix(':') {
                        Some(class) => {
                            let contents = self.nested(Self::blocks)?;
                            self.end(&format)?;
                            Block::Div(class_attr(class), contents)
                        }
                        None => self.raw_block(&format)?,
                    });
                }
                "for" => {
                    let argument = argument.trim_start();
                    let end = argument.find(char::is_whitespace).unwrap_or(argument.len());
                    let (format, first) = argument.split_at(end);
                    let text = self.paragraph(first);
                    blocks.push(match format.strip_prefix(':') {
                        Some(class) => Block::Div(
                            class_attr(class),
                            vec![Block::Para(trim_start(inlines(&text)?))],
                        ),
                        None => Block::RawBlock(format.to_owned(), text + "\n"),
                    });
                }
                _ => return Err(self.error("unknown command")),
            }
        }
    }

    fn nested<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, FormatError>,
    ) -> Result<T, FormatError> {
        if self.depth == MAX_DEPTH {
            return Err(self.error("nesting exceeds 128 levels"));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    /// Consume `=end format`.
    fn end(&mut self, format: &str) -> Result<(), FormatError> {
        match self.lines.get(self.at).and_then(|line| command(line)) {
            Some(("end", argument)) if argument.trim() == format => {
                self.paragraph(argument);
                Ok(())
            }
            _ => Err(self.error("unexpected end of =begin (expected =end)")),
        }
    }

    fn raw_block(&mut self, format: &str) -> Result<Block, FormatError> {
        self.skip_blank();
        let mut text = String::new();
        while let Some(line) = self.lines.get(self.at) {
            if matches!(command(line), Some(("end", _))) {
                break;
            }
            text.push_str(line);
            text.push('\n');
            self.at += 1;
        }
        self.end(format)?;
        Ok(Block::RawBlock(format.to_owned(), text))
    }

    /// Verbatim paragraphs separated only by blank lines belong together.
    fn verbatim(&mut self) -> Block {
        let mut code = String::new();
        loop {
            let first = self.lines[self.at];
            code.push_str(&self.paragraph(first));
            code.push('\n');
            let end = self.at;
            self.skip_blank();
            let continues = self
                .lines
                .get(self.at)
                .is_some_and(|line| line.starts_with([' ', '\t']));
            if !continues {
                self.at = end;
                return Block::CodeBlock(Attr::empty(), code);
            }
            code.push_str(&"\n".repeat(self.at - end));
        }
    }

    /// The contents of `=over`, up to and including `=back`.
    fn list(&mut self) -> Result<Block, FormatError> {
        let leading = self.blocks()?;
        let mut items: Vec<(String, Vec<Block>)> = Vec::new();
        while let Some(("item", argument)) = self.lines.get(self.at).and_then(|line| command(line))
        {
            if !leading.is_empty() {
                return Err(self.error("=item after text in =over"));
            }
            let title = self.item_title(argument);
            items.push((title, self.blocks()?));
        }
        let Some(("back", argument)) = self.lines.get(self.at).and_then(|line| command(line))
        else {
            return Err(self.error("=over without matching =back"));
        };
        self.paragraph(argument);
        if items.is_empty() {
            return Ok(Block::BlockQuote(leading));
        }
        let mut markers: Vec<Marker> = items.iter().map(|(title, _)| marker(title)).collect();
        let starts_at_one = matches!(items[0].0.as_str(), "1" | "1.");
        if markers[0] == Marker::Number && !starts_at_one {
            markers[0] = Marker::Term;
        }
        let kind = markers[0];
        let uniform = markers.iter().all(|marker| *marker == kind);
        Ok(match kind {
            Marker::Bullet if uniform => {
                Block::BulletList(items.into_iter().map(|(_, contents)| contents).collect())
            }
            Marker::Number if uniform => Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                items.into_iter().map(|(_, contents)| contents).collect(),
            ),
            _ => {
                let mut entries = Vec::new();
                for (title, contents) in items {
                    let term = Inline::Span(Attr::empty(), inlines(&title)?);
                    entries.push((vec![term], vec![contents]));
                }
                Block::DefinitionList(entries)
            }
        })
    }

    /// A bullet may share its paragraph with the item's text.
    fn item_title(&mut self, argument: &str) -> String {
        let argument = argument.trim();
        let continues = self
            .lines
            .get(self.at + 1)
            .is_some_and(|line| !line.trim().is_empty());
        if marker(argument) != Marker::Term && continues {
            self.at += 1;
            return argument.to_owned();
        }
        self.paragraph(argument)
    }
}

fn marker(title: &str) -> Marker {
    let digits = title.strip_suffix('.').unwrap_or(title);
    if title.is_empty() || title == "*" {
        Marker::Bullet
    } else if !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit()) {
        Marker::Number
    } else {
        Marker::Term
    }
}

fn class_attr(class: &str) -> Attr {
    Attr {
        classes: vec![class.to_owned()],
        ..Attr::empty()
    }
}

fn command(line: &str) -> Option<(&str, &str)> {
    let text = line.strip_prefix('=')?;
    if !text.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        return None;
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    Some((&text[..end], &text[end..]))
}

fn inlines(text: &str) -> Result<Vec<Inline>, FormatError> {
    let chars: Vec<char> = text.chars().collect();
    let mut parser = InlineParser {
        chars: &chars,
        at: 0,
        depth: 0,
        is_scan: false,
    };
    let parsed = parser.sequence(None)?;
    Ok(finish(parsed))
}

/// Drop trailing space and join neighbouring text.
fn finish(parsed: Vec<Inline>) -> Vec<Inline> {
    let mut result: Vec<Inline> = Vec::with_capacity(parsed.len());
    for inline in parsed {
        match (result.last_mut(), inline) {
            (Some(Inline::Str(first)), Inline::Str(second)) => first.push_str(&second),
            (Some(Inline::Space), Inline::Space) => {}
            (_, inline) => result.push(inline),
        }
    }
    while result.last() == Some(&Inline::Space) {
        result.pop();
    }
    result
}

fn trim_start(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let blank = inlines
        .iter()
        .take_while(|inline| **inline == Inline::Space)
        .count();
    inlines.drain(..blank);
    inlines
}

struct InlineParser<'a> {
    chars: &'a [char],
    at: usize,
    depth: usize,
    /// Only look for the end of a link; its parts are read afterwards.
    is_scan: bool,
}

impl InlineParser<'_> {
    /// The brackets that open a formatting code here, if one does.
    fn opening(&self) -> Option<usize> {
        if !self.chars.get(self.at)?.is_ascii_uppercase() {
            return None;
        }
        let count = self.chars[self.at + 1..]
            .iter()
            .take_while(|ch| **ch == '<')
            .count();
        if count == 0 {
            return None;
        }
        // Several brackets only count when a space sets them off.
        let spaced = self
            .chars
            .get(self.at + 1 + count)
            .is_some_and(|ch| ch.is_whitespace());
        Some(if count > 1 && spaced { count } else { 1 })
    }

    fn closes(&self, count: usize) -> bool {
        let closed = self.chars[self.at..]
            .iter()
            .take(count)
            .filter(|ch| **ch == '>')
            .count()
            == count;
        closed && (count == 1 || self.at > 0 && self.chars[self.at - 1].is_whitespace())
    }

    /// Inlines up to the given closing brackets, which are consumed.
    fn sequence(&mut self, close: Option<usize>) -> Result<Vec<Inline>, FormatError> {
        let mut out = Vec::new();
        while self.at < self.chars.len() {
            if let Some(count) = close
                && self.closes(count)
            {
                self.at += count;
                return Ok(out);
            }
            let ch = self.chars[self.at];
            if let Some(count) = self.opening() {
                self.formatting(ch, count, &mut out)?;
            } else if ch.is_whitespace() {
                out.push(Inline::Space);
                self.at += 1;
            } else {
                match out.last_mut() {
                    Some(Inline::Str(text)) => text.push(ch),
                    _ => out.push(Inline::Str(ch.to_string())),
                }
                self.at += 1;
            }
        }
        if close.is_some() {
            return Err(FormatError::new("pod", "unterminated formatting code"));
        }
        Ok(out)
    }

    fn formatting(
        &mut self,
        code: char,
        count: usize,
        out: &mut Vec<Inline>,
    ) -> Result<(), FormatError> {
        if self.depth == MAX_DEPTH {
            return Err(FormatError::new("pod", "nesting exceeds 128 levels"));
        }
        self.at += 1 + count;
        let start = self.at;
        self.depth += 1;
        let inner = match code {
            'L' if !self.is_scan => Vec::new(),
            _ => trim_edges(self.sequence(Some(count))?, count),
        };
        self.depth -= 1;
        match code {
            'B' => out.push(Inline::Strong(inner)),
            'I' => out.push(Inline::Emph(inner)),
            'C' => out.push(Inline::Code(Attr::empty(), plain(&inner))),
            'F' => out.push(Inline::Span(class_attr("filename"), inner)),
            'S' => out.extend(inner),
            'X' | 'Z' => {}
            'E' => {
                let name: String = self.chars[start..self.at - count].iter().collect();
                let text = entity(&name).unwrap_or_else(|| format!("E<{name}>"));
                out.push(Inline::Str(text));
            }
            'L' if self.is_scan => {}
            'L' => {
                let link = self.link(count)?;
                out.push(link);
            }
            _ => {
                return Err(FormatError::new(
                    "pod",
                    format!("unknown Pod formatting code {code}"),
                ));
            }
        }
        Ok(())
    }

    fn link(&mut self, count: usize) -> Result<Inline, FormatError> {
        let start = self.at;
        self.depth += 1;
        let outer = std::mem::replace(&mut self.is_scan, true);
        self.sequence(Some(count))?;
        self.is_scan = outer;
        self.depth -= 1;
        let depth = self.depth;
        let read = |chars: &[char]| {
            let mut parser = InlineParser {
                chars,
                at: 0,
                depth,
                is_scan: false,
            };
            parser.sequence(None).map(finish)
        };
        let source = &self.chars[start..self.at - count];
        let mut level = 0_usize;
        let bar = source.iter().position(|ch| {
            match ch {
                '<' => level += 1,
                '>' => level = level.saturating_sub(1),
                _ => {}
            }
            *ch == '|' && level == 0
        });
        let (label, target) = match bar {
            Some(bar) => (Some(&source[..bar]), &source[bar + 1..]),
            None => (None, source),
        };
        let target: String = target.iter().collect();
        let target = target.trim();
        let label = label.map(read).transpose()?;
        let read = |text: &str| read(&text.chars().collect::<Vec<_>>());
        let is_address = target.split_once(':').is_some_and(|(scheme, rest)| {
            !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
                && !rest.starts_with(':')
        });
        if is_address {
            let url = plain(&read(target)?);
            let label = label.unwrap_or_else(|| vec![Inline::Str(url.clone())]);
            return Ok(link_to(Attr::empty(), label, url));
        }
        let (manual, section) = match target.split_once('/') {
            Some((manual, section)) => {
                let quoted = section
                    .strip_prefix('"')
                    .and_then(|rest| rest.strip_suffix('"'))
                    .filter(|inner| !inner.is_empty());
                (manual, quoted.unwrap_or(section))
            }
            None => (target, ""),
        };
        if manual.is_empty() && section.is_empty() {
            return Err(FormatError::new("pod", "link without a target"));
        }
        let (manual, section) = (read(manual)?, read(section)?);
        let quoted = || Inline::Quoted(folio_core::model::QuoteType::DoubleQuote, section.clone());
        if manual.is_empty() {
            let label = label.unwrap_or_else(|| vec![quoted()]);
            let anchor = inline_list_to_identifier(Default::default(), &section);
            return Ok(link_to(Attr::empty(), label, format!("#{anchor}")));
        }
        let mut key_values = vec![("manual".to_owned(), plain(&manual))];
        if !section.is_empty() {
            key_values.push(("section".to_owned(), plain(&section)));
        }
        let label = label.unwrap_or_else(|| {
            let mut label = Vec::new();
            if !section.is_empty() {
                label.extend([
                    quoted(),
                    Inline::Space,
                    Inline::Str("in".into()),
                    Inline::Space,
                ]);
            }
            label.extend(manual);
            label
        });
        let attr = Attr {
            key_values,
            ..Attr::empty()
        };
        Ok(link_to(attr, label, String::new()))
    }
}

fn trim_edges(inner: Vec<Inline>, count: usize) -> Vec<Inline> {
    let mut inner = finish(inner);
    if count > 1 {
        inner = trim_start(inner);
    }
    trim_start(inner)
}

fn link_to(attr: Attr, label: Vec<Inline>, url: String) -> Inline {
    Inline::Link(
        attr,
        label,
        Target {
            url,
            title: String::new(),
        },
    )
}

fn plain(inlines: &[Inline]) -> String {
    crate::layout::blocks::stringify(inlines)
}

fn entity(name: &str) -> Option<String> {
    let number = |digits: &str, radix| {
        u32::from_str_radix(digits, radix)
            .ok()
            .and_then(char::from_u32)
            .map(String::from)
    };
    if let Some(digits) = name.strip_prefix("0x") {
        return number(digits, 16);
    }
    if name.starts_with(|ch: char| ch.is_ascii_digit()) {
        return if name.len() > 1 && name.starts_with('0') {
            number(name, 8)
        } else {
            number(name, 10)
        };
    }
    match name {
        "sol" => Some("/".into()),
        "verbar" => Some("|".into()),
        _ => crate::common::decode_named_entity(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::resource::ResourceOptions;
    use std::path::PathBuf;

    fn read(text: &[u8]) -> Result<Document, FormatError> {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        PodReader.read(text, &FormatOptions::default(), &mut context)
    }

    #[test]
    fn nested_links_are_read_in_linear_time() {
        let source = format!("=pod\n\n{}a{}\n", "L<".repeat(100), "|b>".repeat(100));
        assert_eq!(read(source.as_bytes()).unwrap().blocks.len(), 1);
    }

    #[test]
    fn reads_headings_nested_formatting_links_and_lists() {
        let input = b"ordinary Perl\r\n=head1 NAME\r\n\r\nB<bold and I<nested>> C<< x < y >> L<label|https://example.test/>\r\n\r\n=over 4\r\n\r\n=item * first\r\n\r\nbody text\r\n\r\n=item second\r\n\r\n=back\r\n\r\n=cut\r\nignored Perl";
        let doc = read(input).unwrap();
        assert_eq!(doc.blocks.len(), 3);
        assert!(matches!(&doc.blocks[0], Block::Header(1, _, _)));
        let Block::Para(inlines) = &doc.blocks[1] else {
            panic!("expected paragraph");
        };
        assert!(matches!(inlines[0], Inline::Strong(_)));
        assert!(
            inlines
                .iter()
                .any(|inline| matches!(inline, Inline::Code(_, code) if code == "x < y")),
            "{inlines:?}"
        );
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Link(_, _, Target { url, .. }) if url == "https://example.test/"
        )));
        assert!(matches!(&doc.blocks[2], Block::DefinitionList(items) if items.len() == 2));
    }

    #[test]
    fn reads_independent_fixture_and_begin_raw_block() {
        let source = include_bytes!("../tests/compat/pod/reader/ordinary.pod");
        let doc = read(source).unwrap();
        assert!(
            doc.blocks
                .iter()
                .any(|block| matches!(block, Block::Header(1, _, _)))
        );
        assert!(doc.blocks.iter().any(|block| matches!(block, Block::RawBlock(format, text) if format == "html" && text.contains("Retained as an HTML raw block."))));
        assert!(doc.metadata.is_empty());
    }

    #[test]
    fn empty_minimal_and_malformed_inputs_match_recovery_without_panicking() {
        assert!(read(b"").unwrap().blocks.is_empty());
        assert_eq!(read(b"ordinary source only").unwrap().blocks.len(), 0);
        assert!(read(b"=head1 Minimal\n").unwrap().blocks.len() == 1);
        for input in [
            b"=head1 Broken\n\nB<unfinished\n".as_slice(),
            b"=over 4\n=item one\nbody\n",
            b"=begin html\nraw\n",
        ] {
            let result = std::panic::catch_unwind(|| read(input));
            assert!(result.is_ok());
            assert!(result.unwrap().is_err());
        }
    }
}
