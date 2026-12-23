//! Unicode canonical composition (NFC) of Latin letters with the marks that
//! LaTeX accent commands produce.

/// Per mark, letters each followed by their composition with it, generated
/// from the Unicode Character Database.
#[rustfmt::skip]
const COMPOSITIONS: &[(char, &str)] = &[
    ('\u{300}', "AÀEÈIÌNǸOÒUÙWẀYỲaàeèiìnǹoòuùwẁyỳ¨῭ÂẦÊỀÔỒÜǛâầêềôồüǜĂẰăằĒḔēḕŌṐōṑƠỜơờƯỪưừ"),
    ('\u{301}', "AÁCĆEÉGǴIÍKḰLĹMḾNŃOÓPṔRŔSŚUÚWẂYÝZŹaácćeégǵiíkḱlĺmḿnńoópṕrŕsśuúwẃyýzź¨΅ÂẤÅǺÆǼÇḈÊẾÏḮÔỐÕṌØǾÜǗâấåǻæǽçḉêếïḯôốõṍøǿüǘĂẮăắĒḖēḗŌṒōṓŨṸũṹƠỚơớƯỨưứ"),
    ('\u{302}', "AÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶZẐaâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷzẑẠẬạậẸỆẹệỌỘọộ"),
    ('\u{303}', "AÃEẼIĨNÑOÕUŨVṼYỸaãeẽiĩnñoõuũvṽyỹÂẪÊỄÔỖâẫêễôỗĂẴăẵƠỠơỡƯỮưữ"),
    ('\u{304}', "AĀEĒGḠIĪOŌUŪYȲaāeēgḡiīoōuūyȳÄǞÆǢÕȬÖȪÜǕäǟæǣõȭöȫüǖǪǬǫǭȦǠȧǡȮȰȯȱḶḸḷḹṚṜṛṝ"),
    ('\u{306}', "AĂEĔGĞIĬOŎUŬaăeĕgğiĭoŏuŭȨḜȩḝẠẶạặ"),
    ('\u{307}', "AȦBḂCĊDḊEĖFḞGĠHḢIİMṀNṄOȮPṖRṘSṠTṪWẆXẊYẎZŻaȧbḃcċdḋeėfḟgġhḣmṁnṅoȯpṗrṙsṡtṫwẇxẋyẏzżŚṤśṥŠṦšṧſẛṢṨṣṩ"),
    ('\u{308}', "AÄEËHḦIÏOÖUÜWẄXẌYŸaäeëhḧiïoötẗuüwẅxẍyÿÕṎõṏŪṺūṻ"),
    ('\u{309}', "AẢEẺIỈOỎUỦYỶaảeẻiỉoỏuủyỷÂẨÊỂÔỔâẩêểôổĂẲăẳƠỞơởƯỬưử"),
    ('\u{30a}', "AÅUŮaåuůwẘyẙ"),
    ('\u{30b}', "OŐUŰoőuű"),
    ('\u{30c}', "AǍCČDĎEĚGǦHȞIǏKǨLĽNŇOǑRŘSŠTŤUǓZŽaǎcčdďeěgǧhȟiǐjǰkǩlľnňoǒrřsštťuǔzžÜǙüǚƷǮ"),
    ('\u{30f}', "AȀEȄIȈOȌRȐUȔaȁeȅiȉoȍrȑuȕ"),
    ('\u{311}', "AȂEȆIȊOȎRȒUȖaȃeȇiȋoȏrȓuȗ"),
    ('\u{323}', "AẠBḄDḌEẸHḤIỊKḲLḶMṂNṆOỌRṚSṢTṬUỤVṾWẈYỴZẒaạbḅdḍeẹhḥiịkḳlḷmṃnṇoọrṛsṣtṭuụvṿwẉyỵzẓƠỢơợƯỰưự"),
    ('\u{327}', "CÇDḐEȨGĢHḨKĶLĻNŅRŖSŞTŢcçdḑeȩgģhḩkķlļnņrŗsştţ"),
    ('\u{328}', "AĄEĘIĮOǪUŲaąeęiįoǫuų"),
    ('\u{331}', "BḆDḎKḴLḺNṈRṞTṮZẔbḇdḏhẖkḵlḻnṉrṟtṯzẕ"),
];

fn pairs(letters: &str) -> impl Iterator<Item = (char, char)> + '_ {
    letters
        .chars()
        .step_by(2)
        .zip(letters.chars().skip(1).step_by(2))
}

fn combining_class(mark: char) -> u8 {
    match mark {
        '\u{327}' | '\u{328}' => 202,
        '\u{323}' | '\u{331}' => 220,
        '\u{361}' => 234,
        '\u{300}'..='\u{314}' => 230,
        _ => 0,
    }
}

fn compose_pair(letter: char, mark: char) -> Option<char> {
    let (_, letters) = COMPOSITIONS.iter().find(|(known, _)| *known == mark)?;
    pairs(letters)
        .find(|(base, _)| *base == letter)
        .map(|(_, composed)| composed)
}

fn decompose(letter: char, marks: &mut Vec<char>) -> char {
    for (mark, letters) in COMPOSITIONS {
        if let Some((base, _)) = pairs(letters).find(|(_, composed)| *composed == letter) {
            let base = decompose(base, marks);
            marks.push(*mark);
            return base;
        }
    }
    letter
}

/// Put `mark` on the first letter of `text`.
pub(super) fn accented(text: &str, mark: char) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return mark.to_string();
    };
    let mut marks = Vec::new();
    let mut letter = decompose(first, &mut marks);
    let more = chars
        .as_str()
        .chars()
        .take_while(|ch| combining_class(*ch) > 0);
    let rest: String = chars.as_str().chars().skip(more.clone().count()).collect();
    marks.push(mark);
    marks.extend(more);
    marks.sort_by_key(|mark| combining_class(*mark));
    let mut kept = String::new();
    let mut blocking = 0;
    for mark in marks {
        let class = combining_class(mark);
        match compose_pair(letter, mark) {
            Some(composed) if class > blocking => letter = composed,
            _ => {
                blocking = class;
                kept.push(mark);
            }
        }
    }
    format!("{letter}{kept}{rest}")
}
