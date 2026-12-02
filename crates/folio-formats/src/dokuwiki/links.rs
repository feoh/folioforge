//! DokuWiki link and media targets.
//!
//! Target parsing and URL normalisation are kept separate from the visible
//! label: a label is either the author's text or a default derived from the
//! *raw* target, never from the normalised URL.

/// The target of `[[target|label]]` after namespace/interwiki resolution, and
/// the label Pandoc uses when the author gives none.
pub(super) struct LinkTarget {
    pub(super) url: String,
    pub(super) default_label: String,
}

pub(super) fn link_target(raw: &str) -> LinkTarget {
    let path = raw.trim();
    match split_interwiki(path) {
        Some((wiki, page)) => LinkTarget {
            url: interwiki_url(wiki, page).unwrap_or_else(|| path.to_owned()),
            default_label: page.to_owned(),
        },
        None => LinkTarget {
            url: normalize_path(path),
            default_label: url_to_text(path),
        },
    }
}

/// `{{path?parameters|caption}}` resolved into its URL, alignment class and
/// attributes. Media targets never use interwiki shortcuts.
pub(super) struct MediaTarget {
    pub(super) url: String,
    pub(super) default_label: String,
    pub(super) link_only: bool,
    pub(super) classes: Vec<String>,
    pub(super) attributes: Vec<(String, String)>,
}

pub(super) fn media_target(raw: &str) -> MediaTarget {
    let stripped = raw.trim();
    let (path, query) = stripped
        .find('?')
        .map_or((stripped, ""), |index| stripped.split_at(index));
    let parameters: Vec<&str> = if query.is_empty() {
        Vec::new()
    } else {
        query[1..].split('&').collect()
    };
    let classes = match (raw.starts_with(' '), raw.ends_with(' ')) {
        (false, false) => Vec::new(),
        (false, true) => vec!["align-left".to_owned()],
        (true, false) => vec!["align-right".to_owned()],
        (true, true) => vec!["align-center".to_owned()],
    };
    let mut attributes = Vec::new();
    if let Some(size) = parameters
        .iter()
        .find(|parameter| is_size_parameter(parameter))
    {
        let (width, height) = size
            .split_once('x')
            .map_or((*size, None), |(w, h)| (w, Some(h)));
        attributes.push(("width".to_owned(), width.to_owned()));
        if let Some(height) = height {
            attributes.push(("height".to_owned(), height.to_owned()));
        }
    }
    if !query.is_empty() {
        attributes.push(("query".to_owned(), query.to_owned()));
    }
    MediaTarget {
        url: normalize_path(path),
        default_label: url_to_text(path),
        link_only: parameters.contains(&"linkonly"),
        classes,
        attributes,
    }
}

/// `WIDTH` or `WIDTHxHEIGHT`, both decimal digit runs.
fn is_size_parameter(parameter: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    match parameter.split_once('x') {
        Some((width, height)) => digits(width) && digits(height),
        None => digits(parameter),
    }
}

fn split_interwiki(path: &str) -> Option<(&str, &str)> {
    let end = path
        .find(|ch: char| !(ch.is_alphanumeric() || ch == '.'))
        .unwrap_or(path.len());
    path[end..]
        .strip_prefix('>')
        .map(|page| (&path[..end], page))
}

fn interwiki_url(wiki: &str, page: &str) -> Option<String> {
    let prefix = match wiki {
        "callto" => "callto://",
        "doku" => "https://www.dokuwiki.org/",
        "phpfn" => "https://secure.php.net/",
        "tel" => "tel:",
        "wp" => "https://en.wikipedia.org/wiki/",
        "wpde" => "https://de.wikipedia.org/wiki/",
        "wpes" => "https://es.wikipedia.org/wiki/",
        "wpfr" => "https://fr.wikipedia.org/wiki/",
        "wpjp" => "https://jp.wikipedia.org/wiki/",
        "wppl" => "https://pl.wikipedia.org/wiki/",
        _ => return None,
    };
    Some(format!("{prefix}{page}"))
}

/// A scheme-like prefix (`[A-Za-z0-9.+-]*`) followed by `://`.
fn is_external_link(path: &str) -> bool {
    path.trim_start_matches(|ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '.' | '+'))
        .starts_with("://")
}

fn url_to_text(path: &str) -> String {
    if is_external_link(path) {
        path.to_owned()
    } else {
        path.rsplit(':').next().unwrap_or(path).to_owned()
    }
}

/// Convert a DokuWiki page id (`ns:page`, `.:relative`, `..:up`) into a
/// slash-separated path; external URLs are kept verbatim.
fn normalize_path(path: &str) -> String {
    if is_external_link(path) {
        return path.to_owned();
    }
    let absolute = !path.starts_with('.') && path.contains(':');
    let dots_end = path.find(|ch| ch != '.').unwrap_or(path.len());
    let dotted = if dots_end > 0 && !path[dots_end..].starts_with(':') {
        format!("{}:{}", &path[..dots_end], &path[dots_end..])
    } else {
        path.to_owned()
    };
    let segments: Vec<&str> = dotted
        .split(':')
        .skip_while(|segment| *segment == ".")
        .collect();
    let joined = segments.join("/");
    if absolute && !joined.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_paths_match_reference_normalisation() {
        for (raw, url, label) in [
            ("ns:page", "/ns/page", "page"),
            (".:rel", "rel", "rel"),
            ("..:..:x", "../../x", "x"),
            (".x", "x", ".x"),
            ("..x", "../x", "..x"),
            (":", "/", ""),
            (".", "", "."),
            ("::a", "//a", "a"),
            ("a:.:b", "/a/./b", "b"),
            (" a b ", "a b", "a b"),
            ("ns:a#b:c", "/ns/a#b/c", "c"),
            ("mailto:a@b.c", "/mailto/a@b.c", "a@b.c"),
            ("HTTP://X.org", "HTTP://X.org", "HTTP://X.org"),
            ("wp>Foo", "https://en.wikipedia.org/wiki/Foo", "Foo"),
            ("unknown>ns:x", "unknown>ns:x", "ns:x"),
            ("x-y>ns:x", "/x-y>ns/x", "x"),
        ] {
            let target = link_target(raw);
            assert_eq!(
                (target.url.as_str(), target.default_label.as_str()),
                (url, label),
                "{raw}"
            );
        }
    }

    #[test]
    fn media_parameters_split_size_query_alignment_and_linkonly() {
        let media = media_target(" wiki:a.png?20&30x40 ");
        assert_eq!(media.url, "/wiki/a.png");
        assert_eq!(media.classes, ["align-center"]);
        assert_eq!(
            media.attributes,
            [
                ("width".to_owned(), "20".to_owned()),
                ("query".to_owned(), "?20&30x40".to_owned())
            ]
        );
        assert!(media_target("a.png?linkonly").link_only);
        assert_eq!(media_target("a.png?x50").attributes.len(), 1);
        assert_eq!(media_target("wp>Foo.png").url, "wp>Foo.png");
    }
}
