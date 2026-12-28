//! Lightweight syntax highlighter, CSV table parser, and 2-file visual line diff.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    Type,
    String,
    Comment,
    Number,
    Macro,
    Heading,
    Accent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: TokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    Rust,
    JsTs,
    Python,
    Json,
    Toml,
    Yaml,
    Markdown,
    Html,
    Css,
    Sql,
    PowerShell,
    Shell,
    Cpp,
    Go,
    Plain,
}

fn lang_for_ext(ext: &str) -> Lang {
    match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "rs" => Lang::Rust,
        "ts" | "tsx" | "js" | "jsx" => Lang::JsTs,
        "py" => Lang::Python,
        "json" => Lang::Json,
        "toml" => Lang::Toml,
        "yaml" | "yml" => Lang::Yaml,
        "md" => Lang::Markdown,
        "html" => Lang::Html,
        "css" => Lang::Css,
        "sql" => Lang::Sql,
        "ps1" => Lang::PowerShell,
        "sh" => Lang::Shell,
        "c" | "cpp" | "h" => Lang::Cpp,
        "go" => Lang::Go,
        _ => Lang::Plain,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MultiState {
    #[default]
    Normal,
    BlockComment {
        depth: usize,
    },
    HtmlComment,
    PsBlockComment,
    TripleString {
        quote: u8,
    },
    BacktickString,
    MdFence {
        lang: Lang,
    },
}

fn push_span(out: &mut Vec<Span>, kind: TokenKind, slice: &str) {
    if slice.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.kind == kind {
            last.text.push_str(slice);
            return;
        }
    }
    out.push(Span { text: slice.to_string(), kind });
}

/// Fast single-pass syntax tokenizer for code, config, markup, and Markdown preview lines.
pub fn highlight_code(ext: &str, text: &str, max_lines: usize) -> Vec<Vec<Span>> {
    if max_lines == 0 {
        return Vec::new();
    }
    let lang = lang_for_ext(ext);
    let mut state = MultiState::Normal;
    let mut lines_out = Vec::new();
    for raw_line in text.lines().take(max_lines) {
        let line = raw_line.trim_end_matches('\r');
        let spans = match lang {
            Lang::Plain => {
                if line.is_empty() {
                    Vec::new()
                } else {
                    vec![Span { text: line.to_string(), kind: TokenKind::Plain }]
                }
            }
            Lang::Markdown => tokenize_markdown_line(line, &mut state),
            Lang::Json => tokenize_json_line(line),
            Lang::Toml => tokenize_toml_line(line, &mut state),
            Lang::Yaml => tokenize_yaml_line(line),
            Lang::Html => tokenize_html_line(line, &mut state),
            Lang::Css => tokenize_css_line(line, &mut state),
            _ => tokenize_code_line(lang, line, &mut state),
        };
        lines_out.push(spans);
    }
    lines_out
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_pascal_type(ident: &str) -> bool {
    let mut chars = ident.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_uppercase()) && ident.chars().any(|c| c.is_ascii_lowercase())
}

fn is_keyword(lang: Lang, word: &str) -> bool {
    match lang {
        Lang::Rust => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "false"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "true"
                | "type"
                | "union"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        Lang::JsTs => matches!(
            word,
            "abstract"
                | "as"
                | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "declare"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "infer"
                | "instanceof"
                | "interface"
                | "keyof"
                | "let"
                | "namespace"
                | "new"
                | "null"
                | "of"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "type"
                | "typeof"
                | "undefined"
                | "var"
                | "void"
                | "while"
                | "yield"
        ),
        Lang::Python => matches!(
            word,
            "False"
                | "None"
                | "True"
                | "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "case"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "match"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        Lang::Sql => matches!(
            word.to_ascii_uppercase().as_str(),
            "ALL"
                | "ALTER"
                | "AND"
                | "AS"
                | "ASC"
                | "BETWEEN"
                | "BY"
                | "CASE"
                | "CREATE"
                | "DEFAULT"
                | "DELETE"
                | "DESC"
                | "DISTINCT"
                | "DROP"
                | "ELSE"
                | "END"
                | "EXISTS"
                | "FALSE"
                | "FOREIGN"
                | "FROM"
                | "GROUP"
                | "HAVING"
                | "IN"
                | "INDEX"
                | "INNER"
                | "INSERT"
                | "INTO"
                | "IS"
                | "JOIN"
                | "KEY"
                | "LEFT"
                | "LIKE"
                | "LIMIT"
                | "NOT"
                | "NULL"
                | "OFFSET"
                | "ON"
                | "OR"
                | "ORDER"
                | "OUTER"
                | "PRIMARY"
                | "REFERENCES"
                | "RIGHT"
                | "SELECT"
                | "SET"
                | "TABLE"
                | "THEN"
                | "TRUE"
                | "UNION"
                | "UNIQUE"
                | "UPDATE"
                | "VALUES"
                | "VIEW"
                | "WHEN"
                | "WHERE"
        ),
        Lang::PowerShell => matches!(
            word.to_ascii_lowercase().as_str(),
            "begin"
                | "break"
                | "catch"
                | "class"
                | "continue"
                | "do"
                | "else"
                | "elseif"
                | "end"
                | "enum"
                | "exit"
                | "filter"
                | "finally"
                | "for"
                | "foreach"
                | "function"
                | "if"
                | "in"
                | "param"
                | "process"
                | "return"
                | "switch"
                | "throw"
                | "trap"
                | "try"
                | "until"
                | "using"
                | "while"
        ),
        Lang::Shell => matches!(
            word,
            "break"
                | "case"
                | "continue"
                | "do"
                | "done"
                | "elif"
                | "else"
                | "esac"
                | "exit"
                | "export"
                | "false"
                | "fi"
                | "for"
                | "function"
                | "if"
                | "in"
                | "local"
                | "readonly"
                | "return"
                | "set"
                | "shift"
                | "then"
                | "true"
                | "unset"
                | "until"
                | "while"
        ),
        Lang::Cpp => matches!(
            word,
            "alignas"
                | "alignof"
                | "auto"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "constexpr"
                | "continue"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "explicit"
                | "extern"
                | "false"
                | "final"
                | "for"
                | "friend"
                | "goto"
                | "if"
                | "inline"
                | "mutable"
                | "namespace"
                | "new"
                | "noexcept"
                | "nullptr"
                | "NULL"
                | "operator"
                | "override"
                | "private"
                | "protected"
                | "public"
                | "register"
                | "return"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "template"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typedef"
                | "typename"
                | "union"
                | "using"
                | "virtual"
                | "volatile"
                | "while"
        ),
        Lang::Go => matches!(
            word,
            "break"
                | "case"
                | "chan"
                | "const"
                | "continue"
                | "default"
                | "defer"
                | "else"
                | "fallthrough"
                | "false"
                | "for"
                | "func"
                | "go"
                | "goto"
                | "if"
                | "import"
                | "interface"
                | "iota"
                | "map"
                | "nil"
                | "package"
                | "range"
                | "return"
                | "select"
                | "struct"
                | "switch"
                | "true"
                | "type"
                | "var"
        ),
        _ => false,
    }
}

