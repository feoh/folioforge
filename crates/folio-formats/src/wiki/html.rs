//! HTML attributes and text for wikis that embed HTML tags.

use folio_core::model::Attr;

/// Attribute names the reference copies unchanged, sorted for binary search.
/// Every other name gets a `data-` prefix. Recovered by giving the pinned
/// executable a span per candidate name.
#[rustfmt::skip]
const KNOWN_ATTRIBUTES: &[&str] = &[
    "abbr", "about", "accept", "accept-charset", "accesskey", "action", "allow", "allowfullscreen",
    "alt", "as", "async", "autocapitalize", "autocomplete", "autofocus", "autoplay", "charset",
    "checked", "cite", "class", "color", "cols", "colspan", "content", "contenteditable",
    "controls", "coords", "crossorigin", "data", "datatype", "datetime", "decoding", "default",
    "defer", "dir", "dirname", "disabled", "download", "draggable", "enctype", "enterkeyhint",
    "fetchpriority", "for", "form", "formaction", "formenctype", "formmethod", "formnovalidate",
    "formtarget", "headers", "height", "hidden", "high", "href", "hreflang", "http-equiv", "id",
    "imagesizes", "imagesrcset", "inputmode", "integrity", "is", "ismap", "itemid", "itemprop",
    "itemref", "itemscope", "itemtype", "kind", "lang", "list", "loading", "loop", "low",
    "manifest", "markdown", "max", "maxlength", "media", "method", "min", "minlength", "multiple", "muted",
    "name", "nomodule", "nonce", "novalidate", "onabort", "onafterprint", "onauxclick",
    "onbeforeprint", "onbeforeunload", "onblur", "oncancel", "oncanplay", "oncanplaythrough",
    "onchange", "onclick", "onclose", "oncontextmenu", "oncopy", "oncuechange", "oncut",
    "ondblclick", "ondrag", "ondragend", "ondragenter", "ondragexit", "ondragleave", "ondragover",
    "ondragstart", "ondrop", "ondurationchange", "onemptied", "onended", "onerror", "onfocus",
    "onhashchange", "oninput", "oninvalid", "onkeydown", "onkeypress", "onkeyup",
    "onlanguagechange", "onload", "onloadeddata", "onloadedmetadata", "onloadend", "onloadstart",
    "onmessage", "onmessageerror", "onmousedown", "onmouseenter", "onmouseleave", "onmousemove",
    "onmouseout", "onmouseover", "onmouseup", "onoffline", "ononline", "onpagehide", "onpageshow",
    "onpaste", "onpause", "onplay", "onplaying", "onpopstate", "onprogress", "onratechange",
    "onrejectionhandled", "onreset", "onresize", "onscroll", "onsecuritypolicyviolation",
    "onseeked", "onseeking", "onselect", "onstalled", "onstorage", "onsubmit", "onsuspend",
    "ontimeupdate", "ontoggle", "onunhandledrejection", "onunload", "onvolumechange", "onwaiting",
    "onwheel", "open", "optimum", "pattern", "ping", "placeholder", "playsinline", "poster",
    "prefix", "preload", "property", "readonly", "referrerpolicy", "rel", "required", "resource",
    "rev", "reversed", "role", "rows", "rowspan", "sandbox", "scope", "selected", "shape", "size",
    "sizes", "slot", "span", "spellcheck", "src", "srcdoc", "srclang", "srcset", "start", "step",
    "style", "tabindex", "target", "title", "translate", "type", "typemustmatch", "typeof",
    "usemap", "value", "vocab", "width", "wrap",
];

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(character),
        }
    }
    out
}

/// ` id="…" class="…" key="…"` for the non-empty parts of `attr`.
pub(crate) fn attributes(attr: &Attr) -> String {
    let mut out = String::new();
    if !attr.identifier.is_empty() {
        push(&mut out, "id", &attr.identifier);
    }
    if !attr.classes.is_empty() {
        push(&mut out, "class", &attr.classes.join(" "));
    }
    for (name, value) in &attr.key_values {
        let known = name.contains(':')
            || name.starts_with("data-")
            || name.starts_with("aria-")
            || KNOWN_ATTRIBUTES.binary_search(&name.as_str()).is_ok();
        if known {
            push(&mut out, &escape(name), value);
        } else {
            push(&mut out, &format!("data-{}", escape(name)), value);
        }
    }
    out
}

fn push(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    out.push_str(&escape(value));
    out.push('"');
}

/// Put `declaration` (such as `text-align: left;`) before the declarations of
/// an existing `style`, or add a `style` as the first key.
pub(crate) fn add_style(attr: &mut Attr, declaration: &str) {
    match attr.key_values.iter_mut().find(|(name, _)| name == "style") {
        Some((_, style)) => {
            let mut merged = declaration.to_owned();
            for item in style.split(';').filter(|item| !item.trim().is_empty()) {
                match item.split_once(':') {
                    Some((name, value)) => {
                        merged.push_str(&format!(" {}: {};", name.trim(), value.trim()));
                    }
                    None => merged.push_str(&format!(" {};", item.trim())),
                }
            }
            *style = merged;
        }
        None => attr
            .key_values
            .insert(0, ("style".to_owned(), declaration.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_names_are_prefixed_and_values_escaped() {
        assert!(KNOWN_ATTRIBUTES.is_sorted());
        let mut attr = Attr {
            identifier: "i\"".into(),
            classes: vec!["a".into(), "b".into()],
            key_values: vec![
                ("k".into(), "<".into()),
                ("aria-x".into(), "1".into()),
                ("style".into(), "color:red".into()),
            ],
        };
        add_style(&mut attr, "text-align: left;");
        assert_eq!(
            attributes(&attr),
            " id=\"i&quot;\" class=\"a b\" data-k=\"&lt;\" aria-x=\"1\" style=\"text-align: left; color: red;\""
        );
    }
}
