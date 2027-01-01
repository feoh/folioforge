//! The `cs:names` element.

use super::evaluate::{Compared, Evaluator, Mode};
use super::initials::{compared_initials, initials};
use super::item::{Item, Name, Variable};
use super::output::{Node, Tag};
use super::style::{
    And, DemoteParticle, Element, EtAl, Format, GivenNameRule, Kind, Label, NameForm, NameOptions,
    Names, Position, Precedes, SortOrder, TermForm,
};
use std::collections::HashMap;
use std::rc::Rc;

/// Budget units for a names element with output, apart from the names in it.
const NAMES: u64 = 4000;
/// Budget units for a name that is looked at but not shown.
const LISTED: u64 = 16;
/// Budget units for a name that is shown, apart from its text.
const SHOWN: u64 = 1500;

/// How much of a given name disambiguation adds to a short name.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum GivenLevel {
    Initials,
    Full,
}

/// Who a name belongs to. The same name has the same number everywhere.
#[derive(Debug)]
pub(super) struct Identity {
    pub(super) id: usize,
    /// The same for all names with the same short form.
    pub(super) short: usize,
    /// The same for all names that only differ in the given name.
    pub(super) without_given: usize,
    /// The same for all names that only differ in the given name and share
    /// its initials.
    pub(super) with_initials: usize,
    pub(super) given: Option<String>,
    pub(super) initials: String,
    /// Whether the whole name is one text, which has no family name.
    pub(super) is_literal: bool,
    /// Whether there is a family name, if only an empty one.
    pub(super) has_family: bool,
    /// Bytes in all parts of the name.
    text: usize,
}

/// The people that the references of a document name.
#[derive(Default)]
pub(super) struct Identities {
    known: HashMap<String, Rc<Identity>>,
    short: HashMap<String, usize>,
    without_given: HashMap<String, usize>,
    with_initials: HashMap<String, usize>,
}

impl Identities {
    /// The people in each variable of an item.
    pub(super) fn of(&mut self, item: &Item) -> HashMap<String, Vec<Rc<Identity>>> {
        let mut identities = HashMap::new();
        for (variable, value) in &item.variables {
            if let Variable::Names(names) = value {
                let people = names.iter().map(|name| self.identity(name));
                let people = people.collect();
                identities.insert(variable.clone(), people);
            }
        }
        identities
    }

    fn identity(&mut self, name: &Name) -> Rc<Identity> {
        let key = name_key(name);
        if let Some(known) = self.known.get(&key) {
            return Rc::clone(known);
        }
        let count = self.short.len();
        let others = self.without_given.len();
        let mut without_given = name.clone();
        without_given.given = None;
        let without_given = name_key(&without_given);
        let initials = compared_initials(text(&name.given));
        let with_initials = format!("{without_given}\u{1}{initials}");
        let similar = self.with_initials.len();
        let identity = Rc::new(Identity {
            id: self.known.len(),
            short: *self.short.entry(short_key(name)).or_insert(count),
            without_given: *self.without_given.entry(without_given).or_insert(others),
            with_initials: *self.with_initials.entry(with_initials).or_insert(similar),
            given: name.given.clone(),
            initials,
            is_literal: is_literal(name),
            has_family: name.family.is_some(),
            text: key.len(),
        });
        self.known.insert(key, Rc::clone(&identity));
        identity
    }
}

/// Text that tells two people apart. An empty part is not the same as none.
fn name_key(name: &Name) -> String {
    let parts = [
        &name.family,
        &name.given,
        &name.non_dropping_particle,
        &name.dropping_particle,
        &name.suffix,
    ];
    let mut key = text(&name.literal).to_owned();
    for part in parts {
        key.push('\u{1}');
        if let Some(part) = part {
            key.push('\u{2}');
            key.push_str(part);
        }
    }
    key
}

fn is_literal(name: &Name) -> bool {
    !text(&name.literal).is_empty()
}

/// The part of a name that its short form shows. There, too, an empty part is
/// not the same as none.
fn short_key(name: &Name) -> String {
    if let Some(literal) = &name.literal {
        return literal.clone();
    }
    let mut key = join(&[text(&name.non_dropping_particle), text(&name.family)]);
    if name.non_dropping_particle.as_deref() == Some("") {
        key.push('\u{1}');
    }
    if name.family.is_none() {
        key.push('\u{2}');
    }
    key
}

