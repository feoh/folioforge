//! The size of a PDF image. Pandoc does not follow the structure of the file:
//! the first `/MediaBox` with four plain numbers counts, also in a comment, in
//! an object that no page uses and in an object stream, which it unpacks where
//! it stands. Other boxes, `/Rotate`, `/UserUnit` and references to an array
//! or a number do not count.
use flate2::bufread::ZlibDecoder;
use folio_core::{model::DiagnosticCode, resource::ConversionContext};
use std::{io::Read, ops::Range};

/// How deep object streams may stand in each other. In sound files they do not.
const MAX_DEPTH: usize = 8;
/// What opening a stream costs, however short it is: the decoder has a window.
const OPENING: usize = 16 << 10;
/// The work that every image has for itself, whatever the others need: this and
/// `FREE_PER_BYTE` for its bytes. It is enough for each of 1591 PDF files that
/// were measured; the most that one of them needs is 638 182.
const FREE: usize = 64 << 10;
const FREE_PER_BYTE: usize = 8;
const MOST_PER_IMAGE: usize = 8 << 20;
/// A page this large is no page, and OpenDocument has no way to write a length
/// with an exponent, which Pandoc uses from here on.
const TOO_LARGE: f64 = 1e7;
/// A page with sides that differ more is no page, and scaled to the width of
/// the text it has no height. A thin line can well have a ratio of 1000.
const MOST_ASPECT_RATIO: f64 = 1e4;

/// The bytes that may be read and written to measure the PDF images of a
/// document, beyond what each has for itself.
pub(crate) struct Budget {
    shared: usize,
    has_run_out: bool,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            shared: 32 << 20,
            has_run_out: false,
        }
    }
}

impl Budget {
    /// For the formats in which Pandoc says nothing about an unknown size: say
    /// so if the image that was just measured may well have one.
    pub(crate) fn warn_if_run_out(&mut self, source: &str, context: &mut ConversionContext) {
        if self.take_has_run_out() {
            let name = if source.len() > 200 { "data" } else { source };
            context.warn(
                DiagnosticCode::ResourceNotFound,
                format!(
                    "could not determine image size for {name}: too much work to unpack the PDF"
                ),
                None,
            );
        }
    }

    /// The same for the formats that tell of each unknown size themselves: a
    /// box that was found may not be the first one.
    pub(crate) fn warn_if_doubtful(
        &mut self,
        has_size: bool,
        source: &str,
        context: &mut ConversionContext,
    ) {
        if has_size {
            self.warn_if_run_out(source, context);
        }
        self.has_run_out = false;
    }

    /// Whether the work for an image measured since the last call was too much
    /// to look at all of it.
    fn take_has_run_out(&mut self) -> bool {
        std::mem::take(&mut self.has_run_out)
    }
}

/// The work left for one image.
struct Work {
    left: usize,
    has_run_out: bool,
}

impl Work {
    fn new(left: usize) -> Self {
        Self {
            left,
            has_run_out: false,
        }
    }

    fn charge(&mut self, amount: usize) -> Option<()> {
        match self.left.checked_sub(amount) {
            Some(left) => self.left = left,
            None => {
                self.left = 0;
                self.has_run_out = true;
                return None;
            }
        }
        Some(())
    }
}

pub(crate) fn is_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF")
}

/// Width and height of the first media box, in points. The corners can stand
/// in any order; Pandoc writes negative sizes for some of them.
pub(crate) fn page_size(bytes: &[u8], budget: &mut Budget) -> Option<(f64, f64)> {
    let own = bytes
        .len()
        .saturating_mul(FREE_PER_BYTE)
        .saturating_add(FREE);
    let limit = own.saturating_add(budget.shared).min(MOST_PER_IMAGE);
    let mut work = Work::new(limit);
    let corners = first_media_box(bytes, &mut work, 0);
    budget.shared -= (limit - work.left).saturating_sub(own);
    budget.has_run_out |= work.has_run_out;
    let [left, bottom, right, top] = corners?;
    let (width, height) = ((right - left).abs(), (top - bottom).abs());
    let (short, long) = (width.min(height), width.max(height));
    // Each side by itself, because `min` and `max` pass over a side that is no
    // number: the difference of two corners that are both too large.
    let is_side = |side: f64| side > 0.0 && side < TOO_LARGE;
    let is_page = is_side(width) && is_side(height) && long / short <= MOST_ASPECT_RATIO;
    is_page.then_some((width, height))
}

