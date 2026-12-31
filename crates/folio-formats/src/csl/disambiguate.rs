//! Telling apart references whose citations would look the same.
//!
//! Showing more names or more of the given names never makes citations alike
//! that differed before. So the first name that helps can be searched for
//! without rendering the citations again for every name before it.

use super::evaluate::Compared;
use super::processor::Processor;
use super::render_names::{GivenLevel, Identity};
use super::style::{GivenNameRule, Position};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;

/// Renderings kept for each use of a reference.
const MAX_RECENT: usize = 3;
/// Budget units for looking at one name or copying what is known about it.
const NAME_UNITS: u64 = 64;
/// Budget units for looking up how much of a given name is shown.
const LEVEL_UNITS: u64 = 512;

#[derive(Clone, Debug, Default)]
pub(super) struct Disambiguation {
    /// Names shown at least, whatever the et-al settings say.
    pub(super) shown_names: Option<usize>,
    /// People whose short names show more of the given name, wherever the
    /// citation names them.
    pub(super) given: HashMap<usize, GivenLevel>,
    /// Where the given names were added, while looking for the names that
    /// need them. Only there do they count when citations are compared then.
    pub(super) given_at: Option<HashMap<Place, GivenLevel>>,
    /// Whether that is only for the first name in the citation.
    pub(super) only_first: bool,
    pub(super) year_suffix: Option<usize>,
    pub(super) condition: bool,
    /// Differs between any two states that may render differently.
    revision: u64,
}

/// A list of names in a citation, and a name in that list.
pub(super) type Place = (usize, usize);

/// A cited reference in one of the positions it is cited in.
type Use = (usize, Position);

/// How a use of a reference looks without locators and affixes.
struct Rendering {
    revision: u64,
    compared: Compared,
    text: Rc<str>,
    people: Vec<Rc<Identity>>,
    /// Where in `people` each list of names starts.
    lists: Vec<usize>,
}

impl Rendering {
    fn place(&self, position: usize) -> Place {
        let list = self.lists.partition_point(|start| *start <= position);
        let start = list.checked_sub(1).map_or(0, |list| self.lists[list]);
        (list, position - start)
    }
}

/// What is known about references at some point, to return to it.
type States = Vec<(usize, Disambiguation)>;

/// A change that made at least one use unique.
struct Progress {
    states: States,
    left: Vec<Use>,
}

/// Given names to show for the names at one position.
struct Expansion {
    position: usize,
    levels: Vec<Added>,
    /// Whether every reference has a name that needs a given name, there or at
    /// a position before.
    covers_all: bool,
}

/// More of a given name for one name of a reference.
struct Added {
    entry: usize,
    /// Where the reference has the name, if it does at the same position.
    place: Option<Place>,
    person: usize,
    level: GivenLevel,
}

struct Disambiguator<'p, 'a> {
    processor: &'p mut Processor<'a>,
    recent: HashMap<Use, VecDeque<Rc<Rendering>>>,
    last_revision: u64,
    compared: Compared,
    /// Whether to expand names that "et al." stands for.
    whole_lists: bool,
}

impl Processor<'_> {
    /// Tell the references apart in all uses. Year suffixes follow the
    /// citations of the document and those that could come after them.
    pub(super) fn disambiguate(&mut self, uses: &[Use]) -> Result<(), String> {
        let budget = self.budget;
        let held = budget.held();
        let disambiguator = Disambiguator {
            processor: self,
            recent: HashMap::new(),
            last_revision: 0,
            compared: Compared::Text,
            whole_lists: false,
        };
        disambiguator.run(uses)?;
        budget.release(held, 0);
        budget.check()
    }
}