fn is_builtin_type(lang: Lang, word: &str) -> bool {
    match lang {
        Lang::Rust => {
            matches!(word, "Self" | "bool" | "char" | "f32" | "f64" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize") || is_pascal_type(word)
        }
        Lang::JsTs => matches!(word, "any" | "bigint" | "boolean" | "never" | "number" | "object" | "string" | "symbol" | "unknown") || is_pascal_type(word),
        Lang::Python => matches!(word, "bool" | "bytes" | "dict" | "float" | "int" | "list" | "object" | "set" | "str" | "tuple") || is_pascal_type(word),
        Lang::Sql => matches!(
            word.to_ascii_uppercase().as_str(),
            "BIGINT"
                | "BLOB"
                | "BOOL"
                | "BOOLEAN"
                | "CHAR"
                | "DATE"
                | "DATETIME"
                | "DECIMAL"
                | "DOUBLE"
                | "FLOAT"
                | "INT"
                | "INTEGER"
                | "JSON"
                | "NUMERIC"
                | "REAL"
                | "SMALLINT"
                | "TEXT"
                | "TIMESTAMP"
                | "UUID"
                | "VARCHAR"
        ),
        Lang::Cpp => {
            matches!(
                word,
                "bool"
                    | "char"
                    | "double"
                    | "float"
                    | "int"
                    | "int8_t"
                    | "int16_t"
                    | "int32_t"
                    | "int64_t"
                    | "long"
                    | "short"
                    | "signed"
                    | "size_t"
                    | "ssize_t"
                    | "uint8_t"
                    | "uint16_t"
                    | "uint32_t"
                    | "uint64_t"
                    | "uintptr_t"
                    | "unsigned"
                    | "void"
            ) || is_pascal_type(word)
        }
        Lang::Go => {
            matches!(
                word,
                "any"
                    | "bool"
                    | "byte"
                    | "complex64"
                    | "complex128"
                    | "error"
                    | "float32"
                    | "float64"
                    | "int"
                    | "int8"
                    | "int16"
                    | "int32"
                    | "int64"
                    | "rune"
                    | "string"
                    | "uint"
                    | "uint8"
                    | "uint16"
                    | "uint32"
                    | "uint64"
                    | "uintptr"
            ) || is_pascal_type(word)
        }
        _ => false,
    }
}

fn scan_number(b: &[u8], start: usize) -> usize {
    let mut i = start;
    if i + 1 < b.len() && b[i] == b'0' && matches!(b[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
        i += 2;
        while i < b.len() && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
            i += 1;
        }
    } else {
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
        if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
        }
        if i < b.len() && matches!(b[i], b'e' | b'E') {
            let mut j = i + 1;
            if j < b.len() && matches!(b[j], b'+' | b'-') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                i = j;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                    i += 1;
                }
            }
        }
    }
    // Optional numeric suffix (e.g. `u64`, `f32`, `px`, `rem`, `ms`).
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    i
}