fn text(part: &Option<String>) -> &str {
    part.as_deref().unwrap_or_default()
}

/// Name parts separated by spaces, except after an elided particle.
fn join(parts: &[&str]) -> String {
    let mut joined = String::new();
    for part in parts.iter().filter(|part| !part.is_empty()) {
        if !joined.is_empty() && !joined.ends_with(['’', '\'', '-', '–']) {
            joined.push(' ');
        }
        joined.push_str(part);
    }
    joined
}

/// Whether a script separates the parts of a name, unlike Chinese, Japanese
/// and Korean. The reference counts only some letters.
pub(super) fn is_spaced_script(character: char) -> bool {
    character.is_ascii_alphanumeric()
        || character.is_lowercase()
        || matches!(
            character,
            '-' | '\'' | '’' | '\u{c0}'..='\u{17f}' | '\u{370}'..='\u{3ff}'
                | '\u{400}'..='\u{52f}' | '\u{590}'..='\u{6ff}'
                | '\u{e00}'..='\u{e7f}' | '\u{1f00}'..='\u{1fff}'
        )
}

fn is_unspaced_name(name: &Name) -> bool {
    let family = text(&name.family);
    !family.is_empty() && !family.contains(is_spaced_script)
}

/// Whether the first letter is lowercase. Letters without case are not.
fn starts_lowercase(part: &Option<String>) -> bool {
    text(part)
        .chars()
        .find(|character| character.is_alphabetic())
        .is_some_and(char::is_lowercase)
}

/// The names of one variable.
struct List<'a> {
    variable: String,
    names: &'a [Name],
    people: &'a [Rc<Identity>],
}

/// What decides how names look, apart from affixes. Names of the same people
/// with the same settings repeat each other.
#[derive(PartialEq)]
pub(super) struct NameSettings {
    /// The variable, unless this is about all that substitutes names.
    variable: Option<String>,
    options: NameOptions,
    has_name: bool,
    name_format: Format,
    family: Option<Format>,
    given: Option<Format>,
    et_al: Option<EtAl>,
    label: Option<Label>,
    label_first: bool,
}

fn merged(own: &Format, outer: &Format) -> Format {
    Format {
        italic: own.italic.or(outer.italic),
        bold: own.bold.or(outer.bold),
        small_caps: own.small_caps.or(outer.small_caps),
        underline: own.underline.or(outer.underline),
        vertical: own.vertical.or(outer.vertical),
        text_case: own.text_case.or(outer.text_case),
        strip_periods: own.strip_periods || outer.strip_periods,
        quotes: own.quotes || outer.quotes,
        ..own.clone()
    }
}