impl Disambiguator<'_, '_> {
    fn run(mut self, uses: &[Use]) -> Result<(), String> {
        let options = self.processor.style.citation_options.clone();
        let mut known = HashSet::new();
        let seen = uses
            .iter()
            .copied()
            .filter(|used| known.insert(*used))
            .collect::<Vec<_>>();
        if options.add_given_name && options.given_name_rule != GivenNameRule::ByCite {
            self.expand_all_names(options.given_name_rule, &seen)?;
        }
        let by_cite = options.add_given_name && options.given_name_rule == GivenNameRule::ByCite;
        if options.add_names || by_cite {
            for mut group in self.ambiguous(&seen)? {
                // Every group starts anew. Where groups overlap, the last one
                // counts, and what only an earlier one found is added to it.
                let before = self.states(&group);
                for (entry, _) in &before {
                    let state = self.change(*entry);
                    state.shown_names = None;
                    if by_cite {
                        state.given.clear();
                        state.given_at = None;
                    }
                }
                if options.add_names {
                    self.compared = Compared::Names;
                    self.count_distinct_names(&group)?;
                    self.compared = Compared::Text;
                }
                if by_cite {
                    self.whole_lists = true;
                    group = self.add_given_names(group)?;
                    self.whole_lists = false;
                    for (entry, _) in &before {
                        self.change(*entry).given_at = None;
                    }
                }
                if options.add_names && !group.is_empty() {
                    self.compared = Compared::Names;
                    self.add_names(group.clone())?;
                    self.compared = Compared::Text;
                }
                for (entry, before) in before {
                    let state = self.change(entry);
                    state.shown_names = state.shown_names.or(before.shown_names);
                    for (person, level) in before.given {
                        state.given.entry(person).or_insert(level);
                    }
                }
            }
            // The names that are shown may be enough, so given names come once
            // more after those of all groups have settled.
            if options.add_names && by_cite {
                for class in self.ambiguous(&seen)? {
                    self.add_given_names(class)?;
                }
            }
        }
        // From here on given names count wherever the citation shows them.
        for entry in seen.iter().map(|(entry, _)| *entry).collect::<HashSet<_>>() {
            self.change(entry).given_at = None;
        }
        if options.add_year_suffix {
            for entries in self.suffix_groups(&seen)? {
                for (index, entry) in entries.into_iter().enumerate() {
                    self.change(entry).year_suffix = Some(index);
                }
            }
        }
        for group in self.ambiguous(&seen)? {
            for (entry, _) in group {
                self.change(entry).condition = true;
            }
        }
        Ok(())
    }

    /// References that look the same, in the order that they get year suffixes:
    /// that of the bibliography, or else as they are cited. Where groups
    /// overlap, the last one counts.
    fn suffix_groups(&mut self, uses: &[Use]) -> Result<Vec<Vec<usize>>, String> {
        let mut groups = Vec::new();
        // These are in the order of their text.
        for group in self.classes(uses)? {
            let mut known = HashSet::new();
            let mut entries = group.iter().map(|(entry, _)| *entry).collect::<Vec<_>>();
            entries.retain(|entry| known.insert(*entry));
            entries.sort_by_key(|entry| self.processor.order[*entry]);
            if entries.len() < 2 {
                continue;
            }
            let id = self.processor.entries[entries[0]].item.id.clone();
            groups.push(((id, self.look_order(group[0])?), entries));
        }
        groups.sort_by(|(left, _), (right, _)| left.cmp(right));
        Ok(groups.into_iter().map(|(_, entries)| entries).collect())
    }

    fn state(&self, entry: usize) -> &Disambiguation {
        &self.processor.entries[entry].disambiguation
    }

    /// The state of a reference, to be changed.
    fn change(&mut self, entry: usize) -> &mut Disambiguation {
        self.last_revision += 1;
        let state = &mut self.processor.entries[entry].disambiguation;
        state.revision = self.last_revision;
        state
    }

    fn states(&self, uses: &[Use]) -> States {
        let mut known = HashSet::new();
        let entries = uses.iter().map(|(entry, _)| *entry);
        let states = entries
            .filter(|entry| known.insert(*entry))
            .map(|entry| (entry, self.state(entry).clone()))
            .collect::<States>();
        let given = states.iter().map(|(_, state)| 1 + state.given.len());
        self.processor.budget.spend_each(given.sum(), NAME_UNITS);
        states
    }

    fn restore(&mut self, states: States) {
        for (entry, state) in states {
            self.processor.entries[entry].disambiguation = state;
        }
    }

