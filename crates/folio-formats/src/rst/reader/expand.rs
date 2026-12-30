//! Source files that a document brings in with `include` and `toctree`.
//!
//! Their blocks are read where the directive stands, with the same parser
//! state, so references across files resolve in the document-wide pass. Files
//! are read only through `ConversionContext`, within its grants and quotas.
use super::Parser;
use super::directives::Directive;
use crate::delim::{self, Dialect};
use crate::registry::FormatError;
use crate::repetition::Weigh;
use crate::source_place::{SourceName, missing_include};
use folio_core::model::{Attr, Block, DiagnosticCode};
use folio_core::resource::ConversionContext;
use std::path::{Path, PathBuf};

const MAX_EXPANSION_DEPTH: usize = 32;
/// Maximum source size with all included files.
pub const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;
/// What a file counts for beyond its size, so that small files which include
/// each other several times reach the limit as well.
const FILE_COST: usize = 1024;

/// What the reader has to say about the source.
#[derive(Clone, Debug)]
pub(in crate::rst) enum Finding {
    /// The warning of a file that cannot be read.
    MissingFile(String),
    /// The warning of a mistake that shows at the end.
    Mistake(String),
    /// Markup that is passed over, and its place.
    Skipped(String, String),
}

impl Weigh for Finding {
    fn weigh(&self) -> usize {
        match self {
            Self::MissingFile(warning) | Self::Mistake(warning) => warning.weigh(),
            Self::Skipped(markup, place) => markup.weigh() + place.weigh(),
        }
    }
}

/// The files being read and what they may still bring in.
pub(in crate::rst) struct Sources<'c> {
    context: &'c mut ConversionContext,
    /// The text that is being read.
    pub(super) name: SourceName,
    /// Directory of the current file.
    base: PathBuf,
    /// Files being read, outermost first.
    open: Vec<PathBuf>,
    remaining_bytes: usize,
    pub(super) findings: Vec<Finding>,
    pub(super) tab_stop: usize,
    /// The first problem that ends the conversion.
    failure: Option<FormatError>,
}

impl<'c> Sources<'c> {
    pub(super) fn new(
        source_bytes: usize,
        tab_stop: usize,
        context: &'c mut ConversionContext,
    ) -> Self {
        Self {
            name: SourceName::of_input(context),
            base: context.input_base().to_owned(),
            open: context.source_path().into_iter().collect(),
            remaining_bytes: MAX_EXPANDED_BYTES.saturating_sub(source_bytes),
            tab_stop,
            findings: Vec::new(),
            failure: None,
            context,
        }
    }

    pub(super) fn into_result(self) -> Result<(), FormatError> {
        // Pandoc names the missing files at once, and the rest at the end.
        let mut others = Vec::new();
        for finding in self.findings {
            match finding {
                Finding::MissingFile(warning) => self.context.warn_of_mistake(warning),
                finding => others.push(finding),
            }
        }
        for finding in others {
            match finding {
                Finding::MissingFile(warning) | Finding::Mistake(warning) => {
                    self.context.warn_of_mistake(warning);
                }
                Finding::Skipped(markup, place) => self.context.record_skipped(&markup, &place),
            }
        }
        self.failure.map_or(Ok(()), Err)
    }

    pub(super) fn fail<T>(&mut self, message: impl Into<String>) -> Option<T> {
        self.failure
            .get_or_insert_with(|| FormatError::new("rst", message.into()));
        None
    }

    /// Take note of markup that is passed over and ends before `line`.
    fn skip(&mut self, markup: String, line: usize) {
        if self.context.wants_information() {
            let place = self.name.place(line, 0);
            self.findings.push(Finding::Skipped(markup, place));
        }
    }

    /// Text of a file named by an `include`. A file that cannot be read is
    /// left out with a warning that names `line`, counted from 0; loops and
    /// exceeded quotas are failures.
    fn included(&mut self, target: &str, line: usize) -> Option<(PathBuf, String)> {
        let (path, text) = self.source_text(target, line)?;
        self.charged(path, text)
    }

