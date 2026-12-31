//! Images and other files that chapters show.

use super::{
    raw_html,
    walk::{self, Rewrite},
};
use crate::registry::FormatError;
use folio_core::{
    media_types,
    model::{Block, DiagnosticCode, Document, Inline, MediaAsset, MetaValue},
    resource::{ConversionContext, ResolvedResource},
};
use std::collections::{BTreeMap, HashMap};

pub(super) struct MediaFile {
    /// Path below the directory of the package document.
    pub path: String,
    pub media_type: Option<String>,
    pub asset: MediaAsset,
}

/// The type that the package document gives to a file; Pandoc names only those
/// of images, sound and video.
fn package_type(path: &str) -> Option<String> {
    media_types::of_path(path).filter(|media_type| {
        ["image/", "audio/", "video/"]
            .iter()
            .any(|kind| media_type.starts_with(kind))
    })
}

/// Collects media and numbers them in the order they are first shown.
pub(super) struct Media<'a> {
    document: &'a Document,
    context: &'a mut ConversionContext,
    format: &'static str,
    /// File index by source address; missing media have none.
    known: HashMap<String, Option<usize>>,
    pub files: Vec<MediaFile>,
    error: Option<FormatError>,
}

impl<'a> Media<'a> {
    pub(super) fn new(
        document: &'a Document,
        context: &'a mut ConversionContext,
        format: &'static str,
    ) -> Self {
        Self {
            document,
            context,
            format,
            known: HashMap::new(),
            files: Vec::new(),
            error: None,
        }
    }

    /// Point every image in the metadata and the chapters to its place in the
    /// package. Fields that no page shows count as well, as in Pandoc.
    pub(super) fn collect(
        &mut self,
        fields: &mut BTreeMap<String, MetaValue>,
        blocks: &mut [Block],
    ) -> Result<(), FormatError> {
        // Pandoc numbers the media of all inline content before raw blocks.
        walk::fields(fields.values_mut(), &mut InlineMedia(self));
        walk::blocks(blocks, &mut InlineMedia(self));
        walk::fields(fields.values_mut(), &mut RawBlockMedia(self));
        walk::blocks(blocks, &mut RawBlockMedia(self));
        self.error.take().map_or(Ok(()), Err)
    }

    /// The file for a source address, if it can be read.
    pub(super) fn file(&mut self, url: &str) -> Result<Option<usize>, FormatError> {
        // A missing file is looked for again, with another warning.
        if let Some(Some(known)) = self.known.get(url) {
            return Ok(Some(*known));
        }
        let index = self.new_file(url)?;
        self.known.insert(url.to_owned(), index);
        Ok(index)
    }

    /// Like [`Self::file`], but separate from any earlier file.
    pub(super) fn new_file(&mut self, url: &str) -> Result<Option<usize>, FormatError> {
        Ok(match self.load(url)? {
            Ok(asset) => {
                let known = if url.starts_with("data:") {
                    asset.media_type.clone()
                } else {
                    media_types::of_path(url)
                };
                let suffix = known
                    .and_then(|media_type| media_types::extension(&media_type))
                    .or_else(|| {
                        let name = url.rsplit('/').next()?;
                        let (_, suffix) = name.rsplit_once('.')?;
                        let is_plain = !suffix.is_empty()
                            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric());
                        (is_plain && !url.starts_with("data:")).then_some(suffix)
                    })
                    .map(|suffix| format!(".{suffix}"))
                    .unwrap_or_default();
                let index = self.files.len();
                let path = format!("media/file{index}{suffix}");
                self.files.push(MediaFile {
                    media_type: package_type(&path),
                    path,
                    asset,
                });
                Some(index)
            }
            Err(reason) => {
                let name = if url.len() > 200 { "data" } else { url };
                self.context.warn(
                    DiagnosticCode::ResourceNotFound,
                    format!("could not fetch resource {name}: {reason}"),
                    None,
                );
                None
            }
        })
    }

    /// Add a file whose content is known already.
    pub(super) fn add(&mut self, name: &str, bytes: &[u8]) -> Result<usize, FormatError> {
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let media_type = media_types::of_path(name);
        let asset = self
            .context
            .register_internal(name.to_owned(), media_type, bytes.to_vec())
            .map_err(|error| FormatError::new(self.format, error.to_string()))?;
        let suffix = name
            .rsplit_once('.')
            .map(|(_, suffix)| format!(".{suffix}"))
            .unwrap_or_default();
        let index = self.files.len();
        self.files.push(MediaFile {
            media_type: package_type(name),
            path: format!("media/file{index}{suffix}"),
            asset,
        });
        Ok(index)
    }

    /// The bytes behind an address, or why they are unavailable.
    fn load(&mut self, url: &str) -> Result<Result<MediaAsset, String>, FormatError> {
        let stored = self
            .document
            .media_references
            .iter()
            .find(|reference| {
                reference.logical_path == url
                    || (url.contains('%')
                        && super::reader::unescape_uri(url) == reference.logical_path)
            })
            .and_then(|reference| self.document.media.get(&reference.digest));
        if let Some(asset) = stored {
            return Ok(Ok(asset.clone()));
        }
        match self.context.resolve(url) {
            Ok(ResolvedResource::Embedded { asset, .. }) => Ok(Ok(asset)),
            Ok(ResolvedResource::Remote(_)) => Ok(Err("remote resources are not fetched".into())),
            Err(error) if error.code.is_limit() => {
                Err(FormatError::new(self.format, error.to_string()))
            }
            Err(error) => Ok(Err(error.to_string())),
        }
    }

    /// The new address, as seen from a chapter. Pandoc puts `../` before the
    /// address of a medium it cannot read, too.
    fn replacement(&mut self, url: &str) -> String {
        match self.file(url) {
            Ok(Some(index)) => format!("../{}", self.files[index].path),
            Ok(None) => {
                let address = match url.strip_prefix('#') {
                    Some(fragment) => {
                        format!("#{}", crate::html::output_identifier(fragment, false))
                    }
                    None => url.to_owned(),
                };
                format!("../{address}")
            }
            Err(error) => {
                self.error.get_or_insert(error);
                url.to_owned()
            }
        }
    }

    fn raw(&mut self, format: &str, source: &mut String) {
        if matches!(format, "html" | "html4" | "html5") {
            *source = raw_html::rewrite(source, &mut |url| self.replacement(url));
        }
    }
}

struct InlineMedia<'m, 'a>(&'m mut Media<'a>);
struct RawBlockMedia<'m, 'a>(&'m mut Media<'a>);

impl Rewrite for RawBlockMedia<'_, '_> {
    fn block(&mut self, block: &mut Block) {
        if let Block::RawBlock(format, source) = block {
            self.0.raw(format, source);
        }
    }
}

impl Rewrite for InlineMedia<'_, '_> {
    fn inline(&mut self, inline: &mut Inline) {
        match inline {
            // Such an image stays where it is, whatever the value.
            Inline::Image(attributes, _, _)
                if attributes
                    .key_values
                    .iter()
                    .any(|(name, _)| name == "external") => {}
            Inline::Image(_, _, target) => target.url = self.0.replacement(&target.url),
            Inline::RawInline(format, source) => self.0.raw(format, source),
            _ => {}
        }
    }
}
