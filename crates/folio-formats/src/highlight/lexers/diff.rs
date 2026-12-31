//! Differences between files.
use super::{Lexer, TokenKind};

/// Which part of a list of differences a line is in. Rules of a language that borrows
/// this one count only outside all of them.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Part {
    Outside,
    /// After the line of a change, with no names of files before it. It never ends.
    Change,
    /// The same after a line of stars.
    StarredChange,
    /// In its new lines, after such as `--- 1,2 ----`.
    NewLines,
    /// After the names of files.
    File,
    ChangeOfFile,
    StarredChangeOfFile,
    NewLinesOfFile,
    /// After a command.
    Command,
    ChangeOfCommand,
}

/// Take the lines of a list of differences. Where the text goes on in a line, `is_line`
/// is false, and the rest of that line is plain.
pub(super) fn run(lexer: &mut Lexer<'_>, is_line: bool) {
    let mut part = Part::Outside;
    let mut start = 0;
    if !is_line {
        lexer.take(TokenKind::Normal, lexer.line_length());
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        let (kind, next) = self::line(line, part);
        if part == Part::Outside {
            start = lexer.position;
        }
        lexer.take(kind, line.len());
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
        if part != Part::Outside && next == Part::Outside {
            lexer.enclose(start);
        }
        part = next;
    }
    if part != Part::Outside {
        lexer.enclose(start);
    }
}

/// The kind of a line, and the part that the next one is in.
fn line(line: &str, part: Part) -> (TokenKind, Part) {
    use Part::{
        Change, ChangeOfCommand, ChangeOfFile, Command, File, NewLines, NewLinesOfFile, Outside,
        StarredChange, StarredChangeOfFile,
    };
    let is_change =
        line.starts_with("@@") || line.starts_with(|first: char| first.is_ascii_digit());
    let is_stars = !line.is_empty() && line.bytes().all(|byte| byte == b'*');
    let is_command = line.starts_with("diff");
    let is_rule = line.starts_with("====");
    let is_only = (line.strip_prefix("Only in ")).is_some_and(|names| names.contains(':'));
    let is_first_file = line.starts_with("***") && !is_stars;
    let is_other_file = line.starts_with("---");

    // Some lines end a change and then count as if it had not been there.
    let ends_change =
        is_command || is_rule || is_only || line.starts_with("***") || line.starts_with("Index:");
    let is_starred = matches!(part, StarredChange | StarredChangeOfFile);
    if is_starred && is_range(line) {
        let next = match part {
            StarredChange if is_other_file => NewLines,
            StarredChangeOfFile if is_other_file => NewLinesOfFile,
            part => part,
        };
        return (TokenKind::Type, next);
    }
    let part = match part {
        ChangeOfFile if ends_change => File,
        StarredChangeOfFile | NewLinesOfFile if ends_change || is_change => File,
        ChangeOfCommand if ends_change => Command,
        part => part,
    };

    if is_change {
        let next = match part {
            Outside | StarredChange | NewLines => Change,
            File => ChangeOfFile,
            Command => ChangeOfCommand,
            part => part,
        };
        return (TokenKind::Type, next);
    }
    match part {
        Outside if is_stars => return (TokenKind::Type, StarredChange),
        File if is_stars => return (TokenKind::Type, StarredChangeOfFile),
        Command if matches!(line, "*" | "**") => return (TokenKind::Type, ChangeOfCommand),
        Command if is_only => return (TokenKind::Keyword, Outside),
        Command if is_stars || is_first_file || is_other_file || is_rule => {
            return (TokenKind::Type, Command);
        }
        Outside | Command if is_command => return (TokenKind::Keyword, Command),
        Outside if is_first_file || is_other_file => return (TokenKind::Keyword, File),
        Outside | File if is_first_file || is_command || is_rule || is_only => {
            return (TokenKind::Keyword, Outside);
        }
        _ => {}
    }
    let kind = if is_other_file {
        TokenKind::Keyword
    } else if line.starts_with("+++") {
        TokenKind::Type
    } else if line.starts_with(['+', '>'])
        || line.starts_with('!') && matches!(part, NewLines | NewLinesOfFile)
    {
        TokenKind::Variable
    } else if line.starts_with(['-', '<', '!']) {
        TokenKind::String
    } else {
        TokenKind::Normal
    };
    (kind, part)
}

/// Whether the line tells which lines a change is about, as in `*** 1,2 ****`.
fn is_range(line: &str) -> bool {
    [("*** ", " ****"), ("--- ", " ----")]
        .iter()
        .any(|(open, close)| {
            let lines = line.strip_prefix(open);
            lines.is_some_and(|lines| lines.ends_with(close))
        })
}
