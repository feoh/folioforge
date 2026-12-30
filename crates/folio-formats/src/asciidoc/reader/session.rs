//! What a document accumulates while it is read, and the limits on it.

use super::attributes::Attributes;
use super::blocks;
use super::inlines::code_words;
use crate::dokuwiki::builder::{Inlines, text};
use crate::html::HtmlReader;
use crate::registry::{ExtensionOverride, FormatError, FormatOptions, Reader};
use crate::repetition::Weigh;
use crate::rst::{walk_blocks, walk_inlines};
use folio_core::model::{Attr, Block, Inline, MediaReference, MediaStore, MetaValue, Target};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(super) type Failure = FormatError;

/// Nested delimited blocks, list items and phrases.
const MAX_DEPTH: usize = 64;
const MAX_INCLUDE_DEPTH: usize = 16;
const MAX_INCLUDED_BYTES: usize = 16 * 1024 * 1024;
const MAX_EXPANDED_BYTES: usize = 16 * 1024 * 1024;
/// Marks a cross reference that takes its label from what it refers to.
pub(super) const UNLABELED: &str = "\u{0}";
/// The same, where the label is to be set as code.
pub(super) const UNLABELED_CODE: &str = "\u{0}code";
/// Marks a counter whose value is not known before the whole text is read.
const COUNTER: char = '\u{0}';
const CROSS_REFERENCE: &str = "cross-reference";

pub(super) struct Session<'c> {
    context: &'c mut ConversionContext,
    pub media: MediaStore,
    pub media_references: Vec<MediaReference>,
    /// `None` is an attribute set without a value.
    pub attributes: Rc<BTreeMap<String, Option<String>>>,
    /// Line endings in the source end lines in the output.
    pub hard_breaks: bool,
    /// Reading a title for its identifier, which leaves out controls and
    /// other parts that are not running text.
    pub naming: bool,
    counters: HashMap<String, Counter>,
    footnotes: HashMap<String, Vec<Block>>,
    references: HashMap<String, Vec<Inline>>,
    section_names: HashMap<String, usize>,
    without_section_names: bool,
    depth: usize,
    work: usize,
    work_limit: usize,
    expanded: usize,
    included: usize,
    include_stack: Vec<PathBuf>,
    /// Where relative includes are looked up, and how that place is spelled
    /// in the document.
    directory: PathBuf,
    spelled_directory: PathBuf,
}

#[derive(Clone, Copy)]
enum Counter {
    Number(u64),
    Letter(char),
}

pub(super) fn failure(message: impl Into<String>) -> Failure {
    FormatError::new("asciidoc", message)
}

impl<'c> Session<'c> {
    pub fn new(context: &'c mut ConversionContext, source_length: usize) -> Self {
        let directory = context.input_base().to_owned();
        let spelled_directory = context
            .source()
            .and_then(|source| Path::new(source).parent())
            .map_or_else(PathBuf::new, Path::to_owned);
        let include_stack = context.source_path().into_iter().collect();
        Self {
            context,
            media: MediaStore::default(),
            media_references: Vec::new(),
            attributes: Rc::default(),
            hard_breaks: false,
            naming: false,
            counters: HashMap::new(),
            footnotes: HashMap::new(),
            references: HashMap::new(),
            section_names: HashMap::new(),
            without_section_names: false,
            depth: 0,
            work: 0,
            work_limit: work_allowance(source_length),
            expanded: 0,
            included: 0,
            include_stack,
            directory,
            spelled_directory,
        }
    }