/// After an object stream without a box the search goes on behind it. Only if
/// there is no box there, the bytes that were passed over count, from the last
/// such stream to the first.
fn first_media_box(bytes: &[u8], work: &mut Work, depth: usize) -> Option<[f64; 4]> {
    let mut streams = None;
    let mut passed_over = Vec::new();
    let mut at = 0;
    while let Some(slash) = find(bytes, at, bytes.len(), b'/') {
        at = slash + 1;
        match token(bytes, slash) {
            Some(Token::MediaBox(corners)) => return Some(corners),
            Some(Token::ObjectStream(end)) if depth < MAX_DEPTH => {
                let streams = streams.get_or_insert_with(|| Streams::of(bytes, work));
                if let Some(stream) = streams.first_after(end) {
                    let corners = box_in_stream(&bytes[stream.clone()], work, depth);
                    if corners.is_some() {
                        return corners;
                    }
                    passed_over.push(at..stream.end);
                    at = stream.end;
                }
            }
            _ => {}
        }
    }
    // Nothing behind these ranges has a box, so there is no need to leave them.
    for range in passed_over.into_iter().rev() {
        at = range.start;
        while let Some(slash) = find(bytes, at, range.end, b'/') {
            at = slash + 1;
            let corners = match token(bytes, slash) {
                Some(Token::MediaBox(corners)) => Some(corners),
                Some(Token::ObjectStream(end)) => streams
                    .as_mut()
                    .and_then(|streams| streams.first_after(end))
                    .and_then(|stream| box_in_stream(&bytes[stream], work, depth)),
                None => None,
            };
            if corners.is_some() {
                return corners;
            }
        }
    }
    None
}

fn box_in_stream(stream: &[u8], work: &mut Work, depth: usize) -> Option<[f64; 4]> {
    first_media_box(&unpack(stream, work)?, work, depth + 1)
}

fn find(bytes: &[u8], from: usize, to: usize, wanted: u8) -> Option<usize> {
    let found = bytes[from..to].iter().position(|byte| *byte == wanted)?;
    Some(from + found)
}

enum Token {
    MediaBox([f64; 4]),
    /// The dictionary of an object stream says so, up to this place.
    ObjectStream(usize),
}

fn token(bytes: &[u8], at: usize) -> Option<Token> {
    let rest = &bytes[at..];
    if let Some(rest) = rest.strip_prefix(b"/MediaBox") {
        return corners(rest).map(Token::MediaBox);
    }
    let rest = skip_space(rest.strip_prefix(b"/Type")?).strip_prefix(b"/ObjStm")?;
    Some(Token::ObjectStream(bytes.len() - rest.len()))
}

/// The data of all streams that have an end, the last one first.
struct Streams(Vec<Range<usize>>);

impl Streams {
    /// None if there are too many of them.
    fn of(bytes: &[u8], work: &mut Work) -> Self {
        const KEYWORD: &[u8] = b"stream";
        // A vector that grows has the room twice.
        const COST: usize = 2 * size_of::<Range<usize>>();
        let is_line_end = |at: usize| matches!(bytes.get(at), Some(b'\r' | b'\n'));
        let mut streams = Vec::new();
        let mut end = None;
        let mut before = bytes.len();
        while let Some(at) = bytes[..before].iter().rposition(|byte| *byte == b's') {
            before = at;
            if !bytes[at..].starts_with(KEYWORD) {
                continue;
            }
            let start = at + KEYWORD.len();
            if bytes[..at].ends_with(b"end") {
                end = Some(at - 3);
            } else if let Some(end) = end
                && at > 0
                && is_line_end(at - 1)
                && is_line_end(start)
            {
                if work.charge(COST).is_none() {
                    return Self(Vec::new());
                }
                streams.push(start..end);
            }
        }
        Self(streams)
    }

    /// The first stream after this place. Each is given only once, so that many
    /// object streams without data of their own do not unpack the same data.
    fn first_after(&mut self, place: usize) -> Option<Range<usize>> {
        let count = self.0.partition_point(|stream| stream.start > place);
        let stream = self.0[..count].last_mut()?;
        let given = std::mem::replace(&mut stream.end, stream.start);
        (stream.start < given).then_some(stream.start..given)
    }
}

