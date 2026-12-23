//! Citation abbreviations files: short forms by variable and long form.

use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Abbreviations {
    forms: HashMap<(String, String), String>,
}

impl Abbreviations {
    /// Read the `default` jurisdiction of an abbreviations file.
    pub fn parse(source: &[u8]) -> Result<Self, String> {
        let value: Value = serde_json::from_slice(source).map_err(|error| error.to_string())?;
        let variables = value
            .get("default")
            .and_then(Value::as_object)
            .ok_or("the file has no \"default\" object")?;
        let mut forms = HashMap::new();
        for (variable, entries) in variables {
            let entries = entries
                .as_object()
                .ok_or_else(|| format!("{variable} is not an object"))?;
            for (long, short) in entries {
                if let Some(short) = short.as_str() {
                    forms.insert((variable.clone(), normalized(long)), short.to_owned());
                }
            }
        }
        Ok(Self { forms })
    }

    pub(super) fn find(&self, variable: &str, long: &str) -> Option<&str> {
        self.forms
            .get(&(variable.to_owned(), normalized(long)))
            .map(String::as_str)
    }
}

/// Long forms are compared without regard to case or periods.
fn normalized(text: &str) -> String {
    text.to_lowercase().replace('.', "").trim().to_owned()
}
