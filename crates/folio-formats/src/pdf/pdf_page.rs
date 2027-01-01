//! Write one page of a PDF image anew for the engines that include it. A PDF
//! image is untrusted input to them: it can hold scripts, actions and other
//! files, name files and pages outside of it, unpack to any size and refer to
//! its own parts without end. The engine gets a file with a single page and
//! what that page draws with. Every dictionary in it is composed of the keys
//! listed below, and every name, number and string is written anew. Only the
//! data of streams are copied, because no engine follows anything in them.

use flate2::bufread::ZlibDecoder;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::ops::Range;
use std::rc::Rc;

/// Arrays and dictionaries that stand in each other.
const MAX_NESTING: usize = 64;
/// Objects that hold or name each other, from the page on. Some engines follow
/// them in the same order with a function that calls itself.
const MAX_DEPTH: usize = 300;
/// Most intermediate nodes from the root of the page tree to a page.
const MAX_TREE_DEPTH: usize = 64;
/// The memory that one parsed object needs, which counts like as many bytes.
const OBJECT_COST: usize = 32;
/// The size that TeX can handle is 16,383.99 of its points, which are smaller.
const MAX_SIDE: f64 = 16_300.0;
/// The most that a length of each side can be for the page to be seen.
const MIN_SIDE: f64 = 0.001;
/// The longest name in the specification of PDF.
const MAX_NAME: usize = 127;
const MAX_STRING: usize = 32_767;
const MAX_NUMBER: usize = 32;

/// Keys whose values draw something. Nothing here names a file, an address, an
/// action, a script, an annotation, another page or an attached file.
const KEYS: &[&str] = &[
    // Any dictionary.
    "Type",
    "Subtype",
    "Name",
    // Forms, groups and images.
    "FormType",
    "BBox",
    "Matrix",
    "Resources",
    "Group",
    "S",
    "CS",
    "I",
    "K",
    "Width",
    "Height",
    "ColorSpace",
    "BitsPerComponent",
    "Intent",
    "ImageMask",
    "Mask",
    "Decode",
    "Interpolate",
    "SMask",
    "SMaskInData",
    "Matte",
    // Graphics states.
    "LW",
    "LC",
    "LJ",
    "ML",
    "D",
    "RI",
    "OP",
    "op",
    "OPM",
    "Font",
    "BG",
    "BG2",
    "UCR",
    "UCR2",
    "TR",
    "TR2",
    "FL",
    "SM",
    "SA",
    "BM",
    "CA",
    "ca",
    "AIS",
    "TK",
    "G",
    "BC",
    // Patterns and shadings.
    "PatternType",
    "PaintType",
    "TilingType",
    "XStep",
    "YStep",
    "Shading",
    "ExtGState",
    "ShadingType",
    "Background",
    "AntiAlias",
    "Coords",
    "Domain",
    "Function",
    "Extend",
    "BitsPerCoordinate",
    "BitsPerFlag",
    "VerticesPerRow",
    // Functions and color spaces.
    "FunctionType",
    "Range",
    "Size",
    "BitsPerSample",
    "Order",
    "Encode",
    "C0",
    "C1",
    "N",
    "Functions",
    "Bounds",
    "Alternate",
    "WhitePoint",
    "BlackPoint",
    "Gamma",
    "Colorants",
    "Process",
    "Components",
    // Fonts.
    "BaseFont",
    "FirstChar",
    "LastChar",
    "Widths",
    "FontDescriptor",
    "Encoding",
    "BaseEncoding",
    "Differences",
    "ToUnicode",
    "DescendantFonts",
    "CIDSystemInfo",
    "Registry",
    "Ordering",
    "Supplement",
    "DW",
    "W",
    "DW2",
    "W2",
    "CIDToGIDMap",
    "FontBBox",
    "FontMatrix",
    "CharProcs",
    "FontName",
    "FontFamily",
    "FontStretch",
    "FontWeight",
    "Flags",
    "ItalicAngle",
    "Ascent",
    "Descent",
    "Leading",
    "CapHeight",
    "XHeight",
    "StemV",
    "StemH",
    "AvgWidth",
    "MaxWidth",
    "MissingWidth",
    "CharSet",
    "FontFile",
    "FontFile2",
    "FontFile3",
    "CIDSet",
    "Length1",
    "Length2",
    "Length3",
    "CMapName",
    "WMode",
    "UseCMap",
    // Layers and marked parts.
    "OC",
    "OCGs",
    "P",
    "VE",
    "ActualText",
    // How a stream is packed.
    "Filter",
    "DecodeParms",
    "Predictor",
    "Colors",
    "Columns",
    "EarlyChange",
    "EndOfLine",
    "EncodedByteAlign",
    "Rows",
    "EndOfBlock",
    "BlackIs1",
    "DamagedRowsBeforeError",
    "ColorTransform",
    "JBIG2Globals",
];
/// Parts of resources, in which the page chooses the names.
const RESOURCES: &[&str] = &[
    "Font",
    "XObject",
    "ExtGState",
    "ColorSpace",
    "Pattern",
    "Shading",
    "Properties",
];
const FILTERS: &[&str] = &[
    "ASCIIHexDecode",
    "ASCII85Decode",
    "LZWDecode",
    "FlateDecode",
    "RunLengthDecode",
    "CCITTFaxDecode",
    "JBIG2Decode",
    "DCTDecode",
    "JPXDecode",
];

/// What is wrong with a file, as the end of a sentence about it.
type Problem = String;

fn damaged(what: &str) -> Problem {
    format!("its {what} cannot be read")
}

#[derive(Clone, Debug, PartialEq)]
enum Object {
    Null,
    Bool(bool),
    Number(String),
    Name(Vec<u8>),
    String(Vec<u8>),
    Array(Vec<Object>),
    Dictionary(Dictionary),
    Reference(u32),
}

type Dictionary = Vec<(Vec<u8>, Object)>;

fn get<'a>(dictionary: &'a Dictionary, key: &str) -> Option<&'a Object> {
    let (_, value) = dictionary.iter().find(|(name, _)| name == key.as_bytes())?;
    (*value != Object::Null).then_some(value)
}

impl Object {
    fn number(&self) -> Option<f64> {
        match self {
            Self::Number(text) => text.parse().ok(),
            _ => None,
        }
    }

    fn integer(&self) -> Option<usize> {
        match self {
            Self::Number(text) => text.parse().ok(),
            _ => None,
        }
    }

    fn is_name(&self, wanted: &str) -> bool {
        matches!(self, Self::Name(name) if name == wanted.as_bytes())
    }
}

/// The bytes that may still be read, unpacked and written.
struct Work(u64);

impl Work {
    fn charge(&mut self, amount: usize) -> Result<(), Problem> {
        match self.0.checked_sub(amount as u64) {
            Some(left) => {
                self.0 = left;
                Ok(())
            }
            None => Err("it takes too much work to read or unpack".to_owned()),
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// Whether a word ends before this byte.
fn is_end(next: Option<&u8>) -> bool {
    next.is_none_or(|byte| is_space(*byte) || is_delimiter(*byte))
}

fn hex_digit(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8], at: usize) -> Self {
        let at = at.min(bytes.len());
        Self { bytes, at }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while let Some(byte) = self.peek() {
            if byte == b'%' {
                while self
                    .peek()
                    .is_some_and(|byte| !matches!(byte, b'\r' | b'\n'))
                {
                    self.at += 1;
                }
            } else if is_space(byte) {
                self.at += 1;
            } else {
                return;
            }
        }
    }

    fn take(&mut self, text: &[u8]) -> bool {
        let is_next = self.bytes[self.at..].starts_with(text);
        if is_next {
            self.at += text.len();
        }
        is_next
    }

    /// The characters up to the next space or delimiter.
    fn word(&mut self) -> &'a [u8] {
        let rest = &self.bytes[self.at..];
        let length = rest
            .iter()
            .take_while(|byte| !is_space(**byte) && !is_delimiter(**byte))
            .count();
        self.at += length;
        &rest[..length]
    }

