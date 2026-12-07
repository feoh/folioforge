//! Bounded ZIP/XML primitives shared by package-based format adapters.
//!
//! Format-specific manifests and relationship semantics belong in adapters;
//! this module only owns safe package access and deterministic package output.
use folio_core::model::{ContentDigest, MediaAsset};
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File, OpenOptions},
    io::{self, Cursor, Read, Seek, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Copy, Debug)]
pub struct PackageLimits {
    pub max_members: usize,
    pub max_member_bytes: u64,
    pub max_total_bytes: u64,
    pub max_compression_ratio: u64,
    pub max_xml_depth: usize,
}
impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            max_members: 20_000,
            max_member_bytes: 64 * 1024 * 1024,
            max_total_bytes: 512 * 1024 * 1024,
            max_compression_ratio: 200,
            max_xml_depth: 256,
        }
    }
}

#[derive(Debug)]
pub enum PackageError {
    Io(io::Error),
    Zip(zip::result::ZipError),
    InvalidName(String),
    DuplicateName(String),
    Limit(&'static str),
    Xml(String),
}
impl std::fmt::Display for PackageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "package I/O error: {e}"),
            Self::Zip(e) => write!(f, "invalid ZIP package: {e}"),
            Self::InvalidName(n) => write!(f, "unsafe package member name: {n}"),
            Self::DuplicateName(n) => write!(f, "ambiguous duplicate package member: {n}"),
            Self::Limit(what) => write!(f, "package {what} limit exceeded"),
            Self::Xml(e) => write!(f, "invalid XML: {e}"),
        }
    }
}
impl std::error::Error for PackageError {}
impl From<io::Error> for PackageError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<zip::result::ZipError> for PackageError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Zip(e)
    }
}

/// A seekable archive with normalized, ambiguity-free names and bounded reads.
pub struct Package<R: Read + Seek> {
    archive: ZipArchive<R>,
    names: BTreeSet<String>,
    limits: PackageLimits,
    total_read: u64,
}
impl<R: Read + Seek> Package<R> {
    pub fn open(reader: R, limits: PackageLimits) -> Result<Self, PackageError> {
        let mut archive = ZipArchive::new(reader)?;
        if archive.len() > limits.max_members {
            return Err(PackageError::Limit("member count"));
        }
        let mut names = BTreeSet::new();
        for i in 0..archive.len() {
            let member = archive.by_index(i)?;
            let raw_name = member.name();
            let name = normalize_name(raw_name)?;
            if name != raw_name && !(member.is_dir() && format!("{name}/") == raw_name) {
                return Err(PackageError::InvalidName(raw_name.to_owned()));
            }
            if member.is_dir() {
                continue;
            }
            if !names.insert(name.clone()) {
                return Err(PackageError::DuplicateName(name));
            }
        }
        Ok(Self {
            archive,
            names,
            limits,
            total_read: 0,
        })
    }
    pub fn contains(&self, name: &str) -> bool {
        normalize_name(name).is_ok_and(|n| self.names.contains(&n))
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }
    /// Extract MIME-declared parts and deduplicate identical bytes by digest.
    pub fn extract_media(
        &mut self,
        manifest: &BTreeMap<String, String>,
    ) -> Result<Vec<MediaAsset>, PackageError> {
        let mut assets: HashMap<ContentDigest, MediaAsset> = HashMap::new();
        for (logical_path, media_type) in manifest {
            let name = normalize_name(logical_path)?;
            if !self.names.contains(&name) {
                return Err(PackageError::InvalidName(name));
            }
            let bytes = self.read(&name)?;
            let digest = ContentDigest(Sha256::digest(&bytes).into());
            if let Some(asset) = assets.get_mut(&digest) {
                asset.logical_paths.push(logical_path.clone());
            } else {
                assets.insert(
                    digest,
                    MediaAsset {
                        logical_paths: vec![logical_path.clone()],
                        digest,
                        media_type: Some(media_type.clone()),
                        bytes: bytes.into(),
                    },
                );
            }
        }
        let mut assets: Vec<_> = assets.into_values().collect();
        assets.sort_by(|a, b| a.logical_paths.cmp(&b.logical_paths));
        Ok(assets)
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, PackageError> {
        let name = normalize_name(name)?;
        if !self.names.contains(&name) {
            return Err(PackageError::InvalidName(name));
        }
        let file = self.archive.by_name(&name)?;
        let size = file.size();
        let compressed = file.compressed_size();
        if size > self.limits.max_member_bytes {
            return Err(PackageError::Limit("member bytes"));
        }
        if size > 0
            && (compressed == 0
                || size > compressed.saturating_mul(self.limits.max_compression_ratio))
        {
            return Err(PackageError::Limit("compression ratio"));
        }
        if self.total_read.saturating_add(size) > self.limits.max_total_bytes {
            return Err(PackageError::Limit("total bytes"));
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(size.saturating_add(1)).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(PackageError::Limit("inflated member size"));
        }
        self.total_read += size;
        Ok(bytes)
    }
}

fn normalize_name(name: &str) -> Result<String, PackageError> {
    if name.is_empty() || name.contains('\\') || name.starts_with('/') || name.contains('\0') {
        return Err(PackageError::InvalidName(name.to_owned()));
    }
    let path = Path::new(name);
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(v) => parts.push(
                v.to_str()
                    .ok_or_else(|| PackageError::InvalidName(name.to_owned()))?,
            ),
            Component::CurDir => {}
            _ => return Err(PackageError::InvalidName(name.to_owned())),
        }
    }
    if parts.is_empty() {
        return Err(PackageError::InvalidName(name.to_owned()));
    }
    Ok(parts.join("/"))
}

