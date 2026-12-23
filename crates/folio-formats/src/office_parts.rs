//! Reading of Office packages as element trees, shared by the PPTX and XLSX readers.
use crate::{
    docx::xml,
    package::{Package, PackageLimits},
    xml_tree::{self, Content, Element},
};
use folio_core::{model::ValidationLimits, resource::ConversionContext};
use std::io::Cursor;

pub(crate) struct Relationship {
    pub(crate) id: String,
    /// Last segment of the relationship type, such as `slideLayout`.
    pub(crate) kind: String,
    /// Package path, or the address if the target is external.
    pub(crate) target: String,
    /// The address as written.
    pub(crate) address: String,
    pub(crate) external: bool,
}

/// Relationships of one part, in file order.
#[derive(Default)]
pub(crate) struct Relationships(pub(crate) Vec<Relationship>);

impl Relationships {
    pub(crate) fn by_id(&self, id: &str) -> Option<&Relationship> {
        self.0.iter().find(|relationship| relationship.id == id)
    }

    pub(crate) fn by_kind(&self, kind: &str) -> Option<&Relationship> {
        self.0.iter().find(|relationship| relationship.kind == kind)
    }
}

pub(crate) struct OfficeParts<'a> {
    package: Package<Cursor<&'a [u8]>>,
    limits: ValidationLimits,
}

impl<'a> OfficeParts<'a> {
    pub(crate) fn open(source: &'a [u8], context: &ConversionContext) -> Result<Self, String> {
        let limits = PackageLimits {
            max_members: context.max_package_members(),
            max_member_bytes: context.max_input_bytes(),
            max_total_bytes: context.max_package_bytes(),
            max_xml_depth: context.max_xml_depth(),
            ..PackageLimits::default()
        };
        Ok(Self {
            package: Package::open(Cursor::new(source), limits).map_err(|e| e.to_string())?,
            limits: ValidationLimits {
                max_depth: context.max_xml_depth(),
                max_nodes: context.validation_limits().max_nodes,
            },
        })
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.package.contains(name)
    }

    pub(crate) fn bytes(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.package
            .read(name)
            .map_err(|error| format!("{name}: {error}"))
    }

    /// Root element of a part, or `None` if the package has no such part.
    pub(crate) fn part(&mut self, name: &str) -> Result<Option<Element>, String> {
        if !self.contains(name) {
            return Ok(None);
        }
        let bytes = self.bytes(name)?;
        let source = std::str::from_utf8(&bytes)
            .map_err(|error| format!("{name}: {error}"))?
            .trim_start_matches('\u{feff}');
        xml_tree::parse(source, self.limits)
            .map_err(|error| format!("{name}: {error}"))?
            .into_iter()
            .find_map(|content| match content {
                Content::Element(element) => Some(element),
                Content::Text(_) => None,
            })
            .map(Some)
            .ok_or_else(|| format!("{name}: no root element"))
    }

    /// Root element of a part with conventional namespace prefixes.
    pub(crate) fn normalized_part(&mut self, name: &str) -> Result<Option<xml::Element>, String> {
        if !self.contains(name) {
            return Ok(None);
        }
        let bytes = self.bytes(name)?;
        xml::parse(&bytes, self.limits.max_depth)
            .map(Some)
            .map_err(|error| format!("{name}: {error}"))
    }

    pub(crate) fn relationships(&mut self, part: &str) -> Result<Relationships, String> {
        let (directory, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = if directory.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{directory}/_rels/{file}.rels")
        };
        let Some(root) = self.part(&name)? else {
            return Ok(Relationships::default());
        };
        Ok(Relationships(
            root.named("Relationship")
                .filter_map(|element| {
                    let external = element.value("TargetMode") == "External";
                    let target = element.attribute("Target")?;
                    Some(Relationship {
                        id: element.attribute("Id")?.to_owned(),
                        kind: element.value("Type").rsplit('/').next()?.to_owned(),
                        target: if external {
                            target.to_owned()
                        } else {
                            resolve_target(directory, target)?
                        },
                        address: target.to_owned(),
                        external,
                    })
                })
                .collect(),
        ))
    }

    /// Path of the part that the package names as its main document.
    pub(crate) fn main_part(&mut self) -> Result<String, String> {
        self.relationships("")?
            .by_kind("officeDocument")
            .map(|relationship| relationship.target.clone())
            .ok_or_else(|| "package names no main document".into())
    }
}

/// Package path of a relationship target, or `None` if it leaves the package.
fn resolve_target(directory: &str, target: &str) -> Option<String> {
    let base = if target.starts_with('/') {
        ""
    } else {
        directory
    };
    let mut path: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop()?;
            }
            part => path.push(part),
        }
    }
    Some(path.join("/"))
}

#[cfg(test)]
mod tests {
    use super::resolve_target;

    #[test]
    fn relationship_targets_stay_inside_the_package() {
        assert_eq!(
            resolve_target("ppt/slides", "../media/a.png").as_deref(),
            Some("ppt/media/a.png")
        );
        assert_eq!(
            resolve_target("xl", "/xl/a.xml").as_deref(),
            Some("xl/a.xml")
        );
        assert_eq!(resolve_target("ppt", "../../a.xml"), None);
    }
}
