//! Bounded source expansion for RST includes and Sphinx toctrees.
//!
//! Expansion happens before the ordinary reader, so references across pages
//! are resolved by the same document-wide pass. Local source reads are gated
//! by `ConversionContext` path grants and byte/time quotas.
use super::MAX_DEPTH;
use crate::registry::FormatError;
use folio_core::resource::ConversionContext;
use std::path::{Path, PathBuf};

const MAX_EXPANSION_DEPTH: usize = 32;
/// Maximum source size after RST include expansion.
pub const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn expand(
    source: &str,
    tab_stop: usize,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let mut expander = Expander {
        context,
        tab_stop,
        stack: Vec::new(),
        expanded_bytes: source.len(),
    };
    if source.len() > MAX_EXPANDED_BYTES {
        return Err(FormatError::new(
            "rst",
            "source expansion byte limit exceeded",
        ));
    }
    if let Some(path) = expander.context.source_path() {
        expander.stack.push(path);
    }
    let base = expander.context.input_base().to_owned();
    expander.expand_text(source, &base, 0)
}

struct Expander<'a> {
    context: &'a mut ConversionContext,
    tab_stop: usize,
    stack: Vec<PathBuf>,
    expanded_bytes: usize,
}

impl Expander<'_> {
    fn expand_text(
        &mut self,
        source: &str,
        base: &Path,
        depth: usize,
    ) -> Result<String, FormatError> {
        if depth > MAX_EXPANSION_DEPTH || depth > MAX_DEPTH {
            return Err(FormatError::new(
                "rst",
                format!("source expansion exceeds depth limit {MAX_EXPANSION_DEPTH}"),
            ));
        }
        let lines: Vec<&str> = source.split_inclusive('\n').collect();
        let mut output = String::with_capacity(source.len());
        let mut index = 0;
        while index < lines.len() {
            if let Some((indent, label, argument)) = directive(lines[index]) {
                if label == "include" || label == "toctree" {
                    let (body, next) = directive_body(&lines, index + 1, indent);
                    let replacement = if label == "include" {
                        self.include(argument, &body, base, depth + 1)?
                    } else {
                        self.toctree(&body, base, depth + 1)?
                    };
                    self.account(replacement.len())?;
                    output.push_str(&replacement);
                    if !replacement.is_empty() {
                        if !replacement.ends_with('\n') {
                            output.push('\n');
                        }
                        if !replacement.ends_with("\n\n") {
                            output.push('\n');
                        }
                    }
                    index = next;
                    continue;
                }
            }
            output.push_str(lines[index]);
            index += 1;
        }
        Ok(output)
    }

    fn include(
        &mut self,
        argument: &str,
        body: &[String],
        base: &Path,
        depth: usize,
    ) -> Result<String, FormatError> {
        let target = argument.trim();
        if target.is_empty() {
            return Err(FormatError::new("rst", "include directive has no target"));
        }
        let fields = fields(body, "include")?;
        let supported = [
            "start-line",
            "end-line",
            "start-after",
            "end-before",
            "literal",
            "code",
            "tab-width",
            "encoding",
        ];
        reject_unknown_fields(&fields, &supported, "include")?;
        if fields.get("literal").is_some_and(|value| !value.is_empty()) {
            return Err(FormatError::new("rst", "include :literal: takes no value"));
        }
        let encoding = fields
            .get("encoding")
            .map(String::as_str)
            .unwrap_or("utf-8");
        if !encoding.eq_ignore_ascii_case("utf-8") && !encoding.eq_ignore_ascii_case("utf8") {
            return Err(FormatError::new(
                "rst",
                format!("unsupported include encoding {encoding:?}; only UTF-8 is supported"),
            ));
        }
        let requested = Path::new(target);
        let (path, bytes) = self
            .context
            .read_source_file(base, requested)
            .map_err(|error| FormatError::new("rst", error.to_string()))?;
        self.enter(&path)?;
        let text = std::str::from_utf8(&bytes).map_err(|error| {
            FormatError::new("rst", format!("included source is not UTF-8: {error}"))
        })?;
        let selected = select_lines(text, &fields)?;
        let tabs = fields
            .get("tab-width")
            .map(|value| parse_positive(value, "include :tab-width:"))
            .transpose()?;
        let selected = match tabs {
            Some(width) => expand_tabs(&selected, width),
            None => selected,
        };
        let selected = super::normalize_fragment(&selected, true, self.tab_stop)
            .map_err(|message| FormatError::new("rst", message))?;
        if fields.contains_key("literal") && fields.contains_key("code") {
            return Err(FormatError::new(
                "rst",
                "include :literal: and :code: cannot be combined",
            ));
        }
        let code = fields.get("code").map(String::as_str);
        if let Some(language) = code
            && (language.is_empty()
                || !language
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '_' | '.' | '-')))
        {
            return Err(FormatError::new(
                "rst",
                "include :code: has an unsafe language name",
            ));
        }
        let replacement = if fields.contains_key("literal") || code.is_some() {
            literal_block(&selected, code)
        } else {
            self.expand_text(&selected, path.parent().unwrap_or(base), depth)?
        };
        self.leave();
        Ok(replacement)
    }

    fn toctree(
        &mut self,
        body: &[String],
        base: &Path,
        depth: usize,
    ) -> Result<String, FormatError> {
        let fields = fields(body, "toctree")?;
        let supported = [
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
        reject_unknown_fields(&fields, &supported, "toctree")?;
        if fields.contains_key("glob") {
            return Err(FormatError::new(
                "rst",
                "Sphinx toctree :glob: expansion is not supported; list targets explicitly",
            ));
        }
        if let Some(maxdepth) = fields.get("maxdepth") {
            parse_positive_or_zero(maxdepth, "toctree :maxdepth:")?;
        }
        for flag in ["hidden", "titlesonly", "glob", "reversed", "includehidden"] {
            if fields.get(flag).is_some_and(|value| !value.is_empty()) {
                return Err(FormatError::new(
                    "rst",
                    format!("toctree option :{flag}: does not take a value"),
                ));
            }
        }
        let entries = body
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty() && !line.starts_with(':'))
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return Err(FormatError::new("rst", "toctree has no entries"));
        }
        let mut pages = Vec::new();
        for entry in entries {
            let target = toctree_target(entry)?;
            if target == "self" {
                return Err(FormatError::new(
                    "rst",
                    "Sphinx toctree self targets are not supported for source expansion",
                ));
            }
            if target.contains("://") || target.starts_with("mailto:") {
                return Err(FormatError::new(
                    "rst",
                    format!("external toctree target {target:?} cannot be expanded"),
                ));
            }
            let requested = toctree_path(&target);
            let (path, bytes) = self
                .context
                .read_source_file(base, &requested)
                .map_err(|error| FormatError::new("rst", error.to_string()))?;
            self.enter(&path)?;
            let text = std::str::from_utf8(&bytes).map_err(|error| {
                FormatError::new("rst", format!("toctree source is not UTF-8: {error}"))
            })?;
            let text = super::normalize_fragment(text, true, self.tab_stop)
                .map_err(|message| FormatError::new("rst", message))?;
            let expanded = self.expand_text(&text, path.parent().unwrap_or(base), depth)?;
            self.leave();
            pages.push(expanded);
        }
        Ok(pages.join("\n\n"))
    }

    fn enter(&mut self, path: &Path) -> Result<(), FormatError> {
        if self.stack.iter().any(|active| active == path) {
            return Err(FormatError::new(
                "rst",
                format!("source expansion cycle detected at {}", path.display()),
            ));
        }
        self.stack.push(path.to_owned());
        Ok(())
    }

    fn leave(&mut self) {
        self.stack.pop();
    }

    fn account(&mut self, bytes: usize) -> Result<(), FormatError> {
        self.expanded_bytes = self
            .expanded_bytes
            .checked_add(bytes)
            .ok_or_else(|| FormatError::new("rst", "source expansion byte count overflow"))?;
        if self.expanded_bytes > MAX_EXPANDED_BYTES {
            return Err(FormatError::new(
                "rst",
                "source expansion byte limit exceeded",
            ));
        }
        Ok(())
    }
}

