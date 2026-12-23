//! The `cs:names` element.

use super::evaluate::{Compared, Evaluator, Mode};
use super::item::{Item, Name, Variable};
use super::output::{Node, Tag};
use super::style::{
    And, DemoteParticle, Element, Format, Kind, NameForm, NameOptions, Names, Position, Precedes,
    SortOrder, TermForm,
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
    pub(super) given: Option<String>,
    /// Bytes in all parts of the name.
    text: usize,
}

/// The people that the references of a document name.
#[derive(Default)]
pub(super) struct Identities {
    known: HashMap<String, Rc<Identity>>,
    short: HashMap<String, usize>,
}

impl Identities {
    /// The people in each variable of an item.
    pub(super) fn of(&mut self, item: &Item) -> HashMap<String, Vec<Rc<Identity>>> {
        let mut identities = HashMap::new();
        for (variable, value) in &item.variables {
            if let Variable::Names(names) = value {
                let people = names.iter().map(|name| self.identity(name)).collect();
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
        let identity = Rc::new(Identity {
            id: self.known.len(),
            short: *self.short.entry(short_key(name)).or_insert(count),
            given: name.given.clone(),
            text: key.len(),
        });
        self.known.insert(key, Rc::clone(&identity));
        identity
    }
}

/// Someone a citation names, with the initials the name would show.
#[derive(Clone, Debug)]
pub(super) struct Person {
    pub(super) identity: Rc<Identity>,
    pub(super) initials: Option<String>,
    /// How often the citation named the same person before.
    pub(super) repeated: usize,
}

/// Text that tells two people apart.
fn name_key(name: &Name) -> String {
    [
        text(&name.family),
        text(&name.given),
        text(&name.non_dropping_particle),
        text(&name.dropping_particle),
        text(&name.suffix),
        text(&name.literal),
    ]
    .join("\u{1}")
}

/// The part of a name that its short form shows.
fn short_key(name: &Name) -> String {
    match &name.literal {
        Some(literal) => literal.clone(),
        None => join(&[text(&name.non_dropping_particle), text(&name.family)]),
    }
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
fn is_spaced_script(character: char) -> bool {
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

/// Words such as particles, and names in scripts without case or spaces, have
/// no initials.
fn is_whole_word(piece: &str) -> bool {
    piece.chars().nth(1).is_some()
        && (piece.chars().all(char::is_lowercase) || !piece.contains(is_spaced_script))
}

/// Initials of given names. Lowercase words such as particles stay.
pub(super) fn initials(given: &str, mark: &str, hyphen: bool, abbreviate: bool) -> String {
    let mut output = String::new();
    let mut after_word = false;
    for word in given.split_whitespace() {
        let hyphenated = word.split('-').filter(|part| !part.is_empty());
        for (index, part) in hyphenated.enumerate() {
            if index > 0 {
                if !part.starts_with(char::is_uppercase) {
                    continue;
                }
                let trimmed = output.trim_end().len();
                output.truncate(trimmed);
                if hyphen {
                    output.push('-');
                }
                after_word = false;
            }
            let pieces = part
                .split('.')
                .filter(|piece| !piece.is_empty())
                .collect::<Vec<_>>();
            let has_period = part.contains('.');
            for piece in pieces {
                let is_word = if abbreviate {
                    is_whole_word(piece) || (has_period && piece.starts_with(char::is_lowercase))
                } else {
                    !piece.starts_with(char::is_uppercase)
                        || (!has_period && piece.chars().any(char::is_lowercase))
                };
                if is_word {
                    if !output.is_empty() && !output.ends_with(char::is_whitespace) {
                        output.push(' ');
                    }
                    output.push_str(piece);
                    if has_period && !piece.starts_with(char::is_uppercase) {
                        output.push('.');
                    }
                    after_word = true;
                    continue;
                }
                if after_word {
                    output.push(' ');
                    after_word = false;
                }
                if abbreviate && !piece.starts_with(char::is_uppercase) {
                    // A letter without case stands for its word, but digits
                    // and signs do not.
                    let caseless = |c: &char| c.is_alphabetic() && !c.is_lowercase();
                    match piece.chars().next().filter(caseless) {
                        Some(letter) => output.push(letter),
                        None => output.push_str(piece),
                    }
                    output.push_str(mark);
                    continue;
                }
                let all_capitals = piece.chars().all(char::is_uppercase);
                if all_capitals && abbreviate {
                    for letter in piece.chars() {
                        output.push(letter);
                        output.push_str(mark);
                    }
                } else if has_period || all_capitals {
                    output.push_str(piece);
                    output.push_str(mark);
                } else {
                    output.extend(piece.chars().next());
                    output.push_str(mark);
                }
            }
        }
    }
    output.trim_end().to_owned()
}

/// The names of one variable.
struct List<'a> {
    variable: String,
    names: &'a [Name],
    people: &'a [Rc<Identity>],
}

fn merged(own: &Format, outer: &Format) -> Format {
    Format {
        italic: own.italic.or(outer.italic),
        bold: own.bold.or(outer.bold),
        small_caps: own.small_caps.or(outer.small_caps),
        underline: own.underline.or(outer.underline),
        vertical: own.vertical.or(outer.vertical),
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
            let (label, label_first) = match &names.label {
                Some(label) => (Some(label.clone()), names.label_first),
                None => (inherited.label.clone(), inherited.label_first),
            };
            let base = if names.has_name { names } else { &inherited };
            let mut options = base.options.clone();
            options
                .names_delimiter
                .clone_from(&names.options.names_delimiter);
            Names {
                options,
                variables: names.variables.clone(),
                substitute: names.substitute.clone(),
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
        if self.substituting {
            self.substituted
                .extend(lists.iter().map(|list| list.variable.clone()));
        }
        if lists.is_empty() {
            return self.substitute(names, format);
        }
        if !self.budget.spend(NAMES) {
            return Node::Empty;
        }
        self.merge_editor_and_translator(&mut lists);
        let name_format = merged(&names.name_format, format);
        if options.form == Some(NameForm::Count) {
            let count: usize = lists
                .iter()
                .map(|list| self.visible(list.names.len(), &options).0)
                .sum();
            return self
                .styled(self.text(&count.to_string()), format)
                .tagged(Tag::Names);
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
            nodes.push(node);
        }
        let outer = Format {
            prefix: format.prefix.clone(),
            suffix: format.suffix.clone(),
            display: format.display,
            text_case: format.text_case,
            ..Format::default()
        };
        let delimiter = options.names_delimiter.unwrap_or_default();
        self.styled(Node::Join(delimiter, nodes).tagged(Tag::Names), &outer)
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
        match node {
            tagged @ Node::Tagged(Tag::Names, _) => tagged,
            node => {
                let outer = Format {
                    delimiter: String::new(),
                    ..format.clone()
                };
                self.styled(node, &outer).tagged(Tag::Names)
            }
        }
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
        let first = pick(options.et_al_subsequent_use_first, options.et_al_use_first).unwrap_or(1);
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
        let first = self.people.len();
        // Only citations are compared with each other.
        let compared = self.mode == Mode::Citation;
        let mark = options.initialize_with.as_deref().filter(|_| compared);
        for (name, identity) in list[..shown].iter().zip(people) {
            let given = name.given.as_deref().unwrap_or_default();
            let hyphen = self.style.initialize_with_hyphen;
            let named = self.named.entry(identity.id).or_default();
            self.people.push(Person {
                repeated: *named,
                identity: Rc::clone(identity),
                initials: mark.map(|mark| initials(given, mark, hyphen, true)),
            });
            *named += 1;
        }
        let inverted = |index: usize| match options.sort_order {
            Some(SortOrder::All) => true,
            Some(SortOrder::First) => index == 0,
            None => false,
        };
        let given_names = &self.entry.disambiguation.given;
        let level =
            |person: &Identity, repeated: usize| given_names.get(&(person.id, repeated)).copied();
        let rendered = list[..shown]
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    self.name(
                        names,
                        options,
                        name,
                        inverted(index),
                        level(&people[index], self.people[first + index].repeated),
                    )
                    .formatted(format, self.budget)
                    .tagged(Tag::Name),
                    index,
                )
            })
            .filter(|(name, _)| !name.is_empty())
            .collect::<Vec<_>>();
        let delimiter = options.delimiter.as_deref().unwrap_or(", ");
        // A longer list sorts after a name with any punctuation of its own.
        let words = delimiter.contains(char::is_alphanumeric);
        let delimiter = if self.comparing == Some(Compared::Names) {
            "\u{1}"
        } else if self.mode == Mode::Sort && !words {
            "~ "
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
        for (position, (name, index)) in rendered.into_iter().enumerate() {
            if position > 0 {
                let last = position + 1 == count && !truncated;
                let and = options
                    .and
                    .filter(|_| last && self.comparing != Some(Compared::Names))
                    .map(|and| match and {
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
                parts.push(self.text(&separator));
            }
            parts.push(name);
        }
        if truncated && self.mode != Mode::Sort && self.comparing != Some(Compared::Names) {
            let before = if precedes(options.precedes_et_al, count > 1, shown - 1) {
                delimiter
            } else {
                " "
            };
            let space = if before.ends_with(' ') { "" } else { " " };
            let separator = self.text(&format!("{before}{space}"));
            if options.et_al_use_last == Some(true) {
                parts.push(separator);
                parts.push(Node::text("…"));
                if list.len() > shown + 1 {
                    parts.push(Node::text(" "));
                    let last = list.len() - 1;
                    parts.push(
                        self.name(
                            names,
                            options,
                            &list[last],
                            inverted(last),
                            level(&people[last], 0),
                        )
                        .formatted(format, self.budget)
                        .tagged(Tag::Name),
                    );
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

    fn name(
        &self,
        names: &Names,
        options: &NameOptions,
        name: &Name,
        inverted: bool,
        level: Option<GivenLevel>,
    ) -> Node {
        let family_format = names.family.clone().unwrap_or_default();
        let given_format = names.given.clone().unwrap_or_default();
        let bare = |format: &Format| Format {
            prefix: String::new(),
            suffix: String::new(),
            ..format.clone()
        };
        let family_node = |value: &str| self.styled(self.literal(value), &bare(&family_format));
        let given_node = |value: &str| self.styled(self.literal(value), &bare(&given_format));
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
        let short = options.form == Some(NameForm::Short)
            && level.is_none()
            && !text(&name.family).is_empty();
        let family = text(&name.family);
        let non_dropping = text(&name.non_dropping_particle);
        if short {
            let shown = if is_unspaced_name(name) {
                family_node(family)
            } else {
                spaced(
                    vec![family_node(non_dropping), family_node(family)],
                    non_dropping,
                )
            };
            return affixed(shown, &family_format);
        }
        let mut given = text(&name.given).to_owned();
        if let Some(mark) = options.initialize_with.as_deref()
            && !family.is_empty()
            && level != Some(GivenLevel::Full)
        {
            given = initials(
                &given,
                mark,
                self.style.initialize_with_hyphen,
                options.initialize != Some(false),
            );
        }
        let suffix = text(&name.suffix);
        let dropping = text(&name.dropping_particle);
        if is_unspaced_name(name) {
            return Node::Join(String::new(), vec![family_node(family), given_node(&given)]);
        }
        if !inverted {
            let given_parts = vec![given_node(&given), given_node(dropping)];
            let given = affixed(Node::Join(" ".into(), given_parts), &given_format);
            let mut family = spaced(
                vec![family_node(non_dropping), family_node(family)],
                non_dropping,
            );
            if !suffix.is_empty() {
                let separator = if name.comma_suffix { ", " } else { " " };
                family = Node::Join(separator.into(), vec![family, self.literal(suffix)]);
            }
            let family = affixed(family, &family_format);
            return spaced(vec![given, family], dropping);
        }
        let demoted = match self.style.demote {
            DemoteParticle::Never => false,
            DemoteParticle::SortOnly => self.mode == Mode::Sort,
            DemoteParticle::DisplayAndSort => true,
        };
        let mut given_parts = vec![given_node(&given), given_node(dropping)];
        let family = if demoted {
            given_parts.push(family_node(non_dropping));
            family_node(family)
        } else {
            spaced(
                vec![family_node(non_dropping), family_node(family)],
                non_dropping,
            )
        };
        let given = affixed(Node::Join(" ".into(), given_parts), &given_format);
        let family = affixed(family, &family_format);
        let separator = options.sort_separator.as_deref().unwrap_or(", ");
        Node::Join(
            separator.to_owned(),
            vec![family, given, self.literal(suffix)],
        )
    }
}

/// Two parts with a space between them unless the first ends in an elision.
fn spaced(parts: Vec<Node>, particle: &str) -> Node {
    let separator = if particle.ends_with(['’', '\'', '-', '–']) {
        ""
    } else {
        " "
    };
    Node::Join(separator.into(), parts)
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_follow_the_reference() {
        for (given, mark, expected) in [
            ("Jean-Paul Q.", ". ", "J.-P. Q."),
            ("Jean-Paul Q.", ".", "J.-P.Q."),
            ("jean-paul", ". ", "jean"),
            ("U.K. Mary", ". ", "U. K. M."),
            ("ibn Ty", ".", "ibn T."),
            ("Émile Ph.", ". ", "É. Ph."),
            ("John D’Arcy", ". ", "J. D."),
            ("J.-L. M.L. Ph. Ab.Cd. iv X", "", "J-LMLPhAbCd iv X"),
            ("JM", ".", "J.M."),
            ("van d’X", ". ", "van d’X."),
            ("3 x", ". ", "3. x."),
            ("王明 A", ". ", "王明 A."),
            ("小 明", ". ", "小. 明."),
            ("עמר בן", ". ", "ע. ב."),
        ] {
            assert_eq!(initials(given, mark, true, true), expected, "{given}");
        }
        assert_eq!(initials("Jean-Paul Q", ".", false, true), "J.P.Q.");
        assert_eq!(initials("U.K. Mary", ". ", true, false), "U. K. Mary");
    }
}
