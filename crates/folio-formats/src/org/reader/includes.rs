//! `#+include:` keywords: files read as Org text or as a verbatim block.

use super::blocks::{State, address, heading, literal, outside_literal_blocks};
use super::{MAX_INPUT_BYTES, steps_for};
use crate::registry::FormatError;
use crate::source_place::{SourceName, missing_include};
use folio_core::model::{Attr, Block};
use folio_core::resource::ConversionContext;
use std::path::{Path, PathBuf};

const MAX_INCLUDE_DEPTH: usize = 16;

/// A text whose lines warnings can name.
struct Text {
    /// The addresses of its lines, in order.
    lines: Vec<usize>,
    /// The name of the text and of the parts of it that are being read, each
    /// with its first line.
    names: Vec<(SourceName, usize)>,
}

impl Text {
    fn new(name: SourceName, lines: &[&str]) -> Self {
        Self {
            lines: lines.iter().map(|line| address(Some(line))).collect(),
            names: vec![(name, 0)],
        }
    }

    /// The number of the line that holds this address, from 0.
    fn line(&self, address: usize) -> usize {
        let after = self.lines.partition_point(|line| *line <= address);
        after.saturating_sub(1)
    }
}

/// The files around the text that is read.
pub(super) struct Files<'c> {
    context: &'c mut ConversionContext,
    /// Where relative paths of the current file start.
    directory: PathBuf,
    text: Text,
    /// Warnings, each with its line in the current text. Notes are read before
    /// the text around them.
    warnings: Vec<(usize, String)>,
    /// The files that are being read, the current one last.
    open: Vec<PathBuf>,
    /// Bytes that included files hold so far.
    included: usize,
    /// The same for the first look at their settings.
    looked_at: usize,
    /// Every included text; `State::shielded` holds addresses into them, so
    /// none may be freed while the document is read.
    texts: Vec<std::rc::Rc<str>>,
}

impl<'c> Files<'c> {
    pub(super) fn new(context: &'c mut ConversionContext, lines: &[&str]) -> Self {
        Self {
            text: Text::new(SourceName::of_input(context), lines),
            warnings: Vec::new(),
            directory: context.input_base().to_owned(),
            open: context.source_path().into_iter().collect(),
            context,
            included: 0,
            looked_at: 0,
            texts: Vec::new(),
        }
    }

    pub(super) fn report_warnings(&mut self) {
        self.warnings.sort_by_key(|(line, _)| *line);
        for (_, warning) in std::mem::take(&mut self.warnings) {
            self.context.warn_of_mistake(warning);
        }
    }

    /// The warning of an export option that Pandoc does not know, in the line
    /// that holds the address `at`.
    pub(super) fn warn_of_option(&mut self, option: &str, at: usize) {
        let warning = format!("Ignoring unknown Org export option: {option}");
        self.warnings.push((self.text.line(at), warning));
    }

    fn report_missing(&mut self, target: &str, at: usize) {
        let line = self.text.line(at);
        if let Some((name, first)) = self.text.names.last() {
            // Pandoc has read on to the next line.
            let place = name.place((line + 1).saturating_sub(*first), 0);
            self.warnings.push((line, missing_include(target, &place)));
        }
    }
}

/// How the file is included.
#[derive(Debug, PartialEq)]
enum Kind {
    Org,
    /// A code block, with the language of `src`.
    Code(Option<String>),
    Raw(String),
}

#[derive(Debug, PartialEq)]
struct Include<'a> {
    path: &'a str,
    kind: Kind,
    /// The first line and the line after the last one, both counted from 1.
    lines: Option<(usize, usize)>,
    min_level: Option<i64>,
}

/// The value of an include keyword; `None` when Pandoc keeps it as raw Org.
fn parse(value: &str) -> Option<Include<'_>> {
    let (path, rest) = value.trim().strip_prefix('"')?.split_once('"')?;
    let mut words = Vec::new();
    let mut lines = None;
    let mut min_level = None;
    let mut tokens = rest.split_whitespace().peekable();
    while let Some(token) = tokens.next() {
        let Some(key) = token.strip_prefix(':') else {
            if token.starts_with('-') || token.contains('"') {
                return None;
            }
            words.push(token);
            continue;
        };
        let value = tokens.next_if(|next| !next.starts_with(':'));
        match (key, value) {
            ("lines", Some(value)) => {
                lines = value
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                    .and_then(line_range);
            }
            ("minlevel", Some(value)) => min_level = value.parse().ok(),
            _ => {}
        }
    }
    let kind = match words.as_slice() {
        ["src"] => Kind::Code(None),
        ["src", language, ..] => Kind::Code(Some((*language).to_owned())),
        ["example", ..] => Kind::Code(None),
        ["export"] => Kind::Raw(String::new()),
        ["export", format] => Kind::Raw((*format).to_owned()),
        _ => Kind::Org,
    };
    Some(Include {
        path,
        kind,
        lines,
        min_level,
    })
}

