//! References as `element-citation` elements, field by field.
use super::writer::id_attribute;
use crate::csl::item::{self, Date, Item, Name, Variable};
use crate::layout::blocks::stringify;
use crate::xml_doc::{XmlDoc, attribute, walk_blocks};
use folio_core::model::{Attr, Block, Document, Inline, MetaValue};
use std::collections::HashSet;

/// The references that the document cites, in the order it lists them.
pub(super) fn cited_items(document: &Document) -> Vec<Item> {
    let mut cited = HashSet::new();
    let mut collect = |blocks: &[Block]| {
        walk_blocks(blocks, &mut |_| {}, &mut |inline| {
            if let Inline::Cite(citations, _) = inline {
                cited.extend(citations.iter().map(|citation| citation.id.clone()));
            }
        });
    };
    collect(&document.blocks);
    match document.metadata.get("nocite") {
        Some(MetaValue::Inlines(inlines)) => collect(&[Block::Plain(inlines.clone())]),
        Some(MetaValue::Blocks(blocks)) => collect(blocks),
        _ => {}
    }
    let all = cited.contains("*");
    let mut items = item::items(document);
    items.retain(|item| all || cited.contains(&item.id));
    items
}

pub(super) fn write(doc: &mut XmlDoc, identifier_prefix: &str, items: &[Item]) {
    for item in items {
        let attr = Attr {
            identifier: format!("ref-{}", item.id),
            ..Attr::empty()
        };
        doc.fresh_line();
        doc.open_block("ref", &id_attribute(identifier_prefix, &attr));
        let kind = (!item.kind.is_empty())
            .then(|| attribute("publication-type", item.kind.clone()))
            .into_iter()
            .collect::<Vec<_>>();
        doc.open_block("element-citation", &kind);
        write_fields(doc, item);
        doc.close_block("element-citation");
        doc.fresh_line();
        doc.close_block("ref");
        doc.fresh_line();
    }
}

fn write_fields(doc: &mut XmlDoc, item: &Item) {
    let field = |doc: &mut XmlDoc, variable: &str, tag: &str, kind: Option<&str>| {
        if let Some(text) = text_of(item, variable) {
            let kind = kind.map(|kind| attribute("pub-id-type", kind));
            line(doc, tag, &kind.into_iter().collect::<Vec<_>>(), &text);
        }
    };
    people(doc, item, "author");
    if item.kind == "book" {
        field(doc, "title", "source", None);
    } else {
        field(doc, "title", "article-title", None);
        field(doc, "container-title", "source", None);
    }
    people(doc, item, "editor");
    field(doc, "publisher", "publisher-name", None);
    field(doc, "publisher-place", "publisher-loc", None);
    if let Some(parts) = item.date("issued").and_then(first_date) {
        date(doc, parts);
        doc.fresh_line();
    }
    if let Some(parts) = item.date("accessed").and_then(first_date) {
        let kind = [attribute("content-type", "access-date")];
        doc.open("date-in-citation", &kind);
        date(doc, parts);
        doc.close("date-in-citation");
        doc.fresh_line();
    }
    for (variable, tag) in [
        ("volume", "volume"),
        ("issue", "issue"),
        ("edition", "edition"),
        ("ISBN", "isbn"),
        ("ISSN", "issn"),
        ("URL", "uri"),
    ] {
        field(doc, variable, tag, None);
    }
    field(doc, "DOI", "pub-id", Some("doi"));
    field(doc, "PMID", "pub-id", Some("pmid"));
    if let Some(pages) = text_of(item, "page") {
        let is_dash = |ch: char| matches!(ch, '-' | '\u{2013}');
        let (first, last) = pages.split_once(is_dash).unwrap_or((&pages, ""));
        line(doc, "fpage", &[], first);
        line(doc, "lpage", &[], last.trim_start_matches(is_dash));
    }
}

fn text_of(item: &Item, variable: &str) -> Option<String> {
    match item.variables.get(variable)? {
        Variable::Text(text) => Some(text.clone()),
        Variable::Rich(inlines) => Some(stringify(inlines)),
        Variable::Names(_) | Variable::Date(_) => None,
    }
}

fn line(doc: &mut XmlDoc, tag: &str, attributes: &[(String, String)], text: &str) {
    doc.unwrapped_start();
    doc.element_text(tag, attributes, text);
    doc.unwrapped_end();
    doc.fresh_line();
}

fn people(doc: &mut XmlDoc, item: &Item, role: &str) {
    let Some(names) = item.names(role) else {
        return;
    };
    let role = [attribute("person-group-type", role)];
    doc.open_block("person-group", &role);
    for name in names {
        person(doc, name);
        doc.fresh_line();
    }
    doc.close_block("person-group");
    doc.fresh_line();
}

fn person(doc: &mut XmlDoc, name: &Name) {
    if let Some(literal) = &name.literal {
        doc.element_text("string-name", &[], literal);
        return;
    }
    let joined = |first: &Option<String>, second: &Option<String>| match (first, second) {
        (Some(first), Some(second)) => Some(format!("{first} {second}")),
        (first, second) => first.clone().or_else(|| second.clone()),
    };
    doc.open("name", &[]);
    for (tag, text) in [
        ("surname", joined(&name.non_dropping_particle, &name.family)),
        ("given-names", joined(&name.given, &name.dropping_particle)),
        ("suffix", name.suffix.clone()),
    ] {
        if let Some(text) = text {
            doc.element_text(tag, &[], &text);
        }
    }
    doc.close("name");
}

fn first_date(date: &Date) -> Option<&[i64]> {
    date.parts
        .first()
        .map(Vec::as_slice)
        .filter(|parts| !parts.is_empty())
}

fn date(doc: &mut XmlDoc, parts: &[i64]) {
    let texts = parts
        .iter()
        .zip([4, 2, 2])
        .map(|(part, width)| format!("{part:0>width$}", part = part.to_string()))
        .collect::<Vec<_>>();
    for (index, (tag, text)) in ["year", "month", "day"].iter().zip(&texts).enumerate() {
        let iso = (index == 0).then(|| attribute("iso-8601-date", texts.join("-")));
        doc.element_text(tag, &iso.into_iter().collect::<Vec<_>>(), text);
    }
}