fn scan_quoted(line: &str, start: usize, quote: u8, escape_char: Option<u8>) -> usize {
    let b = line.as_bytes();
    let mut i = start + 1;
    while i < b.len() {
        if let Some(esc) = escape_char {
            if b[i] == esc && i + 1 < b.len() {
                // Skip escaped byte or full UTF-8 char.
                i += 1;
                if let Some(ch) = line[i..].chars().next() {
                    i += ch.len_utf8();
                }
                continue;
            }
        } else if b[i] == quote && i + 1 < b.len() && b[i + 1] == quote {
            i += 2;
            continue;
        }
        if b[i] == quote {
            return i + 1;
        }
        if let Some(ch) = line[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    b.len()
}

fn next_char_end(line: &str, i: usize) -> usize {
    line[i..].chars().next().map_or(line.len(), |c| i + c.len_utf8())
}

fn tokenize_code_line(lang: Lang, line: &str, state: &mut MultiState) -> Vec<Span> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0usize;

    // C/C++ preprocessor directive at start of line.
    if lang == Lang::Cpp && matches!(*state, MultiState::Normal) {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            push_span(&mut out, TokenKind::Macro, line);
            return out;
        }
    }

    while i < b.len() {
        match *state {
            MultiState::BlockComment { mut depth } => {
                let start = i;
                while i < b.len() {
                    if lang == Lang::Rust && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        depth = depth.saturating_sub(1);
                        i += 2;
                        if depth == 0 {
                            *state = MultiState::Normal;
                            break;
                        }
                    } else {
                        i = next_char_end(line, i);
                    }
                }
                if depth > 0 {
                    *state = MultiState::BlockComment { depth };
                }
                push_span(&mut out, TokenKind::Comment, &line[start..i]);
                continue;
            }
            MultiState::PsBlockComment => {
                let start = i;
                while i < b.len() {
                    if i + 1 < b.len() && b[i] == b'#' && b[i + 1] == b'>' {
                        i += 2;
                        *state = MultiState::Normal;
                        break;
                    }
                    i = next_char_end(line, i);
                }
                push_span(&mut out, TokenKind::Comment, &line[start..i]);
                continue;
            }
            MultiState::TripleString { quote } => {
                let start = i;
                while i < b.len() {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i = next_char_end(line, i + 1);
                        continue;
                    }
                    if i + 2 < b.len() && b[i] == quote && b[i + 1] == quote && b[i + 2] == quote {
                        i += 3;
                        *state = MultiState::Normal;
                        break;
                    }
                    i = next_char_end(line, i);
                }
                push_span(&mut out, TokenKind::String, &line[start..i]);
                continue;
            }
            MultiState::BacktickString => {
                let start = i;
                while i < b.len() {
                    if lang == Lang::JsTs && b[i] == b'\\' && i + 1 < b.len() {
                        i = next_char_end(line, i + 1);
                        continue;
                    }
                    if b[i] == b'`' {
                        i += 1;
                        *state = MultiState::Normal;
                        break;
                    }
                    i = next_char_end(line, i);
                }
                push_span(&mut out, TokenKind::String, &line[start..i]);
                continue;
            }
            MultiState::Normal | MultiState::HtmlComment | MultiState::MdFence { .. } => {}
        }

        // Line & block comments.
        if matches!(lang, Lang::Rust | Lang::JsTs | Lang::Cpp | Lang::Go) && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            push_span(&mut out, TokenKind::Comment, &line[i..]);
            break;
        }
        if matches!(lang, Lang::Rust | Lang::JsTs | Lang::Cpp | Lang::Go | Lang::Sql) && i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            *state = MultiState::BlockComment { depth: 1 };
            let start = i;
            i += 2;
            push_span(&mut out, TokenKind::Comment, &line[start..i]);
            continue;
        }
        if lang == Lang::Sql && i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'-' {
            push_span(&mut out, TokenKind::Comment, &line[i..]);
            break;
        }
        if lang == Lang::PowerShell && i + 1 < b.len() && b[i] == b'<' && b[i + 1] == b'#' {
            *state = MultiState::PsBlockComment;
            let start = i;
            i += 2;
            push_span(&mut out, TokenKind::Comment, &line[start..i]);
            continue;
        }
        if matches!(lang, Lang::Python | Lang::PowerShell | Lang::Shell) && b[i] == b'#' {
            push_span(&mut out, TokenKind::Comment, &line[i..]);
            break;
        }

        // Rust attributes `#[...]` / `#![...]`
        if lang == Lang::Rust && b[i] == b'#' && (line[i..].starts_with("#[") || line[i..].starts_with("#![")) {
            let start = i;
            let mut depth = 0usize;
            while i < b.len() {
                if b[i] == b'[' {
                    depth += 1;
                } else if b[i] == b']' {
                    depth = depth.saturating_sub(1);
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                i = next_char_end(line, i);
            }
            push_span(&mut out, TokenKind::Macro, &line[start..i]);
            continue;
        }

        // Python / TS decorators `@name`
        if matches!(lang, Lang::Python | Lang::JsTs) && b[i] == b'@' && i + 1 < b.len() && is_ident_start(b[i + 1]) {
            let start = i;
            i += 1;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'.') {
                i += 1;
            }
            push_span(&mut out, TokenKind::Macro, &line[start..i]);
            continue;
        }

        // PowerShell / Shell variables `$name` / `${name}`
        if matches!(lang, Lang::PowerShell | Lang::Shell) && b[i] == b'$' {
            let start = i;
            i += 1;
            if i < b.len() && b[i] == b'{' {
                while i < b.len() && b[i] != b'}' {
                    i = next_char_end(line, i);
                }
                if i < b.len() {
                    i += 1;
                }
            } else {
                while i < b.len() && (is_ident_cont(b[i]) || (lang == Lang::PowerShell && b[i] == b':')) {
                    i += 1;
                }
            }
            push_span(&mut out, TokenKind::Accent, &line[start..i]);
            continue;
        }

        // PowerShell `[Type]` or `-Param`
        if lang == Lang::PowerShell && b[i] == b'-' && i + 1 < b.len() && b[i + 1].is_ascii_alphabetic() {
            let start = i;
            i += 1;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-') {
                i += 1;
            }
            push_span(&mut out, TokenKind::Macro, &line[start..i]);
            continue;
        }

        // Python triple-quoted strings.
        if lang == Lang::Python && i + 2 < b.len() && (b[i] == b'"' || b[i] == b'\'') && b[i + 1] == b[i] && b[i + 2] == b[i] {
            let quote = b[i];
            *state = MultiState::TripleString { quote };
            let start = i;
            i += 3;
            push_span(&mut out, TokenKind::String, &line[start..i]);
            continue;
        }

        // Backtick template/raw strings in JS/TS/Go.
        if matches!(lang, Lang::JsTs | Lang::Go) && b[i] == b'`' {
            *state = MultiState::BacktickString;
            let start = i;
            i += 1;
            push_span(&mut out, TokenKind::String, &line[start..i]);
            continue;
        }

        // Strings & char literals.
        if b[i] == b'"' {
            let esc = if lang == Lang::PowerShell { Some(b'`') } else { Some(b'\\') };
            let end = scan_quoted(line, i, b'"', esc);
            push_span(&mut out, TokenKind::String, &line[i..end]);
            i = end;
            continue;
        }
        if b[i] == b'\'' {
            if lang == Lang::Rust {
                // Distinguish Rust lifetime `'a` / `'static` from char literal `'x'` / `'\n'`.
                let is_char = (i + 2 < b.len() && b[i + 1] == b'\\' && line[i + 2..].contains('\''))
                    || (i + 1 < b.len() && {
                        let ch_end = next_char_end(line, i + 1);
                        ch_end < b.len() && b[ch_end] == b'\''
                    });
                if is_char {
                    let end = scan_quoted(line, i, b'\'', Some(b'\\'));
                    push_span(&mut out, TokenKind::String, &line[i..end]);
                    i = end;
                    continue;
                }
                if i + 1 < b.len() && is_ident_start(b[i + 1]) {
                    let start = i;
                    i += 1;
                    while i < b.len() && is_ident_cont(b[i]) {
                        i += 1;
                    }
                    push_span(&mut out, TokenKind::Accent, &line[start..i]);
                    continue;
                }
            } else {
                let esc = if matches!(lang, Lang::Sql | Lang::PowerShell | Lang::Shell) { None } else { Some(b'\\') };
                let end = scan_quoted(line, i, b'\'', esc);
                push_span(&mut out, TokenKind::String, &line[i..end]);
                i = end;
                continue;
            }
        }

        // Numbers.
        if b[i].is_ascii_digit() {
            let end = scan_number(b, i);
            push_span(&mut out, TokenKind::Number, &line[i..end]);
            i = end;
            continue;
        }

        // Identifiers, keywords, types, Rust macros.
        if is_ident_start(b[i]) {
            let start = i;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            let word = &line[start..i];
            if lang == Lang::Rust && i < b.len() && b[i] == b'!' {
                i += 1;
                push_span(&mut out, TokenKind::Macro, &line[start..i]);
            } else if is_keyword(lang, word) {
                push_span(&mut out, TokenKind::Keyword, word);
            } else if is_builtin_type(lang, word) {
                push_span(&mut out, TokenKind::Type, word);
            } else {
                push_span(&mut out, TokenKind::Plain, word);
            }
            continue;
        }

        // Plain punctuation / whitespace / non-ASCII.
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

