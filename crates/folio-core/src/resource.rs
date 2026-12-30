//! Bounded, capability-based resource resolution for one conversion.
//!
//! Remote references are preserved, never fetched. Local files are accepted
//! only beneath explicitly granted roots (checked after canonicalization), and
//! embedded bytes are deduplicated by SHA-256 before being returned.
use crate::model::{
    ContentDigest, Diagnostic, DiagnosticCode, Document, MediaAsset, ValidationLimits,
};
use crate::named_file::input_path;
use base64::{
    Engine as _, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Default for [`ResourceQuotas::max_input_bytes`].
pub const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct ResourceQuotas {
    /// Maximum bytes of one input document.
    pub max_input_bytes: u64,
    /// Maximum bytes read for one unique resource.
    pub max_resource_bytes: u64,
    /// Maximum bytes retained by this conversion, counting deduplicated assets once.
    pub max_total_bytes: u64,
    /// Maximum number of unique resources retained.
    pub max_resources: usize,
    /// Document nodes that any input may have, however small it is. Input
    /// beyond [`BYTES_PER_NODE_SHARE`] raises this in proportion to its size.
    pub max_nodes: usize,
    pub max_depth: usize,
    /// Cooperative elapsed-time limit checked before and after I/O.
    pub max_elapsed: Duration,
}
impl Default for ResourceQuotas {
    fn default() -> Self {
        Self {
            max_input_bytes: MAX_INPUT_BYTES,
            max_resource_bytes: 32 * 1024 * 1024,
            max_total_bytes: 128 * 1024 * 1024,
            max_resources: 4096,
            max_nodes: 1_000_000,
            max_depth: 512,
            max_elapsed: Duration::from_secs(30),
        }
    }
}

/// Input for which [`ResourceQuotas::max_nodes`] is meant. With the default
/// quota a larger input may have one node for each of its bytes, which is what
/// text of one-letter words needs.
pub const BYTES_PER_NODE_SHARE: u64 = 1_000_000;
/// Shares that the content of a small package may reach. Deflate shrinks
/// repeated markup up to a thousandfold, so the inflated size alone would let
/// a tiny file ask for any number of nodes.
const SMALL_PACKAGE_SHARES: u64 = 4;
/// Shares that a table may reach by filling up its rows.
const FILLED_TABLE_SHARES: u64 = 5;
/// Shares that a document may reach when its headings, tables, rows and cells
/// count as what they cost. A sheet with two values in its last row reaches
/// seven of them.
const WEIGHT_SHARES: u64 = 8;
/// Shares that no input goes beyond.
const MAX_NODE_SHARES: u64 = 32;

/// How many document nodes an input may have, as a function of its size.
#[derive(Clone, Copy, Debug)]
pub struct NodeAllowance {
    max_nodes: usize,
    /// Bytes that the user supplied, as they were stored.
    supplied: u64,
    /// Whether they are an archive, in which anything can stand unread.
    is_package: bool,
}

impl NodeAllowance {
    fn for_bytes(self, bytes: u64) -> usize {
        let bytes = bytes.clamp(BYTES_PER_NODE_SHARE, MAX_NODE_SHARES * BYTES_PER_NODE_SHARE);
        let nodes = self.max_nodes as u128 * u128::from(bytes) / u128::from(BYTES_PER_NODE_SHARE);
        usize::try_from(nodes).unwrap_or(usize::MAX)
    }

    /// Nodes for a document that is written out in the input.
    pub fn for_text(self) -> usize {
        self.for_bytes(self.supplied)
    }

    /// Nodes for package content that takes `inflated` bytes.
    pub fn for_package(self, inflated: u64) -> usize {
        self.for_bytes(
            inflated.min(
                self.supplied
                    .max(SMALL_PACKAGE_SHARES * BYTES_PER_NODE_SHARE),
            ),
        )
    }

    /// Nodes for a table whose short rows are filled up. A sheet with one
    /// value in its last row already has a million cells. Cells, their blocks
    /// and rows count too, so two bytes of a CSV file can be five nodes. The
    /// size of an archive says less about its tables.
    pub fn for_filled_table(self) -> usize {
        let by_size = self.for_text();
        self.for_bytes(FILLED_TABLE_SHARES * BYTES_PER_NODE_SHARE)
            .max(if self.is_package {
                by_size
            } else {
                by_size.saturating_mul(3)
            })
    }

    /// Nodes for the cells that a workbook holds. Two bytes of an archive can be
    /// a cell with a block and a number in it.
    pub fn for_workbook(self) -> usize {
        self.for_filled_table()
            .max(self.for_text().saturating_mul(2))
    }

    /// What a document may weigh with the `extra_nodes` of its headings and
    /// tables, if it may have `max_nodes`. Those can come from the sheets of a
    /// small archive, which then does not get more for them.
    fn for_weight(self, max_nodes: usize) -> usize {
        let nodes = if self.is_package {
            self.for_text()
        } else {
            max_nodes
        };
        self.for_bytes(WEIGHT_SHARES * BYTES_PER_NODE_SHARE)
            .max(nodes.saturating_mul(2))
    }
}

#[derive(Clone, Debug)]
pub struct ResourceOptions {
    /// Directory against which relative references are first resolved.
    pub input_base: PathBuf,
    /// Explicitly granted roots. No local file is readable outside these roots.
    pub allowed_roots: Vec<PathBuf>,
    /// Additional directories searched after `input_base`.
    pub search_paths: Vec<PathBuf>,
    pub quotas: ResourceQuotas,
    /// Identity to attach to diagnostics, commonly the input filename or URI.
    pub source: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteReference {
    /// Original remote URI, preserved without fetching or normalization.
    pub uri: String,
    pub fragment: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedResource {
    Embedded {
        asset: MediaAsset,
        fragment: Option<String>,
    },
    Remote(RemoteReference),
}

/// Mutable state and quotas shared by every resource lookup in one conversion.
pub struct ConversionContext {
    source: Option<String>,
    input_lines: Vec<(usize, String)>,
    input_base: PathBuf,
    resource_base: PathBuf,
    /// Whether local files stay closed.
    sandbox: bool,
    allowed_roots: Vec<PathBuf>,
    search_paths: Vec<PathBuf>,
    quotas: ResourceQuotas,
    validation_limits: ValidationLimits,
    /// Bytes of the inputs and of the files that they include.
    supplied_bytes: u64,
    is_package: bool,
    included_files: HashSet<PathBuf>,
    /// Addresses from the user, which may lead out of the allowed roots.
    granted_addresses: HashSet<String>,
    started: Instant,
    total_bytes: u64,
    source_bytes: u64,
    source_files: usize,
    cache: HashMap<PathBuf, MediaAsset>,
    assets: HashMap<ContentDigest, MediaAsset>,
    warnings: Vec<Diagnostic>,
    /// Addresses that were looked for, each as often as Pandoc says so.
    loads: Vec<String>,
    /// Whether it is of interest what a reader passes over.
    wants_information: bool,
}

impl ConversionContext {
    pub fn new(options: ResourceOptions) -> Result<Self, Diagnostic> {
        let allowed_roots = options
            .allowed_roots
            .iter()
            .map(|p| canonical_dir(p, options.source.as_deref()))
            .collect::<Result<Vec<_>, _>>()?;
        let input_base = canonical_dir(&options.input_base, options.source.as_deref())?;
        let search_paths = options
            .search_paths
            .iter()
            .map(|p| canonical_dir(p, options.source.as_deref()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            source: options.source,
            input_lines: Vec::new(),
            resource_base: input_base.clone(),
            sandbox: false,
            input_base,
            allowed_roots,
            search_paths,
            quotas: options.quotas,
            validation_limits: ValidationLimits {
                max_nodes: options.quotas.max_nodes,
                max_depth: options.quotas.max_depth,
            },
            supplied_bytes: 0,
            is_package: false,
            included_files: HashSet::new(),
            granted_addresses: HashSet::new(),
            started: Instant::now(),
            total_bytes: 0,
            source_bytes: 0,
            source_files: 0,
            cache: HashMap::new(),
            assets: HashMap::new(),
            warnings: Vec::new(),
            loads: Vec::new(),
            wants_information: false,
        })
    }

    /// Resolve images and other resources from `base` instead of the input's
    /// directory, as a command line does with its working directory.
    pub fn with_resource_base(mut self, base: &Path) -> Result<Self, Diagnostic> {
        self.resource_base = canonical_dir(base, self.source.as_deref())?;
        Ok(self)
    }
    /// Treat every local file that the document names as missing.
    pub fn deny_local_files(&mut self) {
        self.sandbox = true;
    }
    /// Let `address` be read wherever it leads. Only for addresses that the
    /// user gave, not for those that a document names.
    pub fn grant_address(&mut self, address: &str) {
        for address in [
            address,
            address.split(['?', '#']).next().unwrap_or_default(),
        ] {
            self.granted_addresses.insert(address.to_owned());
        }
    }
    /// Whether local files and the environment are out of reach.
    pub fn is_sandboxed(&self) -> bool {
        self.sandbox
    }
    /// Take the files that the input includes from `base`, which need not exist,
    /// instead of the input's directory.
    pub fn set_include_base(&mut self, base: &Path) {
        self.input_base = base.to_owned();
    }
    /// Go on with another input, whose directory becomes readable.
    pub fn set_source(&mut self, input_base: &Path, source: &str) -> Result<(), Diagnostic> {
        self.input_base = canonical_dir(input_base, Some(source))?;
        if !self.allowed_roots.contains(&self.input_base) {
            self.allowed_roots.push(self.input_base.clone());
        }
        self.source = Some(source.to_owned());
        Ok(())
    }

    /// Identity of the converted input (commonly its path as given), if any.
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }
    /// Record the first line, from 0, and the name of each of several inputs
    /// that are read as one text.
    pub fn set_input_lines(&mut self, inputs: Vec<(usize, String)>) {
        self.input_lines = inputs;
    }
    /// What `set_input_lines` recorded; empty for a single input.
    pub fn input_lines(&self) -> &[(usize, String)] {
        &self.input_lines
    }
    /// Directory used as the base for relative resources in the input.
    pub fn input_base(&self) -> &Path {
        &self.input_base
    }
    /// Directory where relative paths of images start.
    pub fn resource_base(&self) -> &Path {
        &self.resource_base
    }
    /// Canonical input file, when `source` names an existing local file.
    pub fn source_path(&self) -> Option<PathBuf> {
        let source = input_path(Path::new(self.source.as_deref()?));
        let candidate = if source.is_absolute() {
            source.into_owned()
        } else {
            std::env::current_dir().ok()?.join(source)
        };
        std::fs::canonicalize(candidate).ok()
    }
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
    /// Quotas for writers materializing media that are already in the document.
    pub fn resource_quotas(&self) -> ResourceQuotas {
        self.quotas
    }
    /// Maximum size accepted for one input document.
    pub fn max_input_bytes(&self) -> u64 {
        self.quotas.max_input_bytes
    }
    pub fn resource_count(&self) -> usize {
        self.assets.len()
    }
    /// Limits for the document, given the input supplied so far.
    pub fn validation_limits(&self) -> ValidationLimits {
        self.validation_limits
    }
    /// Maximum number of package entries allowed for a document conversion.
    pub fn max_package_members(&self) -> usize {
        self.quotas.max_nodes
    }
    /// Maximum aggregate bytes read from a package during a conversion.
    pub fn max_package_bytes(&self) -> u64 {
        self.quotas.max_total_bytes
    }
    /// Maximum nesting depth accepted in package XML.
    pub fn max_xml_depth(&self) -> usize {
        self.quotas.max_depth
    }

    /// Reject an input that exceeds the input byte quota.
    pub fn check_input_size(&self, size: usize) -> Result<(), Diagnostic> {
        self.check_time()?;
        if size as u64 > self.quotas.max_input_bytes {
            return Err(diag(
                DiagnosticCode::ResourceLimitExceeded,
                "input byte limit exceeded",
                self.source.as_deref(),
                None,
            ));
        }
        Ok(())
    }
    /// Check an input document, and let the result be as large as it warrants.
    pub fn supply_input(&mut self, size: usize) -> Result<(), Diagnostic> {
        self.check_input_size(size)?;
        self.supply(size);
        Ok(())
    }
    /// Like [`Self::supply_input`] for an archive.
    pub fn supply_package(&mut self, size: usize) -> Result<(), Diagnostic> {
        self.is_package = true;
        self.supply_input(size)
    }
    fn supply(&mut self, size: usize) {
        self.supplied_bytes = self.supplied_bytes.saturating_add(size as u64);
        self.allow_document_nodes(self.node_allowance().for_text());
    }
    pub fn node_allowance(&self) -> NodeAllowance {
        NodeAllowance {
            max_nodes: self.quotas.max_nodes,
            supplied: self.supplied_bytes,
            is_package: self.is_package,
        }
    }
    /// Record a non-fatal conversion warning for the CLI or embedding caller.
    pub fn warn(
        &mut self,
        code: DiagnosticCode,
        message: impl Into<String>,
        cause: Option<String>,
    ) {
        let mut warning = Diagnostic::new(code, message);
        warning.source = self.source.clone();
        warning.cause = cause;
        self.warnings.push(warning);
    }
    /// Record a warning about the document whose message names the place.
    pub fn warn_of_mistake(&mut self, message: impl Into<String>) {
        self.warnings
            .push(Diagnostic::new(DiagnosticCode::SourceMistake, message));
    }
    /// The first line, from 0, and the name of each input. Standard input has
    /// none.
    pub fn named_inputs(&self) -> Vec<(usize, String)> {
        let inputs = if self.input_lines.is_empty() {
            vec![(0, self.source.clone().unwrap_or_default())]
        } else {
            self.input_lines.clone()
        };
        let named = |(line, name)| (line, if name == "-" { String::new() } else { name });
        inputs.into_iter().map(named).collect()
    }
    /// Have the readers record what they pass over, among the warnings.
    pub fn request_information(&mut self) {
        self.wants_information = true;
    }
    pub fn wants_information(&self) -> bool {
        self.wants_information
    }
    /// Record markup that a reader passes over, and its place.
    pub fn record_skipped(&mut self, markup: &str, place: &str) {
        self.inform(format!("Skipped '{markup}' at {place}"));
    }
    /// Record what is no warning, if it is asked for.
    pub fn inform(&mut self, message: String) {
        if self.wants_information {
            self.warnings
                .push(Diagnostic::new(DiagnosticCode::Information, message));
        }
    }
    /// Record that a file was looked for, whether it was found or not.
    pub fn record_load(&mut self, address: &str) {
        // Such an address can be as long as the file in it.
        if !address.starts_with("data:") {
            self.loads.push(address.to_owned());
        }
    }
    /// Drain the addresses of [`Self::record_load`].
    pub fn take_loads(&mut self) -> Vec<String> {
        std::mem::take(&mut self.loads)
    }
    /// Drain warnings emitted during this conversion.
    pub fn take_warnings(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.warnings)
    }
    pub fn validate_document(&self, document: &Document) -> Vec<Diagnostic> {
        let allowance = self.node_allowance();
        document.validate_weight(
            &self.validation_limits,
            allowance.for_filled_table(),
            allowance.for_weight(self.validation_limits.max_nodes),
        )
    }
    /// Accept a document of up to this many nodes, which a reader took from
    /// [`Self::node_allowance`].
    pub fn allow_document_nodes(&mut self, max_nodes: usize) {
        self.validation_limits.max_nodes = self.validation_limits.max_nodes.max(max_nodes);
    }

    /// Read a source file beneath an explicitly granted root without adding it
    /// to the document's media bundle. A relative path starts from `base` and
    /// from nowhere else, as for the includes of most formats in Pandoc.
    pub fn read_source_file(
        &mut self,
        base: &Path,
        requested: &Path,
    ) -> Result<(PathBuf, Vec<u8>), Diagnostic> {
        self.read_first_source_file(vec![base.join(requested)])
    }

    /// The same for a file that Pandoc looks for as it does for an image: in
    /// the search paths, then in the resource base.
    pub fn find_source_file(&mut self, requested: &Path) -> Result<(PathBuf, Vec<u8>), Diagnostic> {
        let candidates = self.resource_candidates(requested);
        self.read_first_source_file(candidates)
    }

    /// Where a resource can be; an absolute path replaces the directories.
    fn resource_candidates(&self, requested: &Path) -> Vec<PathBuf> {
        let bases = self.search_paths.iter().chain([&self.resource_base]);
        bases.map(|base| base.join(requested)).collect()
    }

    fn read_first_source_file(
        &mut self,
        candidates: Vec<PathBuf>,
    ) -> Result<(PathBuf, Vec<u8>), Diagnostic> {
        self.check_time()?;
        if self.sandbox {
            return Err(diag(
                DiagnosticCode::ResourceNotFound,
                "local files are not available in a sandbox",
                self.source.as_deref(),
                None,
            ));
        }
        let mut last_error = None;
        let mut denied = false;
        for candidate in candidates {
            let canonical = match std::fs::canonicalize(&candidate) {
                Ok(path) => path,
                Err(error) if is_symlink_cycle(&error) => {
                    return Err(diag(
                        DiagnosticCode::ResourceCycle,
                        "source path contains a symlink cycle",
                        self.source.as_deref(),
                        Some(error.to_string()),
                    ));
                }
                Err(error) => {
                    last_error = Some(error.to_string());
                    continue;
                }
            };
            if !self
                .allowed_roots
                .iter()
                .any(|root| canonical.starts_with(root))
            {
                denied = true;
                continue;
            }
            if !canonical.is_file() {
                last_error = Some("source target is not a regular file".to_owned());
                continue;
            }
            let limit = self.quotas.max_resource_bytes;
            let file = File::open(&canonical).map_err(|error| {
                diag(
                    DiagnosticCode::ResourceDenied,
                    "source file could not be opened",
                    self.source.as_deref(),
                    Some(error.to_string()),
                )
            })?;
            let mut bytes = Vec::new();
            file.take(limit.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|error| {
                    diag(
                        DiagnosticCode::ResourceDenied,
                        "source file read failed",
                        self.source.as_deref(),
                        Some(error.to_string()),
                    )
                })?;
            if bytes.len() as u64 > limit {
                return Err(diag(
                    DiagnosticCode::ResourceLimitExceeded,
                    "source file byte limit exceeded",
                    self.source.as_deref(),
                    None,
                ));
            }
            let next = self
                .source_bytes
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| {
                    diag(
                        DiagnosticCode::ResourceLimitExceeded,
                        "total source byte size overflow",
                        self.source.as_deref(),
                        None,
                    )
                })?;
            if next > self.quotas.max_total_bytes || self.source_files >= self.quotas.max_resources
            {
                return Err(diag(
                    DiagnosticCode::ResourceLimitExceeded,
                    "source expansion quota exceeded",
                    self.source.as_deref(),
                    None,
                ));
            }
            self.check_time()?;
            self.source_bytes = next;
            self.source_files += 1;
            // Naming a file again supplies nothing new.
            if self.included_files.insert(canonical.clone()) {
                self.supply(bytes.len());
            }
            return Ok((canonical, bytes));
        }
        if denied {
            Err(diag(
                DiagnosticCode::ResourceDenied,
                "source resolves outside explicitly allowed roots",
                self.source.as_deref(),
                last_error,
            ))
        } else {
            Err(diag(
                DiagnosticCode::ResourceNotFound,
                "source file was not found",
                self.source.as_deref(),
                last_error,
            ))
        }
    }

    /// Register bytes extracted from an archive/package through the same quotas,
    /// digest deduplication, and safe-name checks as filesystem/data resources.
    pub fn register_internal(
        &mut self,
        logical_path: String,
        media_type: Option<String>,
        bytes: Vec<u8>,
    ) -> Result<MediaAsset, Diagnostic> {
        self.check_time()?;
        validate_media_name(&logical_path).map_err(|cause| {
            diag(
                DiagnosticCode::InvalidMediaPath,
                "unsafe package-internal media name",
                self.source.as_deref(),
                Some(cause),
            )
        })?;
        self.register_asset(logical_path, media_type, bytes)
    }

    /// Like [`Self::resolve`], for pages that can name a file with a query or a
    /// fragment after it.
    pub fn resolve_page_reference(&mut self, uri: &str) -> Result<ResolvedResource, Diagnostic> {
        let resolved = self.resolve(uri);
        let base = uri.split(['?', '#']).next().unwrap_or_default();
        match resolved {
            Err(error)
                if error.code == DiagnosticCode::ResourceNotFound
                    && !base.is_empty()
                    && base.len() < uri.len() =>
            {
                self.resolve(base)
            }
            resolved => resolved,
        }
    }

    /// Resolve a URL-like resource. The whole address of a local file is its
    /// path, as in Pandoc. `http(s)` and other non-file schemes are
    /// returned unchanged for the writer; this function never opens a socket.
    pub fn resolve(&mut self, uri: &str) -> Result<ResolvedResource, Diagnostic> {
        self.check_time()?;
        if uri
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
        {
            return self.resolve_data(uri);
        }
        let mut is_file_uri = false;
        if let Some((scheme, _)) = uri.split_once(':') {
            is_file_uri = scheme.eq_ignore_ascii_case("file");
            if is_scheme(scheme) && !is_file_uri {
                let (_, fragment) = split_fragment(uri);
                return Ok(ResolvedResource::Remote(RemoteReference {
                    uri: uri.to_owned(),
                    fragment,
                }));
            }
        }
        let (path_part, fragment) = if is_file_uri {
            let (without_fragment, fragment) = split_fragment(uri);
            let path = without_fragment.split('?').next().unwrap_or_default();
            (path, fragment)
        } else {
            (uri, None)
        };
        if path_part.is_empty() {
            return Ok(ResolvedResource::Remote(RemoteReference {
                uri: uri.to_owned(),
                fragment,
            }));
        }
        let decoded = match percent_decode(path_part) {
            Ok(decoded) => decoded,
            // In the name of a file, a percent sign may also be just that.
            Err(_) if !is_file_uri => path_part.to_owned(),
            Err(e) => {
                return Err(diag(
                    DiagnosticCode::InvalidResourceUri,
                    "invalid percent escape or non-UTF-8 path",
                    self.source.as_deref(),
                    Some(e),
                ));
            }
        };
        let path = if is_file_uri {
            file_uri_path(&decoded).map_err(|e| {
                diag(
                    DiagnosticCode::InvalidResourceUri,
                    "invalid file URI",
                    self.source.as_deref(),
                    Some(e),
                )
            })?
        } else {
            PathBuf::from(decoded)
        };
        self.resolve_file(path, fragment, self.granted_addresses.contains(uri))
    }

    fn resolve_data(&mut self, uri: &str) -> Result<ResolvedResource, Diagnostic> {
        let (address, fragment) = split_fragment(uri);
        let limit = self.quotas.max_resource_bytes;
        let DataUri { media_type, bytes } =
            decode_data_uri(address, limit).map_err(|error| match error {
                // Pandoc takes this for the name of a file.
                DataUriError::BrokenEscape => diag(
                    DiagnosticCode::ResourceNotFound,
                    "invalid escape in data URI",
                    self.source.as_deref(),
                    None,
                ),
                DataUriError::TooLarge => diag(
                    DiagnosticCode::ResourceLimitExceeded,
                    "data URI exceeds resource byte limit",
                    self.source.as_deref(),
                    None,
                ),
            })?;
        let digest = digest(&bytes);
        let logical = format!("data-{}", digest_hex(&digest)[..16].to_owned());
        let asset = self.register_asset(logical, media_type, bytes)?;
        Ok(ResolvedResource::Embedded { asset, fragment })
    }

    fn resolve_file(
        &mut self,
        requested: PathBuf,
        fragment: Option<String>,
        is_granted: bool,
    ) -> Result<ResolvedResource, Diagnostic> {
        if self.sandbox {
            return Err(diag(
                DiagnosticCode::ResourceNotFound,
                "local files are not available in a sandbox",
                self.source.as_deref(),
                None,
            ));
        }
        if is_granted && is_stream(&requested) {
            return self.read_stream(requested, fragment);
        }
        let candidates = self.resource_candidates(&requested);
        let mut last_error = None;
        let mut denied = false;
        for candidate in candidates {
            let canonical = match std::fs::canonicalize(&candidate) {
                Ok(p) => p,
                Err(e) if is_symlink_cycle(&e) => {
                    return Err(diag(
                        DiagnosticCode::ResourceCycle,
                        "resource path contains a symlink cycle",
                        self.source.as_deref(),
                        Some(e.to_string()),
                    ));
                }
                Err(e) => {
                    last_error = Some(e.to_string());
                    continue;
                }
            };
            // Opening a named pipe would wait for a writer.
            if !canonical.is_file() {
                last_error = Some("resource is not a regular file".to_owned());
                continue;
            }
            if !is_granted
                && !self
                    .allowed_roots
                    .iter()
                    .any(|root| canonical.starts_with(root))
            {
                denied = true;
                continue;
            }
            if let Some(asset) = self.cache.get(&canonical) {
                return Ok(ResolvedResource::Embedded {
                    asset: asset.clone(),
                    fragment,
                });
            }
            let relative = self.logical_path(&canonical)?;
            let file = File::open(&canonical).map_err(|e| {
                diag(
                    DiagnosticCode::ResourceUnreadable,
                    "resource could not be opened",
                    self.source.as_deref(),
                    Some(e.to_string()),
                )
            })?;
            let limit = self.quotas.max_resource_bytes;
            let probe_limit = limit.saturating_add(1);
            let mut bytes = Vec::new();
            file.take(probe_limit)
                .read_to_end(&mut bytes)
                .map_err(|e| {
                    diag(
                        DiagnosticCode::ResourceUnreadable,
                        "resource read failed",
                        self.source.as_deref(),
                        Some(e.to_string()),
                    )
                })?;
            if bytes.len() as u64 > limit {
                return Err(diag(
                    DiagnosticCode::ResourceLimitExceeded,
                    "resource byte limit exceeded",
                    self.source.as_deref(),
                    None,
                ));
            }
            self.check_time()?;
            let mime = crate::media_types::of_path(&canonical.to_string_lossy());
            let mut asset = self.register_asset(relative, mime.clone(), bytes)?;
            // The name decides, not another file with the same bytes.
            asset.media_type = mime;
            self.cache.insert(canonical, asset.clone());
            return Ok(ResolvedResource::Embedded { asset, fragment });
        }
        if denied {
            Err(diag(
                DiagnosticCode::ResourceDenied,
                "resource resolves outside explicitly allowed roots",
                self.source.as_deref(),
                last_error,
            ))
        } else {
            Err(diag(
                DiagnosticCode::ResourceNotFound,
                "resource was not found in input base or search paths",
                self.source.as_deref(),
                last_error,
            ))
        }
    }

    /// Read a pipe that the user named, such as `<(COMMAND)`. It can be read
    /// only once, so its content is kept.
    fn read_stream(
        &mut self,
        requested: PathBuf,
        fragment: Option<String>,
    ) -> Result<ResolvedResource, Diagnostic> {
        if let Some(asset) = self.cache.get(&requested) {
            return Ok(ResolvedResource::Embedded {
                asset: asset.clone(),
                fragment,
            });
        }
        let limit = self.quotas.max_resource_bytes;
        let mut bytes = Vec::new();
        File::open(&requested)
            .and_then(|file| file.take(limit.saturating_add(1)).read_to_end(&mut bytes))
            .map_err(|error| {
                diag(
                    DiagnosticCode::ResourceUnreadable,
                    "resource could not be read",
                    self.source.as_deref(),
                    Some(error.to_string()),
                )
            })?;
        self.check_resource_size(bytes.len() as u64)?;
        let name = requested.to_string_lossy().into_owned();
        let logical = requested
            .file_name()
            .map_or_else(|| name.clone(), |name| name.to_string_lossy().into_owned());
        let mime = crate::media_types::of_path(&name);
        let mut asset = self.register_asset(logical, mime.clone(), bytes)?;
        asset.media_type = mime;
        self.cache.insert(requested, asset.clone());
        Ok(ResolvedResource::Embedded { asset, fragment })
    }

    fn logical_path(&self, canonical: &Path) -> Result<String, Diagnostic> {
        let root = self
            .allowed_roots
            .iter()
            .filter(|r| canonical.starts_with(r))
            .max_by_key(|r| r.components().count());
        // A granted file outside the roots is known by its own name.
        let relative = root
            .and_then(|root| canonical.strip_prefix(root).ok())
            .or_else(|| canonical.file_name().map(Path::new))
            .unwrap_or(canonical);
        let text = relative
            .to_str()
            .ok_or_else(|| {
                diag(
                    DiagnosticCode::InvalidMediaPath,
                    "resource path is not valid UTF-8",
                    self.source.as_deref(),
                    None,
                )
            })?
            .replace('\\', "/")
            // Other systems do not allow a colon in the name of a file.
            .replace(':', "_");
        validate_media_name(&text).map_err(|e| {
            diag(
                DiagnosticCode::InvalidMediaPath,
                "unsafe media output name",
                self.source.as_deref(),
                Some(e),
            )
        })?;
        Ok(text)
    }

    fn register_asset(
        &mut self,
        logical: String,
        media_type: Option<String>,
        bytes: Vec<u8>,
    ) -> Result<MediaAsset, Diagnostic> {
        let digest = digest(&bytes);
        if let Some(existing) = self.assets.get_mut(&digest) {
            if !existing.logical_paths.contains(&logical) {
                existing.logical_paths.push(logical.clone());
            }
            // The same bytes can have another name and type here.
            let mut asset = existing.clone();
            asset.logical_paths.retain(|path| *path != logical);
            asset.logical_paths.insert(0, logical);
            asset.media_type = media_type.or(asset.media_type);
            return Ok(asset);
        }
        self.check_resource_size(bytes.len() as u64)?;
        if self.assets.len() >= self.quotas.max_resources {
            return Err(diag(
                DiagnosticCode::ResourceLimitExceeded,
                "resource count limit exceeded",
                self.source.as_deref(),
                None,
            ));
        }
        let next = self
            .total_bytes
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| {
                diag(
                    DiagnosticCode::ResourceLimitExceeded,
                    "total resource size overflow",
                    self.source.as_deref(),
                    None,
                )
            })?;
        if next > self.quotas.max_total_bytes {
            return Err(diag(
                DiagnosticCode::ResourceLimitExceeded,
                "total resource byte limit exceeded",
                self.source.as_deref(),
                None,
            ));
        }
        let asset = MediaAsset {
            logical_paths: vec![logical],
            digest,
            media_type,
            bytes: Arc::from(bytes),
        };
        self.total_bytes = next;
        self.assets.insert(digest, asset.clone());
        Ok(asset)
    }

    fn check_resource_size(&self, size: u64) -> Result<(), Diagnostic> {
        self.check_time()?;
        if size > self.quotas.max_resource_bytes {
            return Err(diag(
                DiagnosticCode::ResourceLimitExceeded,
                "resource byte limit exceeded",
                self.source.as_deref(),
                None,
            ));
        }
        Ok(())
    }
    /// Check the cooperative elapsed-time limit of this conversion.
    pub fn check_time(&self) -> Result<(), Diagnostic> {
        if self.started.elapsed() > self.quotas.max_elapsed {
            Err(diag(
                DiagnosticCode::ResourceTimeout,
                "conversion resource time budget exceeded",
                self.source.as_deref(),
                None,
            ))
        } else {
            Ok(())
        }
    }
}