    fn rendering(&mut self, used: Use) -> Result<Rc<Rendering>, String> {
        let (entry, position) = used;
        let revision = self.state(entry).revision;
        let compared = self.compared;
        let recent = self.recent.entry(used).or_default();
        if let Some(known) = recent
            .iter()
            .find(|known| known.revision == revision && known.compared == compared)
        {
            return Ok(Rc::clone(known));
        }
        let (text, named) = self.processor.plain_citation(entry, position, compared)?;
        let rendering = Rc::new(Rendering {
            revision,
            compared,
            text: text.into(),
            people: named.people,
            lists: named.lists,
        });
        if recent.len() == MAX_RECENT {
            recent.pop_front();
        }
        recent.push_back(Rc::clone(&rendering));
        Ok(rendering)
    }

    /// Groups of uses that look the same but cite different references. Names
    /// come after other text, and the fewer the later. Among equals, the sorted
    /// ids decide the order.
    fn ambiguous(&mut self, uses: &[Use]) -> Result<Vec<Vec<Use>>, String> {
        let mut groups = Vec::new();
        for group in only_ambiguous(self.classes(uses)?) {
            let ids = group.iter().map(|(entry, _)| *entry);
            let ids = ids.map(|entry| self.processor.entries[entry].item.id.clone());
            let mut ids = ids.collect::<Vec<_>>();
            ids.sort_unstable();
            ids.dedup();
            groups.push(((self.look_order(group[0])?, ids), group));
        }
        groups.sort_by(|(left, _), (right, _)| left.cmp(right));
        Ok(groups.into_iter().map(|(_, group)| group).collect())
    }

    /// What the look of a citation says about the place of its group.
    fn look_order(&mut self, used: Use) -> Result<(bool, Option<Reverse<usize>>), String> {
        let look = self.rendering(used)?;
        let hidden = look.text.ends_with('\u{1}');
        let shown = hidden.then_some(Reverse(look.people.len()));
        Ok((!look.lists.is_empty(), shown))
    }

    /// Groups of uses that look the same, without those that show nothing.
    fn classes(&mut self, uses: &[Use]) -> Result<Vec<Vec<Use>>, String> {
        let mut classes: BTreeMap<Rc<str>, Vec<Use>> = BTreeMap::new();
        for used in uses {
            let rendering = self.rendering(*used)?;
            if !rendering.text.is_empty() {
                let class = classes.entry(Rc::clone(&rendering.text)).or_default();
                class.push(*used);
            }
        }
        Ok(classes.into_values().collect())
    }

    /// Show one more name at a time until the references can be told apart, as
    /// far as more names help at all.
    fn add_names(&mut self, group: Vec<Use>) -> Result<(), String> {
        let mut group = self.ambiguous(&group)?.concat();
        let most = group
            .iter()
            .map(|(entry, _)| self.most_names(*entry))
            .max()
            .unwrap_or(0);
        let mut shown = 1;
        while !group.is_empty() && shown <= most {
            let mut progress = self.try_names(&group, shown)?;
            if progress.is_none() {
                let helpful = earliest(shown + 1, most, |shown| {
                    Ok(self.try_names(&group, shown)?.is_some())
                })?;
                if let Some(helpful) = helpful {
                    shown = helpful;
                    progress = self.try_names(&group, shown)?;
                }
            }
            let Some(progress) = progress else {
                break;
            };
            self.restore(progress.states);
            group = progress.left;
            shown += 1;
        }
        Ok(())
    }

