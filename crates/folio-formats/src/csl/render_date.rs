//! The `cs:date` element.

use super::evaluate::{Evaluator, Mode};
use super::item::Date;
use super::output::{Node, Tag};
use super::style::{DateElement, DatePart, DatePartName, Format, ShownParts, TermForm};
use std::rc::Rc;

/// Budget units for a part of a date, apart from its text.
const PART: u64 = 1000;

impl Evaluator<'_> {
    pub(super) fn date(&mut self, element: &DateElement, format: &Format) -> Node {
        if self.substituted.contains(&element.variable) {
            return Node::Empty;
        }
        let Some(date) = self.entry.item.date(&element.variable) else {
            return Node::Empty;
        };
        if self.mode == Mode::Sort && self.sorts_macro && date.literal.is_some() {
            let original_mode = self.mode;
            let original_explicit_year_suffix = self.explicit_year_suffix;
            self.mode = Mode::Bibliography;
            self.explicit_year_suffix = true;
            let node = self.date(element, format);
            self.mode = original_mode;
            self.explicit_year_suffix = original_explicit_year_suffix;
            return node;
        }
        let localized = element.localized.and_then(|form| self.locales.date(form));
        if !localized.is_none_or(|localized| self.budget.copy(localized.text)) {
            return Node::Empty;
        }
        let (localized, parts) = self.date_parts(element);
        // A range looks at every part a few times.
        if !self.budget.hold(parts.len() as u64 * PART) {
            return Node::Empty;
        }
        if self.mode == Mode::Sort {
            let has = |name: DatePartName| parts.iter().any(|part| part.name == name);
            let names = [DatePartName::Year, DatePartName::Month, DatePartName::Day];
            let affixes = Format {
                prefix: format.prefix.clone(),
                suffix: format.suffix.clone(),
                ..Format::default()
            };
            let digits = self.text(&super::sort::sortable_shown_date(date, names.map(has)));
            return self.styled(digits, &affixes);
        }
        if self.substituting {
            self.substituted.insert(element.variable.clone());
        }
        let year = parts
            .iter()
            .position(|part| part.name == DatePartName::Year);
        let shown = |node: Node| if node.is_empty() { Node::Blank } else { node };
        let node = match (date.parts.as_slice(), &date.literal) {
            // The whole text stands for the year.
            (_, Some(_)) if !parts.is_empty() && year.is_none() => return Node::Empty,
            (_, Some(literal)) if !literal.is_empty() => self.text(literal),
            ([], _) => return Node::Empty,
            (parts, _) if parts.iter().all(Vec::is_empty) => return Node::Empty,
            ([only], _) => {
                let node = shown(self.single(only, date, &parts, &localized.delimiter));
                self.with_year_suffix(node, &element.variable)
            }
            ([start, end, ..], _) => {
                let node = shown(self.range(start, end, date, &parts, &localized.delimiter));
                self.with_year_suffix(node, &element.variable)
            }
        };
        let mut outer = format.clone();
        if element.localized.is_some() {
            outer.prefix = format!("{}{}", outer.prefix, localized.prefix);
            outer.suffix = format!("{}{}", localized.suffix, outer.suffix);
        }
        let node = self.styled(node, &outer);
        if date.literal.is_some() || self.mode != Mode::Citation {
            return node;
        }
        Node::Date(Rc::new(date.clone()), Box::new(node))
    }

    /// The parts to show and the formatting of the localized date.
    fn date_parts(&self, element: &DateElement) -> (Format, Vec<DatePart>) {
        let Some(form) = element.localized else {
            let format = Format {
                delimiter: element.delimiter.clone(),
                ..Format::default()
            };
            return (format, element.parts.clone());
        };
        let Some(localized) = self.locales.date(form) else {
            return (Format::default(), Vec::new());
        };
        let parts = localized
            .parts
            .iter()
            .filter(|part| match element.shown {
                ShownParts::YearMonthDay => true,
                ShownParts::YearMonth => part.name != DatePartName::Day,
                ShownParts::Year => part.name == DatePartName::Year,
            })
            .map(|part| {
                let Some(own) = element.parts.iter().find(|own| own.name == part.name) else {
                    return part.clone();
                };
                let mut part = part.clone();
                // Without a form of its own the part has the usual one, not that
                // of the locale.
                part.form.clone_from(&own.form);
                part.range_delimiter.clone_from(&own.range_delimiter);
                let format = &mut part.format;
                format.italic = own.format.italic.or(format.italic);
                format.bold = own.format.bold.or(format.bold);
                format.small_caps = own.format.small_caps.or(format.small_caps);
                format.underline = own.format.underline.or(format.underline);
                format.vertical = own.format.vertical.or(format.vertical);
                format.text_case = own.format.text_case.or(format.text_case);
                format.quotes |= own.format.quotes;
                format.strip_periods |= own.format.strip_periods;
                // The affixes of the locale go first.
                if format.prefix.is_empty() {
                    format.prefix.clone_from(&own.format.prefix);
                }
                if format.suffix.is_empty() {
                    format.suffix.clone_from(&own.format.suffix);
                }
                part
            })
            .collect();
        (localized.format.clone(), parts)
    }

    fn single(&self, value: &[i64], date: &Date, parts: &[DatePart], delimiter: &str) -> Node {
        let nodes = parts
            .iter()
            .map(|part| self.date_part(value, date, part, true, true))
            .collect();
        Node::Join(delimiter.to_owned(), nodes)
    }

    fn with_year_suffix(&mut self, node: Node, variable: &str) -> Node {
        if self.explicit_year_suffix && variable == "issued" {
            return node.tagged(Tag::Year);
        }
        if self.year_suffix_done || self.mode == Mode::Sort || variable != "issued" {
            return node;
        }
        let suffix = self.year_suffix();
        if suffix.is_empty() {
            return node.tagged(Tag::Year);
        }
        self.year_suffix_done = true;
        // The suffix is one more part behind the whole date.
        match node {
            Node::Join(delimiter, nodes) => Node::Join(
                delimiter.clone(),
                vec![Node::Join(delimiter, nodes).tagged(Tag::Year), suffix],
            ),
            node => Node::Join(String::new(), vec![node.tagged(Tag::Year), suffix]),
        }
    }

    fn range(
        &self,
        start: &[i64],
        end: &[i64],
        date: &Date,
        parts: &[DatePart],
        delimiter: &str,
    ) -> Node {
        let value = |date: &[i64], name: DatePartName| {
            let index = match name {
                DatePartName::Year => 0,
                DatePartName::Month => 1,
                DatePartName::Day => 2,
            };
            date.get(index).copied().filter(|value| *value != 0)
        };
        if end.is_empty() || end.iter().all(|part| *part == 0) {
            // An open range.
            let start = self.single(start, date, parts, delimiter);
            if start.is_empty() {
                return Node::Empty;
            }
            // An end that is there but says nothing leaves the range open.
            let dash = if end.is_empty() {
                Node::Empty
            } else {
                Node::text("–")
            };
            return Node::Join(String::new(), vec![start, dash]);
        }
        let shown = |value: &[i64], part: &DatePart| {
            !self.date_part(value, date, part, true, true).is_empty()
        };
        // Parts that both dates share. The last one gives up its suffix.
        let shared = |parts: &[DatePart]| {
            let last = parts.iter().rposition(|part| shown(end, part));
            parts
                .iter()
                .enumerate()
                .map(|(index, part)| self.date_part(end, date, part, true, last != Some(index)))
                .collect::<Vec<_>>()
        };
        // The largest part that differs decides what is repeated.
        let differing = [DatePartName::Year, DatePartName::Month, DatePartName::Day]
            .into_iter()
            .filter(|name| parts.iter().any(|part| part.name == *name))
            .find(|name| value(start, *name) != value(end, *name));
        let Some(differing) = differing else {
            return Node::Join(delimiter.to_owned(), shared(parts));
        };
        let repeated = |part: &DatePart| match differing {
            DatePartName::Year => true,
            DatePartName::Month => part.name != DatePartName::Year,
            DatePartName::Day => part.name == DatePartName::Day,
        };
        let Some(first) = parts.iter().position(repeated) else {
            return self.single(start, date, parts, delimiter);
        };
        let last = parts.iter().rposition(repeated).unwrap_or(first);
        let dash = parts
            .iter()
            .find(|part| part.name == differing)
            .and_then(|part| part.range_delimiter.clone())
            .unwrap_or_else(|| "–".to_owned());
        let varying = &parts[first..=last];
        let nodes = |value: &[i64], opens: bool, closes: bool| {
            let first = varying.iter().position(|part| shown(value, part));
            let last = varying.iter().rposition(|part| shown(value, part));
            let nodes = varying.iter().enumerate().map(|(index, part)| {
                let prefix = opens || first != Some(index);
                let suffix = closes || last != Some(index);
                self.date_part(value, date, part, prefix, suffix)
            });
            Node::Join(delimiter.to_owned(), nodes.collect())
        };
        // At the end of the date only a single part keeps its suffix.
        let single = varying.iter().filter(|part| shown(end, part)).count() == 1;
        let followed = parts[last + 1..].iter().any(|part| shown(end, part));
        let from = nodes(start, true, false);
        let to = nodes(end, false, followed || (single && !from.is_empty()));
        let middle = Node::Join(dash, vec![from, to]);
        let mut all = parts[..first]
            .iter()
            .map(|part| self.date_part(start, date, part, true, true))
            .collect::<Vec<_>>();
        all.push(middle);
        all.extend(shared(&parts[last + 1..]));
        Node::Join(delimiter.to_owned(), all)
    }

    fn date_part(
        &self,
        value: &[i64],
        date: &Date,
        part: &DatePart,
        prefix: bool,
        suffix: bool,
    ) -> Node {
        let mut format = part.format.clone();
        if !prefix {
            format.prefix.clear();
        }
        if !suffix {
            format.suffix.clear();
        }
        let get = |index: usize| value.get(index).copied().filter(|value| *value != 0);
        let text = match part.name {
            DatePartName::Year => {
                let Some(year) = get(0) else {
                    return Node::Empty;
                };
                self.year(year)
            }
            DatePartName::Month => {
                let season = date.season.filter(|_| value.len() < 2);
                match (get(1), season) {
                    (Some(month), _) => self.month(month, &part.form),
                    (None, Some(season)) => self.month(season + 12, &part.form),
                    (None, None) => return Node::Empty,
                }
            }
            DatePartName::Day => {
                let Some(day) = get(2) else {
                    return Node::Empty;
                };
                self.day(day, &part.form)
            }
        };
        self.styled(self.text(&text), &format)
    }

    fn year(&self, year: i64) -> String {
        if year < 0 {
            format!("{}{}", year.unsigned_abs(), self.term("bc", TermForm::Long))
        } else if year < 1000 {
            format!("{year}{}", self.term("ad", TermForm::Long))
        } else {
            year.to_string()
        }
    }

    fn month(&self, month: i64, form: &str) -> String {
        match form {
            "numeric" => month.to_string(),
            "numeric-leading-zeros" => format!("{month:02}"),
            _ => {
                let name = match month {
                    1..=12 => format!("month-{month:02}"),
                    13..=16 => format!("season-{:02}", month - 12),
                    21..=24 => format!("season-{:02}", month - 20),
                    _ => return month.to_string(),
                };
                let form = if form == "short" {
                    TermForm::Short
                } else {
                    TermForm::Long
                };
                self.term(&name, form).to_owned()
            }
        }
    }

    fn day(&self, day: i64, form: &str) -> String {
        match form {
            "numeric-leading-zeros" => format!("{day:02}"),
            "ordinal" if day == 1 || !self.locales.limit_ordinals_to_day_one() => {
                // Pandoc ignores the gender of the month.
                format!("{day}{}", self.locales.ordinal_suffix(day, None))
            }
            _ => day.to_string(),
        }
    }
}