fn tokenize_json_line(line: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' {
            let end = scan_quoted(line, i, b'"', Some(b'\\'));
            let rest = line[end..].trim_start();
            let kind = if rest.starts_with(':') { TokenKind::Accent } else { TokenKind::String };
            push_span(&mut out, kind, &line[i..end]);
            i = end;
            continue;
        }
        if b[i].is_ascii_digit() || (b[i] == b'-' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let start = i;
            if b[i] == b'-' {
                i += 1;
            }
            let end = scan_number(b, i);
            push_span(&mut out, TokenKind::Number, &line[start..end]);
            i = end;
            continue;
        }
        if is_ident_start(b[i]) {
            let start = i;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            let word = &line[start..i];
            let kind = if matches!(word, "true" | "false" | "null") { TokenKind::Keyword } else { TokenKind::Plain };
            push_span(&mut out, kind, word);
            continue;
        }
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

fn tokenize_toml_line(line: &str, state: &mut MultiState) -> Vec<Span> {
    let mut out = Vec::new();
    if let MultiState::TripleString { quote } = *state {
        let b = line.as_bytes();
        let mut i = 0usize;
        while i < b.len() {
            if quote == b'"' && b[i] == b'\\' && i + 1 < b.len() {
                i = next_char_end(line, i + 1);
                continue;
            }
            if i + 2 < b.len() && b[i] == quote && b[i + 1] == quote && b[i + 2] == quote {
                i += 3;
                *state = MultiState::Normal;
                push_span(&mut out, TokenKind::String, &line[..i]);
                if i < b.len() {
                    push_span(&mut out, TokenKind::Plain, &line[i..]);
                }
                return out;
            }
            i = next_char_end(line, i);
        }
        push_span(&mut out, TokenKind::String, line);
        return out;
    }

    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        push_span(&mut out, TokenKind::Comment, line);
        return out;
    }
    if trimmed.starts_with('[') {
        if let Some(hash) = line.find('#') {
            push_span(&mut out, TokenKind::Heading, &line[..hash]);
            push_span(&mut out, TokenKind::Comment, &line[hash..]);
        } else {
            push_span(&mut out, TokenKind::Heading, line);
        }
        return out;
    }

    let b = line.as_bytes();
    let mut i = 0usize;
    let mut seen_eq = false;
    while i < b.len() {
        if b[i] == b'#' {
            push_span(&mut out, TokenKind::Comment, &line[i..]);
            break;
        }
        if !seen_eq && b[i] == b'=' {
            seen_eq = true;
            push_span(&mut out, TokenKind::Plain, "=");
            i += 1;
            continue;
        }
        if i + 2 < b.len() && (b[i] == b'"' || b[i] == b'\'') && b[i + 1] == b[i] && b[i + 2] == b[i] {
            let quote = b[i];
            let start = i;
            i += 3;
            let mut closed = false;
            while i < b.len() {
                if quote == b'"' && b[i] == b'\\' && i + 1 < b.len() {
                    i = next_char_end(line, i + 1);
                    continue;
                }
                if i + 2 < b.len() && b[i] == quote && b[i + 1] == quote && b[i + 2] == quote {
                    i += 3;
                    closed = true;
                    break;
                }
                i = next_char_end(line, i);
            }
            if !closed {
                *state = MultiState::TripleString { quote };
            }
            push_span(&mut out, TokenKind::String, &line[start..i]);
            continue;
        }
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let esc = if q == b'"' { Some(b'\\') } else { None };
            let end = scan_quoted(line, i, q, esc);
            let kind = if !seen_eq { TokenKind::Accent } else { TokenKind::String };
            push_span(&mut out, kind, &line[i..end]);
            i = end;
            continue;
        }
        if seen_eq && (b[i].is_ascii_digit() || (b[i] == b'-' && i + 1 < b.len() && b[i + 1].is_ascii_digit())) {
            let start = i;
            if b[i] == b'-' {
                i += 1;
            }
            let end = scan_number(b, i);
            push_span(&mut out, TokenKind::Number, &line[start..end]);
            i = end;
            continue;
        }
        if is_ident_start(b[i]) || (!seen_eq && b[i] == b'-') {
            let start = i;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-' || (!seen_eq && b[i] == b'.')) {
                i += 1;
            }
            let word = &line[start..i];
            let kind = if !seen_eq {
                TokenKind::Accent
            } else if matches!(word, "true" | "false") {
                TokenKind::Keyword
            } else {
                TokenKind::Plain
            };
            push_span(&mut out, kind, word);
            continue;
        }
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

