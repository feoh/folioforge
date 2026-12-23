//! Evaluation of CSL rendering elements for one reference.

use super::abbreviations::Abbreviations;
use super::disambiguate::Disambiguation;
use super::item::{Item, Variable};
use super::locale::Locales;
use super::locator::Locator;
use super::number;
use super::output::{Node, Tag};
use super::render_names::Person;
use super::style::{
    Area, Branch, Condition, Element, Format, Kind, Label, Match, NameOptions, Names, NumberForm,
    Plural, Position, Style, TermForm,
};
use super::text_case;
use folio_core::model::Inline;
use std::rc::Rc;

/// Deepest macro and element nesting that is evaluated.
const MAX_DEPTH: usize = 200;
/// Most elements evaluated to render one reference once.
const MAX_STEPS: usize = 200_000;

/// What a citation adds to the variables of its reference.
#[derive(Clone, Debug)]
pub(super) struct Cite {
    pub(super) locator: Option<Locator>,
    pub(super) position: Position,
    pub(super) near_note: bool,
    pub(super) first_note: Option<i64>,
}

impl Default for Cite {
    fn default() -> Self {
        Self {
            locator: None,
            position: Position::First,
            near_note: false,
            first_note: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Citation,
    Bibliography,
    Sort,
}

/// A reference with what the processor knows about it.
pub(super) struct Entry {
    pub(super) item: Item,
    /// Place of the reference among all references of the document.
    pub(super) source: usize,
    pub(super) number: usize,
    pub(super) disambiguation: Disambiguation,
    pub(super) abbreviations: Rc<Abbreviations>,
}

pub(super) struct Evaluator<'a> {
    pub(super) style: &'a Style,
    pub(super) locales: &'a Locales,
    pub(super) entry: &'a Entry,
    pub(super) cite: &'a Cite,
    pub(super) mode: Mode,
    /// Name options of the area that is rendered.
    pub(super) names: NameOptions,
    /// Name options of the sort key that is rendered.
    pub(super) sort_names: NameOptions,
    pub(super) links: bool,
    /// Leave out the term that stands for further names.
    pub(super) names_only: bool,
    /// Whether the area shows the year suffix with a variable of its own.
    pub(super) explicit_year_suffix: bool,
    pub(super) year_suffix_done: bool,
    /// Variables that a substitution already rendered.
    pub(super) substituted: Vec<String>,
    /// Macros whose output stood in for missing names.
    pub(super) substituted_macros: Vec<String>,
    pub(super) substituting: bool,
    /// The names element whose substitutes are evaluated.
    pub(super) inherited_names: Option<Rc<Names>>,
    /// Everyone named so far.
    pub(super) people: Vec<Person>,
    /// Whether any list of names was cut short.
    pub(super) truncated: bool,
    called: usize,
    filled: usize,
    depth: usize,
    steps: usize,
    pub(super) warnings: Vec<String>,
    pub(super) error: Option<String>,
}

const LINKED: [(&str, &str); 4] = [
    ("DOI", "https://doi.org/"),
    ("PMID", "https://www.ncbi.nlm.nih.gov/pubmed/"),
    ("PMCID", "https://www.ncbi.nlm.nih.gov/pmc/articles/"),
    ("URL", ""),
];

/// Variables that hold identifiers have capital names in items.
pub(super) fn item_name(variable: &str) -> String {
    match variable {
        "doi" | "isbn" | "issn" | "pmcid" | "pmid" | "url" => variable.to_uppercase(),
        _ => variable.to_owned(),
    }
}

/// Web address of an identifier variable.
pub(super) fn identifier_url(variable: &str, value: &str) -> Option<String> {
    let (_, base) = LINKED.iter().find(|(name, _)| *name == variable)?;
    if value.starts_with("http://") || value.starts_with("https://") {
        Some(value.to_owned())
    } else if base.is_empty() {
        let scheme = if value.contains("://") {
            ""
        } else {
            "https://"
        };
        Some(format!("{scheme}{value}"))
    } else {
        Some(format!("{base}{value}"))
    }
}

impl<'a> Evaluator<'a> {
    pub(super) fn new(
        style: &'a Style,
        locales: &'a Locales,
        entry: &'a Entry,
        cite: &'a Cite,
        mode: Mode,
        area: &'a Area,
    ) -> Self {
        Self {
            style,
            locales,
            entry,
            cite,
            mode,
            names: area.names.clone(),
            sort_names: NameOptions::default(),
            links: false,
            names_only: false,
            explicit_year_suffix: false,
            year_suffix_done: false,
            substituted: Vec::new(),
            substituted_macros: Vec::new(),
            substituting: false,
            inherited_names: None,
            people: Vec::new(),
            truncated: false,
            called: 0,
            filled: 0,
            depth: 0,
            steps: 0,
            warnings: Vec::new(),
            error: None,
        }
    }

