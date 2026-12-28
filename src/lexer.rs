use crate::error::Error;

#[derive(Clone, Debug, PartialEq)]
pub enum Kw {
    Let,
    Fn,
    If,
    Elif,
    Else,
    While,
    For,
    In,
    Return,
    Break,
    Continue,
    True,
    False,
    And,
    Or,
    Not,
    TyInt,
    TyFloat,
    TyBool,
    TyStr,
    TyJson,
    TyVoid,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),
    Kw(Kw),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    Assign,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Arrow,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Int(n) => format!("integer `{}`", n),
            Tok::Float(x) => format!("float `{}`", x),
            Tok::Str(_) => "a string".to_string(),
            Tok::Ident(name) => format!("`{}`", name),
            Tok::Kw(k) => format!("keyword `{}`", kw_word(k)),
            Tok::Plus => "`+`".to_string(),
            Tok::Minus => "`-`".to_string(),
            Tok::Star => "`*`".to_string(),
            Tok::Slash => "`/`".to_string(),
            Tok::Percent => "`%`".to_string(),
            Tok::EqEq => "`==`".to_string(),
            Tok::BangEq => "`!=`".to_string(),
            Tok::Lt => "`<`".to_string(),
            Tok::Le => "`<=`".to_string(),
            Tok::Gt => "`>`".to_string(),
            Tok::Ge => "`>=`".to_string(),
            Tok::Assign => "`=`".to_string(),
            Tok::LParen => "`(`".to_string(),
            Tok::RParen => "`)`".to_string(),
            Tok::LBrace => "`{`".to_string(),
            Tok::RBrace => "`}`".to_string(),
            Tok::LBracket => "`[`".to_string(),
            Tok::RBracket => "`]`".to_string(),
            Tok::Comma => "`,`".to_string(),
            Tok::Colon => "`:`".to_string(),
            Tok::Arrow => "`->`".to_string(),
            Tok::Eof => "end of file".to_string(),
        }
    }
}

