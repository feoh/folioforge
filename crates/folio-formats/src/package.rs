//! Bounded ZIP/XML primitives shared by package-based format adapters.
//!
//! Format-specific manifests and relationship semantics belong in adapters;
//! this module only owns safe package access and deterministic package output.
use crate::registry::FormatError;
use folio_core::model::{ContentDigest, MediaAsset};
use folio_core::resource::ConversionContext;
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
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
    pub max_central_directory_bytes: u64,
    /// Bytes that members may inflate to together, whatever their ratio.
    /// Repetitive but ordinary markup shrinks up to a thousandfold.
    pub max_unchecked_bytes: u64,
    /// Beyond that, inflated bytes for each byte of the archive.
    pub max_compression_ratio: u64,
    pub max_xml_depth: usize,
}
impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            max_members: 20_000,
            max_member_bytes: 64 * 1024 * 1024,
            max_total_bytes: 512 * 1024 * 1024,
            max_central_directory_bytes: 16 * 1024 * 1024,
            max_unchecked_bytes: 64 * 1024 * 1024,
            max_compression_ratio: 200,
            max_xml_depth: 256,
        }
    }
}
impl PackageLimits {
    /// Limits for an input or reference document of `archive_bytes`.
    pub fn for_archive(context: &ConversionContext, archive_bytes: usize) -> Self {
        // Media are stored about as large as they are, on top of the text.
        let max_total_bytes = context
            .max_package_bytes()
            .saturating_add(archive_bytes as u64);
        Self {
            max_members: context.max_package_members(),
            max_member_bytes: context.max_package_bytes(),
            max_total_bytes,
            max_xml_depth: context.max_xml_depth(),
            ..Self::default()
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

/// Why a reference document cannot be used.
#[derive(Debug)]
pub(crate) struct ReferenceError {
    message: String,
    /// The status Pandoc exits with, where it gives this reason one of its own.
    status: Option<i32>,
}
impl ReferenceError {
    /// The document is no package at all. What goes beyond a limit of this
    /// program is not a fault of the document.
    pub(crate) fn of_package(error: &PackageError) -> Self {
        if matches!(error, PackageError::Limit(_)) {
            return format!("reference document: {error}").into();
        }
        Self {
            message: format!("Could not parse reference-doc: {error}"),
            status: Some(64),
        }
    }
    /// A part that the writer needs is not usable XML.
    pub(crate) fn of_xml(name: &str, error: &str) -> Self {
        Self {
            message: format!("reference document: {name}: {error}"),
            status: Some(44),
        }
    }
    /// Something that the writer cannot do without is not in the document.
    pub(crate) fn missing(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: Some(63),
        }
    }
    pub(crate) fn in_format(self, format: &str) -> FormatError {
        FormatError {
            engine_status: self.status,
            ..FormatError::new(format, self.message)
        }
    }
}
impl From<String> for ReferenceError {
    fn from(message: String) -> Self {
        Self {
            message,
            status: None,
        }
    }
}
impl From<&str> for ReferenceError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// Counts what the XML parts of one package hold: elements, attributes, and
/// the words of the text with the spaces between them. Converting a part
/// yields no more document nodes than that, so this bounds both.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NodeBudget {
    max_nodes: usize,
    used: usize,
}
impl NodeBudget {
    pub(crate) fn new(max_nodes: usize) -> Self {
        Self { max_nodes, used: 0 }
    }
    /// For a document that the user picked as a model, not as input.
    pub(crate) fn for_reference_document() -> Self {
        Self::new(8_000_000)
    }
    pub(crate) fn raise(&mut self, max_nodes: usize) {
        self.max_nodes = self.max_nodes.max(max_nodes);
    }
    pub(crate) fn charge(&mut self, nodes: usize) -> Result<(), String> {
        self.used = self.used.saturating_add(nodes);
        if self.used > self.max_nodes {
            return Err(format!("more than {} nodes", self.max_nodes));
        }
        Ok(())
    }
    /// Charge an element by its local name: 16 nodes for a heading or table, since
    /// the document model and the writers need so much more for them.
    pub(crate) fn charge_element(&mut self, name: &[u8]) -> Result<(), String> {
        self.charge(1 + extra_markup_nodes(name))
    }
    pub(crate) fn charge_text(&mut self, text: &str) -> Result<(), String> {
        self.charge(2 * text.split_ascii_whitespace().count() + 1)
    }
}

/// What an element of a package counts as beyond a node of its own. Its name is
/// that of a table, row, cell or heading in Office, OpenDocument or HTML markup.
pub(crate) fn extra_markup_nodes(name: &[u8]) -> usize {
    match name {
        b"tbl" | b"table" | b"h" | b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => 15,
        b"tr" | b"table-row" => 2,
        b"tc" | b"table-cell" | b"td" | b"th" => 1,
        _ => 0,
    }
}

/// A seekable archive with normalized, ambiguity-free names and bounded reads.
pub struct Package<R: Read + Seek> {
    archive: ZipArchive<R>,
    names: BTreeSet<String>,
    /// Member names in central-directory order.
    order: Vec<String>,
    limits: PackageLimits,
    archive_bytes: u64,
    total_read: u64,
}
impl<R: Read + Seek> Package<R> {
    /// Open a bounded classic ZIP archive after validating its central directory.
    /// ZIP64, central-directory digital signatures, and legacy non-ASCII CP437 names are unsupported.
    pub fn open(mut reader: R, limits: PackageLimits) -> Result<Self, PackageError> {
        let archive_bytes = scan_central_directory(
            &mut reader,
            limits.max_members,
            limits.max_central_directory_bytes,
        )?;
        let mut archive = ZipArchive::new(reader)?;
        if archive.len() > limits.max_members {
            return Err(PackageError::Limit("member count"));
        }
        let mut names = BTreeSet::new();
        let mut order = Vec::new();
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
            order.push(name);
        }
        Ok(Self {
            archive,
            names,
            order,
            limits,
            archive_bytes,
            total_read: 0,
        })
    }
    pub fn contains(&self, name: &str) -> bool {
        normalize_name(name).is_ok_and(|n| self.names.contains(&n))
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }
    /// Member names in the order the archive lists them.
    pub fn archive_order(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(String::as_str)
    }
    /// Inflated bytes of everything read so far.
    pub fn total_read(&self) -> u64 {
        self.total_read
    }
    pub(crate) fn reset_read_total(&mut self) {
        self.total_read = 0;
    }
    /// Extract MIME-declared parts and deduplicate identical bytes only when
    /// their declared media types also match.
    pub fn extract_media(
        &mut self,
        manifest: &BTreeMap<String, String>,
    ) -> Result<Vec<MediaAsset>, PackageError> {
        let mut assets: HashMap<(ContentDigest, String), MediaAsset> = HashMap::new();
        for (logical_path, media_type) in manifest {
            let name = normalize_name(logical_path)?;
            if !self.names.contains(&name) {
                return Err(PackageError::InvalidName(name));
            }
            let bytes = self.read(&name)?;
            let digest = ContentDigest(Sha256::digest(&bytes).into());
            let key = (digest, media_type.clone());
            if let Some(asset) = assets.get_mut(&key) {
                asset.logical_paths.push(logical_path.clone());
            } else {
                assets.insert(
                    key,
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
        if size > self.limits.max_member_bytes {
            return Err(PackageError::Limit("member bytes"));
        }
        let total = self.total_read.saturating_add(size);
        if total > self.limits.max_total_bytes {
            return Err(PackageError::Limit("total bytes"));
        }
        let by_ratio = self
            .archive_bytes
            .saturating_mul(self.limits.max_compression_ratio);
        if total > by_ratio.max(self.limits.max_unchecked_bytes) {
            return Err(PackageError::Limit("compression ratio"));
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(size.saturating_add(1)).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(PackageError::Limit("inflated member size"));
        }
        self.total_read = total;
        Ok(bytes)
    }
}

// zip's archive builder stores central-directory members in a map, so duplicate
// names can disappear before ZipArchive exposes its member count. Inspect the
// bounded EOCD and central directory first; ZIP64 is rejected explicitly until
// it can be scanned with equivalent bounds and duplicate checks.
fn scan_central_directory<R: Read + Seek>(
    reader: &mut R,
    max_members: usize,
    max_central_directory_bytes: u64,
) -> Result<u64, PackageError> {
    const EOCD: &[u8; 4] = b"PK\x05\x06";
    const ZIP64_LOCATOR: &[u8; 4] = b"PK\x06\x07";
    const CENTRAL: &[u8; 4] = b"PK\x01\x02";
    const EOCD_LEN: usize = 22;
    const MAX_COMMENT: usize = u16::MAX as usize;

    let file_len = reader.seek(io::SeekFrom::End(0))?;
    let tail_len = file_len.min((EOCD_LEN + MAX_COMMENT) as u64) as usize;
    reader.seek(io::SeekFrom::End(-(tail_len as i64)))?;
    let mut tail = vec![0; tail_len];
    reader.read_exact(&mut tail)?;
    let eocd_offset = (0..=tail.len().saturating_sub(EOCD_LEN))
        .rev()
        .find(|&offset| {
            tail.get(offset..offset + 4) == Some(EOCD)
                && tail.get(offset + 20..offset + 22).is_some_and(|comment| {
                    u16::from_le_bytes([comment[0], comment[1]]) as usize
                        == tail.len() - offset - EOCD_LEN
                })
        })
        .ok_or_else(|| {
            PackageError::Zip(zip::result::ZipError::InvalidArchive(
                "missing end of central directory".into(),
            ))
        })?;
    let eocd_abs = file_len - tail_len as u64 + eocd_offset as u64;
    if eocd_abs >= 20 {
        reader.seek(io::SeekFrom::Start(eocd_abs - 20))?;
        let mut locator = [0; 4];
        reader.read_exact(&mut locator)?;
        if &locator == ZIP64_LOCATOR {
            return Err(PackageError::Zip(
                zip::result::ZipError::UnsupportedArchive(
                    "ZIP64 central-directory duplicate scan is not supported",
                ),
            ));
        }
    }
    let eocd = &tail[eocd_offset..eocd_offset + EOCD_LEN];
    let count = u16::from_le_bytes([eocd[10], eocd[11]]) as usize;
    let central_size = u32::from_le_bytes(eocd[12..16].try_into().unwrap()) as u64;
    let central_offset = u32::from_le_bytes(eocd[16..20].try_into().unwrap()) as u64;
    if count == u16::MAX as usize
        || central_size == u32::MAX as u64
        || central_offset == u32::MAX as u64
    {
        return Err(PackageError::Zip(
            zip::result::ZipError::UnsupportedArchive(
                "ZIP64 central-directory duplicate scan is not supported",
            ),
        ));
    }
    if count > max_members {
        return Err(PackageError::Limit("member count"));
    }
    if central_size > max_central_directory_bytes {
        return Err(PackageError::Limit("central directory bytes"));
    }
    let central_start = eocd_abs.checked_sub(central_size).ok_or_else(|| {
        PackageError::Zip(zip::result::ZipError::InvalidArchive(
            "invalid central directory bounds".into(),
        ))
    })?;
    if central_start < central_offset || central_size > eocd_abs {
        return Err(PackageError::Zip(zip::result::ZipError::InvalidArchive(
            "invalid central directory bounds".into(),
        )));
    }
    reader.seek(io::SeekFrom::Start(central_start))?;
    let mut names = BTreeSet::new();
    let mut consumed = 0u64;
    for _ in 0..count {
        let mut header = [0; 46];
        reader.read_exact(&mut header)?;
        consumed += header.len() as u64;
        if &header[..4] != CENTRAL {
            return Err(PackageError::Zip(zip::result::ZipError::InvalidArchive(
                "invalid central directory entry".into(),
            )));
        }
        let name_len = u16::from_le_bytes([header[28], header[29]]) as usize;
        let extra_len = u16::from_le_bytes([header[30], header[31]]) as usize;
        let comment_len = u16::from_le_bytes([header[32], header[33]]) as usize;
        let variable_len = name_len
            .checked_add(extra_len)
            .and_then(|n| n.checked_add(comment_len))
            .ok_or(PackageError::Limit("central directory"))?;
        consumed = consumed
            .checked_add(variable_len as u64)
            .ok_or(PackageError::Limit("central directory"))?;
        if consumed > central_size {
            return Err(PackageError::Zip(zip::result::ZipError::InvalidArchive(
                "central directory entry exceeds bounds".into(),
            )));
        }
        let mut raw_name = vec![0; name_len];
        reader.read_exact(&mut raw_name)?;
        let utf8 = u16::from_le_bytes([header[8], header[9]]) & (1 << 11) != 0;
        let decoded_name = if utf8 {
            String::from_utf8_lossy(&raw_name).into_owned()
        } else if raw_name.is_ascii() {
            String::from_utf8(raw_name).expect("ASCII names are valid UTF-8")
        } else {
            return Err(PackageError::Zip(
                zip::result::ZipError::UnsupportedArchive(
                    "non-ASCII ZIP member names must use UTF-8",
                ),
            ));
        };
        let name = normalize_name(&decoded_name)?;
        if !names.insert(name.clone()) {
            return Err(PackageError::DuplicateName(name));
        }
        reader.seek(io::SeekFrom::Current((extra_len + comment_len) as i64))?;
    }
    Ok(file_len)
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
    write_deterministic_with(members, |error| error, Ok)
}

/// Like [`write_deterministic`], but make the content of each member only when
/// it is its turn, so that they are not all in memory at once.
pub(crate) fn write_deterministic_with<'a, T, B: AsRef<[u8]>, E>(
    members: &'a BTreeMap<String, T>,
    fail: impl Fn(PackageError) -> E,
    mut content: impl FnMut(&'a T) -> Result<B, E>,
) -> Result<Vec<u8>, E> {
    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    let mut normalized_names = HashSet::new();
    for (name, member) in members {
        let name = normalize_name(name).map_err(&fail)?;
        if !normalized_names.insert(name.clone()) {
            return Err(fail(PackageError::DuplicateName(name)));
        }
        let bytes = content(member)?;
        writer
            .start_file(name, options)
            .map_err(|error| fail(error.into()))?;
        writer
            .write_all(bytes.as_ref())
            .map_err(|error| fail(error.into()))?;
    }
    Ok(writer
        .finish()
        .map_err(|error| fail(error.into()))?
        .into_inner())
}

/// Write a deterministic package with a required stored member at index zero.
pub fn write_deterministic_with_first_stored(
    first_name: &str,
    first_bytes: &[u8],
    members: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<u8>, PackageError> {
    let first_name = normalize_name(first_name)?;
    if members.contains_key(&first_name) {
        return Err(PackageError::DuplicateName(first_name));
    }
    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    let timestamp = zip::DateTime::default();
    writer.start_file(
        &first_name,
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(timestamp),
    )?;
    writer.write_all(first_bytes)?;
    for (name, bytes) in members {
        let name = normalize_name(name)?;
        writer.start_file(
            name,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .last_modified_time(timestamp),
        )?;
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
    fn truncated_archive_prefixes_return_errors_without_panicking() {
        let bytes = write_deterministic(&BTreeMap::from([
            ("[Content_Types].xml".into(), b"types".to_vec()),
            ("document.xml".into(), b"<document/>".to_vec()),
        ]))
        .unwrap();
        for end in (0..bytes.len()).step_by((bytes.len() / 64).max(1)) {
            let prefix = bytes[..end].to_vec();
            let result = std::panic::catch_unwind(|| {
                Package::open(Cursor::new(prefix), PackageLimits::default())
            });
            assert!(result.is_ok(), "archive prefix of length {end} panicked");
            assert!(
                result.unwrap().is_err(),
                "archive prefix of length {end} opened"
            );
        }
    }

    #[test]
    fn stored_members_are_readable() {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        writer.start_file("stored.bin", options).unwrap();
        writer.write_all(b"stored bytes").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let mut package = Package::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert_eq!(package.read("stored.bin").unwrap(), b"stored bytes");
    }

    #[test]
    fn traversal_member_names_are_rejected() {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file("../outside.bin", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"outside").unwrap();
        let traversal = writer.finish().unwrap().into_inner();
        assert!(matches!(
            Package::open(Cursor::new(traversal), PackageLimits::default()),
            Err(PackageError::InvalidName(name)) if name == "../outside.bin"
        ));
    }
    #[test]
    fn duplicate_member_names_are_rejected() {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        for (name, bytes) in [
            ("one.bin", b"first".as_slice()),
            ("two.bin", b"second".as_slice()),
        ] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        let mut archive = writer.finish().unwrap().into_inner();
        let mut offset = 0;
        let mut replacements = 0;
        while let Some(found) = archive[offset..]
            .windows(b"two.bin".len())
            .position(|window| window == b"two.bin")
        {
            let start = offset + found;
            archive[start..start + b"one.bin".len()].copy_from_slice(b"one.bin");
            offset = start + b"one.bin".len();
            replacements += 1;
        }
        assert_eq!(
            replacements, 2,
            "local and central names must both be patched"
        );
        let eocd = archive
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .unwrap();
        assert_eq!(
            u16::from_le_bytes([archive[eocd + 10], archive[eocd + 11]]),
            2
        );
        let raw_archive = ZipArchive::new(Cursor::new(archive.clone())).unwrap();
        assert_eq!(
            raw_archive.len(),
            1,
            "zip crate collapses duplicate central names"
        );
        assert!(matches!(
            Package::open(Cursor::new(archive), PackageLimits::default()),
            Err(PackageError::DuplicateName(name)) if name == "one.bin"
        ));
    }

    #[test]
    fn names_that_collide_after_utf8_lossy_decoding_are_rejected() {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        for name in ["oneaa", "twoaa"] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"payload").unwrap();
        }
        let mut archive = writer.finish().unwrap().into_inner();
        for (old, new) in [
            (b"oneaa".as_slice(), [0xff, b'a', b'a', b'.', b'b']),
            (b"twoaa".as_slice(), [0xfe, b'a', b'a', b'.', b'b']),
        ] {
            let mut offset = 0;
            let mut replacements = 0;
            while let Some(found) = archive[offset..]
                .windows(old.len())
                .position(|window| window == old)
            {
                let start = offset + found;
                archive[start..start + new.len()].copy_from_slice(&new);
                offset = start + new.len();
                replacements += 1;
            }
            assert_eq!(replacements, 2);
        }
        for (signature, flags_offset) in [
            (b"PK\x03\x04".as_slice(), 6usize),
            (b"PK\x01\x02".as_slice(), 8usize),
        ] {
            let mut offset = 0;
            let mut headers = 0;
            while let Some(found) = archive[offset..]
                .windows(signature.len())
                .position(|window| window == signature)
            {
                let start = offset + found;
                let flags = u16::from_le_bytes([
                    archive[start + flags_offset],
                    archive[start + flags_offset + 1],
                ]);
                archive[start + flags_offset..start + flags_offset + 2]
                    .copy_from_slice(&(flags | (1 << 11)).to_le_bytes());
                offset = start + signature.len();
                headers += 1;
            }
            assert_eq!(headers, 2);
        }
        let raw_archive = ZipArchive::new(Cursor::new(archive.clone())).unwrap();
        assert_eq!(raw_archive.len(), 1);
        assert!(matches!(
            Package::open(Cursor::new(archive), PackageLimits::default()),
            Err(PackageError::DuplicateName(name)) if name == "�aa.b"
        ));
    }

    #[test]
    fn zip64_central_directories_are_rejected_before_archive_parsing() {
        let bytes = write_deterministic(&BTreeMap::from([("a.bin".into(), vec![1])])).unwrap();
        let mut bytes = bytes;
        let eocd = bytes
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .unwrap();
        bytes[eocd + 10..eocd + 12].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(matches!(
            Package::open(Cursor::new(bytes), PackageLimits::default()),
            Err(PackageError::Zip(
                zip::result::ZipError::UnsupportedArchive(_)
            ))
        ));
    }

    #[test]
    fn central_directory_byte_quota_is_enforced() {
        let bytes = write_deterministic(&BTreeMap::from([("a.bin".into(), vec![1])])).unwrap();
        assert!(matches!(
            Package::open(
                Cursor::new(bytes),
                PackageLimits {
                    max_central_directory_bytes: 1,
                    ..PackageLimits::default()
                }
            ),
            Err(PackageError::Limit("central directory bytes"))
        ));
    }

    #[test]
    fn central_directory_digital_signatures_are_explicitly_unsupported() {
        let bytes = write_deterministic(&BTreeMap::from([("a.bin".into(), vec![1])])).unwrap();
        let eocd = bytes
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .unwrap();
        let mut signed = bytes[..eocd].to_vec();
        signed.extend_from_slice(b"PK\x05\x05");
        signed.extend_from_slice(&0u16.to_le_bytes());
        signed.extend_from_slice(&bytes[eocd..]);
        assert!(Package::open(Cursor::new(signed), PackageLimits::default()).is_err());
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
    fn extraction_deduplicates_by_digest_and_validates_manifest_paths() {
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
        assert_eq!(media[0].logical_paths, ["media/one.bin", "media/two.bin"]);
        assert_eq!(media[0].bytes.as_ref(), &[1, 2, 3]);
        assert_eq!(
            media[0].digest.0,
            <[u8; 32]>::from(Sha256::digest([1, 2, 3]))
        );

        let mut package = Package::open(Cursor::new(bytes), PackageLimits::default()).unwrap();
        let media = package
            .extract_media(&BTreeMap::from([
                ("media/one.bin".into(), "application/octet-stream".into()),
                ("media/two.bin".into(), "image/png".into()),
            ]))
            .unwrap();
        assert_eq!(media.len(), 2);
        assert_eq!(media[0].logical_paths, ["media/one.bin"]);
        assert_eq!(
            media[0].media_type.as_deref(),
            Some("application/octet-stream")
        );
        assert_eq!(media[1].logical_paths, ["media/two.bin"]);
        assert_eq!(media[1].media_type.as_deref(), Some("image/png"));

        assert!(
            package
                .extract_media(&BTreeMap::from([(
                    "../outside.bin".into(),
                    "application/octet-stream".into()
                )]))
                .is_err()
        );
        assert!(
            package
                .extract_media(&BTreeMap::from([(
                    "media/missing.bin".into(),
                    "application/octet-stream".into()
                )]))
                .is_err()
        );
    }
    #[test]
    fn member_cumulative_and_ratio_inflation_quotas_are_enforced() {
        let entries =
            BTreeMap::from([("a.bin".into(), vec![1; 32]), ("b.bin".into(), vec![2; 32])]);
        let bytes = write_deterministic(&entries).unwrap();
        let mut member_limited = Package::open(
            Cursor::new(bytes.clone()),
            PackageLimits {
                max_member_bytes: 16,
                ..PackageLimits::default()
            },
        )
        .unwrap();
        assert!(matches!(
            member_limited.read("a.bin"),
            Err(PackageError::Limit("member bytes"))
        ));

        let mut total_limited = Package::open(
            Cursor::new(bytes),
            PackageLimits {
                max_total_bytes: 40,
                ..PackageLimits::default()
            },
        )
        .unwrap();
        total_limited.read("a.bin").unwrap();
        assert!(matches!(
            total_limited.read("b.bin"),
            Err(PackageError::Limit("total bytes"))
        ));

        let repetitive =
            write_deterministic(&BTreeMap::from([("bomb.bin".into(), vec![0; 4096])])).unwrap();
        let mut ratio_limited = Package::open(
            Cursor::new(repetitive),
            PackageLimits {
                max_unchecked_bytes: 0,
                max_compression_ratio: 2,
                ..PackageLimits::default()
            },
        )
        .unwrap();
        assert!(matches!(
            ratio_limited.read("bomb.bin"),
            Err(PackageError::Limit("compression ratio"))
        ));
    }
    #[test]
    fn repetitive_members_are_limited_by_what_they_inflate_to() {
        let markup = b"<w:p/>".repeat(100_000);
        let bytes = write_deterministic(&BTreeMap::from([
            ("a.xml".into(), markup.clone()),
            ("b.xml".into(), markup.clone()),
        ]))
        .unwrap();
        assert!(2 * markup.len() > 200 * bytes.len());
        let mut package =
            Package::open(Cursor::new(bytes.clone()), PackageLimits::default()).unwrap();
        assert_eq!(package.read("a.xml").unwrap(), markup);
        assert_eq!(package.total_read(), markup.len() as u64);

        // Members share the allowance, so splitting a bomb gains nothing.
        let limits = PackageLimits {
            max_unchecked_bytes: markup.len() as u64,
            ..PackageLimits::default()
        };
        let mut package = Package::open(Cursor::new(bytes), limits).unwrap();
        package.read("a.xml").unwrap();
        assert!(matches!(
            package.read("b.xml"),
            Err(PackageError::Limit("compression ratio"))
        ));
    }
    #[test]
    fn deterministic_writer_rejects_colliding_normalized_names() {
        let entries = BTreeMap::from([("a/./b".into(), vec![1]), ("a/b".into(), vec![2])]);
        assert!(matches!(
            write_deterministic(&entries),
            Err(PackageError::DuplicateName(name)) if name == "a/b"
        ));
    }

    #[test]
    fn stored_first_member_is_first_and_deterministic() {
        let entries = BTreeMap::from([("z.xml".into(), vec![1]), ("a.xml".into(), vec![2])]);
        let bytes =
            write_deterministic_with_first_stored("mimetype", b"application/test", &entries)
                .unwrap();
        assert_eq!(
            bytes,
            write_deterministic_with_first_stored("mimetype", b"application/test", &entries)
                .unwrap()
        );
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(archive.by_index(0).unwrap().name(), "mimetype");
        assert_eq!(
            archive.by_index(0).unwrap().compression(),
            CompressionMethod::Stored
        );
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
    fn atomic_output_is_removed_when_dropped_and_installed_on_commit() {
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

        let mut file = AtomicPackageFile::create(&output).unwrap();
        file.write_all(b"complete").unwrap();
        let committed_temp = file.temp.clone();
        file.commit().unwrap();
        assert!(!committed_temp.exists());
        assert_eq!(fs::read(&output).unwrap(), b"complete");

        let blocked_destination = dir.join("existing-directory");
        fs::create_dir(&blocked_destination).unwrap();
        let mut failed_install = AtomicPackageFile::create(&blocked_destination).unwrap();
        let failed_temp = failed_install.temp.clone();
        failed_install.write_all(b"must not install").unwrap();
        assert!(failed_install.commit().is_err());
        assert!(!failed_temp.exists());
        assert!(blocked_destination.is_dir());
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
