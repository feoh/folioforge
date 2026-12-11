//! WordprocessingML part-scoped readers and emitters.
//!
//! These types preserve Word semantics for a future document mapper; they do not
//! render content or participate in package/CLI format registration.
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use std::collections::{BTreeMap, BTreeSet};

const WORD_NS: &[u8] = b"http://schemas.openxmlformats.org/wordprocessingml/2006/main";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordPartError(pub String);
impl std::fmt::Display for WordPartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for WordPartError {}

fn xml_error(error: impl std::fmt::Display) -> WordPartError {
    WordPartError(error.to_string())
}
fn attribute(
    reader: &NsReader<&[u8]>,
    element: &quick_xml::events::BytesStart<'_>,
    name: &[u8],
) -> Result<Option<String>, WordPartError> {
    for item in element.attributes().with_checks(true) {
        let item = item.map_err(xml_error)?;
        if item.key.local_name().as_ref() == name {
            return item
                .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, reader.decoder())
                .map(|v| Some(v.into_owned()))
                .map_err(xml_error);
        }
    }
    Ok(None)
}

/// The Word style category used when applying inheritance to paragraphs/runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StyleKind {
    Paragraph,
    Character,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WordStyle {
    pub kind: StyleKind,
    pub based_on: Option<String>,
}
/// Styles keyed by their Word style IDs; IDs remain scoped to this part.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WordStyles {
    pub styles: BTreeMap<String, WordStyle>,
}
impl WordStyles {
    /// Resolve the applicable chain from the named style through its ancestors.
    /// Missing base styles terminate the chain; repeated IDs are rejected.
    pub fn inheritance_chain(&self, id: &str) -> Result<Vec<String>, WordPartError> {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = Some(id);
        while let Some(style_id) = current {
            if !seen.insert(style_id.to_owned()) {
                return Err(WordPartError(format!(
                    "recursive Word style inheritance at {style_id}"
                )));
            }
            chain.push(style_id.to_owned());
            current = self
                .styles
                .get(style_id)
                .and_then(|style| style.based_on.as_deref());
        }
        Ok(chain)
    }
}

