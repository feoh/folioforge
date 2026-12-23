use folio_core::model::{Document, MediaAsset};

/// Media that a reader stored under the name an image refers to.
pub(crate) fn stored<'a>(document: &'a Document, url: &str) -> Option<&'a MediaAsset> {
    let reference = document
        .media_references
        .iter()
        .find(|reference| reference.logical_path == url)?;
    document.media.get(&reference.digest)
}