fn line_range(text: &str) -> Option<(usize, usize)> {
    let Some((from, to)) = text.split_once('-') else {
        return Some((0, 0));
    };
    let number = |text: &str, missing| {
        if text.is_empty() {
            Some(missing)
        } else {
            text.parse().ok()
        }
    };
    Some((number(from, 1)?, number(to, usize::MAX)?))
}

fn select_lines(text: &str, (from, to): (usize, usize)) -> String {
    // Pandoc takes `to - from` lines, also when `from` is 0.
    text.split_inclusive('\n')
        .skip(from.saturating_sub(1))
        .take(to.saturating_sub(from))
        .collect()
}

impl State<'_> {
    /// Read the file that an include keyword names. `false` when the keyword
    /// is not a valid include.
    pub(super) fn include(
        &mut self,
        value: &str,
        out: &mut Vec<Block>,
    ) -> Result<bool, FormatError> {
        let at = value.as_ptr() as usize;
        let Some(include) = parse(value) else {
            return Ok(false);
        };
        self.flush(out);
        let (path, text) = self.included_text(include.path, at)?;
        let text = match include.lines {
            Some(range) => select_lines(&text, range),
            None => text,
        };
        let lines = || text.lines().collect::<Vec<_>>();
        match include.kind {
            Kind::Code(language) => {
                let attr = Attr {
                    classes: language.into_iter().collect(),
                    ..Attr::empty()
                };
                out.push(Block::CodeBlock(attr, literal(&lines())));
            }
            Kind::Raw(format) if format.is_empty() => {}
            Kind::Raw(format) => out.push(Block::RawBlock(format, literal(&lines()))),
            Kind::Org => {
                let Some(path) = path else {
                    return Ok(true);
                };
                let name = SourceName::of_file(include.path);
                let mut blocks = self.included_blocks(name, path, text, at)?;
                if let Some(level) = include.min_level {
                    raise_headings(&mut blocks, level);
                }
                out.extend(blocks);
            }
        }
        Ok(true)
    }

    /// Apply the export settings of a file to the whole document. What is
    /// wrong with the file is reported when its text is read.
    pub(super) fn included_settings(&mut self, value: &str) -> Result<(), FormatError> {
        let Some(include) = parse(value).filter(|include| include.kind == Kind::Org) else {
            return Ok(());
        };
        let files = &mut self.files;
        let directory = files.directory.clone();
        let read = files
            .context
            .read_source_file(&directory, Path::new(include.path));
        let Ok((path, bytes)) = read else {
            return Ok(());
        };
        // Every file counts, also an empty one.
        files.looked_at = files
            .looked_at
            .saturating_add(bytes.len())
            .saturating_add(64);
        if files.looked_at > MAX_INPUT_BYTES {
            return Err(FormatError::new(
                "org",
                "included files exceed the 8 MiB reader limit",
            ));
        }
        if files.open.len() > MAX_INCLUDE_DEPTH || files.open.contains(&path) {
            return Ok(());
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(());
        };
        let text = text.replace('\r', "");
        let text = match include.lines {
            Some(range) => select_lines(&text, range),
            None => text,
        };
        files.directory = path.parent().map_or_else(PathBuf::new, Path::to_owned);
        files.open.push(path);
        let lines: Vec<&str> = text.lines().collect();
        let result = outside_literal_blocks(&lines)
            .into_iter()
            .try_for_each(|line| self.export_settings(line));
        self.files.open.pop();
        self.files.directory = directory;
        result
    }

    /// The blocks of a part of the text that Pandoc reads by itself.
    pub(super) fn chunk(&mut self, lines: &[&str]) -> Result<Vec<Block>, FormatError> {
        let text = &mut self.files.text;
        let line = text.line(address(lines.first()));
        let name = text.names.last().map(|(name, first)| {
            let line_in_part = line.saturating_sub(*first);
            name.of_chunk(line_in_part)
        });
        let depth = text.names.len();
        text.names.extend(name.map(|name| (name, line)));
        let blocks = self.blocks(lines);
        self.files.text.names.truncate(depth);
        blocks
    }

    /// The text of a file, without its path when it cannot be read. `at` is
    /// the address of the keyword that names it.
    fn included_text(
        &mut self,
        target: &str,
        at: usize,
    ) -> Result<(Option<PathBuf>, String), FormatError> {
        let failure = |message: String| FormatError::new("org", message);
        let files = &mut self.files;
        if files.open.len() > MAX_INCLUDE_DEPTH {
            return Err(failure("includes are nested too deeply".into()));
        }
        let directory = files.directory.clone();
        let read = files
            .context
            .read_source_file(&directory, Path::new(target));
        let Ok((path, bytes)) = read else {
            files.report_missing(target, at);
            return Ok((None, String::new()));
        };
        if files.open.contains(&path) {
            return Err(failure(format!("Include file loop at {target:?}")));
        }
        let text = String::from_utf8(bytes)
            .map_err(|error| failure(format!("included source is not UTF-8: {error}")))?
            .replace('\r', "");
        files.included = files.included.saturating_add(text.len());
        if files.included > MAX_INPUT_BYTES {
            return Err(failure(
                "included files exceed the 8 MiB reader limit".into(),
            ));
        }
        if !crate::repetition::may_include(&path, &text) {
            return Err(failure(format!(
                "file {target:?} is included too many times"
            )));
        }
        Ok((Some(path), text))
    }

    /// Read an included file as Org text that shares the document's settings,
    /// notes and identifiers. Pandoc does not expand its tabs.
    fn included_blocks(
        &mut self,
        name: SourceName,
        path: PathBuf,
        text: String,
        at: usize,
    ) -> Result<Vec<Block>, FormatError> {
        let text: std::rc::Rc<str> = text.into();
        self.files.texts.push(text.clone());
        let lines: Vec<&str> = text.lines().collect();
        let steps = self.steps.get();
        self.steps.set(steps.saturating_add(steps_for(&lines)));
        let directory = path.parent().map_or_else(PathBuf::new, Path::to_owned);
        let directory = std::mem::replace(&mut self.files.directory, directory);
        let preserve_tabs = std::mem::replace(&mut self.extensions.preserve_tabs, true);
        self.files.open.push(path);
        let outer = std::mem::replace(&mut self.files.text, Text::new(name, &lines));
        let warnings = std::mem::take(&mut self.files.warnings);
        let note_settings = std::mem::take(&mut self.note_settings);
        self.include_places.push(at);
        let body = self.read_notes(&lines, true)?;
        // Something always follows a line of an included file.
        let last_line = std::mem::take(&mut self.last_line);
        let text_depth = std::mem::replace(&mut self.text_depth, self.depth);
        let mut blocks = self.sections(&body)?;
        self.text_depth = text_depth;
        self.include_places.pop();
        self.note_settings = note_settings;
        self.last_line = last_line;
        self.files.open.pop();
        self.files.text = outer;
        let mut inner = std::mem::replace(&mut self.files.warnings, warnings);
        inner.sort_by_key(|(line, _)| *line);
        let line = self.files.text.line(at);
        let inner = inner.into_iter().map(|(_, warning)| (line, warning));
        self.files.warnings.extend(inner);
        self.extensions.preserve_tabs = preserve_tabs;
        self.files.directory = directory;
        let ends_open = body.last().is_some_and(|line| {
            !line.trim().is_empty() && heading(line).is_none() && !line.starts_with('#')
        });
        if ends_open && let Some(last) = blocks.last_mut() {
            // No blank line ends the last paragraph.
            super::blocks::tighten(std::slice::from_mut(last));
        }
        Ok(blocks)
    }
}

