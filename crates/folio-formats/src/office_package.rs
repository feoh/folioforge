//! OPC package manifests and source-part-scoped relationships for Office formats.
use crate::package::{
    Package, PackageError, PackageLimits, resolve_relationship, write_deterministic,
};
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Seek},
};

const CONTENT_TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELATIONSHIPS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_DOCUMENT_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelationshipTarget {
    Internal(String),
    External(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relationship {
    pub id: String,
    pub relationship_type: String,
    pub target: RelationshipTarget,
}

/// Content type declarations and resolved relationship maps for one OPC archive.
pub struct OfficePackage<R: Read + Seek> {
    package: Package<R>,
    content_types: BTreeMap<String, String>,
    relationships: BTreeMap<String, BTreeMap<String, Relationship>>,
}
impl<R: Read + Seek> OfficePackage<R> {
    pub fn open(reader: R, limits: PackageLimits) -> Result<Self, PackageError> {
        let mut package = Package::open(reader, limits)?;
        if !package.contains("[Content_Types].xml") {
            return Err(PackageError::InvalidName("[Content_Types].xml".into()));
        }
        let declarations =
            parse_content_types(&package.read("[Content_Types].xml")?, limits.max_xml_depth)?;
        let mut content_types = BTreeMap::new();
        for name in package.names() {
            if name == "[Content_Types].xml" {
                continue;
            }
            let media_type = declarations.overrides.get(name).or_else(|| {
                name.rsplit_once('.')
                    .and_then(|(_, ext)| declarations.defaults.get(ext))
            });
            let media_type = media_type.ok_or_else(|| {
                PackageError::Xml(format!("no content type declared for package part: {name}"))
            })?;
            if name.ends_with(".rels")
                && media_type != "application/vnd.openxmlformats-package.relationships+xml"
            {
                return Err(PackageError::Xml(format!(
                    "invalid content type for relationship part {name}: {media_type}"
                )));
            }
            content_types.insert(name.to_owned(), media_type.clone());
        }
        let rel_names: Vec<String> = package
            .names()
            .filter(|name| {
                name.ends_with(".rels")
                    && (name == &"_rels/.rels"
                        || name.starts_with("_rels/")
                        || name.contains("/_rels/"))
            })
            .map(str::to_owned)
            .collect();
        let mut relationships = BTreeMap::new();
        for rel_name in rel_names {
            let source = relationship_source(&rel_name)?;
            if !source.is_empty() && !package.contains(&source) {
                return Err(PackageError::InvalidName(format!(
                    "relationship source part missing: {source}"
                )));
            }
            let entries =
                parse_relationships(&package.read(&rel_name)?, &source, limits.max_xml_depth)?;
            for relationship in entries.values() {
                if let RelationshipTarget::Internal(target) = &relationship.target {
                    if !package.contains(target) {
                        return Err(PackageError::InvalidName(format!(
                            "relationship target missing: {target}"
                        )));
                    }
                }
            }
            relationships.insert(source, entries);
        }
        Ok(Self {
            package,
            content_types,
            relationships,
        })
    }
    pub fn part_names(&self) -> impl Iterator<Item = &str> {
        self.package.names()
    }
    pub fn content_type(&self, part: &str) -> Option<&str> {
        self.content_types.get(part).map(String::as_str)
    }
    pub fn relationships(&self, source_part: &str) -> Option<&BTreeMap<String, Relationship>> {
        self.relationships.get(source_part)
    }
    pub fn read_part(&mut self, part: &str) -> Result<Vec<u8>, PackageError> {
        self.package.read(part)
    }
    /// Locate the main document through the package-root relationship, never a guessed filename.
    pub fn office_document(&self) -> Result<&str, PackageError> {
        self.relationships
            .get("")
            .and_then(|rels| {
                rels.values()
                    .find(|r| r.relationship_type == OFFICE_DOCUMENT_REL)
            })
            .and_then(|r| match &r.target {
                RelationshipTarget::Internal(path) => Some(path.as_str()),
                RelationshipTarget::External(_) => None,
            })
            .ok_or_else(|| {
                PackageError::InvalidName("missing internal officeDocument relationship".into())
            })
    }
    pub fn related_parts(
        &self,
        source_part: &str,
        relationship_type_suffix: &str,
    ) -> impl Iterator<Item = &Relationship> {
        self.relationships(source_part)
            .into_iter()
            .flat_map(|rels| rels.values())
            .filter(move |r| r.relationship_type.ends_with(relationship_type_suffix))
    }
}

#[derive(Default)]
struct ContentDeclarations {
    defaults: BTreeMap<String, String>,
    overrides: BTreeMap<String, String>,
}
#[allow(deprecated)]
fn parse_content_types(
    xml: &[u8],
    max_xml_depth: usize,
) -> Result<ContentDeclarations, PackageError> {
    check_xml_depth(xml, max_xml_depth)?;
    validate_opc_xml_structure(xml, CONTENT_TYPES_NS, b"Types", &[b"Default", b"Override"])?;
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = ContentDeclarations::default();
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Empty(e) | Event::Start(e)))
                if ns.as_ref() == CONTENT_TYPES_NS.as_bytes() =>
            {
                let local = e.local_name();
                let local = local.as_ref();
                if local != b"Default" && local != b"Override" {
                    continue;
                }
                let mut ext = None;
                let mut part = None;
                let mut ty = None;
                for a in e.attributes().with_checks(true) {
                    let a = a.map_err(|e| PackageError::Xml(e.to_string()))?;
                    let key = a.key.local_name();
                    let value = a
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| PackageError::Xml(e.to_string()))?
                        .into_owned();
                    match key.as_ref() {
                        b"Extension" => ext = Some(value),
                        b"PartName" => part = Some(value),
                        b"ContentType" => ty = Some(value),
                        _ => {}
                    }
                }
                let ty = ty.ok_or_else(|| {
                    PackageError::Xml("content type declaration has no ContentType".into())
                })?;
                if local == b"Default" {
                    let ext =
                        ext.ok_or_else(|| PackageError::Xml("Default has no Extension".into()))?;
                    if out.defaults.insert(ext, ty).is_some() {
                        return Err(PackageError::Xml("duplicate default content type".into()));
                    }
                } else if local == b"Override" {
                    let part =
                        part.ok_or_else(|| PackageError::Xml("Override has no PartName".into()))?;
                    let part = part.strip_prefix('/').unwrap_or(&part).to_owned();
                    if out.overrides.insert(part, ty).is_some() {
                        return Err(PackageError::Xml("duplicate override content type".into()));
                    }
                }
            }
            Ok((_, Event::DocType(_))) => {
                return Err(PackageError::Xml(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(e) => return Err(PackageError::Xml(e.to_string())),
        }
    }
    Ok(out)
}
#[allow(deprecated)]
pub(crate) fn check_xml_depth(xml: &[u8], max_xml_depth: usize) -> Result<(), PackageError> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut root_seen = false;
    loop {
        buf.clear();
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element)) => {
                if stack.is_empty() {
                    if root_seen {
                        return Err(PackageError::Xml("multiple XML root elements".into()));
                    }
                    root_seen = true;
                }
                stack.push(element.name().as_ref().to_vec());
                if stack.len() > max_xml_depth {
                    return Err(PackageError::Limit("XML depth"));
                }
            }
            Ok(Event::Empty(_)) => {
                if stack.is_empty() {
                    if root_seen {
                        return Err(PackageError::Xml("multiple XML root elements".into()));
                    }
                    root_seen = true;
                }
                if stack.len().saturating_add(1) > max_xml_depth {
                    return Err(PackageError::Limit("XML depth"));
                }
            }
            Ok(Event::Text(text)) if stack.is_empty() => {
                let text = text
                    .decode()
                    .map_err(|error| PackageError::Xml(error.to_string()))?;
                if !text
                    .bytes()
                    .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                {
                    return Err(PackageError::Xml("text outside XML root element".into()));
                }
            }
            Ok(Event::CData(_)) if stack.is_empty() => {
                return Err(PackageError::Xml("text outside XML root element".into()));
            }
            Ok(Event::GeneralRef(_)) if stack.is_empty() => {
                return Err(PackageError::Xml("text outside XML root element".into()));
            }
            Ok(Event::End(element)) => {
                let expected = stack
                    .pop()
                    .ok_or_else(|| PackageError::Xml("unexpected closing XML element".into()))?;
                if expected.as_slice() != element.name().as_ref() {
                    return Err(PackageError::Xml("mismatched closing XML element".into()));
                }
            }
            Ok(Event::DocType(_)) => {
                return Err(PackageError::Xml(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(PackageError::Xml(error.to_string())),
        }
    }
    if !stack.is_empty() {
        return Err(PackageError::Xml("unclosed XML element".into()));
    }
    if !root_seen {
        return Err(PackageError::Xml("missing XML root element".into()));
    }
    Ok(())
}

