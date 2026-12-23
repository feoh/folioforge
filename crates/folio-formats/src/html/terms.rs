//! Headings that a page supplies in the language of the document.

/// The heading of an abstract, by primary language subtag.
const ABSTRACT: &[(&str, &str)] = &[
    ("ar", "ملخص"),
    ("bg", "Резюме"),
    ("ca", "Resum"),
    ("cs", "Abstrakt"),
    ("da", "Resumé"),
    ("de", "Zusammenfassung"),
    ("el", "Περίληψη"),
    ("eo", "Resumo"),
    ("es", "Resumen"),
    ("et", "Kokkuvõte"),
    ("eu", "Laburpena"),
    ("fa", "چکیده"),
    ("fi", "Tiivistelmä"),
    ("fr", "Résumé"),
    ("gl", "Resumo"),
    ("he", "תקציר"),
    ("hr", "Sažetak"),
    ("hu", "Kivonat"),
    ("is", "Útdráttur"),
    ("it", "Sommario"),
    ("ja", "概要"),
    ("ko", "요약"),
    ("lt", "Santrauka"),
    ("lv", "Anotācija"),
    ("nb", "Sammendrag"),
    ("nl", "Samenvatting"),
    ("nn", "Samandrag"),
    ("no", "Sammendrag"),
    ("pl", "Streszczenie"),
    ("pt", "Resumo"),
    ("ro", "Rezumat"),
    ("ru", "Аннотация"),
    ("sk", "Abstrakt"),
    ("sl", "Povzetek"),
    ("sr", "Сажетак"),
    ("sv", "Sammanfattning"),
    ("tr", "Özet"),
    ("uk", "Анотація"),
    ("vi", "Tóm tắt"),
    ("zh", "摘要"),
];

pub(crate) fn abstract_title(language: &str) -> &'static str {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    ABSTRACT
        .iter()
        .find(|(code, _)| code.eq_ignore_ascii_case(primary))
        .map_or("Abstract", |(_, title)| title)
}

#[cfg(test)]
mod tests {
    use super::abstract_title;

    #[test]
    fn regions_do_not_matter_and_unknown_languages_are_english() {
        assert_eq!(abstract_title("de-AT"), "Zusammenfassung");
        assert_eq!(abstract_title("FR"), "Résumé");
        assert_eq!(abstract_title("en-GB"), "Abstract");
        assert_eq!(abstract_title(""), "Abstract");
    }
}
