//! Bounded source normalization for readers whose reference CLI expands tabs
//! across the complete XML text before parsing.

pub(crate) fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
    format: &str,
    limit: usize,
) -> Result<String, String> {
    if source.len() > limit {
        return Err(format!(
            "{format}: input exceeds the {} MiB reader limit",
            limit / (1024 * 1024)
        ));
    }
    if tab_stop == 0 {
        return Err(format!("{format}: tab stop must be greater than zero"));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut output = String::with_capacity(source.len());
    let mut column = 0usize;
    for ch in source.chars() {
        match ch {
            '\r' => continue,
            '\t' if preserve_tabs => output.push(ch),
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if width > limit.saturating_sub(output.len()) {
                    return Err(format!(
                        "{format}: normalized input exceeds the {} MiB reader limit",
                        limit / (1024 * 1024)
                    ));
                }
                output.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                output.push(ch);
                column = 0;
            }
            _ => {
                output.push(ch);
                column += 1;
            }
        }
        if output.len() > limit {
            return Err(format!(
                "{format}: normalized input exceeds the {} MiB reader limit",
                limit / (1024 * 1024)
            ));
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::normalize_source;

    #[test]
    fn normalization_is_bounded_and_honors_width_and_preservation() {
        assert_eq!(
            normalize_source("\u{feff}a\tb\r\n界\tx", 2, false, "xml", 1024).unwrap(),
            "a b\n界 x"
        );
        assert_eq!(
            normalize_source("a\tb", 4, true, "xml", 1024).unwrap(),
            "a\tb"
        );
        assert!(normalize_source("\ta", usize::MAX, false, "xml", 8).is_err());
        assert!(normalize_source("input too long", 4, false, "xml", 4).is_err());
        assert!(normalize_source("\ta", 0, false, "xml", 8).is_err());
    }
}
