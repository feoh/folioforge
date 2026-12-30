//! Files that the user names, as a path or as an address.
//!
//! These rules are for the names on the command line and in defaults files.
//! They read whatever file the user can read, so what a document names has to
//! go through [`crate::resource::ConversionContext`] instead, which knows the
//! directories that a conversion may read.
use crate::resource::{DataUri, decode_data_uri, decoded_path, uri_path_to_path};
use std::borrow::Cow;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// What the name of a file stands for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NamedFile {
    /// A `data:` address without its fragment, which holds the content.
    Data(String),
    Path(PathBuf),
    /// It would have to be fetched, which is never done.
    Remote,
}

impl NamedFile {
    /// The rule for files that support a conversion, such as templates. The
    /// path of a `file:` address keeps its escapes and gets those it lacks,
    /// but the escapes of a name that is no address are decoded, as in Pandoc.
    pub fn of_option(name: &Path) -> Self {
        let Some(text) = name.to_str() else {
            return Self::Path(name.to_owned());
        };
        if text.starts_with("//") {
            return Self::Remote;
        }
        let Some(scheme) = scheme(text) else {
            return Self::Path(decoded_path(text).into());
        };
        let is_data = scheme.eq_ignore_ascii_case("data");
        if !is_data && !scheme.eq_ignore_ascii_case("file") {
            return Self::Remote;
        }
        let address = text.replace('\\', "/");
        let escaped = escape(&address);
        if !is_uri(&escaped) {
            return Self::Path(decoded_path(text).into());
        }
        if is_data {
            let end = address.find(['?', '#']).unwrap_or(address.len());
            return Self::Data(address[..end].to_owned());
        }
        Self::Path(file_address_path(&escaped))
    }

    /// The rule for the documents to convert: only a correct address is one,
    /// and data: is the name of a file.
    pub fn of_input(name: &Path) -> Self {
        let address = name.to_str().filter(|text| is_uri(text));
        let scheme = address.and_then(scheme).map(str::to_ascii_lowercase);
        match (address, scheme.as_deref()) {
            (Some(address), Some("file")) => Self::Path(file_address_path(address)),
            (Some(_), Some("http" | "https")) => Self::Remote,
            _ => Self::Path(name.to_owned()),
        }
    }
}

/// The path of an input that is read from a local file.
pub fn input_path(name: &Path) -> Cow<'_, Path> {
    match NamedFile::of_input(name) {
        NamedFile::Path(path) => Cow::Owned(path),
        NamedFile::Data(_) | NamedFile::Remote => Cow::Borrowed(name),
    }
}

#[derive(Debug)]
pub enum FetchError {
    Remote,
    /// There is no such file; the path is the one that the name stands for.
    Missing(PathBuf),
    TooLarge,
    Unreadable(std::io::Error),
}

/// Where the file at `path` is: in one of the directories, or else at the path
/// itself. Directories do not count.
pub fn locate(path: &Path, directories: &[PathBuf]) -> Option<PathBuf> {
    directories
        .iter()
        .map(|directory| directory.join(path))
        .chain([path.to_owned()])
        .find(|path| path.exists() && !path.is_dir())
}

/// Read a file that the user named for an option.
pub fn fetch(name: &Path, directories: &[PathBuf], max_bytes: u64) -> Result<Vec<u8>, FetchError> {
    let path = match NamedFile::of_option(name) {
        NamedFile::Remote => return Err(FetchError::Remote),
        NamedFile::Data(address) => {
            return decode_data_uri(&address, max_bytes)
                .map(|DataUri { bytes, .. }| bytes)
                .map_err(|_| FetchError::TooLarge);
        }
        NamedFile::Path(path) => path,
    };
    let Some(found) = locate(&path, directories) else {
        return Err(FetchError::Missing(path));
    };
    read(&found, max_bytes)
}

/// Read a file of up to `max_bytes`.
pub fn read(path: &Path, max_bytes: u64) -> Result<Vec<u8>, FetchError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| {
            file.take(max_bytes.saturating_add(1))
                .read_to_end(&mut bytes)
        })
        .map_err(FetchError::Unreadable)?;
    if bytes.len() as u64 > max_bytes {
        return Err(FetchError::TooLarge);
    }
    Ok(bytes)
}

/// The scheme of an address. One letter is a Windows drive.
fn scheme(name: &str) -> Option<&str> {
    let (scheme, _) = name.split_once(':')?;
    let is_scheme = scheme.len() > 1
        && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte));
    is_scheme.then_some(scheme)
}