    fn source_text(&mut self, target: &str, line: usize) -> Option<(PathBuf, String)> {
        if self.failure.is_some() {
            return None;
        }
        match self.context.read_source_file(&self.base, Path::new(target)) {
            Ok((path, bytes)) => {
                if let Ok(text) = String::from_utf8(bytes) {
                    return Some((path, text));
                }
            }
            Err(error)
                if matches!(
                    error.code,
                    DiagnosticCode::ResourceNotFound | DiagnosticCode::ResourceDenied
                ) => {}
            Err(error) => return self.fail(error.to_string()),
        }
        let place = self.name.place(line, 0);
        let warning = missing_include(target, &place);
        self.findings.push(Finding::MissingFile(warning));
        None
    }

    /// Text of the file that stands for the body of a `raw` directive. Pandoc
    /// says nothing if the file cannot be read, which would lose text silently.
    fn raw(&mut self, target: &str, line: usize) -> Option<String> {
        let (path, text) = self.source_text(target, line)?;
        let text = self.charged_bytes(text)?;
        self.charge_repeat(&path, &text)?;
        Some(text)
    }

    fn page(&mut self, target: &str) -> Option<(PathBuf, String)> {
        if self.failure.is_some() {
            return None;
        }
        match self
            .context
            .read_source_file(&self.base, &toctree_path(target))
        {
            Ok((path, bytes)) => match String::from_utf8(bytes) {
                Ok(text) => {
                    let (path, text) = self.charged(path, text)?;
                    self.charge_repeat(&path, &text)?;
                    Some((path, text))
                }
                Err(error) => self.fail(format!("toctree source is not UTF-8: {error}")),
            },
            Err(error) => self.fail(error.to_string()),
        }
    }

    /// A file with the data of a table, which the conversion cannot do without.
    fn data(&mut self, target: &str) -> Option<(PathBuf, String)> {
        if self.failure.is_some() {
            return None;
        }
        match self.context.find_source_file(Path::new(target)) {
            Ok((path, bytes)) => match String::from_utf8(bytes) {
                Ok(text) => {
                    let (path, text) = self.charged(path, text)?;
                    self.charge_repeat(&path, &text)?;
                    Some((path, text))
                }
                Err(error) => self.fail(format!("{target} is not UTF-8: {error}")),
            },
            Err(error) if error.code == DiagnosticCode::ResourceNotFound => {
                let missing = FormatError::missing_resource("rst", target);
                self.failure.get_or_insert(FormatError {
                    file_access_denied: !missing.resource_missing,
                    ..missing
                });
                None
            }
            Err(error) => self.fail(format!("{target}: {error}")),
        }
    }

    fn charged_bytes(&mut self, text: String) -> Option<String> {
        let cost = text.len().saturating_add(FILE_COST);
        let Some(remaining) = self.remaining_bytes.checked_sub(cost) else {
            return self.fail("source expansion byte limit exceeded");
        };
        self.remaining_bytes = remaining;
        Some(text)
    }

    fn charged(&mut self, path: PathBuf, text: String) -> Option<(PathBuf, String)> {
        let text = self.charged_bytes(text)?;
        if self.open.contains(&path) {
            return self.fail(format!(
                "source expansion cycle detected at {}",
                path.display()
            ));
        }
        if self.open.len() > MAX_EXPANSION_DEPTH {
            return self.fail(format!(
                "source expansion exceeds depth limit {MAX_EXPANSION_DEPTH}"
            ));
        }
        Some((path, text))
    }

    fn charge_repeat(&mut self, path: &Path, text: &str) -> Option<()> {
        if crate::repetition::may_include(path, text) {
            Some(())
        } else {
            self.fail(format!(
                "source file {} is included too many times",
                path.display()
            ))
        }
    }
}

impl Parser<'_, '_> {
    /// Take note of markup that was just passed over.
    pub(super) fn skip(&mut self, markup: String) {
        let line = self.lines.lines_before(&self.c, self.pos);
        self.st.sources.skip(markup, line);
    }

    /// The place of the end of the text.
    pub(super) fn end_place(&mut self) -> String {
        let line = self.lines.lines_before(&self.c, self.c.len());
        self.st.sources.name.place(line, 0)
    }