/// Reject output names capable of escaping a media/package destination.
pub fn validate_media_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.contains('\0')
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains(':')
    {
        return Err("empty, absolute, drive-qualified, or NUL-containing path".into());
    }
    let normalized = name.replace('\\', "/");
    let path = Path::new(&normalized);
    if path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) || normalized
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err("path contains traversal or empty component".into());
    }
    Ok(())
}

fn is_symlink_cycle(error: &io::Error) -> bool {
    #[cfg(target_os = "macos")]
    {
        error.raw_os_error() == Some(62)
    }
    #[cfg(target_os = "linux")]
    {
        error.raw_os_error() == Some(40)
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    {
        error
            .to_string()
            .to_ascii_lowercase()
            .contains("too many levels of symbolic links")
    }
    #[cfg(windows)]
    {
        error.raw_os_error() == Some(1921)
    }
    #[cfg(not(any(unix, windows)))]
    {
        error
            .to_string()
            .to_ascii_lowercase()
            .contains("symbolic link")
    }
}
/// Whether the path names a pipe, a device or a file that is open already, as
/// `/dev/stdin` can.
fn is_stream(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|file| {
        !file.is_dir()
            && (!file.is_file() || path == Path::new("/dev/stdin") || path.starts_with("/dev/fd"))
    })
}

