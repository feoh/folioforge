//! YAML metadata blocks and the Pandoc and MultiMarkdown title blocks.
use super::super::yaml;
use super::{Parser, scan, sequence};
use folio_core::model::{Block, Inline, MetaValue};
use std::collections::BTreeMap;

impl Parser<'_> {
    pub(super) fn title_block(&mut self) {
        if self.ext.pandoc_title_block && self.rest().starts_with('%') {
            self.pandoc_title_block();
        } else if self.ext.mmd_title_block {
            self.mmd_title_block();
        }
    }

    /// A `%` line and its indented continuation lines.
    fn title_field(&mut self) -> Option<String> {
        if !self.rest().starts_with('%') {
            return None;
        }
        let text = self.text();
        let mut end = self.next_line(self.source.pos);
        let mut field = text[self.source.pos + 1..end]
            .trim_matches(scan::BLANK)
            .to_owned();
        while text[end..].starts_with([' ', '\t']) && !self.blank_at(end) {
            let next = self.next_line(end);
            field.push('\n');
            field.push_str(text[end..next].trim_matches(scan::BLANK));
            end = next;
        }
        self.source.pos = end;
        Some(field)
    }

    fn pandoc_title_block(&mut self) {
        let title = self.title_field().unwrap_or_default();
        let authors = self.title_field().unwrap_or_default();
        let date = self.title_field().unwrap_or_default();
        self.source.pos = self.skip_blank_lines(self.source.pos);
        let title = self.nested_inlines(title);
        let mut names = Vec::new();
        for name in authors.split([';', '\n']) {
            if !name.trim_matches(scan::BLANK).is_empty() {
                names.push(MetaValue::Inlines(
                    self.nested_inlines(name.trim_matches(scan::BLANK).to_owned()),
                ));
            }
        }
        let date = self.nested_inlines(date);
        if !title.is_empty() {
            self.metadata
                .insert("title".into(), MetaValue::Inlines(title));
        }
        if !names.is_empty() {
            self.metadata
                .insert("author".into(), MetaValue::List(names));
        }
        if !date.is_empty() {
            self.metadata
                .insert("date".into(), MetaValue::Inlines(date));
        }
    }

    /// `Key: value` lines at the very start; the first value must be nonempty.
    fn mmd_title_block(&mut self) {
        let text = self.text();
        let mut at = self.source.pos;
        let mut fields = Vec::new();
        loop {
            let end = self.line_end(at);
            let line = &text[at..end];
            let Some((key, value)) = line.split_once(':') else {
                break;
            };
            if !key.starts_with(|ch: char| ch.is_alphanumeric())
                || !key
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-'))
                || (fields.is_empty() && value.trim_matches(scan::BLANK).is_empty())
            {
                break;
            }
            let mut value = value.trim_matches(scan::BLANK).to_owned();
            at = self.next_line(at);
            while text[at..].starts_with([' ', '\t']) && !self.blank_at(at) {
                value.push('\n');
                value.push_str(text[at..self.line_end(at)].trim_matches(scan::BLANK));
                at = self.next_line(at);
            }
            let key: String = key
                .chars()
                .filter(|ch| !scan::is_space(*ch))
                .flat_map(char::to_lowercase)
                .collect();
            fields.push((key, value));
        }
        if fields.is_empty() || !self.blank_at(at) {
            return;
        }
        self.source.pos = self.skip_blank_lines(at);
        for (key, value) in fields {
            let mut inlines = Vec::new();
            for (index, line) in value.split('\n').enumerate() {
                if index > 0 {
                    sequence::push(&mut inlines, Inline::SoftBreak);
                }
                for (index, word) in line.split_whitespace().enumerate() {
                    if index > 0 {
                        sequence::push(&mut inlines, Inline::Space);
                    }
                    sequence::text(&mut inlines, word);
                }
            }
            self.metadata.insert(key, MetaValue::Inlines(inlines));
        }
    }

    /// `---`, a nonblank line, and a closing `---` or `...` line, holding a
    /// YAML mapping. Later blocks override keys of earlier ones.
    pub(super) fn yaml_block(&mut self) -> bool {
        let start = self.source.pos;
        let text = self.text();
        let Some((yaml, end)) = yaml::metadata_block(&text[start..]) else {
            return false;
        };
        let entries = match yaml::mapping(yaml) {
            Ok(Some(entries)) => entries,
            Ok(None) => return false,
            Err(message) => {
                self.fail(start, format!("error parsing YAML metadata: {message}"));
                return true;
            }
        };
        self.source.pos = self.skip_blank_lines(start + end);
        for (key, value) in entries {
            let value = self.metadata_value(value);
            self.metadata.insert(key, value);
        }
        true
    }

    fn metadata_value(&mut self, value: yaml::Value) -> MetaValue {
        match value {
            yaml::Value::Null => MetaValue::String(String::new()),
            yaml::Value::Bool(value) => MetaValue::Bool(value),
            yaml::Value::Sequence(items) => MetaValue::List(
                items
                    .into_iter()
                    .map(|item| self.metadata_value(item))
                    .collect(),
            ),
            yaml::Value::Mapping(entries) => {
                let mut map = BTreeMap::new();
                for (key, value) in entries {
                    let value = if yaml::is_date_variable(&key) {
                        match value {
                            yaml::Value::Number(number) => {
                                yaml::numeric_date(&number).unwrap_or(yaml::Value::Number(number))
                            }
                            value => value,
                        }
                    } else {
                        value
                    };
                    map.insert(key, self.metadata_value(value));
                }
                MetaValue::Map(map)
            }
            yaml::Value::Number(number) => MetaValue::Inlines(vec![Inline::Str(number)]),
            yaml::Value::Text(text) => {
                if text.trim_end_matches([' ', '\t']).ends_with('\n') {
                    return MetaValue::Blocks(self.nested_blocks(text));
                }
                let (inlines, complete) = self.nested(text.clone(), |parser| {
                    let inlines = sequence::trim(parser.all_inlines());
                    (inlines, parser.source.pos >= parser.source.text.len())
                });
                MetaValue::Inlines(if complete {
                    inlines
                } else {
                    yaml::blocks_to_inlines(self.nested_blocks(text))
                })
            }
        }
    }
}

/// A single paragraph in tight context is plain text.
pub(super) fn plain_cell(mut blocks: Vec<Block>) -> Vec<Block> {
    if let [Block::Para(inlines)] = blocks.as_mut_slice() {
        let inlines = std::mem::take(inlines);
        blocks[0] = Block::Plain(inlines);
    }
    blocks
}