    fn keyword(&mut self, keyword: &str) -> bool {
        self.skip_space();
        let rest = &self.bytes[self.at..];
        let is_next = rest.starts_with(keyword.as_bytes()) && is_end(rest.get(keyword.len()));
        if is_next {
            self.at += keyword.len();
        }
        is_next
    }

    fn whole_number<T: std::str::FromStr>(&mut self) -> Option<T> {
        self.skip_space();
        let rest = &self.bytes[self.at..];
        // The largest number of 64 bits has 20 digits.
        let digits = rest
            .iter()
            .take(21)
            .take_while(|byte| byte.is_ascii_digit());
        let length = digits.count();
        if !is_end(rest.get(length)) {
            return None;
        }
        let number = std::str::from_utf8(&rest[..length]).ok()?.parse().ok()?;
        self.at += length;
        Some(number)
    }

    /// The object here. Counts what it read.
    fn object(&mut self, work: &mut Work) -> Result<Object, Problem> {
        let start = self.at;
        let object = self.nested_object(work, 0)?;
        work.charge(self.at - start)?;
        Ok(object)
    }

    fn nested_object(&mut self, work: &mut Work, depth: usize) -> Result<Object, Problem> {
        work.charge(OBJECT_COST)?;
        if depth > MAX_NESTING {
            return Err(format!(
                "its objects are nested more than {MAX_NESTING} deep"
            ));
        }
        self.skip_space();
        let first = self.peek().ok_or_else(|| damaged("end"))?;
        Ok(match first {
            b'/' => Object::Name(self.name()?),
            b'(' => Object::String(self.literal_string()?),
            b'<' if self.take(b"<<") => {
                let mut entries = Dictionary::new();
                loop {
                    self.skip_space();
                    if self.take(b">>") {
                        break Object::Dictionary(entries);
                    }
                    if self.peek() != Some(b'/') {
                        return Err(damaged("dictionary"));
                    }
                    let key = self.name()?;
                    entries.push((key, self.nested_object(work, depth + 1)?));
                }
            }
            b'<' => Object::String(self.hex_string()?),
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_space();
                    if self.take(b"]") {
                        break Object::Array(items);
                    }
                    items.push(self.nested_object(work, depth + 1)?);
                }
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                if let Some(number) = self.reference() {
                    Object::Reference(number)
                } else {
                    Object::Number(number(self.word())?)
                }
            }
            _ => match self.word() {
                b"true" => Object::Bool(true),
                b"false" => Object::Bool(false),
                b"null" => Object::Null,
                _ => return Err(damaged("syntax")),
            },
        })
    }

    fn reference(&mut self) -> Option<u32> {
        let start = self.at;
        let number = self.whole_number::<u32>();
        let is_reference =
            number.is_some() && self.whole_number::<u32>().is_some() && self.keyword("R");
        if !is_reference {
            self.at = start;
        }
        number.filter(|_| is_reference)
    }

    fn name(&mut self) -> Result<Vec<u8>, Problem> {
        self.at += 1;
        let word = self.word();
        let mut name = Vec::new();
        let mut at = 0;
        while let Some(&byte) = word.get(at) {
            let code = (byte == b'#')
                .then(|| Some(hex_digit(*word.get(at + 1)?)? << 4 | hex_digit(*word.get(at + 2)?)?))
                .flatten();
            name.push(code.unwrap_or(byte));
            at += if code.is_some() { 3 } else { 1 };
        }
        if name.len() > MAX_NAME || name.contains(&0) {
            return Err(damaged("names"));
        }
        Ok(name)
    }

    fn literal_string(&mut self) -> Result<Vec<u8>, Problem> {
        let mut next = || {
            self.at += 1;
            self.bytes
                .get(self.at)
                .copied()
                .ok_or_else(|| damaged("strings"))
        };
        let mut text = Vec::new();
        let mut open = 1;
        let mut byte = next()?;
        loop {
            match byte {
                b'(' => open += 1,
                b')' => {
                    open -= 1;
                    if open == 0 {
                        break;
                    }
                }
                b'\\' => {
                    byte = next()?;
                    if matches!(byte, b'0'..=b'7') {
                        let mut code = 0u32;
                        for _ in 0..3 {
                            if !matches!(byte, b'0'..=b'7') {
                                break;
                            }
                            code = code * 8 + u32::from(byte - b'0');
                            byte = next()?;
                        }
                        text.push(code as u8);
                        continue;
                    }
                    let escaped = match byte {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'b' => 8,
                        b'f' => 12,
                        b'\n' => {
                            byte = next()?;
                            continue;
                        }
                        b'\r' => {
                            byte = next()?;
                            if byte == b'\n' {
                                byte = next()?;
                            }
                            continue;
                        }
                        other => other,
                    };
                    text.push(escaped);
                    byte = next()?;
                    continue;
                }
                _ => {}
            }
            text.push(byte);
            byte = next()?;
        }
        self.at += 1;
        checked_string(text)
    }

    fn hex_string(&mut self) -> Result<Vec<u8>, Problem> {
        self.at += 1;
        let mut text = Vec::new();
        let mut high = None;
        loop {
            let byte = self.peek().ok_or_else(|| damaged("strings"))?;
            self.at += 1;
            if byte == b'>' {
                break;
            }
            if is_space(byte) {
                continue;
            }
            let digit = hex_digit(byte).ok_or_else(|| damaged("strings"))?;
            match high.take() {
                None => high = Some(digit),
                Some(high) => text.push(high << 4 | digit),
            }
        }
        text.extend(high.map(|high| high << 4));
        checked_string(text)
    }
}

fn checked_string(text: Vec<u8>) -> Result<Vec<u8>, Problem> {
    if text.len() > MAX_STRING {
        return Err(format!("it has a string of more than {MAX_STRING} bytes"));
    }
    Ok(text)
}

/// A number as text that every program reads alike.
fn number(word: &[u8]) -> Result<String, Problem> {
    let text = std::str::from_utf8(word).map_err(|_| damaged("numbers"))?;
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let is_plain = |digits: &str| digits.bytes().all(|byte| byte.is_ascii_digit());
    if !is_plain(whole) || !is_plain(fraction) || whole.len() + fraction.len() == 0 {
        return Err(damaged("numbers"));
    }
    let whole = whole.trim_start_matches('0');
    if whole.len() > MAX_NUMBER {
        return Err(damaged("numbers"));
    }
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = &fraction[..fraction.len().min(MAX_NUMBER)];
    let fraction = fraction.trim_end_matches('0');
    Ok(if fraction.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{fraction}")
    })
}

#[derive(Clone, Copy, Debug)]
enum Place {
    /// At this byte of the file.
    At(usize),
    /// In this object stream, as the object with this index.
    In(u32, usize),
    Nowhere,
}

/// The objects of an object stream: where each starts in the unpacked data.
struct ObjectStream {
    bytes: Vec<u8>,
    starts: Vec<(u32, usize)>,
}

/// An object of the file, with its data if it is a stream.
struct Found {
    object: Object,
    data: Option<Range<usize>>,
}

struct Source<'a> {
    bytes: &'a [u8],
    places: HashMap<u32, Place>,
    object_streams: HashMap<u32, Rc<ObjectStream>>,
    work: Work,
}

impl<'a> Source<'a> {
    fn open(bytes: &'a [u8], work: Work) -> Result<(Self, Dictionary), Problem> {
        let mut source = Self {
            bytes,
            places: HashMap::new(),
            object_streams: HashMap::new(),
            work,
        };
        let trailer = source.read_tables()?;
        if get(&trailer, "Encrypt").is_some() {
            return Err("it is encrypted".to_owned());
        }
        Ok((source, trailer))
    }

