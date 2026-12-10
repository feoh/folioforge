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
        let declarations = parse_content_types(&package.read("[Content_Types].xml")?)?;
        let mut content_types = BTreeMap::new();
        for name in package.names() {
            if name == "[Content_Types].xml" || name.ends_with(".rels") {
                continue;
            }
            let key = format!("/{name}");
            let media_type = declarations.overrides.get(&key).or_else(|| {
                name.rsplit_once('.')
                    .and_then(|(_, ext)| declarations.defaults.get(ext))
            });
            if let Some(media_type) = media_type {
                content_types.insert(name.to_owned(), media_type.clone());
            }
        }
        let rel_names: Vec<String> = package
            .names()
            .filter(|name| {
                name.ends_with(".rels") && (name == &"_rels/.rels" || name.contains("/_rels/"))
            })
            .map(str::to_owned)
            .collect();
        let mut relationships = BTreeMap::new();
        for rel_name in rel_names {
            let source = relationship_source(&rel_name)?;
            let entries = parse_relationships(&package.read(&rel_name)?, &source)?;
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
fn parse_content_types(xml: &[u8]) -> Result<ContentDeclarations, PackageError> {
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
                        .decode_and_unescape_value(reader.decoder())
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
fn relationship_source(rel: &str) -> Result<String, PackageError> {
    if rel == "_rels/.rels" {
        return Ok(String::new());
    }
    let (dir, file) = rel
        .rsplit_once("/_rels/")
        .ok_or_else(|| PackageError::InvalidName(rel.into()))?;
    let file = file
        .strip_suffix(".rels")
        .ok_or_else(|| PackageError::InvalidName(rel.into()))?;
    Ok(format!("{dir}/{file}"))
}
#[allow(deprecated)]
fn parse_relationships(
    xml: &[u8],
    source: &str,
) -> Result<BTreeMap<String, Relationship>, PackageError> {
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
                        .decode_and_unescape_value(reader.decoder())
                        .map_err(|e| PackageError::Xml(e.to_string()))?
                        .into_owned();
                    match key.as_ref() {
                        b"Id" => id = Some(v),
                        b"Type" => kind = Some(v),
                        b"Target" => target = Some(v),
                        b"TargetMode" => external = v == "External",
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
    let mut package = Package::open(reference, limits)?;
    let mut members = BTreeMap::new();
    for name in package.names().map(str::to_owned).collect::<Vec<_>>() {
        members.insert(name.clone(), package.read(&name)?);
    }
    for (name, bytes) in authored {
        members.insert(name, bytes);
    }
    write_deterministic(&members)
}

/// Return style inheritance links (style ID -> based-on style ID) from a Word styles part.
#[allow(deprecated)]
pub fn style_inheritance(xml: &[u8]) -> Result<BTreeMap<String, String>, PackageError> {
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
                    current = e
                        .attributes()
                        .with_checks(true)
                        .filter_map(Result::ok)
                        .find(|a| a.key.local_name().as_ref() == b"styleId")
                        .and_then(|a| {
                            a.decode_and_unescape_value(reader.decoder())
                                .ok()
                                .map(|v| v.into_owned())
                        });
                }
                if e.local_name().as_ref() == b"basedOn" {
                    if let Some(style) = current.clone() {
                        if let Some(parent) = e
                            .attributes()
                            .with_checks(true)
                            .filter_map(Result::ok)
                            .find(|a| a.key.local_name().as_ref() == b"val")
                            .and_then(|a| {
                                a.decode_and_unescape_value(reader.decoder())
                                    .ok()
                                    .map(|v| v.into_owned())
                            })
                        {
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
    fn tiny() -> Vec<u8> {
        write_deterministic(&BTreeMap::from([
 ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/custom/book.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec()),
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
    fn missing_internal_target_is_rejected_and_duplicate_images_remain_distinct_parts() {
        let bytes = tiny();
        let p = OfficePackage::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert_eq!(
            p.part_names().filter(|n| n.starts_with("media/")).count(),
            2
        );
        let mut parts=BTreeMap::from([("[Content_Types].xml".into(),br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#.to_vec()),("_rels/.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x" Target="missing.xml"/></Relationships>"#.to_vec())]);
        let bad = write_deterministic(&parts).unwrap();
        assert!(OfficePackage::open(Cursor::new(bad), PackageLimits::default()).is_err());
        parts.insert("styles.xml".into(), b"user styles".to_vec());
    }
    #[test]
    fn writer_overlay_preserves_reference_members_and_allocates_ids() {
        let base = write_deterministic(&BTreeMap::from([
            ("theme/theme1.xml".into(), b"theme".to_vec()),
            ("word/styles.xml".into(), b"user styles".to_vec()),
            ("doc.xml".into(), b"old".to_vec()),
        ]))
        .unwrap();
        let out = overlay_parts(
            Cursor::new(base),
            BTreeMap::from([("doc.xml".into(), b"new".to_vec())]),
            PackageLimits::default(),
        )
        .unwrap();
        let mut p = Package::open(Cursor::new(out), PackageLimits::default()).unwrap();
        assert_eq!(p.read("theme/theme1.xml").unwrap(), b"theme");
        assert_eq!(p.read("word/styles.xml").unwrap(), b"user styles");
        assert_eq!(p.read("doc.xml").unwrap(), b"new");
        assert_eq!(
            allocate_relationship_id(&BTreeSet::from(["rId1".into(), "rId3".into()])),
            "rId4"
        );
    }
    #[test]
    fn user_styles_and_inheritance_are_readable() {
        let links=style_inheritance(br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="Base"/><w:style w:styleId="Mine"><w:basedOn w:val="Base"/></w:style></w:styles>"#).unwrap();
        assert_eq!(links.get("Mine").map(String::as_str), Some("Base"));
    }
}