/// Escape what an address cannot hold, except brackets, which Pandoc leaves.
fn escape(address: &str) -> String {
    let mut escaped = String::with_capacity(address.len());
    for byte in address.bytes() {
        if byte.is_ascii_graphic() && !b"\"<>^`{|}".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

/// Whether text with a scheme has only the characters of an address, complete
/// escapes and at most one fragment.
fn is_uri(address: &str) -> bool {
    let is_allowed =
        |byte: u8| byte.is_ascii_alphanumeric() || b"-._~:/?#@!$&'()*+,;=%".contains(&byte);
    let is_escape = |rest: &str| {
        rest.as_bytes()
            .get(..2)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    };
    address.bytes().all(is_allowed)
        && address.split('%').skip(1).all(is_escape)
        && address.matches('#').count() < 2
}

/// The path in a `file:` address. The host before it counts for nothing.
fn file_address_path(address: &str) -> PathBuf {
    let (_, rest) = address.split_once(':').unwrap_or_default();
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let path = match rest.strip_prefix("//") {
        Some(rest) => &rest[rest.find('/').unwrap_or(rest.len())..],
        None => rest,
    };
    uri_path_to_path(path)
}

#[cfg(test)]
mod tests {
    use super::{FetchError, NamedFile, fetch};
    use std::path::Path;

    fn option(name: &str) -> NamedFile {
        NamedFile::of_option(Path::new(name))
    }
    fn input(name: &str) -> NamedFile {
        NamedFile::of_input(Path::new(name))
    }
    fn path(path: &str) -> NamedFile {
        NamedFile::Path(path.into())
    }
    fn data(address: &str) -> NamedFile {
        NamedFile::Data(address.to_owned())
    }

    #[test]
    fn a_file_address_keeps_its_escapes_and_a_path_does_not() {
        for (name, expected) in [
            ("file:a.html", "a.html"),
            ("FILE:///x/a.html?q#f", "/x/a.html"),
            ("file://host/x/a.html", "/x/a.html"),
            ("file:///x/a%20b.html", "/x/a%20b.html"),
            ("file:///x/a b{é.html", "/x/a%20b%7B%C3%A9.html"),
            ("file:\\x\\a.html", "/x/a.html"),
            ("file:", ""),
            ("file://host", ""),
            ("a%20b.html", "a b.html"),
            ("a%zz.html", "a%zz.html"),
            ("a.html#f", "a.html#f"),
            ("c:/x", "c:/x"),
            // These are no addresses, so they are the names of files.
            ("file:///x/[a].html", "file:///x/[a].html"),
            ("file:a#b#c", "file:a#b#c"),
            ("data:,%zz", "data:,%zz"),
            ("data:,a]", "data:,a]"),
        ] {
            assert_eq!(option(name), path(expected), "{name}");
        }
    }

    #[test]
    fn a_drive_letter_is_no_directory_on_windows() {
        let expected = if cfg!(windows) {
            "C:/x/a.html"
        } else {
            "/C:/x/a.html"
        };
        assert_eq!(option("file:///C:/x/a.html"), path(expected));
        assert_eq!(input("file:///C:/x/a.html"), path(expected));
    }

    #[test]
    fn data_ends_at_a_query_or_a_fragment() {
        assert_eq!(option("DATA:text/html,a b?c"), data("DATA:text/html,a b"));
        assert_eq!(option("data:,a\\b<é#c"), data("data:,a/b<é"));
        for name in ["http://localhost/x", "foo:bar", "//localhost/x"] {
            assert_eq!(option(name), NamedFile::Remote, "{name}");
        }
    }

    #[test]
    fn an_input_is_an_address_only_if_it_is_a_correct_one() {
        assert_eq!(input("file:///x/a%20b.md?q"), path("/x/a%20b.md"));
        assert_eq!(input("HTTPS://localhost/x"), NamedFile::Remote);
        for name in [
            "file:///x/a b.md",
            "a%20b.md",
            "data:text/html,x",
            "ftp://localhost/x",
            "//localhost/x",
        ] {
            assert_eq!(input(name), path(name), "{name}");
        }
    }

    #[test]
    fn decoded_data_has_the_limit_of_a_file() {
        let content = |name: &str, limit| fetch(Path::new(name), &[], limit);
        for name in ["data:,abc", "data:,%61bc", "data:;base64,YWJj"] {
            assert_eq!(content(name, 3).unwrap(), b"abc", "{name}");
            let error = content(name, 2).unwrap_err();
            assert!(matches!(error, FetchError::TooLarge), "{name}: {error:?}");
        }
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let error = content(file, 2).unwrap_err();
        assert!(matches!(error, FetchError::TooLarge), "{error:?}");
    }
}