fn tokenize_yaml_line(line: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        push_span(&mut out, TokenKind::Comment, line);
        return out;
    }
    if trimmed == "---" || trimmed == "..." {
        push_span(&mut out, TokenKind::Heading, line);
        return out;
    }
    let b = line.as_bytes();
    let mut i = 0usize;
    let mut seen_colon = false;
    while i < b.len() {
        if b[i] == b'#' && (i == 0 || b[i - 1].is_ascii_whitespace()) {
            push_span(&mut out, TokenKind::Comment, &line[i..]);
            break;
        }
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let esc = if q == b'"' { Some(b'\\') } else { None };
            let end = scan_quoted(line, i, q, esc);
            push_span(&mut out, TokenKind::String, &line[i..end]);
            i = end;
            continue;
        }
        if !seen_colon && b[i] == b'-' && (i + 1 == b.len() || b[i + 1] == b' ') && line[..i].trim().is_empty() {
            push_span(&mut out, TokenKind::Keyword, "-");
            i += 1;
            continue;
        }
        if !seen_colon && (is_ident_start(b[i]) || b[i].is_ascii_digit()) {
            let start = i;
            while i < b.len() && b[i] != b':' && b[i] != b'#' {
                i = next_char_end(line, i);
            }
            if i < b.len() && b[i] == b':' && (i + 1 == b.len() || b[i + 1].is_ascii_whitespace()) {
                seen_colon = true;
                push_span(&mut out, TokenKind::Accent, &line[start..i]);
                push_span(&mut out, TokenKind::Plain, ":");
                i += 1;
                continue;
            }
            push_span(&mut out, TokenKind::Plain, &line[start..i]);
            continue;
        }
        if seen_colon && matches!(b[i], b'&' | b'*') && i + 1 < b.len() && is_ident_start(b[i + 1]) {
            let start = i;
            i += 1;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-') {
                i += 1;
            }
            push_span(&mut out, TokenKind::Macro, &line[start..i]);
            continue;
        }
        if seen_colon && (b[i].is_ascii_digit() || (b[i] == b'-' && i + 1 < b.len() && b[i + 1].is_ascii_digit())) {
            let start = i;
            if b[i] == b'-' {
                i += 1;
            }
            let end = scan_number(b, i);
            push_span(&mut out, TokenKind::Number, &line[start..end]);
            i = end;
            continue;
        }
        if seen_colon && is_ident_start(b[i]) {
            let start = i;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-') {
                i += 1;
            }
            let word = &line[start..i];
            let kind = if matches!(word.to_ascii_lowercase().as_str(), "true" | "false" | "null" | "yes" | "no" | "~") { TokenKind::Keyword } else { TokenKind::Plain };
            push_span(&mut out, kind, word);
            continue;
        }
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

fn tokenize_markdown_line(line: &str, state: &mut MultiState) -> Vec<Span> {
    let trimmed = line.trim_start();
    if let MultiState::MdFence { lang } = *state {
        if trimmed.starts_with("```") {
            *state = MultiState::Normal;
            return vec![Span { text: line.to_string(), kind: TokenKind::Macro }];
        }
        if lang == Lang::Plain || lang == Lang::Markdown {
            return if line.is_empty() { vec![] } else { vec![Span { text: line.to_string(), kind: TokenKind::Macro }] };
        }
        let mut inner_state = MultiState::Normal;
        return match lang {
            Lang::Json => tokenize_json_line(line),
            Lang::Toml => tokenize_toml_line(line, &mut inner_state),
            Lang::Yaml => tokenize_yaml_line(line),
            Lang::Html => tokenize_html_line(line, &mut inner_state),
            Lang::Css => tokenize_css_line(line, &mut inner_state),
            _ => tokenize_code_line(lang, line, &mut inner_state),
        };
    }

    if let Some(after_fence) = trimmed.strip_prefix("```") {
        let fence_lang = after_fence.split_whitespace().next().map(lang_for_ext).unwrap_or(Lang::Plain);
        *state = MultiState::MdFence { lang: fence_lang };
        return vec![Span { text: line.to_string(), kind: TokenKind::Macro }];
    }
    if trimmed.starts_with('#') {
        let hashes = trimmed.bytes().take_while(|&c| c == b'#').count();
        if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes).is_none_or(|&c| c == b' ') {
            return vec![Span { text: line.to_string(), kind: TokenKind::Heading }];
        }
    }
    if trimmed.starts_with('>') {
        return vec![Span { text: line.to_string(), kind: TokenKind::Comment }];
    }

    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0usize;
    let indent = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
    if indent > 0 {
        push_span(&mut out, TokenKind::Plain, &line[..indent]);
        i = indent;
    }
    // Bullet or numbered list prefix.
    if i + 1 < b.len() && matches!(b[i], b'-' | b'*' | b'+') && b[i + 1] == b' ' {
        push_span(&mut out, TokenKind::Accent, &line[i..i + 2]);
        i += 2;
    } else if i < b.len() && b[i].is_ascii_digit() {
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j + 1 < b.len() && b[j] == b'.' && b[j + 1] == b' ' {
            push_span(&mut out, TokenKind::Accent, &line[i..j + 2]);
            i = j + 2;
        }
    }

    while i < b.len() {
        if b[i] == b'`' {
            if let Some(rel) = line[i + 1..].find('`') {
                let end = i + 1 + rel + 1;
                push_span(&mut out, TokenKind::Macro, &line[i..end]);
                i = end;
                continue;
            }
        }
        if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'*' {
            if let Some(rel) = line[i + 2..].find("**") {
                let end = i + 2 + rel + 2;
                push_span(&mut out, TokenKind::Keyword, &line[i..end]);
                i = end;
                continue;
            }
        }
        if b[i] == b'[' {
            if let Some(close_br) = line[i + 1..].find(']') {
                let mid = i + 1 + close_br;
                if line.as_bytes().get(mid + 1) == Some(&b'(') {
                    if let Some(close_p) = line[mid + 2..].find(')') {
                        let url_end = mid + 2 + close_p + 1;
                        push_span(&mut out, TokenKind::Accent, &line[i..=mid]);
                        push_span(&mut out, TokenKind::String, &line[mid + 1..url_end]);
                        i = url_end;
                        continue;
                    }
                }
            }
        }
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

fn tokenize_html_line(line: &str, state: &mut MultiState) -> Vec<Span> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if *state == MultiState::HtmlComment {
            let start = i;
            if let Some(rel) = line[i..].find("-->") {
                i += rel + 3;
                *state = MultiState::Normal;
            } else {
                i = b.len();
            }
            push_span(&mut out, TokenKind::Comment, &line[start..i]);
            continue;
        }
        if line[i..].starts_with("<!--") {
            *state = MultiState::HtmlComment;
            let start = i;
            i += 4;
            push_span(&mut out, TokenKind::Comment, &line[start..i]);
            continue;
        }
        if line[i..].starts_with("<!") {
            let start = i;
            if let Some(rel) = line[i..].find('>') {
                i += rel + 1;
            } else {
                i = b.len();
            }
            push_span(&mut out, TokenKind::Macro, &line[start..i]);
            continue;
        }
        if b[i] == b'<' {
            push_span(&mut out, TokenKind::Plain, "<");
            i += 1;
            if i < b.len() && b[i] == b'/' {
                push_span(&mut out, TokenKind::Plain, "/");
                i += 1;
            }
            let tag_start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b':' | b'_')) {
                i += 1;
            }
            push_span(&mut out, TokenKind::Keyword, &line[tag_start..i]);
            // Parse attributes until `>` or EOL.
            while i < b.len() && b[i] != b'>' {
                if b[i] == b'"' || b[i] == b'\'' {
                    let q = b[i];
                    let end = scan_quoted(line, i, q, None);
                    push_span(&mut out, TokenKind::String, &line[i..end]);
                    i = end;
                } else if is_ident_start(b[i]) {
                    let start = i;
                    while i < b.len() && (is_ident_cont(b[i]) || matches!(b[i], b'-' | b':')) {
                        i += 1;
                    }
                    push_span(&mut out, TokenKind::Accent, &line[start..i]);
                } else {
                    let end = next_char_end(line, i);
                    push_span(&mut out, TokenKind::Plain, &line[i..end]);
                    i = end;
                }
            }
            if i < b.len() && b[i] == b'>' {
                push_span(&mut out, TokenKind::Plain, ">");
                i += 1;
            }
            continue;
        }
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

