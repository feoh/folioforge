//! Options of the formats that divide a document into several pages.

use super::read_local_file;
use folio_formats::registry::BookOptions;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(super) const HELP: &[&str] = &[
    "  -c, --css FILE          Use a stylesheet for HTML or EPUB output (repeatable)",
    "      --split-level N     Deepest heading level that starts a new EPUB or chunked HTML page (1-6)",
    "      --epub-chapter-level N  Deprecated alias for --split-level",
    "      --chunk-template TEMPLATE  File name pattern for chunked HTML pages",
    "      --epub-cover-image FILE  Use an image as the EPUB cover",
    "      --epub-metadata FILE  Add Dublin Core elements to the EPUB metadata",
    "      --epub-title-page[=true|false]  Include a title page in EPUB output",
    "      --epub-embed-font FILE  Embed a font in EPUB output (repeatable)",
    "      --epub-subdirectory NAME  Directory of the content in EPUB output (default: EPUB)",
];

#[derive(Default)]
pub(super) struct BookArguments {
    /// The first option for divided documents, for error messages.
    first: Option<&'static str>,
    /// The first option that only EPUB has.
    first_for_epub: Option<&'static str>,
    split_level: Option<i64>,
    stylesheets: Vec<PathBuf>,
    chunk_template: Option<String>,
    cover_image: Option<PathBuf>,
    metadata: Option<PathBuf>,
    omit_title_page: bool,
    fonts: Vec<PathBuf>,
    directory: Option<String>,
}

fn option_name(argument: &str) -> Option<(&'static str, Option<&str>)> {
    if let Some(path) = argument.strip_prefix("-c") {
        return (!argument.starts_with("--"))
            .then_some(("--css", (!path.is_empty()).then_some(path)));
    }
    let (name, value) = match argument.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (argument, None),
    };
    [
        "--css",
        "--split-level",
        "--epub-chapter-level",
        "--chunk-template",
        "--epub-cover-image",
        "--epub-metadata",
        "--epub-title-page",
        "--epub-embed-font",
        "--epub-subdirectory",
    ]
    .into_iter()
    .find(|known| *known == name)
    .map(|known| (known, value))
}

impl BookArguments {
    /// Read the option at `index`, and move `index` to its last argument.
    /// Returns whether it was one of these options.
    pub(super) fn parse(&mut self, args: &[OsString], index: &mut usize) -> Result<bool, String> {
        let Some((name, value)) = args[*index].to_str().and_then(option_name) else {
            return Ok(false);
        };
        if name != "--css" {
            self.first.get_or_insert(name);
        }
        if name.starts_with("--epub-") && name != "--epub-chapter-level" {
            self.first_for_epub.get_or_insert(name);
        }
        if name == "--epub-title-page" {
            self.omit_title_page = match value {
                None | Some("true") => false,
                Some("false") => true,
                Some(_) => {
                    return Err(format!("Argument of {name} must be either true or false"));
                }
            };
            return Ok(true);
        }
        let value = match value {
            Some(value) => OsString::from(value),
            None => {
                *index += 1;
                args.get(*index)
                    .cloned()
                    .ok_or_else(|| format!("option {name} requires a value"))?
            }
        };
        let text = || {
            value
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("value of {name} is not UTF-8"))
        };
        match name {
            "--css" => self.stylesheets.push(value.into()),
            "--split-level" | "--epub-chapter-level" => {
                let level = text()?
                    .parse()
                    .ok()
                    .filter(|level| (1..=6).contains(level))
                    .ok_or_else(|| {
                        format!("Argument of {name} must be a number between 1 and 6")
                    })?;
                self.split_level = Some(level);
            }
            "--chunk-template" => self.chunk_template = Some(text()?),
            "--epub-cover-image" => self.cover_image = Some(value.into()),
            "--epub-metadata" => self.metadata = Some(value.into()),
            "--epub-embed-font" => self.fonts.push(value.into()),
            _ => {
                let directory = text()?;
                if !directory.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                    return Err(format!("Argument of {name} must be alphanumeric"));
                }
                self.directory = Some(directory);
            }
        }
        Ok(true)
    }

    pub(super) fn load(self, writer: &str) -> Result<BookOptions, String> {
        let is_epub = matches!(writer, "epub" | "epub2" | "epub3");
        let unsupported = if is_epub || writer == "chunkedhtml" {
            self.first_for_epub.filter(|_| !is_epub)
        } else {
            self.first
        };
        if let Some(name) = unsupported {
            return Err(format!(
                "{name} is not supported by output format {writer:?}"
            ));
        }
        let metadata = self
            .metadata
            .map(|path| {
                String::from_utf8(read_local_file(&path, "EPUB metadata")?)
                    .map_err(|_| format!("EPUB metadata {} is not UTF-8", path.display()))
            })
            .transpose()?;
        Ok(BookOptions {
            split_level: self.split_level,
            stylesheets: self
                .stylesheets
                .iter()
                .filter(|_| is_epub)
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

#[cfg(test)]
mod tests {
    use super::BookArguments;
    use std::ffi::OsString;

    fn parse(args: &[&str]) -> Result<BookArguments, String> {
        let args = args.iter().map(OsString::from).collect::<Vec<_>>();
        let mut parsed = BookArguments::default();
        let mut index = 0;
        while index < args.len() {
            assert!(parsed.parse(&args, &mut index)?, "{:?}", args[index]);
            index += 1;
        }
        Ok(parsed)
    }

    #[test]
    fn values_follow_or_are_attached() {
        let parsed = parse(&[
            "-c",
            "a.css",
            "--css=b.css",
            "-cc.css",
            "--split-level",
            "2",
        ])
        .expect("valid options");
        assert_eq!(parsed.stylesheets.len(), 3);
        assert_eq!(parsed.split_level, Some(2));
        assert!(parse(&["--split-level=7"]).is_err());
        assert!(parse(&["--epub-subdirectory=../x"]).is_err());
        assert!(parse(&["--css"]).is_err());
    }

    #[test]
    fn formats_without_pages_reject_the_options() {
        assert!(parse(&["--split-level=2"]).unwrap().load("html").is_err());
        assert!(parse(&["--split-level=2"]).unwrap().load("epub2").is_ok());
        let title_page = parse(&["--epub-title-page=false"]).unwrap();
        assert!(title_page.load("chunkedhtml").is_err());
    }
}