    /// Where the names already differ, although the citations look the same,
    /// remember how many names it takes. The bibliography shows as many.
    fn count_distinct_names(&mut self, group: &[Use]) -> Result<(), String> {
        let options = &self.processor.style.citation_options;
        let by_cite = options.add_given_name && options.given_name_rule == GivenNameRule::ByCite;
        let by_initials = options.add_given_name && options.given_name_rule.is_with_initials();
        let mut lists = Vec::with_capacity(group.len());
        for used in group {
            let mut rendering = self.rendering(*used)?;
            if rendering.lists.len() > 1 {
                // Several lists count as one, with the names that "et al."
                // stands for.
                rendering = self.whole_rendering(*used)?;
            }
            let state = self.state(used.0);
            // Each kind of number counts from zero, so it says which kind it is.
            let people = rendering.people.iter().enumerate().map(|(index, person)| {
                let covered = !state.only_first || rendering.lists.binary_search(&index).is_ok();
                if by_cite || (covered && state.given.contains_key(&person.id)) {
                    (0, person.id)
                } else if by_initials && covered {
                    (1, person.with_initials)
                } else {
                    (2, person.without_given)
                }
            });
            let people = people.collect::<Vec<_>>();
            lists.push((used.0, people));
        }
        // The lists that start with the same names, looking at one more at a
        // time.
        let mut classes = vec![(0, lists)];
        while let Some((shown, class)) = classes.pop() {
            let budget = self.processor.budget;
            if !budget.spend_each(class.len(), NAME_UNITS) {
                budget.check()?;
            }
            let mut split: BTreeMap<(u8, usize), Vec<_>> = BTreeMap::new();
            let count = class.len();
            let mut ended = Vec::new();
            for (entry, people) in class {
                if let Some(next) = people.get(shown).copied() {
                    split.entry(next).or_default().push((entry, people));
                } else {
                    ended.push(entry);
                }
            }
            if !split.is_empty() {
                for entry in ended {
                    self.change(entry).shown_names = Some(shown + 1);
                }
            }
            let differs = split
                .values()
                .next()
                .is_some_and(|class| class.len() < count);
            for class in split.into_values() {
                if differs {
                    for (entry, _) in &class {
                        self.change(*entry).shown_names = Some(shown + 1);
                    }
                }
                if class.iter().any(|(entry, _)| *entry != class[0].0) {
                    classes.push((shown + 1, class));
                }
            }
        }
        Ok(())
    }

    /// A use with all names of its lists.
    fn whole_rendering(&mut self, used: Use) -> Result<Rc<Rendering>, String> {
        let shown = self.change(used.0).shown_names.replace(usize::MAX);
        let rendering = self.rendering(used);
        self.change(used.0).shown_names = shown;
        rendering
    }

    /// What showing this many names would do for a group, or nothing when it
    /// would not make any citation unique.
    fn try_names(&mut self, group: &[Use], shown: usize) -> Result<Option<Progress>, String> {
        let named = self.count_named(group)?;
        let before = self.states(group);
        for (entry, _) in &before {
            self.change(*entry).shown_names = Some(shown);
        }
        if self.count_named(group)? == named {
            // The citations already showed that many names.
            self.restore(before);
            return Ok(None);
        }
        let left = self.ambiguous(group)?.concat();
        let progress = (left.len() < group.len()).then(|| Progress {
            states: self.states(group),
            left,
        });
        self.restore(before);
        Ok(progress)
    }

    fn count_named(&mut self, uses: &[Use]) -> Result<usize, String> {
        let mut count = 0;
        for used in uses {
            count += self.rendering(*used)?.people.len();
        }
        Ok(count)
    }

    fn most_names(&self, entry: usize) -> usize {
        let lists = self.processor.entries[entry].item.all_names();
        lists.map(<[_]>::len).max().unwrap_or(0)
    }

    /// Expand the names that the uses show, one position at a time, until some
    /// uses can be told apart. Returns those that still cannot.
    fn add_given_names(&mut self, class: Vec<Use>) -> Result<Vec<Use>, String> {
        // These hold as long as the class stays together.
        let expansions = self.expansions(&class)?;
        let Some(last) = expansions.len().checked_sub(1) else {
            return Ok(class);
        };
        // Names behind "et al." end the search as well, once every reference
        // has got a given name.
        let mut visible = 0;
        for used in &class {
            visible = visible.max(self.rendering(*used)?.people.len());
        }
        let ends = |step: &Expansion| step.position >= visible && step.covers_all;
        let hidden = expansions.iter().position(ends);
        let last = hidden.unwrap_or(last);
        let before = self.states(&class);
        let splits = |count: usize, disambiguator: &mut Self| {
            disambiguator.restore(before.clone());
            disambiguator.expand(&expansions[..=count]);
            Ok::<_, String>(disambiguator.classes(&class)?.len() != 1)
        };
        let mut end = 0;
        if !splits(0, self)? {
            end = earliest(1, last, |end| splits(end, self))?.unwrap_or(last);
            splits(end, self)?;
        }
        // A reference that has got no given name yet, such as one with a
        // literal name, keeps the search going although some can be told apart.
        let covered = expansions[..=last].iter().position(|step| step.covers_all);
        let covered = covered.unwrap_or(last);
        if self.whole_lists && covered > end {
            splits(covered, self)?;
        }
        Ok(self.ambiguous(&class)?.concat())
    }