    pub(super) fn sequence(&mut self, elements: &[Element]) -> Vec<Node> {
        let mut nodes = Vec::with_capacity(elements.len());
        for element in elements {
            // A delimiter also separates the elements that a choice renders.
            if let Kind::Choose(branches) = &element.kind {
                self.depth += 1;
                if self.within_limits() {
                    nodes.extend(self.choose(branches));
                }
                self.depth -= 1;
            } else {
                nodes.push(self.element(element));
            }
        }
        nodes
    }

    pub(super) fn count(&mut self, filled: bool) {
        self.called += 1;
        self.filled += usize::from(filled);
    }

    fn within_limits(&mut self) -> bool {
        self.steps += 1;
        let within = self.depth < MAX_DEPTH && self.steps <= MAX_STEPS;
        if !within {
            self.error
                .get_or_insert_with(|| "the style is nested too deeply or refers to itself".into());
        }
        within
    }

    pub(super) fn element(&mut self, element: &Element) -> Node {
        if !self.within_limits() {
            return Node::Empty;
        }
        self.depth += 1;
        let node = self.evaluate(element);
        self.depth -= 1;
        node
    }

    fn evaluate(&mut self, element: &Element) -> Node {
        let format = &element.format;
        match &element.kind {
            Kind::Variable { name, short } => self.variable(name, *short, format),
            Kind::Macro(name) if self.substituted_macros.contains(name) => {
                self.count(false);
                Node::Empty
            }
            Kind::Macro(name) => {
                let Some(children) = self.style.macros.get(name) else {
                    self.error
                        .get_or_insert_with(|| format!("the style has no macro {name}"));
                    return Node::Empty;
                };
                let outer = std::mem::take(&mut self.called);
                let outer_filled = std::mem::take(&mut self.filled);
                let mut node = Node::Join(String::new(), self.sequence(children));
                let called = self.called > 0;
                if called && self.filled == 0 {
                    node = Node::Empty;
                }
                (self.called, self.filled) = (outer, outer_filled);
                if called || !node.is_empty() {
                    self.count(!node.is_empty());
                }
                self.styled(node, format)
            }
            Kind::Term { name, form, plural } => {
                let text = self.locales.text(name, *form, *plural).unwrap_or_default();
                let mut node = Node::text(text);
                if name == "no date"
                    && self.mode != Mode::Sort
                    && !self.explicit_year_suffix
                    && !self.year_suffix_done
                {
                    let suffix = self.year_suffix();
                    self.year_suffix_done = !suffix.is_empty();
                    node = Node::Join(String::new(), vec![node.tagged(Tag::Year), suffix]);
                }
                self.styled(node, format)
            }
            Kind::Value(text) => self.styled(Node::text(text), format),
            Kind::Number { variable, form } => self.number(variable, *form, format),
            Kind::Label(label) => self.label(label),
            Kind::Date(date) => {
                let node = self.date(date, format);
                self.count(!node.is_empty());
                node
            }
            Kind::Names(names) => self.names(names, format),
            Kind::Group(children) => self.group(children, format),
            Kind::Choose(branches) => Node::Join(String::new(), self.choose(branches)),
        }
    }

    /// Apply text case and periods, then the rest of the formatting.
    pub(super) fn styled(&self, node: Node, format: &Format) -> Node {
        if node.is_empty() {
            return Node::Empty;
        }
        if format.text_case.is_none() && !format.strip_periods {
            return node.formatted(format);
        }
        let mut node = node;
        self.recase(&mut node, format);
        node.formatted(format)
    }

