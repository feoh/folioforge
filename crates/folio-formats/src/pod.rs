//! Reader for Perl Plain Old Documentation (POD).
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Attr, Block, Document, Inline, Target};
use folio_core::resource::ConversionContext;

const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;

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
            return Err(FormatError::new("pod", "input exceeds the 32 MiB limit"));
        }
        let input = std::str::from_utf8(source)
            .map_err(|error| FormatError::new("pod", format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        let normalized = normalize_source(input, tab_stop, options.preserve_tabs)?;
        let lines: Vec<&str> = normalized.lines().collect();
        let mut parser = Parser {
            lines: &lines,
            at: 0,
            active: false,
            stopped: false,
        };
        let blocks = parser.blocks(false)?;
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
                "expanded input exceeds the 32 MiB limit",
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

struct Parser<'a> {
    lines: &'a [&'a str],
    at: usize,
    active: bool,
    stopped: bool,
}

impl Parser<'_> {
    fn blocks(&mut self, nested: bool) -> Result<Vec<Block>, FormatError> {
        let mut blocks = Vec::new();
        while self.at < self.lines.len() && !self.stopped {
            let line = self.lines[self.at];
            if !self.active {
                if is_command(line, "pod")
                    || is_command(line, "head1")
                    || is_command(line, "head2")
                    || is_command(line, "head3")
                    || is_command(line, "head4")
                    || is_command(line, "over")
                    || is_command(line, "begin")
                {
                    self.active = true;
                } else {
                    self.at += 1;
                    continue;
                }
            }
            if line.trim().is_empty() {
                self.at += 1;
                continue;
            }
            if line.starts_with([' ', '\t']) {
                let mut code = String::new();
                while self.at < self.lines.len()
                    && !self.lines[self.at].trim().is_empty()
                    && self.lines[self.at].starts_with([' ', '\t'])
                {
                    code.push_str(self.lines[self.at]);
                    code.push('\n');
                    self.at += 1;
                }
                blocks.push(Block::CodeBlock(Attr::empty(), code));
                continue;
            }
            if let Some((command, argument)) = command(line) {
                match command {
                    "cut" => {
                        self.stopped = true;
                        self.at += 1;
                    }
                    "pod" | "encoding" => self.at += 1,
                    "head1" | "head2" | "head3" | "head4" => {
                        let level = command[4..].parse::<i64>().unwrap_or(1);
                        blocks.push(Block::Header(
                            level,
                            Attr::empty(),
                            parse_inlines(argument)?,
                        ));
                        self.at += 1;
                    }
                    "over" => blocks.push(self.list()?),
                    "item" => return Err(self.error("=item outside =over")),
                    "back" => {
                        if nested {
                            return Ok(blocks);
                        }
                        return Err(self.error("=back outside =over"));
                    }
                    "begin" => blocks.push(self.raw_block(argument)?),
                    "end" => return Err(self.error("=end without matching =begin")),
                    "for" => {
                        let mut parts = argument.splitn(2, char::is_whitespace);
                        let format = parts.next().unwrap_or("");
                        let text = parts.next().unwrap_or("").trim_start();
                        if !format.is_empty() {
                            blocks.push(Block::RawBlock(format.to_owned(), format!("{text}\n")));
                        }
                        self.at += 1;
                    }
                    _ => {
                        self.at += 1;
                    }
                }
            } else {
                let mut paragraph = Vec::new();
                while self.at < self.lines.len()
                    && !self.lines[self.at].trim().is_empty()
                    && command(self.lines[self.at]).is_none()
                {
                    paragraph.push(self.lines[self.at].trim());
                    self.at += 1;
                }
                let text = paragraph.join(" ");
                if !text.is_empty() {
                    blocks.push(Block::Para(parse_inlines(&text)?));
                }
            }
        }
        Ok(blocks)
    }

    fn list(&mut self) -> Result<Block, FormatError> {
        self.at += 1;
        let mut items: Vec<(Vec<Inline>, Vec<Vec<Block>>)> = Vec::new();
        while self.at < self.lines.len() && !self.stopped {
            while self.at < self.lines.len() && self.lines[self.at].trim().is_empty() {
                self.at += 1;
            }
            if self.at >= self.lines.len() {
                break;
            }
            match command(self.lines[self.at]) {
                Some(("back", _)) => {
                    self.at += 1;
                    return Ok(Block::DefinitionList(items));
                }
                Some(("item", title)) => {
                    self.at += 1;
                    let title = title.trim();
                    let term = if title.is_empty() {
                        Vec::new()
                    } else {
                        vec![Inline::Span(Attr::empty(), parse_inlines(title)?)]
                    };
                    let mut body = Vec::new();
                    while self.at < self.lines.len() {
                        let next = command(self.lines[self.at]);
                        if matches!(next, Some(("item", _)) | Some(("back", _))) {
                            break;
                        }
                        if matches!(next, Some(("over", _))) {
                            body.push(self.list()?);
                        } else if self.lines[self.at].trim().is_empty() {
                            self.at += 1;
                        } else if let Some((cmd, arg)) = next {
                            if cmd == "head1" || cmd == "head2" || cmd == "head3" || cmd == "head4"
                            {
                                let level = cmd[4..].parse::<i64>().unwrap_or(1);
                                body.push(Block::Header(level, Attr::empty(), parse_inlines(arg)?));
                                self.at += 1;
                            } else if cmd == "cut" {
                                self.stopped = true;
                                self.at += 1;
                                break;
                            } else {
                                self.at += 1;
                            }
                        } else {
                            let mut para = Vec::new();
                            while self.at < self.lines.len()
                                && !self.lines[self.at].trim().is_empty()
                                && command(self.lines[self.at]).is_none()
                            {
                                para.push(self.lines[self.at].trim());
                                self.at += 1;
                            }
                            body.push(Block::Para(parse_inlines(&para.join(" "))?));
                        }
                    }
                    items.push((
                        term,
                        if body.is_empty() {
                            Vec::new()
                        } else {
                            vec![body]
                        },
                    ));
                }
                _ => return Err(self.error("expected =item or =back in =over")),
            }
        }
        Err(self.error("unterminated =over (expected =back)"))
    }

    fn raw_block(&mut self, argument: &str) -> Result<Block, FormatError> {
        let format = argument.trim().to_owned();
        if format.is_empty() {
            return Err(self.error("=begin requires a format"));
        }
        self.at += 1;
        while self.at < self.lines.len() && self.lines[self.at].trim().is_empty() {
            self.at += 1;
        }
        let mut text = String::new();
        while self.at < self.lines.len() {
            if let Some(("end", end_format)) = command(self.lines[self.at]) {
                if end_format.trim() != format {
                    return Err(self.error("=end format does not match =begin"));
                }
                self.at += 1;
                return Ok(Block::RawBlock(format, text));
            }
            text.push_str(self.lines[self.at]);
            text.push('\n');
            self.at += 1;
        }
        Err(self.error("unexpected end of input (unterminated =begin; expected =end)"))
    }

    fn error(&self, message: &str) -> FormatError {
        FormatError::new("pod", format!("line {}: {message}", self.at + 1))
    }
}