    fn expand(&mut self, expansions: &[Expansion]) {
        let whole_lists = self.whole_lists;
        for added in expansions.iter().flat_map(|step| &step.levels) {
            let state = self.change(added.entry);
            state.given.insert(added.person, added.level);
            if whole_lists {
                let places = state.given_at.get_or_insert_default();
                if let Some(place) = added.place {
                    places.insert(place, added.level);
                }
            }
        }
    }

    /// The given names to show at each position, without the positions where
    /// that changes nothing.
    fn expansions(&mut self, group: &[Use]) -> Result<Vec<Expansion>, String> {
        let mut shown: Vec<(usize, Rc<Rendering>)> = Vec::with_capacity(group.len());
        if !self.whole_lists {
            for used in group {
                shown.push((used.0, self.rendering(*used)?));
            }
        } else {
            // Names that "et al." stands for show their given names in the
            // bibliography.
            let before = self.states(group);
            for (entry, _) in &before {
                self.change(*entry).shown_names = Some(usize::MAX);
            }
            for used in group {
                shown.push((used.0, self.rendering(*used)?));
            }
            self.restore(before);
        }
        let mut known = HashSet::new();
        shown.retain(|(entry, _)| known.insert(*entry));
        let budget = self.processor.budget;
        let most = shown.iter().map(|(_, rendering)| rendering.people.len());
        let most = most.max().unwrap_or(0);
        let mut expansions = Vec::new();
        let mut covered = HashSet::new();
        for position in 0..most {
            if !budget.spend_each(shown.len(), NAME_UNITS) {
                budget.check()?;
            }
            let people = shown
                .iter()
                .filter_map(|(_, rendering)| rendering.people.get(position));
            let people = people.collect::<Vec<_>>();
            if people.windows(2).all(|pair| pair[0].id == pair[1].id) {
                continue;
            }
            budget.spend_each(shown.len(), LEVEL_UNITS);
            let mut namesakes = Namesakes::default();
            for person in &people {
                namesakes.add(person);
            }
            let mut levels = Vec::new();
            // Pandoc leaves out the lists that end before this position, but
            // hands the names of the others to the references in their order.
            // Behind a short list, a reference gets a name of the next one,
            // which shows only where it names the same person.
            for ((entry, rendering), person) in shown.iter().zip(people) {
                let entry = *entry;
                let own = rendering.people.get(position);
                let place = own
                    .filter(|own| own.id == person.id)
                    .map(|_| rendering.place(position));
                let Some(level) = namesakes.level(person, true) else {
                    continue;
                };
                covered.insert(entry);
                budget.spend(LEVEL_UNITS);
                budget.check()?;
                let state = self.state(entry);
                let known = match (&place, &state.given_at) {
                    (Some(place), Some(known)) => known.get(place),
                    _ => state.given.get(&person.id),
                };
                if known != Some(&level) {
                    levels.push(Added {
                        entry,
                        place,
                        person: person.id,
                        level,
                    });
                }
            }
            if !levels.is_empty() {
                expansions.push(Expansion {
                    position,
                    levels,
                    covers_all: covered.len() == shown.len(),
                });
            }
        }
        Ok(expansions)
    }

    /// Give every name that several people share its given name, throughout
    /// the document and its bibliography.
    fn expand_all_names(&mut self, rule: GivenNameRule, uses: &[Use]) -> Result<(), String> {
        let primary = matches!(
            rule,
            GivenNameRule::PrimaryName | GivenNameRule::PrimaryNameWithInitials
        );
        let full = matches!(rule, GivenNameRule::AllNames | GivenNameRule::PrimaryName);
        let mut known = HashSet::new();
        let mut cited = Vec::new();
        for used in uses {
            // Names that "et al." stands for count as well.
            let rendering = self.whole_rendering(*used)?;
            let people = rendering.people.iter().enumerate();
            let people = people
                .filter(|(index, _)| !primary || rendering.lists.binary_search(index).is_ok())
                // Without a family name there is no short name to add to.
                .filter(|(_, person)| person.has_family)
                .map(|(_, person)| person);
            cited.extend(people.filter(|person| known.insert(person.id)).cloned());
        }
        let mut namesakes = Namesakes::default();
        for person in &cited {
            namesakes.add(person);
        }
        let budget = self.processor.budget;
        let levels = cited
            .iter()
            .filter_map(|person| Some((person.id, namesakes.level(person, full)?)))
            .collect::<HashMap<_, _>>();
        for entry in 0..self.processor.entries.len() {
            let people = self.processor.entries[entry].identities.values().flatten();
            let given = people
                .filter_map(|person| Some((person.id, *levels.get(&person.id)?)))
                .collect::<HashMap<_, _>>();
            budget.spend_each(1 + given.len(), LEVEL_UNITS);
            budget.check()?;
            let state = self.change(entry);
            state.given = given;
            state.only_first = primary;
        }
        Ok(())
    }
}