fn directive(line: &str) -> Option<(usize, &str, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let indent = line.len() - trimmed.len();
    let content = trimmed.strip_prefix(".. ")?;
    let (label, argument) = content.split_once("::")?;
    let label = label.trim();
    if label.is_empty()
        || !label
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
    {
        return None;
    }
    Some((indent, label, argument.trim()))
}

fn directive_body(lines: &[&str], start: usize, indent: usize) -> (Vec<String>, usize) {
    let mut body = Vec::new();
    let mut index = start;
    while index < lines.len() {
        let raw = lines[index].trim_end_matches(['\r', '\n']);
        if raw.trim().is_empty() {
            body.push(String::new());
            index += 1;
            continue;
        }
        let leading = raw.len() - raw.trim_start_matches([' ', '\t']).len();
        if leading <= indent {
            break;
        }
        body.push(raw.trim_start().to_owned());
        index += 1;
    }
    while body.last().is_some_and(String::is_empty) {
        body.pop();
    }
    (body, index)
}

fn fields(
    body: &[String],
    directive: &str,
) -> Result<std::collections::BTreeMap<String, String>, FormatError> {
    let mut fields = std::collections::BTreeMap::new();
    for line in body {
        let line = line.trim();
        if let Some(field) = line.strip_prefix(':') {
            let (name, value) = field.split_once(':').ok_or_else(|| {
                FormatError::new("rst", format!("malformed {directive} option {line:?}"))
            })?;
            if name.is_empty() || name.contains(char::is_whitespace) {
                return Err(FormatError::new(
                    "rst",
                    format!("malformed {directive} option {line:?}"),
                ));
            }
            if fields
                .insert(name.to_owned(), value.trim().to_owned())
                .is_some()
            {
                return Err(FormatError::new(
                    "rst",
                    format!("duplicate {directive} option {name:?}"),
                ));
            }
        }
    }
    Ok(fields)
}