    /// `.. include::`, or `None` where Pandoc sees a comment instead.
    pub(super) fn include(&mut self, directive: &Directive) -> Option<Vec<Block>> {
        let target = directive.argument();
        if target.is_empty() || !directive.body.is_empty() {
            return None;
        }
        let line = self.lines.lines_before(&self.c, self.pos);
        let loaded = self.st.sources.included(target, line);
        let is_code = ["code", "literal"]
            .iter()
            .any(|name| directive.field(name).is_some());
        let Some((path, text)) = loaded else {
            return Some(if is_code {
                vec![included_code(directive, "")]
            } else {
                Vec::new()
            });
        };
        let text = text.trim_start_matches('\u{feff}').replace('\r', "");
        let mut lines: Vec<&str> = text.lines().collect();
        if !is_code {
            select_range(&mut lines, directive);
        }
        select_between(&mut lines, directive);
        let mut selected = String::with_capacity(lines.iter().map(|line| line.len() + 1).sum());
        for line in lines {
            selected.push_str(line);
            selected.push('\n');
        }
        if self.st.sources.charge_repeat(&path, &selected).is_none() {
            return Some(Vec::new());
        }
        Some(if is_code {
            vec![included_code(directive, &selected)]
        } else {
            self.source_blocks(SourceName::of_file(target), path, &selected)
        })
    }

    /// The text of `.. raw::`, from the directive or from another file. An
    /// address is not fetched, which Pandoc does not do either.
    pub(super) fn raw_text(&mut self, directive: &Directive) -> String {
        let line = self.lines.lines_before(&self.c, self.pos);
        if let Some(address) = directive.field("url") {
            let warning = format!(
                "Could not fetch resource {address}: raw text is not fetched from the network"
            );
            self.st.sources.findings.push(Finding::MissingFile(warning));
        }
        let Some(target) = directive.field("file") else {
            return directive.body.clone();
        };
        let text = self.st.sources.raw(&target, line).unwrap_or_default();
        text.trim_start_matches('\u{feff}').replace('\r', "")
    }

    /// `.. csv-table::`, with its data in the directive or in another file.
    pub(super) fn csv_table(&mut self, directive: &Directive) -> Result<Block, String> {
        let character = |name: &str| {
            let value = directive.field(name)?;
            let mut characters = value.chars();
            match value.as_str() {
                "tab" => Some('\t'),
                "space" => Some(' '),
                _ => characters.next().filter(|_| characters.next().is_none()),
            }
        };
        let default = Dialect::default();
        let dialect = Dialect {
            delimiter: character("delim").unwrap_or(default.delimiter),
            quote: character("quote").or(default.quote),
            escape: character("escape"),
        };
        if directive.field("url").is_some() {
            return Err("tables are not fetched from the network".into());
        }
        let file = match directive.field("file") {
            Some(target) => match self.st.sources.data(&target) {
                Some(file) => Some(file),
                None => return Err(format!("cannot read {target}")),
            },
            None => None,
        };
        let text = file.as_ref().map_or(&directive.body, |(_, text)| text);
        let text = text.trim_start_matches('\u{feff}').replace('\r', "");
        self.st.steps = self.st.steps.saturating_add(text.len().saturating_mul(64));
        let mut records = delim::records(&text, &dialect)?;
        let header = directive.field("header");
        let count = directive.field("header-rows").unwrap_or_default();
        let has_head = header.is_some() || count.parse().is_ok_and(|count: i64| count > 0);
        let header = delim::records(&header.unwrap_or_default(), &dialect)?;
        records.splice(..0, header);

        let opened = file.map(|(path, _)| self.st.sources.open.push(path));
        let mut rows = Vec::with_capacity(records.len());
        let mut is_simple = true;
        for record in records {
            let mut row = Vec::with_capacity(record.len());
            for cell in record {
                let blocks = self.parse_blocks_text(&format!("{}\n\n", cell.trim()), false);
                is_simple &= matches!(blocks.as_slice(), [] | [Block::Para(_) | Block::Plain(_)]);
                row.push(blocks);
            }
            rows.push(row);
        }
        if opened.is_some() {
            self.st.sources.open.pop();
        }
        for block in rows.iter_mut().flatten().flatten().filter(|_| is_simple) {
            if let Block::Para(inlines) = block {
                *block = Block::Plain(std::mem::take(inlines));
            }
        }
        let title = self.parse_inline_text(directive.argument());
        let widths = directive.field("widths").unwrap_or_default();
        super::tables::table_of_rows(title, rows, &widths, usize::from(has_head))
    }