fn tokenize_css_line(line: &str, state: &mut MultiState) -> Vec<Span> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if let MultiState::BlockComment { .. } = *state {
            let start = i;
            if let Some(rel) = line[i..].find("*/") {
                i += rel + 2;
                *state = MultiState::Normal;
            } else {
                i = b.len();
            }
            push_span(&mut out, TokenKind::Comment, &line[start..i]);
            continue;
        }
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            *state = MultiState::BlockComment { depth: 1 };
            let start = i;
            i += 2;
            push_span(&mut out, TokenKind::Comment, &line[start..i]);
            continue;
        }
        if b[i] == b'@' && i + 1 < b.len() && is_ident_start(b[i + 1]) {
            let start = i;
            i += 1;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-') {
                i += 1;
            }
            push_span(&mut out, TokenKind::Macro, &line[start..i]);
            continue;
        }
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let end = scan_quoted(line, i, q, Some(b'\\'));
            push_span(&mut out, TokenKind::String, &line[i..end]);
            i = end;
            continue;
        }
        if b[i] == b'#' && i + 1 < b.len() && b[i + 1].is_ascii_hexdigit() {
            let start = i;
            i += 1;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                i += 1;
            }
            push_span(&mut out, TokenKind::Number, &line[start..i]);
            continue;
        }
        if b[i].is_ascii_digit() {
            let mut end = scan_number(b, i);
            if end < b.len() && b[end] == b'%' {
                end += 1;
            }
            push_span(&mut out, TokenKind::Number, &line[i..end]);
            i = end;
            continue;
        }
        if is_ident_start(b[i]) || (b[i] == b'-' && i + 1 < b.len() && (is_ident_start(b[i + 1]) || b[i + 1] == b'-')) {
            let start = i;
            while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-') {
                i += 1;
            }
            let rest = line[i..].trim_start();
            let kind = if rest.starts_with(':') && !rest.starts_with("::") { TokenKind::Keyword } else { TokenKind::Accent };
            push_span(&mut out, kind, &line[start..i]);
            continue;
        }
        let end = next_char_end(line, i);
        push_span(&mut out, TokenKind::Plain, &line[i..end]);
        i = end;
    }
    out
}

/// Parse RFC 4180 CSV text into rows of cells, handling quoted fields, embedded commas/newlines,
/// and doubled-quote (`""`) escapes, bounded to `max_rows` × `max_cols`.
pub fn parse_csv_rows(text: &str, max_rows: usize, max_cols: usize) -> Vec<Vec<String>> {
    if max_rows == 0 || max_cols == 0 {
        return Vec::new();
    }
    let clean = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if clean.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut chars = clean.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    if row.len() < max_cols {
                        field.push('"');
                    }
                } else {
                    in_quotes = false;
                }
            } else if row.len() < max_cols {
                field.push(c);
            }
        } else {
            match c {
                '"' if !field_started => {
                    in_quotes = true;
                    field_started = true;
                }
                ',' => {
                    if row.len() < max_cols {
                        row.push(std::mem::take(&mut field));
                    } else {
                        field.clear();
                    }
                    field_started = false;
                }
                '\r' | '\n' => {
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    if row.len() < max_cols {
                        row.push(std::mem::take(&mut field));
                    } else {
                        field.clear();
                    }
                    rows.push(std::mem::take(&mut row));
                    field_started = false;
                    if rows.len() >= max_rows {
                        return rows;
                    }
                }
                _ => {
                    field_started = true;
                    if row.len() < max_cols {
                        field.push(c);
                    }
                }
            }
        }
    }

    if (field_started || !row.is_empty()) && rows.len() < max_rows {
        if row.len() < max_cols {
            row.push(field);
        }
        rows.push(row);
    }
    rows
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub left_no: Option<usize>,
    pub right_no: Option<usize>,
    pub text: String,
}