fn reject_unknown_fields(
    fields: &std::collections::BTreeMap<String, String>,
    supported: &[&str],
    directive: &str,
) -> Result<(), FormatError> {
    if let Some(name) = fields
        .keys()
        .find(|name| !supported.contains(&name.as_str()))
    {
        return Err(FormatError::new(
            "rst",
            format!("unsupported {directive} option {name:?}"),
        ));
    }
    Ok(())
}

fn select_lines(
    text: &str,
    fields: &std::collections::BTreeMap<String, String>,
) -> Result<String, FormatError> {
    let mut selected = text;
    if let Some(marker) = fields.get("start-after") {
        let (_, after) = selected.split_once(marker).ok_or_else(|| {
            FormatError::new(
                "rst",
                format!("include start-after marker {marker:?} not found"),
            )
        })?;
        selected = after;
    }
    if let Some(marker) = fields.get("end-before") {
        let (before, _) = selected.split_once(marker).ok_or_else(|| {
            FormatError::new(
                "rst",
                format!("include end-before marker {marker:?} not found"),
            )
        })?;
        selected = before;
    }
    if fields.contains_key("start-line") || fields.contains_key("end-line") {
        if fields.contains_key("start-after") || fields.contains_key("end-before") {
            return Err(FormatError::new(
                "rst",
                "include line ranges cannot be combined with marker ranges",
            ));
        }
        let lines: Vec<&str> = selected.lines().collect();
        let start = fields
            .get("start-line")
            .map(|value| parse_nonnegative(value, "include :start-line:"))
            .transpose()?
            .unwrap_or(0);
        let end = fields
            .get("end-line")
            .map(|value| parse_nonnegative(value, "include :end-line:"))
            .transpose()?
            .unwrap_or(lines.len());
        if start > end || end > lines.len() {
            return Err(FormatError::new(
                "rst",
                "include line range is outside the source",
            ));
        }
        return Ok(lines[start..end].join("\n"));
    }
    Ok(selected.to_owned())
}

fn parse_nonnegative(value: &str, option: &str) -> Result<usize, FormatError> {
    value
        .parse::<usize>()
        .map_err(|_| FormatError::new("rst", format!("{option} expects a non-negative integer")))
}

fn parse_positive(value: &str, option: &str) -> Result<usize, FormatError> {
    let parsed = parse_nonnegative(value, option)?;
    if parsed == 0 {
        return Err(FormatError::new(
            "rst",
            format!("{option} must be positive"),
        ));
    }
    Ok(parsed)
}

fn parse_positive_or_zero(value: &str, option: &str) -> Result<usize, FormatError> {
    parse_nonnegative(value, option)
}

