//! Offline citation rendering for CSL styles supplied by the caller.
//!
//! This deliberately implements a bounded subset: in-text styles, ordinary
//! citations, string affixes, missing-key warnings, nocite selection and a
//! generated references section. Unsupported citation modes and locator forms
//! are rejected rather than approximated.
use folio_core::model::{Block, Citation, CitationMode, Document, Inline, MetaValue};
use hayagriva::citationberg::IndependentStyle;
use hayagriva::{
    BibliographyDriver, BibliographyRequest, BufWriteFormat, CitationItem, CitationRequest,
    LocatorPayload, SpecificLocator,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CiteprocReport {
    pub warnings: Vec<String>,
}

fn locales_for_style(
    style: &mut IndependentStyle,
) -> Result<Vec<hayagriva::citationberg::Locale>, String> {
    let requested = style
        .default_locale
        .as_ref()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(|| "en-US".into());
    if requested.is_empty()
        || requested.split('-').any(|part| {
            part.is_empty()
                || part.len() > 8
                || !part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        || !requested
            .split('-')
            .next()
            .is_some_and(|language| language.bytes().all(|byte| byte.is_ascii_alphabetic()))
    {
        return Err(format!("malformed CSL locale identifier {requested:?}"));
    }

    let available = hayagriva::archive::locales();
    let same_locale = |candidate: &str, requested: &str| candidate.eq_ignore_ascii_case(requested);
    let canonical = available
        .iter()
        .filter_map(|locale| locale.lang.as_ref().map(|language| language.0.as_str()))
        .find(|language| same_locale(language, &requested))
        .or_else(|| {
            style
                .locale
                .iter()
                .filter_map(|locale| locale.lang.as_ref().map(|language| language.0.as_str()))
                .find(|language| same_locale(language, &requested))
        })
        .map(str::to_owned)
        .unwrap_or_else(|| requested.clone());
    if let Some(default_locale) = &mut style.default_locale {
        default_locale.0 = canonical.clone();
    }
    let base = canonical.split_once('-').map(|(language, _)| language);
    let embedded_support = style.locale.iter().any(|locale| {
        locale.lang.as_ref().is_some_and(|language| {
            same_locale(&language.0, &canonical)
                || base.is_some_and(|base| same_locale(&language.0, base))
        })
    });
    let supported = available.iter().any(|locale| {
        locale.lang.as_ref().is_some_and(|language| {
            same_locale(&language.0, &canonical)
                || base.is_some_and(|base| same_locale(&language.0, base))
        })
    });
    if !supported && !embedded_support {
        return Err(format!(
            "unsupported CSL locale {requested:?}; locale is not embedded in the style or available offline"
        ));
    }

    // Preserve Hayagriva's lookup order: exact locale, its mapped regional
    // fallback, language fallback, then English.
    let regional_fallback = hayagriva::citationberg::LocaleCode(canonical.clone())
        .fallback()
        .map(|locale| locale.0);
    let mut selected = Vec::new();
    for wanted in [
        Some(canonical.as_str()),
        regional_fallback.as_deref(),
        base,
        Some("en-US"),
    ]
    .into_iter()
    .flatten()
    {
        for locale in &available {
            if locale
                .lang
                .as_ref()
                .is_some_and(|language| same_locale(&language.0, wanted))
                && !selected
                    .iter()
                    .any(|selected: &hayagriva::citationberg::Locale| {
                        selected
                            .lang
                            .as_ref()
                            .is_some_and(|language| language.0 == wanted)
                    })
            {
                selected.push(locale.clone());
            }
        }
    }
    selected.extend(
        style
            .locale
            .iter()
            .filter(|locale| {
                locale.lang.as_ref().is_some_and(|language| {
                    same_locale(&language.0, &canonical)
                        || base.is_some_and(|base| same_locale(&language.0, base))
                })
            })
            .cloned(),
    );
    Ok(selected)
}

/// Resolve ordinary in-text citation groups and append the rendered bibliography.
/// `style_xml` is caller-provided, so this operation has no network/style-file lookup.
pub fn process(document: &mut Document, style_xml: &str) -> Result<CiteprocReport, String> {
    let mut style = IndependentStyle::from_xml(style_xml).map_err(|error| error.to_string())?;
    if style.settings.class == hayagriva::citationberg::StyleClass::Note {
        return Err("note styles are unsupported".into());
    }
    let layout_prefix = style.citation.layout.prefix.clone().unwrap_or_default();
    let layout_suffix = style.citation.layout.suffix.clone().unwrap_or_default();
    let layout_delimiter = style.citation.layout.delimiter.clone().unwrap_or_default();
    let author_date_style = style.info.category.iter().any(|category| {
        matches!(
            category,
            hayagriva::citationberg::StyleCategory::CitationFormat {
                format: hayagriva::citationberg::CitationFormat::AuthorDate
            }
        )
    });
    let locale_files = locales_for_style(&mut style)?;
    let reference_values = super::references_json(document);
    let mut entries = Vec::new();
    let mut ids = HashMap::<String, usize>::new();
    for value in reference_values {
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "CSL reference is missing a string id".to_owned())?
            .to_owned();
        let entry: hayagriva::citationberg::json::Item = serde_json::from_value(value)
            .map_err(|error| format!("invalid CSL reference {id:?}: {error}"))?;
        if let std::collections::hash_map::Entry::Vacant(slot) = ids.entry(id) {
            slot.insert(entries.len());
            entries.push(entry);
        }
    }

    let mut groups = Vec::new();
    collect_groups(&document.blocks, &mut groups)?;
    let nocite_ids = nocite_ids(document);
    let mut driver = BibliographyDriver::new();
    let mut report = CiteprocReport::default();
    let mut cite_source_indices = Vec::new();

    for (source_index, citations) in groups.iter().enumerate() {
        let mut items = Vec::new();
        let mut missing = Vec::new();
        for citation in citations {
            if citation.mode == CitationMode::AuthorInText {
                return Err(format!(
                    "citation mode {:?} is unsupported by the bounded citeproc pass",
                    citation.mode
                ));
            }
            if citation.mode == CitationMode::SuppressAuthor && !author_date_style {
                return Err(
                    "SuppressAuthor citations require a CSL style categorized as author-date"
                        .into(),
                );
            }
            let locator = citation_locator(citation)?;
            let Some(index) = ids.get(&citation.id).copied() else {
                missing.push(citation.id.clone());
                report.warnings.push(format!(
                    "citation key {:?} is not present in document references",
                    citation.id
                ));
                continue;
            };
            let item = CitationItem::with_locator(&entries[index], locator);
            items.push(if citation.mode == CitationMode::SuppressAuthor {
                item.kind(hayagriva::CitePurpose::Year)
            } else {
                item
            });
        }
        if !missing.is_empty() && !items.is_empty() {
            return Err("citation groups mixing resolved and missing keys are unsupported".into());
        }
        if !items.is_empty() {
            driver.citation(CitationRequest::from_items(items, &style, &locale_files));
            cite_source_indices.push(source_index);
        }
    }

    // Include nocite selections in the bibliography without emitting their citation text.
    let mut nocite_items = Vec::new();
    for id in nocite_ids {
        if id == "*" {
            for entry in &entries {
                if !groups
                    .iter()
                    .flatten()
                    .any(|citation| citation.id == entry.id().as_deref().unwrap_or(""))
                {
                    let mut item = CitationItem::with_entry(entry);
                    item.hidden = true;
                    nocite_items.push(item);
                }
            }
        } else if let Some(index) = ids.get(&id).copied() {
            let mut item = CitationItem::with_entry(&entries[index]);
            item.hidden = true;
            nocite_items.push(item);
        } else {
            report.warnings.push(format!(
                "nocite key {id:?} is not present in document references"
            ));
        }
    }
    if !nocite_items.is_empty() {
        driver.citation(CitationRequest::from_items(
            nocite_items,
            &style,
            &locale_files,
        ));
    }

    let rendered = driver.finish(BibliographyRequest::new(&style, None, &locale_files));
    let mut rendered_groups = Vec::new();
    for citation in rendered.citations.iter().take(cite_source_indices.len()) {
        rendered_groups.push(children_text(&citation.citation));
    }
    let mut result_by_group = BTreeMap::new();
    for (source_index, rendered) in cite_source_indices.into_iter().zip(rendered_groups) {
        let group = &groups[source_index];
        let prefix = group
            .first()
            .map(|citation| inlines_text(&citation.prefix))
            .unwrap_or_default();
        let mut rendered = affix_prefix(rendered, &prefix, &layout_prefix, &layout_suffix);
        let locator_suffixes = group
            .iter()
            .map(|citation| {
                if citation.mode == CitationMode::SuppressAuthor {
                    inlines_text(&citation.suffix)
                } else {
                    String::new()
                }
            })
            .collect::<Vec<_>>();
        if group
            .iter()
            .any(|citation| citation.mode == CitationMode::SuppressAuthor)
        {
            rendered = restore_suppress_author_locators(
                rendered,
                &locator_suffixes,
                &layout_prefix,
                &layout_suffix,
                &layout_delimiter,
            )?;
        }
        result_by_group.insert(source_index, rendered);
    }
    for (index, group) in groups.iter().enumerate() {
        result_by_group.entry(index).or_insert_with(|| {
            let ids = group
                .iter()
                .map(|citation| format!("{}?", citation.id))
                .collect::<Vec<_>>()
                .join("; ");
            let prefix = group
                .first()
                .map(|citation| inlines_text(&citation.prefix))
                .unwrap_or_default();
            affix_prefix(
                format!("{layout_prefix}{ids}{layout_suffix}"),
                &prefix,
                &layout_prefix,
                &layout_suffix,
            )
        });
    }
    let mut position = 0;
    replace_citations(
        &mut document.blocks,
        &mut position,
        &groups,
        &result_by_group,
        &mut report,
    )?;

    if let Some(bibliography) = rendered.bibliography {
        if !bibliography.items.is_empty() {
            let items = bibliography
                .items
                .into_iter()
                .map(|item| {
                    Block::Div(
                        folio_core::model::Attr {
                            identifier: format!("ref-{}", item.key),
                            classes: vec!["csl-entry".into()],
                            key_values: Vec::new(),
                        },
                        vec![Block::Para(vec![Inline::Str(children_text(&item.content))])],
                    )
                })
                .collect();
            let mut classes = vec!["references".into(), "csl-bib-body".into()];
            if bibliography.hanging_indent {
                classes.push("hanging-indent".into());
            }
            document.blocks.push(Block::Div(
                folio_core::model::Attr {
                    identifier: "refs".into(),
                    classes,
                    key_values: Vec::new(),
                },
                items,
            ));
        }
    }
    Ok(report)
}

fn collect_groups(blocks: &[Block], groups: &mut Vec<Vec<Citation>>) -> Result<(), String> {
    fn inlines(values: &[Inline], groups: &mut Vec<Vec<Citation>>) -> Result<(), String> {
        for value in values {
            match value {
                Inline::Cite(citations, children) => {
                    if contains_nested_citation(children)
                        || citations.iter().any(|citation| {
                            contains_nested_citation(&citation.prefix)
                                || contains_nested_citation(&citation.suffix)
                        })
                    {
                        return Err("nested citations inside a citation are unsupported".into());
                    }
                    if citations.len() > 1
                        && citations.iter().any(|citation| {
                            !citation.prefix.is_empty()
                                || (!citation.suffix.is_empty()
                                    && citation.mode != CitationMode::SuppressAuthor)
                        })
                    {
                        return Err(
                            "prefixes and non-suppress-author suffixes on multi-item citation groups are unsupported"
                                .into(),
                        );
                    }
                    groups.push(citations.clone());
                    inlines(children, groups)?;
                    for citation in citations {
                        inlines(&citation.prefix, groups)?;
                        inlines(&citation.suffix, groups)?;
                    }
                }
                Inline::Emph(c)
                | Inline::Underline(c)
                | Inline::Strong(c)
                | Inline::Strikeout(c)
                | Inline::Superscript(c)
                | Inline::Subscript(c)
                | Inline::SmallCaps(c)
                | Inline::Quoted(_, c)
                | Inline::Link(_, c, _)
                | Inline::Image(_, c, _)
                | Inline::Span(_, c) => inlines(c, groups)?,
                Inline::Note(blocks) => {
                    let mut nested_citations = Vec::new();
                    collect_groups(blocks, &mut nested_citations)?;
                    if !nested_citations.is_empty() {
                        return Err("citations inside inline notes are unsupported".into());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    for block in blocks {
        match block {
            Block::Plain(i) | Block::Para(i) | Block::Header(_, _, i) => inlines(i, groups)?,
            Block::LineBlock(lines) => {
                for line in lines {
                    inlines(line, groups)?;
                }
            }
            Block::BlockQuote(b) | Block::Div(_, b) => collect_groups(b, groups)?,
            Block::Figure(_, caption, blocks) => {
                inlines(caption.short.as_deref().unwrap_or_default(), groups)?;
                collect_groups(&caption.long, groups)?;
                collect_groups(blocks, groups)?;
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    collect_groups(item, groups)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    inlines(term, groups)?;
                    for def in defs {
                        collect_groups(def, groups)?;
                    }
                }
            }
            Block::Table(table) => {
                inlines(table.caption.short.as_deref().unwrap_or_default(), groups)?;
                collect_groups(&table.caption.long, groups)?;
                for row in table.head.rows.iter().chain(table.foot.rows.iter()).chain(
                    table.bodies.iter().flat_map(|body| {
                        body.intermediate_head.iter().chain(body.body_rows.iter())
                    }),
                ) {
                    for cell in &row.cells {
                        collect_groups(&cell.blocks, groups)?;
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn nocite_ids(document: &Document) -> Vec<String> {
    fn inlines(values: &[Inline], ids: &mut Vec<String>) {
        for value in values {
            match value {
                Inline::Cite(citations, children) => {
                    ids.extend(citations.iter().map(|citation| citation.id.clone()));
                    inlines(children, ids);
                }
                Inline::Str(text) => ids.extend(text.split_whitespace().filter_map(nocite_id)),
                Inline::Emph(c)
                | Inline::Underline(c)
                | Inline::Strong(c)
                | Inline::Strikeout(c)
                | Inline::Superscript(c)
                | Inline::Subscript(c)
                | Inline::SmallCaps(c)
                | Inline::Quoted(_, c)
                | Inline::Link(_, c, _)
                | Inline::Image(_, c, _)
                | Inline::Span(_, c) => inlines(c, ids),
                _ => {}
            }
        }
    }
    let mut ids = Vec::new();
    if let Some(value) = document.metadata.get("nocite") {
        match value {
            MetaValue::Inlines(values) => inlines(values, &mut ids),
            MetaValue::String(value) => ids.extend(value.split_whitespace().filter_map(nocite_id)),
            _ => {}
        }
    }
    ids
}

fn contains_nested_citation(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Cite(_, _) => true,
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _)
        | Inline::Span(_, children) => contains_nested_citation(children),
        _ => false,
    })
}

fn nocite_id(value: &str) -> Option<String> {
    let value = value.trim_matches(|character: char| {
        !character.is_alphanumeric() && character != '*' && character != '_' && character != '-'
    });
    value
        .strip_prefix('@')
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn replace_citations(
    blocks: &mut [Block],
    position: &mut usize,
    groups: &[Vec<Citation>],
    results: &BTreeMap<usize, String>,
    report: &mut CiteprocReport,
) -> Result<(), String> {
    fn inlines(
        values: &mut Vec<Inline>,
        position: &mut usize,
        groups: &[Vec<Citation>],
        results: &BTreeMap<usize, String>,
        report: &mut CiteprocReport,
    ) -> Result<(), String> {
        let _ = report;
        let mut output = Vec::new();
        for value in std::mem::take(values) {
            match value {
                Inline::Cite(_, children) => {
                    let group_idx = *position;
                    *position += 1;
                    groups.get(group_idx).ok_or("citation traversal mismatch")?;
                    let mut rendered = results.get(&group_idx).cloned().unwrap_or_default();
                    if rendered.is_empty() && !children.is_empty() {
                        rendered = inlines_text(&children);
                    }
                    output.push(Inline::Str(rendered));
                }
                Inline::Emph(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Emph(c));
                }
                Inline::Underline(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Underline(c));
                }
                Inline::Strong(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Strong(c));
                }
                Inline::Strikeout(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Strikeout(c));
                }
                Inline::Superscript(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Superscript(c));
                }
                Inline::Subscript(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Subscript(c));
                }
                Inline::SmallCaps(mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::SmallCaps(c));
                }
                Inline::Quoted(q, mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Quoted(q, c));
                }
                Inline::Link(a, mut c, t) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Link(a, c, t));
                }
                Inline::Image(a, mut c, t) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Image(a, c, t));
                }
                Inline::Span(a, mut c) => {
                    inlines(&mut c, position, groups, results, report)?;
                    output.push(Inline::Span(a, c));
                }
                Inline::Note(b) => output.push(Inline::Note(b)),
                other => output.push(other),
            }
        }
        *values = output;
        Ok(())
    }
    for block in blocks {
        match block {
            Block::Plain(i) | Block::Para(i) | Block::Header(_, _, i) => {
                inlines(i, position, groups, results, report)?
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    inlines(line, position, groups, results, report)?;
                }
            }
            Block::BlockQuote(b) | Block::Div(_, b) => {
                replace_citations(b, position, groups, results, report)?
            }
            Block::Figure(_, caption, blocks) => {
                if let Some(short_caption) = &mut caption.short {
                    inlines(short_caption, position, groups, results, report)?;
                }
                replace_citations(&mut caption.long, position, groups, results, report)?;
                replace_citations(blocks, position, groups, results, report)?;
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    replace_citations(item, position, groups, results, report)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    inlines(term, position, groups, results, report)?;
                    for def in defs {
                        replace_citations(def, position, groups, results, report)?;
                    }
                }
            }
            Block::Table(table) => {
                if let Some(short_caption) = &mut table.caption.short {
                    inlines(short_caption, position, groups, results, report)?;
                }
                replace_citations(&mut table.caption.long, position, groups, results, report)?;
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.foot.rows.iter_mut())
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                {
                    for cell in &mut row.cells {
                        replace_citations(&mut cell.blocks, position, groups, results, report)?;
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn citation_locator(citation: &Citation) -> Result<Option<SpecificLocator<'_>>, String> {
    if citation.suffix.is_empty() {
        return Ok(None);
    }
    let words: Vec<&str> = citation
        .suffix
        .iter()
        .flat_map(|inline| match inline {
            Inline::Str(text) => text.split_whitespace().collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect();
    for (index, word) in words.iter().enumerate() {
        let Some(locator) = word.strip_prefix("p.") else {
            continue;
        };
        let locator = if locator.is_empty() {
            words.get(index + 1).copied().unwrap_or("")
        } else {
            locator
        };
        if !locator.is_empty() {
            return Ok(Some(SpecificLocator(
                hayagriva::citationberg::taxonomy::Locator::Page,
                LocatorPayload::Str(locator),
            )));
        }
    }
    Err("only page locators written as p. N are supported in citation suffixes".into())
}

fn restore_suppress_author_locators(
    rendered: String,
    locator_suffixes: &[String],
    layout_prefix: &str,
    layout_suffix: &str,
    layout_delimiter: &str,
) -> Result<String, String> {
    let mut citations = if locator_suffixes.len() == 1 {
        vec![rendered]
    } else if !layout_delimiter.is_empty() {
        rendered
            .split(layout_delimiter)
            .map(str::to_owned)
            .collect()
    } else {
        return Err("cannot restore locators in a citation group with no layout delimiter".into());
    };
    if citations.len() != locator_suffixes.len() {
        return Err("cannot match rendered citations to their citation-group locators".into());
    }
    if let Some(first) = citations.first_mut() {
        if !layout_prefix.is_empty() && !first.starts_with(layout_prefix) {
            first.insert_str(0, layout_prefix);
        }
    }
    for (citation, suffix) in citations.iter_mut().zip(locator_suffixes) {
        if suffix.is_empty() {
            continue;
        }
        if citation.ends_with(layout_suffix) && !layout_suffix.is_empty() {
            let insertion = citation.len() - layout_suffix.len();
            citation.insert_str(insertion, suffix);
        } else {
            citation.push_str(suffix);
        }
    }
    if let Some(last) = citations.last_mut() {
        if !layout_suffix.is_empty() && !last.ends_with(layout_suffix) {
            last.push_str(layout_suffix);
        }
    }
    Ok(citations.join(layout_delimiter))
}

fn affix_prefix(
    rendered: String,
    prefix: &str,
    layout_prefix: &str,
    layout_suffix: &str,
) -> String {
    if prefix.is_empty() {
        return rendered;
    }
    if rendered.starts_with(layout_prefix) && rendered.ends_with(layout_suffix) {
        let end = rendered.len().saturating_sub(layout_suffix.len());
        let inner = &rendered[layout_prefix.len()..end];
        format!("{layout_prefix}{prefix} {inner}{layout_suffix}")
    } else {
        format!("{prefix} {rendered}")
    }
}

fn children_text(children: &hayagriva::ElemChildren) -> String {
    let mut text = String::new();
    let _ = children.write_buf(&mut text, BufWriteFormat::Plain);
    text
}

fn inlines_text(values: &[Inline]) -> String {
    values
        .iter()
        .map(|inline| match inline {
            Inline::Str(text)
            | Inline::Code(_, text)
            | Inline::Math(_, text)
            | Inline::RawInline(_, text) => text.clone(),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => " ".into(),
            Inline::Emph(c)
            | Inline::Underline(c)
            | Inline::Strong(c)
            | Inline::Strikeout(c)
            | Inline::Superscript(c)
            | Inline::Subscript(c)
            | Inline::SmallCaps(c)
            | Inline::Quoted(_, c)
            | Inline::Link(_, c, _)
            | Inline::Image(_, c, _)
            | Inline::Span(_, c)
            | Inline::Cite(_, c) => inlines_text(c),
            Inline::Note(_) => String::new(),
        })
        .collect()
}