    pub fn enter(&mut self) -> Result<(), Failure> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(failure(format!(
                "document nesting exceeds the {MAX_DEPTH}-level reader limit"
            )));
        }
        Ok(())
    }

    pub fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Account for text that is scanned and may be scanned again.
    pub fn charge(&mut self, bytes: usize) -> Result<(), Failure> {
        self.work = self.work.saturating_add(bytes);
        if self.work > self.work_limit {
            return Err(failure("the markup is too ambiguous to read"));
        }
        Ok(())
    }

    fn charge_expansion(expanded: &mut usize, bytes: usize) -> Result<(), Failure> {
        *expanded = expanded.saturating_add(bytes);
        if *expanded > MAX_EXPANDED_BYTES {
            return Err(failure("expanded text exceeds the 16 MiB reader limit"));
        }
        Ok(())
    }

    pub fn set_attribute(&mut self, name: &str, value: Option<Option<String>>) {
        if name == "sectids" {
            self.without_section_names = value.is_none();
            return;
        }
        let attributes = Rc::make_mut(&mut self.attributes);
        match value {
            Some(value) => {
                attributes.insert(name.to_owned(), value);
            }
            None => {
                attributes.remove(name);
            }
        }
    }

    pub fn attribute(&mut self, name: &str) -> Result<Option<String>, Failure> {
        let value = match name {
            "empty" | "blank" => "",
            "sp" => " ",
            "nbsp" => "\u{a0}",
            "zwsp" => "\u{200b}",
            "wj" => "\u{2060}",
            "apos" => "'",
            "lsquo" => "\u{2018}",
            "rsquo" => "\u{2019}",
            "ldquo" => "\u{201c}",
            "rdquo" => "\u{201d}",
            "deg" => "\u{b0}",
            "plus" => "+",
            "brvbar" => "\u{a6}",
            "vbar" => "|",
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "startsb" => "[",
            "endsb" => "]",
            "caret" => "^",
            "asterisk" => "*",
            "tilde" => "~",
            "backslash" => "\\",
            "backtick" => "`",
            "two-colons" => "::",
            "two-semicolons" => ";;",
            "cpp" | "cxx" => "C++",
            "pp" => "++",
            _ => {
                let Some(value) = self.attributes.get(name) else {
                    return Ok(None);
                };
                let value = value.clone().unwrap_or_default();
                Self::charge_expansion(&mut self.expanded, value.len())?;
                if !crate::repetition::may_insert(&value) {
                    return Err(failure("attributes expand to too much text"));
                }
                return Ok(Some(value));
            }
        };
        Ok(Some(value.to_owned()))
    }

    pub fn metadata(&self) -> BTreeMap<String, MetaValue> {
        self.attributes
            .iter()
            .filter(|(name, _)| *name != "stem")
            .map(|(name, value)| {
                let value = match value {
                    Some(value) => MetaValue::String(value.clone()),
                    None => MetaValue::Bool(true),
                };
                (name.clone(), value)
            })
            .collect()
    }

    /// The next value of the counter named in `request`.
    fn count(&mut self, request: &str) -> String {
        let (name, seed) = request.split_once(':').unwrap_or((request, "1"));
        let start = match seed.parse() {
            Ok(number) => Counter::Number(number),
            Err(_) => Counter::Letter(seed.chars().next().unwrap_or('a')),
        };
        let value = match self.counters.get(name) {
            None => start,
            Some(Counter::Number(number)) => Counter::Number(number.saturating_add(1)),
            Some(Counter::Letter(letter)) => {
                Counter::Letter(char::from_u32(u32::from(*letter) + 1).unwrap_or(*letter))
            }
        };
        self.counters.insert(name.to_owned(), value);
        match value {
            Counter::Number(number) => number.to_string(),
            Counter::Letter(letter) => letter.to_string(),
        }
    }

    /// A named note keeps the content it was first given.
    pub fn footnote(&mut self, name: &str, content: Vec<Block>) -> Result<Vec<Block>, Failure> {
        if name.is_empty() {
            return Ok(content);
        }
        let note = self.footnotes.entry(name.to_owned()).or_insert(content);
        Self::charge_expansion(&mut self.expanded, blocks_size(note))?;
        crate::repetition::copy(note).ok_or_else(|| failure("footnotes expand to too much text"))
    }

    pub fn define_reference(&mut self, identifier: &str, label: Vec<Inline>) {
        self.references
            .entry(identifier.to_owned())
            .or_insert(label);
    }

    pub fn reference(&mut self, identifier: &str, label: Option<Vec<Inline>>) -> Inline {
        let title = if label.is_some() { "" } else { UNLABELED };
        Inline::Link(
            Attr {
                classes: vec![CROSS_REFERENCE.to_owned()],
                ..Attr::empty()
            },
            label.unwrap_or_default(),
            Target {
                url: format!("#{identifier}"),
                title: title.to_owned(),
            },
        )
    }

    /// Give counters their values, in reading order.
    pub fn resolve_counters(&mut self, blocks: &mut [Block]) {
        walk_blocks(blocks, &mut |inline| {
            if let Inline::Str(text) | Inline::Code(_, text) = inline
                && let Some(request) = text.strip_prefix(COUNTER)
            {
                *text = self.count(request);
            }
        });
    }

    /// Give unlabeled cross references the text of what they refer to.
    pub fn resolve_references(&mut self, blocks: &mut [Block]) -> Result<(), Failure> {
        let mut size = 0_usize;
        let references = &self.references;
        walk_blocks(blocks, &mut |inline| {
            let Inline::Link(_, label, target) = inline else {
                return;
            };
            let is_code = target.title == UNLABELED_CODE;
            if !is_code && target.title != UNLABELED {
                return;
            }
            target.title.clear();
            let identifier = target.url.strip_prefix('#').unwrap_or(&target.url);
            match references.get(identifier) {
                Some(found)
                    if size < MAX_EXPANDED_BYTES && crate::repetition::may_copy(found.weigh()) =>
                {
                    size += inlines_size(found);
                    *label = found.clone();
                }
                _ => *label = vec![Inline::Str(identifier.to_owned())],
            }
            if is_code {
                *label = code_words(std::mem::take(label));
            }
        });
        Self::charge_expansion(&mut self.expanded, size)
    }

    pub fn has_attribute(&self, name: &str) -> bool {
        self.attributes.contains_key(name)
    }

    /// Asciidoctor's section identifiers: words joined by underscores.
    pub fn section_identifier(&mut self, title: &[Inline]) -> String {
        if self.without_section_names {
            return String::new();
        }
        let mut words = String::new();
        plain_text(title, &mut words);
        let words = words.to_lowercase();
        let words: Vec<&str> = words
            .split(|ch: char| ch.is_whitespace() || matches!(ch, '-' | '.'))
            .filter(|word| !word.is_empty())
            .collect();
        let setting = |name: &str| match self.attributes.get(name) {
            Some(value) => value.clone().unwrap_or_default(),
            None => "_".to_owned(),
        };
        let base = setting("idprefix") + &words.join(&setting("idseparator"));
        let count = self.section_names.entry(base.clone()).or_default();
        *count += 1;
        if *count == 1 {
            base
        } else {
            format!("{base}_{count}")
        }
    }

    fn raw_blocks_with(&mut self, raw: &str) -> Result<Vec<Block>, Failure> {
        let options = FormatOptions {
            extensions: [
                ("raw_html", true),
                ("native_divs", false),
                ("native_spans", false),
                ("auto_identifiers", false),
            ]
            .map(|(name, enabled)| ExtensionOverride {
                name: name.to_owned(),
                enabled,
            })
            .into(),
            ..FormatOptions::default()
        };
        let document = HtmlReader
            .read(raw.as_bytes(), &options, self.context)
            .map_err(|error| failure(error.to_string()))?;
        Ok(document.blocks)
    }

    /// The blocks of a passthrough, which holds HTML.
    pub fn raw_blocks(&mut self, raw: &str) -> Result<Vec<Block>, Failure> {
        self.charge(raw.len())?;
        self.raw_blocks_with(raw)
    }

    pub fn raw_inlines(&mut self, raw: &str) -> Result<Inlines, Failure> {
        if self.naming {
            return Ok(Inlines::default());
        }
        self.charge(raw.len())?;
        let blocks = self.raw_blocks_with(raw)?;
        Ok(Inlines(crate::wiki::blocks_to_inlines(&blocks)))
    }

    /// An image. Width and height may follow the alternative text.
    pub fn image(&mut self, target: &str, attributes: &Attributes, mut attr: Attr) -> Inline {
        for (index, name) in [(1, "width"), (2, "height")] {
            let value = attributes.positional(index);
            let digits = value
                .find(|ch: char| !ch.is_ascii_digit())
                .unwrap_or(value.len());
            let Ok(pixels) = value[..digits].parse::<u32>() else {
                continue;
            };
            attr.key_values.retain(|(key, _)| key != name);
            attr.key_values
                .push((name.to_owned(), format!("{pixels}px")));
        }
        self.embed(target);
        Inline::Image(
            attr,
            text(attributes.style()).trimmed().0,
            Target {
                url: target.to_owned(),
                title: String::new(),
            },
        )
    }

    /// Keep a readable local picture with the document. A missing one only
    /// stays a reference.
    fn embed(&mut self, target: &str) {
        let Ok(ResolvedResource::Embedded { asset, .. }) = self.context.resolve(target) else {
            return;
        };
        let Some(logical_path) = asset.logical_paths.first().cloned() else {
            return;
        };
        let digest = asset.digest;
        if self.media.insert(asset).is_ok() {
            self.media_references.push(MediaReference {
                logical_path,
                digest,
            });
        }
    }

    /// The text of an included file, and how its path is spelled.
    pub fn include(&mut self, target: &str) -> Result<(PathBuf, String, String), Failure> {
        if self.include_stack.len() > MAX_INCLUDE_DEPTH {
            return Err(failure("includes are nested too deeply"));
        }
        let directory = self.directory.clone();
        let (path, bytes) = self
            .context
            .read_source_file(&directory, Path::new(target))
            .map_err(|error| Failure {
                file_access_denied: !error.code.is_limit(),
                ..failure(match error.cause {
                    Some(cause) => format!("{target}: {}: {cause}", error.message),
                    None => format!("{target}: {}", error.message),
                })
            })?;
        if self.include_stack.contains(&path) {
            return Err(failure(format!("cyclic include of {target}")));
        }
        let content = String::from_utf8(bytes)
            .map_err(|error| failure(format!("included source is not UTF-8: {error}")))?
            .replace('\r', "");
        self.included = self.included.saturating_add(content.len());
        if self.included > MAX_INCLUDED_BYTES {
            return Err(failure("included files exceed the 16 MiB reader limit"));
        }
        if !crate::repetition::may_include(&path, &content) {
            return Err(failure(format!(
                "file {target:?} is included too many times"
            )));
        }
        self.work_limit = self
            .work_limit
            .saturating_add(work_allowance(content.len()));
        let spelled = self.spelled_directory.join(target);
        Ok((path, spelled.to_string_lossy().into_owned(), content))
    }

    /// Read an included file as a document of its own. It sees the attributes
    /// set so far, but the ones it sets stay inside.
    pub fn include_document(&mut self, target: &str) -> Result<(String, Vec<Block>), Failure> {
        let (path, spelled, content) = self.include(target)?;
        self.enter()?;
        let attributes = self.attributes.clone();
        let directory = std::mem::replace(
            &mut self.directory,
            path.parent().map_or_else(PathBuf::new, Path::to_owned),
        );
        let spelled_directory = std::mem::replace(
            &mut self.spelled_directory,
            Path::new(&spelled)
                .parent()
                .map_or_else(PathBuf::new, Path::to_owned),
        );
        self.include_stack.push(path);
        let blocks = blocks::document(&content, self)?.1;
        self.include_stack.pop();
        self.directory = directory;
        self.spelled_directory = spelled_directory;
        self.attributes = attributes;
        self.leave();
        Ok((spelled, blocks))
    }
}