    /// Read where each object stands, the newest table first. The trailer of
    /// the newest one counts.
    fn read_tables(&mut self) -> Result<Dictionary, Problem> {
        const START: &[u8] = b"startxref";
        let problem = || damaged("cross-reference table");
        let tail = self.bytes.len().saturating_sub(2048);
        let start = self.bytes[tail..]
            .windows(START.len())
            .rposition(|window| window == START)
            .ok_or_else(problem)?;
        let mut parser = Parser::new(self.bytes, tail + start + START.len());
        let mut open = vec![parser.whole_number::<usize>().ok_or_else(problem)?];
        let mut read = HashSet::new();
        let mut newest = None;
        while let Some(at) = open.pop() {
            if !read.insert(at) {
                continue;
            }
            let trailer = self.read_table(at)?;
            // What the second of these adds to a table goes before older ones.
            for key in ["Prev", "XRefStm"] {
                if let Some(at) = get(&trailer, key) {
                    open.push(at.integer().ok_or_else(problem)?);
                }
            }
            newest.get_or_insert(trailer);
        }
        newest.ok_or_else(problem)
    }

    fn read_table(&mut self, at: usize) -> Result<Dictionary, Problem> {
        let problem = || damaged("cross-reference table");
        let mut parser = Parser::new(self.bytes, at);
        if !parser.keyword("xref") {
            return self.read_table_stream(at);
        }
        loop {
            if parser.keyword("trailer") {
                break;
            }
            let first: u32 = parser.whole_number().ok_or_else(problem)?;
            let count: u32 = parser.whole_number().ok_or_else(problem)?;
            for index in 0..count {
                let before = parser.at;
                let place: usize = parser.whole_number().ok_or_else(problem)?;
                parser.whole_number::<u32>().ok_or_else(problem)?;
                let place = if parser.keyword("n") {
                    Place::At(place)
                } else if parser.keyword("f") {
                    Place::Nowhere
                } else {
                    return Err(problem());
                };
                self.work.charge(OBJECT_COST + parser.at - before)?;
                let number = first.checked_add(index).ok_or_else(problem)?;
                self.places.entry(number).or_insert(place);
            }
        }
        match parser.object(&mut self.work)? {
            Object::Dictionary(trailer) => Ok(trailer),
            _ => Err(problem()),
        }
    }

    fn read_table_stream(&mut self, at: usize) -> Result<Dictionary, Problem> {
        let problem = || damaged("cross-reference table");
        let found = self.object_at(at, None)?;
        let (Object::Dictionary(trailer), Some(data)) = (found.object, found.data) else {
            return Err(problem());
        };
        let bytes = self.unpacked(&trailer, data)?;
        let integers = |key: &str| match get(&trailer, key) {
            Some(Object::Array(items)) => items.iter().map(Object::integer).collect(),
            _ => None,
        };
        let widths: Vec<usize> = integers("W").ok_or_else(problem)?;
        let &[kind, second, third] = widths.as_slice() else {
            return Err(problem());
        };
        let is_width = |width: usize| width <= 8;
        if ![kind, second, third].into_iter().all(is_width) || second == 0 {
            return Err(problem());
        }
        let sections = match get(&trailer, "Index") {
            Some(_) => integers("Index").ok_or_else(problem)?,
            None => vec![
                0,
                get(&trailer, "Size")
                    .and_then(Object::integer)
                    .ok_or_else(problem)?,
            ],
        };
        let mut entries = bytes.chunks_exact(kind + second + third);
        for section in sections.as_chunks::<2>().0 {
            for index in 0..section[1] {
                // Some programs count more objects than they list.
                let Some(entry) = entries.next() else { break };
                self.work.charge(OBJECT_COST)?;
                let field = |from: usize, width: usize| {
                    entry[from..from + width]
                        .iter()
                        .fold(0u64, |value, byte| value << 8 | u64::from(*byte))
                };
                let value = usize::try_from(field(kind, second)).map_err(|_| problem())?;
                let place = match if kind == 0 { 1 } else { field(0, kind) } {
                    1 => Place::At(value),
                    2 => Place::In(
                        u32::try_from(value).map_err(|_| problem())?,
                        usize::try_from(field(kind + second, third)).map_err(|_| problem())?,
                    ),
                    _ => Place::Nowhere,
                };
                let number = section[0]
                    .checked_add(index)
                    .and_then(|number| u32::try_from(number).ok())
                    .ok_or_else(problem)?;
                self.places.entry(number).or_insert(place);
            }
        }
        Ok(trailer)
    }

    /// The object that stands at this byte, and has this number.
    fn object_at(&mut self, at: usize, number: Option<u32>) -> Result<Found, Problem> {
        let problem = || damaged("objects");
        let mut parser = Parser::new(self.bytes, at);
        let has: u32 = parser.whole_number().ok_or_else(problem)?;
        parser.whole_number::<u32>().ok_or_else(problem)?;
        if !parser.keyword("obj") || number.is_some_and(|number| number != has) {
            return Err(problem());
        }
        // The space and comments before the object count, too.
        self.work.charge(parser.at.saturating_sub(at))?;
        let object = parser.object(&mut self.work)?;
        let before = parser.at;
        let is_stream = matches!(object, Object::Dictionary(_)) && parser.keyword("stream");
        self.work.charge(parser.at - before)?;
        let data = match &object {
            Object::Dictionary(dictionary) if is_stream => {
                if !parser.take(b"\r\n") && !parser.take(b"\n") {
                    parser.take(b"\r");
                }
                Some(self.stream_data(dictionary, parser.at)?)
            }
            _ => None,
        };
        Ok(Found { object, data })
    }

    fn stream_data(
        &mut self,
        dictionary: &Dictionary,
        start: usize,
    ) -> Result<Range<usize>, Problem> {
        const END: &[u8] = b"endstream";
        let length = match get(dictionary, "Length") {
            Some(Object::Reference(number)) => self.plain_integer(*number)?,
            Some(length) => length.integer(),
            None => None,
        };
        if let Some(end) = length.and_then(|length| start.checked_add(length))
            && end <= self.bytes.len()
        {
            let space = self.bytes[end..].iter().take(4);
            let space = space.take_while(|byte| is_space(**byte)).count();
            if self.bytes[end + space..].starts_with(END) {
                return Ok(start..end);
            }
        }
        // The length is wrong, so the data end where the keyword stands.
        let mut at = start;
        loop {
            let next = self.bytes[at..].iter().position(|byte| *byte == b'e');
            let next = next.ok_or_else(|| damaged("streams"))?;
            self.work.charge(next + 1)?;
            at += next;
            if self.bytes[at..].starts_with(END) {
                break;
            }
            at += 1;
        }
        let data = &self.bytes[start..at];
        let data = data.strip_suffix(b"\n").unwrap_or(data);
        let data = data.strip_suffix(b"\r").unwrap_or(data);
        Ok(start..start + data.len())
    }

    /// The length of a stream that stands in an object of its own. It is not
    /// looked for in object streams, which have a length themselves.
    fn plain_integer(&mut self, number: u32) -> Result<Option<usize>, Problem> {
        let Some(&Place::At(at)) = self.places.get(&number) else {
            return Ok(None);
        };
        let mut parser = Parser::new(self.bytes, at);
        let is_object = parser.whole_number::<u32>() == Some(number)
            && parser.whole_number::<u32>().is_some()
            && parser.keyword("obj");
        let length = parser.whole_number();
        self.work.charge(parser.at - at.min(parser.at))?;
        Ok(length.filter(|_| is_object))
    }

