//! Pages that need no other files: images, stylesheets and scripts become
//! part of the page. Nothing is fetched from the network.

use crate::common::named_entity;
use base64::Engine as _;
use folio_core::model::{DiagnosticCode, Document};
use folio_core::resource::{ConversionContext, ResolvedResource};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Stylesheets that can be open at once through imports.
const MAX_STYLESHEET_DEPTH: usize = 32;
/// Charged for each file besides its size, so that empty files count too.
const FILE_COST: u64 = 1024;

/// Elements written as `<x />` when they have no content.
const MINIMIZED: &[&str] = &[
    "br", "col", "hr", "img", "link", "meta", "path", "rect", "use",
];

/// Attributes that name a file to embed, on any element.
const RESOURCE_ATTRIBUTES: &[&str] = &["src", "data-src", "poster", "data-background-image"];

/// Put the files that `page` refers to into it. Files that cannot be read and
/// stylesheets that import themselves stay references, with a warning. Media
/// of `document` is used under the names it has there.
pub fn embed_resources(
    page: &str,
    document: &Document,
    context: &mut ConversionContext,
) -> Result<String, String> {
    let budget = context.max_package_bytes();
    let mut embedder = Embedder {
        document,
        context,
        budget,
        open: Vec::new(),
        unavailable: BTreeSet::new(),
        known: BTreeSet::new(),
    };
    embedder.page(page)
}

struct Embedder<'a> {
    document: &'a Document,
    context: &'a mut ConversionContext,
    /// Bytes that may still be added to the page.
    budget: u64,
    /// Stylesheets being processed, outermost first.
    open: Vec<String>,
    /// Files that a warning has named.
    unavailable: BTreeSet<String>,
    /// Files that were looked for.
    known: BTreeSet<String>,
}

struct Resource {
    media_type: String,
    content: Vec<u8>,
}

impl Resource {
    fn is_stylesheet(&self) -> bool {
        self.media_type == "text/css"
    }

    fn data_uri(&self) -> String {
        if self.media_type.starts_with("text/") {
            let mut uri = format!("data:{};charset=utf-8,", self.media_type);
            for &byte in &self.content {
                if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                    uri.push(char::from(byte));
                } else {
                    let _ = write!(uri, "%{byte:02X}");
                }
            }
            return uri;
        }
        format!(
            "data:{};base64,{}",
            self.media_type,
            base64::engine::general_purpose::STANDARD.encode(&self.content)
        )
    }
}

fn is_data(url: &str) -> bool {
    url.get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
}

fn is_absolute(url: &str) -> bool {
    url.starts_with('/')
        || url
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
            && url[5..].starts_with('/')
}

fn contains_ignoring_case(text: &[u8], pattern: &[u8]) -> bool {
    text.windows(pattern.len())
        .any(|window| window.eq_ignore_ascii_case(pattern))
}

/// Whether `url` means something else in a file in `directory`.
fn depends_on(directory: &str, url: &str) -> bool {
    let scheme = url.split(['/', '?', '#']).next().unwrap_or_default();
    !directory.is_empty() && !url.starts_with('/') && !scheme.contains(':')
}

/// What Pandoc calls `url` when it is written in a file in `directory`.
fn named(directory: &str, url: &str) -> String {
    if depends_on(directory, url) {
        format!("{directory}/{url}")
    } else {
        url.to_owned()
    }
}

/// `url` as seen from the page when it is written in a file in `directory`.
fn from_directory(directory: &str, url: &str) -> String {
    if !depends_on(directory, url) {
        return url.to_owned();
    }
    let mut parts = directory.split('/').collect::<Vec<_>>();
    let mut rest = url;
    while let Some(tail) = rest
        .strip_prefix("../")
        .filter(|_| parts.last().is_some_and(|last| *last != ".."))
    {
        parts.pop();
        rest = tail;
    }
    parts.push(rest);
    parts.join("/")
}