/// Shift the headings so that the highest one gets this level.
fn raise_headings(blocks: &mut [Block], level: i64) {
    let highest = blocks.iter().filter_map(|block| match block {
        Block::Header(level, ..) => Some(*level),
        _ => None,
    });
    let Some(highest) = highest.min() else {
        return;
    };
    for block in blocks {
        if let Block::Header(own, ..) = block {
            *own = own.saturating_sub(highest).saturating_add(level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_choose_the_kind_and_the_lines() {
        let include = parse(r#""a b.c" src c :foo bar :lines "2-4""#).unwrap();
        assert_eq!(include.path, "a b.c");
        assert_eq!(include.kind, Kind::Code(Some("c".into())));
        assert_eq!(include.lines, Some((2, 4)));
        assert_eq!(parse(r#""a" src c -n 5"#), None);
        assert_eq!(parse("a.org"), None);
        assert_eq!(parse(r#""a" :minlevel 2"#).unwrap().min_level, Some(2));
    }

    #[test]
    fn a_line_range_leaves_out_its_last_line() {
        let text = "1\n2\n3\n4\n";
        assert_eq!(select_lines(text, line_range("2-3").unwrap()), "2\n");
        assert_eq!(select_lines(text, line_range("-3").unwrap()), "1\n2\n");
        assert_eq!(select_lines(text, line_range("2-").unwrap()), "2\n3\n4\n");
        assert_eq!(select_lines(text, line_range("2").unwrap()), "");
    }
}