fn kw_word(k: &Kw) -> &'static str {
    match k {
        Kw::Let => "let",
        Kw::Fn => "fn",
        Kw::If => "if",
        Kw::Elif => "elif",
        Kw::Else => "else",
        Kw::While => "while",
        Kw::For => "for",
        Kw::In => "in",
        Kw::Return => "return",
        Kw::Break => "break",
        Kw::Continue => "continue",
        Kw::True => "true",
        Kw::False => "false",
        Kw::And => "and",
        Kw::Or => "or",
        Kw::Not => "not",
        Kw::TyInt => "int",
        Kw::TyFloat => "float",
        Kw::TyBool => "bool",
        Kw::TyStr => "str",
        Kw::TyJson => "json",
        Kw::TyVoid => "void",
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

pub fn lex(src: &str) -> Result<Vec<Token>, Error> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out: Vec<Token> = Vec::new();

    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\r' => {
                i += 1;
            }
            '\n' => {
                line += 1;
                i += 1;
            }
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '(' | ')' | '{' | '}' | '[' | ']' | ',' | ':' | '+' | '-' | '*' | '/' | '%' => {
                let tok = match c {
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    '[' => Tok::LBracket,
                    ']' => Tok::RBracket,
                    ',' => Tok::Comma,
                    ':' => Tok::Colon,
                    '+' => Tok::Plus,
                    '-' => {
                        if i + 1 < chars.len() && chars[i + 1] == '>' {
                            i += 1;
                            Tok::Arrow
                        } else {
                            Tok::Minus
                        }
                    }
                    '*' => Tok::Star,
                    '/' => Tok::Slash,
                    '%' => Tok::Percent,
                    _ => unreachable!(),
                };
                out.push(Token { tok, line });
                i += 1;
            }
            '=' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    i += 2;
                    out.push(Token {
                        tok: Tok::EqEq,
                        line,
                    });
                } else {
                    i += 1;
                    out.push(Token {
                        tok: Tok::Assign,
                        line,
                    });
                }
            }
            '!' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    i += 2;
                    out.push(Token {
                        tok: Tok::BangEq,
                        line,
                    });
                } else {
                    return Err(Error::new(
                        line,
                        "unexpected character `!` (use `not` or `!=`)",
                    ));
                }
            }
            '<' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    i += 2;
                    out.push(Token { tok: Tok::Le, line });
                } else {
                    i += 1;
                    out.push(Token { tok: Tok::Lt, line });
                }
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    i += 2;
                    out.push(Token { tok: Tok::Ge, line });
                } else {
                    i += 1;
                    out.push(Token { tok: Tok::Gt, line });
                }
            }
            '"' | '\'' => {
                let quote = c;
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch == quote {
                        i += 1;
                        closed = true;
                        break;
                    }
                    if ch == '\n' {
                        line += 1;
                    }
                    if ch == '\\' {
                        i += 1;
                        if i >= chars.len() {
                            break;
                        }
                        let esc = chars[i];
                        match esc {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            'r' => s.push('\r'),
                            '\\' => s.push('\\'),
                            '"' => s.push('"'),
                            '\'' => s.push('\''),
                            '0' => s.push('\0'),
                            other => {
                                return Err(Error::new(
                                    line,
                                    format!("unknown escape sequence `\\{}`", other),
                                ))
                            }
                        }
                        i += 1;
                    } else {
                        s.push(ch);
                        i += 1;
                    }
                }
                if !closed {
                    return Err(Error::new(line, "unterminated string literal"));
                }
                out.push(Token {
                    tok: Tok::Str(s),
                    line,
                });
            }
            '0'..='9' => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                let is_float =
                    i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit();
                if is_float {
                    i += 1;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    // Optional exponent, e.g. 1.5e-3
                    if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                        let save = i;
                        i += 1;
                        if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                            i += 1;
                        }
                        let digits_start = i;
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i == digits_start {
                            i = save;
                        }
                    }
                    let text: String = chars[start..i].iter().collect();
                    let v: f64 = text
                        .parse()
                        .map_err(|_| Error::new(line, "invalid float literal"))?;
                    out.push(Token {
                        tok: Tok::Float(v),
                        line,
                    });
                } else {
                    let text: String = chars[start..i].iter().collect();
                    match text.parse::<i64>() {
                        Ok(v) => out.push(Token {
                            tok: Tok::Int(v),
                            line,
                        }),
                        Err(_) => {
                            return Err(Error::new(
                                line,
                                format!("integer literal `{}` is too large", text),
                            ))
                        }
                    }
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                let kw = match text.as_str() {
                    "let" => Some(Kw::Let),
                    "fn" => Some(Kw::Fn),
                    "if" => Some(Kw::If),
                    "elif" => Some(Kw::Elif),
                    "else" => Some(Kw::Else),
                    "while" => Some(Kw::While),
                    "for" => Some(Kw::For),
                    "in" => Some(Kw::In),
                    "return" => Some(Kw::Return),
                    "break" => Some(Kw::Break),
                    "continue" => Some(Kw::Continue),
                    "true" => Some(Kw::True),
                    "false" => Some(Kw::False),
                    "and" => Some(Kw::And),
                    "or" => Some(Kw::Or),
                    "not" => Some(Kw::Not),
                    "int" => Some(Kw::TyInt),
                    "float" => Some(Kw::TyFloat),
                    "bool" => Some(Kw::TyBool),
                    "str" => Some(Kw::TyStr),
                    "json" => Some(Kw::TyJson),
                    "void" => Some(Kw::TyVoid),
                    _ => None,
                };
                match kw {
                    Some(k) => out.push(Token {
                        tok: Tok::Kw(k),
                        line,
                    }),
                    None => out.push(Token {
                        tok: Tok::Ident(text),
                        line,
                    }),
                }
            }
            other => {
                return Err(Error::new(
                    line,
                    format!("unexpected character `{}`", other),
                ))
            }
        }
    }

    out.push(Token {
        tok: Tok::Eof,
        line,
    });
    Ok(out)
}
