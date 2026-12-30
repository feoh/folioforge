//! `natbib` and `biblatex` citation commands.
use super::builder::{Inlines, string};
use super::parser::{Parsed, Parser};
use super::tokens::Kind;
use folio_core::model::{Block, Citation, CitationMode, Inline, MetaValue};

struct Command {
    mode: CitationMode,
    /// Takes several keys, each with its own options.
    multiple: bool,
    note: bool,
    /// A star is part of the command; on most it hides the author's name.
    starred: bool,
}

fn command(name: &str) -> Option<Command> {
    use CitationMode::{AuthorInText, NormalCitation, SuppressAuthor};
    let mode = match name {
        "cite" | "Cite" | "citep" | "citealp" | "parencite" | "Parencite" | "autocite"
        | "Autocite" | "smartcite" | "Smartcite" | "supercite" | "cites" | "Cites"
        | "parencites" | "Parencites" | "autocites" | "Autocites" | "supercites" | "footcite"
        | "Footcite" | "footcitetext" | "footcites" | "Footcites" | "footcitetexts" => {
            NormalCitation
        }
        "citet" | "citealt" | "citeauthor" | "textcite" | "Textcite" | "textcites"
        | "Textcites" => AuthorInText,
        "citeyear" | "citeyearpar" => SuppressAuthor,
        _ => return None,
    };
    Some(Command {
        mode,
        multiple: name.ends_with('s'),
        note: name.starts_with("foot") || name.starts_with("Foot"),
        starred: matches!(
            name,
            "cite"
                | "Cite"
                | "citep"
                | "citet"
                | "citealt"
                | "citealp"
                | "parencite"
                | "Parencite"
                | "autocite"
                | "Autocite"
                | "smartcite"
                | "Smartcite"
                | "footcite"
                | "Footcite"
        ),
    })
}

pub(super) fn is_citation(name: &str) -> bool {
    matches!(name, "nocite" | "citetext") || command(name).is_some()
}

