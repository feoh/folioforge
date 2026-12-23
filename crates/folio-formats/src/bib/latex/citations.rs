//! Citation commands of LaTeX, natbib and BibLaTeX in bibliography fields.

use super::{Context, Inlines, Parser, trim};
use folio_core::model::{Block, Citation, CitationMode, Inline};

pub(super) struct Command {
    mode: CitationMode,
    /// Accepts several groups of options and keys.
    multiple: bool,
    in_note: bool,
    /// Whether the kept source shows the star.
    starless: bool,
}

pub(super) fn command(name: &str, starred: bool) -> Option<Command> {
    let (mode, multiple) = match name {
        "cite" | "parencite" | "autocite" if starred => (CitationMode::SuppressAuthor, false),
        "cite" | "Cite" | "citep" | "citealp" | "parencite" | "Parencite" | "autocite"
        | "Autocite" | "smartcite" | "Smartcite" | "supercite" | "footcite" | "footcitetext" => {
            (CitationMode::NormalCitation, false)
        }
        "cites" | "Cites" | "parencites" | "autocites" | "footcites" => {
            (CitationMode::NormalCitation, true)
        }
        "citet" | "citealt" | "citeauthor" | "textcite" | "Textcite" => {
            (CitationMode::AuthorInText, false)
        }
        "textcites" => (CitationMode::AuthorInText, true),
        "citeyear" | "citeyearpar" => (CitationMode::SuppressAuthor, false),
        _ => return None,
    };
    Some(Command {
        mode,
        multiple,
        in_note: name.starts_with("footcite"),
        starless: matches!(name, "citeauthor" | "citeyear" | "textcite"),
    })
}

impl Parser<'_> {
    /// Read the arguments of a citation command; nothing is consumed when
    /// there are no keys.
    pub(super) fn citation(&mut self, command: &Command, start: usize) -> Option<Inline> {
        let arguments = self.pos;
        let mut citations = Vec::new();
        loop {
            let group = self.pos;
            let first = self.raw_group('[', ']');
            let second = first.as_ref().and_then(|_| self.raw_group('[', ']'));
            let Some(keys) = self.raw_group('{', '}') else {
                self.pos = group;
                break;
            };
            let (prefix, suffix) = match (first, second) {
                (prefix, Some(suffix)) => (prefix, Some(suffix)),
                (suffix, None) => (None, suffix),
            };
            let mut cited = keys[1..keys.len() - 1]
                .split(',')
                .map(|key| Citation {
                    id: key.trim().to_owned(),
                    prefix: Vec::new(),
                    suffix: Vec::new(),
                    mode: command.mode,
                    note_number: 0,
                    hash: 0,
                })
                .collect::<Vec<_>>();
            if let (Some(citation), Some(prefix)) = (cited.first_mut(), prefix) {
                citation.prefix = self.option(&prefix);
            }
            if let (Some(citation), Some(suffix)) = (cited.last_mut(), suffix) {
                citation.suffix = self.option(&suffix);
            }
            citations.extend(cited);
            if !command.multiple {
                break;
            }
        }
        if citations.is_empty() {
            self.pos = arguments;
            return None;
        }
        if command.mode == CitationMode::AuthorInText {
            for citation in &mut citations[1..] {
                citation.mode = CitationMode::NormalCitation;
            }
        }
        let mut source: String = self.chars[start..self.pos].iter().collect();
        if command.starless {
            source = source.replacen('*', "", 1);
        }
        let cite = Inline::Cite(citations, vec![Inline::RawInline("latex".into(), source)]);
        Some(if command.in_note {
            Inline::Note(vec![Block::Para(vec![cite, Inline::Str(".".into())])])
        } else {
            cite
        })
    }

    /// The contents of a bracketed option.
    fn option(&self, option: &str) -> Vec<Inline> {
        let chars = option.chars().collect::<Vec<_>>();
        let mut parser = Parser {
            chars: &chars[1..chars.len() - 1],
            pos: 0,
            depth: self.depth,
            quotes: 0,
            missing_close: Vec::new(),
            failed: false,
        };
        let mut inlines = Inlines::default();
        parser.inlines(&mut inlines, Context::Group);
        trim(inlines.0)
    }
}
