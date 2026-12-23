//! Options of the formats that divide a document into several pages.

use super::read_local_file;
use folio_formats::registry::BookOptions;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct BookArguments {
    pub(super) split_level: Option<i64>,
    pub(super) stylesheets: Vec<PathBuf>,
    pub(super) chunk_template: Option<String>,
    pub(super) cover_image: Option<PathBuf>,
    pub(super) metadata: Option<PathBuf>,
    pub(super) omit_title_page: bool,
    pub(super) fonts: Vec<PathBuf>,
    pub(super) directory: Option<String>,
}

impl BookArguments {
    pub(super) fn load(self, writer: &str) -> Result<BookOptions, String> {
        let metadata = self
            .metadata
            .map(|path| {
                String::from_utf8(read_local_file(&path, "EPUB metadata")?)
                    .map_err(|_| format!("EPUB metadata {} is not UTF-8", path.display()))
            })
            .transpose()?;
        if !matches!(writer, "epub" | "epub2" | "epub3" | "chunkedhtml") {
            return Ok(BookOptions::default());
        }
        Ok(BookOptions {
            split_level: self.split_level,
            stylesheets: self
                .stylesheets
                .iter()
                .map(|path| read_local_file(path, "stylesheet"))
                .collect::<Result<_, _>>()?,
            stylesheet_names: self
                .stylesheets
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            chunk_template: self.chunk_template,
            cover_image: self
                .cover_image
                .as_deref()
                .map(|path| named_file(path, "cover image"))
                .transpose()?,
            metadata,
            omit_title_page: self.omit_title_page,
            fonts: self
                .fonts
                .iter()
                .map(|path| named_file(path, "font"))
                .collect::<Result<_, _>>()?,
            directory: self.directory,
        })
    }
}

fn named_file(path: &Path, kind: &str) -> Result<(String, Vec<u8>), String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{kind} {} has no usable file name", path.display()))?;
    Ok((name.to_owned(), read_local_file(path, kind)?))
}
