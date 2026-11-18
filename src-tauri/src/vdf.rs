//! Minimal parser for Valve's text KeyValues format (.vdf / .acf files).

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Obj(Vec<(String, Value)>),
}

impl Value {
    /// Child value by key (case-insensitive, as Steam itself treats keys).
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(entries) => entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Value::Str(_) => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            Value::Obj(_) => None,
        }
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::str)
    }

    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Value::Obj(entries) => entries,
            Value::Str(_) => &[],
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Str(String),
    Open,
    Close,
}

fn tokenize(src: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = src.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            c if c.is_whitespace() => {
                chars.next();
            }
            '{' => {
                chars.next();
                tokens.push(Token::Open);
            }
            '}' => {
                chars.next();
                tokens.push(Token::Close);
            }
            '/' => {
                // `//` comment to end of line
                chars.next();
                if chars.peek() == Some(&'/') {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                }
            }
            '"' => {
                chars.next();
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        c => s.push(c),
                    }
                }
                tokens.push(Token::Str(s));
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                // Platform conditionals like [$WIN32] are ignored.
                if !(s.starts_with('[') && s.ends_with(']')) {
                    tokens.push(Token::Str(s));
                }
            }
        }
    }
    tokens
}

fn parse_obj(tokens: &mut std::iter::Peekable<std::vec::IntoIter<Token>>) -> Vec<(String, Value)> {
    let mut entries = Vec::new();
    while let Some(tok) = tokens.next() {
        match tok {
            Token::Close => break,
            Token::Open => {
                // Stray brace without a key: parse and discard.
                parse_obj(tokens);
            }
            Token::Str(key) => match tokens.next() {
                Some(Token::Str(v)) => entries.push((key, Value::Str(v))),
                Some(Token::Open) => entries.push((key, Value::Obj(parse_obj(tokens)))),
                Some(Token::Close) | None => break,
            },
        }
    }
    entries
}

/// Parses a document into an object holding its top-level keys.
pub fn parse(src: &str) -> Value {
    let mut tokens = tokenize(src).into_iter().peekable();
    Value::Obj(parse_obj(&mut tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_and_escapes() {
        let doc = parse(
            r#"
            "libraryfolders"
            {
                // comment
                "0"
                {
                    "path"  "C:\\Program Files (x86)\\Steam"
                    "apps" { "228980" "494061012" }
                }
                "1" { "path" "G:\\SteamLibrary" "flag" "1" [$WIN32] }
            }"#,
        );
        let lf = doc.get("LibraryFolders").unwrap();
        assert_eq!(lf.entries().len(), 2);
        assert_eq!(lf.get("0").unwrap().get_str("path"), Some(r"C:\Program Files (x86)\Steam"));
        assert_eq!(lf.get("0").unwrap().get("apps").unwrap().get_str("228980"), Some("494061012"));
        assert_eq!(lf.get("1").unwrap().get_str("flag"), Some("1"));
    }
}
