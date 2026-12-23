//! The document header: attributes, title, authors and revision.

use super::attributes::attribute_list;
use super::blocks::{Metadata, attribute_entry};
use super::inlines::inlines;
use super::session::{Failure, Session};
use crate::dokuwiki::builder::text;
use folio_core::model::{Attr, Inline, MetaValue, Target};

/// Returns what the header says about the document, and where the body starts.
pub(super) fn read(source: &str, session: &mut Session<'_>) -> Result<(Metadata, usize), Failure> {
    let mut metadata = Metadata::new();
    let mut rest = attribute_entries(source, session);
    let body = source.len() - rest.len();
    loop {
        let line = line(rest);
        let skipped = match attribute_list(rest) {
            Some((_, length)) if rest[length..].starts_with('\n') => length,
            _ if line.starts_with('.') && !line.starts_with(". ") && !line.starts_with("..") => {
                line.len()
            }
            _ => break,
        };
        rest = rest[skipped..].trim_start_matches(['\n', ' ']);
    }
    let title_line = line(rest);
    let Some(title) = title_line
        .strip_prefix("= ")
        .or_else(|| title_line.strip_prefix("# "))
    else {
        return Ok((metadata, body));
    };
    rest = after_line(rest);
    let author_line = line(rest);
    if !author_line.trim().is_empty() && !author_line.starts_with([' ', ':']) {
        let authors = author_line.split(';').map(author).collect();
        metadata.insert("author".to_owned(), MetaValue::List(authors));
        rest = after_line(rest);
        if revision(line(rest), &mut metadata) {
            rest = after_line(rest);
        }
    }
    rest = attribute_entries(rest, session);
    let title = inlines(title, session)?;
    metadata.insert("title".to_owned(), MetaValue::Inlines(title));
    Ok((metadata, source.len() - rest.len()))
}

fn line(source: &str) -> &str {
    source.split('\n').next().unwrap_or_default()
}

fn after_line(source: &str) -> &str {
    source.split_once('\n').map_or("", |(_, rest)| rest)
}

fn attribute_entries<'t>(source: &'t str, session: &mut Session<'_>) -> &'t str {
    let mut rest = source;
    loop {
        let line = line(rest);
        if let Some((name, value, length)) = attribute_entry(rest) {
            session.set_attribute(&name, value);
            rest = &rest[length..];
        } else if !rest.is_empty() && (line.trim().is_empty() || line.starts_with("// ")) {
            rest = after_line(rest);
        } else {
            return rest;
        }
    }
}

fn author(source: &str) -> MetaValue {
    let source = source.trim();
    let address = source
        .split_once('<')
        .and_then(|(name, address)| Some((name, address.strip_suffix('>')?)));
    let Some((name, address)) = address else {
        return MetaValue::Inlines(text(source).0);
    };
    let mut inlines = text(name.trim());
    inlines.append(text(" ("));
    inlines.0.push(Inline::Link(
        Attr::empty(),
        vec![Inline::Str(address.to_owned())],
        Target {
            url: format!("mailto:{address}"),
            title: String::new(),
        },
    ));
    inlines.0.push(Inline::Str(")".to_owned()));
    MetaValue::Inlines(inlines.0)
}

/// `v1.0, 2024-05-11: remark`, where a version without the `v` needs a date.
fn revision(line: &str, metadata: &mut Metadata) -> bool {
    let (marked, body) = match line.strip_prefix('v') {
        Some(body) => (true, body),
        None => (false, line),
    };
    let (version, dated) = match body.split_once(',') {
        Some((version, dated)) => match dated.strip_prefix(' ') {
            Some(dated) => (version, Some(dated)),
            None => return false,
        },
        None => (body, None),
    };
    if version.is_empty() || !marked && dated.is_none() {
        return false;
    }
    let mut insert = |name: &str, value: &str| {
        metadata.insert(name.to_owned(), MetaValue::String(value.trim().to_owned()));
    };
    insert("version", version);
    if let Some(dated) = dated {
        let (date, remark) = match dated.split_once(':') {
            Some((date, remark)) => (date, Some(remark)),
            None => (dated, None),
        };
        insert("date", date);
        if let Some(remark) = remark {
            insert("remark", remark);
        }
    }
    true
}