    fn recase(&self, node: &mut Node, format: &Format) {
        // Text case looks at the whole text, so tags inside it cannot stay.
        let tagged = matches!(node, Node::Tagged(..) | Node::Join(..))
            && [Tag::Names, Tag::Year, Tag::YearSuffix, Tag::CitationNumber]
                .iter()
                .any(|tag| node.find(*tag).is_some());
        if tagged {
            match node {
                Node::Tagged(_, child)
                | Node::Format(_, child)
                | Node::Link(_, child)
                | Node::NoCase(child) => {
                    self.recase(child, format);
                }
                Node::Join(_, children) => {
                    for child in children {
                        self.recase(child, format);
                    }
                }
                Node::Empty | Node::Text(_) => {}
            }
            return;
        }
        let mut inlines = node.render();
        if format.strip_periods {
            strip_periods(&mut inlines);
        }
        if let Some(case) = format.text_case {
            inlines = text_case::apply(case, inlines, self.english());
        }
        *node = Node::Text(inlines);
    }

    /// Whether the reference is in English, which title case depends on.
    fn english(&self) -> bool {
        match self.entry.item.variables.get("language") {
            Some(Variable::Text(language)) => language.to_lowercase().starts_with("en"),
            Some(Variable::Rich(inlines)) => crate::layout::blocks::stringify(inlines)
                .to_lowercase()
                .starts_with("en"),
            _ => self.locales.is_english(),
        }
    }

    fn group(&mut self, children: &[Element], format: &Format) -> Node {
        let outer = (self.called, self.filled);
        (self.called, self.filled) = (0, 0);
        let nodes = self.sequence(children);
        let (called, filled) = (self.called, self.filled);
        (self.called, self.filled) = outer;
        if called > 0 {
            self.count(filled > 0);
            if filled == 0 {
                return Node::Empty;
            }
        }
        Node::Join(format.delimiter.clone(), nodes).formatted(format)
    }

    fn choose(&mut self, branches: &[Branch]) -> Vec<Node> {
        match self.branch(branches) {
            Some(children) => self.sequence(children),
            None => Vec::new(),
        }
    }

