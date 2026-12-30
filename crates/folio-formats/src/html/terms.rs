//! Headings that a page supplies in the language of the document. The wording is
//! that of the captions in LaTeX's `babel` package; see `LICENSES.md`.

/// The heading of an abstract, by primary language subtag, and by script where
/// the script decides.
const ABSTRACT: &[(&str, &str)] = &[
    ("af", "Samevatting"),
    ("am", "አኅጽተሮ ጽሁፍ"),
    ("ar", "ملخص"),
    ("as", "মূলভাৱ"),
    ("ast", "Sumariu"),
    ("az", "Annotasiya"),
    ("be", "Анатацыя"),
    ("bg", "Абстракт"),
    ("bn", "সারসংক্ষেপ"),
    ("bo", "གནད་བསྡུས།"),
    ("br", "Dvierrañ"),
    ("bs", "Sažetak"),
    ("bua", "Тобшолол"),
    ("ca", "Resum"),
    ("ckb-Arab", "پوختە"),
    ("ckb-Latn", "Puxte"),
    ("cs", "Abstrakt"),
    ("cu", "Аннотация"),
    ("cy", "Crynodeb"),
    // Not the code of a language, but Pandoc has it, as it has `ua`.
    ("cz", "Abstrakt"),
    ("da", "Resumé"),
    ("de", "Zusammenfassung"),
    ("dsb", "Abstrakt"),
    ("el", "Περίληψη"),
    ("en", "Abstract"),
    ("eo", "Resumo"),
    ("es", "Resumen"),
    ("et", "Kokkuvõte"),
    ("eu", "Laburpena"),
    ("fa", "چکیده"),
    ("fi", "Tiivistelmä"),
    ("fil", "Abstrak"),
    ("fr", "Résumé"),
    ("fur", "Somari"),
    ("ga", "Achoimre"),
    ("gd", "Brìgh"),
    ("gl", "Resumo"),
    ("grc", "Περίληψις"),
    ("ha", "Taƙaitawa"),
    ("he", "תקציר"),
    ("hi", "सारांश"),
    ("hr", "Sažetak"),
    ("hsb", "Abstrakt"),
    ("hu", "Kivonat"),
    ("hy", "Սեղմագիր"),
    ("ia", "Summario"),
    ("id", "Ringkasan"),
    ("is", "Útdráttur"),
    ("it", "Sommario"),
    ("ja", "概要"),
    ("ka", "ანოტაცია"),
    ("km", "សង្ខេប"),
    ("kn", "ಸಾರಾಂಶ"),
    ("ko", "요약"),
    ("la", "Summarium"),
    ("lb", "Resümee"),
    ("lo", "ບົດຫຍໍ້ຄວາມ"),
    ("lt", "Santrauka"),
    ("lv", "Anotācija"),
    ("mk", "Апстракт"),
    ("ml", "സാരാംശം"),
    ("mn", "Удиртгал"),
    ("mr", "सारांश"),
    ("ms", "Abstrak"),
    ("nb", "Sammendrag"),
    ("nko", "ߓߊߕߐߡߐ߲"),
    ("nl", "Samenvatting"),
    ("nn", "Samandrag"),
    ("no", "Sammendrag"),
    ("oc", "Resumit"),
    ("or", "ସାରାଂଶ"),
    ("pa", "ਨਿਚੋੜ"),
    ("pl", "Streszczenie"),
    ("pms", "Somari"),
    ("pt", "Resumo"),
    ("rm", "Recapitulaziun"),
    ("ro", "Rezumat"),
    ("ru", "Аннотация"),
    ("se", "Čoahkkáigeassu"),
    ("si", "සංක්ෂෙපය"),
    ("sk", "Abstrakt"),
    ("sl", "Povzetek"),
    ("sq", "Përmbledhja"),
    ("sr", "Сажетак"),
    ("sr-Latn", "Sažetak"),
    ("sv", "Sammanfattning"),
    ("ta", "சாராம்சம்"),
    ("te", "సారాంశం"),
    ("th", "บทคัดย่อ"),
    ("tk", "Gysgaça manysy"),
    ("tr", "Özet"),
    ("ua", "Резюме"),
    ("ug", "ئابستراكت"),
    ("uk", "Анотація"),
    ("ur", "ملخّص"),
    ("vi", "Tóm tắt nội dung"),
    ("zh-Hans", "摘要"),
    ("zh-Hant", "摘要"),
];

/// The headings of a list of figures and a list of tables, by primary language
/// subtag.
const CAPTION_LISTS: &[(&str, &str, &str)] = &[
    ("da", "Figurer", "Tabeller"),
    ("de", "Abbildungsverzeichnis", "Tabellenverzeichnis"),
    ("es", "Índice de figuras", "Índice de cuadros"),
    ("fi", "Kuvat", "Taulukot"),
    ("fr", "Table des figures", "Liste des tableaux"),
    ("it", "Elenco delle figure", "Elenco delle tabelle"),
    ("ja", "図目次", "表目次"),
    ("nb", "Figurer", "Tabeller"),
    ("nl", "Lijst van figuren", "Lijst van tabellen"),
    ("nn", "Figurar", "Tabellar"),
    ("no", "Figurer", "Tabeller"),
    ("pl", "Spis rysunków", "Spis tablic"),
    ("pt", "Lista de Figuras", "Lista de Tabelas"),
    ("ru", "Список иллюстраций", "Список таблиц"),
    ("sv", "Figurer", "Tabeller"),
    ("uk", "Перелік ілюстрацій", "Перелік таблиць"),
];

