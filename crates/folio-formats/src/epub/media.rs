//! Images and other files that chapters show.

use super::{
    mime, raw_html,
    walk::{self, Rewrite},
};
use crate::registry::FormatError;
use folio_core::{
    model::{Block, DiagnosticCode, Document, Inline, MediaAsset},
    resource::{ConversionContext, ResolvedResource},
};
use std::collections::HashMap;

pub(super) struct MediaFile {
    /// Path below the directory of the package document.
    pub path: String,
    pub media_type: Option<String>,
    pub asset: MediaAsset,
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

    /// Point every image in the chapters to its place in the package.
    pub(super) fn collect(&mut self, blocks: &mut [Block]) -> Result<(), FormatError> {
        walk::blocks(blocks, self);
        self.error.take().map_or(Ok(()), Err)
    }

    /// The file for a source address, if it can be read.
    pub(super) fn file(&mut self, url: &str) -> Result<Option<usize>, FormatError> {
        if let Some(known) = self.known.get(url) {
            return Ok(*known);
        }
        let index = self.new_file(url)?;
        self.known.insert(url.to_owned(), index);
        Ok(index)
    }

    /// Like [`Self::file`], but separate from any earlier file.
    pub(super) fn new_file(&mut self, url: &str) -> Result<Option<usize>, FormatError> {
        Ok(match self.load(url)? {
            Ok(asset) => {
                let source = url.split(['?', '#']).next().unwrap_or_default();
                let suffix = source
                    .rsplit('/')
                    .next()
                    .filter(|_| !url.starts_with("data:"))
                    .and_then(|name| name.rsplit_once('.'))
                    .map(|(_, suffix)| suffix)
                    .filter(|suffix| {
                        !suffix.is_empty()
                            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
                    })
                    .or_else(|| asset.media_type.as_deref().and_then(mime::extension))
                    .map(|suffix| format!(".{suffix}"))
                    .unwrap_or_default();
                let index = self.files.len();
                let path = format!("media/file{index}{suffix}");
                self.files.push(MediaFile {
                    media_type: mime::from_path(&path)
                        .map(str::to_owned)
                        .or_else(|| asset.media_type.clone()),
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
        let media_type = mime::from_path(name).map(str::to_owned);
        let asset = self
            .context
            .register_internal(name.to_owned(), media_type.clone(), bytes.to_vec())
            .map_err(|error| FormatError::new(self.format, error.to_string()))?;
        let suffix = name
            .rsplit_once('.')
            .map(|(_, suffix)| format!(".{suffix}"))
            .unwrap_or_default();
        let index = self.files.len();
        self.files.push(MediaFile {
            path: format!("media/file{index}{suffix}"),
            media_type,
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
        if url.contains('?') && !url.starts_with("data:") {
            return Ok(Err("a local file has no query".into()));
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

impl Rewrite for Media<'_> {
    fn block(&mut self, block: &mut Block) {
        if let Block::RawBlock(format, source) = block {
            self.raw(format, source);
        }
    }

    fn inline(&mut self, inline: &mut Inline) {
        match inline {
            Inline::Image(_, _, target) => target.url = self.replacement(&target.url),
            Inline::RawInline(format, source) => self.raw(format, source),
            _ => {}
        }
    }
}