#[allow(deprecated)]
fn validate_opc_xml_structure(
    xml: &[u8],
    expected_namespace: &str,
    expected_root: &[u8],
    declarations: &[&[u8]],
) -> Result<(), PackageError> {
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut root_seen = false;
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((namespace, Event::Start(element))) => {
                let namespace = match namespace {
                    ResolveResult::Bound(namespace) => namespace,
                    _ => return Err(PackageError::Xml("unbound OPC XML namespace".into())),
                };
                let local = element.local_name();
                if root_seen && depth == 0 {
                    return Err(PackageError::Xml("multiple OPC XML root elements".into()));
                }
                if !root_seen {
                    if namespace.as_ref() != expected_namespace.as_bytes()
                        || local.as_ref() != expected_root
                    {
                        return Err(PackageError::Xml("invalid OPC XML root element".into()));
                    }
                    root_seen = true;
                } else if namespace.as_ref() == expected_namespace.as_bytes()
                    && declarations.iter().any(|name| *name == local.as_ref())
                    && depth != 1
                {
                    return Err(PackageError::Xml(
                        "OPC declaration is not a direct child of its root".into(),
                    ));
                }
                depth += 1;
            }
            Ok((namespace, Event::Empty(element))) => {
                let namespace = match namespace {
                    ResolveResult::Bound(namespace) => namespace,
                    _ => return Err(PackageError::Xml("unbound OPC XML namespace".into())),
                };
                let local = element.local_name();
                if root_seen && depth == 0 {
                    return Err(PackageError::Xml("multiple OPC XML root elements".into()));
                }
                if !root_seen {
                    if namespace.as_ref() != expected_namespace.as_bytes()
                        || local.as_ref() != expected_root
                    {
                        return Err(PackageError::Xml("invalid OPC XML root element".into()));
                    }
                    root_seen = true;
                } else if namespace.as_ref() == expected_namespace.as_bytes()
                    && declarations.iter().any(|name| *name == local.as_ref())
                    && depth != 1
                {
                    return Err(PackageError::Xml(
                        "OPC declaration is not a direct child of its root".into(),
                    ));
                }
            }
            Ok((_, Event::End(_))) => depth -= 1,
            Ok((_, Event::Text(text))) if depth == 0 => {
                let text = text
                    .decode()
                    .map_err(|error| PackageError::Xml(error.to_string()))?;
                if !text
                    .chars()
                    .all(|character| matches!(character, ' ' | '\t' | '\r' | '\n'))
                {
                    return Err(PackageError::Xml(
                        "text outside OPC XML root element is not accepted".into(),
                    ));
                }
            }
            Ok((_, Event::CData(_) | Event::GeneralRef(_))) if depth == 0 => {
                return Err(PackageError::Xml(
                    "text outside OPC XML root element is not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(error) => return Err(PackageError::Xml(error.to_string())),
        }
    }
    if !root_seen {
        return Err(PackageError::Xml("missing OPC XML root element".into()));
    }
    Ok(())
}

fn relationship_source(rel: &str) -> Result<String, PackageError> {
    if rel == "_rels/.rels" {
        return Ok(String::new());
    }
    if let Some(file) = rel.strip_prefix("_rels/") {
        let source = file
            .strip_suffix(".rels")
            .filter(|source| !source.is_empty())
            .ok_or_else(|| PackageError::InvalidName(rel.into()))?;
        return Ok(source.into());
    }
    let (dir, file) = rel
        .rsplit_once("/_rels/")
        .ok_or_else(|| PackageError::InvalidName(rel.into()))?;
    let file = file
        .strip_suffix(".rels")
        .filter(|source| !source.is_empty())
        .ok_or_else(|| PackageError::InvalidName(rel.into()))?;
    Ok(format!("{dir}/{file}"))
}
#[allow(deprecated)]
fn parse_relationships(
    xml: &[u8],
    source: &str,
    max_xml_depth: usize,
) -> Result<BTreeMap<String, Relationship>, PackageError> {
    check_xml_depth(xml, max_xml_depth)?;
    validate_opc_xml_structure(xml, RELATIONSHIPS_NS, b"Relationships", &[b"Relationship"])?;
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut result = BTreeMap::new();
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Empty(e) | Event::Start(e)))
                if ns.as_ref() == RELATIONSHIPS_NS.as_bytes()
                    && e.local_name().as_ref() == b"Relationship" =>
            {
                let mut id = None;
                let mut kind = None;
                let mut target = None;
                let mut external = false;
                for a in e.attributes().with_checks(true) {
                    let a = a.map_err(|e| PackageError::Xml(e.to_string()))?;
                    let key = a.key.local_name();
                    let v = a
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| PackageError::Xml(e.to_string()))?
                        .into_owned();
                    match key.as_ref() {
                        b"Id" => id = Some(v),
                        b"Type" => kind = Some(v),
                        b"Target" => target = Some(v),
                        b"TargetMode" => {
                            external = match v.as_str() {
                                "Internal" => false,
                                "External" => true,
                                _ => {
                                    return Err(PackageError::Xml(format!(
                                        "invalid relationship TargetMode: {v}"
                                    )));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let id = id.ok_or_else(|| PackageError::Xml("relationship has no Id".into()))?;
                let relationship_type =
                    kind.ok_or_else(|| PackageError::Xml("relationship has no Type".into()))?;
                let target =
                    target.ok_or_else(|| PackageError::Xml("relationship has no Target".into()))?;
                let target = if external {
                    RelationshipTarget::External(target)
                } else {
                    RelationshipTarget::Internal(resolve_relationship(
                        if source.is_empty() { "_root" } else { source },
                        &target,
                    )?)
                };
                let rel = Relationship {
                    id: id.clone(),
                    relationship_type,
                    target,
                };
                if result.insert(id, rel).is_some() {
                    return Err(PackageError::Xml(
                        "duplicate relationship ID in source part".into(),
                    ));
                }
            }
            Ok((_, Event::DocType(_))) => {
                return Err(PackageError::Xml(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(e) => return Err(PackageError::Xml(e.to_string())),
        }
    }
    Ok(result)
}

/// Allocate collision-free stable rIds by advancing from the highest numeric suffix.
pub fn allocate_relationship_id(existing: &BTreeSet<String>) -> String {
    let next = existing
        .iter()
        .filter_map(|id| id.strip_prefix("rId")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    format!("rId{next}")
}
/// Overlay authored members on a reference package. Unauthored theme/media/styles and
/// other parts are retained byte-for-byte; active content is never interpreted or run.
pub fn overlay_parts<R: Read + Seek>(
    reference: R,
    authored: BTreeMap<String, Vec<u8>>,
    limits: PackageLimits,
) -> Result<Vec<u8>, PackageError> {
    let mut package = OfficePackage::open(reference, limits)?;
    package.package.reset_read_total();
    let mut members = BTreeMap::new();
    for name in package.part_names().map(str::to_owned).collect::<Vec<_>>() {
        members.insert(name.clone(), package.read_part(&name)?);
    }
    for (name, bytes) in authored {
        members.insert(name, bytes);
    }
    let output = write_deterministic(&members)?;
    let mut bounded = Package::open(std::io::Cursor::new(output.as_slice()), limits)?;
    for name in bounded.names().map(str::to_owned).collect::<Vec<_>>() {
        bounded.read(&name)?;
    }
    OfficePackage::open(std::io::Cursor::new(output.as_slice()), limits)?;
    Ok(output)
}

/// Return style inheritance links (style ID -> based-on style ID) from a Word styles part.
pub fn style_inheritance(xml: &[u8]) -> Result<BTreeMap<String, String>, PackageError> {
    style_inheritance_with_max_depth(xml, PackageLimits::default().max_xml_depth)
}

/// Return style inheritance links while enforcing the caller's XML nesting limit.
#[allow(deprecated)]
pub fn style_inheritance_with_max_depth(
    xml: &[u8],
    max_xml_depth: usize,
) -> Result<BTreeMap<String, String>, PackageError> {
    check_xml_depth(xml, max_xml_depth)?;
    const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut current: Option<String> = None;
    let mut map = BTreeMap::new();
    loop {
        buf.clear();
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Start(e) | Event::Empty(e)))
                if ns.as_ref() == WORD_NS.as_bytes() =>
            {
                if e.local_name().as_ref() == b"style" {
                    current = None;
                    for attribute in e.attributes().with_checks(true) {
                        let attribute =
                            attribute.map_err(|error| PackageError::Xml(error.to_string()))?;
                        if attribute.key.local_name().as_ref() == b"styleId" {
                            current = Some(
                                attribute
                                    .decoded_and_normalized_value(
                                        quick_xml::XmlVersion::Implicit1_0,
                                        reader.decoder(),
                                    )
                                    .map_err(|error| PackageError::Xml(error.to_string()))?
                                    .into_owned(),
                            );
                        }
                    }
                }
                if e.local_name().as_ref() == b"basedOn" {
                    if let Some(style) = current.clone() {
                        let mut parent = None;
                        for attribute in e.attributes().with_checks(true) {
                            let attribute =
                                attribute.map_err(|error| PackageError::Xml(error.to_string()))?;
                            if attribute.key.local_name().as_ref() == b"val" {
                                parent = Some(
                                    attribute
                                        .decoded_and_normalized_value(
                                            quick_xml::XmlVersion::Implicit1_0,
                                            reader.decoder(),
                                        )
                                        .map_err(|error| PackageError::Xml(error.to_string()))?
                                        .into_owned(),
                                );
                            }
                        }
                        if let Some(parent) = parent {
                            map.insert(style, parent);
                        }
                    }
                }
            }
            Ok((ResolveResult::Bound(ns), Event::End(e)))
                if ns.as_ref() == WORD_NS.as_bytes() && e.local_name().as_ref() == b"style" =>
            {
                current = None
            }
            Ok((_, Event::DocType(_))) => {
                return Err(PackageError::Xml(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(e) => return Err(PackageError::Xml(e.to_string())),
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, io::Cursor};

    #[test]
    fn xml_depth_check_requires_one_root_and_rejects_outside_text() {
        for xml in [
            &b""[..],
            &b"   <!-- comment --> <?instruction data?>"[..],
            &b"<root/><other/>"[..],
            &b"text<root/>"[..],
            &b"<root/>text"[..],
            &b"<root/>&#106;"[..],
            &b"<root/><![CDATA[text]]>"[..],
        ] {
            assert!(check_xml_depth(xml, 8).is_err(), "accepted {xml:?}");
        }

        for xml in [
            &b"<?xml version=\"1.0\"?><!-- before --><root/> <!-- after -->"[..],
            &b"\t\r\n<root/>\r\n"[..],
        ] {
            assert!(check_xml_depth(xml, 8).is_ok(), "rejected {xml:?}");
        }
    }

    fn tiny() -> Vec<u8> {
        write_deterministic(&BTreeMap::from([
 ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/custom/book.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec()),
 ("_rels/.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="custom/book.xml"/></Relationships>"#.to_vec()),
 ("custom/book.xml".into(),b"book".to_vec()), ("custom/_rels/book.xml.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="image" Target="../media/a.png"/><Relationship Id="rId2" Type="hyperlink" Target="https://example.test/" TargetMode="External"/></Relationships>"#.to_vec()),
 ("custom2/other.xml".into(),b"other".to_vec()), ("custom2/_rels/other.xml.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="image" Target="../media/a.png"/></Relationships>"#.to_vec()),
 ("media/a.png".into(),vec![1,2]), ("media/b.png".into(),vec![1,2]),
 ])).unwrap()
    }
    #[test]
    fn relationship_ids_are_source_scoped_targets_resolved_and_root_document_found() {
        let p = OfficePackage::open(Cursor::new(tiny()), PackageLimits::default()).unwrap();
        assert_eq!(p.office_document().unwrap(), "custom/book.xml");
        assert_eq!(
            p.relationships("custom/book.xml").unwrap()["rId1"].target,
            RelationshipTarget::Internal("media/a.png".into())
        );
        assert_eq!(
            p.relationships("custom2/other.xml").unwrap()["rId1"].target,
            RelationshipTarget::Internal("media/a.png".into())
        );
        assert!(matches!(
            p.relationships("custom/book.xml").unwrap()["rId2"].target,
            RelationshipTarget::External(_)
        ));
        assert_eq!(p.content_type("media/a.png"), Some("image/png"));
    }
    #[test]
    fn cyclic_internal_relationships_are_bounded_and_kept_source_scoped() {
        let relationships = |target: &str| {
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="part" Target="{target}"/></Relationships>"#
            )
            .into_bytes()
        };
        let bytes = write_deterministic(&BTreeMap::from([
            (
                "[Content_Types].xml".into(),
                br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#.to_vec(),
            ),
            ("_rels/.rels".into(), relationships("a.xml")),
            ("a.xml".into(), b"a".to_vec()),
            ("_rels/a.xml.rels".into(), relationships("b.xml")),
            ("b.xml".into(), b"b".to_vec()),
            ("_rels/b.xml.rels".into(), relationships("a.xml")),
        ]))
        .unwrap();
        let package = OfficePackage::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert_eq!(
            package.relationships("a.xml").unwrap()["rId1"].target,
            RelationshipTarget::Internal("b.xml".into())
        );
        assert_eq!(
            package.relationships("b.xml").unwrap()["rId1"].target,
            RelationshipTarget::Internal("a.xml".into())
        );
    }

    #[test]
    fn missing_internal_target_is_rejected_and_duplicate_images_remain_distinct_parts() {
        let bytes = tiny();
        let p = OfficePackage::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert_eq!(
            p.part_names().filter(|n| n.starts_with("media/")).count(),
            2
        );
        let mut parts=BTreeMap::from([("[Content_Types].xml".into(),br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#.to_vec()),("_rels/.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x" Target="missing.xml"/></Relationships>"#.to_vec())]);
        let bad = write_deterministic(&parts).unwrap();
        assert!(OfficePackage::open(Cursor::new(bad), PackageLimits::default()).is_err());
        parts.insert("styles.xml".into(), b"user styles".to_vec());
    }
    #[test]
    fn overlay_counts_reference_parts_once_against_total_limit() {
        let mut package = Package::open(Cursor::new(tiny()), PackageLimits::default()).unwrap();
        let reference_total = package
            .names()
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .iter()
            .map(|name| package.read(name).unwrap().len() as u64)
            .sum::<u64>();
        let limits = PackageLimits {
            max_total_bytes: reference_total,
            ..PackageLimits::default()
        };
        assert!(overlay_parts(Cursor::new(tiny()), BTreeMap::new(), limits).is_ok());
    }

    #[test]
    fn overlay_enforces_member_limit_for_authored_parts() {
        let limits = PackageLimits {
            max_member_bytes: 512,
            ..PackageLimits::default()
        };
        let result = overlay_parts(
            Cursor::new(tiny()),
            BTreeMap::from([("custom/large.xml".into(), vec![b'x'; 513])]),
            limits,
        );
        assert!(matches!(result, Err(PackageError::Limit("member bytes"))));
    }

    #[test]
    fn overlay_enforces_total_limit_across_authored_parts() {
        let mut package = Package::open(Cursor::new(tiny()), PackageLimits::default()).unwrap();
        let reference_total = package
            .names()
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .iter()
            .map(|name| package.read(name).unwrap().len() as u64)
            .sum::<u64>();
        let limits = PackageLimits {
            max_total_bytes: reference_total + 1,
            ..PackageLimits::default()
        };
        let result = overlay_parts(
            Cursor::new(tiny()),
            BTreeMap::from([("custom/extra.xml".into(), b"xx".to_vec())]),
            limits,
        );
        assert!(matches!(result, Err(PackageError::Limit("total bytes"))));
    }

    #[test]
    fn overlay_accepts_authored_parts_at_inclusive_total_limit() {
        let mut package = Package::open(Cursor::new(tiny()), PackageLimits::default()).unwrap();
        let reference_total = package
            .names()
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .iter()
            .map(|name| package.read(name).unwrap().len() as u64)
            .sum::<u64>();
        let authored = BTreeMap::from([("custom/new.xml".into(), b"x".to_vec())]);
        let limits = PackageLimits {
            max_total_bytes: reference_total + 1,
            ..PackageLimits::default()
        };
        assert!(overlay_parts(Cursor::new(tiny()), authored, limits).is_ok());
    }

    #[test]
    fn overlay_rejects_authored_part_without_content_type_declaration() {
        let result = overlay_parts(
            Cursor::new(tiny()),
            BTreeMap::from([("custom/new-part.bin".into(), b"authored".to_vec())]),
            PackageLimits::default(),
        );

        assert!(
            matches!(result, Err(PackageError::Xml(message)) if message.contains("no content type declared for package part: custom/new-part.bin"))
        );
    }

    #[test]
    fn overlay_rejects_authored_relationship_to_missing_internal_target() {
        let result = overlay_parts(
            Cursor::new(tiny()),
            BTreeMap::from([(
                "custom/_rels/book.xml.rels".into(),
                br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="image" Target="../media/missing.png"/></Relationships>"#.to_vec(),
            )]),
            PackageLimits::default(),
        );

        assert!(
            matches!(result, Err(PackageError::InvalidName(message)) if message.contains("relationship target missing: media/missing.png"))
        );
    }

    #[test]
    fn writer_overlay_preserves_valid_opc_graph_and_reference_parts() {
        let reference = write_deterministic(&BTreeMap::from([
            (
                "[Content_Types].xml".into(),
                br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/custom/book.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/custom/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/custom/theme.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>"#.to_vec(),
            ),
            (
                "_rels/.rels".into(),
                br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="custom/book.xml"/></Relationships>"#.to_vec(),
            ),
            ("custom/book.xml".into(), b"old document".to_vec()),
            (
                "custom/styles.xml".into(),
                br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="UserBase"/><w:style w:styleId="UserBody"><w:basedOn w:val="UserBase"/></w:style></w:styles>"#.to_vec(),
            ),
            ("custom/theme.xml".into(), b"user theme".to_vec()),
            ("media/a.png".into(), vec![1, 2, 3]),
            ("media/b.png".into(), vec![1, 2, 3]),
            (
                "custom2/other.xml".into(),
                b"another source".to_vec(),
            ),
            (
                "custom2/_rels/other.xml.rels".into(),
                br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="image" Target="../media/a.png"/></Relationships>"#.to_vec(),
            ),
        ]))
        .unwrap();
        let out = overlay_parts(
            Cursor::new(reference),
            BTreeMap::from([
                ("custom/book.xml".into(), b"authored document".to_vec()),
                (
                    "custom/_rels/book.xml.rels".into(),
                    br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="image" Target="../media/a.png"/><Relationship Id="rId2" Type="styles" Target="styles.xml"/><Relationship Id="rId3" Type="theme" Target="theme.xml"/><Relationship Id="rId4" Type="hyperlink" Target="https://example.test/" TargetMode="External"/></Relationships>"#.to_vec(),
                ),
                (
                    "[Content_Types].xml".into(),
                    br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/custom/book.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/custom/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/custom/theme.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>"#.to_vec(),
                ),
            ]),
            PackageLimits::default(),
        )
        .unwrap();
        let mut package = OfficePackage::open(Cursor::new(out), PackageLimits::default()).unwrap();
        assert_eq!(package.office_document().unwrap(), "custom/book.xml");
        assert_eq!(
            package.content_type("custom/book.xml"),
            Some(
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            )
        );
        assert_eq!(
            package.content_type("custom/styles.xml"),
            Some("application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml")
        );
        assert_eq!(
            package.content_type("custom/theme.xml"),
            Some("application/vnd.openxmlformats-officedocument.theme+xml")
        );
        assert_eq!(package.content_type("media/a.png"), Some("image/png"));
        assert_eq!(
            package.content_type("_rels/.rels"),
            Some("application/vnd.openxmlformats-package.relationships+xml")
        );
        assert_eq!(
            package.content_type("custom/_rels/book.xml.rels"),
            Some("application/vnd.openxmlformats-package.relationships+xml")
        );
        assert_eq!(
            package.read_part("custom/book.xml").unwrap(),
            b"authored document"
        );
        let style_bytes = package.read_part("custom/styles.xml").unwrap();
        let inherited = style_inheritance(&style_bytes).unwrap();
        assert_eq!(
            inherited.get("UserBody").map(String::as_str),
            Some("UserBase")
        );
        assert_eq!(
            package.read_part("custom/theme.xml").unwrap(),
            b"user theme"
        );
        assert_eq!(
            package.read_part("media/a.png").unwrap(),
            package.read_part("media/b.png").unwrap()
        );
        assert_eq!(
            package.relationships("custom2/other.xml").unwrap()["rId1"].target,
            RelationshipTarget::Internal("media/a.png".into())
        );
        let relationships = package.relationships("custom/book.xml").unwrap();
        for relationship in relationships.values() {
            if let RelationshipTarget::Internal(target) = &relationship.target {
                assert!(package.part_names().any(|name| name == target));
            }
        }
        assert_eq!(
            allocate_relationship_id(&BTreeSet::from(["rId1".into(), "rId3".into()])),
            "rId4"
        );
    }
    #[test]
    fn style_inheritance_propagates_malformed_style_id_and_based_on_values() {
        let malformed_id = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="&#xD800;"/></w:styles>"#;
        let malformed_parent = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="Mine"><w:basedOn w:val="&#xD800;"/></w:style></w:styles>"#;
        assert!(matches!(
            style_inheritance(malformed_id),
            Err(PackageError::Xml(_))
        ));
        assert!(matches!(
            style_inheritance(malformed_parent),
            Err(PackageError::Xml(_))
        ));
    }
    #[test]
    fn every_part_requires_content_type_and_relationship_parts_require_the_opc_type() {
        let relationships = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x" Target="part.xml"/></Relationships>"#;
        let root_rels = ("_rels/.rels".into(), relationships.to_vec());
        let document = ("part.xml".into(), b"part".to_vec());

        let missing_ordinary_type = write_deterministic(&BTreeMap::from([
            (
                "[Content_Types].xml".into(),
                br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#.to_vec(),
            ),
            root_rels.clone(),
            document.clone(),
        ]))
        .unwrap();
        assert!(matches!(
            OfficePackage::open(Cursor::new(missing_ordinary_type), PackageLimits::default()),
            Err(PackageError::Xml(_))
        ));

        let missing_relationship_type = write_deterministic(&BTreeMap::from([
            (
                "[Content_Types].xml".into(),
                br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_vec(),
            ),
            root_rels.clone(),
            document.clone(),
        ]))
        .unwrap();
        assert!(matches!(
            OfficePackage::open(
                Cursor::new(missing_relationship_type),
                PackageLimits::default()
            ),
            Err(PackageError::Xml(_))
        ));

        let wrong_relationship_type = write_deterministic(&BTreeMap::from([
            (
                "[Content_Types].xml".into(),
                br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/_rels/.rels" ContentType="application/xml"/></Types>"#.to_vec(),
            ),
            root_rels,
            document,
        ]))
        .unwrap();
        assert!(matches!(
            OfficePackage::open(
                Cursor::new(wrong_relationship_type),
                PackageLimits::default()
            ),
            Err(PackageError::Xml(_))
        ));
    }
    #[test]
    fn opc_content_type_and_relationship_xml_respect_configured_depth() {
        let content_types = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><x><y><z/></y></x></Types>"#;
        assert!(parse_content_types(content_types, 4).is_ok());
        assert!(matches!(
            parse_content_types(content_types, 3),
            Err(PackageError::Limit("XML depth"))
        ));

        let relationships = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x" Target="part.xml"/><x><y><z/></y></x></Relationships>"#;
        assert!(parse_relationships(relationships, "", 4).is_ok());
        assert!(matches!(
            parse_relationships(relationships, "", 3),
            Err(PackageError::Limit("XML depth"))
        ));
    }

    #[test]
    fn opc_xml_requires_expected_roots_and_direct_declarations() {
        assert!(parse_content_types(
            br#"<Wrong xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Wrong>"#,
            8
        ).is_err());
        assert!(parse_relationships(
            br#"<Wrong xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="x" Target="x"/></Wrong>"#,
            "",
            8
        ).is_err());
        assert!(parse_content_types(
            br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><x><Default Extension="xml" ContentType="application/xml"/></x></Types>"#,
            8
        ).is_err());
        assert!(parse_relationships(
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><x><Relationship Id="r" Type="x" Target="x"/></x></Relationships>"#,
            "",
            8
        ).is_err());
    }

    #[test]
    fn opc_xml_rejects_non_whitespace_text_outside_root() {
        for xml in [
            &b"junk<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"
                [..],
            &b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>junk"
                [..],
            &b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>&#106;"
                [..],
        ] {
            assert!(parse_content_types(xml, 8).is_err());
        }
        for xml in [
            &b"junk<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>"[..],
            &b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>junk"[..],
            &b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/><![CDATA[junk]]>"[..],
        ] {
            assert!(parse_relationships(xml, "", 8).is_err());
        }
    }

    #[test]
    fn opc_xml_allows_whitespace_comments_processing_instructions_and_declaration_around_root() {
        let content_types = br#"<?xml version="1.0"?> <!-- before --> <?before root?> <Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/> <!-- after --> <?after root?> "#;
        assert!(parse_content_types(content_types, 8).is_ok());

        let relationships = b"\t\r\n<!-- before --> <?before root?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/> \r\n\t<!-- after -->";
        assert!(parse_relationships(relationships, "", 8).is_ok());
    }

    #[test]
    fn opc_xml_rejects_mismatched_and_unclosed_tags_and_doctypes() {
        for xml in [
            &b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"></Wrong>"[..],
            &b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">"[..],
            &b"<!DOCTYPE Types><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"[..],
        ] {
            assert!(parse_content_types(xml, 8).is_err());
        }
        for xml in [
            &b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Wrong>"[..],
            &b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"[..],
            &b"<!DOCTYPE Relationships><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>"[..],
        ] {
            assert!(parse_relationships(xml, "", 8).is_err());
        }
    }

    #[test]
    fn relationship_part_requires_existing_source_part() {
        let archive = write_deterministic(&BTreeMap::from([
            ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#.to_vec()),
            ("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#.to_vec()),
            ("word/_rels/missing.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#.to_vec()),
        ])).unwrap();
        assert!(matches!(
            OfficePackage::open(Cursor::new(archive), PackageLimits::default()),
            Err(PackageError::InvalidName(message)) if message.contains("relationship source part missing: word/missing.xml")
        ));
    }

    #[test]
    fn root_level_relationship_parts_require_and_resolve_their_source() {
        let content_types = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#;
        let relationships = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#;

        let missing_source = write_deterministic(&BTreeMap::from([
            ("[Content_Types].xml".into(), content_types.to_vec()),
            ("_rels/.rels".into(), relationships.to_vec()),
            ("_rels/orphan.xml.rels".into(), relationships.to_vec()),
        ]))
        .unwrap();
        assert!(matches!(
            OfficePackage::open(Cursor::new(missing_source), PackageLimits::default()),
            Err(PackageError::InvalidName(message))
                if message.contains("relationship source part missing: orphan.xml")
        ));

        let valid_source = write_deterministic(&BTreeMap::from([
            ("[Content_Types].xml".into(), content_types.to_vec()),
            ("_rels/.rels".into(), relationships.to_vec()),
            ("source.xml".into(), b"source".to_vec()),
            ("_rels/source.xml.rels".into(), relationships.to_vec()),
        ]))
        .unwrap();
        let package =
            OfficePackage::open(Cursor::new(valid_source), PackageLimits::default()).unwrap();
        assert!(package.relationships("source.xml").is_some());
        assert!(package.relationships("").is_some());
    }

    #[test]
    fn word_style_xml_respects_configured_depth_boundary() {
        let styles = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="Base"><w:basedOn w:val="Other"></w:basedOn></w:style></w:styles>"#;
        assert!(style_inheritance_with_max_depth(styles, 3).is_ok());
        assert!(matches!(
            style_inheritance_with_max_depth(styles, 2),
            Err(PackageError::Limit("XML depth"))
        ));
    }

    #[test]
    fn invalid_relationship_target_mode_is_rejected() {
        let mut parts = BTreeMap::from([
            ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_vec()),
            ("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x" Target="part.xml" TargetMode="Sideways"/></Relationships>"#.to_vec()),
            ("part.xml".into(), b"part".to_vec()),
        ]);
        let invalid = write_deterministic(&parts).unwrap();
        assert!(matches!(
            OfficePackage::open(Cursor::new(invalid), PackageLimits::default()),
            Err(PackageError::Xml(_))
        ));
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x" Target="part.xml" TargetMode="Internal"/></Relationships>"#.to_vec());
        assert!(
            OfficePackage::open(
                Cursor::new(write_deterministic(&parts).unwrap()),
                PackageLimits::default()
            )
            .is_ok()
        );
    }
    #[test]
    fn user_styles_and_inheritance_are_readable() {
        let links=style_inheritance(br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="Base"/><w:style w:styleId="Mine"><w:basedOn w:val="Base"/></w:style></w:styles>"#).unwrap();
        assert_eq!(links.get("Mine").map(String::as_str), Some("Base"));
    }
}