fn command(line: &str) -> Option<(&str, &str)> {
    let text = line.strip_prefix('=')?;
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    Some((&text[..end], text[end..].trim_start()))
}
fn is_command(line: &str, name: &str) -> bool {
    matches!(command(line), Some((found, _)) if found == name)
}

fn parse_inlines(text: &str) -> Result<Vec<Inline>, FormatError> {
    let mut output = Vec::new();
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' && i > 0 && chars[i - 1].is_ascii_alphabetic() {
            let code = chars[i - 1];
            if matches!(code, 'B' | 'I' | 'C' | 'F' | 'S' | 'X' | 'Z' | 'L') {
                let mut delimiter_end = i + 1;
                while delimiter_end < chars.len() && chars[delimiter_end] == '<' {
                    delimiter_end += 1;
                }
                let count = delimiter_end - i;
                if plain.ends_with(code) {
                    plain.pop();
                }
                let inner_start = delimiter_end;
                let end = find_close(&chars, inner_start, count).ok_or_else(|| {
                    FormatError::new("pod", format!("unterminated {code}<...> formatting code"))
                })?;
                if !plain.is_empty() {
                    push_text(&mut output, std::mem::take(&mut plain));
                }
                let inner: String = chars[inner_start..end].iter().collect();
                let content = if count > 1 {
                    inner.trim().to_owned()
                } else {
                    inner
                };
                let inlines = parse_inlines(&content)?;
                let inline = match code {
                    'B' => Inline::Strong(inlines),
                    'I' => Inline::Emph(inlines),
                    'C' | 'F' => Inline::Code(Attr::empty(), content),
                    'S' => Inline::Span(
                        Attr {
                            identifier: String::new(),
                            classes: vec!["pod-nobreak".into()],
                            key_values: Vec::new(),
                        },
                        inlines,
                    ),
                    'X' | 'Z' => Inline::Str(String::new()),
                    'L' => parse_link(&content)?,
                    _ => unreachable!(),
                };
                if !matches!(code, 'X' | 'Z') {
                    output.push(inline);
                }
                i = end + count;
                continue;
            }
        }
        if chars[i].is_whitespace() {
            if !plain.is_empty() {
                push_text(&mut output, std::mem::take(&mut plain));
            }
            if !matches!(output.last(), Some(Inline::Space)) {
                output.push(Inline::Space);
            }
            i += 1;
        } else if chars[i] == 'E' && i + 1 < chars.len() && chars[i + 1] == '<' {
            if let Some(end) = chars[i + 2..].iter().position(|ch| *ch == '>') {
                let entity: String = chars[i + 2..i + 2 + end].iter().collect();
                plain.push(match entity.as_str() {
                    "lt" => '<',
                    "gt" => '>',
                    "verbar" => '|',
                    "sol" => '/',
                    _ => '\u{fffd}',
                });
                i += end + 3;
            } else {
                plain.push(chars[i]);
                i += 1;
            }
        } else {
            plain.push(chars[i]);
            i += 1;
        }
    }
    if !plain.is_empty() {
        push_text(&mut output, plain);
    }
    Ok(output)
}
fn find_close(chars: &[char], start: usize, count: usize) -> Option<usize> {
    let mut delimiters = vec![count];
    let mut i = start;
    while i < chars.len() {
        if i + 1 < chars.len()
            && matches!(chars[i], 'B' | 'I' | 'C' | 'F' | 'S' | 'X' | 'Z' | 'L')
            && chars[i + 1] == '<'
        {
            let mut opener_end = i + 1;
            while opener_end < chars.len() && chars[opener_end] == '<' {
                opener_end += 1;
            }
            delimiters.push(opener_end - i - 1);
            i = opener_end;
            continue;
        }
        if chars[i] == '>' {
            let close_count = *delimiters.last().unwrap();
            if i + close_count <= chars.len()
                && chars[i..i + close_count]
                    .iter()
                    .all(|character| *character == '>')
            {
                if delimiters.len() == 1 {
                    return Some(i);
                }
                delimiters.pop();
                i += close_count;
                continue;
            }
        }
        i += 1;
    }
    None
}
fn push_text(output: &mut Vec<Inline>, text: String) {
    if !text.is_empty() {
        output.push(Inline::Str(text));
    }
}
fn parse_link(inner: &str) -> Result<Inline, FormatError> {
    let (label, target) = inner
        .split_once('|')
        .map_or((inner, inner), |(label, target)| (label, target));
    let label_inlines = parse_inlines(label)?;
    let url = if target.starts_with("http:")
        || target.starts_with("https:")
        || target.starts_with("mailto:")
        || target.contains('/')
    {
        target.to_owned()
    } else {
        String::new()
    };
    let attr = if url.is_empty() {
        Attr {
            identifier: String::new(),
            classes: Vec::new(),
            key_values: vec![("manual".into(), target.to_owned())],
        }
    } else {
        Attr::empty()
    };
    Ok(Inline::Link(
        attr,
        label_inlines,
        Target {
            url,
            title: String::new(),
        },
    ))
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
