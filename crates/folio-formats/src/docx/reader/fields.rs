//! Complex fields: instruction text and the result it stands for.
use super::{
    super::xml::Element,
    Converter,
    inlines::{Wrapper, combine, settle, stack},
};
use folio_core::model::{Attr, Citation, Inline, MetaValue, Target};

/// What a field makes of its result.
#[derive(Clone, Debug)]
pub(super) enum Meaning {
    Link(Target),
    Citation(Vec<Citation>),
    /// A list of what is cited, which the text leaves out.
    Bibliography,
    /// An entry of the index, whose attributes hold all that it says.
    Index(Attr),
}

/// A field between its begin and end marks.
#[derive(Debug, Default)]
pub(super) struct FieldFrame {
    instruction: String,
    /// The separator was seen, so text is the field's result.
    in_result: bool,
    meaning: Option<Meaning>,
    content: Vec<Inline>,
}

/// Where a quoted argument ends. A backslash protects a quotation mark after
/// it, and both stay in the argument.
fn closing_quote(quoted: &str) -> Option<usize> {
    let mut is_protected = false;
    quoted.char_indices().find_map(|(at, character)| {
        let ends = character == '"' && !is_protected;
        is_protected = character == '\\';
        ends.then_some(at)
    })
}

fn next_argument(rest: &mut &str) -> Option<String> {
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        *rest = "";
        return None;
    }
    if let Some(quoted) = trimmed.strip_prefix('"') {
        let end = closing_quote(quoted)?;
        let (value, after) = (&quoted[..end], &quoted[end + 1..]);
        *rest = after;
        return Some(value.to_owned());
    }
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    *rest = &trimmed[end..];
    Some(trimmed[..end].to_owned())
}

/// Whether Pandoc fails to read the instruction of a simple field, and so
/// loses its text: one that starts like a field it knows but goes on otherwise.
pub(super) fn is_unreadable(instruction: &str) -> bool {
    let instruction = instruction.trim_start();
    let known: &[&str] = match instruction.chars().next() {
        Some('H') => &["HYPERLINK"],
        Some('P') => &["PAGEREF"],
        Some('R') => &["REF"],
        Some('A') => &["ADDIN"],
        Some('X') => &["XE"],
        _ => return false,
    };
    let Some(rest) = known.iter().find_map(|name| instruction.strip_prefix(name)) else {
        return true;
    };
    const CITATIONS: [&str; 5] = [
        "EN.CITE",
        "EN.REFLIST",
        "CSL_CITATION",
        "ZOTERO_ITEM CSL_CITATION",
        "ZOTERO_BIBL",
    ];
    instruction.starts_with("ADDIN")
        && !CITATIONS
            .iter()
            .any(|citation| rest.trim_start().starts_with(citation))
}

/// The index entry that the arguments of an `XE` field describe.
fn index_entry(mut arguments: &str) -> Option<Attr> {
    let argument = |rest: &mut &str| {
        (!rest.trim_start().starts_with('\\'))
            .then(|| next_argument(rest))
            .flatten()
    };
    let is_bare = arguments.trim().is_empty();
    let entry = match argument(&mut arguments) {
        Some(entry) => entry,
        None if is_bare => String::new(),
        None => return None,
    };
    let (mut reference, mut reading) = (None, None);
    let (mut is_bold, mut is_italic) = (false, false);
    while let Some(switch) = arguments.trim_start().strip_prefix('\\') {
        let mut letters = switch.chars();
        let letter = letters.next();
        arguments = letters.as_str();
        let value = argument(&mut arguments).unwrap_or_default();
        match letter {
            Some('t') => reference = Some(value),
            Some('y') => reading = Some(value),
            Some('b') => is_bold = true,
            Some('i') => is_italic = true,
            _ => {}
        }
    }
    let key_values = [
        ("entry", Some(entry)),
        ("crossref", reference),
        ("yomi", reading),
        ("bold", is_bold.then(String::new)),
        ("italic", is_italic.then(String::new)),
    ];
    Some(Attr {
        identifier: String::new(),
        classes: vec!["indexref".to_owned()],
        key_values: key_values
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), value?)))
            .collect(),
    })
}

/// The link a field instruction stands for, if it is one.
pub(super) fn field_link(instruction: &str) -> Option<Target> {
    let mut rest = instruction;
    let kind = next_argument(&mut rest)?;
    let mut url = String::new();
    match kind.as_str() {
        "HYPERLINK" => {
            let mut anchor = None;
            while let Some(argument) = next_argument(&mut rest) {
                match argument.as_str() {
                    "\\l" => anchor = next_argument(&mut rest),
                    "\\o" | "\\t" => {
                        next_argument(&mut rest);
                    }
                    switch if switch.starts_with('\\') => {}
                    _ if url.is_empty() => url = argument,
                    _ => {}
                }
            }
            // An argument that never closes spoils the whole instruction.
            if !rest.trim_start().is_empty() {
                return None;
            }
            if let Some(anchor) = anchor {
                url.push('#');
                url.push_str(&anchor);
            }
        }
        "PAGEREF" | "REF" => {
            let bookmark = next_argument(&mut rest)?;
            let mut is_link = false;
            while let Some(argument) = next_argument(&mut rest) {
                is_link |= argument == "\\h";
            }
            if !is_link {
                return None;
            }
            url = format!("#{bookmark}");
        }
        _ => return None,
    }
    Some(Target {
        url,
        title: String::new(),
    })
}