/// The unpacked data, if all of it is sound. Bytes after its end do not matter.
fn unpack(stream: &[u8], work: &mut Work) -> Option<Vec<u8>> {
    work.charge(OPENING)?;
    let line_ends = stream
        .iter()
        .take_while(|byte| matches!(byte, b'\r' | b'\n'));
    let stream = &stream[line_ends.count()..];
    let readable = stream.len().min(work.left);
    let mut decoder = ZlibDecoder::new(&stream[..readable]);
    let mut objects = Vec::new();
    // One byte more than allowed tells that there is too much.
    let result = decoder
        .by_ref()
        .take(work.left as u64 + 1)
        .read_to_end(&mut objects);
    let read = decoder.total_in() as usize;
    let is_cut = readable < stream.len() && read >= readable && result.is_err();
    work.charge(objects.len() + read + usize::from(is_cut))?;
    result.is_ok().then_some(objects)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t'..=b'\r')
}

fn skip_space(bytes: &[u8]) -> &[u8] {
    let space = bytes.iter().take_while(|byte| is_space(**byte)).count();
    &bytes[space..]
}

/// An array of four numbers without signs. Pandoc drops their fractions.
fn corners(bytes: &[u8]) -> Option<[f64; 4]> {
    let mut rest = skip_space(skip_space(bytes).strip_prefix(b"[")?);
    let mut corners = [0.0; 4];
    for (index, corner) in corners.iter_mut().enumerate() {
        if index > 0 {
            let next = skip_space(rest);
            if next.len() == rest.len() {
                return None;
            }
            rest = next;
        }
        (*corner, rest) = number(rest)?;
    }
    skip_space(rest).starts_with(b"]").then_some(corners)
}

