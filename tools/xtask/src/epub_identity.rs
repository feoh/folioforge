//! Masks what an EPUB package says about its own generation: the random
//! identifier, the time of conversion and the name of the converter.

use serde_json::Value;

const GENERATED_IDENTIFIER: &str = "urn:uuid:<generated>";
const GENERATED_TIMESTAMP: &str = "<generated timestamp>";
const GENERATOR: &str = "<generator>";

pub(super) fn mask(package: &mut Value) -> Result<(), String> {
    let members = package
        .as_object_mut()
        .ok_or("EPUB normalization requires package members")?;
    for (name, content) in members {
        if let Some(events) = content.as_array_mut() {
            mask_events(name, events);
        } else if name.ends_with(".xhtml")
            && let Some(hex) = content.get_mut("invalid_xml_hex")
        {
            mask_generator_bytes(hex);
        }
    }
    Ok(())
}

fn mask_events(name: &str, events: &mut [Value]) {
    let mut element = String::new();
    for event in events {
        match event[0].as_str() {
            Some("start") => {
                element = event[1].as_str().unwrap_or_default().to_owned();
                if element == "meta" {
                    mask_meta(name, event);
                }
                let modified = element == "meta"
                    && attribute(event, "property").and_then(|value| value.as_str())
                        == Some("dcterms:modified");
                if modified {
                    element = "dcterms:modified".into();
                }
            }
            Some("text") if name.ends_with(".opf") => {
                let text = event[1].as_str().unwrap_or_default();
                let mask = match element.as_str() {
                    "dc:identifier" if is_random_identifier(text) => GENERATED_IDENTIFIER,
                    "dc:date" | "dcterms:modified" if is_timestamp(text) => GENERATED_TIMESTAMP,
                    _ => continue,
                };
                event[1] = mask.into();
            }
            _ => element.clear(),
        }
    }
}

fn mask_meta(member: &str, event: &mut Value) {
    let mask = match attribute(event, "name").and_then(|name| name.as_str()) {
        Some("generator") if member.ends_with(".xhtml") => GENERATOR,
        Some("dtb:uid") if member.ends_with(".ncx") => GENERATED_IDENTIFIER,
        _ => return,
    };
    if let Some(content) = attribute(event, "content")
        && (mask == GENERATOR || content.as_str().is_some_and(is_random_identifier))
    {
        *content = mask.into();
    }
}

fn attribute<'a>(event: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    event[2]
        .as_array_mut()?
        .iter_mut()
        .find(|pair| pair[0] == name)
        .map(|pair| &mut pair[1])
}

fn is_random_identifier(text: &str) -> bool {
    text.strip_prefix("urn:uuid:").is_some_and(|uuid| {
        uuid.len() == 36
            && uuid.bytes().enumerate().all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            })
    })
}

/// Whether a date has a time; dates that documents give have none.
fn is_timestamp(text: &str) -> bool {
    text.len() == 20
        && text
            .bytes()
            .zip(b"0000-00-00T00:00:00Z")
            .all(|(byte, pattern)| match pattern {
                b'0' => byte.is_ascii_digit(),
                _ => byte == *pattern,
            })
}

/// Pages with raw HTML need not be XML, and are compared as bytes.
fn mask_generator_bytes(hex: &mut Value) {
    let encode = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let Some(source) = hex.as_str() else {
        return;
    };
    let start = encode("<meta name=\"generator\" content=\"");
    let Some((before, rest)) = source.split_once(&start) else {
        return;
    };
    let Some((_, after)) = rest.split_once(&encode("\" />")) else {
        return;
    };
    let masked = format!("{before}{start}{}{after}", encode(GENERATOR));
    *hex = masked.into();
}

#[cfg(test)]
mod tests {
    use super::mask;
    use serde_json::json;

    #[test]
    fn only_generated_values_are_masked() {
        let mut package = json!({
            "EPUB/content.opf": [
                ["start", "dc:identifier", [["id", "epub-id-1"]]],
                ["text", "urn:uuid:c2bb96c1-ed13-4f5b-bee3-2b3e0f474d02"],
                ["end", "dc:identifier"],
                ["start", "dc:identifier", []], ["text", "urn:uuid:mine"], ["end", "dc:identifier"],
                ["start", "dc:date", []], ["text", "2023-11-14T22:13:20Z"], ["end", "dc:date"],
                ["start", "dc:date", []], ["text", "2023-11-14"], ["end", "dc:date"],
                ["start", "meta", [["property", "dcterms:modified"]]],
                ["text", "2023-11-14T22:13:20Z"], ["end", "meta"],
                ["start", "meta", [["property", "role"]]], ["text", "aut"], ["end", "meta"]
            ],
            "EPUB/toc.ncx": [["start", "meta", [["content", "isbn"], ["name", "dtb:uid"]]]],
            "EPUB/nav.xhtml": [
                ["start", "meta", [["content", "pandoc"], ["name", "generator"]]],
                ["start", "meta", [["content", "x"], ["name", "author"]]]
            ]
        });
        mask(&mut package).unwrap();
        let opf = &package["EPUB/content.opf"];
        assert_eq!(opf[1][1], "urn:uuid:<generated>");
        assert_eq!(opf[4][1], "urn:uuid:mine");
        assert_eq!(opf[7][1], "<generated timestamp>");
        assert_eq!(opf[10][1], "2023-11-14");
        assert_eq!(opf[13][1], "<generated timestamp>");
        assert_eq!(opf[16][1], "aut");
        assert_eq!(package["EPUB/toc.ncx"][0][2][0][1], "isbn");
        assert_eq!(package["EPUB/nav.xhtml"][0][2][0][1], "<generator>");
        assert_eq!(package["EPUB/nav.xhtml"][1][2][0][1], "x");
    }

    #[test]
    fn pages_that_are_not_xml_keep_everything_else() {
        let hex = |text: &str| {
            text.bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        let page = |name: &str| {
            json!({"a.xhtml": {"invalid_xml_hex": hex(&format!(
                "<x><meta name=\"generator\" content=\"{name}\" /><hr>"
            ))}})
        };
        let (mut left, mut right) = (page("pandoc"), page("folioforge"));
        mask(&mut left).unwrap();
        mask(&mut right).unwrap();
        assert_eq!(left, right);
        assert!(
            left["a.xhtml"]["invalid_xml_hex"]
                .as_str()
                .unwrap()
                .ends_with(&hex("<hr>"))
        );
    }
}
