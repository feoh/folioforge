//! Citations as `natbib` and `biblatex` commands.

use super::engine::Engine;
use crate::csl::page_locator;
use crate::layout::blocks::is_punctuation;
use crate::registry::CiteMethod;
use crate::tex_layout::Doc;
use folio_core::model::{Citation, CitationMode, Inline};

impl Engine<'_> {
    pub(super) fn citation(&mut self, method: CiteMethod, citations: &[Citation]) -> Doc {
        match (method, citations) {
            (_, []) => Doc::empty(),
            (CiteMethod::Natbib, [only]) => {
                let name = match only.mode {
                    CitationMode::AuthorInText => "citet",
                    CitationMode::SuppressAuthor => "citeyearpar",
                    CitationMode::NormalCitation => "citep",
                };
                self.natbib(name, only)
            }
            (CiteMethod::Natbib, several) => self.natbib_group(several),
            (CiteMethod::Biblatex, several) => self.biblatex(several),
        }
    }

    fn natbib(&mut self, name: &str, citation: &Citation) -> Doc {
        let suffix = without_braces(without_mark(&citation.suffix));
        self.arguments(Doc::from(format!("\\{name}")), &citation.prefix, &suffix)
            .then(format!("{{{}}}", citation.id))
    }

    fn natbib_group(&mut self, citations: &[Citation]) -> Doc {
        let last = citations.len() - 1;
        let together = citations.iter().enumerate().all(|(index, citation)| {
            citation.mode == CitationMode::NormalCitation
                && (index == 0 || citation.prefix.is_empty())
                && (index == last || citation.suffix.is_empty())
        });
        if together {
            let ids = citations.iter().map(|citation| citation.id.as_str());
            return self.natbib(
                "citep",
                &Citation {
                    id: ids.collect::<Vec<_>>().join(", "),
                    suffix: citations[last].suffix.clone(),
                    ..citations[0].clone()
                },
            );
        }
        let author_first = citations[0].mode == CitationMode::AuthorInText;
        let mut output = Doc::empty();
        if author_first {
            output.push(format!("\\citeauthor{{{}}}", citations[0].id));
            output.push(Doc::space());
        }
        output.push("\\citetext{");
        for (index, citation) in citations.iter().enumerate() {
            if index > 0 {
                output.push("; ");
            }
            let year =
                citation.mode == CitationMode::SuppressAuthor || (index == 0 && author_first);
            let name = if year { "citeyear" } else { "citealp" };
            let part = self.natbib(name, citation);
            output.push(part);
        }
        output.then("}")
    }

    fn biblatex(&mut self, citations: &[Citation]) -> Doc {
        // Items without affixes join the item before them.
        let mut groups: Vec<(Vec<&str>, &[Inline], &[Inline])> = Vec::new();
        for citation in citations {
            let bare = citation.prefix.is_empty() && citation.suffix.is_empty();
            match groups.last_mut() {
                Some((ids, _, suffix)) if bare && suffix.is_empty() => ids.push(&citation.id),
                _ => groups.push((vec![&citation.id], &citation.prefix, &citation.suffix)),
            }
        }
        let bare = |(_, prefix, suffix): &(Vec<&str>, &[Inline], &[Inline])| {
            prefix.is_empty() && suffix.is_empty()
        };
        let plural = citations.len() > 1 && !(groups.len() == 1 && bare(&groups[0]));
        let (name, star) = match citations[0].mode {
            CitationMode::AuthorInText => ("textcite", ""),
            CitationMode::SuppressAuthor => ("autocite", "*"),
            CitationMode::NormalCitation => ("autocite", ""),
        };
        let plural = if plural { "s" } else { "" };
        let mut output = Doc::from(format!("\\{name}{plural}{star}"));
        for (ids, prefix, suffix) in groups {
            let suffix = match page_locator(suffix) {
                Some((pages, mut rest)) => {
                    rest.insert(0, Inline::Str(pages));
                    rest
                }
                None => without_braces(without_mark(suffix)),
            };
            output = self
                .arguments(output, prefix, &suffix)
                .then(format!("{{{}}}", ids.join(",")));
        }
        output
    }

    fn arguments(&mut self, mut output: Doc, prefix: &[Inline], suffix: &[Inline]) -> Doc {
        if prefix.is_empty() && suffix.is_empty() {
            return output;
        }
        if !prefix.is_empty() {
            output.push("[");
            let prefix = self.inlines(prefix);
            output.push(prefix);
            output.push("]");
        }
        output.push("[");
        let suffix = self.inlines(suffix);
        output.push(suffix);
        output.then("]")
    }
}

/// A suffix without the punctuation mark that joins it to the citation.
fn without_mark(suffix: &[Inline]) -> Vec<Inline> {
    let mut suffix = suffix.to_vec();
    if let Some(Inline::Str(text)) = suffix.first_mut()
        && let Some(mark) = text.chars().next().filter(|mark| is_punctuation(*mark))
        && mark != '{'
    {
        text.drain(..mark.len_utf8());
        if text.is_empty() {
            suffix.remove(0);
            if matches!(suffix.first(), Some(Inline::Space | Inline::SoftBreak)) {
                suffix.remove(0);
            }
        }
    }
    suffix
}

/// The braces around a locator only mark its extent.
fn without_braces(mut suffix: Vec<Inline>) -> Vec<Inline> {
    let strip = |text: &mut String, brace: char| match text.find(brace) {
        Some(at) => {
            text.remove(at);
            true
        }
        None => false,
    };
    let opens = matches!(suffix.first(), Some(Inline::Str(text)) if text.starts_with('{'));
    if opens {
        for brace in ['{', '}'] {
            for inline in &mut suffix {
                if let Inline::Str(text) = inline
                    && strip(text, brace)
                {
                    break;
                }
            }
        }
        suffix.retain(|inline| !matches!(inline, Inline::Str(text) if text.is_empty()));
    }
    suffix
}
