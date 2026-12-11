pub(super) fn markers(line: &str, begin: &str, end: &str) -> (usize, usize) {
    let mut begins = 0;
    let mut ends = 0;
    let mut index = 0;
    while index < line.len() {
        let tail = &line[index..];
        if tail.starts_with(begin) {
            begins += 1;
            index += begin.len();
            continue;
        }
        if tail.starts_with(end) {
            ends += 1;
            index += end.len();
            continue;
        }
        let ch = tail.chars().next().expect("index is inside the line");
        if ch == '%' {
            break;
        }
        if ch == '\\' {
            index += ch.len_utf8();
            if index < line.len() {
                let next = line[index..]
                    .chars()
                    .next()
                    .expect("index is inside the line");
                if next.is_ascii_alphabetic() {
                    while index < line.len() {
                        let next = line[index..]
                            .chars()
                            .next()
                            .expect("index is inside the line");
                        if !next.is_ascii_alphabetic() {
                            break;
                        }
                        index += next.len_utf8();
                    }
                } else {
                    index += next.len_utf8();
                }
            }
        } else {
            index += ch.len_utf8();
        }
    }
    (begins, ends)
}