    /// The content of the branch whose conditions hold.
    pub(super) fn branch<'b>(&self, branches: &'b [Branch]) -> Option<&'b [Element]> {
        branches
            .iter()
            .find(|branch| {
                let met = |condition: &Condition| self.condition(condition);
                match branch.matching {
                    Match::All => branch.conditions.iter().all(met),
                    Match::Any => branch.conditions.is_empty() || branch.conditions.iter().any(met),
                    Match::None => !branch.conditions.iter().any(met),
                }
            })
            .map(|branch| branch.children.as_slice())
    }

    fn condition(&self, condition: &Condition) -> bool {
        match condition {
            Condition::Never => false,
            Condition::Disambiguate => self.entry.disambiguation.condition,
            Condition::Type(kinds) => kinds.contains(&self.entry.item.kind),
            Condition::Variable(name) => match name.as_str() {
                "locator" => self.cite.locator.is_some(),
                "citation-number" => true,
                "year-suffix" => self.entry.disambiguation.year_suffix.is_some(),
                "first-reference-note-number" => self.cite.first_note.is_some(),
                _ => self.is_set(name),
            },
            Condition::IsNumeric(name) => number::is_numeric(&self.value(name).unwrap_or_default()),
            Condition::IsUncertainDate(name) => {
                self.entry.item.date(name).is_some_and(|date| date.circa)
            }
            Condition::Locator(labels) => self
                .cite
                .locator
                .as_ref()
                .and_then(|locator| locator.label)
                .is_some_and(|own| labels.iter().any(|label| label == own)),
            Condition::Position(position) => {
                if self.mode == Mode::Bibliography {
                    return false;
                }
                let own = self.cite.position;
                match position {
                    Position::First => own == Position::First,
                    Position::Subsequent => own != Position::First,
                    Position::Ibid => {
                        matches!(own, Position::Ibid | Position::IbidWithLocator)
                    }
                    Position::IbidWithLocator => own == Position::IbidWithLocator,
                    Position::NearNote => self.cite.near_note,
                }
            }
        }
    }

    fn is_set(&self, name: &str) -> bool {
        match self.entry.item.variables.get(&item_name(name)) {
            Some(Variable::Text(text)) => !text.is_empty(),
            Some(Variable::Rich(inlines)) => !inlines.is_empty(),
            Some(Variable::Names(names)) => !names.is_empty(),
            Some(Variable::Date(date)) => !date.parts.is_empty() || date.literal.is_some(),
            None => false,
        }
    }

    /// Plain text of a variable.
    pub(super) fn value(&self, name: &str) -> Option<String> {
        match name {
            "locator" => {
                return self
                    .cite
                    .locator
                    .as_ref()
                    .map(|locator| locator.text.clone());
            }
            "citation-number" => return Some(self.entry.number.to_string()),
            "first-reference-note-number" => {
                return self.cite.first_note.map(|number| number.to_string());
            }
            "page-first" => {
                let page = self.value("page")?;
                let end = page
                    .find(|c: char| !c.is_alphanumeric())
                    .unwrap_or(page.len());
                return Some(page[..end].to_owned());
            }
            _ => {}
        }
        match self.entry.item.variables.get(&item_name(name))? {
            Variable::Text(text) => Some(text.clone()),
            Variable::Rich(inlines) => Some(crate::layout::blocks::stringify(inlines)),
            Variable::Names(_) | Variable::Date(_) => None,
        }
    }

    fn variable(&mut self, name: &str, short: bool, format: &Format) -> Node {
        if self.substituted.iter().any(|done| done == name) {
            self.count(false);
            return Node::Empty;
        }
        let node = match name {
            "year-suffix" => self.year_suffix(),
            "citation-number" => {
                Node::text(&self.entry.number.to_string()).tagged(Tag::CitationNumber)
            }
            "citation-label" => {
                let label = super::label::label(&self.entry.item);
                if label.is_none() {
                    self.warnings.push(format!(
                        "citation-label of unknown type for {}",
                        self.entry.item.id
                    ));
                }
                let label = Node::text(&label.unwrap_or_default());
                let suffix = if self.explicit_year_suffix || label.is_empty() {
                    Node::Empty
                } else {
                    self.year_suffix()
                };
                Node::Join(String::new(), vec![label, suffix])
            }
            "locator" => match &self.cite.locator {
                Some(locator) => {
                    let text = match locator.label {
                        Some("page") => self.page_ranges(&locator.text, self.style.page_range),
                        _ => self.page_ranges(&locator.text, None),
                    };
                    Node::text(&text).tagged(Tag::Locator)
                }
                None => Node::Empty,
            },
            "page" => Node::text(&self.page_ranges(
                &self.value("page").unwrap_or_default(),
                self.style.page_range,
            )),
            "page-first" | "first-reference-note-number" => {
                Node::text(&self.value(name).unwrap_or_default())
            }
            _ => self.plain_variable(name, short),
        };
        if name != "year-suffix" || !node.is_empty() {
            self.count(!node.is_empty());
        }
        if self.substituting && !node.is_empty() {
            self.substituted.push(name.to_owned());
        }
        let mut node = node;
        if !node.is_empty() && (format.text_case.is_some() || format.strip_periods) {
            self.recase(&mut node, format);
        }
        if name == "title" {
            return node.tagged(Tag::Title).formatted(format);
        }
        let url = self
            .links
            .then(|| identifier_url(&item_name(name), &self.value(name)?))
            .flatten();
        match url {
            Some(url) if !node.is_empty() => Node::Link(url, Box::new(node)).formatted(format),
            _ => node.formatted(format),
        }
    }

    fn page_ranges(&self, text: &str, format: Option<super::style::PageRange>) -> String {
        let delimiter = self
            .locales
            .text("page-range-delimiter", TermForm::Long, false);
        number::page_ranges(text, format, delimiter.unwrap_or("–"))
    }

    fn plain_variable(&self, name: &str, short: bool) -> Node {
        let find = |name: &str| match self.entry.item.variables.get(name)? {
            Variable::Text(text) if !text.is_empty() => Some(Node::Text(super::text_inlines(text))),
            Variable::Rich(inlines) if !inlines.is_empty() => Some(Node::Text(inlines.clone())),
            _ => None,
        };
        let name = item_name(name);
        let base = name.strip_suffix("-short");
        if short || base.is_some() {
            let base = base.unwrap_or(&name);
            if let Some(text) = self
                .value(base)
                .and_then(|value| self.entry.abbreviations.find(base, &value))
            {
                return Node::Text(super::text_inlines(text));
            }
            let found = find(&format!("{base}-short")).or_else(|| match base {
                "container-title" => {
                    find("journalAbbreviation").or_else(|| find("journalabbreviation"))
                }
                "title" => find("shortTitle").or_else(|| find("shorttitle")),
                _ => None,
            });
            if let Some(found) = found {
                return found;
            }
            if !short {
                return Node::Empty;
            }
        }
        find(&name).unwrap_or_default()
    }

    pub(super) fn year_suffix(&self) -> Node {
        match self.entry.disambiguation.year_suffix {
            Some(_) if self.mode == Mode::Sort => Node::Empty,
            Some(index) => Node::text(&suffix_letters(index)).tagged(Tag::YearSuffix),
            None => Node::Empty,
        }
    }

    fn number(&mut self, variable: &str, form: NumberForm, format: &Format) -> Node {
        if self.substituted.iter().any(|done| done == variable) {
            self.count(false);
            return Node::Empty;
        }
        let value = self.value(variable).unwrap_or_default();
        self.count(!value.is_empty());
        if value.is_empty() {
            return Node::Empty;
        }
        if self.substituting {
            self.substituted.push(variable.to_owned());
        }
        let gender = self.locales.gender(variable);
        let text = number::words(&value)
            .into_iter()
            .map(|word| match word.parse::<i64>() {
                Ok(number) if word.bytes().all(|byte| byte.is_ascii_digit()) => match form {
                    NumberForm::Numeric => word.to_owned(),
                    NumberForm::Roman => {
                        number::to_roman(number).unwrap_or_else(|| word.to_owned())
                    }
                    NumberForm::LongOrdinal => match self.locales.long_ordinal(number) {
                        Some(ordinal) if number <= 10 => ordinal.to_owned(),
                        _ => format!("{word}{}", self.locales.ordinal_suffix(number, gender)),
                    },
                    NumberForm::Ordinal => {
                        format!("{word}{}", self.locales.ordinal_suffix(number, gender))
                    }
                },
                _ if word.contains('-') => en_dashes(word),
                _ => word.to_owned(),
            })
            .collect::<String>();
        let mut node = Node::text(&text);
        if variable == "citation-number" {
            node = node.tagged(Tag::CitationNumber);
        }
        self.styled(node, format)
    }

    fn label(&mut self, label: &Label) -> Node {
        let (term, plural) = match label.variable.as_str() {
            "locator" => {
                let Some(locator) = &self.cite.locator else {
                    return Node::Empty;
                };
                let Some(term) = locator.label else {
                    return Node::Empty;
                };
                (term, number::is_plural_locator(&locator.text))
            }
            "number-of-volumes" => match self.value("number-of-volumes") {
                Some(value) if !value.is_empty() => {
                    let one = value.trim() == "1" || !number::is_numeric(&value);
                    ("number-of-volumes", !one)
                }
                _ => return Node::Empty,
            },
            variable => match self.value(variable) {
                Some(value) if !value.is_empty() => (variable, number::is_plural(&value)),
                _ => return Node::Empty,
            },
        };
        self.term_label(label, term, plural)
    }

    pub(super) fn term_label(&self, label: &Label, term: &str, plural: bool) -> Node {
        let plural = match label.plural {
            Plural::Always => true,
            Plural::Never => false,
            Plural::Contextual => plural,
        };
        let text = self
            .locales
            .text(term, label.form, plural)
            .unwrap_or_default();
        self.styled(Node::text(text), &label.format)
    }

    pub(super) fn term(&self, name: &str, form: TermForm) -> &str {
        self.locales.text(name, form, false).unwrap_or_default()
    }
}

/// `a` to `z`, then `aa`, `ab` and so on.
pub(super) fn suffix_letters(index: usize) -> String {
    let mut letters = Vec::new();
    let mut rest = index + 1;
    while rest > 0 {
        rest -= 1;
        letters.push(char::from(b'a' + (rest % 26) as u8));
        rest /= 26;
    }
    letters.iter().rev().collect()
}

fn en_dashes(word: &str) -> String {
    let mut output = String::new();
    let mut dash = false;
    for character in word.chars() {
        if matches!(character, '-' | '–') {
            if !dash {
                output.push('–');
            }
            dash = true;
        } else {
            output.push(character);
            dash = false;
        }
    }
    output
}

fn strip_periods(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => text.retain(|c| c != '.'),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => strip_periods(children),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::suffix_letters;

    #[test]
    fn year_suffixes_continue_after_z() {
        let suffixes = [0, 1, 25, 26, 27, 701, 702].map(suffix_letters);
        assert_eq!(suffixes, ["a", "b", "z", "aa", "ab", "zz", "aaa"]);
    }
}
