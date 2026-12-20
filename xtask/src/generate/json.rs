use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Text(String),
    Number(u64),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn text(value: &str) -> Self {
        Self::Text(value.to_owned())
    }

    pub(crate) fn object<const N: usize>(fields: [(&str, Json); N]) -> Self {
        Self::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    pub(crate) fn to_xcode(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        match self {
            Self::Text(value) => quote(value, out),
            Self::Number(value) => {
                let _ = write!(out, "{value}");
            }
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    separate(out, index, depth + 1);
                    item.write(out, depth + 1);
                }
                close(out, depth, items.is_empty(), ']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (index, (key, value)) in fields.iter().enumerate() {
                    separate(out, index, depth + 1);
                    quote(key, out);
                    out.push_str(" : ");
                    value.write(out, depth + 1);
                }
                close(out, depth, fields.is_empty(), '}');
            }
        }
    }
}

fn separate(out: &mut String, index: usize, depth: usize) {
    out.push_str(if index == 0 { "\n" } else { ",\n" });
    out.push_str(&"  ".repeat(depth));
}

fn close(out: &mut String, depth: usize, empty: bool, bracket: char) {
    if empty {
        out.push(' ');
    } else {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    }
    out.push(bracket);
}

fn quote(value: &str, out: &mut String) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            control if control.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::Json;

    #[test]
    fn objects_use_the_spaced_colon_that_xcode_writes() {
        let json = Json::object([("name", Json::text("Mac mini")), ("version", Json::Number(1))]);
        assert_eq!(
            json.to_xcode(),
            "{\n  \"name\" : \"Mac mini\",\n  \"version\" : 1\n}\n"
        );
    }

    #[test]
    fn arrays_nest_with_two_space_indentation() {
        let json = Json::object([(
            "images",
            Json::Array(vec![Json::object([("size", Json::text("16x16"))])]),
        )]);
        assert_eq!(
            json.to_xcode(),
            "{\n  \"images\" : [\n    {\n      \"size\" : \"16x16\"\n    }\n  ]\n}\n"
        );
    }

    #[test]
    fn quotes_backslashes_and_newlines_are_escaped() {
        assert_eq!(Json::text("a\"b\\c\nd").to_xcode(), "\"a\\\"b\\\\c\\nd\"\n");
    }

    #[test]
    fn empty_containers_close_on_the_same_line() {
        assert_eq!(Json::Object(Vec::new()).to_xcode(), "{ }\n");
    }
}