    /// Sphinx's `.. toctree::`, replaced by the pages it lists.
    pub(super) fn toctree(&mut self, directive: &Directive) -> Vec<Block> {
        let entries = match toctree_entries(directive) {
            Ok(entries) => entries,
            Err(message) => {
                self.st.sources.fail::<()>(message);
                return Vec::new();
            }
        };
        let mut blocks = Vec::new();
        for entry in entries {
            if let Some((path, text)) = self.st.sources.page(&entry) {
                blocks.extend(self.source_blocks(SourceName::of_file(entry), path, &text));
            }
        }
        blocks
    }

    /// Blocks of another file, whose own includes start from its directory.
    fn source_blocks(&mut self, name: SourceName, path: PathBuf, text: &str) -> Vec<Block> {
        let text = match super::normalize(text, true, self.st.sources.tab_stop) {
            Ok(text) => text,
            Err(message) => {
                self.st.sources.fail::<()>(message);
                return Vec::new();
            }
        };
        self.st.steps = self.st.steps.saturating_add(text.len().saturating_mul(64));
        let base = path.parent().unwrap_or(Path::new("")).to_owned();
        let outer = std::mem::replace(&mut self.st.sources.base, base);
        self.st.sources.open.push(path);
        let blocks = self.parse_named_text(name, &text, false);
        self.st.sources.open.pop();
        self.st.sources.base = outer;
        blocks
    }
}

/// The lines from `start-line` to `end-line`, which count from one, or from
/// the end if negative. A value that is no number is ignored.
fn select_range(lines: &mut Vec<&str>, directive: &Directive) {
    let count = lines.len() as i64;
    let line = |name: &str| {
        let value = directive.field(name)?;
        let number: i64 = match value.strip_prefix('-') {
            Some(digits) => -parse_digits(digits.trim_start())?,
            None => parse_digits(&value)?,
        };
        Some(if number < 0 { count + number } else { number })
    };
    let first = line("start-line").unwrap_or(1) - 1;
    if let Some(last) = line("end-line") {
        let last = first.max(0).saturating_add((last - first).max(0));
        lines.truncate(usize::try_from(last).unwrap_or(usize::MAX));
    }
    let first = usize::try_from(first).unwrap_or(0).min(lines.len());
    lines.drain(..first);
}

fn parse_digits(text: &str) -> Option<i64> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| text.parse::<i32>().ok())?
        .map(i64::from)
}

/// The lines after the first with `start-after`, up to the next with
/// `end-before`.
fn select_between(lines: &mut Vec<&str>, directive: &Directive) {
    let position = |lines: &[&str], marker: &str| lines.iter().position(|l| l.contains(marker));
    if let Some(marker) = directive.field("start-after") {
        let start = position(lines, &marker).map_or(lines.len(), |index| index + 1);
        lines.drain(..start);
    }
    if let Some(marker) = directive.field("end-before")
        && let Some(end) = position(lines, &marker)
    {
        lines.truncate(end);
    }
}

fn included_code(directive: &Directive, text: &str) -> Block {
    let mut classes: Vec<String> = directive
        .field("code")
        .or_else(|| directive.field("literal"))
        .filter(|language| !language.is_empty())
        .into_iter()
        .collect();
    let raw = |value: &str| match value.trim_end_matches('\n') {
        "" => String::new(),
        value => format!("{value}\n\n"),
    };
    let mut key_values: Vec<(String, String)> = directive
        .fields
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "name" | "class" | "number-lines"))
        .map(|(key, value)| (key.clone(), raw(value)))
        .collect();
    if let Some((_, start)) = directive
        .fields
        .iter()
        .find(|(key, _)| key == "number-lines")
    {
        classes.push("numberLines".to_owned());
        let start = raw(start);
        if !start.is_empty() {
            key_values.push(("startFrom".to_owned(), start));
        }
    }
    classes.extend(directive.classes());
    Block::CodeBlock(
        Attr {
            identifier: directive.name(),
            classes,
            key_values,
        },
        text.to_owned(),
    )
}

