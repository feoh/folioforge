//! Evaluation of CSL rendering elements for one reference.

use super::abbreviations::Abbreviations;
use super::budget::Budget;
use super::disambiguate::Disambiguation;
use super::item::{Item, Variable};
use super::locale::Locales;
use super::locator::Locator;
use super::number;
use super::output::{Node, Tag};
use super::render_names::{Identity, NameSettings};
use super::style::{
    Area, Branch, Condition, Element, Format, Kind, Label, Match, NameOptions, Names, NumberForm,
    Plural, Position, Style, TermForm,
};
use super::text_case;
use folio_core::model::Inline;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Deepest macro and element nesting that is evaluated.
const MAX_DEPTH: usize = 200;
/// Budget units for evaluating an element, apart from the text it handles.
const ELEMENT: u64 = 400;
/// Budget units for a condition or for a look at a part of the output.
const LOOK: u64 = 32;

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

const UNDEFINED_MACRO: &str = "undefined macro ";

/// The distinct missing macros encountered while rendering a document.
#[derive(Default)]
pub(super) struct UndefinedMacros(RefCell<HashSet<String>>);

impl UndefinedMacros {
    fn record(&self, name: &str, budget: &Budget) {
        let mut names = self.0.borrow_mut();
        if !names.contains(name) && budget.retain_diagnostic(name, UNDEFINED_MACRO) {
            names.insert(name.to_owned());
        }
    }

    pub(super) fn into_warnings(self) -> Vec<String> {
        let mut names: Vec<_> = self.0.into_inner().into_iter().collect();
        names.sort_unstable();
        names
            .into_iter()
            .map(|name| format!("{UNDEFINED_MACRO}{name}"))
            .collect()
    }
}

/// A reference with what the processor knows about it.
pub(super) struct Entry {
    pub(super) item: Item,
    /// Place of the reference among all references of the document.
    pub(super) source: usize,
    pub(super) number: usize,
    pub(super) disambiguation: Disambiguation,
    pub(super) abbreviations: Rc<Abbreviations>,
    /// Who the names in each variable of the item are.
    pub(super) identities: HashMap<String, Vec<Rc<Identity>>>,
    /// Whether the reference is in English, which title case depends on.
    pub(super) english: bool,
}

/// Whether an item is in English, if it says so.
pub(super) fn is_english(item: &Item) -> Option<bool> {
    let language = item.language()?;
    Some(language.to_lowercase().starts_with("en"))
}

/// What tells references apart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Compared {
    /// All text of a citation.
    Text,
    /// The same, but of names only who they are, not how the list ends.
    Names,
}

/// A change of case on its way through a text.
struct Recasing {
    case: Option<text_case::TextCase>,
    strips: bool,
    english: bool,
    state: text_case::State,
}

impl Recasing {
    /// Change an affix or delimiter of the text.
    fn affix(&mut self, affix: &mut String) {
        if self.strips {
            affix.retain(|c| c != '.');
        }
        if let Some(case) = self.case {
            *affix = text_case::apply_to_affix(case, affix, self.english, &mut self.state);
        }
    }
}

