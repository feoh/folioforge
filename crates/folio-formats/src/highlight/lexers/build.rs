//! Files that tell how to build something: Dockerfiles.
use super::TokenKind::{Comment, CommentVariable, Keyword, Normal, Operator, String};
use super::table::{Go, Grammar, context, embed, first, line_comment, look, rule};

/// The length of a command that goes on over lines which end with a backslash,
/// with the text of a here-document that it opens.
fn command_length(text: &str) -> usize {
    let mut length = 0;
    let mut here_end = None;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches('\n');
        length += content.len();
        if let Some(end) = here_end {
            if content.trim() == end {
                return length;
            }
        } else {
            here_end = here_document_end(content);
            if here_end.is_none() && !content.ends_with('\\') {
                return length;
            }
        }
        length += line.len() - content.len();
    }
    length
}

fn here_document_end(line: &str) -> Option<&str> {
    let (_, after) = line.split_once("<<")?;
    let after = after.trim_start_matches(['-', '"', '\'']);
    let end = after
        .find(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .unwrap_or(after.len());
    (end > 0).then(|| &after[..end])
}

pub(super) static DOCKERFILE: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("^(# *)(?:syntax|escape)=", Comment).enter("directive"),
            rule("#", Comment).enter("line comment"),
            first("(ONBUILD)\\s", Keyword),
            rule("\\b(ONBUILD)\\s", Keyword),
            first("(?:RUN|CMD|ENTRYPOINT)\\b", Keyword).enter("command"),
            rule("\\b(?:RUN|CMD|ENTRYPOINT)\\b", Keyword).enter("command"),
            rule("\\b(?:ADD|COPY|FROM|HEALTHCHECK)\\b", Keyword).enter("options"),
            rule(
                "\\b(?:ARG|ENV|EXPOSE|LABEL|MAINTAINER|SHELL|STOPSIGNAL|USER|VOLUME|WORKDIR|AS)\\b",
                Keyword,
            ),
            rule("\\\\$", Operator),
            rule("\"", String).enter("string"),
            rule("'", String).enter("raw string"),
        ],
    ),
    context(
        "options",
        Normal,
        &[
            rule("\\s+", Normal),
            rule("--[a-z][-a-z]*(?:=\\S*)?", Operator),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "command",
        Normal,
        &[
            rule("\\s+", Normal),
            rule("--[a-z][-a-z]*(?:=\\S*)?", Operator),
            look("\\[(?:\\s*[\"'\\]]|\\s*$)", Go::Leave(1)),
            embed(command_length, super::bash::run).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    context("string", String, &[rule("\"", String).leave()]),
    context("raw string", String, &[rule("'", String).leave()]),
    context(
        "directive",
        Comment,
        &[rule("\\S+", CommentVariable).swap("line comment")],
    ),
    line_comment("line comment"),
]);