/// The pages that a `toctree` lists. Options that would need Sphinx itself
/// are errors.
fn toctree_entries(directive: &Directive) -> Result<Vec<String>, String> {
    const OPTIONS: &[&str] = &[
        "maxdepth",
        "caption",
        "name",
        "class",
        "hidden",
        "titlesonly",
        "glob",
        "numbered",
        "reversed",
        "includehidden",
    ];
    if let Some((name, _)) = directive
        .fields
        .iter()
        .find(|(name, _)| !OPTIONS.contains(&name.as_str()))
    {
        return Err(format!("unsupported toctree option {name:?}"));
    }
    if directive.field("glob").is_some() {
        return Err(
            "Sphinx toctree :glob: expansion is not supported; list targets explicitly".into(),
        );
    }
    if directive
        .field("maxdepth")
        .is_some_and(|depth| depth.parse::<usize>().is_err())
    {
        return Err("toctree :maxdepth: expects a non-negative integer".into());
    }
    for flag in ["hidden", "titlesonly", "reversed", "includehidden"] {
        if directive.field(flag).is_some_and(|value| !value.is_empty()) {
            return Err(format!("toctree option :{flag}: does not take a value"));
        }
    }
    let entries = directive
        .argument()
        .lines()
        .chain(directive.body.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(toctree_target)
        .collect::<Result<Vec<_>, _>>()?;
    if entries.is_empty() {
        return Err("toctree has no entries".into());
    }
    for target in &entries {
        if target == "self" {
            return Err(
                "Sphinx toctree self targets are not supported for source expansion".into(),
            );
        }
        if target.contains("://") || target.starts_with("mailto:") {
            return Err(format!(
                "external toctree target {target:?} cannot be expanded"
            ));
        }
    }
    Ok(entries)
}

fn toctree_target(entry: &str) -> Result<String, String> {
    let Some((_, rest)) = entry.split_once('<') else {
        return Ok(entry.to_owned());
    };
    match rest.split_once('>').map(|(target, _)| target.trim()) {
        Some(target) if !target.is_empty() => Ok(target.to_owned()),
        _ => Err(format!("malformed toctree entry {entry:?}")),
    }
}

fn toctree_path(target: &str) -> PathBuf {
    let path = Path::new(target);
    if path.extension().is_some() {
        path.to_owned()
    } else if target.ends_with('/') {
        path.join("index.rst")
    } else {
        PathBuf::from(format!("{target}.rst"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{FormatOptions, Reader};
    use crate::rst::RstReader;
    use folio_core::resource::{ResourceOptions, ResourceQuotas};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempTree(PathBuf);

    impl TempTree {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "folioforge-rst-expand-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The document as text in Pandoc's native form.
    fn read(source: &str, context: &mut ConversionContext) -> Result<String, FormatError> {
        RstReader
            .read(source.as_bytes(), &FormatOptions::default(), context)
            .map(|document| format!("{:?}", document.blocks))
    }

    fn new_context(tree: &TempTree, input: &str) -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: tree.path().to_owned(),
            allowed_roots: vec![tree.path().to_owned()],
            search_paths: Vec::new(),
            quotas: ResourceQuotas {
                max_input_bytes: 1024 * 1024,
                max_resource_bytes: 1024 * 1024,
                max_total_bytes: 4 * 1024 * 1024,
                max_resources: 128,
                max_nodes: 4096,
                max_depth: 64,
                max_elapsed: std::time::Duration::from_secs(3),
            },
            source: Some(input.to_owned()),
        })
        .unwrap()
    }

    #[test]
    fn toctree_targets_accept_titles_but_reject_malformed_angles() {
        assert_eq!(
            toctree_target("Visible title <chapter>").unwrap(),
            "chapter"
        );
        assert_eq!(toctree_target("chapter").unwrap(), "chapter");
        assert!(toctree_target("Title <chapter").is_err());
    }

    #[test]
    fn toctree_targets_get_rst_suffixes() {
        assert_eq!(toctree_path("chapter"), PathBuf::from("chapter.rst"));
        assert_eq!(toctree_path("chapter.rst"), PathBuf::from("chapter.rst"));
        assert_eq!(toctree_path("guide/"), PathBuf::from("guide/index.rst"));
    }

    #[test]
    fn expands_nested_toctrees_and_includes_relative_to_each_source() {
        let tree = TempTree::new();
        fs::create_dir_all(tree.path().join("pages")).unwrap();
        fs::create_dir_all(tree.path().join("snippets")).unwrap();
        fs::write(
            tree.path().join("index.rst"),
            "Home\n====\n\n.. toctree::\n   :maxdepth: 1\n\n   pages/child\n",
        )
        .unwrap();
        fs::write(
            tree.path().join("pages/child.rst"),
            "Child\n=====\n\n.. include:: ../snippets/details.rst\n",
        )
        .unwrap();
        fs::write(
            tree.path().join("snippets/details.rst"),
            "Included\n--------\n\nThe included paragraph.\n",
        )
        .unwrap();
        let source = fs::read_to_string(tree.path().join("index.rst")).unwrap();
        let mut context = new_context(&tree, tree.path().join("index.rst").to_str().unwrap());
        let blocks = read(&source, &mut context).unwrap();
        assert!(blocks.contains("Header(1, Attr { identifier: \"child\""));
        assert!(blocks.contains("Header(2, Attr { identifier: \"included\""));
        assert!(blocks.contains("paragraph."));
        assert!(!blocks.contains("toctree"));
        assert!(context.take_warnings().is_empty());
    }

    #[test]
    fn include_literals_are_not_parsed() {
        let tree = TempTree::new();
        fs::write(tree.path().join("source.txt"), "one\n*two*\n").unwrap();
        let mut context = new_context(&tree, "stdin.rst");
        let source = "* item\n\n  .. include:: source.txt\n     :literal:\n\n::\n\n  .. include:: source.txt\n";
        let blocks = read(source, &mut context).unwrap();
        assert!(blocks.contains(r#""one\n*two*\n""#));
        assert!(blocks.contains(r#"".. include:: source.txt""#));
    }

    #[test]
    fn included_files_stand_for_substitutions() {
        let tree = TempTree::new();
        fs::write(tree.path().join("jar.rst"), "Keep *closed*.\n\nAlways.\n").unwrap();
        let mut context = new_context(&tree, "stdin.rst");
        let blocks = read(".. |x| include:: jar.rst\n\nSee |x| now.\n", &mut context).unwrap();
        assert!(blocks.contains("closed") && blocks.contains("Always"));
        assert!(!blocks.contains("|x|"), "{blocks}");
    }

    #[test]
    fn missing_and_denied_includes_warn_and_leave_the_rest() {
        let tree = TempTree::new();
        let outside = TempTree::new();
        fs::write(outside.path().join("secret.rst"), "secret").unwrap();
        fs::write(tree.path().join("latin.rst"), b"caf\xe9").unwrap();
        let secret = outside.path().join("secret.rst").display().to_string();
        for target in ["missing.rst", "latin.rst", &secret] {
            let mut context = new_context(&tree, "stdin.rst");
            let source = format!("Before\n\n.. include:: {target}\n\nAfter\n");
            let blocks = read(&source, &mut context).unwrap();
            assert!(blocks.contains("Before") && blocks.contains("After"));
            assert!(!blocks.contains("secret"));
            let warnings = context.take_warnings();
            assert_eq!(warnings.len(), 1, "{target}");
            assert_eq!(
                warnings[0].to_string(),
                format!("Could not load include file {target} at stdin.rst line 5 column 1")
            );
        }
    }

    #[test]
    fn raw_text_comes_from_allowed_files_and_never_from_an_address() {
        let tree = TempTree::new();
        let outside = TempTree::new();
        fs::write(outside.path().join("secret.html"), "secret").unwrap();
        fs::write(tree.path().join("a.html"), "\u{feff}<b>tide</b>\r\n\n").unwrap();
        fs::write(tree.path().join("latin.html"), b"caf\xe9").unwrap();
        let raw = |field: &str| format!(".. raw:: html\n   {field}\n\n   Body\n\nAfter\n");

        let mut context = new_context(&tree, "stdin.rst");
        let blocks = read(&raw(":file: a.html"), &mut context).unwrap();
        assert!(blocks.contains(r#"RawBlock("html", "<b>tide</b>"), BlockQuote("#));
        assert!(blocks.contains("Body") && blocks.contains("After"));
        assert!(context.take_warnings().is_empty());

        let secret = outside.path().join("secret.html").display().to_string();
        for target in ["missing.html", "latin.html", &secret] {
            let mut context = new_context(&tree, "stdin.rst");
            let blocks = read(&raw(&format!(":file: {target}")), &mut context).unwrap();
            assert!(blocks.contains("Body") && blocks.contains("After"));
            assert!(!blocks.contains("secret"));
            assert_eq!(
                context.take_warnings()[0].to_string(),
                format!("Could not load include file {target} at stdin.rst line 4 column 1")
            );
        }
        let mut context = new_context(&tree, "stdin.rst");
        let blocks = read(&raw(":url: http://e.org/a.html"), &mut context).unwrap();
        assert!(blocks.contains(r#"RawBlock("html", "Body")"#));
        assert_eq!(context.take_warnings().len(), 1);
    }

    #[test]
    fn tables_read_their_data_only_from_allowed_directories() {
        let tree = TempTree::new();
        let outside = TempTree::new();
        fs::write(outside.path().join("secret.csv"), "secret,1").unwrap();
        fs::write(tree.path().join("data.csv"), "\u{feff}tide,1\r\nebb,2\r\n").unwrap();
        let nested = ".. csv-table::\n   :file: data.csv\n";
        let table = |target: &str| format!("{}\n\nAfter\n", nested.replace("data.csv", target));

        let mut context = new_context(&tree, "stdin.rst");
        let blocks = read(&table("data.csv"), &mut context).unwrap();
        assert!(blocks.contains("tide") && blocks.contains("ebb") && blocks.contains("After"));
        let secret = outside.path().join("secret.csv").display().to_string();
        for (target, reason) in [
            ("missing.csv", "not found"),
            (secret.as_str(), "outside explicitly allowed roots"),
        ] {
            let mut context = new_context(&tree, "stdin.rst");
            let error = read(&table(target), &mut context).unwrap_err();
            assert!(error.message.contains(reason), "{}", error.message);
        }
        let mut context = new_context(&tree, "stdin.rst");
        let quoted = nested.replace("data.csv", "outer.csv");
        fs::write(tree.path().join("outer.csv"), format!("\"{quoted}\"")).unwrap();
        let error = read(&table("outer.csv"), &mut context).unwrap_err();
        assert!(error.message.contains("cycle"), "{}", error.message);
        let mut context = new_context(&tree, "stdin.rst");
        let source = ".. csv-table::\n   :url: https://e.org/x.csv\n";
        assert!(read(source, &mut context).is_err());
    }

    #[test]
    fn source_expansion_reports_cycles_and_unsupported_toctrees() {
        let tree = TempTree::new();
        fs::write(tree.path().join("index.rst"), ".. include:: index.rst\n").unwrap();
        let source = fs::read_to_string(tree.path().join("index.rst")).unwrap();
        let mut context = new_context(&tree, tree.path().join("index.rst").to_str().unwrap());
        let error = read(&source, &mut context).unwrap_err();
        assert!(error.message.contains("cycle"));

        for (source, expected) in [
            (".. toctree::\n   :glob:\n\n   *.rst\n", "glob"),
            (
                ".. toctree::\n\n   Broken <target\n",
                "malformed toctree entry",
            ),
            (".. toctree::\n\n   missing\n", "not found"),
        ] {
            let mut context = new_context(&tree, "stdin.rst");
            let error = read(source, &mut context).unwrap_err();
            assert!(error.message.contains(expected), "{}", error.message);
        }
    }

    #[test]
    fn repeated_includes_reach_a_limit() {
        let tree = TempTree::new();
        for level in 0..20 {
            let next = format!(".. include:: {}.rst\n\n", level + 1);
            fs::write(tree.path().join(format!("{level}.rst")), next.repeat(8)).unwrap();
        }
        let mut context = new_context(&tree, "stdin.rst");
        let error = read(".. include:: 0.rst\n", &mut context).unwrap_err();
        assert!(error.message.contains("quota"), "{}", error.message);
    }

    #[test]
    fn source_expansion_stops_at_the_depth_limit() {
        let tree = TempTree::new();
        for depth in 0..=MAX_EXPANSION_DEPTH + 1 {
            let content = if depth <= MAX_EXPANSION_DEPTH {
                format!(".. include:: page{}.rst\n", depth + 1)
            } else {
                "Terminal page.\n".to_owned()
            };
            fs::write(tree.path().join(format!("page{depth}.rst")), content).unwrap();
        }
        let root = tree.path().join("page0.rst");
        let source = fs::read_to_string(&root).unwrap();
        let mut context = new_context(&tree, root.to_str().unwrap());
        let error = read(&source, &mut context).unwrap_err();
        assert!(error.message.contains("depth limit"));
    }
}
