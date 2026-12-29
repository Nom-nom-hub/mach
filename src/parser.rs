use crate::ast::*;
use crate::error::Error;
use crate::lexer::{Kw, Tok, Token};

pub fn parse(tokens: Vec<Token>) -> Result<Program, Error> {
    let mut p = Parser { tokens, pos: 0 };
    p.program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        let idx = (self.pos + n).min(self.tokens.len() - 1);
        &self.tokens[idx].tok
    }

    fn line(&self) -> usize {
        self.tokens[self.pos].line
    }

    fn advance(&mut self) -> Token {
        let t = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, Error> {
        Err(Error::new(self.line(), msg))
    }

    fn expect(&mut self, want: &Tok, what: &str) -> Result<(), Error> {
        if self.peek() == want {
            self.advance();
            Ok(())
        } else if what.is_empty() {
            self.err(format!(
                "expected {}, found {}",
                want.describe(),
                self.peek().describe()
            ))
        } else {
            self.err(format!(
                "expected {} {}, found {}",
                want.describe(),
                what,
                self.peek().describe()
            ))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<String, Error> {
        match self.peek().clone() {
            Tok::Ident(name) => {
                self.advance();
                Ok(name)
            }
            other => self.err(format!(
                "expected {} name, found {}",
                what,
                other.describe()
            )),
        }
    }

    fn program(&mut self) -> Result<Program, Error> {
        let mut functions = Vec::new();
        let mut main = Vec::new();
        loop {
            match self.peek() {
                Tok::Eof => break,
                Tok::Kw(Kw::Fn) => functions.push(self.func()?),
                _ => main.push(self.stmt()?),
            }
        }
        Ok(Program { functions, main })
    }

    fn func(&mut self) -> Result<Func, Error> {
        let line = self.line();
        self.advance(); // fn
        let name = self.expect_ident("function")?;
        self.expect(&Tok::LParen, "")?;
        let mut params = Vec::new();
        if self.peek() != &Tok::RParen {
            loop {
                let pname = self.expect_ident("parameter")?;
                self.expect(&Tok::Colon, "after parameter name")?;
                let pty = self.type_()?;
                if pty == Type::Void {
                    return self.err("parameter cannot have type void");
                }
                params.push((pname, pty));
                if self.peek() == &Tok::Comma {
                    self.advance();
                    if self.peek() == &Tok::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(&Tok::RParen, "")?;
        let ret = if self.peek() == &Tok::Arrow {
            self.advance();
            let t = self.type_()?;
            if t == Type::Void {
                Type::Void
            } else {
                t
            }
        } else {
            Type::Void
        };
        let body = self.block()?;
        Ok(Func {
            name,
            params,
            ret,
            body,
            line,
        })
    }

    fn type_(&mut self) -> Result<Type, Error> {
        match self.peek().clone() {
            Tok::Kw(Kw::TyInt) => {
                self.advance();
                Ok(Type::Int)
            }
            Tok::Kw(Kw::TyFloat) => {
                self.advance();
                Ok(Type::Float)
            }
            Tok::Kw(Kw::TyBool) => {
                self.advance();
                Ok(Type::Bool)
            }
            Tok::Kw(Kw::TyStr) => {
                self.advance();
                Ok(Type::Str)
            }
            Tok::Kw(Kw::TyJson) => {
                self.advance();
                Ok(Type::Json)
            }
            Tok::Kw(Kw::TyVoid) => {
                self.advance();
                Ok(Type::Void)
            }
            Tok::LBracket => {
                self.advance();
                let inner = self.type_()?;
                if inner == Type::Void {
                    return self.err("list element type cannot be void");
                }
                self.expect(&Tok::RBracket, "to close list type")?;
                Ok(Type::list_of(inner))
            }
            Tok::LBrace => {
                self.advance();
                let key = self.type_()?;
                if key != Type::Str {
                    return self.err("map keys must be str");
                }
                self.expect(&Tok::Colon, "between map key and value types")?;
                let val = self.type_()?;
                if val == Type::Void {
                    return self.err("map value type cannot be void");
                }
                self.expect(&Tok::RBrace, "to close map type")?;
                Ok(Type::Map(Box::new(key), Box::new(val)))
            }
            other => self.err(format!(
                "expected a type (int, float, bool, str, json, [T], {{str: T}}), found {}",
                other.describe()
            )),
        }
    }

    fn block(&mut self) -> Result<Block, Error> {
        self.expect(&Tok::LBrace, "to open a block")?;
        let mut stmts = Vec::new();
        loop {
            match self.peek() {
                Tok::RBrace => {
                    self.advance();
                    break;
                }
                Tok::Eof => return self.err("expected `}` to close block, found end of file"),
                _ => stmts.push(self.stmt()?),
            }
        }
        Ok(stmts)
    }

    fn stmt(&mut self) -> Result<Stmt, Error> {
        let line = self.line();
        match self.peek().clone() {
            Tok::Kw(Kw::Let) => {
                self.advance();
                let name = self.expect_ident("variable")?;
                let ann = if self.peek() == &Tok::Colon {
                    self.advance();
                    Some(self.type_()?)
                } else {
                    None
                };
                self.expect(&Tok::Assign, "after variable name")?;
                let expr = self.expr()?;
                if let Some(t) = &ann {
                    if *t == Type::Void {
                        return Err(Error::new(line, "a variable cannot have type void"));
                    }
                }
                Ok(Stmt {
                    kind: StmtKind::Let { name, ann, expr },
                    line,
                })
            }
            Tok::Kw(Kw::If) => {
                self.advance();
                let cond = self.expr()?;
                let then = self.block()?;
                let mut elifs = Vec::new();
                while self.peek() == &Tok::Kw(Kw::Elif) {
                    self.advance();
                    let c = self.expr()?;
                    let b = self.block()?;
                    elifs.push((c, b));
                }
                let else_ = if self.peek() == &Tok::Kw(Kw::Else) {
                    self.advance();
                    Some(self.block()?)
                } else {
                    None
                };
                Ok(Stmt {
                    kind: StmtKind::If {
                        cond,
                        then,
                        elifs,
                        else_,
                    },
                    line,
                })
            }
            Tok::Kw(Kw::While) => {
                self.advance();
                let cond = self.expr()?;
                let body = self.block()?;
                Ok(Stmt {
                    kind: StmtKind::While { cond, body },
                    line,
                })
            }
            Tok::Kw(Kw::For) => {
                self.advance();
                let var = self.expect_ident("loop variable")?;
                self.expect(&Tok::Kw(Kw::In), "after loop variable")?;
                let iter = self.expr()?;
                let body = self.block()?;
                Ok(Stmt {
                    kind: StmtKind::For { var, iter, body },
                    line,
                })
            }
            Tok::Kw(Kw::Break) => {
                self.advance();
                Ok(Stmt {
                    kind: StmtKind::Break,
                    line,
                })
            }
            Tok::Kw(Kw::Continue) => {
                self.advance();
                Ok(Stmt {
                    kind: StmtKind::Continue,
                    line,
                })
            }
            Tok::Kw(Kw::Return) => {
                self.advance();
                if self.can_start_expr() {
                    let e = self.expr()?;
                    Ok(Stmt {
                        kind: StmtKind::Return(Some(e)),
                        line,
                    })
                } else {
                    Ok(Stmt {
                        kind: StmtKind::Return(None),
                        line,
                    })
                }
            }
            Tok::Ident(name) if self.peek_at(1) == &Tok::Assign => {
                self.advance();
                self.advance();
                let expr = self.expr()?;
                Ok(Stmt {
                    kind: StmtKind::Assign { name, expr },
                    line,
                })
            }
            _ => {
                let e = self.expr()?;
                if self.peek() == &Tok::Assign {
                    let eq_line = self.line();
                    self.advance();
                    match e.kind {
                        ExprKind::Index { target, index } => match target.kind {
                            ExprKind::Var(name) => {
                                let value = self.expr()?;
                                Ok(Stmt {
                                    kind: StmtKind::AssignIndex {
                                        name,
                                        index: *index,
                                        value,
                                    },
                                    line,
                                })
                            }
                            _ => Err(Error::new(
                                eq_line,
                                "nested index assignment is not supported; assign the inner value to a variable first",
                            )),
                        },
                        _ => Err(Error::new(
                            eq_line,
                            "can only assign to a variable or one index, like `xs[i] = v`",
                        )),
                    }
                } else {
                    Ok(Stmt {
                        kind: StmtKind::Expr(e),
                        line,
                    })
                }
            }
        }
    }

    fn can_start_expr(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Int(_)
                | Tok::Float(_)
                | Tok::Str(_)
                | Tok::Ident(_)
                | Tok::Kw(Kw::True)
                | Tok::Kw(Kw::False)
                | Tok::Kw(Kw::Not)
                | Tok::LParen
                | Tok::LBracket
                | Tok::LBrace
                | Tok::Minus
        )
    }

    fn expr(&mut self) -> Result<Expr, Error> {
        self.or_expr()
    }

    fn or_expr(&mut self) -> Result<Expr, Error> {
        let mut left = self.and_expr()?;
        while self.peek() == &Tok::Kw(Kw::Or) {
            let line = self.line();
            self.advance();
            let right = self.and_expr()?;
            left = Expr::new(
                ExprKind::Binary {
                    op: BinOp::Or,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
            );
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> Result<Expr, Error> {
        let mut left = self.not_expr()?;
        while self.peek() == &Tok::Kw(Kw::And) {
            let line = self.line();
            self.advance();
            let right = self.not_expr()?;
            left = Expr::new(
                ExprKind::Binary {
                    op: BinOp::And,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
            );
        }
        Ok(left)
    }

    fn not_expr(&mut self) -> Result<Expr, Error> {
        if self.peek() == &Tok::Kw(Kw::Not) {
            let line = self.line();
            self.advance();
            let e = self.not_expr()?;
            return Ok(Expr::new(
                ExprKind::Unary {
                    op: UnOp::Not,
                    expr: Box::new(e),
                },
                line,
            ));
        }
        self.cmp_expr()
    }

    fn cmp_expr(&mut self) -> Result<Expr, Error> {
        let mut left = self.add_expr()?;
        loop {
            let op = match self.peek() {
                Tok::EqEq => BinOp::Eq,
                Tok::BangEq => BinOp::Ne,
                Tok::Lt => BinOp::Lt,
                Tok::Le => BinOp::Le,
                Tok::Gt => BinOp::Gt,
                Tok::Ge => BinOp::Ge,
                Tok::Kw(Kw::In) => BinOp::In,
                _ => break,
            };
            let line = self.line();
            self.advance();
            let right = self.add_expr()?;
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
            );
        }
        Ok(left)
    }

    fn add_expr(&mut self) -> Result<Expr, Error> {
        let mut left = self.mul_expr()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            let line = self.line();
            self.advance();
            let right = self.mul_expr()?;
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
            );
        }
        Ok(left)
    }

    fn mul_expr(&mut self) -> Result<Expr, Error> {
        let mut left = self.unary_expr()?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Mod,
                _ => break,
            };
            let line = self.line();
            self.advance();
            let right = self.unary_expr()?;
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                line,
            );
        }
        Ok(left)
    }

    fn unary_expr(&mut self) -> Result<Expr, Error> {
        if self.peek() == &Tok::Minus {
            let line = self.line();
            self.advance();
            let e = self.unary_expr()?;
            return Ok(Expr::new(
                ExprKind::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(e),
                },
                line,
            ));
        }
        self.postfix_expr()
    }

    fn postfix_expr(&mut self) -> Result<Expr, Error> {
        let mut e = self.primary_expr()?;
        loop {
            match self.peek() {
                Tok::LParen => {
                    let line = self.line();
                    let name = match &e.kind {
                        ExprKind::Var(n) => n.clone(),
                        _ => {
                            return Err(Error::new(
                                line,
                                "only named functions can be called",
                            ))
                        }
                    };
                    self.advance();
                    let mut args = Vec::new();
                    if self.peek() != &Tok::RParen {
                        loop {
                            args.push(self.expr()?);
                            if self.peek() == &Tok::Comma {
                                self.advance();
                                if self.peek() == &Tok::RParen {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(&Tok::RParen, "to close call")?;
                    e = Expr::new(ExprKind::Call { name, args }, line);
                }
                Tok::LBracket => {
                    let line = self.line();
                    self.advance();
                    let idx = self.expr()?;
                    self.expect(&Tok::RBracket, "to close index")?;
                    e = Expr::new(
                        ExprKind::Index {
                            target: Box::new(e),
                            index: Box::new(idx),
                        },
                        line,
                    );
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn primary_expr(&mut self) -> Result<Expr, Error> {
        let line = self.line();
        let tok = self.peek().clone();
        match tok {
            Tok::Int(v) => {
                self.advance();
                Ok(Expr::new(ExprKind::Int(v), line))
            }
            Tok::Float(v) => {
                self.advance();
                Ok(Expr::new(ExprKind::Float(v), line))
            }
            Tok::Str(s) => {
                self.advance();
                Ok(Expr::new(ExprKind::Str(s), line))
            }
            Tok::Kw(Kw::True) => {
                self.advance();
                Ok(Expr::new(ExprKind::Bool(true), line))
            }
            Tok::Kw(Kw::False) => {
                self.advance();
                Ok(Expr::new(ExprKind::Bool(false), line))
            }
            Tok::Ident(name) => {
                self.advance();
                Ok(Expr::new(ExprKind::Var(name), line))
            }
            Tok::LParen => {
                self.advance();
                let e = self.expr()?;
                self.expect(&Tok::RParen, "to close `(`")?;
                Ok(e)
            }
            Tok::LBracket => {
                self.advance();
                let mut items = Vec::new();
                if self.peek() != &Tok::RBracket {
                    loop {
                        items.push(self.expr()?);
                        if self.peek() == &Tok::Comma {
                            self.advance();
                            if self.peek() == &Tok::RBracket {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(&Tok::RBracket, "to close list literal")?;
                Ok(Expr::new(ExprKind::List(items), line))
            }
            Tok::LBrace => {
                self.advance();
                let mut pairs = Vec::new();
                if self.peek() != &Tok::RBrace {
                    loop {
                        let key = self.expr()?;
                        self.expect(&Tok::Colon, "after map key")?;
                        let value = self.expr()?;
                        pairs.push((key, value));
                        if self.peek() == &Tok::Comma {
                            self.advance();
                            if self.peek() == &Tok::RBrace {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(&Tok::RBrace, "to close map literal")?;
                Ok(Expr::new(ExprKind::Map(pairs), line))
            }
            other => Err(Error::new(
                line,
                format!("expected an expression, found {}", other.describe()),
            )),
        }
    }
}
