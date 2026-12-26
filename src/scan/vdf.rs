use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Value::Object(entries) = self else {
            return None;
        };
        entries
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(value) => Some(value),
            Value::Object(_) => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(entries) => Some(entries),
            Value::String(_) => None,
        }
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn get_object(&self, key: &str) -> Option<&Value> {
        self.get(key).filter(|value| matches!(value, Value::Object(_)))
    }

    pub fn collect_named_strings(&self, name: &str, out: &mut Vec<String>) {
        let Value::Object(entries) = self else {
            return;
        };
        for (key, value) in entries {
            match value {
                Value::String(text) if key.eq_ignore_ascii_case(name) => out.push(text.clone()),
                Value::Object(_) => value.collect_named_strings(name, out),
                Value::String(_) => {}
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VdfError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for VdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for VdfError {}

#[derive(Clone, Debug)]
enum Token {
    Str(String),
    Open,
    Close,
}

pub fn parse(text: &str) -> Result<Value, VdfError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let tokens = tokenize(text)?;
    let mut parser = Parser { tokens, pos: 0 };
    let entries = parser.parse_entries(false, 1)?;
    Ok(Value::Object(entries))
}

fn tokenize(text: &str) -> Result<Vec<Token>, VdfError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut line = 1usize;

    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '{' {
            tokens.push(Token::Open);
            i += 1;
            continue;
        }
        if c == '}' {
            tokens.push(Token::Close);
            i += 1;
            continue;
        }
        if c == '"' {
            let start_line = line;
            i += 1;
            let mut value = String::new();
            let mut closed = false;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '"' {
                    closed = true;
                    i += 1;
                    break;
                }
                if ch == '\\' {
                    i += 1;
                    let Some(&escaped) = chars.get(i) else {
                        break;
                    };
                    match escaped {
                        'n' => value.push('\n'),
                        't' => value.push('\t'),
                        'r' => value.push('\r'),
                        '"' => value.push('"'),
                        '\\' => value.push('\\'),
                        other => {
                            value.push('\\');
                            value.push(other);
                        }
                    }
                    if escaped == '\n' {
                        line += 1;
                    }
                    i += 1;
                    continue;
                }
                if ch == '\n' {
                    line += 1;
                }
                value.push(ch);
                i += 1;
            }
            if !closed {
                return Err(VdfError {
                    line: start_line,
                    message: "unterminated quoted string".to_string(),
                });
            }
            tokens.push(Token::Str(value));
            continue;
        }
        let mut value = String::new();
        while i < chars.len() {
            let ch = chars[i];
            if ch.is_whitespace() || ch == '{' || ch == '}' || ch == '"' {
                break;
            }
            if ch == '/' && chars.get(i + 1) == Some(&'/') {
                break;
            }
            value.push(ch);
            i += 1;
        }
        if !value.is_empty() {
            tokens.push(Token::Str(value));
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn parse_entries(
        &mut self,
        expect_close: bool,
        open_line: usize,
    ) -> Result<Vec<(String, Value)>, VdfError> {
        let mut entries = Vec::new();
        loop {
            let Some(token) = self.next() else {
                if expect_close {
                    return Err(VdfError {
                        line: open_line,
                        message: "unterminated object; missing '}'".to_string(),
                    });
                }
                break;
            };
            match token {
                Token::Close => {
                    if expect_close {
                        break;
                    }
                    return Err(VdfError {
                        line: open_line,
                        message: "unexpected '}'".to_string(),
                    });
                }
                Token::Open => {
                    return Err(VdfError {
                        line: open_line,
                        message: "unexpected '{'; expected a key".to_string(),
                    });
                }
                Token::Str(key) => {
                    let Some(value_token) = self.next() else {
                        return Err(VdfError {
                            line: open_line,
                            message: format!("missing value for key '{key}'"),
                        });
                    };
                    match value_token {
                        Token::Str(value) => entries.push((key, Value::String(value))),
                        Token::Open => {
                            let nested = self.parse_entries(true, open_line)?;
                            entries.push((key, Value::Object(nested)));
                        }
                        Token::Close => {
                            return Err(VdfError {
                                line: open_line,
                                message: format!("missing value for key '{key}'"),
                            });
                        }
                    }
                }
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_new_library_folders() {
        let text = r#"
            "libraryfolders"
            {
                "0"
                {
                    "path"      "C:\\Program Files (x86)\\Steam"
                    "label"     ""
                    "apps"
                    {
                        "620" "12345"
                    }
                }
                "1"
                {
                    "path" "D:\\SteamLibrary"
                    "apps" { "440" "99" }
                }
            }
        "#;
        let doc = parse(text).unwrap();
        let folders = doc.get_object("libraryfolders").unwrap();
        let mut paths = Vec::new();
        folders.collect_named_strings("path", &mut paths);
        assert_eq!(
            paths,
            vec![
                r"C:\Program Files (x86)\Steam".to_string(),
                r"D:\SteamLibrary".to_string()
            ]
        );
    }

    #[test]
    fn parses_old_library_folders_and_app_manifest() {
        let old = r#"
            "LibraryFolders"
            {
                "TimeNextStatsReport" "123"
                "ContentStatsID" "-1"
                "1" "E:\\SteamLibrary"
            }
        "#;
        let doc = parse(old).unwrap();
        let folders = doc.get_object("LibraryFolders").unwrap();
        assert_eq!(folders.get_str("1"), Some(r"E:\SteamLibrary"));

        let manifest = r#"
            // a comment
            "AppState"
            {
                "appid"     "620"
                "name"      "Portal 2"
                "installdir" "Portal 2"
                "SizeOnDisk" "123456789"
                "UserConfig" { "language" "english" }
            }
        "#;
        let doc = parse(manifest).unwrap();
        let state = doc.get_object("AppState").unwrap();
        assert_eq!(state.get_str("appid"), Some("620"));
        assert_eq!(state.get_str("name"), Some("Portal 2"));
        assert_eq!(
            state.get_object("UserConfig").unwrap().get_str("language"),
            Some("english")
        );
    }

    #[test]
    fn handles_comments_bom_crlf_and_escapes() {
        let text = "\u{feff}\"root\"\r\n{\r\n // note\r\n \"k\" \"a\\\"b\\\\c\"\r\n}\r\n";
        let doc = parse(text).unwrap();
        let root = doc.get_object("root").unwrap();
        assert_eq!(root.get_str("k"), Some(r#"a"b\c"#));
    }

    #[test]
    fn rejects_malformed_input_with_line_numbers() {
        let unterminated = "\"root\"\n{\n  \"k\" \"v\"\n";
        let err = parse(unterminated).unwrap_err();
        assert!(err.to_string().contains("unterminated object"));
        let bad_string = "\"root\"\n{\n  \"k\" \"v\n}";
        let err = parse(bad_string).unwrap_err();
        assert_eq!(err.line, 3);
        assert!(err.to_string().contains("unterminated quoted string"));
    }
}