/// Resolve a relative relationship target against its source part. Parent
/// traversal is permitted only while it remains within the package root.
pub fn resolve_relationship(source_part: &str, target: &str) -> Result<String, PackageError> {
    if target.contains('\\') || target.starts_with('/') || target.contains(':') {
        return Err(PackageError::InvalidName(target.to_owned()));
    }
    let source_part = normalize_name(source_part)?;
    let mut parts: Vec<&str> = source_part.split('/').collect();
    parts.pop();
    for item in target.split('/') {
        match item {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(PackageError::InvalidName(target.to_owned()));
                }
            }
            v => parts.push(v),
        }
    }
    normalize_name(&parts.join("/"))
}

/// XML start/end information resolved to namespace URI and local name. DTDs
/// and declarations are rejected, so parsing never performs external lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlName {
    pub namespace: Option<String>,
    pub local_name: String,
    pub is_end: bool,
}
pub fn xml_element_names(bytes: &[u8], max_depth: usize) -> Result<Vec<XmlName>, PackageError> {
    let mut reader = NsReader::from_reader(Cursor::new(bytes));
    reader.config_mut().check_end_names = true;
    let mut names = Vec::new();
    let mut depth = 0usize;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_resolved_event_into(&mut buffer) {
            Ok((ns, Event::Start(e))) => {
                let namespace = match ns {
                    ResolveResult::Bound(v) => {
                        Some(String::from_utf8_lossy(v.as_ref()).into_owned())
                    }
                    ResolveResult::Unbound => None,
                    ResolveResult::Unknown(_) => {
                        return Err(PackageError::Xml("unbound XML namespace prefix".into()));
                    }
                };
                names.push(XmlName {
                    namespace,
                    local_name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
                    is_end: false,
                });
                depth += 1;
                if depth > max_depth {
                    return Err(PackageError::Limit("XML nesting"));
                }
            }
            Ok((ns, Event::Empty(e))) => {
                let namespace = match ns {
                    ResolveResult::Bound(v) => {
                        Some(String::from_utf8_lossy(v.as_ref()).into_owned())
                    }
                    ResolveResult::Unbound => None,
                    ResolveResult::Unknown(_) => {
                        return Err(PackageError::Xml("unbound XML namespace prefix".into()));
                    }
                };
                names.push(XmlName {
                    namespace,
                    local_name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
                    is_end: false,
                });
            }
            Ok((ns, Event::End(e))) => {
                let namespace = match ns {
                    ResolveResult::Bound(v) => {
                        Some(String::from_utf8_lossy(v.as_ref()).into_owned())
                    }
                    ResolveResult::Unbound => None,
                    ResolveResult::Unknown(_) => {
                        return Err(PackageError::Xml("unbound XML namespace prefix".into()));
                    }
                };
                names.push(XmlName {
                    namespace,
                    local_name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
                    is_end: true,
                });
                depth = depth.saturating_sub(1);
            }
            Ok((_, Event::DocType(_))) => {
                return Err(PackageError::Xml(
                    "DOCTYPE declarations are not accepted".into(),
                ));
            }
            Ok((_, Event::Eof)) => break,
            Ok((_, _)) => {}
            Err(e) => return Err(PackageError::Xml(e.to_string())),
        }
    }
    Ok(names)
}