fn canonical_dir(path: &Path, source: Option<&str>) -> Result<PathBuf, Diagnostic> {
    let canonical = std::fs::canonicalize(path).map_err(|e| {
        diag(
            DiagnosticCode::ResourceDenied,
            "resource directory could not be canonicalized",
            source,
            Some(e.to_string()),
        )
    })?;
    if !canonical.is_dir() {
        return Err(diag(
            DiagnosticCode::ResourceDenied,
            "resource root is not a directory",
            source,
            None,
        ));
    }
    Ok(canonical)
}
fn diag(
    code: DiagnosticCode,
    message: &str,
    source: Option<&str>,
    cause: Option<String>,
) -> Diagnostic {
    Diagnostic::new(code, message).with_context(source, cause)
}
fn split_fragment(uri: &str) -> (&str, Option<String>) {
    match uri.split_once('#') {
        Some((base, fragment)) => (base, Some(fragment.to_owned())),
        None => (uri, None),
    }
}
/// Whether the text before a colon is a URI scheme. One letter is a Windows
/// drive, and text with other characters is part of a file name.
fn is_scheme(text: &str) -> bool {
    text.len() > 1
        && text.starts_with(|first: char| first.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
}

fn file_uri_path(value: &str) -> Result<PathBuf, String> {
    let remainder = if value
        .get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
    {
        &value[5..]
    } else {
        return Err("not a file URI".into());
    };
    let path = if let Some(rest) = remainder.strip_prefix("//") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
            return Err("non-local file URI authority is forbidden".into());
        }
        format!("/{path}")
    } else {
        remainder.to_owned()
    };
    Ok(uri_path_to_path(&path))
}
/// The path of a `file:` address as the system has it: a drive letter comes
/// after no slash.
pub(crate) fn uri_path_to_path(path: &str) -> PathBuf {
    let after_slash = path.strip_prefix('/').filter(|rest| {
        cfg!(windows) && matches!(rest.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
    });
    PathBuf::from(after_slash.unwrap_or(path))
}
/// The path that the address of a local file stands for.
pub fn decoded_path(address: &str) -> String {
    percent_decode(address).unwrap_or_else(|_| address.to_owned())
}
fn percent_decode(input: &str) -> Result<String, String> {
    String::from_utf8(percent_decode_bytes(input)?).map_err(|e| e.to_string())
}
fn percent_decode_bytes(input: &str) -> Result<Vec<u8>, String> {
    let src = input.as_bytes();
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'%' {
            if i + 2 >= src.len() {
                return Err("incomplete percent escape".into());
            }
            let hi = hex(src[i + 1]).ok_or("invalid percent escape")?;
            let lo = hex(src[i + 2]).ok_or("invalid percent escape")?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
    Ok(out)
}
fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}
/// What a `data:` address holds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DataUri {
    pub media_type: Option<String>,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataUriError {
    BrokenEscape,
    TooLarge,
}
/// Decode a `data:` address without a fragment, whose content may have up to
/// `max_bytes`.
pub fn decode_data_uri(address: &str, max_bytes: u64) -> Result<DataUri, DataUriError> {
    let (_, raw) = address.split_once(':').unwrap_or_default();
    let has_broken_escape = raw.split('%').skip(1).any(|rest| {
        !rest
            .as_bytes()
            .get(..2)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    });
    if has_broken_escape {
        return Err(DataUriError::BrokenEscape);
    }
    // Without a comma there is a type, but no data.
    let (metadata, encoded_payload) = raw.split_once(',').unwrap_or((raw, ""));
    let (media_type, base64) = parse_data_metadata(metadata);
    let maximum_encoded = if base64 {
        (max_bytes.saturating_add(2) / 3).saturating_mul(4)
    } else {
        max_bytes.saturating_mul(3)
    };
    if encoded_payload.len() as u64 > maximum_encoded.saturating_add(8) {
        return Err(DataUriError::TooLarge);
    }
    let decoded = percent_decode_bytes(encoded_payload).map_err(|_| DataUriError::BrokenEscape)?;
    let bytes = if base64 {
        decode_base64_leniently(&decoded)
    } else {
        decoded
    };
    if bytes.len() as u64 > max_bytes {
        return Err(DataUriError::TooLarge);
    }
    Ok(DataUri { media_type, bytes })
}
/// The type of a data URI and whether its data are in base64, which only the
/// last field can say.
fn parse_data_metadata(metadata: &str) -> (Option<String>, bool) {
    let metadata: String = metadata.split_whitespace().collect();
    let mime = metadata.split(';').next().unwrap_or_default();
    let base64 = metadata.ends_with(";base64");
    ((!mime.is_empty()).then(|| mime.to_owned()), base64)
}

/// Decode base64 as Pandoc does: other characters are skipped, padding that
/// completes a group ends the data, and a last group may lack its padding.
fn decode_base64_leniently(encoded: &[u8]) -> Vec<u8> {
    let mut digits = Vec::with_capacity(encoded.len());
    for &byte in encoded {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/') {
            digits.push(byte);
        } else if byte == b'=' && digits.len() % 4 >= 2 {
            break;
        }
    }
    // One digit is less than a byte.
    if digits.len() % 4 == 1 {
        digits.pop();
    }
    let engine = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::RequireNone)
            .with_decode_allow_trailing_bits(true),
    );
    engine.decode(digits).unwrap_or_default()
}

fn digest(bytes: &[u8]) -> ContentDigest {
    ContentDigest(Sha256::digest(bytes).into())
}
fn digest_hex(digest: &ContentDigest) -> String {
    digest.0.iter().map(|b| format!("{b:02x}")).collect()
}