fn expand_tabs(text: &str, width: usize) -> String {
    text.lines()
        .map(|line| {
            let mut column = 0;
            let mut expanded = String::new();
            for ch in line.chars() {
                if ch == '\t' {
                    let spaces = width - column % width;
                    expanded.extend(std::iter::repeat_n(' ', spaces));
                    column += spaces;
                } else {
                    expanded.push(ch);
                    column += 1;
                }
            }
            expanded
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn literal_block(text: &str, language: Option<&str>) -> String {
    let mut output = match language {
        Some(language) => format!(".. code-block:: {language}\n\n"),
        None => "::\n\n".to_owned(),
    };
    for line in text.lines() {
        output.push_str("    ");
        output.push_str(line);
        output.push('\n');
    }
    output
}

fn toctree_target(entry: &str) -> Result<String, FormatError> {
    if let Some(open) = entry.find('<') {
        if let Some(close) = entry[open + 1..].find('>') {
            let target = entry[open + 1..open + 1 + close].trim();
            if target.is_empty() {
                return Err(FormatError::new(
                    "rst",
                    format!("malformed toctree entry {entry:?}"),
                ));
            }
            return Ok(target.to_owned());
        }
        return Err(FormatError::new(
            "rst",
            format!("malformed toctree entry {entry:?}"),
        ));
    }
    Ok(entry.to_owned())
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

    fn new_context(tree: &TempTree, input: &str) -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: tree.path().to_owned(),
            allowed_roots: vec![tree.path().to_owned()],
            search_paths: Vec::new(),
            quotas: ResourceQuotas {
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
        let expanded = expand(&source, 4, &mut context).unwrap();
        assert!(expanded.contains("Child\n====="));
        assert!(expanded.contains("Included\n--------"));
        assert!(expanded.contains("The included paragraph."));
        assert!(!expanded.contains(".. toctree::"));
        assert!(!expanded.contains(".. include::"));
    }

    #[test]
    fn include_line_ranges_and_literals_are_bounded_and_not_reparsed() {
        let tree = TempTree::new();
        fs::write(tree.path().join("source.txt"), "one\ntwo\nthree\n").unwrap();
        let mut context = new_context(&tree, "stdin.rst");
        let expanded = expand(
            ".. include:: source.txt\n   :start-line: 1\n   :end-line: 2\n   :literal:\n",
            4,
            &mut context,
        )
        .unwrap();
        assert!(expanded.contains("    two"));
        assert!(!expanded.contains("one"));
        assert!(!expanded.contains("three"));
    }

    #[test]
    fn source_expansion_reports_cycles_missing_targets_and_unsupported_options() {
        let tree = TempTree::new();
        fs::write(tree.path().join("index.rst"), ".. include:: index.rst\n").unwrap();
        let source = fs::read_to_string(tree.path().join("index.rst")).unwrap();
        let mut context = new_context(&tree, tree.path().join("index.rst").to_str().unwrap());
        assert!(
            expand(&source, 4, &mut context)
                .unwrap_err()
                .message
                .contains("cycle")
        );

        let mut context = new_context(&tree, "stdin.rst");
        let missing = expand(".. include:: missing.rst\n", 4, &mut context).unwrap_err();
        assert!(missing.message.contains("not found"));

        let mut context = new_context(&tree, "stdin.rst");
        let unsupported =
            expand(".. toctree::\n   :glob:\n\n   *.rst\n", 4, &mut context).unwrap_err();
        assert!(unsupported.message.contains("glob"));

        let malformed = expand(".. include::\n", 4, &mut context).unwrap_err();
        assert!(malformed.message.contains("no target"));

        let malformed = expand(".. toctree::\n\n   Broken <target\n", 4, &mut context).unwrap_err();
        assert!(malformed.message.contains("malformed toctree entry"));

        let outside = TempTree::new();
        fs::write(outside.path().join("secret.rst"), "secret").unwrap();
        let denied_source = format!(
            ".. include:: {}\n",
            outside.path().join("secret.rst").display()
        );
        let denied = expand(&denied_source, 4, &mut context).unwrap_err();
        assert!(denied.message.contains("outside explicitly allowed roots"));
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
        let error = expand(&source, 4, &mut context).unwrap_err();
        assert!(error.message.contains("depth limit"));
    }
}