impl Parser<'_> {
    /// A citation at the front of the input, if `name` is a citation command.
    pub(super) fn citation(&mut self, name: &str) -> Parsed<Option<Inline>> {
        let command = match name {
            "nocite" => return self.nocite(),
            "citetext" => return self.cite_text(),
            _ => match command(name) {
                Some(command) => command,
                None => return Ok(None),
            },
        };
        self.next_raw()?;
        let starred = self.accept('*')? && command.starred;
        let mode = if starred
            && command.mode == CitationMode::NormalCitation
            && !name.starts_with("citea")
            && name != "citep"
        {
            CitationMode::SuppressAuthor
        } else {
            command.mode
        };
        let (citations, arguments) = self.recorded(|parser| {
            if !command.multiple {
                return parser.cite_group(mode);
            }
            let before = parser.parenthesized()?;
            let after = if before.is_some() {
                parser.parenthesized()?
            } else {
                None
            };
            // A single list belongs after the keys.
            let (before, after) = match (before, after) {
                (Some(text), None) => (None, Some(text)),
                both => both,
            };
            let mut citations = parser.cite_group(mode)?;
            while let Some(more) =
                parser.attempt(|parser| parser.cite_group(CitationMode::NormalCitation))?
            {
                citations.extend(more);
            }
            if let (Some(before), Some(first)) = (before, citations.first_mut()) {
                let mut prefix = Inlines(before);
                if !first.prefix.is_empty() {
                    prefix.push(Inline::Space);
                }
                prefix.append(std::mem::take(&mut first.prefix));
                first.prefix = prefix.0;
            }
            if let (Some(after), Some(last)) = (after, citations.last_mut()) {
                let mut suffix = Inlines(std::mem::take(&mut last.suffix));
                suffix.text(",");
                suffix.push(Inline::Space);
                suffix.append(after);
                last.suffix = suffix.0;
            }
            Ok(citations)
        })?;
        let star = if starred { "*" } else { "" };
        let source = format!("\\{name}{star}{arguments}");
        let cited = Inline::Cite(
            citations,
            vec![Inline::RawInline("latex".to_owned(), source)],
        );
        Ok(Some(if command.note {
            Inline::Note(vec![Block::Para(vec![cited, string(".")])])
        } else {
            cited
        }))
    }

    /// `(text)` with balanced parentheses.
    fn parenthesized(&mut self) -> Parsed<Option<Vec<Inline>>> {
        self.attempt(|parser| {
            parser.expect('(')?;
            let text = parser.verbatim_until(Some('('), ')', true)?;
            let tokens = parser.synthesize(&text);
            parser.inlines_of(tokens)
        })
    }

    /// The keys of a citation as written. `\bgroup` and `\egroup` can stand for
    /// the braces around them.
    fn citation_keys(&mut self) -> Parsed<String> {
        self.skip_spaces()?;
        let marked = self.peek_mark("bgroup")?;
        self.open_group()?;
        let mut depth = 0usize;
        let mut keys = String::new();
        loop {
            if depth == 0 && (self.peek_is('}')? || self.peek_mark("egroup")?) {
                self.close_group()?;
                return Ok(keys);
            }
            let Some(token) = self.next()? else {
                return self.unexpected();
            };
            if marked && token.kind == Kind::Control {
                // Then it is no key but text.
                return self.unexpected();
            }
            if token.is(&self.text, '{') {
                depth += 1;
            } else if token.is(&self.text, '}') {
                depth -= 1;
            }
            keys.push_str(token.text(&self.text));
        }
    }

    /// `[prefix][suffix]{key,key}`; one option alone is the suffix.
    pub(super) fn cite_group(&mut self, mode: CitationMode) -> Parsed<Vec<Citation>> {
        let first = self.option()?;
        let second = if first.is_some() {
            self.option()?
        } else {
            None
        };
        let (prefix, suffix) = match (first, second) {
            (Some(prefix), Some(suffix)) => (prefix, suffix),
            (Some(suffix), None) => (Vec::new(), suffix),
            _ => (Vec::new(), Vec::new()),
        };
        let keys = self.citation_keys()?;
        let mut citations: Vec<Citation> = keys
            .split(',')
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .enumerate()
            .map(|(index, key)| Citation {
                id: key.split_whitespace().collect::<Vec<_>>().join(" "),
                mode: if index == 0 || mode == CitationMode::SuppressAuthor {
                    mode
                } else {
                    CitationMode::NormalCitation
                },
                prefix: Vec::new(),
                suffix: Vec::new(),
                note_number: 0,
                hash: 0,
            })
            .collect();
        if let Some(first) = citations.first_mut() {
            first.prefix = prefix;
        }
        if let Some(last) = citations.last_mut() {
            last.suffix = suffix;
        }
        Ok(citations)
    }

    fn nocite(&mut self) -> Parsed<Option<Inline>> {
        let (citations, source) = self.recorded(|parser| {
            parser.next_raw()?;
            parser.cite_group(CitationMode::NormalCitation)
        })?;
        self.add_metadata(
            "nocite",
            MetaValue::Inlines(vec![Inline::Cite(
                citations,
                vec![Inline::RawInline("latex".to_owned(), source)],
            )]),
        );
        Ok(Some(Inline::Str(String::new())))
    }

    /// `\citetext{see \citealp{key}}`: the citations in the text.
    fn cite_text(&mut self) -> Parsed<Option<Inline>> {
        let (inlines, source) = self.recorded(|parser| {
            parser.next_raw()?;
            parser.skip_spaces()?;
            parser.expect('{')?;
            let mut inner = Inlines::default();
            let scope = parser.group_scope();
            parser.with_local_macros(|parser| {
                parser.scoped(scope, |parser| parser.inlines(&mut inner))
            })?;
            parser.skip_white()?;
            parser.expect('}')?;
            Ok(inner.0)
        })?;
        let citations: Vec<Citation> = inlines
            .into_iter()
            .filter_map(|inline| match inline {
                Inline::Cite(cited, _) => Some(cited),
                _ => None,
            })
            .flatten()
            .collect();
        if citations.is_empty() {
            return self.miss("expected a citation");
        }
        Ok(Some(Inline::Cite(
            citations,
            vec![Inline::RawInline("latex".to_owned(), source)],
        )))
    }
}