impl Embedder<'_> {
    fn unavailable(&mut self, url: &str, cause: Option<&str>) {
        if self.unavailable.insert(url.to_owned()) {
            self.context.warn(
                DiagnosticCode::ResourceNotFound,
                format!("Could not fetch resource {url}"),
                cause.map(str::to_owned),
            );
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.budget = self
            .budget
            .checked_sub(bytes as u64 + FILE_COST)
            .ok_or("embedded resources exceed the size limit of a conversion")?;
        Ok(())
    }

    /// Read a file, or warn and return `None`. A stylesheet comes with its own
    /// files embedded. Messages call the file `name`.
    fn fetch(&mut self, url: &str, name: &str) -> Result<Option<Resource>, String> {
        // A page can ask for a part of a file.
        let file = name.split(['?', '#']).next().unwrap_or_default();
        if self.known.insert(file.to_owned()) {
            self.context.record_load(file);
        }
        let included = self
            .document
            .media_references
            .iter()
            .find(|reference| reference.logical_path == url)
            .and_then(|reference| self.document.media.get(&reference.digest));
        let resolved = if let Some(asset) = included {
            Some(asset.clone())
        } else if url.is_empty() || url.starts_with("//") {
            None
        } else {
            match self.context.resolve_page_reference(url) {
                Ok(ResolvedResource::Embedded { asset, .. }) => Some(asset),
                Ok(ResolvedResource::Remote(_)) => None,
                Err(error) if error.code.is_limit() => return Err(error.to_string()),
                // Pandoc stops only for a missing file with an absolute path.
                Err(error)
                    if error.code == DiagnosticCode::ResourceNotFound
                        && !self.context.is_sandboxed()
                        && is_absolute(url) =>
                {
                    return Err(format!("cannot embed {url}: there is no such file"));
                }
                Err(_) => None,
            }
        };
        let Some(asset) = resolved else {
            self.unavailable(file, None);
            return Ok(None);
        };
        let mut resource = Resource {
            media_type: asset
                .media_type
                .unwrap_or_else(|| "application/octet-stream".to_owned()),
            content: asset.bytes.to_vec(),
        };
        if resource.is_stylesheet() {
            let path = url.split(['?', '#']).next().unwrap_or_default();
            if self.open.iter().any(|open| open == path) {
                self.unavailable(file, Some("the stylesheet refers to itself"));
                return Ok(None);
            }
            if self.open.len() >= MAX_STYLESHEET_DEPTH {
                self.unavailable(file, Some("stylesheets are nested too deeply"));
                return Ok(None);
            }
            let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
            self.open.push(path.to_owned());
            let css = String::from_utf8_lossy(&resource.content).into_owned();
            let name = name.split(['?', '#']).next().unwrap_or_default();
            let named_directory = name
                .rsplit_once('/')
                .map_or(".", |(directory, _)| directory);
            resource.content = self
                .stylesheet(&css, (directory, named_directory))?
                .into_bytes();
            self.open.pop();
        }
        self.charge(resource.content.len())?;
        Ok(Some(resource))
    }

    /// Embed what a stylesheet refers to. The directory that it is written in
    /// comes with the name that messages have for it.
    fn stylesheet(&mut self, css: &str, directory: (&str, &str)) -> Result<String, String> {
        let mut output = String::with_capacity(css.len());
        let mut rest = css;
        // Without a later `*/`, no comment ends any more.
        let mut comments_end = true;
        // Likewise, no `url(` ends after the last parenthesis.
        let last_parenthesis = css.rfind(')').unwrap_or(0);
        while let Some(first) = rest.chars().next() {
            if comments_end && rest.starts_with("/*") {
                if let Some(end) = rest[2..].find("*/") {
                    rest = &rest[end + 4..];
                    continue;
                }
                comments_end = false;
            }
            if first.is_ascii_whitespace() {
                output.push(first);
                rest = rest.trim_ascii_start();
                continue;
            }
            let urls_end = css.len() - rest.len() < last_parenthesis;
            if let Some(tail) = rest.strip_prefix("@import")
                && (urls_end || !tail.trim_ascii_start().starts_with("url("))
                && let Some((url, after)) = import(tail)
                && !is_data(url)
            {
                let resource =
                    self.fetch(&from_directory(directory.0, url), &named(directory.1, url))?;
                if let Some(resource) = resource {
                    let imported = String::from_utf8_lossy(&resource.content);
                    let mut after_space = false;
                    output.extend(imported.chars().filter(|character| {
                        let is_space = character.is_ascii_whitespace();
                        let repeated = is_space && after_space;
                        after_space = is_space;
                        !repeated
                    }));
                } else {
                    output.push_str(&rest[..rest.len() - after.len()]);
                }
                rest = after;
                continue;
            }
            if urls_end
                && let Some(tail) = rest.strip_prefix("url(")
                && let Some((quote, url, after)) = url_argument(tail)
            {
                let embedded = if url.is_empty() || url.starts_with('#') || is_data(url) {
                    None
                } else {
                    self.fetch(&from_directory(directory.0, url), &named(directory.1, url))?
                };
                match embedded {
                    Some(resource) => {
                        let _ = write!(output, "url({})", resource.data_uri());
                    }
                    None => {
                        let _ = write!(output, "url({quote}{url}{quote})");
                    }
                }
                rest = after;
                continue;
            }
            output.push(first);
            rest = &rest[first.len_utf8()..];
        }
        Ok(output)
    }

    fn page(&mut self, page: &str) -> Result<String, String> {
        let mut output = String::with_capacity(page.len());
        let mut rest = page;
        while !rest.is_empty() {
            let Some(start) = rest.find('<') else {
                escape(&decode(rest), &mut output);
                break;
            };
            escape(&decode(&rest[..start]), &mut output);
            rest = &rest[start..];
            if let Some(length) = verbatim_markup(rest) {
                declaration(&rest[..length], &mut output);
                rest = &rest[length..];
            } else if let Some(text) = rest.strip_prefix("<![CDATA[") {
                let (text, after) = text.split_once("]]>").unwrap_or((text, ""));
                escape(text, &mut output);
                rest = after;
            } else if let Some((tag, after)) = Tag::parse(rest) {
                rest = self.element(tag, after, &mut output)?;
            } else {
                output.push_str("&lt;");
                rest = &rest[1..];
            }
        }
        Ok(output)
    }

    /// Write a start tag and, for scripts and styles, the text up to the end
    /// tag. Returns what follows.
    fn element<'a>(
        &mut self,
        mut tag: Tag<'a>,
        mut after: &'a str,
        output: &mut String,
    ) -> Result<&'a str, String> {
        let end_tag = format!("</{}>", tag.name);
        let is_empty = tag.closed || after.starts_with(&end_tag);
        let external = tag.attribute("data-external") == Some("1");
        match tag.name {
            "script" if !external => {
                if let Some(url) = tag.attribute("src").filter(|url| !is_data(url))
                    && let Some(script) = self.fetch(url, url)?
                {
                    if is_empty && !contains_ignoring_case(&script.content, b"</script") {
                        tag.attributes.retain(|(name, _)| *name == "type");
                        tag.closed = false;
                        tag.write(output);
                        output.push_str(&String::from_utf8_lossy(&script.content));
                        output.push_str(&end_tag);
                        return Ok(after.strip_prefix(&end_tag).unwrap_or(after));
                    }
                    tag.set("src", script.data_uri());
                }
            }
            "link" if !external => {
                if let Some(url) = tag.attribute("href").map(str::to_owned) {
                    if is_data(&url) {
                        tag.move_first("href", url);
                    } else if let Some(resource) = self.fetch(&url, &url)? {
                        let is_style =
                            resource.is_stylesheet() || tag.attribute("rel") == Some("stylesheet");
                        if is_style
                            && tag.attribute("media").is_none()
                            && !contains_ignoring_case(&resource.content, b"</")
                        {
                            output.push_str("<style type=\"text/css\">");
                            output.push_str(&String::from_utf8_lossy(&resource.content));
                            output.push_str("</style>");
                            return Ok(after);
                        }
                        tag.move_first("href", resource.data_uri());
                    }
                }
            }
            _ if !external => {
                let names = tag.attributes.iter().map(|(name, _)| *name);
                let names = names.filter(|name| RESOURCE_ATTRIBUTES.contains(name));
                for name in names.collect::<Vec<_>>() {
                    if let Some(url) = tag
                        .attribute(name)
                        .filter(|url| !is_data(url))
                        .map(str::to_owned)
                        && let Some(resource) = self.fetch(&url, &url)?
                    {
                        tag.set(name, resource.data_uri());
                    }
                }
            }
            _ => {}
        }
        if MINIMIZED.contains(&tag.name) && is_empty {
            tag.closed = true;
            after = after.strip_prefix(&end_tag).unwrap_or(after);
        }
        tag.write(output);
        let is_style = tag.name.eq_ignore_ascii_case("style");
        if tag.closed || !(is_style || tag.name.eq_ignore_ascii_case("script")) {
            return Ok(after);
        }
        let end = find_end_tag(after, tag.name).unwrap_or(after.len());
        if tag.name == "style" {
            output.push_str(&self.stylesheet(&after[..end], ("", ""))?);
        } else {
            output.push_str(&after[..end]);
        }
        Ok(&after[end..])
    }
}