    /// Unpack a stream that holds other objects or the table.
    fn unpacked(
        &mut self,
        dictionary: &Dictionary,
        data: Range<usize>,
    ) -> Result<Vec<u8>, Problem> {
        refuse_other_files(dictionary)?;
        let only = |value: Option<&Object>| match value {
            Some(Object::Array(items)) if items.len() == 1 => Some(items[0].clone()),
            Some(Object::Array(items)) if items.is_empty() => None,
            other => other.cloned(),
        };
        let data = &self.bytes[data];
        match only(get(dictionary, "Filter")) {
            None => {
                self.work.charge(data.len())?;
                return Ok(data.to_vec());
            }
            Some(filter) if filter.is_name("FlateDecode") => {}
            Some(_) => return Err("its objects are packed in an unusual way".to_owned()),
        }
        let mut bytes = Vec::new();
        self.inflate(data, |part| bytes.extend_from_slice(part))?;
        let Some(Object::Dictionary(parameters)) = only(get(dictionary, "DecodeParms")) else {
            return Ok(bytes);
        };
        let setting = |key: &str, default: usize| {
            get(&parameters, key).map_or(Some(default), Object::integer)
        };
        let predictor = setting("Predictor", 1);
        if predictor == Some(1) {
            return Ok(bytes);
        }
        let row = (|| {
            let bits = setting("Colors", 1)?.checked_mul(setting("BitsPerComponent", 8)?)?;
            let row = bits.checked_mul(setting("Columns", 1)?)?.div_ceil(8);
            (row > 0 && row <= bytes.len()).then_some((row, bits.div_ceil(8)))
        })();
        match (predictor, row) {
            (Some(10..=15), Some((row, step))) => without_predictor(&bytes, row, step),
            _ if bytes.is_empty() => Ok(bytes),
            _ => Err("its objects are packed in an unusual way".to_owned()),
        }
    }

    /// Unpack data part by part. What was unpacked before an error counts,
    /// as in the engines.
    fn inflate(&mut self, data: &[u8], mut take: impl FnMut(&[u8])) -> Result<(), Problem> {
        // The decoder needs a window, however short the data are.
        self.work.charge(data.len() + (16 << 10))?;
        let mut decoder = ZlibDecoder::new(data);
        let mut buffer = [0; 16 << 10];
        while let Ok(count) = decoder.read(&mut buffer)
            && count > 0
        {
            self.work.charge(count)?;
            take(&buffer[..count]);
        }
        Ok(())
    }

    fn object_stream(&mut self, number: u32) -> Result<Rc<ObjectStream>, Problem> {
        if let Some(stream) = self.object_streams.get(&number) {
            return Ok(Rc::clone(stream));
        }
        let problem = || damaged("object streams");
        let Some(&Place::At(at)) = self.places.get(&number) else {
            return Err(problem());
        };
        let found = self.object_at(at, Some(number))?;
        let (Object::Dictionary(dictionary), Some(data)) = (found.object, found.data) else {
            return Err(problem());
        };
        let bytes = self.unpacked(&dictionary, data)?;
        let setting = |key: &str| get(&dictionary, key).and_then(Object::integer);
        let first = setting("First").ok_or_else(problem)?;
        let mut parser = Parser::new(&bytes, 0);
        let mut starts = Vec::new();
        for _ in 0..setting("N").ok_or_else(problem)? {
            self.work.charge(OBJECT_COST)?;
            let number = parser.whole_number().ok_or_else(problem)?;
            let start: usize = parser.whole_number().ok_or_else(problem)?;
            starts.push((number, first.checked_add(start).ok_or_else(problem)?));
        }
        let stream = Rc::new(ObjectStream { bytes, starts });
        self.object_streams.insert(number, Rc::clone(&stream));
        Ok(stream)
    }

    /// An object that is not in the file counts as null.
    fn find(&mut self, number: u32) -> Result<Found, Problem> {
        let place = self.places.get(&number).copied();
        let found = match place.unwrap_or(Place::Nowhere) {
            Place::Nowhere => Found {
                object: Object::Null,
                data: None,
            },
            Place::At(at) => self.object_at(at, Some(number))?,
            Place::In(stream, index) => {
                let stream = self.object_stream(stream)?;
                let start = match stream.starts.get(index) {
                    Some((has, start)) if *has == number => *start,
                    _ => return Err(damaged("object streams")),
                };
                Found {
                    object: Parser::new(&stream.bytes, start).object(&mut self.work)?,
                    data: None,
                }
            }
        };
        if matches!(found.object, Object::Reference(_)) {
            return Err(damaged("references"));
        }
        Ok(found)
    }

    fn resolved(&mut self, object: &Object) -> Result<Object, Problem> {
        match object {
            Object::Reference(number) => Ok(self.find(*number)?.object),
            other => Ok(other.clone()),
        }
    }

    fn resolved_entry(
        &mut self,
        dictionary: &Dictionary,
        key: &str,
    ) -> Result<Option<Object>, Problem> {
        let value = get(dictionary, key)
            .map(|value| self.resolved(value))
            .transpose()?;
        Ok(value.filter(|value| *value != Object::Null))
    }

    /// The page with this number, counted from 1, together with what it gets
    /// from the nodes above it.
    fn page(&mut self, trailer: &Dictionary, wanted: usize) -> Result<Dictionary, Problem> {
        const INHERITED: &[&str] = &["Resources", "MediaBox", "CropBox", "Rotate"];
        let Some(Object::Dictionary(catalog)) = self.resolved_entry(trailer, "Root")? else {
            return Err(damaged("catalog"));
        };
        let root = get(&catalog, "Pages").ok_or_else(|| damaged("page tree"))?;
        let mut open = vec![(root.clone(), None::<Rc<Node>>, 0)];
        let mut pages = 0;
        while let Some((node, above, depth)) = open.pop() {
            self.work.charge(OBJECT_COST)?;
            let Object::Dictionary(mut node) = self.resolved(&node)? else {
                return Err(damaged("page tree"));
            };
            let Some(kids) = self.resolved_entry(&node, "Kids")? else {
                pages += 1;
                if pages == wanted {
                    for key in INHERITED {
                        let mut from = above.as_deref();
                        while let Some(above) = from
                            && get(&node, key).is_none()
                        {
                            if let Some(value) = get(&above.node, key) {
                                node.retain(|(name, _)| name != key.as_bytes());
                                node.push((key.as_bytes().to_vec(), value.clone()));
                            }
                            from = above.above.as_deref();
                        }
                    }
                    return Ok(node);
                }
                continue;
            };
            let Object::Array(kids) = kids else {
                return Err(damaged("page tree"));
            };
            if depth == MAX_TREE_DEPTH {
                return Err(format!(
                    "its page tree is a circle or more than {MAX_TREE_DEPTH} deep"
                ));
            }
            let node = Rc::new(Node { node, above });
            self.work.charge(kids.len() * OBJECT_COST)?;
            open.extend(
                kids.into_iter()
                    .rev()
                    .map(|kid| (kid, Some(Rc::clone(&node)), depth + 1)),
            );
        }
        Err(format!("it has no page {wanted}, only {pages}"))
    }
}

/// A node of the page tree and the one above it.
struct Node {
    node: Dictionary,
    above: Option<Rc<Node>>,
}

/// A stream can have its data in another file.
fn refuse_other_files(dictionary: &Dictionary) -> Result<(), Problem> {
    if get(dictionary, "F").is_some() {
        return Err("one of its streams is in another file".to_owned());
    }
    Ok(())
}