/// Write members in lexical order. The returned bytes are deterministic for
/// identical inputs and do not contain timestamps from the host clock.
pub fn write_deterministic(members: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, PackageError> {
    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    for (name, bytes) in members {
        let name = normalize_name(name)?;
        writer.start_file(name, options)?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

static TEMP_ID: AtomicU64 = AtomicU64::new(0);
/// Atomic file installation. Dropping before `commit` removes the temporary
/// file, including cancellation/error paths.
pub struct AtomicPackageFile {
    temp: PathBuf,
    destination: PathBuf,
    file: Option<File>,
}
impl AtomicPackageFile {
    pub fn create(destination: impl Into<PathBuf>) -> Result<Self, PackageError> {
        let destination = destination.into();
        let parent = destination.parent().unwrap_or_else(|| Path::new("."));
        let name = destination
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| PackageError::InvalidName(destination.display().to_string()))?;
        let temp = parent.join(format!(
            ".{name}.{}.{}.tmp",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        Ok(Self {
            temp,
            destination,
            file: Some(file),
        })
    }
    pub fn commit(mut self) -> Result<(), PackageError> {
        if let Some(file) = self.file.take() {
            file.sync_all()?;
            drop(file);
        }
        fs::rename(&self.temp, &self.destination)?;
        Ok(())
    }
}
impl Write for AtomicPackageFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file
            .as_mut()
            .expect("file open before commit")
            .write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().expect("file open before commit").flush()
    }
}
impl Drop for AtomicPackageFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_names_and_deflated_entries_roundtrip() {
        let mut entries = BTreeMap::new();
        entries.insert("Médias/图像.png".into(), vec![1, 2, 3]);
        let bytes = write_deterministic(&entries).unwrap();
        let mut package = Package::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert_eq!(package.read("Médias/图像.png").unwrap(), vec![1, 2, 3]);
    }
    #[test]
    fn explicit_directory_entries_are_ignored_but_files_remain_readable() {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .add_directory("media/", SimpleFileOptions::default())
            .unwrap();
        writer
            .start_file("media/a.bin", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&[7]).unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let mut package = Package::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert_eq!(package.read("media/a.bin").unwrap(), [7]);
    }
    #[test]
    fn relationship_targets_are_normalized_and_confined() {
        assert_eq!(
            resolve_relationship("doc/main.xml", "../media/a.png").unwrap(),
            "media/a.png"
        );
        assert!(resolve_relationship("main.xml", "../../outside").is_err());
        assert!(resolve_relationship("../outside.xml", "safe.xml").is_err());
    }
    #[test]
    fn extraction_deduplicates_by_digest_and_observes_quotas() {
        let mut entries = BTreeMap::new();
        entries.insert("media/one.bin".into(), vec![1, 2, 3]);
        entries.insert("media/two.bin".into(), vec![1, 2, 3]);
        let bytes = write_deterministic(&entries).unwrap();
        let mut package =
            Package::open(Cursor::new(bytes.clone()), PackageLimits::default()).unwrap();
        let manifest = BTreeMap::from([
            ("media/one.bin".into(), "application/octet-stream".into()),
            ("media/two.bin".into(), "application/octet-stream".into()),
        ]);
        let media = package.extract_media(&manifest).unwrap();
        assert_eq!(media.len(), 1);
        assert_eq!(media[0].logical_paths.len(), 2);
        let limits = PackageLimits {
            max_member_bytes: 2,
            ..PackageLimits::default()
        };
        let mut package = Package::open(Cursor::new(bytes), limits).unwrap();
        assert!(matches!(
            package.read("media/one.bin"),
            Err(PackageError::Limit("member bytes"))
        ));
    }
    #[test]
    fn repeated_writes_are_deterministic() {
        let entries = BTreeMap::from([("z.xml".into(), vec![1]), ("a.xml".into(), vec![2])]);
        assert_eq!(
            write_deterministic(&entries).unwrap(),
            write_deterministic(&entries).unwrap()
        );
    }
    #[test]
    fn atomic_output_is_removed_when_dropped() {
        let dir =
            std::env::temp_dir().join(format!("folioforge-package-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let output = dir.join("out.zip");
        let temp;
        {
            let mut file = AtomicPackageFile::create(&output).unwrap();
            temp = file.temp.clone();
            file.write_all(b"partial").unwrap();
        }
        assert!(!temp.exists());
        assert!(!output.exists());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn namespace_names_resolve_without_external_entities() {
        let events = xml_element_names(br#"<x:doc xmlns:x="urn:test"><x:p/></x:doc>"#, 8).unwrap();
        assert!(
            events
                .iter()
                .any(|e| e.namespace.as_deref() == Some("urn:test") && e.local_name == "doc")
        );
        assert!(xml_element_names(br#"<!DOCTYPE x SYSTEM "file:///etc/passwd"><x/>"#, 8).is_err());
    }
}