fn number(bytes: &[u8]) -> Option<(f64, &[u8])> {
    let digits = |bytes: &[u8]| {
        bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let mut length = digits(bytes);
    if length == 0 {
        return None;
    }
    if bytes.get(length) == Some(&b'.') {
        let fraction = digits(&bytes[length + 1..]);
        if fraction == 0 {
            return None;
        }
        length += 1 + fraction;
    }
    let number: f64 = std::str::from_utf8(&bytes[..length]).ok()?.parse().ok()?;
    Some((number.trunc(), &bytes[length..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linear_time::assert_linear;
    use flate2::{Compression, write::ZlibEncoder};
    use std::{io::Write, time::Duration};

    const BOX: &[u8] = b"/MediaBox [0 0 30 15]";

    fn pack(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn object_stream(data: &[u8]) -> Vec<u8> {
        [
            b"1 0 obj\n<< /Type /ObjStm >>\nstream\n",
            data,
            b"\nendstream\nendobj\n",
        ]
        .concat()
    }

    fn size(parts: &[&[u8]]) -> Option<(f64, f64)> {
        page_size(
            &[b"%PDF-1.5\n", &parts.concat()[..]].concat(),
            &mut Budget::default(),
        )
    }

    #[test]
    fn the_first_media_box_with_plain_numbers_counts() {
        for (text, expected) in [
            ("/MediaBox[10 20 40 35]", Some((30.0, 15.0))),
            ("/MediaBox\r\n[ 0\t0\n30.9 15.2 ]", Some((30.0, 15.0))),
            ("/MediaBox [1.9 1.9 3.9 3.9]", Some((2.0, 2.0))),
            ("/MediaBox [0 0 1 2] /MediaBox [0 0 3 4]", Some((1.0, 2.0))),
            ("/MediaBox [-1 0 1 2] /MediaBox [0 0 3 4]", Some((3.0, 4.0))),
            ("/MediaBox 4 0 R /MediaBox [0 0 3 4]", Some((3.0, 4.0))),
            ("% /MediaBox [0 0 3 4]", Some((3.0, 4.0))),
            (
                "/CropBox [0 0 1 2] /Rotate 90 /UserUnit 2 /MediaBox [0 0 3 4]",
                Some((3.0, 4.0)),
            ),
            ("/MediaBox [30 15 0 0]", Some((30.0, 15.0))),
            ("/MediaBox [0 0 0 15]", None),
            ("/MediaBox [0 0 30]", None),
            ("/MediaBox [0 0 30 15 7]", None),
            ("/MediaBox [0 0 30 15", None),
            ("/MediaBox [0 0 30. 15]", None),
            ("/MediaBox [0 0 .5 15]", None),
            ("/MediaBox [0 0 30.5.6 15]", None),
            ("/MediaBox [0 0 % 30 15]", None),
            ("/MediaBoxes [0 0 30 15]", None),
            ("/CropBox [0 0 30 15]", None),
            ("", None),
        ] {
            assert_eq!(size(&[text.as_bytes()]), expected, "{text}");
        }
        assert_eq!(
            size(&[b"/MediaBox [0 0 9999999 15]"]),
            None,
            "a ratio over 10000"
        );
        assert_eq!(
            size(&[b"/MediaBox [0 0 9999999 1000]"]),
            Some((9_999_999.0, 1000.0))
        );
        assert_eq!(size(&[b"/MediaBox [0 0 1 10000]"]), Some((1.0, 10_000.0)));
        assert_eq!(size(&[b"/MediaBox [0 0 1 10001]"]), None);
        assert_eq!(size(&[b"/MediaBox [0 0 1500 10000000]"]), None);
        let endless = format!("/MediaBox [0 0 1{} 15]", "0".repeat(400));
        assert_eq!(size(&[endless.as_bytes()]), None);
        let far = format!("1{}", "0".repeat(400));
        for corners in [format!("{far} 0 {far} 15"), format!("0 {far} 15 {far}")] {
            assert_eq!(size(&[format!("/MediaBox [{corners}]").as_bytes()]), None);
        }
    }

    #[test]
    fn object_streams_are_unpacked_where_they_stand() {
        let packed = object_stream(&pack(BOX));
        let other = b"/MediaBox [0 0 7 8]\n";
        assert_eq!(size(&[&packed, other]), Some((30.0, 15.0)));
        assert_eq!(size(&[other, &packed]), Some((7.0, 8.0)));
        let empty = object_stream(&pack(b"<< >>"));
        assert_eq!(size(&[&empty, &packed]), Some((30.0, 15.0)));
        // The search goes on behind a stream without a box, and only then in it.
        let passed = [&b"/Type /ObjStm "[..], other, &empty[..]].concat();
        assert_eq!(size(&[&passed, BOX]), Some((30.0, 15.0)));
        assert_eq!(size(&[&passed, &passed]), Some((7.0, 8.0)));
        assert_eq!(size(&[&passed]), Some((7.0, 8.0)));
        let trailing = object_stream(&[&pack(BOX)[..], b"rest"].concat());
        assert_eq!(size(&[&trailing]), Some((30.0, 15.0)));
        let nested = object_stream(&pack(&packed));
        assert_eq!(size(&[&nested]), Some((30.0, 15.0)));
        // Only object streams are looked into.
        let form = b"<< /Type /XObject >>\nstream\n";
        assert_eq!(size(&[form, &pack(BOX), b"\nendstream"]), None);
    }

    #[test]
    fn a_damaged_object_stream_gives_nothing() {
        let packed = pack(BOX);
        for length in 0..packed.len() {
            assert_eq!(size(&[&object_stream(&packed[..length])]), None);
        }
        let mut wrong_sum = packed.clone();
        *wrong_sum.last_mut().unwrap() ^= 1;
        assert_eq!(size(&[&object_stream(&wrong_sum)]), None);
        let without_end = [b"/Type /ObjStm\nstream\n", &packed[..]].concat();
        assert_eq!(size(&[&without_end]), None);
    }

    #[test]
    fn unpacking_is_limited() {
        let mut data = BOX.to_vec();
        for depth in 0..=MAX_DEPTH {
            // Spaces keep the encoder from storing the data as they are.
            data.extend([b' '; 1000]);
            data = object_stream(&pack(&data));
            let expected = (depth < MAX_DEPTH).then_some((30.0, 15.0));
            assert_eq!(size(&[&data]), expected, "{depth}");
        }
        let mut bomb = vec![b' '; 64 << 20];
        bomb.extend(BOX);
        let bomb = object_stream(&pack(&bomb));
        assert!(bomb.len() < 100_000);
        assert_eq!(size(&[&bomb]), None);
        // The rest of the file is still searched, but another box may come first.
        assert_eq!(size(&[&bomb, BOX]), Some((30.0, 15.0)));
    }

    /// A small file whose object stream holds many more openings than fit.
    fn openings(end: &[u8]) -> Vec<u8> {
        let inner = b"/Type /ObjStm\nstream\n".repeat(50_000);
        let file = object_stream(&pack(&[&inner, &b"\nendstream\n"[..], end].concat()));
        assert!(file.len() < 5_000);
        [b"%PDF-1.5\n", &file[..]].concat()
    }

    #[test]
    fn opening_streams_is_charged() {
        // The outer stream is sound: a box behind all the openings is found.
        let mut budget = Budget::default();
        let size = page_size(&openings(BOX), &mut budget);
        assert_eq!(size, Some((30.0, 15.0)));
        assert!(!budget.take_has_run_out());
        assert_eq!(page_size(&openings(b""), &mut budget), None);
        assert!(budget.take_has_run_out());
        assert!(!budget.take_has_run_out());
    }

    #[test]
    fn an_ordinary_image_is_measured_after_costly_ones() {
        let marks = [
            b"/Type /ObjStm ",
            &b"\nstream".repeat(1 << 20)[..],
            b"\nendstream",
        ]
        .concat();
        let bomb = object_stream(&pack(&vec![b' '; 16 << 20]));
        let costly = [
            openings(b""),
            [b"%PDF-1.5\n", &object_stream(&pack(&marks))[..]].concat(),
            [b"%PDF-1.5\n", &bomb[..]].concat(),
            [b"%PDF-1.5\n", &bomb[..], &vec![b' '; 1 << 20]].concat(),
        ];
        let sound = [b"%PDF-1.5\n", &object_stream(&pack(BOX))[..]].concat();
        let mut budget = Budget::default();
        for _ in 0..5 {
            for file in &costly {
                assert_eq!(page_size(file, &mut budget), None);
                assert!(budget.take_has_run_out());
                assert_eq!(page_size(&sound, &mut budget), Some((30.0, 15.0)));
            }
        }
        assert_eq!(budget.shared, 0);
        // A damaged or an empty file does not count as too much work.
        assert_eq!(page_size(&sound[..sound.len() - 25], &mut budget), None);
        assert_eq!(page_size(b"%PDF-1.5\n", &mut budget), None);
        assert!(!budget.take_has_run_out());
    }

    #[test]
    fn changed_and_cut_files_do_not_panic() {
        let file = [
            b"%PDF-1.5\n",
            &object_stream(&pack(b"<< >>"))[..],
            &object_stream(&pack(&object_stream(&pack(BOX)))),
            b"/MediaBox [1 2 3.5 4]\n",
        ]
        .concat();
        let mut state = 1u64;
        let mut random = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as usize % limit
        };
        for _ in 0..20_000 {
            let mut changed = file.clone();
            for _ in 0..=random(4) {
                let (at, from) = (random(changed.len()), random(file.len()));
                match random(4) {
                    0 => changed[at] = random(256) as u8,
                    1 => changed.truncate(at + 1),
                    2 => drop(changed.remove(at.min(changed.len() - 2) + 1)),
                    _ => changed.extend_from_slice(&file[from..]),
                }
                if changed.len() < 2 {
                    changed.extend(b"%PDF");
                }
            }
            page_size(&changed, &mut Budget::default());
        }
        for length in 0..file.len() {
            page_size(&file[..length], &mut Budget::default());
        }
    }

    #[test]
    fn time_grows_with_the_file() {
        let bomb = object_stream(&pack(&vec![b' '; 1 << 20]));
        let stored = b"/Type /ObjStm\nstream\n\x78\x01\x00\xff\xff\x00\x00";
        for (name, part) in [
            ("types", &b"/Type /ObjStm "[..]),
            ("types and streams", b"/Type /ObjStm\nstream\n"),
            ("empty streams", b"/Type /ObjStm\nstream\nendstream\n"),
            ("streams", b"\nstream\n"),
            ("spaces", b"/Type                      "),
            ("boxes", b"/MediaBox [0 0 1 1 "),
            ("slashes", b"/"),
            ("digits", b"1"),
            ("line ends", b"\n"),
            ("stored blocks", stored),
            ("bombs", &bomb),
            ("packed openings", &openings(b"")),
        ] {
            for start in [&b""[..], b"/MediaBox [", b"/Type /ObjStm\nstream\n"] {
                for end in [&b""[..], b"\nendstream\n"] {
                    assert_linear(name, 1 << 20, Duration::from_secs(3), |size_limit| {
                        let repeated = part.repeat(size_limit / part.len());
                        assert_eq!(size(&[start, &repeated, end]), None);
                    });
                }
            }
        }
    }
}