/// Compute a clean 2-file line diff using prefix/suffix trimming + bounded Myers shortest-edit-script,
/// safely falling back for extremely divergent large files so memory and time stay bounded.
pub fn diff_texts(left: &str, right: &str, max_lines: usize) -> Vec<DiffLine> {
    if max_lines == 0 {
        return Vec::new();
    }
    let a: Vec<&str> = left.lines().map(|l| l.trim_end_matches('\r')).collect();
    let b: Vec<&str> = right.lines().map(|l| l.trim_end_matches('\r')).collect();

    let mut prefix = 0usize;
    let min_len = a.len().min(b.len());
    while prefix < min_len && a[prefix] == b[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix < (a.len() - prefix).min(b.len() - prefix) && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }

    let mut out = Vec::with_capacity((a.len().max(b.len())).min(max_lines));
    for (idx, line) in a[..prefix].iter().enumerate() {
        if out.len() >= max_lines {
            return out;
        }
        out.push(DiffLine { kind: DiffKind::Context, left_no: Some(idx + 1), right_no: Some(idx + 1), text: (*line).to_string() });
    }

    let mid_a = &a[prefix..a.len() - suffix];
    let mid_b = &b[prefix..b.len() - suffix];
    if !mid_a.is_empty() || !mid_b.is_empty() {
        if mid_a.is_empty() {
            for (j, line) in mid_b.iter().enumerate() {
                if out.len() >= max_lines {
                    return out;
                }
                out.push(DiffLine { kind: DiffKind::Added, left_no: None, right_no: Some(prefix + j + 1), text: (*line).to_string() });
            }
        } else if mid_b.is_empty() {
            for (i, line) in mid_a.iter().enumerate() {
                if out.len() >= max_lines {
                    return out;
                }
                out.push(DiffLine { kind: DiffKind::Removed, left_no: Some(prefix + i + 1), right_no: None, text: (*line).to_string() });
            }
        } else if let Some(ops) = myers_diff(mid_a, mid_b, 512) {
            let (mut li, mut ri) = (prefix, prefix);
            for op in ops {
                if out.len() >= max_lines {
                    return out;
                }
                match op {
                    DiffKind::Context => {
                        out.push(DiffLine { kind: DiffKind::Context, left_no: Some(li + 1), right_no: Some(ri + 1), text: a[li].to_string() });
                        li += 1;
                        ri += 1;
                    }
                    DiffKind::Removed => {
                        out.push(DiffLine { kind: DiffKind::Removed, left_no: Some(li + 1), right_no: None, text: a[li].to_string() });
                        li += 1;
                    }
                    DiffKind::Added => {
                        out.push(DiffLine { kind: DiffKind::Added, left_no: None, right_no: Some(ri + 1), text: b[ri].to_string() });
                        ri += 1;
                    }
                }
            }
        } else {
            // Bounded fallback when edit distance exceeds 512 lines.
            for (i, line) in mid_a.iter().enumerate() {
                if out.len() >= max_lines {
                    return out;
                }
                out.push(DiffLine { kind: DiffKind::Removed, left_no: Some(prefix + i + 1), right_no: None, text: (*line).to_string() });
            }
            for (j, line) in mid_b.iter().enumerate() {
                if out.len() >= max_lines {
                    return out;
                }
                out.push(DiffLine { kind: DiffKind::Added, left_no: None, right_no: Some(prefix + j + 1), text: (*line).to_string() });
            }
        }
    }

    let a_suf_start = a.len() - suffix;
    let b_suf_start = b.len() - suffix;
    for s in 0..suffix {
        if out.len() >= max_lines {
            return out;
        }
        out.push(DiffLine { kind: DiffKind::Context, left_no: Some(a_suf_start + s + 1), right_no: Some(b_suf_start + s + 1), text: a[a_suf_start + s].to_string() });
    }
    out
}