/// Undo the filters of PNG, which are made for rows of this many bytes.
fn without_predictor(bytes: &[u8], row: usize, step: usize) -> Result<Vec<u8>, Problem> {
    let mut output = Vec::with_capacity(bytes.len());
    for line in bytes.chunks(row + 1) {
        let start = output.len();
        for (index, byte) in line[1..].iter().enumerate() {
            let at = start + index;
            let left = if index < step { 0 } else { output[at - step] };
            let above = if start == 0 { 0 } else { output[at - row] };
            let corner = if start == 0 || index < step {
                0
            } else {
                output[at - row - step]
            };
            let expected: u8 = match line[0] {
                0 => 0,
                1 => left,
                2 => above,
                3 => ((u16::from(left) + u16::from(above)) / 2) as u8,
                4 => {
                    let [a, b, c] = [left, above, corner].map(i32::from);
                    let distance = |value: i32| (a + b - c - value).abs();
                    if distance(a) <= distance(b) && distance(a) <= distance(c) {
                        left
                    } else if distance(b) <= distance(c) {
                        above
                    } else {
                        corner
                    }
                }
                _ => return Err("its objects are packed in an unusual way".to_owned()),
            };
            output.push(byte.wrapping_add(expected));
        }
    }
    Ok(output)
}

/// How the keys of a dictionary are judged.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Role {
    /// Only known keys.
    Plain,
    /// The resources of a page, form, pattern or font.
    Resources,
    /// The document chooses the keys, such as the names of fonts.
    Names,
}

struct Writer<'a> {
    source: Source<'a>,
    objects: Vec<Vec<u8>>,
    /// The new number of each object that was written for a role.
    numbers: HashMap<(u32, Role), usize>,
}

impl Writer<'_> {
    /// The reference to a new object, which the caller has to fill.
    fn reserve(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn copy(&mut self, number: u32, role: Role, depth: usize) -> Result<usize, Problem> {
        if let Some(&number) = self.numbers.get(&(number, role)) {
            return Ok(number);
        }
        let new = self.reserve();
        self.numbers.insert((number, role), new);
        let found = self.source.find(number)?;
        let mut output = Vec::new();
        if let Some(data) = found.data {
            let Object::Dictionary(dictionary) = &found.object else {
                return Err(damaged("streams"));
            };
            if role != Role::Plain {
                return Err(damaged("resources"));
            }
            refuse_other_files(dictionary)?;
            self.dictionary(&mut output, dictionary, role, depth, Some(data.len()))?;
            self.source.work.charge(data.len())?;
            output.extend_from_slice(b"\nstream\n");
            output.extend_from_slice(&self.source.bytes[data]);
            output.extend_from_slice(b"\nendstream");
        } else {
            self.object(&mut output, &found.object, role, depth)?;
        }
        self.objects[new - 1] = output;
        Ok(new)
    }

    fn object(
        &mut self,
        output: &mut Vec<u8>,
        object: &Object,
        role: Role,
        depth: usize,
    ) -> Result<(), Problem> {
        if depth > MAX_DEPTH {
            return Err(format!("its objects are more than {MAX_DEPTH} deep"));
        }
        let before = output.len();
        match object {
            Object::Null => output.extend_from_slice(b"null"),
            Object::Bool(value) => output.extend_from_slice(value.to_string().as_bytes()),
            Object::Number(text) => output.extend_from_slice(text.as_bytes()),
            Object::Name(name) => write_name(output, name)?,
            Object::String(text) => {
                let mut hex = String::with_capacity(text.len() * 2 + 2);
                hex.push('<');
                for byte in text {
                    let _ = write!(hex, "{byte:02x}");
                }
                hex.push('>');
                output.extend_from_slice(hex.as_bytes());
            }
            Object::Array(items) => {
                output.push(b'[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        output.push(b' ');
                    }
                    // What stands in an array has no names of its own.
                    self.object(output, item, Role::Plain, depth + 1)?;
                }
                output.push(b']');
                return Ok(());
            }
            Object::Dictionary(entries) => {
                return self.dictionary(output, entries, role, depth, None);
            }
            Object::Reference(number) => {
                let number = self.copy(*number, role, depth + 1)?;
                output.extend_from_slice(format!("{number} 0 R").as_bytes());
            }
        }
        self.source.work.charge(output.len() - before)
    }

    /// Write the entries with known keys. `length` is that of a stream.
    fn dictionary(
        &mut self,
        output: &mut Vec<u8>,
        entries: &Dictionary,
        role: Role,
        depth: usize,
        length: Option<usize>,
    ) -> Result<(), Problem> {
        output.extend_from_slice(b"<<");
        let mut written = HashSet::new();
        for (key, value) in entries {
            let known = std::str::from_utf8(key).unwrap_or_default();
            let inner = match role {
                Role::Names => Role::Plain,
                Role::Resources if RESOURCES.contains(&known) => Role::Names,
                Role::Resources if known == "ProcSet" => Role::Plain,
                Role::Plain if KEYS.contains(&known) => match known {
                    "Resources" => Role::Resources,
                    "CharProcs" | "Colorants" => Role::Names,
                    "Filter" => {
                        self.check_filters(value)?;
                        Role::Plain
                    }
                    "Subtype" if value.is_name("PS") => {
                        return Err("it holds PostScript".to_owned());
                    }
                    _ => Role::Plain,
                },
                _ => continue,
            };
            // Programs do not agree on which of two equal keys counts.
            if !written.insert(key) {
                continue;
            }
            write_name(output, key)?;
            output.push(b' ');
            self.source.work.charge(key.len() + 2)?;
            self.object(output, value, inner, depth + 1)?;
        }
        if let Some(length) = length {
            output.extend_from_slice(format!("/Length {length}").as_bytes());
        }
        output.extend_from_slice(b">>");
        self.source.work.charge(4)
    }

    fn check_filters(&mut self, value: &Object) -> Result<(), Problem> {
        for filter in self.filters(value)? {
            if !FILTERS.iter().any(|known| filter.is_name(known)) {
                return Err("one of its streams is packed in an unknown way".to_owned());
            }
        }
        Ok(())
    }

    fn filters(&mut self, value: &Object) -> Result<Vec<Object>, Problem> {
        match self.source.resolved(value)? {
            Object::Array(items) => items
                .iter()
                .map(|item| self.source.resolved(item))
                .collect(),
            Object::Null => Ok(Vec::new()),
            filter => Ok(vec![filter]),
        }
    }

    /// The streams that draw the page. Some engines unpack them all and join
    /// them, so each counts with its unpacked size as often as it is named.
    fn contents(&mut self, page: &Dictionary) -> Result<Vec<usize>, Problem> {
        let Some(contents) = get(page, "Contents") else {
            return Ok(Vec::new());
        };
        let parts = match (contents, self.source.resolved(contents)?) {
            (_, Object::Array(parts)) => parts,
            (_, Object::Null) => Vec::new(),
            (reference, _) => vec![reference.clone()],
        };
        let mut numbers = Vec::new();
        for part in parts {
            let Object::Reference(number) = part else {
                return Err(damaged("contents"));
            };
            let found = self.source.find(number)?;
            let (Object::Dictionary(dictionary), Some(data)) = (&found.object, found.data) else {
                // Nothing to draw there.
                continue;
            };
            let filters = match get(dictionary, "Filter") {
                Some(filter) => self.filters(filter)?,
                None => Vec::new(),
            };
            self.count_unpacked(&filters, data)?;
            numbers.push(self.copy(number, Role::Plain, 1)?);
        }
        Ok(numbers)
    }

    /// Count the size of unpacked data: exactly if they are packed once with
    /// the usual filter, or else the most that they can have.
    fn count_unpacked(&mut self, filters: &[Object], data: Range<usize>) -> Result<(), Problem> {
        if let [filter] = filters
            && filter.is_name("FlateDecode")
        {
            let data = &self.source.bytes[data];
            return self.source.inflate(data, |_| {});
        }
        let most = filters.iter().fold(data.len(), |size, filter| {
            let factor = match filter {
                Object::Name(name) => match name.as_slice() {
                    b"ASCIIHexDecode" => 1,
                    b"ASCII85Decode" => 4,
                    b"RunLengthDecode" => 64,
                    b"FlateDecode" => 1_032,
                    b"LZWDecode" => 2_730,
                    _ => usize::MAX,
                },
                _ => usize::MAX,
            };
            size.saturating_mul(factor)
        });
        self.source.work.charge(most)
    }

    /// The four numbers of a box of the page.
    fn page_box(&mut self, page: &Dictionary, key: &str) -> Result<Option<[String; 4]>, Problem> {
        let Some(Object::Array(corners)) = self.source.resolved_entry(page, key)? else {
            return Ok(None);
        };
        let mut numbers = Vec::new();
        for corner in &corners {
            if let Object::Number(text) = self.source.resolved(corner)? {
                numbers.push(text);
            }
        }
        Ok(numbers.try_into().ok())
    }

    fn page(&mut self, trailer: &Dictionary, wanted: usize) -> Result<Vec<u8>, Problem> {
        let page = self.source.page(trailer, wanted)?;
        let mut output = b"<</Type/Page/Parent 2 0 R".to_vec();
        let mut unit = 1.0;
        if let Some(Object::Number(text)) = self.source.resolved_entry(&page, "UserUnit")? {
            output.extend_from_slice(format!("/UserUnit {text}").as_bytes());
            unit = text.parse().unwrap_or(f64::NAN);
        }
        for key in ["MediaBox", "CropBox"] {
            let corners = self.page_box(&page, key)?;
            if let Some(corners) = &corners {
                let corner = |index: usize| corners[index].parse::<f64>().unwrap_or(f64::NAN);
                let side = |from: usize, to: usize| (corner(to) - corner(from)).abs() * unit;
                let sides = [side(0, 2), side(1, 3)];
                let is_far = (0..4).any(|index| corner(index).abs() > 1e6);
                let is_side = |side: &f64| (MIN_SIDE..=MAX_SIDE).contains(side);
                if is_far {
                    return Err("its page lies too far from the origin".to_owned());
                }
                if !sides.iter().all(is_side) {
                    return Err(format!(
                        "its page is {} by {} points large, and at most {MAX_SIDE} are supported",
                        sides[0], sides[1]
                    ));
                }
                output.extend_from_slice(format!("/{key}[{}]", corners.join(" ")).as_bytes());
            } else if key == "MediaBox" {
                return Err(damaged("page size"));
            }
        }
        if let Some(angle) = self.source.resolved_entry(&page, "Rotate")?
            && let Some(angle) = angle.number()
            && angle % 90.0 == 0.0
        {
            output.extend_from_slice(format!("/Rotate {}", angle.rem_euclid(360.0)).as_bytes());
        }
        for (key, role) in [("Group", Role::Plain), ("Resources", Role::Resources)] {
            if let Some(value) = get(&page, key) {
                write_name(&mut output, key.as_bytes())?;
                output.push(b' ');
                self.object(&mut output, value, role, 0)?;
            }
        }
        let contents = self.contents(&page)?;
        if !contents.is_empty() {
            let parts: Vec<_> = contents
                .iter()
                .map(|number| format!("{number} 0 R"))
                .collect();
            output.extend_from_slice(format!("/Contents[{}]", parts.join(" ")).as_bytes());
        }
        output.extend_from_slice(b">>");
        Ok(output)
    }
}