/// The offset of the end tag of an element whose content is plain text.
fn find_end_tag(text: &str, name: &str) -> Option<usize> {
    text.match_indices("</").map(|(at, _)| at).find(|at| {
        text.as_bytes()[at + 2..]
            .get(..name.len())
            .is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
    })
}

/// The file named by an `@import` that applies everywhere, and what follows
/// its semicolon.
fn import(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_ascii_start();
    let (url, after) = if let Some(argument) = text.strip_prefix("url(") {
        let (_, url, after) = url_argument(argument)?;
        (url, after)
    } else {
        let quote = text.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        text[1..].split_once(quote)?
    };
    let after = after.trim_ascii_start().strip_prefix(';')?;
    Some((url, after))
}

/// The quotation mark, if any, and the text of `url(...)`, and what follows.
fn url_argument(text: &str) -> Option<(&str, &str, &str)> {
    let text = text.trim_ascii_start();
    if let Some(quote) = text.get(..1).filter(|mark| matches!(*mark, "\"" | "'")) {
        let (url, after) = text[1..].split_once(quote)?;
        let after = after.trim_ascii_start().strip_prefix(')')?;
        return Some((quote, url.trim_ascii(), after));
    }
    let (url, after) = text.split_once(')')?;
    Some(("", url.trim_ascii(), after))
}