pub(super) struct Evaluator<'a> {
    pub(super) style: &'a Style,
    pub(super) locales: &'a Locales,
    pub(super) budget: &'a Budget,
    pub(super) entry: &'a Entry,
    pub(super) cite: &'a Cite,
    pub(super) mode: Mode,
    /// Name options of the area that is rendered.
    pub(super) names: NameOptions,
    /// Name options of the sort key that is rendered.
    pub(super) sort_names: NameOptions,
    /// Whether a sort key is a variable with names rather than a macro.
    pub(super) sorts_variable: bool,
    /// Whether date output is part of a macro sort key.
    pub(super) sorts_macro: bool,
    pub(super) links: bool,
    /// The address that titles link to.
    pub(super) title_address: Option<String>,
    pub(super) shows_title: bool,
    /// Whether an identifier of the reference is in the output.
    pub(super) shows_address: bool,
    /// Whether the output only serves to tell references apart. Text case and
    /// removed periods do not do that.
    pub(super) comparing: Option<Compared>,
    /// Whether the style shows the year suffix with a variable of its own.
    pub(super) explicit_year_suffix: bool,
    pub(super) year_suffix_done: bool,
    /// Variables that a substitution already rendered.
    pub(super) substituted: HashSet<String>,
    /// Macros whose output stood in for missing names.
    pub(super) substituted_macros: HashSet<String>,
    pub(super) substituting: bool,
    /// The names element whose substitutes are evaluated.
    pub(super) inherited_names: Option<Rc<Names>>,
    /// Everyone named so far.
    pub(super) people: Vec<Rc<Identity>>,
    /// Where in `people` each list of names starts.
    pub(super) lists: Vec<usize>,
    /// The different settings that names were shown with.
    pub(super) name_settings: Vec<NameSettings>,
    /// The variable of each list that a citation shows and everyone in it.
    pub(super) shown_lists: Vec<(String, Vec<usize>)>,
    /// Everyone in the first list of names, shown or not.
    pub(super) listed: Vec<usize>,
    /// Whether the output refers to the citation before it.
    pub(super) says_ibid: bool,
    /// Whether any list of names was cut short.
    pub(super) truncated: bool,
    called: usize,
    filled: usize,
    depth: usize,
    pub(super) warnings: Vec<String>,
    pub(super) undefined_macros: Option<&'a UndefinedMacros>,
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
        budget: &'a Budget,
        entry: &'a Entry,
        cite: &'a Cite,
        mode: Mode,
        area: &'a Area,
    ) -> Self {
        budget.spend(ELEMENT);
        budget.copy(area.text);
        Self {
            style,
            locales,
            budget,
            entry,
            cite,
            mode,
            names: area.names.clone(),
            sort_names: NameOptions::default(),
            sorts_variable: false,
            sorts_macro: false,
            links: false,
            title_address: None,
            shows_title: false,
            shows_address: false,
            comparing: None,
            explicit_year_suffix: false,
            year_suffix_done: false,
            substituted: HashSet::new(),
            substituted_macros: HashSet::new(),
            substituting: false,
            inherited_names: None,
            people: Vec::new(),
            lists: Vec::new(),
            name_settings: Vec::new(),
            listed: Vec::new(),
            shown_lists: Vec::new(),
            says_ibid: false,
            truncated: false,
            called: 0,
            filled: 0,
            depth: 0,
            warnings: Vec::new(),
            undefined_macros: None,
            error: None,
        }
    }

    pub(super) fn sequence(&mut self, elements: &[Element]) -> Vec<Node> {
        let mut nodes = Vec::with_capacity(elements.len());
        for element in elements {
            if self.error.is_some() {
                break;
            }
            // A delimiter also separates the elements that a choice renders.
            if let Kind::Choose(branches) = &element.kind {
                self.depth += 1;
                if self.within_limits(element.text) {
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

    /// Whether another element with so much text may be evaluated.
    fn within_limits(&mut self, text: usize) -> bool {
        if self.error.is_none() && self.depth >= MAX_DEPTH {
            self.error = Some("the style is nested too deeply or refers to itself".into());
        }
        let node = size_of::<Node>() as u64;
        if self.error.is_none()
            && !(self.budget.spend(ELEMENT) && self.budget.hold(node) && self.budget.copy(text))
        {
            self.error = self.budget.check().err();
        }
        self.error.is_none()
    }

    pub(super) fn element(&mut self, element: &Element) -> Node {
        if !self.within_limits(element.text) {
            return Node::Empty;
        }
        self.depth += 1;
        let node = self.evaluate(element);
        self.depth -= 1;
        if node.is_output() { node } else { Node::Empty }
    }

    /// Text of the style, a locale or a variable.
    pub(super) fn text(&self, text: &str) -> Node {
        if self.budget.text(text) {
            Node::text(text)
        } else {
            Node::Empty
        }
    }

    /// Text without markup.
    pub(super) fn literal(&self, text: &str) -> Node {
        if self.budget.text(text) {
            Node::Text(super::text_inlines(text))
        } else {
            Node::Empty
        }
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
                    if self.mode == Mode::Sort {
                        self.error = Some(format!("the style has no macro {name}"));
                    } else if let Some(undefined_macros) = self.undefined_macros {
                        undefined_macros.record(name, self.budget);
                    }
                    return Node::Empty;
                };
                let outer = std::mem::take(&mut self.called);
                let outer_filled = std::mem::take(&mut self.filled);
                let mut node = Node::Join(String::new(), self.sequence(children));
                let called = self.called > 0;
                // A sort key keeps text that stands in for variables.
                let is_sort_key = self.mode == Mode::Sort && self.depth == 1;
                if called && self.filled == 0 && !is_sort_key {
                    node = Node::Empty;
                }
                (self.called, self.filled) = (outer, outer_filled);
                // A macro that asks for no variable never empties a group.
                self.count(!called || node.is_output());
                self.styled_term(node, format)
            }
            Kind::Term { name, form, plural } => {
                let text = self.locales.text(name, *form, *plural).unwrap_or_default();
                let mut node = self.text(text);
                self.says_ibid |= name == "ibid";
                if name == "no date"
                    && self.mode != Mode::Sort
                    && !self.explicit_year_suffix
                    && !self.year_suffix_done
                {
                    let suffix = self.year_suffix();
                    self.year_suffix_done = !suffix.is_empty();
                    // An abbreviation such as "n.d." needs no space.
                    let space = if text.ends_with('.') { "" } else { " " };
                    node = Node::Join(space.into(), vec![node.tagged(Tag::Year), suffix]);
                }
                self.styled_term(node, format)
            }
            Kind::Value(text) => self.styled(self.text(text), format),
            Kind::Number { variable, form } => self.number(variable, *form, format),
            Kind::Label(label) => self.label(label),
            Kind::Date(date) => {
                let node = self.date(date, format);
                let mut shown = node.clone();
                shown.take(Tag::YearSuffix);
                self.count(!shown.shows_nothing());
                node
            }
            Kind::Names(names) => self.names(names, format),
            Kind::Group(children) => self.group(children, format),
            Kind::Choose(branches) => Node::Join(String::new(), self.choose(branches)),
        }
    }

    /// Apply text case and periods, then the rest of the formatting.
    pub(super) fn styled(&self, node: Node, format: &Format) -> Node {
        self.styled_as(node, format, self.entry.english)
    }

    /// The same for terms, groups and macros, which take title case in every language.
    fn styled_term(&self, node: Node, format: &Format) -> Node {
        self.styled_as(node, format, true)
    }

    fn styled_as(&self, node: Node, format: &Format, english: bool) -> Node {
        if !node.is_output() {
            return Node::Empty;
        }
        let changes = format.text_case.is_some() || format.strip_periods;
        if !changes || self.comparing.is_some() {
            return node.formatted(format, self.budget);
        }
        let mut node = node;
        self.recase(&mut node, format, english);
        node.formatted(format, self.budget)
    }

    fn recase(&self, node: &mut Node, format: &Format, english: bool) {
        if !self.budget.spend_each(node.size(), LOOK) {
            *node = Node::Empty;
            return;
        }
        let mut recasing = Recasing {
            case: format.text_case,
            strips: format.strip_periods,
            english,
            state: text_case::State::Start,
        };
        // A text that is all in one format has no last word of its own.
        self.recase_part(node, &mut recasing, format.italic != Some(true));
    }

    /// Change a part of a text. `ends` tells whether the text ends with it.
    fn recase_part(&self, node: &mut Node, recasing: &mut Recasing, ends: bool) {
        // Tags that later steps look for stay where they are.
        let tags = [Tag::Names, Tag::Year, Tag::YearSuffix, Tag::CitationNumber];
        let is_leaf = matches!(node, Node::Empty | Node::Text(_) | Node::NoCase(_));
        let tagged = !is_leaf
            && (node.has_date()
                || node.has_listed()
                || tags.iter().any(|tag| node.find(*tag).is_some()));
        if matches!(node, Node::Blank) {
            return;
        }
        if !tagged {
            let mut inlines = node.render(self.budget);
            if !self.budget.inlines(&inlines) {
                inlines.clear();
            }
            if recasing.strips {
                strip_periods(&mut inlines);
            }
            if let Some(case) = recasing.case {
                let state = &mut recasing.state;
                inlines = text_case::apply(case, inlines, recasing.english, ends, state);
            }
            *node = Node::Text(inlines);
            return;
        }
        match node {
            Node::Tagged(_, child) | Node::Date(_, child) => {
                self.recase_part(child, recasing, ends);
            }
            Node::Link(_, child) => self.recase_part(child, recasing, false),
            Node::Format(format, child) => {
                recasing.affix(&mut format.prefix);
                let plain = !(format.italic == Some(true)
                    || format.bold == Some(true)
                    || format.underline == Some(true)
                    || format.quotes);
                let ends = ends && plain && !format.suffix.contains(char::is_alphanumeric);
                self.recase_part(child, recasing, ends);
                recasing.affix(&mut format.suffix);
            }
            Node::Join(delimiter, children) => {
                let original = delimiter.clone();
                let last = children.iter().rposition(|child| !child.is_empty());
                let filled = children.iter_mut().enumerate();
                let filled = filled.filter(|(_, child)| !child.is_empty());
                for (count, (index, child)) in filled.enumerate() {
                    if count > 0 {
                        delimiter.clone_from(&original);
                        recasing.affix(delimiter);
                    }
                    self.recase_part(child, recasing, ends && last == Some(index));
                }
            }
            Node::NoCase(_) | Node::Empty | Node::Text(_) | Node::Blank => {}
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
        self.styled_term(Node::Join(format.delimiter.clone(), nodes), format)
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
            .take_while(|branch| {
                self.budget.copy(branch.text)
                    && self.budget.spend_each(1 + branch.conditions.len(), LOOK)
            })
            .find(|branch| {
                let met = |condition: &Condition| self.condition(condition);
                match branch.matching {
                    Match::All => branch.conditions.iter().all(met),
                    Match::Any => branch.conditions.iter().any(met),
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
                "citation-number" | "citation-label" => true,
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
            "citation-label" => {
                let size = super::label::text_size(&self.entry.item);
                let label = || super::label::label(&self.entry.item);
                return self.budget.copy(size).then(label).flatten();
            }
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
            Variable::Text(text) if self.budget.copy(text.len()) => Some(text.clone()),
            Variable::Rich(inlines) if self.budget.inlines(inlines) => {
                Some(crate::layout::blocks::stringify(inlines))
            }
            _ => None,
        }
    }

    fn variable(&mut self, name: &str, short: bool, format: &Format) -> Node {
        if !short && self.substituted.contains(name) {
            self.count(false);
            return Node::Empty;
        }
        let node = match name {
            "year-suffix" => self.year_suffix(),
            "citation-number" => self
                .text(&self.entry.number.to_string())
                .tagged(Tag::CitationNumber),
            "citation-label" => {
                let label = self.value(name);
                if label.is_none() && self.budget.copy(self.entry.item.id.len()) {
                    self.warnings.push(format!(
                        "citation-label of unknown type for {}",
                        self.entry.item.id
                    ));
                }
                let label = self.text(&label.unwrap_or_default());
                let done = self.explicit_year_suffix || self.year_suffix_done;
                let suffix = if done || label.is_empty() {
                    Node::Empty
                } else {
                    self.year_suffix()
                };
                self.year_suffix_done |= !suffix.is_empty();
                Node::Join(String::new(), vec![label, suffix])
            }
            "locator" => match &self.cite.locator {
                Some(locator) => {
                    let text = match locator.label {
                        Some("page") => self.page_ranges(&locator.text, self.style.page_range),
                        _ => self.page_ranges(&locator.text, None),
                    };
                    self.text(&text).tagged(Tag::Locator)
                }
                None => Node::Empty,
            },
            "page" => self.text(&self.page_ranges(
                &self.value("page").unwrap_or_default(),
                self.style.page_range,
            )),
            "page-first" | "first-reference-note-number" => {
                self.text(&self.value(name).unwrap_or_default())
            }
            _ => self.plain_variable(name, short),
        };
        if name != "year-suffix" || !node.is_empty() {
            self.count(!node.is_empty());
        }
        if self.substituting && !node.is_empty() {
            self.substituted.insert(name.to_owned());
            if short {
                self.substituted.insert(format!("{name}-short"));
            }
        }
        let mut node = node;
        if name == "title" && !node.is_empty() {
            self.shows_title = true;
            // The link comes first, as text case looks at what is in it.
            if let Some(address) = &self.title_address
                && self.budget.copy(address.len())
            {
                node = Node::Link(address.clone(), Box::new(node));
            }
        }
        let changes = format.text_case.is_some() || format.strip_periods;
        if changes && !node.is_empty() && self.comparing.is_none() {
            self.recase(&mut node, format, self.entry.english);
        }
        if name == "title" {
            return node.formatted(format, self.budget);
        }
        let url = match self.mode {
            Mode::Sort => None,
            _ => self
                .value(name)
                .and_then(|value| identifier_url(&item_name(name), &value)),
        };
        self.shows_address |= url.is_some() && !node.is_empty();
        match url {
            Some(url) if self.links && !node.is_empty() => {
                Node::Link(url, Box::new(node)).formatted(format, self.budget)
            }
            _ => node.formatted(format, self.budget),
        }
    }

    fn page_ranges(&self, text: &str, format: Option<super::style::PageRange>) -> String {
        let delimiter = self
            .locales
            .text("page-range-delimiter", TermForm::Long, false)
            .unwrap_or("–");
        let items = 1 + text.matches(',').count();
        if !self.budget.copy(text.len()) || !self.budget.copy(items.saturating_mul(delimiter.len()))
        {
            return String::new();
        }
        number::page_ranges(text, format, delimiter)
    }

    fn plain_variable(&self, name: &str, short: bool) -> Node {
        let find = |name: &str| match self.entry.item.variables.get(name)? {
            Variable::Text(text) if !text.is_empty() => Some(self.literal(text)),
            Variable::Rich(inlines) if !inlines.is_empty() && self.budget.inlines(inlines) => {
                Some(Node::Text(inlines.clone()))
            }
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
                return self.literal(text);
            }
            let short_name = format!("{base}-short");
            let shown = self.substituted.contains(&short_name);
            let found = find(&short_name).filter(|_| !shown);
            if let Some(found) = found {
                return found;
            }
            // The full form would repeat what a substitution has shown.
            if !short || self.substituted.contains(&name) {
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
        if self.substituted.contains(variable) {
            self.count(false);
            return Node::Empty;
        }
        let value = self.value(variable).unwrap_or_default();
        self.count(!value.is_empty());
        if value.is_empty() {
            return Node::Empty;
        }
        if self.substituting {
            self.substituted.insert(variable.to_owned());
        }
        let gender = self.locales.gender(variable);
        let ordinal = |word: &str, number: i64| {
            let suffix = self.locales.ordinal_suffix(number, gender);
            if self.budget.copy(word.len() + suffix.len()) {
                format!("{word}{suffix}")
            } else {
                String::new()
            }
        };
        let text = number::words(&value)
            .into_iter()
            .map(|word| match word.parse::<i64>() {
                Ok(number) if word.bytes().all(|byte| byte.is_ascii_digit()) => match form {
                    NumberForm::Numeric => word.to_owned(),
                    NumberForm::Roman => {
                        number::to_roman(number).unwrap_or_else(|| word.to_owned())
                    }
                    NumberForm::LongOrdinal => match self.locales.long_ordinal(number, gender) {
                        Some(long) if number <= 10 && self.budget.copy(long.len()) => {
                            long.to_owned()
                        }
                        _ => ordinal(word, number),
                    },
                    NumberForm::Ordinal => ordinal(word, number),
                },
                _ if word.contains('-') => en_dashes(word),
                _ => word.to_owned(),
            })
            .collect::<String>();
        self.styled(self.text(&text), format)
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
        self.styled_term(self.text(text), &label.format)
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

/// Apply the text case of a layout to all that it holds.
pub(super) fn recase_layout(format: &Format, inlines: Vec<Inline>) -> Vec<Inline> {
    match format.text_case {
        Some(case) => text_case::apply(case, inlines, true, true, &mut text_case::State::Start),
        None => inlines,
    }
}

pub(super) fn strip_periods(inlines: &mut Vec<Inline>) {
    inlines.retain(|inline| !matches!(inline, Inline::Str(text) if text == "."));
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
    use super::{Budget, UndefinedMacros, suffix_letters};

    #[test]
    fn undefined_macros_are_charged_once_and_stay_held() {
        let macros = UndefinedMacros::default();
        let full = Budget::default();
        let names = UndefinedMacros::default();
        names.record("title", &full);
        let budget = Budget::new(u64::MAX, full.work());
        let held = budget.held();
        macros.record("title", &budget);
        budget.release(held, 0);
        for _ in 0..3 {
            macros.record("title", &budget);
        }
        assert_eq!(budget.work(), full.work());
        budget.check().unwrap();

        macros.record("names", &budget);
        assert!(budget.check().is_err());
        assert_eq!(macros.into_warnings(), ["undefined macro title"]);
    }

    #[test]
    fn year_suffixes_continue_after_z() {
        let suffixes = [0, 1, 25, 26, 27, 701, 702].map(suffix_letters);
        assert_eq!(suffixes, ["a", "b", "z", "aa", "ab", "zz", "aaa"]);
    }
}