/// Text that `Session::resolve_counters` replaces with a value.
pub(super) fn counter_request(name: &str, seed: Option<&str>) -> Option<String> {
    let is_name = !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'));
    let seed = seed.unwrap_or("1");
    let is_letter = seed.len() == 1 && seed.chars().all(|ch| ch.is_ascii_alphabetic());
    let is_number = seed.bytes().all(|byte| byte.is_ascii_digit()) && seed.parse::<u64>().is_ok();
    (is_name && (is_letter || is_number)).then(|| format!("{COUNTER}{name}:{seed}"))
}

fn work_allowance(length: usize) -> usize {
    length.saturating_mul(256).saturating_add(1024 * 1024)
}

/// The words of a title. Notes count, quotation marks and mathematics do not.
fn plain_text(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) => output.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::Emph(inner)
            | Inline::Underline(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::SmallCaps(inner)
            | Inline::Quoted(_, inner)
            | Inline::Span(_, inner)
            | Inline::Link(_, inner, _)
            | Inline::Cite(_, inner) => plain_text(inner, output),
            Inline::Note(blocks) => {
                for block in blocks {
                    if let Block::Para(inner) | Block::Plain(inner) = block {
                        plain_text(inner, output);
                    }
                }
            }
            Inline::Image(..) | Inline::Math(..) | Inline::RawInline(..) => {}
        }
    }
}

fn inlines_size(inlines: &[Inline]) -> usize {
    let mut size = 0;
    walk_inlines(&mut inlines.to_vec(), &mut |inline| {
        size += inline_size(inline);
    });
    size
}

fn blocks_size(blocks: &[Block]) -> usize {
    let mut size = 0;
    walk_blocks(&mut blocks.to_vec(), &mut |inline| {
        size += inline_size(inline);
    });
    size
}

fn inline_size(inline: &Inline) -> usize {
    16 + match inline {
        Inline::Str(text)
        | Inline::Code(_, text)
        | Inline::Math(_, text)
        | Inline::RawInline(_, text) => text.len(),
        _ => 0,
    }
}