/// The length of a comment, declaration, processing instruction or end tag at
/// the start of `text`, all of which stay as they are.
fn verbatim_markup(text: &str) -> Option<usize> {
    let end = |pattern: &str| {
        text.find(pattern)
            .map_or(text.len(), |at| at + pattern.len())
    };
    if text.starts_with("<!--") {
        return Some(end("-->"));
    }
    if text.starts_with("<?") {
        return Some(end("?>"));
    }
    if text.starts_with("<!") && !text.starts_with("<![CDATA[")
        || text.starts_with("</") && text[2..].starts_with(|c: char| c.is_ascii_alphabetic())
    {
        return Some(end(">"));
    }
    None
}

/// Write markup that has no content. A document type goes on one line, and an
/// XML declaration ends in ` ?>`.
fn declaration(markup: &str, output: &mut String) {
    let is_doctype = markup
        .get(..9)
        .is_some_and(|start| start.eq_ignore_ascii_case("<!doctype"));
    if is_doctype {
        let words = markup.split_ascii_whitespace().collect::<Vec<_>>();
        output.push_str(&words.join(" "));
    } else if let Some(start) = markup
        .strip_suffix("?>")
        .filter(|start| start.starts_with("<?xml "))
    {
        output.push_str(start.trim_ascii_end());
        output.push_str(" ?>");
    } else {
        output.push_str(markup);
    }
}

struct Tag<'a> {
    name: &'a str,
    attributes: Vec<(&'a str, String)>,
    /// Whether the tag ends with `/>`.
    closed: bool,
}

