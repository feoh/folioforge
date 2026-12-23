//! Telling apart references whose citations would look the same.

use super::processor::Processor;
use super::render_names::{GivenLevel, Person, name_key, short_key};
use super::style::{GivenNameRule, Position};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Most renderings that one document spends on disambiguation.
const MAX_RENDERINGS: usize = 200_000;
/// Most names that are added to a citation to make it unique.
const MAX_ADDED_NAMES: usize = 100;

#[derive(Clone, Debug, Default)]
pub(super) struct Disambiguation {
    /// Names shown at least, whatever the et-al settings say.
    pub(super) shown_names: Option<usize>,
    /// People whose short names show more of the given name.
    pub(super) given: HashMap<String, GivenLevel>,
    pub(super) year_suffix: Option<usize>,
    pub(super) condition: bool,
}

/// A cited reference in one of the positions it is cited in.
type Use = (usize, Position);

impl Processor<'_> {
    pub(super) fn disambiguate(&mut self, uses: &[Use]) -> Result<(), String> {
        let options = self.style.citation_options.clone();
        let mut renderings = 0;
        let mut seen: Vec<Use> = Vec::new();
        let mut known = BTreeSet::new();
        for (entry, position) in uses {
            if known.insert((*entry, *position as u8)) {
                seen.push((*entry, *position));
            }
        }
        if options.add_given_name && options.given_name_rule != GivenNameRule::ByCite {
            self.expand_all_names(options.given_name_rule, &seen)?;
        }
        if options.add_names || options.add_given_name {
            for group in self.ambiguous(&seen, &mut renderings)? {
                if options.add_names {
                    self.add_names(&group, &mut renderings)?;
                }
                if options.add_given_name && options.given_name_rule == GivenNameRule::ByCite {
                    let classes = self.classes(&group, &mut renderings)?;
                    for class in classes.into_values().filter(|class| is_ambiguous(class)) {
                        self.expand_names(&class, &group)?;
                    }
                }
            }
        }
        if options.add_year_suffix {
            for group in self.ambiguous(&seen, &mut renderings)? {
                let mut entries = group.iter().map(|(entry, _)| *entry).collect::<Vec<_>>();
                entries.sort_unstable_by_key(|entry| self.order[*entry]);
                entries.dedup();
                if entries
                    .iter()
                    .any(|entry| self.entries[*entry].disambiguation.year_suffix.is_some())
                {
                    continue;
                }
                for (index, entry) in entries.into_iter().enumerate() {
                    self.entries[entry].disambiguation.year_suffix = Some(index);
                }
            }
        }
        for group in self.ambiguous(&seen, &mut renderings)? {
            for (entry, _) in group {
                self.entries[entry].disambiguation.condition = true;
            }
        }
        Ok(())
    }

    /// Groups of uses that look the same but cite different references.
    fn ambiguous(&self, uses: &[Use], renderings: &mut usize) -> Result<Vec<Vec<Use>>, String> {
        let mut classes = self
            .classes(uses, renderings)?
            .into_values()
            .filter(|class| is_ambiguous(class))
            .collect::<Vec<_>>();
        classes.sort_by_key(|class| class[0].0);
        Ok(classes)
    }

    fn classes(
        &self,
        uses: &[Use],
        renderings: &mut usize,
    ) -> Result<BTreeMap<String, Vec<Use>>, String> {
        let mut classes: BTreeMap<String, Vec<Use>> = BTreeMap::new();
        for (entry, position) in uses {
            *renderings += 1;
            let text = if *renderings > MAX_RENDERINGS {
                format!("{entry}")
            } else {
                self.plain_citation(*entry, *position)?
            };
            if text.is_empty() {
                continue;
            }
            classes.entry(text).or_default().push((*entry, *position));
        }
        Ok(classes)
    }

    /// Show as many names as it takes to tell the references apart, as far as
    /// more names help at all.
    fn add_names(&mut self, group: &[Use], renderings: &mut usize) -> Result<(), String> {
        let most = group
            .iter()
            .map(|(entry, _)| self.most_names(*entry))
            .max()
            .unwrap_or(0)
            .min(MAX_ADDED_NAMES);
        let mut remaining = group.to_vec();
        let mut classes = 1;
        for shown in 1..=most {
            let before = remaining
                .iter()
                .map(|(entry, _)| self.entries[*entry].disambiguation.shown_names)
                .collect::<Vec<_>>();
            for (entry, _) in &remaining {
                self.entries[*entry].disambiguation.shown_names = Some(shown);
            }
            let split = self.classes(&remaining, renderings)?;
            if split.len() <= classes {
                for ((entry, _), before) in remaining.iter().zip(before) {
                    self.entries[*entry].disambiguation.shown_names = before;
                }
                continue;
            }
            remaining = split
                .into_values()
                .filter(|class| is_ambiguous(class))
                .flatten()
                .collect();
            if remaining.is_empty() {
                break;
            }
            classes = self.classes(&remaining, renderings)?.len();
        }
        Ok(())
    }

    fn most_names(&self, entry: usize) -> usize {
        let lists = self.entries[entry].item.all_names();
        lists.map(<[_]>::len).max().unwrap_or(0)
    }

    /// Add given names to the names of these uses that other references in
    /// the group share.
    fn expand_names(&mut self, class: &[Use], group: &[Use]) -> Result<(), String> {
        let mut people = Vec::new();
        for (entry, position) in group {
            people.extend(self.people(*entry, *position)?);
        }
        for (entry, position) in class {
            for person in self.people(*entry, *position)? {
                if let Some(level) = level(&person, &people, true) {
                    self.entries[*entry]
                        .disambiguation
                        .given
                        .insert(name_key(&person.name), level);
                }
            }
        }
        Ok(())
    }

    /// Give every name that several people share its given name, throughout
    /// the document.
    fn expand_all_names(&mut self, rule: GivenNameRule, uses: &[Use]) -> Result<(), String> {
        let primary = matches!(
            rule,
            GivenNameRule::PrimaryName | GivenNameRule::PrimaryNameWithInitials
        );
        let full = matches!(rule, GivenNameRule::AllNames | GivenNameRule::PrimaryName);
        let mut shown = Vec::new();
        let mut by_short: HashMap<String, Vec<Person>> = HashMap::new();
        for (entry, position) in uses {
            let mut people = self.people(*entry, *position)?;
            if primary {
                people.truncate(1);
            }
            for person in &people {
                let known = by_short.entry(short_key(&person.name)).or_default();
                let key = name_key(&person.name);
                if known.iter().all(|other| name_key(&other.name) != key) {
                    known.push(person.clone());
                }
            }
            shown.push((*entry, people));
        }
        for (entry, people) in shown {
            for person in people {
                let others = by_short
                    .get(&short_key(&person.name))
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if let Some(level) = level(&person, others, full) {
                    self.entries[entry]
                        .disambiguation
                        .given
                        .insert(name_key(&person.name), level);
                }
            }
        }
        Ok(())
    }
}

/// How much of a given name separates a person from the others.
fn level(person: &Person, others: &[Person], full: bool) -> Option<GivenLevel> {
    let short = short_key(&person.name);
    let key = name_key(&person.name);
    let mut rivals = others
        .iter()
        .filter(|other| short_key(&other.name) == short && name_key(&other.name) != key)
        .peekable();
    if rivals.peek().is_none() || person.name.given.is_none() {
        return None;
    }
    if rivals
        .clone()
        .all(|rival| rival.name.given == person.name.given)
    {
        return None;
    }
    if person.initials.is_some() && (!full || rivals.all(|rival| rival.initials != person.initials))
    {
        return Some(GivenLevel::Initials);
    }
    Some(GivenLevel::Full)
}

fn is_ambiguous(class: &[Use]) -> bool {
    class.iter().any(|(entry, _)| *entry != class[0].0)
}