/// People by the family name that they share, with its particle. A literal
/// name is not a family name, even when it looks like one.
#[derive(Default)]
struct Namesakes<'p> {
    by_short: HashMap<usize, SharedName<'p>>,
}

struct SharedName<'p> {
    first: &'p Identity,
    several: bool,
    /// Who has these initials, or nothing when several people do.
    initials: HashMap<&'p str, Option<usize>>,
}

impl<'p> Namesakes<'p> {
    fn add(&mut self, person: &'p Identity) {
        if person.is_literal {
            return;
        }
        let id = person.id;
        let shared = self
            .by_short
            .entry(person.short)
            .or_insert_with(|| SharedName {
                first: person,
                several: false,
                initials: HashMap::new(),
            });
        shared.several |= shared.first.id != id;
        if person.given.is_none() {
            return;
        }
        let owner = shared.initials.entry(&person.initials).or_insert(Some(id));
        if *owner != Some(id) {
            *owner = None;
        }
    }

    /// How much of a given name separates a person from the others.
    fn level(&self, person: &Identity, full: bool) -> Option<GivenLevel> {
        if person.is_literal {
            return None;
        }
        let shared = self.by_short.get(&person.short)?;
        if !shared.several {
            return None;
        }
        // Without a given name there are no initials that others could share,
        // so the other parts of the name always show.
        let Some(given) = person.given.as_deref() else {
            return Some(GivenLevel::Initials);
        };
        let owner = shared.initials.get(person.initials.as_str());
        let letters = |text: &str| {
            let kept = text.chars().filter(|c| *c != '.' && !c.is_whitespace());
            kept.collect::<String>()
        };
        let is_initials = letters(given) == letters(&person.initials);
        if owner == Some(&Some(person.id)) {
            Some(GivenLevel::Initials)
        } else if !full {
            // Initials that several people have do not help.
            None
        } else if is_initials {
            Some(GivenLevel::Initials)
        } else {
            Some(GivenLevel::Full)
        }
    }
}

fn only_ambiguous(mut classes: Vec<Vec<Use>>) -> Vec<Vec<Use>> {
    classes.retain(|class| class.iter().any(|(entry, _)| *entry != class[0].0));
    classes
}

/// The smallest number that passes a test, given that every larger number then
/// does too. The first few numbers are the likely ones.
fn earliest(
    first: usize,
    last: usize,
    mut test: impl FnMut(usize) -> Result<bool, String>,
) -> Result<Option<usize>, String> {
    if first > last || !test(last)? {
        return Ok(None);
    }
    let mut best = last;
    let mut low = first;
    let mut stride = 0;
    while low < best {
        let middle = low + (best - low) / 2;
        let probe = middle.min(low.saturating_add(stride));
        if test(probe)? {
            best = probe;
            stride = usize::MAX;
        } else {
            low = probe + 1;
            stride = stride.saturating_mul(2).saturating_add(1);
        }
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::earliest;

    #[test]
    fn the_earliest_match_takes_few_tries() {
        for last in [0, 1, 2, 7, 1000] {
            for wanted in 0..=last + 1 {
                let mut tries = 0;
                let found = earliest(0, last, |number| {
                    tries += 1;
                    Ok(number >= wanted)
                });
                let expected = (wanted <= last).then_some(wanted);
                assert_eq!(found, Ok(expected), "{wanted} of {last}");
                assert!(tries <= 22, "{tries} tries for {wanted} of {last}");
            }
        }
    }
}