impl<'a> Tag<'a> {
    fn parse(text: &'a str) -> Option<(Self, &'a str)> {
        let text = text.strip_prefix('<')?;
        if !text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        let split = |text: &'a str, stops: &str| {
            let end = text
                .find(|c: char| c.is_ascii_whitespace() || stops.contains(c))
                .unwrap_or(text.len());
            text.split_at(end)
        };
        let (name, mut rest) = split(text, "/>");
        let mut tag = Tag {
            name,
            attributes: Vec::new(),
            closed: false,
        };
        loop {
            rest = rest.trim_ascii_start();
            if rest.is_empty() {
                return Some((tag, rest));
            }
            if let Some(after) = rest.strip_prefix('>') {
                return Some((tag, after));
            }
            if let Some(after) = rest.strip_prefix("/>") {
                tag.closed = true;
                return Some((tag, after));
            }
            if let Some(after) = rest.strip_prefix(['/', '=', '"', '\'']) {
                rest = after;
                continue;
            }
            let (name, after) = split(rest, "=/>");
            rest = after.trim_ascii_start();
            let mut value = "";
            if let Some(after) = rest.strip_prefix('=') {
                let after = after.trim_ascii_start();
                (value, rest) = match after.chars().next() {
                    Some(quote @ ('"' | '\'')) => {
                        after[1..].split_once(quote).unwrap_or((&after[1..], ""))
                    }
                    _ => split(after, ">"),
                };
            }
            tag.attributes.push((name, decode(value)));
        }
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value.as_str())
    }

    fn set(&mut self, name: &str, value: String) {
        if let Some(attribute) = self.attributes.iter_mut().find(|(known, _)| *known == name) {
            attribute.1 = value;
        }
    }

    fn move_first(&mut self, name: &'static str, value: String) {
        self.attributes.retain(|(known, _)| *known != name);
        self.attributes.insert(0, (name, value));
    }

    fn write(&self, output: &mut String) {
        output.push('<');
        output.push_str(self.name);
        for (name, value) in &self.attributes {
            output.push(' ');
            output.push_str(name);
            if !value.is_empty() {
                output.push_str("=\"");
                escape(value, output);
                output.push('"');
            }
        }
        if !self.closed {
            output.push('>');
        } else if MINIMIZED.contains(&self.name) {
            output.push_str(" />");
        } else {
            let _ = write!(output, "></{}>", self.name);
        }
    }
}

fn escape(text: &str, output: &mut String) {
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            character => output.push(character),
        }
    }
}

/// Replace character references. Ones that name no character stay as text.
fn decode(text: &str) -> String {
    /// No entity name is longer.
    const LONGEST: usize = 40;
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        rest = &rest[start..];
        let reference = rest
            .bytes()
            .take(LONGEST)
            .position(|byte| byte == b';')
            .and_then(|end| Some((character_reference(&rest[1..end])?, end)));
        if let Some((characters, end)) = reference {
            decoded.push_str(&characters);
            rest = &rest[end + 1..];
        } else {
            decoded.push('&');
            rest = &rest[1..];
        }
    }
    decoded + rest
}

fn character_reference(name: &str) -> Option<String> {
    let Some(number) = name.strip_prefix('#') else {
        return named_entity(name).map(str::to_owned);
    };
    let code = match number.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => number.parse(),
    };
    let character = char::from_u32(code.ok()?).unwrap_or(char::REPLACEMENT_CHARACTER);
    Some(character.to_string())
}

#[cfg(test)]
mod tests {
    use super::embed_resources;
    use folio_core::model::Document;
    use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
    use std::fs;
    use std::path::PathBuf;

    struct Files(PathBuf);

    impl Files {
        fn new(label: &str, files: &[(&str, &str)]) -> Self {
            let root = std::env::temp_dir()
                .join(format!("folioforge-embed-{}-{label}", std::process::id()));
            for (name, content) in files {
                let path = root.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            }
            Self(root)
        }