#[allow(deprecated)]
pub fn read_styles(xml: &[u8]) -> Result<WordStyles, WordPartError> {
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut result = WordStyles::default();
    let mut current: Option<(String, StyleKind)> = None;
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Start(e) | Event::Empty(e)))
                if ns.as_ref() == WORD_NS =>
            {
                match e.local_name().as_ref() {
                    b"style" => {
                        let id = attribute(&reader, &e, b"styleId")?
                            .ok_or_else(|| WordPartError("Word style has no styleId".into()))?;
                        let kind = match attribute(&reader, &e, b"type")?.as_deref() {
                            Some("paragraph") => StyleKind::Paragraph,
                            Some("character") => StyleKind::Character,
                            Some(other) => {
                                return Err(WordPartError(format!(
                                    "unsupported Word style type: {other}"
                                )));
                            }
                            None => return Err(WordPartError("Word style has no type".into())),
                        };
                        result.styles.entry(id.clone()).or_insert(WordStyle {
                            kind,
                            based_on: None,
                        });
                        current = Some((id, kind));
                    }
                    b"basedOn" => {
                        if let Some((id, kind)) = current.as_ref() {
                            if let Some(parent) = attribute(&reader, &e, b"val")? {
                                let style = result.styles.entry(id.clone()).or_insert(WordStyle {
                                    kind: *kind,
                                    based_on: None,
                                });
                                style.based_on = Some(parent);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok((ResolveResult::Bound(ns), Event::End(e)))
                if ns.as_ref() == WORD_NS && e.local_name().as_ref() == b"style" =>
            {
                current = None
            }
            Ok((_, Event::DocType(_))) => {
                return Err(WordPartError(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(error) => return Err(xml_error(error)),
        }
    }
    // Ensure empty styles are retained, including styles without a basedOn child.
    // They are populated in the style start branch below through a temporary entry.
    for id in result.styles.keys() {
        result.inheritance_chain(id)?;
    }
    Ok(result)
}

/// Serialize supported paragraph/character style inheritance to a Word styles part.
pub fn write_styles(styles: &WordStyles) -> Result<Vec<u8>, WordPartError> {
    for id in styles.styles.keys() {
        styles.inheritance_chain(id)?;
    }
    let mut xml = format!(
        r#"<w:styles xmlns:w="{}">"#,
        String::from_utf8_lossy(WORD_NS)
    );
    for (id, style) in &styles.styles {
        let kind = match style.kind {
            StyleKind::Paragraph => "paragraph",
            StyleKind::Character => "character",
        };
        xml.push_str(&format!(
            r#"<w:style w:type="{kind}" w:styleId="{}">"#,
            escape_xml(id)
        ));
        if let Some(parent) = &style.based_on {
            xml.push_str(&format!(r#"<w:basedOn w:val="{}"/>"#, escape_xml(parent)));
        }
        xml.push_str("</w:style>");
    }
    xml.push_str("</w:styles>");
    Ok(xml.into_bytes())
}
fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NumberingLevel {
    pub level: u8,
    pub format: Option<String>,
    pub text: Option<String>,
    pub start: Option<i32>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AbstractNumbering {
    pub id: String,
    pub levels: BTreeMap<u8, NumberingLevel>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NumberingInstance {
    pub id: String,
    pub abstract_id: String,
    pub restart_starts: BTreeMap<u8, i32>,
    pub override_levels: BTreeMap<u8, NumberingLevel>,
}
/// Abstract and concrete numbering IDs are distinct Word part-local namespaces.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WordNumbering {
    pub abstract_numbers: BTreeMap<String, AbstractNumbering>,
    pub numbering: BTreeMap<String, NumberingInstance>,
}
#[allow(deprecated)]
pub fn read_numbering(xml: &[u8]) -> Result<WordNumbering, WordPartError> {
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = WordNumbering::default();
    let mut abstract_id = None;
    let mut num_id = None;
    let mut level = None;
    let mut override_level = None;
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Start(e) | Event::Empty(e)))
                if ns.as_ref() == WORD_NS =>
            {
                match e.local_name().as_ref() {
                    b"abstractNum" => {
                        abstract_id = attribute(&reader, &e, b"abstractNumId")?;
                        if let Some(id) = abstract_id.clone() {
                            out.abstract_numbers
                                .entry(id.clone())
                                .or_insert(AbstractNumbering {
                                    id,
                                    levels: BTreeMap::new(),
                                });
                        }
                    }
                    b"num" => {
                        num_id = attribute(&reader, &e, b"numId")?;
                        if let Some(id) = num_id.clone() {
                            out.numbering
                                .entry(id.clone())
                                .or_insert(NumberingInstance {
                                    id,
                                    abstract_id: String::new(),
                                    restart_starts: BTreeMap::new(),
                                    override_levels: BTreeMap::new(),
                                });
                        }
                    }
                    b"lvl" => {
                        level = attribute(&reader, &e, b"ilvl")?
                            .map(|v| v.parse::<u8>().map_err(xml_error))
                            .transpose()?;
                        if let Some(lvl) = level {
                            let target = if let Some(id) =
                                num_id.as_ref().filter(|_| override_level.is_some())
                            {
                                &mut out
                                    .numbering
                                    .get_mut(id)
                                    .ok_or_else(|| {
                                        WordPartError(format!("missing numbering instance {id}"))
                                    })?
                                    .override_levels
                            } else if let Some(id) = abstract_id.as_ref() {
                                &mut out
                                    .abstract_numbers
                                    .get_mut(id)
                                    .ok_or_else(|| {
                                        WordPartError(format!("missing abstract numbering {id}"))
                                    })?
                                    .levels
                            } else {
                                return Err(WordPartError(
                                    "Word numbering level has no abstractNum or lvlOverride owner"
                                        .into(),
                                ));
                            };
                            target.entry(lvl).or_insert(NumberingLevel {
                                level: lvl,
                                format: None,
                                text: None,
                                start: None,
                            });
                        }
                    }
                    b"lvlOverride" => {
                        override_level = attribute(&reader, &e, b"ilvl")?
                            .map(|v| v.parse::<u8>().map_err(xml_error))
                            .transpose()?;
                    }
                    b"abstractNumId" if num_id.is_some() => {
                        if let (Some(id), Some(value)) =
                            (num_id.as_ref(), attribute(&reader, &e, b"val")?)
                        {
                            out.numbering
                                .get_mut(id)
                                .ok_or_else(|| {
                                    WordPartError(format!("missing numbering instance {id}"))
                                })?
                                .abstract_id = value;
                        }
                    }
                    b"startOverride" => {
                        if let (Some(id), Some(lvl), Some(value)) = (
                            num_id.as_ref(),
                            override_level,
                            attribute(&reader, &e, b"val")?,
                        ) {
                            let start = value.parse().map_err(xml_error)?;
                            out.numbering
                                .get_mut(id)
                                .ok_or_else(|| {
                                    WordPartError(format!("missing numbering instance {id}"))
                                })?
                                .restart_starts
                                .insert(lvl, start);
                        }
                    }
                    b"start" | b"numFmt" | b"lvlText" if level.is_some() => {
                        let lvl = level.ok_or_else(|| {
                            WordPartError("Word numbering value has no level".into())
                        })?;
                        let target = if let Some(id) =
                            num_id.as_ref().filter(|_| override_level.is_some())
                        {
                            &mut out
                                .numbering
                                .get_mut(id)
                                .ok_or_else(|| {
                                    WordPartError(format!("missing numbering instance {id}"))
                                })?
                                .override_levels
                        } else if let Some(id) = abstract_id.as_ref() {
                            &mut out
                                .abstract_numbers
                                .get_mut(id)
                                .ok_or_else(|| {
                                    WordPartError(format!("missing abstract numbering {id}"))
                                })?
                                .levels
                        } else {
                            return Err(WordPartError(
                                "Word numbering value has no level owner".into(),
                            ));
                        };
                        if let Some(value) = attribute(&reader, &e, b"val")? {
                            let entry = target.get_mut(&lvl).ok_or_else(|| {
                                WordPartError(format!("missing Word numbering level {lvl}"))
                            })?;
                            match e.local_name().as_ref() {
                                b"start" => entry.start = Some(value.parse().map_err(xml_error)?),
                                b"numFmt" => entry.format = Some(value),
                                b"lvlText" => entry.text = Some(value),
                                _ => {
                                    return Err(WordPartError(
                                        "unsupported Word numbering value".into(),
                                    ));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok((ResolveResult::Bound(ns), Event::End(e))) if ns.as_ref() == WORD_NS => {
                match e.local_name().as_ref() {
                    b"abstractNum" => abstract_id = None,
                    b"num" => num_id = None,
                    b"lvl" => level = None,
                    b"lvlOverride" => override_level = None,
                    _ => {}
                }
            }
            Ok((_, Event::DocType(_))) => {
                return Err(WordPartError(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(e) => return Err(xml_error(e)),
        }
    }
    Ok(out)
}

/// Serialize abstract levels and numbering-instance restart overrides.
pub fn write_numbering(numbering: &WordNumbering) -> Vec<u8> {
    let mut xml = format!(
        r#"<w:numbering xmlns:w="{}">"#,
        String::from_utf8_lossy(WORD_NS)
    );
    for (id, abstract_num) in &numbering.abstract_numbers {
        xml.push_str(&format!(
            r#"<w:abstractNum w:abstractNumId="{}">"#,
            escape_xml(id)
        ));
        for (level, values) in &abstract_num.levels {
            xml.push_str(&format!(r#"<w:lvl w:ilvl="{level}">"#));
            if let Some(start) = values.start {
                xml.push_str(&format!(r#"<w:start w:val="{start}"/>"#));
            }
            if let Some(format) = &values.format {
                xml.push_str(&format!(r#"<w:numFmt w:val="{}"/>"#, escape_xml(format)));
            }
            if let Some(text) = &values.text {
                xml.push_str(&format!(r#"<w:lvlText w:val="{}"/>"#, escape_xml(text)));
            }
            xml.push_str("</w:lvl>");
        }
        xml.push_str("</w:abstractNum>");
    }
    for (id, instance) in &numbering.numbering {
        xml.push_str(&format!(
            r#"<w:num w:numId="{}"><w:abstractNumId w:val="{}"/>"#,
            escape_xml(id),
            escape_xml(&instance.abstract_id)
        ));
        for (level, values) in &instance.override_levels {
            xml.push_str(&format!(r#"<w:lvlOverride w:ilvl="{level}">"#));
            if let Some(start) = instance.restart_starts.get(level) {
                xml.push_str(&format!(r#"<w:startOverride w:val="{start}"/>"#));
            }
            xml.push_str(&format!(r#"<w:lvl w:ilvl="{level}">"#));
            if let Some(start) = values.start {
                xml.push_str(&format!(r#"<w:start w:val="{start}"/>"#));
            }
            if let Some(format) = &values.format {
                xml.push_str(&format!(r#"<w:numFmt w:val="{}"/>"#, escape_xml(format)));
            }
            if let Some(text) = &values.text {
                xml.push_str(&format!(r#"<w:lvlText w:val="{}"/>"#, escape_xml(text)));
            }
            xml.push_str("</w:lvl></w:lvlOverride>");
        }
        for (level, start) in &instance.restart_starts {
            if !instance.override_levels.contains_key(level) {
                xml.push_str(&format!(r#"<w:lvlOverride w:ilvl="{level}"><w:startOverride w:val="{start}"/></w:lvlOverride>"#));
            }
        }
        xml.push_str("</w:num>");
    }
    xml.push_str("</w:numbering>");
    xml.into_bytes()
}

/// Word revision markup policy. `All` retains marked insertions and deletions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevisionPolicy {
    Accept,
    Reject,
    All,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevisionKind {
    Insertion,
    Deletion,
}
impl RevisionPolicy {
    pub fn includes(self, kind: RevisionKind) -> bool {
        matches!(
            (self, kind),
            (Self::All, _)
                | (Self::Accept, RevisionKind::Insertion)
                | (Self::Reject, RevisionKind::Deletion)
        )
    }
}

/// Revision-marked text encountered in a main-part fragment, kept separate from rendered text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionText {
    pub kind: Option<RevisionKind>,
    pub text: String,
}
/// Read ordinary, inserted (`w:t`) and deleted (`w:delText`) text with revision ownership.
#[allow(deprecated)]
pub fn read_revision_text(xml: &[u8]) -> Result<Vec<RevisionText>, WordPartError> {
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack = Vec::new();
    let mut output = Vec::new();
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Start(e))) if ns.as_ref() == WORD_NS => {
                let name = e.local_name();
                let name = name.as_ref();
                if name == b"ins" {
                    stack.push(Some(RevisionKind::Insertion));
                } else if name == b"del" {
                    stack.push(Some(RevisionKind::Deletion));
                } else {
                    stack.push(None);
                }
            }
            Ok((ResolveResult::Bound(ns), Event::End(_))) if ns.as_ref() == WORD_NS => {
                stack.pop();
            }
            Ok((_, Event::Text(text))) => {
                let kind = stack.iter().rev().find_map(|kind| *kind);
                let text = text.decode().map_err(xml_error)?.into_owned();
                if !text.is_empty() {
                    output.push(RevisionText { kind, text });
                }
            }
            Ok((_, Event::CData(text))) => {
                let kind = stack.iter().rev().find_map(|kind| *kind);
                let text = text.decode().map_err(xml_error)?.into_owned();
                if !text.is_empty() {
                    output.push(RevisionText { kind, text });
                }
            }
            Ok((_, Event::DocType(_))) => {
                return Err(WordPartError(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(e) => return Err(xml_error(e)),
        }
    }
    Ok(output)
}

/// A note stores each direct block as an opaque serialized Word XML fragment.
/// Mapping those fragments into the document model belongs to the future main-part mapper.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WordNote {
    pub id: String,
    pub blocks: Vec<String>,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WordNotes {
    pub notes: BTreeMap<String, WordNote>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteKind {
    Footnote,
    Endnote,
}
/// Emit notes whose block fragments were supplied by a Word-aware mapper.
pub fn write_notes(notes: &WordNotes, kind: NoteKind) -> Vec<u8> {
    let (root, item) = match kind {
        NoteKind::Footnote => ("footnotes", "footnote"),
        NoteKind::Endnote => ("endnotes", "endnote"),
    };
    let mut xml = format!(
        r#"<w:{root} xmlns:w="{}">"#,
        String::from_utf8_lossy(WORD_NS)
    );
    for (id, note) in &notes.notes {
        xml.push_str(&format!(r#"<w:{item} w:id="{}">"#, escape_xml(id)));
        for block in &note.blocks {
            xml.push_str(block);
        }
        xml.push_str(&format!("</w:{item}>"));
    }
    xml.push_str(&format!("</w:{root}>"));
    xml.into_bytes()
}
#[allow(deprecated)]
pub fn read_notes(xml: &[u8]) -> Result<WordNotes, WordPartError> {
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut notes = WordNotes::default();
    let mut id: Option<String> = None;
    let mut blocks = Vec::new();
    let mut depth = 0usize;
    let mut fragment = String::new();
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Start(e))) if ns.as_ref() == WORD_NS => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if local == "footnote" || local == "endnote" {
                    id = attribute(&reader, &e, b"id")?;
                    blocks.clear();
                } else if id.is_some() && depth == 0 && (local == "p" || local == "tbl") {
                    depth = 1;
                    fragment.clear();
                    fragment.push_str(&format!("<w:{local}"));
                } else if depth > 0 {
                    depth += 1;
                    fragment.push_str(&format!("<w:{local}"));
                }
                for a in e.attributes().with_checks(true) {
                    let a = a.map_err(xml_error)?;
                    fragment.push_str(&format!(
                        " {}=\"{}\"",
                        String::from_utf8_lossy(a.key.as_ref()),
                        escape_xml(
                            &a.decoded_and_normalized_value(
                                quick_xml::XmlVersion::Implicit1_0,
                                reader.decoder()
                            )
                            .map_err(xml_error)?
                        )
                    ));
                }
                if depth > 0 {
                    fragment.push('>');
                }
            }
            Ok((ResolveResult::Bound(ns), Event::Empty(e))) if ns.as_ref() == WORD_NS => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if id.is_some() && depth == 0 && (local == "p" || local == "tbl") {
                    depth = 1;
                    fragment.clear();
                    fragment.push_str(&format!("<w:{local}"));
                } else if depth > 0 {
                    fragment.push_str(&format!("<w:{local}"));
                }
                for a in e.attributes().with_checks(true) {
                    let a = a.map_err(xml_error)?;
                    fragment.push_str(&format!(
                        " {}=\"{}\"",
                        String::from_utf8_lossy(a.key.as_ref()),
                        escape_xml(
                            &a.decoded_and_normalized_value(
                                quick_xml::XmlVersion::Implicit1_0,
                                reader.decoder()
                            )
                            .map_err(xml_error)?
                        )
                    ));
                }
                if depth > 0 {
                    fragment.push_str("/>");
                    if local == "p" || local == "tbl" {
                        blocks.push(std::mem::take(&mut fragment));
                        depth = 0;
                    }
                }
            }
            Ok((_, Event::Text(t))) if depth > 0 => {
                fragment.push_str(&escape_xml(
                    &t.xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(xml_error)?,
                ));
            }
            Ok((_, Event::GeneralRef(reference))) if depth > 0 => {
                fragment.push_str(&format!("&{};", reference.decode().map_err(xml_error)?));
            }
            Ok((_, Event::End(e))) if depth > 0 => {
                let local = String::from_utf8_lossy(e.local_name().as_ref().to_vec().as_slice())
                    .into_owned();
                fragment.push_str(&format!("</w:{local}>"));
                depth -= 1;
                if depth == 0 {
                    blocks.push(fragment.clone());
                }
            }
            Ok((ResolveResult::Bound(ns), Event::End(e)))
                if ns.as_ref() == WORD_NS
                    && (e.local_name().as_ref() == b"footnote"
                        || e.local_name().as_ref() == b"endnote") =>
            {
                if let Some(note_id) = id.take() {
                    notes.notes.insert(
                        note_id.clone(),
                        WordNote {
                            id: note_id,
                            blocks: std::mem::take(&mut blocks),
                        },
                    );
                }
            }
            Ok((_, Event::Eof)) => break,
            Ok((_, Event::DocType(_))) => {
                return Err(WordPartError(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok(_) => {}
            Err(e) => return Err(xml_error(e)),
        }
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    #[test]
    fn style_kinds_and_inheritance_are_part_scoped_and_cycles_fail() {
        let xml = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Body"><w:basedOn w:val="Base"/></w:style><w:style w:type="paragraph" w:styleId="Base"/><w:style w:type="character" w:styleId="Emphasis"/></w:styles>"#
        );
        let styles = read_styles(xml.as_bytes()).unwrap();
        assert_eq!(styles.styles["Body"].kind, StyleKind::Paragraph);
        assert_eq!(styles.styles["Emphasis"].kind, StyleKind::Character);
        assert_eq!(styles.inheritance_chain("Body").unwrap(), ["Body", "Base"]);
        let cycle = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="A"><w:basedOn w:val="B"/></w:style><w:style w:type="paragraph" w:styleId="B"><w:basedOn w:val="A"/></w:style></w:styles>"#
        );
        assert!(read_styles(cycle.as_bytes()).is_err());
    }
    #[test]
    fn numbering_keeps_two_levels_and_instance_restart_override() {
        let xml = format!(
            r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="7"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/></w:lvl></w:abstractNum><w:num w:numId="9"><w:abstractNumId w:val="7"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="4"/></w:lvlOverride></w:num></w:numbering>"#
        );
        let n = read_numbering(xml.as_bytes()).unwrap();
        assert_eq!(n.abstract_numbers["7"].levels.len(), 2);
        assert_eq!(n.numbering["9"].restart_starts[&0], 4);
        assert_eq!(n.numbering["9"].abstract_id, "7");
    }
    #[test]
    fn full_level_override_is_part_scoped_and_round_trips_without_panicking() {
        let xml = format!(
            r#"<w:numbering xmlns:w="{W}"><w:num w:numId="9"><w:abstractNumId w:val="7"/><w:lvlOverride w:ilvl="2"><w:startOverride w:val="5"/><w:lvl w:ilvl="2"><w:start w:val="3"/><w:numFmt w:val="upperRoman"/><w:lvlText w:val="%3."/></w:lvl></w:lvlOverride></w:num></w:numbering>"#
        );
        let numbering = read_numbering(xml.as_bytes()).unwrap();
        assert_eq!(
            numbering.numbering["9"].override_levels[&2],
            NumberingLevel {
                level: 2,
                format: Some("upperRoman".into()),
                text: Some("%3.".into()),
                start: Some(3),
            }
        );
        assert_eq!(numbering.numbering["9"].restart_starts[&2], 5);
        assert_eq!(
            read_numbering(&write_numbering(&numbering)).unwrap(),
            numbering
        );
    }

    #[test]
    fn numbering_malformed_level_state_returns_errors() {
        for xml in [
            format!(
                r#"<w:numbering xmlns:w="{W}"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:numbering>"#
            ),
            format!(
                r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="a"><w:lvl w:ilvl="bad"/></w:abstractNum></w:numbering>"#
            ),
        ] {
            assert!(read_numbering(xml.as_bytes()).is_err());
        }
    }

    #[test]
    fn part_serialization_round_trips_styles_and_numbering_resolution() {
        let styles = WordStyles {
            styles: BTreeMap::from([
                (
                    "P".into(),
                    WordStyle {
                        kind: StyleKind::Paragraph,
                        based_on: Some("Base".into()),
                    },
                ),
                (
                    "Base".into(),
                    WordStyle {
                        kind: StyleKind::Paragraph,
                        based_on: None,
                    },
                ),
                (
                    "C".into(),
                    WordStyle {
                        kind: StyleKind::Character,
                        based_on: None,
                    },
                ),
            ]),
        };
        assert_eq!(
            read_styles(&write_styles(&styles).unwrap()).unwrap(),
            styles
        );
        let numbering=read_numbering(format!(r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="a"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="n"><w:abstractNumId w:val="a"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="8"/></w:lvlOverride></w:num></w:numbering>"#).as_bytes()).unwrap();
        assert_eq!(
            read_numbering(&write_numbering(&numbering)).unwrap(),
            numbering
        );
    }
    #[test]
    fn revision_policy_and_two_block_note_preserve_part_data() {
        assert!(RevisionPolicy::Accept.includes(RevisionKind::Insertion));
        assert!(!RevisionPolicy::Accept.includes(RevisionKind::Deletion));
        assert!(RevisionPolicy::Reject.includes(RevisionKind::Deletion));
        assert!(!RevisionPolicy::Reject.includes(RevisionKind::Insertion));
        assert!(RevisionPolicy::All.includes(RevisionKind::Deletion));
        let revisions = read_revision_text(format!(r#"<w:p xmlns:w="{W}"><w:r><w:t>before</w:t></w:r><w:ins><w:r><w:t>added</w:t></w:r></w:ins><w:del><w:r><w:delText>removed</w:delText></w:r></w:del></w:p>"#).as_bytes()).unwrap();
        assert_eq!(
            revisions.iter().map(|item| item.kind).collect::<Vec<_>>(),
            [
                None,
                Some(RevisionKind::Insertion),
                Some(RevisionKind::Deletion)
            ]
        );
        assert_eq!(
            revisions
                .iter()
                .filter(|item| item.kind.is_none()
                    || RevisionPolicy::Accept.includes(item.kind.unwrap()))
                .map(|item| item.text.as_str())
                .collect::<Vec<_>>(),
            ["before", "added"]
        );
        assert_eq!(
            revisions
                .iter()
                .filter(|item| item.kind.is_none()
                    || RevisionPolicy::Reject.includes(item.kind.unwrap()))
                .map(|item| item.text.as_str())
                .collect::<Vec<_>>(),
            ["before", "removed"]
        );
        let xml = format!(
            r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="3"><w:p><w:pPr/><w:r><w:t>first &amp; safe</w:t><w:tab/><w:br/></w:r></w:p><w:p><w:pPr/><w:r><w:t>second &lt;safe&gt;</w:t></w:r></w:p></w:footnote></w:footnotes>"#
        );
        let notes = read_notes(xml.as_bytes()).unwrap();
        assert_eq!(notes.notes["3"].blocks.len(), 2);
        assert_eq!(
            notes.notes["3"].blocks,
            [
                "<w:p><w:pPr/><w:r><w:t>first &amp; safe</w:t><w:tab/><w:br/></w:r></w:p>",
                "<w:p><w:pPr/><w:r><w:t>second &lt;safe&gt;</w:t></w:r></w:p>"
            ]
        );
        assert_eq!(
            read_notes(&write_notes(&notes, NoteKind::Footnote)).unwrap(),
            notes
        );
    }
}
