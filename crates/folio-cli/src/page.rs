//! Options that shape HTML pages and the other template-based formats.

use folio_formats::registry::{EmailObfuscation, FormatOptions};
use std::ffi::OsString;

pub(super) const HELP: &[&str] = &[
    "      --id-prefix TEXT    Put TEXT before identifiers in HTML, DocBook, JATS and TEI output",
    "      --email-obfuscation METHOD  Hide mail addresses in HTML: none, javascript or references",
    "      --html-q-tags       Mark quotations up as <q> elements in HTML",
];

#[derive(Default)]
pub(super) struct PageArguments {
    identifier_prefix: String,
    email_obfuscation: EmailObfuscation,
    html_q_tags: bool,
}

/// The option an argument names, and a value given in the same argument.
fn option_name(argument: &str) -> Option<(&'static str, Option<&str>)> {
    let (name, value) = match argument.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (argument, None),
    };
    ["--id-prefix", "--email-obfuscation", "--html-q-tags"]
        .into_iter()
        .find(|known| *known == name)
        .map(|known| (known, value))
}

impl PageArguments {
    /// Read the option at `index`, and move `index` to its last argument.
    /// Returns whether it was one of these options.
    pub(super) fn parse(&mut self, args: &[OsString], index: &mut usize) -> Result<bool, String> {
        let Some((name, value)) = args[*index].to_str().and_then(option_name) else {
            return Ok(false);
        };
        if name == "--html-q-tags" {
            self.html_q_tags = match value {
                None | Some("true") => true,
                Some("false") => false,
                Some(_) => {
                    return Err(format!("Argument of {name} must be either true or false"));
                }
            };
            return Ok(true);
        }
        let value = match value {
            Some(value) => OsString::from(value),
            None => {
                *index += 1;
                args.get(*index)
                    .cloned()
                    .ok_or_else(|| format!("option {name} requires a value"))?
            }
        };
        let text = value
            .into_string()
            .map_err(|_| format!("value of {name} is not UTF-8"))?;
        match name {
            "--id-prefix" => self.identifier_prefix = text,
            _ => {
                self.email_obfuscation = match text.as_str() {
                    "none" => EmailObfuscation::None,
                    "javascript" => EmailObfuscation::JavaScript,
                    "references" => EmailObfuscation::References,
                    _ => {
                        return Err(format!(
                            "Argument of {name} must be references, javascript, or none"
                        ));
                    }
                };
            }
        }
        Ok(true)
    }

    pub(super) fn apply(&self, options: &mut FormatOptions) {
        options
            .identifier_prefix
            .clone_from(&self.identifier_prefix);
        options.email_obfuscation = self.email_obfuscation;
        options.html_q_tags = self.html_q_tags;
    }
}

#[cfg(test)]
mod tests {
    use super::PageArguments;
    use folio_formats::registry::EmailObfuscation;
    use std::ffi::OsString;

    fn parse(args: &[&str]) -> Result<PageArguments, String> {
        let args = args.iter().map(OsString::from).collect::<Vec<_>>();
        let mut parsed = PageArguments::default();
        let mut index = 0;
        while index < args.len() {
            assert!(parsed.parse(&args, &mut index)?);
            index += 1;
        }
        Ok(parsed)
    }

    #[test]
    fn values_follow_or_are_attached() {
        let parsed = parse(&[
            "--id-prefix",
            "x-",
            "--email-obfuscation=references",
            "--html-q-tags",
        ])
        .expect("valid options");
        assert_eq!(parsed.identifier_prefix, "x-");
        assert_eq!(parsed.email_obfuscation, EmailObfuscation::References);
        assert!(parsed.html_q_tags);
    }

    #[test]
    fn unknown_methods_and_missing_values_are_errors() {
        assert!(parse(&["--email-obfuscation=rot13"]).is_err());
        assert!(parse(&["--id-prefix"]).is_err());
        assert!(parse(&["--html-q-tags=maybe"]).is_err());
    }
}