/// Bounded Eugene Myers O((N+M) * D) shortest edit script over line slices.
fn myers_diff(a: &[&str], b: &[&str], max_d: usize) -> Option<Vec<DiffKind>> {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let limit = max_d.min(a.len() + b.len());
    let offset = limit as isize;
    let mut v = vec![0isize; 2 * limit + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    for d in 0..=limit {
        let di = d as isize;
        // Snapshot the slice of diagonals `-d..=d` needed for backtracking.
        trace.push(v[(offset - di) as usize..=(offset + di) as usize].to_vec());
        let mut k = -di;
        while k <= di {
            let mut x = if k == -di || (k != di && v[(offset + k - 1) as usize] < v[(offset + k + 1) as usize]) { v[(offset + k + 1) as usize] } else { v[(offset + k - 1) as usize] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(offset + k) as usize] = x;
            if x >= n && y >= m {
                return Some(backtrack_myers(&trace, n, m));
            }
            k += 2;
        }
    }
    None
}

fn backtrack_myers(trace: &[Vec<isize>], mut x: isize, mut y: isize) -> Vec<DiffKind> {
    let mut rev = Vec::new();
    for (d, snap) in trace.iter().enumerate().rev() {
        let di = d as isize;
        let k = x - y;
        let at = |diag: isize| snap[(diag + di) as usize];
        let prev_k = if d == 0 {
            0
        } else if k == -di || (k != di && at(k - 1) < at(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = if d == 0 { 0 } else { at(prev_k) };
        let prev_y = prev_x - prev_k;

        while x > prev_x && y > prev_y {
            rev.push(DiffKind::Context);
            x -= 1;
            y -= 1;
        }
        if d > 0 {
            if x == prev_x {
                rev.push(DiffKind::Added);
                y -= 1;
            } else {
                rev.push(DiffKind::Removed);
                x -= 1;
            }
        }
    }
    rev.reverse();
    rev
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join_line(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn highlight_rust_preserves_text_and_classifies_tokens() {
        let src = "/// doc\n#[derive(Debug)]\npub fn add<'a>(x: u64) -> String {\n    /* multi\n       comment */\n    println!(\"hi {}\", x + 42);\n}\n";
        let lines = highlight_code("rs", src, 50);
        assert_eq!(lines.len(), 7);
        for (got, orig) in lines.iter().zip(src.lines()) {
            assert_eq!(join_line(got), orig);
        }
        assert_eq!(lines[0][0].kind, TokenKind::Comment);
        assert_eq!(lines[1][0].kind, TokenKind::Macro);
        assert!(lines[2].iter().any(|s| s.kind == TokenKind::Keyword && s.text == "pub"));
        assert!(lines[2].iter().any(|s| s.kind == TokenKind::Accent && s.text == "'a"));
        assert!(lines[2].iter().any(|s| s.kind == TokenKind::Type && s.text == "u64"));
        assert!(lines[2].iter().any(|s| s.kind == TokenKind::Type && s.text == "String"));
        assert!(lines[3].iter().any(|s| s.kind == TokenKind::Comment));
        assert!(lines[4].iter().all(|s| s.kind == TokenKind::Comment));
        assert!(lines[5].iter().any(|s| s.kind == TokenKind::Macro && s.text == "println!"));
        assert!(lines[5].iter().any(|s| s.kind == TokenKind::String && s.text == "\"hi {}\""));
        assert!(lines[5].iter().any(|s| s.kind == TokenKind::Number && s.text == "42"));
    }

    #[test]
    fn highlight_supports_all_declared_languages_and_unicode() {
        let samples = [
            ("ts", "const name: string = `hello ż`; // ok"),
            ("py", "@cached\ndef f(x: int) -> str:\n    return \"ąę\""),
            ("json", "{\"count\": 12, \"ok\": true, \"msg\": \"hi\"}"),
            ("toml", "[look]\n# comment\ndensity = \"compact\"\nscale = 1.25"),
            ("yml", "---\nname: sheen\nenabled: true\nport: 8080"),
            ("md", "# Title\n- item with `code` and **bold** and [docs](https://example.com)\n```rs\nlet x = 1;\n```"),
            ("html", "<!-- note --><div class=\"card\">Hi</div>"),
            ("css", "@media screen { .pill { padding: 12px; color: #ff00aa; } }"),
            ("sql", "SELECT id, name FROM users WHERE active = TRUE -- filter"),
            ("ps1", "$x = Get-Item -Path \"C:\\test\"\n<# block #>"),
            ("sh", "if [ -n \"$HOME\" ]; then echo \"ok\"; fi"),
            ("cpp", "#include <vector>\nint main() { return 0; }"),
            ("go", "package main\nfunc main() { const n int = 7 }"),
        ];
        for (ext, code) in samples {
            let lines = highlight_code(ext, code, 100);
            assert_eq!(lines.len(), code.lines().count(), "line count mismatch for {ext}");
            for (got, orig) in lines.iter().zip(code.lines()) {
                assert_eq!(join_line(got), orig, "round-trip mismatch for {ext}");
            }
        }
        assert!(highlight_code("rs", "let x = 1;", 0).is_empty());
        let md = highlight_code("md", "# Heading\n> quote\n```rs\nfn main() {}\n```", 10);
        assert_eq!(md[0][0].kind, TokenKind::Heading);
        assert_eq!(md[1][0].kind, TokenKind::Comment);
        assert_eq!(md[2][0].kind, TokenKind::Macro);
        assert!(md[3].iter().any(|s| s.kind == TokenKind::Keyword && s.text == "fn"));
    }

    #[test]
    fn csv_parser_handles_quotes_commas_escapes_and_limits() {
        let csv = "\u{FEFF}name,note,count\r\n\"Smith, Alice\",\"He said \"\"hi\"\"\",42\r\n\"Multi\nLine\",plain,7\r\n";
        let rows = parse_csv_rows(csv, 10, 10);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], vec!["name", "note", "count"]);
        assert_eq!(rows[1], vec!["Smith, Alice", "He said \"hi\"", "42"]);
        assert_eq!(rows[2], vec!["Multi\nLine", "plain", "7"]);

        let capped = parse_csv_rows(csv, 2, 2);
        assert_eq!(capped, vec![vec!["name", "note"], vec!["Smith, Alice", "He said \"hi\""]]);
        assert!(parse_csv_rows(csv, 0, 5).is_empty());
        assert!(parse_csv_rows("", 5, 5).is_empty());
    }

    #[test]
    fn diff_reconstructs_both_sides_and_bounds_large_inputs() {
        let left = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
        let right = "alpha\nbeta_mod\ngamma\ninserted\ndelta\nepsilon\n";
        let diff = diff_texts(left, right, 100);

        // Invariant: Context + Removed reconstructs left with consecutive 1-based line numbers.
        let rec_left: Vec<(usize, &str)> = diff.iter().filter(|d| d.kind != DiffKind::Added).map(|d| (d.left_no.unwrap(), d.text.as_str())).collect();
        let exp_left: Vec<(usize, &str)> = left.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
        assert_eq!(rec_left, exp_left);

        // Invariant: Context + Added reconstructs right with consecutive 1-based line numbers.
        let rec_right: Vec<(usize, &str)> = diff.iter().filter(|d| d.kind != DiffKind::Removed).map(|d| (d.right_no.unwrap(), d.text.as_str())).collect();
        let exp_right: Vec<(usize, &str)> = right.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
        assert_eq!(rec_right, exp_right);

        assert!(diff.iter().any(|d| d.kind == DiffKind::Removed && d.text == "beta"));
        assert!(diff.iter().any(|d| d.kind == DiffKind::Added && d.text == "beta_mod"));
        assert!(diff.iter().any(|d| d.kind == DiffKind::Added && d.text == "inserted"));
        assert_eq!(diff.iter().filter(|d| d.kind == DiffKind::Context).count(), 4);

        // Large divergent fallback stays bounded and finishes fast.
        let big_l: String = (0..700).map(|i| format!("L{i}\n")).collect();
        let big_r: String = (0..700).map(|i| format!("R{i}\n")).collect();
        let bounded = diff_texts(&big_l, &big_r, 80);
        assert_eq!(bounded.len(), 80);
        assert!(diff_texts(left, right, 0).is_empty());

        // Matrix of edge cases: empty, identical, delete-all, insert-all, duplicate lines.
        let cases = [("", ""), ("", "a\nb\n"), ("a\nb\n", ""), ("same\nlines\n", "same\nlines\n"), ("x\nx\ny\nx\n", "x\ny\ny\nx\nz\n"), ("a\nb\nc\nd\n", "d\nc\nb\na\n")];
        for (l, r) in cases {
            let d = diff_texts(l, r, 100);
            let rl: Vec<(usize, &str)> = d.iter().filter(|x| x.kind != DiffKind::Added).map(|x| (x.left_no.unwrap(), x.text.as_str())).collect();
            let rr: Vec<(usize, &str)> = d.iter().filter(|x| x.kind != DiffKind::Removed).map(|x| (x.right_no.unwrap(), x.text.as_str())).collect();
            assert_eq!(rl, l.lines().enumerate().map(|(i, s)| (i + 1, s)).collect::<Vec<_>>());
            assert_eq!(rr, r.lines().enumerate().map(|(i, s)| (i + 1, s)).collect::<Vec<_>>());
        }
    }
}