/// The headings of a list of figures and a list of tables, in English where
/// the language is not known.
pub(crate) fn caption_list_titles(language: &str) -> (&'static str, &'static str) {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    CAPTION_LISTS
        .iter()
        .find(|(code, ..)| code.eq_ignore_ascii_case(primary))
        .map_or(
            ("List of Figures", "List of Tables"),
            |(_, figures, tables)| (figures, tables),
        )
}

/// What a figure and a table are called before their number, by primary
/// language subtag, or by script for Chinese.
const CAPTION_LABELS: &[(&str, &str, &str)] = &[
    ("ar", "شكل", "جدول"),
    ("bg", "Фигура", "Таблица"),
    ("ca", "Figura", "Taula"),
    ("cs", "Obrázek", "Tabulka"),
    ("da", "Figur", "Tabel"),
    ("de", "Abbildung", "Tabelle"),
    ("el", "Σχήμα", "Πίνακας"),
    ("en", "Figure", "Table"),
    ("eo", "Figuro", "Tabelo"),
    ("es", "Figura", "Cuadro"),
    ("et", "Joonis", "Tabel"),
    ("eu", "Irudia", "Taula"),
    ("fa", "شكل", "جدول"),
    ("fi", "Kuva", "Taulukko"),
    ("fr", "Figure", "Tableau"),
    ("gl", "Figura", "Cadro"),
    ("he", "איור", "טבלה"),
    ("hr", "Slika", "Tablica"),
    ("hu", "ábra", "táblázat"),
    ("is", "Mynd", "Tafla"),
    ("it", "Figura", "Tabella"),
    ("ja", "図", "表"),
    ("ko", "그림", "표"),
    ("lt", "pav.", "lentelė"),
    ("lv", "Att.", "Tabula"),
    ("nb", "Figur", "Tabell"),
    ("nl", "Figuur", "Tabel"),
    ("nn", "Figur", "Tabell"),
    ("no", "Figur", "Tabell"),
    ("pl", "Rysunek", "Tabela"),
    ("pt", "Figura", "Tabela"),
    ("ro", "Figura", "Tabela"),
    ("ru", "Рис.", "Таблица"),
    ("sk", "Obr.", "Tabuľka"),
    ("sl", "Slika", "Tabela"),
    ("sr", "Слика", "Табела"),
    ("sv", "Figur", "Tabell"),
    ("tr", "Şekil", "Tablo"),
    ("uk", "Рис.", "Табл."),
    ("vi", "Hình", "Bảng"),
    ("zh-Hans", "图", "表"),
    ("zh-Hant", "圖", "表"),
];

/// What figures and tables are called; nothing in a language without terms.
pub(crate) fn caption_labels(language: &str) -> (&'static str, &'static str) {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    CAPTION_LABELS
        .iter()
        .find(|(code, ..)| {
            code.eq_ignore_ascii_case(primary) || code.eq_ignore_ascii_case(language)
        })
        .map_or(("", ""), |(_, figure, table)| (figure, table))
}

/// Like the reference, leave the heading out in a language without a term, and
/// use English when the name is not that of a language.
pub(crate) fn abstract_title(language: &str) -> &'static str {
    let language = match language.split_once(char::is_whitespace) {
        Some((tag, _)) if !tag.is_empty() => tag,
        _ => language,
    };
    let primary = language
        .split(['-', '_'])
        .next()
        .filter(|primary| {
            (2..=8).contains(&primary.len())
                && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
        })
        .unwrap_or("en");
    let title_for = |tag: &str| {
        ABSTRACT
            .iter()
            .find(|(code, _)| code.eq_ignore_ascii_case(tag))
            .map(|(_, title)| *title)
    };
    let script = language
        .split(['-', '_'])
        .nth(1)
        .and_then(|script| title_for(&format!("{primary}-{script}")));
    script.or_else(|| title_for(primary)).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::abstract_title;

    #[test]
    fn regions_do_not_matter_and_unknown_languages_have_no_heading() {
        assert_eq!(abstract_title("de-AT"), "Zusammenfassung");
        assert_eq!(abstract_title("FR"), "Résumé");
        assert_eq!(abstract_title("en-GB"), "Abstract");
        assert_eq!(abstract_title(""), "Abstract");
        assert_eq!(abstract_title("af-ZA"), "Samevatting");
        assert_eq!(abstract_title("tlh"), "");
        assert_eq!(abstract_title("xx YY"), "");
        assert_eq!(abstract_title("mn"), "Удиртгал");
    }

    #[test]
    fn a_script_decides_where_it_changes_the_wording() {
        assert_eq!(abstract_title("sr-RS"), "Сажетак");
        assert_eq!(abstract_title("sr-Latn-RS"), "Sažetak");
        assert_eq!(abstract_title("zh-Hans-CN"), "摘要");
        assert_eq!(abstract_title("zh-CN"), "");
    }
}