impl Converter<'_> {
    pub(super) fn field_meaning(&mut self, instruction: &str) -> Option<Meaning> {
        if let Some(target) = field_link(instruction) {
            return Some(Meaning::Link(target));
        }
        if let Some(arguments) = instruction.trim_start().strip_prefix("XE") {
            return index_entry(arguments).map(Meaning::Index);
        }
        let field = instruction.trim_start().strip_prefix("ADDIN")?;
        if !self.options.citations {
            return None;
        }
        let field = field.trim_start();
        let (citations, references) = if let Some(source) = field
            .strip_prefix("ZOTERO_ITEM CSL_CITATION")
            .or_else(|| field.strip_prefix("CSL_CITATION"))
        {
            crate::csl::word_field_citation(source)?
        } else if field.starts_with("EN.CITE.DATA") {
            return None;
        } else if let Some(source) = field.strip_prefix("EN.CITE") {
            crate::endnote::word_field_citation(source.trim())?
        } else if field.starts_with("EN.REFLIST")
            || field.starts_with("ZOTERO_BIBL")
            || field.starts_with("Mendeley Bibliography")
        {
            return Some(Meaning::Bibliography);
        } else {
            return None;
        };
        for reference in references {
            if let Some(MetaValue::String(id)) = reference.get("id") {
                self.references.insert(id.clone(), reference);
            }
        }
        Some(Meaning::Citation(citations))
    }

    /// The result of a field, which holds `content`, as part of the text.
    pub(super) fn field_result(meaning: Meaning, mut content: Vec<Inline>) -> Vec<Inline> {
        match meaning {
            Meaning::Link(target) => {
                settle(&mut content);
                stack(vec![Wrapper::Link(Attr::empty(), target)], content)
            }
            Meaning::Citation(citations) => {
                settle(&mut content);
                vec![Inline::Cite(citations, content)]
            }
            Meaning::Bibliography => Vec::new(),
            Meaning::Index(attr) => vec![Inline::Span(attr, Vec::new())],
        }
    }

    /// Add content to the innermost field if that is a link, or else to the
    /// text around it.
    pub(super) fn emit(&mut self, output: &mut Vec<Inline>, content: Vec<Inline>) {
        self.previous_anchor = None;
        match self.fields.last_mut() {
            Some(field) if field.meaning.is_some() => combine(&mut field.content, content),
            _ => combine(output, content),
        }
    }

    /// The settled content of an element inside the text. An open link around
    /// it takes the element as a whole, not its parts.
    pub(super) fn settled_children(&mut self, element: &Element) -> Vec<Inline> {
        let is_linked = self
            .fields
            .last()
            .is_some_and(|field| field.meaning.is_some());
        let mut outer = Vec::new();
        if is_linked {
            outer = std::mem::take(&mut self.fields);
        }
        let mut content = self.inlines(&element.elements().collect::<Vec<_>>());
        settle(&mut content);
        outer.append(&mut self.fields);
        self.fields = outer;
        content
    }

    pub(super) fn field_mark(&mut self, kind: Option<&str>, output: &mut Vec<Inline>) {
        if self.in_revision {
            return;
        }
        match kind {
            Some("begin") => self.fields.push(FieldFrame::default()),
            Some("separate") => {
                if let Some(field) = self.fields.last_mut() {
                    field.in_result = true;
                    let instruction = std::mem::take(&mut field.instruction);
                    let meaning = self.field_meaning(&instruction);
                    if let Some(field) = self.fields.last_mut() {
                        field.meaning = meaning;
                    }
                }
            }
            Some("end") => {
                let Some(mut field) = self.fields.pop() else {
                    return;
                };
                // Index entries have no result to show, so most lack a separator.
                if !field.in_result {
                    field.meaning = self
                        .field_meaning(&field.instruction)
                        .filter(|meaning| matches!(meaning, Meaning::Index(_)));
                }
                if let Some(Meaning::Index(attr)) = field.meaning {
                    // An entry inside a link stands before the link.
                    self.previous_anchor = None;
                    combine(output, vec![Inline::Span(attr, Vec::new())]);
                } else if let Some(meaning) = field.meaning {
                    let result = Self::field_result(meaning, field.content);
                    self.emit(output, result);
                }
            }
            _ => {}
        }
    }

    pub(super) fn field_instruction(&mut self, text: &str) {
        if !self.in_revision
            && let Some(field) = self.fields.last_mut()
            && !field.in_result
        {
            field.instruction.push_str(text);
        }
    }

    /// End the paragraph's share of the links that stay open after it.
    pub(super) fn flush_fields(&mut self, output: &mut Vec<Inline>) {
        for field in &mut self.fields {
            if let Some(meaning) = &field.meaning {
                let content = std::mem::take(&mut field.content);
                combine(output, Self::field_result(meaning.clone(), content));
            }
        }
    }
}