        fn embed(&self, page: &str) -> (Result<String, String>, usize) {
            let mut context = ConversionContext::new(ResourceOptions {
                input_base: self.0.clone(),
                allowed_roots: vec![self.0.clone()],
                search_paths: Vec::new(),
                quotas: ResourceQuotas {
                    max_total_bytes: 1024 * 1024,
                    ..ResourceQuotas::default()
                },
                source: None,
            })
            .unwrap();
            let page = embed_resources(page, &Document::empty(), &mut context);
            (page, context.take_warnings().len())
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stylesheets_and_scripts_become_elements() {
        let files = Files::new(
            "elements",
            &[
                ("s/a.css", "/* c */a{b:url( 'x.txt' )}\n@import \"b.css\";"),
                ("s/b.css", "i{}"),
                ("s/x.txt", "x y"),
                ("ok.js", "1 < 2"),
                ("bad.js", "'</script>'"),
            ],
        );
        let page = "<link rel=\"stylesheet\" href=\"s/a.css\" /><script src=\"ok.js\"></script>\
                    <script src=\"bad.js\"></script><img src=\"s/x.txt\" alt='\"'/>";
        let (page, warnings) = files.embed(page);
        assert_eq!(
            page.unwrap(),
            "<style type=\"text/css\">a{b:url(data:text/plain;charset=utf-8,x%20y)}\ni{}</style>\
             <script>1 < 2</script>\
             <script src=\"data:text/javascript;charset=utf-8,%27%3C%2Fscript%3E%27\"></script>\
             <img src=\"data:text/plain;charset=utf-8,x%20y\" alt=\"&quot;\" />"
        );
        assert_eq!(warnings, 0);
    }

    /// Pandoc 3.14 does not finish on any of these.
    #[test]
    fn stylesheets_that_refer_to_themselves_are_left_out() {
        let files = Files::new(
            "cycles",
            &[
                ("own.css", "@import \"own.css\"; a{}"),
                ("dot.css", "@import \"./x/../dot.css\"; a{}"),
                ("one.css", "@import url(two.css); a{}"),
                ("two.css", "@import url(one.css); b{}"),
                ("url.css", "a{b:url(url.css)}"),
            ],
        );
        for name in ["own", "dot", "one", "url"] {
            let (page, warnings) = files.embed(&format!("<link href=\"{name}.css\">"));
            let page = page.unwrap();
            assert!(page.starts_with("<style type=\"text/css\">"), "{page}");
            assert!(page.len() < 4096, "{name}: {}", page.len());
            assert!(warnings >= 1, "{name}");
        }
    }

    #[test]
    fn repeated_imports_stop_at_the_size_limit() {
        let mut names = Vec::new();
        for level in 0..30 {
            let next = level + 1;
            names.push((
                format!("{level}.css"),
                format!("@import \"{next}.css\"; @import \"{next}.css\";"),
            ));
        }
        names.push(("30.css".into(), String::new()));
        let files = names
            .iter()
            .map(|(name, css)| (name.as_str(), css.as_str()))
            .collect::<Vec<_>>();
        let files = Files::new("repeated", &files);
        let (page, _) = files.embed("<link href=\"0.css\">");
        assert!(page.unwrap_err().contains("size limit"));
    }

    #[test]
    fn unreadable_files_and_broken_markup_stay() {
        let files = Files::new("broken", &[("a.txt", "a")]);
        for page in [
            "<img src=\"http://example.com/a.png\">",
            "<img src=\"../outside.txt\">",
            "<style>a{b:url(\"none.png\")}</style>",
        ] {
            let (output, warnings) = files.embed(page);
            assert_eq!(output.unwrap(), page);
            assert_eq!(warnings, 1, "{page}");
        }
        for (page, expected) in [
            ("a < b &bogus; &amp;", "a &lt; b &amp;bogus; &amp;"),
            ("<img src='", "<img src>"),
            ("<style>a", "<style>a"),
            ("<!-- <img src=\"a.txt\">", "<!-- <img src=\"a.txt\">"),
            ("<", "&lt;"),
        ] {
            assert_eq!(files.embed(page).0.unwrap(), expected, "{page}");
        }
    }

    #[test]
    fn urls_left_open_stay_as_they_are() {
        let files = Files::new("open-urls", &[("a.css", "b{}")]);
        for css in ["url(", "@import url("] {
            let page = format!("<style>c{{background:url( x )}}{}</style>", css.repeat(3));
            let (output, _) = files.embed(&page);
            assert!(output.unwrap().contains(&css.repeat(3)), "{css}");
        }
    }
}