/// Characters with a meaning in PDF are written as their codes. ConTeXt writes
/// some of them into its own output as they are, where a name could then end a
/// dictionary or add to it, so names may not have those.
fn write_name(output: &mut Vec<u8>, name: &[u8]) -> Result<(), Problem> {
    let is_refused = |byte: &u8| byte.is_ascii_control() || b"<>[]{}%".contains(byte);
    if name.iter().any(is_refused) {
        return Err("one of its names has an unusual character".to_owned());
    }
    output.push(b'/');
    for &byte in name {
        if byte.is_ascii_graphic() && !is_delimiter(byte) && byte != b'#' {
            output.push(byte);
        } else {
            output.extend_from_slice(format!("#{byte:02X}").as_bytes());
        }
    }
    Ok(())
}

/// A PDF that holds only the page with this number, and the work it took, in
/// bytes: those read, unpacked and written. That is at most `limit`.
pub(super) fn rewritten(bytes: &[u8], page: usize, limit: u64) -> Result<(Vec<u8>, u64), Problem> {
    let (source, trailer) = Source::open(bytes, Work(limit))?;
    let mut writer = Writer {
        source,
        objects: Vec::new(),
        numbers: HashMap::new(),
    };
    for start in [
        &b"<</Type/Catalog/Pages 2 0 R>>"[..],
        b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        b"",
    ] {
        writer.objects.push(start.to_vec());
    }
    writer.objects[2] = writer.page(&trailer, page)?;
    // No higher version, for which some engines warn or fail.
    let mut output = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut table = format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        writer.objects.len() + 1
    );
    for (index, object) in writer.objects.iter().enumerate() {
        let _ = writeln!(table, "{:010} 00000 n ", output.len());
        output.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        output.extend_from_slice(object);
        output.extend_from_slice(b"\nendobj\n");
    }
    let start = output.len();
    let size = writer.objects.len() + 1;
    let end = format!("trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n");
    output.extend_from_slice(table.as_bytes());
    output.extend_from_slice(end.as_bytes());
    Ok((output, limit - writer.source.work.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linear_time::assert_linear;
    use flate2::{Compression, write::ZlibEncoder};
    use std::{io::Write as _, time::Duration};

    const LIMIT: u64 = 128 << 20;
    const DRAW: &str = "BT /F1 12 Tf 5 20 Td (Seen) Tj ET";

    fn pack(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
        [
            format!("<<{entries}/Length {}>>\nstream\n", data.len()).as_bytes(),
            data,
            b"\nendstream",
        ]
        .concat()
    }

    /// A file with these objects, numbered from 1, and its root in the first.
    fn file(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
        let mut file = b"%PDF-1.7\n".to_vec();
        let size = objects.len() + 1;
        let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for (index, object) in objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", file.len());
            file.extend(format!("{} 0 obj\n", index + 1).as_bytes());
            file.extend(object);
            file.extend(b"\nendobj\n");
        }
        let start = file.len();
        file.extend(table.as_bytes());
        let end = format!("trailer<</Size {size}/Root 1 0 R{trailer}>>\nstartxref\n{start}\n");
        file.extend(end.as_bytes());
        file
    }

    /// A page with these entries and resources, and objects from 6 on.
    fn page(entries: &str, resources: &str, more: &[Vec<u8>]) -> Vec<u8> {
        let mut objects = vec![
            b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
            b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 120 60]>>".to_vec(),
            format!(
                "<</Type/Page/Parent 2 0 R/Contents 5 0 R{entries}\
                 /Resources<</Font<</F1 4 0 R>>{resources}>>>>"
            )
            .into_bytes(),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec(),
            stream("", DRAW.as_bytes()),
        ];
        objects.extend(more.iter().cloned());
        file(&objects, "")
    }

    fn written(bytes: &[u8]) -> Result<String, Problem> {
        let (output, work) = rewritten(bytes, 1, LIMIT)?;
        assert!(output.len() as u64 <= work + 2_000, "the output counts");
        check_is_closed(&output);
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    /// Every key of the file is known or chosen by the page for a resource, and
    /// writing it anew changes nothing.
    fn check_is_closed(output: &[u8]) {
        fn check(object: &Object, above: &str) {
            match object {
                Object::Array(items) => items.iter().for_each(|item| check(item, above)),
                Object::Dictionary(entries) => {
                    for (key, value) in entries {
                        let key = std::str::from_utf8(key).unwrap_or("?");
                        let is_known = KEYS.contains(&key)
                            || RESOURCES.contains(&key)
                            || RESOURCES.contains(&above)
                            || ["CharProcs", "Colorants"].contains(&above)
                            || [
                                "Pages", "Count", "Kids", "Parent", "MediaBox", "CropBox",
                                "Rotate", "UserUnit", "Contents", "ProcSet", "Length",
                            ]
                            .contains(&key);
                        assert!(is_known, "{key} in {above}");
                        check(value, key);
                    }
                }
                _ => {}
            }
        }
        let (mut source, _) = Source::open(output, Work(u64::MAX)).unwrap();
        let numbers: Vec<_> = source.places.keys().copied().collect();
        for number in numbers {
            check(&source.find(number).unwrap().object, "");
        }
        let (again, _) = rewritten(output, 1, u64::MAX).unwrap();
        assert!(again == output, "writing it again changes it");
    }

    #[test]
    fn only_what_draws_is_kept() {
        let action = "<</S/JavaScript/JS(secret)/F(/secret)/URI(http://secret)/Next 6 0 R>>";
        let form = |entries: &str| {
            stream(
                &format!("/Type/XObject/Subtype/Form/BBox[0 0 9 9]{entries}"),
                b"0 0 5 5 re f",
            )
        };
        let output = written(&page(
            &format!(
                "/Annots[<</Subtype/Link/A {action}>>]/AA<</O {action}>>/AF[6 0 R]\
                 /Metadata 6 0 R/PieceInfo<</X 6 0 R>>/B[6 0 R]/Thumb 6 0 R/Rotate 90"
            ),
            &format!(
                "/XObject<</X 7 0 R/F 8 0 R>>/Properties<</M<</Type/OCG/A {action}>>>>\
                 /ExtGState<</G<</CA 0.50/HT 6 0 R/JS(secret)>>>>/JS(secret)"
            ),
            &[
                stream("/Type/EmbeddedFile", b"secret"),
                form("/Ref<</F(/secret)/Page 0>>/OPI<</2.0<</F(/secret)>>>>/PS 6 0 R"),
                form(&format!("/Resources<</XObject<</X 8 0 R>>>>/A {action}")),
            ],
        ))
        .unwrap();
        assert!(!output.contains("secret"), "{output}");
        for kept in [
            DRAW,
            "/BaseFont /Helvetica",
            "/MediaBox[0 0 120 60]",
            "/Rotate 90",
            "/CA 0.5",
            "/F 6 0 R",
            "/XObject <</X 6 0 R>>",
            "/Type /OCG",
        ] {
            assert!(output.contains(kept), "{kept}: {output}");
        }
    }

    #[test]
    fn what_an_engine_could_follow_or_choke_on_is_refused() {
        let image = |entries: &str| {
            let entries = format!("/Subtype/Image/Width 1/Height 1{entries}");
            page("", "/XObject<</X 6 0 R>>", &[stream(&entries, b"a")])
        };
        let resources = |resources: &str| page("", resources, &[]);
        let sized = |size: &str| page(&format!("/MediaBox[{size}]"), "", &[]);
        let chain: Vec<_> = (7..1_000)
            .map(|next| {
                let entries = format!("/Resources<</XObject<</X {next} 0 R>>>>");
                stream(&entries, b"/X Do")
            })
            .collect();
        let tree = |kids: &str| {
            let root = b"<</Pages 2 0 R>>".to_vec();
            file(&[root, format!("<</Kids[{kids}]>>").into_bytes()], "")
        };
        let good = page("", "", &[]);
        for (name, bytes, problem) in [
            ("file", image("/F(/secret)"), "in another file"),
            ("url", image("/F<</FS/URL/F(http://s)>>"), "in another file"),
            ("crypt", image("/Filter/Crypt"), "unknown way"),
            ("filters", image("/Filter[/FlateDecode/X]"), "unknown way"),
            ("PostScript", image("/Group<</Subtype/PS>>"), "PostScript"),
            ("key", resources("/ExtGState<</a#3E#3E 1>>"), "unusual"),
            ("name", resources("/ProcSet[/a#0Ab]"), "unusual"),
            ("nul", resources("/ProcSet[/a#00]"), "names"),
            (
                "long name",
                resources(&format!("/ProcSet[/{}]", "a".repeat(128))),
                "names",
            ),
            (
                "long string",
                resources(&format!("/ProcSet[({})]", "a".repeat(32_768))),
                "string of more",
            ),
            (
                "nested",
                resources(&format!("/ProcSet{}", "[".repeat(100_000))),
                "nested more",
            ),
            (
                "chain",
                page("", "/XObject<</X 6 0 R>>", &chain),
                "300 deep",
            ),
            ("large", sized("0 0 20000 10"), "points large"),
            ("unit", page("/UserUnit 1000", "", &[]), "points large"),
            ("flat", sized("0 0 20 0"), "points large"),
            ("far", sized("9000000 0 9000010 10"), "too far"),
            (
                "digits",
                sized(&format!("0 0 1{} 1", "0".repeat(400))),
                "numbers",
            ),
            ("exponent", sized("0 0 1e1 10"), "numbers"),
            ("corners", sized("0 0 10"), "page size"),
            ("circle", tree("2 0 R"), "circle"),
            ("circles", tree("2 0 R 2 0 R 2 0 R"), "circle"),
            ("no page", tree(""), "no page 1"),
            ("cut", good[..good.len() - 20].to_vec(), "table"),
            ("empty", b"%PDF-1.4\n".to_vec(), "table"),
            (
                "encrypted",
                file(&[b"<<>>".to_vec()], "/Encrypt<</Filter/Standard>>"),
                "encrypted",
            ),
        ] {
            let error = written(&bytes).expect_err(name);
            assert!(error.contains(problem), "{name}: {error}");
        }
    }

    #[test]
    fn strings_and_names_cannot_end_what_holds_them() {
        let output = written(&page(
            "",
            r"/ColorSpace<</A#20#2FJS#28[/Indexed/DeviceGray 1(\)>>\n\\\101(a))]>>",
            &[],
        ))
        .unwrap();
        assert!(output.contains("/A#20#2FJS#28 [/Indexed /DeviceGray 1 <293e3e0a5c41286129>]"));
    }

    #[test]
    fn tables_and_objects_in_streams_are_read() {
        let bytes = include_bytes!("../../tests/compat/pdf/writer/pdf-object-streams.pdf");
        assert!(written(bytes).unwrap().contains("/MediaBox["));
        let chart = include_bytes!("../../tests/compat/pdf/writer/chart.pdf");
        assert!(written(chart).unwrap().contains("/MediaBox["));

        // A table as most programs write it, with the differences of its rows.
        let objects = b"1 0 2 16 3 33 <</Pages 2 0 R>><</Kids[3 0 R]>> <</MediaBox[0 0 7 8]>>";
        let mut bytes = b"%PDF-1.5\n".to_vec();
        let at = bytes.len() as u8;
        bytes.extend(b"4 0 obj\n");
        let entries = "/Type/ObjStm/N 3/First 14/Filter/FlateDecode";
        bytes.extend(stream(entries, &pack(objects)));
        bytes.extend(b"\nendobj\n");
        let start = bytes.len();
        let rows = [[2, 4, 0], [2, 4, 1], [2, 4, 2], [1, at, 0]];
        let mut table = Vec::new();
        let mut above = [0u8; 3];
        for row in rows {
            table.push(2);
            table.extend((0..3).map(|index| row[index].wrapping_sub(above[index])));
            above = row;
        }
        let entries = "/Type/XRef/Size 5/Index[1 4]/W[1 1 1]/Root 1 0 R/Filter/FlateDecode\
                       /DecodeParms<</Predictor 12/Columns 3>>";
        bytes.extend(b"5 0 obj\n");
        bytes.extend(stream(entries, &pack(&table)));
        bytes.extend(format!("\nendobj\nstartxref\n{start}\n%%EOF").as_bytes());
        assert!(written(&bytes).unwrap().contains("/MediaBox[0 0 7 8]"));
    }

    #[test]
    fn a_page_takes_what_it_lacks_from_the_nodes_above() {
        let objects = [
            "<</Pages 2 0 R>>",
            "<</Kids[3 0 R 4 0 R]/MediaBox[0 0 10 20]/Rotate 90>>",
            "<</Kids[5 0 R 6 0 R]/MediaBox 7 0 R>>",
            "<</Type/Page/CropBox[1 1 2 2]/Rotate -90>>",
            "<</Type/Page/Rotate 0>>",
            "<</Type/Page/MediaBox[0 0 5 6]>>",
            "[0 0 30 40]",
        ];
        let bytes = file(&objects.map(|object| object.as_bytes().to_vec()), "");
        for (number, expected) in [
            (1, "/MediaBox[0 0 30 40]/Rotate 0>>"),
            (2, "/MediaBox[0 0 5 6]/Rotate 90>>"),
            (3, "/MediaBox[0 0 10 20]/CropBox[1 1 2 2]/Rotate 270>>"),
        ] {
            let (output, _) = rewritten(&bytes, number, LIMIT).unwrap();
            let output = String::from_utf8_lossy(&output).into_owned();
            assert!(output.contains(expected), "{number}: {output}");
        }
        for number in [0, 4] {
            let error = rewritten(&bytes, number, LIMIT).unwrap_err();
            assert!(error.contains(&format!("no page {number}")), "{error}");
        }
    }

    #[test]
    fn a_wrong_length_ends_the_data_where_the_keyword_stands() {
        for length in ["5", "99999999", "4 0 R", "3 0 R", "-1", "(a)"] {
            let objects = [
                b"<</Pages 2 0 R>>".to_vec(),
                b"<</MediaBox[0 0 9 9]/Contents 3 0 R>>".to_vec(),
                format!("<</Length {length}>>\nstream\r\n{DRAW}\r\nendstream").into_bytes(),
            ];
            let output = written(&file(&objects, "")).unwrap();
            let expected = format!("<</Length {}>>\nstream\n{DRAW}\nendstream", DRAW.len());
            assert!(output.contains(&expected), "{length}: {output}");
        }
    }

    #[test]
    fn what_unpacks_to_too_much_is_refused() {
        let limit = 8 << 20;
        let spaces = vec![b' '; 9 << 20];
        let once = pack(&spaces);
        let part = pack(&spaces[..1 << 20]);
        let contents = |contents: &str, entries: &str, data: &[u8]| {
            let bytes = page("", "", &[stream(entries, data)]);
            replaced(&bytes, "/Contents 5 0 R", contents)
        };
        for (name, bytes) in [
            (
                "once",
                contents("/Contents 6 0 R", "/Filter/FlateDecode", &once),
            ),
            (
                "twice",
                contents(
                    "/Contents 6 0 R",
                    "/Filter[/FlateDecode/FlateDecode]",
                    &pack(&once),
                ),
            ),
            (
                "another way",
                contents("/Contents 6 0 R", "/Filter/LZWDecode", &[0; 50_000]),
            ),
            (
                "often",
                contents(
                    &format!("/Contents[{}]", "6 0 R ".repeat(20)),
                    "/Filter/FlateDecode",
                    &part,
                ),
            ),
        ] {
            assert!(bytes.len() < 60_000, "{name}");
            let error = rewritten(&bytes, 1, limit).expect_err(name);
            assert!(error.contains("too much work"), "{name}: {error}");
        }
    }

    /// Put other text into a file and make its table fit again.
    fn replaced(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
        let at = bytes
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .unwrap();
        let changed = [&bytes[..at], to.as_bytes(), &bytes[at + from.len()..]].concat();
        let mut objects = Vec::new();
        let mut rest = &changed[..];
        for number in 1.. {
            let start = format!("\n{number} 0 obj\n");
            let Some(at) = find(rest, start.as_bytes()) else {
                break;
            };
            rest = &rest[at + start.len()..];
            let end = find(rest, b"\nendobj").unwrap();
            objects.push(rest[..end].to_vec());
            rest = &rest[end..];
        }
        file(&objects, "")
    }

    fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
        bytes
            .windows(wanted.len())
            .position(|window| window == wanted)
    }

    #[test]
    fn changed_and_cut_files_give_only_closed_files() {
        let sound = [
            page(
                "/Group<</S/Transparency/CS/DeviceRGB>>",
                "/XObject<</X 6 0 R>>/ColorSpace<</C[/ICCBased 7 0 R]>>",
                &[
                    stream("/Subtype/Form/Resources<</Font<</F1 4 0 R>>>>", b"q Q"),
                    stream("/N 3/Alternate/DeviceRGB", b"profile"),
                ],
            ),
            include_bytes!("../../tests/compat/pdf/writer/pdf-object-streams.pdf").to_vec(),
            include_bytes!("../../tests/compat/pdf/writer/chart.pdf").to_vec(),
        ];
        let mut state = 1u64;
        let mut random = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as usize % limit
        };
        let pieces = [
            "<<", ">>", "[", "]", "/JS", "/F(x)", " 3 0 R", "#", "(", "stream",
        ];
        let mut accepted = 0;
        for round in 0..6_000 {
            let mut changed = sound[round % sound.len()].clone();
            for _ in 0..=random(3) {
                let at = random(changed.len());
                match random(3) {
                    0 => changed[at] = random(256) as u8,
                    1 => {
                        let piece = pieces[random(pieces.len())].as_bytes();
                        let end = (at + piece.len()).min(changed.len());
                        changed[at..end].copy_from_slice(&piece[..end - at]);
                    }
                    _ => changed[at] = b"0123456789"[random(10)],
                }
            }
            accepted += usize::from(written(&changed).is_ok());
        }
        assert!(accepted > 600, "{accepted}");
    }

    #[test]
    fn time_grows_with_the_file() {
        let small = "1 0 R ";
        for (name, before, part, after) in [
            ("numbers", "/ProcSet[", "1 ", "]"),
            ("references", "/ProcSet[", small, "]"),
            ("missing", "/ProcSet[", "99 0 R ", "]"),
            ("names", "/ProcSet[", "/a#41 ", "]"),
            ("strings", "/ProcSet[", "(\\101)", "]"),
            ("open strings", "/ProcSet[(", "(", ""),
            ("open names", "/ProcSet", "/a", ""),
            ("comments", "/ProcSet[", "%a\n", "]"),
            ("spaces", "/ProcSet[", " ", "]"),
            ("digits", "/ProcSet[", "1", "]"),
            ("equal keys", "/Font<<", "/A 1", ">>"),
            ("dictionaries", "/ProcSet[", "<</S/A>>", "]"),
        ] {
            assert_linear(name, 1 << 19, Duration::from_secs(3), |size| {
                let parts = part.repeat(size / part.len());
                let _ = rewritten(&page("", &format!("{before}{parts}{after}"), &[]), 1, LIMIT);
            });
        }
        // Many objects that each read the same long one.
        for (name, long, user) in [
            (
                "length",
                "9".repeat(1 << 19),
                "<</Length 6 0 R>>\nstream\nendstream",
            ),
            ("array", format!("[{}]", "1 ".repeat(1 << 18)), "[6 0 R]"),
            ("space", " ".repeat(1 << 19), "6 0 R"),
            (
                "no end",
                "stream\n".repeat(1 << 16),
                "<</Length 1>>\nstream\na",
            ),
        ] {
            assert_linear(name, 5_000, Duration::from_secs(3), |count| {
                let mut more = vec![long.clone().into_bytes()];
                more.extend((0..count).map(|_| user.as_bytes().to_vec()));
                let names: String = (0..count)
                    .map(|index| format!("/X{index} {} 0 R", index + 7))
                    .collect();
                let bytes = page("", &format!("/XObject<<{names}>>"), &more);
                let _ = rewritten(&bytes, 1, LIMIT);
            });
        }
    }
}