impl Evaluator<'_> {
    pub(super) fn names(&mut self, names: &Names, format: &Format) -> Node {
        // Names without instructions of their own take those of the element
        // that they substitute.
        let inherited_text = self.inherited_names.as_ref().map_or(0, |names| names.text);
        if !self.budget.copy(inherited_text) {
            return Node::Empty;
        }
        let inherited = self.inherited_names.clone().map(|inherited| {
            let label = names.label.as_ref().or(inherited.label.as_ref()).cloned();
            // Where the element says nothing about names, its label goes to
            // the place of the other label.
            let label_first = if names.has_name && names.label.is_some() {
                names.label_first
            } else {
                inherited.label_first
            };
            let base = if names.has_name { names } else { &inherited };
            let mut options = base.options.clone();
            options
                .names_delimiter
                .clone_from(&names.options.names_delimiter);
            Names {
                options,
                variables: names.variables.clone(),
                // Only the outermost element has substitutes.
                substitute: Rc::default(),
                label,
                label_first,
                et_al: names.et_al.clone().or_else(|| inherited.et_al.clone()),
                text: names.text + inherited.text,
                ..base.clone()
            }
        });
        let names = inherited.as_ref().unwrap_or(names);
        let mut options = self.sort_names.or(&names.options).or(&self.names);
        if self.mode == Mode::Sort {
            options.sort_order = Some(SortOrder::All);
            options.sort_separator = Some(" ".to_owned());
            options.and = None;
        }
        if !self.budget.copy(options.text()) {
            return Node::Empty;
        }
        let entry = self.entry;
        let mut lists: Vec<List<'_>> = Vec::new();
        for variable in &names.variables {
            let list = entry.item.names(variable).unwrap_or_default();
            let done = self.substituted.contains(variable);
            let filled = !list.is_empty() && !done;
            self.count(filled);
            if filled && self.budget.spend_each(list.len(), LISTED) {
                lists.push(List {
                    variable: variable.clone(),
                    names: list,
                    people: entry.identities.get(variable).map_or(&[], Vec::as_slice),
                });
            }
        }
        if lists.is_empty() {
            return self.substitute(names, format);
        }
        if !self.budget.spend(NAMES) {
            return Node::Empty;
        }
        if self.listed.is_empty() {
            let people = lists.iter().flat_map(|list| list.people);
            self.listed = people.map(|person| person.id).collect();
        }
        self.merge_editor_and_translator(&mut lists);
        if self.substituting {
            // Those named as one do not count as shown.
            self.substituted
                .extend(lists.iter().map(|list| list.variable.clone()));
        }
        // Text case and display go to each name, not to what stands around them.
        let name_format = Format {
            display: format.display.or(names.name_format.display),
            ..merged(&names.name_format, format)
        };
        if options.form == Some(NameForm::Count) {
            let count: usize = lists
                .iter()
                .map(|list| self.visible(list.names.len(), &options).0)
                .sum();
            // A count takes neither formatting nor affixes.
            return self.text(&count.to_string()).tagged(Tag::Names);
        }
        let mut nodes = Vec::new();
        for list in lists {
            let mut parts = vec![self.name_list(names, &options, &name_format, &list)];
            if let Some(label) = names.label.as_ref().filter(|_| self.mode != Mode::Sort) {
                let label = self.term_label(label, &list.variable, list.names.len() > 1);
                let at = if names.label_first { 0 } else { 1 };
                parts.insert(at, label);
            }
            let mut node = Node::Join(String::new(), parts);
            let lowercase = list.names.iter().any(|name| {
                [&name.literal, &name.family, &name.given]
                    .into_iter()
                    .any(starts_lowercase)
            });
            if lowercase && self.mode != Mode::Sort {
                node = Node::NoCase(Box::new(node));
            }
            if self.mode == Mode::Citation && self.comparing.is_none() {
                let people = list.people.iter().map(|person| person.id);
                self.shown_lists
                    .push((list.variable.clone(), people.collect()));
            }
            let variable = Some(list.variable);
            nodes.push(self.listed_as_shown(node, names, &options, &name_format, variable));
        }
        let outer = Format {
            prefix: format.prefix.clone(),
            suffix: format.suffix.clone(),
            has_delimiter: options.names_delimiter.is_some(),
            ..Format::default()
        };
        let delimiter = options.names_delimiter.unwrap_or_default();
        self.styled(Node::Join(delimiter, nodes).tagged(Tag::Names), &outer)
    }

    /// Mark names with the number of their settings.
    fn listed_as_shown(
        &mut self,
        node: Node,
        names: &Names,
        options: &NameOptions,
        name_format: &Format,
        variable: Option<String>,
    ) -> Node {
        if self.mode != Mode::Citation || self.comparing.is_some() {
            return node;
        }
        let known = self.name_settings.len();
        if !self.budget.spend_each(1 + known, LISTED) || !self.budget.copy(names.text) {
            return node;
        }
        let settings = NameSettings {
            variable,
            options: NameOptions {
                names_delimiter: None,
                ..options.clone()
            },
            has_name: names.has_name,
            name_format: name_format.clone(),
            family: names.family.clone(),
            given: names.given.clone(),
            et_al: names.et_al.clone(),
            label: names.label.clone(),
            label_first: names.label_first,
        };
        let found = self.name_settings.iter().position(|own| *own == settings);
        let number = found.unwrap_or_else(|| {
            self.name_settings.push(settings);
            known
        });
        Node::Tagged(Tag::Listed(number), Box::new(node))
    }

    /// The same people as editors and translators are named once.
    fn merge_editor_and_translator(&self, lists: &mut Vec<List<'_>>) {
        let find = |wanted: &str| lists.iter().position(|list| list.variable == wanted);
        let (Some(editor), Some(translator)) = (find("editor"), find("translator")) else {
            return;
        };
        let ids = |index: usize| lists[index].people.iter().map(|person| person.id);
        if !ids(editor).eq(ids(translator)) {
            return;
        }
        let Some(term) = ["editortranslator", "editor-translator"]
            .into_iter()
            .find(|term| self.locales.term(term, TermForm::Long).is_some())
        else {
            return;
        };
        let merged = List {
            variable: term.to_owned(),
            ..lists[editor]
        };
        lists.retain(|list| list.variable != "editor" && list.variable != "translator");
        lists.insert(0, merged);
    }

    fn substitute(&mut self, names: &Names, format: &Format) -> Node {
        let outer_names = self.inherited_names.replace(Rc::new(names.clone()));
        let was = std::mem::replace(&mut self.substituting, true);
        let node = self.first_filled(&names.substitute);
        self.substituting = was;
        self.inherited_names = outer_names;
        if !node.is_output() && names.substitute.is_empty() {
            return Node::Empty;
        }
        // Without the formatting of this element, that is the author.
        let name_format = merged(&names.name_format, format);
        let options = names.options.or(&self.names);
        let node = self.listed_as_shown(node, names, &options, &name_format, None);
        let outer = Format {
            delimiter: String::new(),
            ..format.clone()
        };
        // Names that nothing substitutes still have their place.
        let node = if node.is_empty() {
            node
        } else {
            self.styled(node, &outer)
        };
        Node::Tagged(Tag::Names, Box::new(node))
    }

    /// The first element with output, looking into choices.
    fn first_filled(&mut self, elements: &[Element]) -> Node {
        for element in elements {
            let node = match &element.kind {
                Kind::Choose(branches) => match self.branch(branches) {
                    // The first element is shown, but what the others would
                    // show counts as rendered too.
                    Some(children) => {
                        let nodes = self.sequence(children);
                        let first = nodes.into_iter().find(|node| !node.is_empty());
                        first.unwrap_or_default()
                    }
                    None => Node::Empty,
                },
                _ => self.element(element),
            };
            if !node.is_empty() {
                if let Kind::Macro(name) = &element.kind {
                    self.substituted_macros.insert(name.clone());
                }
                return node;
            }
        }
        Node::Empty
    }

    /// How many of the names to show, and whether that leaves some out.
    pub(super) fn visible(&self, count: usize, options: &NameOptions) -> (usize, bool) {
        let subsequent = self.mode == Mode::Citation && self.cite.position != Position::First;
        let pick = |later: Option<usize>, first: Option<usize>| {
            if subsequent { later.or(first) } else { first }
        };
        let minimum = pick(options.et_al_subsequent_min, options.et_al_min).unwrap_or(0);
        let Some(first) = pick(options.et_al_subsequent_use_first, options.et_al_use_first) else {
            return (count, false);
        };
        if minimum == 0 || count < minimum {
            return (count, false);
        }
        let added = self.entry.disambiguation.shown_names;
        let first = first.max(added.unwrap_or(0));
        if first >= count {
            (count, false)
        } else {
            (first, true)
        }
    }

    fn name_list(
        &mut self,
        names: &Names,
        options: &NameOptions,
        format: &Format,
        list: &List<'_>,
    ) -> Node {
        let List {
            names: list,
            people,
            ..
        } = *list;
        let (shown, truncated) = self.visible(list.len(), options);
        self.truncated |= truncated;
        let text = people[..shown].iter().map(|person| person.text);
        let text = text.sum::<usize>() + shown * (names.text + options.text());
        if !self.budget.copy(text) || !self.budget.hold(shown as u64 * SHOWN) {
            return Node::Empty;
        }
        self.lists.push(self.people.len());
        self.people.extend(people[..shown].iter().map(Rc::clone));
        let inverted = |index: usize| match options.sort_order {
            _ if list[index].literal.is_some() || list[index].family.is_none() => false,
            Some(SortOrder::All) => true,
            Some(SortOrder::First) => index == 0,
            None => false,
        };
        let added = &self.entry.disambiguation;
        let list_number = self.lists.len();
        let level = |index: usize| {
            if let Some(places) = added.given_at.as_ref().filter(|_| self.comparing.is_some()) {
                return places.get(&(list_number, index)).copied();
            }
            let covered = !added.only_first || index == 0;
            added
                .given
                .get(&people[index].id)
                .filter(|_| covered)
                .copied()
        };
        let marks_empty = self.comparing == Some(Compared::Text);
        let rendered = list[..shown]
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let node = if self.comparing == Some(Compared::Names) {
                    self.who(name, level(index), index == 0)
                } else {
                    let inverted = inverted(index);
                    self.name(names, options, name, inverted, level(index), marks_empty)
                };
                self.styled(node, format).tagged(Tag::Name)
            })
            .collect::<Vec<_>>();
        let substitutes = &self.style.bibliography_options.subsequent_author_substitute;
        let mut empty_parts = Vec::new();
        if self.mode == Mode::Bibliography && substitutes.is_some() {
            let start = self.people.len() - shown;
            for (index, name) in list[..shown].iter().enumerate() {
                if !name.has_empty_part() {
                    continue;
                }
                let node = self.name(names, options, name, inverted(index), level(index), true);
                let mut values = String::new();
                node.values(self.budget, &mut values);
                // Only parts that the style would show count.
                if values.starts_with('\u{3}') || values.contains("\u{3}\u{3}") {
                    empty_parts.push((start + index, values));
                }
            }
        }
        self.empty_parts.append(&mut empty_parts);
        let delimiter = options.delimiter.as_deref().unwrap_or(", ");
        // In a macro the names around a delimiter sort as one word.
        let words = delimiter.contains(char::is_alphanumeric);
        // The reference drops the space of a delimiter when names have a
        // prefix with a space of its own.
        let is_spaced = |affix: &str| affix.starts_with(' ') || affix.ends_with(' ');
        let mut delimiter = delimiter;
        if is_spaced(&format.prefix) {
            delimiter = delimiter.trim_end();
        }
        if is_spaced(&format.suffix) {
            delimiter = delimiter.trim_start();
        }
        let delimiter = if self.sorts_variable {
            " "
        } else if self.mode == Mode::Sort && !words {
            ""
        } else {
            delimiter
        };
        let precedes = |rule: Option<Precedes>, contextual: bool, before: usize| match rule {
            Some(Precedes::Always) => true,
            Some(Precedes::Never) => false,
            Some(Precedes::AfterInvertedName) => inverted(before),
            Some(Precedes::Contextual) | None => contextual,
        };
        let count = rendered.len();
        let mut parts = Vec::new();
        for (index, name) in rendered.into_iter().enumerate() {
            // A name that shows nothing takes only the separator before it
            // along. It still has its place in the list.
            if name.is_empty() {
                continue;
            }
            if index > 0 {
                let last = index + 1 == count && !truncated;
                let and = options.and.filter(|_| last).map(|and| match and {
                    And::Text => self.term("and", TermForm::Long).to_owned(),
                    And::Symbol => "&".to_owned(),
                });
                let separator = match and {
                    Some(and) => {
                        let before = if precedes(options.precedes_last, count > 2, index - 1) {
                            delimiter
                        } else {
                            ""
                        };
                        let space = if before.ends_with(' ') { "" } else { " " };
                        format!("{before}{space}{and} ")
                    }
                    None => delimiter.to_owned(),
                };
                if self.comparing.is_none() {
                    parts.push(self.text(&separator));
                }
            }
            parts.push(name);
        }
        let complete = self.mode == Mode::Sort && options.et_al_use_last != Some(true);
        if truncated && !complete && self.comparing != Some(Compared::Names) {
            let before = if precedes(options.precedes_et_al, count > 1, shown - 1) {
                delimiter
            } else {
                " "
            };
            let separator = self.text(before);
            if self.mode == Mode::Sort {
                parts.push(self.text(delimiter));
                parts.extend(list.last().map(|last| {
                    let index = list.len() - 1;
                    let inverted = inverted(index);
                    self.name(names, options, last, inverted, level(index), false)
                }));
            } else if options.et_al_use_last == Some(true) {
                parts.push(separator);
                parts.push(Node::text("… "));
                if list.len() > shown + 1 {
                    let index = list.len() - 1;
                    let (last, inverted) = (&list[index], inverted(index));
                    let last = self.name(names, options, last, inverted, level(index), marks_empty);
                    parts.push(self.styled(last, format).tagged(Tag::Name));
                }
            } else {
                let (term, format) = match &names.et_al {
                    Some(et_al) => (et_al.term.as_str(), et_al.format.clone()),
                    None => ("et-al", Format::default()),
                };
                let text = self
                    .locales
                    .text(term, TermForm::Long, false)
                    .unwrap_or_default();
                if !text.is_empty() {
                    parts.push(separator);
                }
                parts.push(self.styled(self.text(text), &format));
            }
        }
        Node::Join(String::new(), parts)
    }

    /// Who a name is about. Parts that do not show tell people apart as well.
    fn who(&self, name: &Name, level: Option<GivenLevel>, is_first: bool) -> Node {
        let options = &self.style.citation_options;
        let rule = options.given_name_rule;
        // Given names count only where the style adds them, which it decides
        // for each citation or has decided before. All literal names lack a
        // family name, so any two of them could need the given name.
        let covered = is_first || !rule.is_primary();
        let added = rule == GivenNameRule::ByCite
            || level.is_some()
            || (is_literal(name) && covered && !rule.is_with_initials());
        let given = name.given.as_deref().filter(|_| options.add_given_name);
        let given = if added {
            given.map(str::to_owned)
        } else {
            // Initials that several people share do not show, but they still
            // count when they differ from those of another name.
            given
                .filter(|_| rule.is_with_initials() && covered)
                .map(compared_initials)
        };
        let parts = [
            name.literal
                .as_deref()
                .filter(|literal| !literal.is_empty()),
            name.non_dropping_particle.as_deref(),
            name.family.as_deref(),
            name.dropping_particle.as_deref(),
            name.suffix.as_deref(),
            given.as_deref(),
        ];
        // The digit says which part it is, also when the part is empty.
        let parts = parts.iter().enumerate();
        let parts = parts.filter_map(|(number, part)| Some(format!("{number}{}", (*part)?)));
        let parts = parts.map(|part| self.literal(&part)).collect();
        Node::Join("\u{2}".into(), parts)
    }

    /// A name as the style shows it. With `marks_empty`, parts that are empty
    /// leave a mark in their place, which tells them from missing ones.
    fn name(
        &self,
        names: &Names,
        options: &NameOptions,
        name: &Name,
        inverted: bool,
        level: Option<GivenLevel>,
        marks_empty: bool,
    ) -> Node {
        let family_format = names.family.clone().unwrap_or_default();
        let given_format = names.given.clone().unwrap_or_default();
        let bare = |format: &Format| Format {
            prefix: String::new(),
            suffix: String::new(),
            ..format.clone()
        };
        let part_node =
            |value: &str, format: &Format| self.styled(self.literal(value), &bare(format));
        let family_node = |value: &str| part_node(value, &family_format);
        let given_node = |value: &str| part_node(value, &given_format);
        let marked = |node: Node, part: &Option<String>| match part.as_deref() {
            Some("") if marks_empty => Node::Blank,
            _ => node,
        };
        let affixed = |node: Node, format: &Format| {
            let affixes = Format {
                prefix: format.prefix.clone(),
                suffix: format.suffix.clone(),
                ..Format::default()
            };
            node.formatted(&affixes, self.budget)
        };
        if let Some(literal) = name
            .literal
            .as_deref()
            .filter(|literal| !literal.is_empty())
        {
            return affixed(family_node(literal), &family_format);
        }
        let short = options.form == Some(NameForm::Short) && level.is_none();
        let mut given = text(&name.given).to_owned();
        if let Some(mark) = options.initialize_with.as_deref()
            && name.family.is_some()
        {
            // A name that is spelled out still has the mark after initials.
            let abbreviate = options.initialize != Some(false) && level != Some(GivenLevel::Full);
            given = initials(&given, mark, self.style.initialize_with_hyphen, abbreviate);
        }
        if !self.sorts_variable && text(&name.family).is_empty() {
            // Particles and suffixes only show with a family name.
            if name.given.is_none() || short {
                return Node::Empty;
            }
            let given = affixed(given_node(&given), &given_format);
            let family = marked(Node::Empty, &name.family);
            return Node::Join(String::new(), vec![given, family]);
        }
        let family = text(&name.family);
        let non_dropping = text(&name.non_dropping_particle);
        if self.sorts_variable {
            let part = |value: &str| self.literal(value);
            let dropping = part(text(&name.dropping_particle));
            // Particles have no space behind them.
            let word = |parts| Node::Join(String::new(), parts);
            let parts = if self.style.demote == DemoteParticle::Never {
                [word(vec![part(non_dropping), part(family)]), dropping]
            } else {
                [part(family), word(vec![dropping, part(non_dropping)])]
            };
            let rest = [&name.given, &name.suffix].map(|value| part(text(value)));
            return Node::Join(" ".into(), parts.into_iter().chain(rest).collect());
        }
        let family_part = || Part::new(family, &bare(&family_format), family_node(family));
        let non_dropping_part = || {
            let node = marked(family_node(non_dropping), &name.non_dropping_particle);
            let part = Part::new(non_dropping, &bare(&family_format), node);
            name.non_dropping_particle.is_some().then_some(part)
        };
        let with_particle = || spaced([non_dropping_part(), Some(family_part())]);
        if short {
            let shown = if is_unspaced_name(name) {
                family_node(family)
            } else {
                with_particle()
            };
            return affixed(shown, &family_format);
        }
        let suffix = text(&name.suffix);
        let dropping = text(&name.dropping_particle);
        let given_node = |value: &str| marked(given_node(value), &name.given);
        let dropping_part = || {
            let node = marked(part_node(dropping, &given_format), &name.dropping_particle);
            let part = Part::new(dropping, &bare(&given_format), node);
            name.dropping_particle.is_some().then_some(part)
        };
        let suffix_node = || marked(self.literal(suffix), &name.suffix);
        if is_unspaced_name(name) {
            let parts = vec![
                affixed(family_node(family), &family_format),
                affixed(given_node(&given), &given_format),
            ];
            return Node::Join(String::new(), parts);
        }
        if !inverted {
            // The particles belong to the family name here.
            let parts = [dropping_part(), non_dropping_part(), Some(family_part())];
            let mut family = spaced(parts);
            if name.suffix.is_some() {
                let separator = if name.comma_suffix { ", " } else { " " };
                family = Node::Join(separator.into(), vec![family, suffix_node()]);
            }
            let given_node = affixed(given_node(&given), &given_format);
            let given = Part::new(&given, &given_format, given_node);
            let family = Part::new("", &family_format, affixed(family, &family_format));
            return spaced([Some(given), Some(family)]);
        }
        let demoted = match self.style.demote {
            DemoteParticle::Never => false,
            DemoteParticle::SortOnly => self.mode == Mode::Sort,
            DemoteParticle::DisplayAndSort => true,
        };
        let (family, particle) = if demoted {
            (family_node(family), non_dropping_part())
        } else {
            (with_particle(), None)
        };
        let given_part = Part::new(&given, &bare(&given_format), given_node(&given));
        let given_part = name.given.is_some().then_some(given_part);
        let given = spaced([given_part, dropping_part(), particle]);
        let given = affixed(given, &given_format);
        let family = affixed(family, &family_format);
        let separator = options.sort_separator.as_deref().unwrap_or(", ");
        Node::Join(separator.to_owned(), vec![family, given, suffix_node()])
    }
}

/// A part of a name.
struct Part {
    node: Node,
    /// Whether the part ends in an elision or a hyphen, which joins it to the
    /// next one. The reference overlooks that in a part with a format.
    is_joined: bool,
}

impl Part {
    fn new(text: &str, format: &Format, node: Node) -> Self {
        let is_joined = text.ends_with(['’', '\'', '-', '–']) && *format == Format::default();
        Self { node, is_joined }
    }
}

/// The parts that a name has, with spaces between them. Only the first one can
/// be joined to the next. An empty part is not the same as none here.
fn spaced<const COUNT: usize>(parts: [Option<Part>; COUNT]) -> Node {
    let mut parts = parts.into_iter().flatten();
    let Some(first) = parts.next() else {
        return Node::Empty;
    };
    let separator = if first.is_joined { "" } else { " " };
    let start = [first.node]
        .into_iter()
        .chain(parts.next().map(|part| part.node));
    let start = Node::Join(separator.into(), start.collect());
    let rest = parts.map(|part| part.node);
    Node::Join(" ".into(), [start].into_iter().chain(rest).collect())
}
