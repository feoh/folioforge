//! Commands that TeX text inside a formula may use. Pandoc knows fewer of them
//! here than in the LaTeX reader; a formula with any other stays as TeX.

/// Letters and marks with a command of their own.
const LETTERS: [(&str, &str); 16] = [
    ("AA", "Å"),
    ("AE", "Æ"),
    ("L", "Ł"),
    ("O", "Ø"),
    ("OE", "Œ"),
    ("aa", "å"),
    ("ae", "æ"),
    ("l", "ł"),
    ("ldots", "…"),
    ("o", "ø"),
    ("oe", "œ"),
    ("quad", "\u{2000}"),
    ("ss", "ß"),
    ("textasciicircum", "^"),
    ("textasciitilde", "~"),
    ("textbackslash", "\\"),
];

/// Each accent with pairs of a letter and its accented form. An accent has no
/// effect on other letters.
const ACCENTS: [(&str, &str); 10] = [
    ("`", "aàeèiìoòuùAÀEÈIÌOÒUÙ"),
    ("'", "aácćeéiílĺnńoórŕsśuúyýzźAÁCĆEÉIÍLĹNŃOÓRŔSŚUÚYÝZŹ"),
    ("^", "aâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷAÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶ"),
    ("~", "aãiĩnñoõuũAÃIĨNÑOÕUŨ"),
    ("\"", "aäeëiïoöuüyÿAÄEËIÏOÖUÜ"),
    ("=", "aāeēiīoōuūAĀEĒIĪOŌUŪ"),
    (".", "cċeėgġzżCĊEĖGĠIİZŻ"),
    ("u", "aăeĕgğiĭoŏuŭAĂEĔGĞIĬOŎUŬ"),
    (
        "v",
        "aǎcčdďeěgǧhȟiǐjǰkǩlľnňoǒrřsštťuǔzžAǍCČDĎEĚGǦHȞIǏKǨLĽNŇOǑRŘSŠTŤUǓZŽ",
    ),
    ("c", "cçeȩhḩsştţCÇEȨHḨSŞTŢ"),
];

pub(super) fn letter(name: &str) -> Option<&'static str> {
    let found = LETTERS.iter().find(|(command, _)| *command == name)?;
    Some(found.1)
}

/// Whether a command goes on after `start`.
pub(super) fn has_longer_name(start: &str) -> bool {
    !start.is_empty()
        && LETTERS
            .iter()
            .any(|(command, _)| command.len() > start.len() && command.starts_with(start))
}

pub(super) fn is_accent(name: &str) -> bool {
    ACCENTS.iter().any(|(accent, _)| *accent == name)
}

/// The base letter with the accent `name`.
pub(super) fn accented(name: &str, base: char) -> String {
    // The only one without a character of its own.
    if name == "c" && matches!(base, 'o' | 'O') {
        return format!("{base}\u{327}");
    }
    let pairs = ACCENTS
        .iter()
        .find(|(accent, _)| *accent == name)
        .map_or("", |(_, pairs)| pairs);
    let mut characters = pairs.chars();
    while let (Some(plain), Some(marked)) = (characters.next(), characters.next()) {
        if plain == base {
            return marked.to_string();
        }
    }
    base.to_string()
}
