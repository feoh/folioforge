//! `--ascii`: characters outside ASCII as escapes of the output format.

use crate::common::entities::NAMED_ENTITIES;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Writers of formats in which `&#x...;` can stand for any character.
pub fn has_character_references(writer: &str) -> bool {
    matches!(
        writer,
        "docbook"
            | "docbook4"
            | "docbook5"
            | "dzslides"
            | "html"
            | "html4"
            | "html5"
            | "icml"
            | "jats"
            | "jats_archiving"
            | "jats_articleauthoring"
            | "jats_publishing"
            | "opml"
            | "revealjs"
            | "s5"
            | "slideous"
            | "slidy"
    )
}

fn replace(text: &str, mut escape: impl FnMut(char, &mut String)) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii() {
            output.push(character);
        } else {
            escape(character, &mut output);
        }
    }
    output
}

/// Characters outside ASCII as hexadecimal references.
pub fn character_references(text: &str) -> String {
    replace(text, |character, output| {
        output.push_str(&format!("&#x{:X};", u32::from(character)));
    })
}

/// Characters outside ASCII as HTML entities, or decimal references if they
/// have no name. The shortest name counts.
pub(crate) fn entity_references(text: &str) -> String {
    static NAMES: OnceLock<HashMap<char, &str>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut entities = NAMED_ENTITIES
            .iter()
            .filter_map(|(name, text)| {
                let mut characters = text.chars();
                let character = characters.next()?;
                characters.next().is_none().then_some((character, *name))
            })
            .collect::<Vec<_>>();
        entities.sort_by_key(|(_, name)| Reverse((name.len(), name.to_lowercase(), *name)));
        entities.into_iter().collect()
    });
    replace(text, |character, output| {
        output.push_str(&match names.get(&character) {
            Some(name) => format!("&{name};"),
            None => format!("&#{};", u32::from(character)),
        });
    })
}

#[cfg(test)]
mod tests {
    use super::{character_references, entity_references};

    #[test]
    fn every_character_outside_ascii_is_escaped() {
        assert_eq!(character_references("a\u{e9}\u{1f600}"), "a&#xE9;&#x1F600;");
        assert_eq!(
            entity_references("\u{e9} \u{a9} \u{c5} \u{bd} \u{226b} \u{6f22}"),
            "&eacute; &COPY; &angst; &half; &gg; &#28450;"
        );
    }
}
