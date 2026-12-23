//! The 8-bit character sets that an RTF header can select.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Charset {
    #[default]
    Ansi,
    Mac,
    Pc,
    Pca,
}

impl Charset {
    /// The character for a `\'hh` escape. Bytes that the set leaves undefined
    /// keep their value as a code point.
    pub(super) fn decode(self, byte: u8) -> char {
        let Some(index) = byte.checked_sub(0x80) else {
            return char::from(byte);
        };
        let table = match self {
            Self::Ansi => WINDOWS_1252,
            Self::Mac => MACINTOSH,
            Self::Pc => CODE_PAGE_437,
            Self::Pca => CODE_PAGE_850,
        };
        table
            .chars()
            .nth(usize::from(index))
            .unwrap_or_else(|| char::from(byte))
    }
}

/// Only the part that differs from Latin-1.
const WINDOWS_1252: &str = "\
    €\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ\
";

/// The reference uses an early form of this set, which has Latin-1 fractions and
/// superscripts where Mac OS Roman has mathematical symbols.
const MACINTOSH: &str = "\
    ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü\
    Ý°¢£§×¶ß®©²´¨³ÆØ¹±¼½¥µ¶·¸¹¾ªº½æø\
    ¿¡¬ŁƒˋÆ«»¦\u{a0}ÀÃÕŒœ\u{ad}ÑÒÓłÕ÷×ÿŸÚ¤ÐðÞþ\
    ý·âãäÂÊÁËÈÍÎÏÌÓÔðÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ\
";

const CODE_PAGE_437: &str = "\
    ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒ\
    áíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐\
    └┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀\
    αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}\
";

const CODE_PAGE_850: &str = "\
    ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒ\
    áíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐\
    └┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀\
    ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}\
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_set_covers_its_upper_half() {
        assert_eq!(WINDOWS_1252.chars().count(), 32);
        for table in [MACINTOSH, CODE_PAGE_437, CODE_PAGE_850] {
            assert_eq!(table.chars().count(), 128);
        }
        assert_eq!(Charset::Ansi.decode(0x80), '\u{20ac}');
        assert_eq!(Charset::Ansi.decode(0xe9), '\u{e9}');
        assert_eq!(Charset::Mac.decode(0x8e), '\u{e9}');
        assert_eq!(Charset::Pc.decode(0x82), '\u{e9}');
        assert_eq!(Charset::Pca.decode(0x9b), '\u{f8}');
    }
}
