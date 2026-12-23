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
    /// People whose short names show more of the given name, with how often
    /// the citation named them before.
    pub(super) given: HashMap<(String, usize), GivenLevel>,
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
        let by_cite = options.add_given_name && options.given_name_rule == GivenNameRule::ByCite;
        if options.add_names || by_cite {
            for mut group in self.ambiguous(&seen, &mut renderings)? {
                if by_cite {
                    group = self.add_given_names(group, &mut renderings)?;
                }
                if options.add_names && !group.is_empty() {
                    self.names_only = true;
                    let added = self.add_names(group.clone(), by_cite, &mut renderings);
                    self.names_only = false;
                    added?;
                    if by_cite {
                        for class in self.ambiguous(&group, &mut renderings)? {
                            self.add_given_names(class, &mut renderings)?;
                        }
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

    /// Show one more name at a time until the references can be told apart, as
    /// far as more names help at all.
    fn add_names(
        &mut self,
        mut group: Vec<Use>,
        given_names: bool,
        renderings: &mut usize,
    ) -> Result<(), String> {
        let most = group
            .iter()
            .map(|(entry, _)| self.most_names(*entry))
            .max()
            .unwrap_or(0)
            .min(MAX_ADDED_NAMES);
        let mut classes = self.classes(&group, renderings)?.len();
        for shown in 1..=most {
            let before = group
                .iter()
                .map(|(entry, _)| (*entry, self.entries[*entry].disambiguation.clone()))
                .collect::<Vec<_>>();
            for (entry, _) in &group {
                self.entries[*entry].disambiguation.shown_names = Some(shown);
            }
            let mut left = Vec::new();
            for class in self.ambiguous(&group, renderings)? {
                left.extend(if given_names {
                    self.try_given_names(class, renderings)?
                } else {
                    class
                });
            }
            let split = self.classes(&group, renderings)?.len();
            if split <= classes && left.len() == group.len() {
                for (entry, disambiguation) in before {
                    self.entries[entry].disambiguation = disambiguation;
                }
                continue;
            }
            group = left;
            if group.is_empty() {
                break;
            }
            classes = self.classes(&group, renderings)?.len();
        }
        Ok(())
    }

    /// Expand given names, but keep them only when that settles every use.
    /// Returns the uses that still need more names.
    fn try_given_names(
        &mut self,
        class: Vec<Use>,
        renderings: &mut usize,
    ) -> Result<Vec<Use>, String> {
        let before = class
            .iter()
            .map(|(entry, _)| (*entry, self.entries[*entry].disambiguation.given.clone()))
            .collect::<Vec<_>>();
        let left = self.add_given_names(class, renderings)?;
        if !left.is_empty() {
            for (entry, given) in before {
                self.entries[entry].disambiguation.given = given;
            }
        }
        Ok(left)
    }

    fn most_names(&self, entry: usize) -> usize {
        let lists = self.entries[entry].item.all_names();
        lists.map(<[_]>::len).max().unwrap_or(0)
    }

    /// Expand the names that the uses show, one position at a time, until they
    /// can be told apart. Returns the uses that still cannot.
    fn add_given_names(
        &mut self,
        mut group: Vec<Use>,
        renderings: &mut usize,
    ) -> Result<Vec<Use>, String> {
        let mut position = 0;
        while !group.is_empty() {
            let mut shown = Vec::with_capacity(group.len());
            for (entry, cited) in &group {
                shown.push((*entry, self.people(*entry, *cited)?));
            }
            if shown.iter().all(|(_, people)| people.len() <= position) {
                break;
            }
            let people = shown
                .iter()
                .filter_map(|(_, people)| people.get(position).cloned())
                .collect::<Vec<_>>();
            for (entry, own) in &shown {
                if let Some(person) = own.get(position)
                    && let Some(level) = level(person, &people, true)
                {
                    // The same person may already have been named.
                    let key = name_key(&person.name);
                    let given = &mut self.entries[*entry].disambiguation.given;
                    for repeated in 0..=person.repeated {
                        given.insert((key.clone(), repeated), level);
                    }
                }
            }
            group = self
                .ambiguous(&group, renderings)?
                .into_iter()
                .flatten()
                .collect();
            position += 1;
        }
        Ok(group)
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
                        .insert((name_key(&person.name), person.repeated), level);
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
