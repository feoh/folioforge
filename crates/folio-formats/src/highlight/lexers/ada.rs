//! Ada.
use super::TokenKind::{
    Character, Comment, Extension, Float, Keyword, Normal, Number, Operator, RegionMarker, String,
    Type,
};
use super::table::{Go, Grammar, context, embed, first, line_comment, look, rule, words};
use super::{Lexer, TokenKind};

pub(super) static ADA: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            first("--  (?:BEGIN|END).*", RegionMarker),
            rule("--", Comment).enter("line comment"),
            rule(r"(?i)\bend\s+(?:case|if|loop|record|select)\b", Keyword),
            words(
                Keyword,
                "abort abs abstract accept access aliased all and array at begin body case \
                 constant declare delay delta digits do else elsif end entry exception exit for \
                 function generic goto if in interface is limited loop mod new not null of or \
                 others out overriding package pragma private procedure protected raise range \
                 record rem renames requeue return reverse select separate some subtype \
                 synchronized tagged task terminate then type until use when while with xor",
            ),
            words(
                Extension,
                "all_calls_remote assert assertion_policy asynchronous atomic atomic_components \
                 attach_handler convention detect_blocking discard_names elaborate elaborate_all \
                 elaborate_body export import inline inspection_point interrupt_handler \
                 interrupt_priority linker_options list locking_policy no_return \
                 normalize_scalars optimize pack page partition_elaboration_policy \
                 preelaborable_initialization preelaborate priority \
                 priority_specific_dispatching profile pure queuing_policy relative_deadline \
                 remote_call_interface remote_types restrictions reviewable shared_passive \
                 storage_size suppress task_dispatching_policy unchecked_union unsuppress \
                 volatile volatile_components",
            ),
            words(
                Type,
                "boolean character float integer long_float long_integer long_long_float \
                 long_long_integer short_float short_integer string wide_character wide_string \
                 wide_wide_character wide_wide_string",
            ),
            rule("'.'", Character),
            rule("\"[^\"]*\"?", String),
            look(r"\b(?:[2-9]|1[0-6])#", Go::Enter("number with a base")),
            rule(r"\b\d+(?:_\d+)*#", Normal),
            rule(r"\b\d+(?:_\d+)*\.\d+(?:_\d+)*", Float).enter("exponent"),
            rule(r"\b\d+(?:_\d+)*(?:[eE][-+]?\d+(?:_\d+)*)?", Number),
            rule(r"[!%&()*+,./:<=>|-]", Operator),
        ],
    ),
    context(
        "number with a base",
        Normal,
        &[embed(based_length, based_number).leave()],
    )
    .otherwise(Go::Leave(1)),
    context(
        "exponent",
        Normal,
        &[rule(r"[eE][-+]?\d+(?:_\d+)*", Number).leave()],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    line_comment("line comment"),
])
.ignores_case();

/// The parts of a number with a base: the lengths of the base with its mark, of
/// the digits after it, of the mark that ends them and of an exponent. The digits
/// of a base above ten cannot be grouped.
fn based(text: &str) -> Option<[usize; 4]> {
    let mark = text.find('#').filter(|mark| *mark <= 2)?;
    let base = text[..mark].parse::<u32>().ok()?;
    let digits = &text[mark + 1..];
    let mut length = 0;
    let mut has_point = false;
    let mut characters = digits.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        let is_followed = (characters.peek()).is_some_and(|(_, next)| next.is_digit(base));
        match character {
            _ if character.is_digit(base) => length = index + 1,
            '_' if base <= 10 && length > 0 && is_followed => {}
            '.' if !has_point && length > 0 && is_followed => has_point = true,
            _ => break,
        }
    }
    let Some(after) = digits[length..].strip_prefix('#').filter(|_| length > 0) else {
        return Some([mark + 1, length, 0, 0]);
    };
    let count = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let exponent = after.strip_prefix(['e', 'E']).map_or(0, |after| {
        let unsigned = after.strip_prefix(['+', '-']).unwrap_or(after);
        match count(unsigned) {
            0 => 0,
            digits => after.len() - unsigned.len() + digits + 1,
        }
    });
    Some([mark + 1, length, 1, exponent])
}

fn based_length(text: &str) -> usize {
    based(text).map_or(0, |parts| parts.iter().sum())
}

fn based_number(lexer: &mut Lexer<'_>) {
    let Some([base, digits, mark, exponent]) = based(lexer.rest()) else {
        return;
    };
    lexer.take(TokenKind::BaseN, base);
    let kind = if lexer.rest()[..digits].contains('.') {
        TokenKind::Float
    } else {
        TokenKind::Number
    };
    lexer.take(kind, digits);
    lexer.take(TokenKind::BaseN, mark);
    lexer.take(TokenKind::Number, exponent);
}
