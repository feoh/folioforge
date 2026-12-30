//! Places in the source, as the warnings of the readers name them.

use folio_core::resource::ConversionContext;

/// The name of a text, or of the several inputs that it is made of.
#[derive(Clone)]
pub(crate) struct SourceName {
    /// The first line, from 0, and the name of each input. Standard input has
    /// none.
    inputs: Vec<(usize, String)>,
}

impl SourceName {
    pub(crate) fn of_input(context: &ConversionContext) -> Self {
        Self {
            inputs: context.named_inputs(),
        }
    }

    pub(crate) fn of_file(path: impl Into<String>) -> Self {
        Self {
            inputs: vec![(0, path.into())],
        }
    }

    /// The name of a part of the text that is read by itself, such as a list
    /// item: Pandoc counts the lines from its start.
    pub(crate) fn of_chunk(&self, first_line: usize) -> Self {
        let (_, name) = self.input(first_line);
        Self::of_file(format!("{name}_chunk"))
    }

    /// The name for a part whose lines count from its start.
    pub(crate) fn of_part(&self, first_line: usize) -> Self {
        Self::of_file(self.input(first_line).1)
    }

    fn input(&self, line: usize) -> (usize, &str) {
        self.inputs
            .iter()
            .rev()
            .find(|(first, _)| *first <= line)
            .map_or((0, ""), |(first, name)| (*first, name))
    }

    /// A place whose line and column count from 0.
    pub(crate) fn place(&self, line: usize, column: usize) -> String {
        let (first, name) = self.input(line);
        let space = if name.is_empty() { "" } else { " " };
        format!(
            "{name}{space}line {} column {}",
            line - first + 1,
            column + 1
        )
    }
}

/// Counts the lines before places of a text, going on from the last one.
#[derive(Default)]
pub(crate) struct LineCounter {
    /// Index of the last place and the lines before it.
    last: (usize, usize),
}

impl LineCounter {
    pub(crate) fn lines_before(&mut self, text: &[char], at: usize) -> usize {
        let (last, lines) = self.last;
        let between = &text[last.min(at)..last.max(at)];
        let between = between.iter().filter(|ch| **ch == '\n').count();
        let lines = if at < last {
            lines - between
        } else {
            lines + between
        };
        self.last = (at, lines);
        self.last.1
    }
}

/// What Pandoc says of an included file that cannot be read.
pub(crate) fn missing_include(path: &str, place: &str) -> String {
    format!("Could not load include file {path} at {place}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_name_the_input_and_count_from_its_start() {
        let inputs = vec![(0, "a.rst".to_owned()), (3, String::new())];
        let source = SourceName { inputs };
        assert_eq!(source.place(2, 0), "a.rst line 3 column 1");
        assert_eq!(source.place(4, 6), "line 2 column 7");
        let chunk = source.of_chunk(1).of_chunk(0);
        assert_eq!(chunk.place(0, 0), "a.rst_chunk_chunk line 1 column 1");
    }

    #[test]
    fn lines_are_counted_forward_and_backward() {
        let text: Vec<char> = "a\nb\n\nc".chars().collect();
        let mut counter = LineCounter::default();
        let count = [2, 5, 0, 4].map(|at| counter.lines_before(&text, at));
        assert_eq!(count, [1, 3, 0, 2]);
    }
}
