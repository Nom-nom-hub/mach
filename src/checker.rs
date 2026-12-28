use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::error::Error;

pub const BUILTINS: [&str; 5] = ["print", "len", "read_file", "write_file", "args"];

#[derive(Clone, Debug)]
pub struct FuncSig {
    pub params: Vec<Type>,
    pub ret: Type,
}

/// Type-check a whole program and fill in every expression's `ty`.
/// Returns the table of user function signatures for the code generator.
pub fn check(program: &mut Program) -> Result<HashMap<String, FuncSig>, Error> {
    let mut sigs: HashMap<String, FuncSig> = HashMap::new();
    for f in &program.functions {
        if BUILTINS.contains(&f.name.as_str()) {
            return Err(Error::new(
                f.line,
                format!("`{}` is a builtin function and cannot be redefined", f.name),
            ));
        }
        if sigs.contains_key(&f.name) {
            return Err(Error::new(
                f.line,
                format!("function `{}` is already defined", f.name),
            ));
        }
        let mut seen = HashSet::new();
        for (p, _) in &f.params {
            if !seen.insert(p.clone()) {
                return Err(Error::new(
                    f.line,
                    format!("duplicate parameter `{}` in function `{}`", p, f.name),
                ));
            }
        }
        sigs.insert(
            f.name.clone(),
            FuncSig {
                params: f.params.iter().map(|(_, t)| t.clone()).collect(),
                ret: f.ret.clone(),
            },
        );
    }

    for f in &mut program.functions {
        let ret = f.ret.clone();
        let line = f.line;
        let fname = f.name.clone();
        {
            let mut ck = Checker::new(&sigs, ret.clone(), true);
            ck.push_scope();
            for (name, ty) in &f.params {
                ck.define(name, ty.clone(), line)?;
            }
            let body = &mut f.body;
            ck.block_stmts(body)?;
            ck.pop_scope();
        }
        if ret != Type::Void && !block_returns(&f.body) {
            return Err(Error::new(
                line,
                format!(
                    "function `{}` must return a value of type {} on every path",
                    fname, ret
                ),
            ));
        }
    }

    {
        let mut ck = Checker::new(&sigs, Type::Void, false);
        ck.push_scope();
        ck.block_stmts(&mut program.main)?;
        ck.pop_scope();
    }

    Ok(sigs)
}

/// True if every path through this block ends in a `return`.
fn block_returns(block: &Block) -> bool {
    for s in block {
        match &s.kind {
            StmtKind::Return(_) => return true,
            StmtKind::If {
                then,
                elifs,
                else_,
                ..
            } => {
                if let Some(eb) = else_ {
                    if block_returns(then)
                        && elifs.iter().all(|(_, b)| block_returns(b))
                        && block_returns(eb)
                    {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

struct Checker<'a> {
    scopes: Vec<HashMap<String, Type>>,
    sigs: &'a HashMap<String, FuncSig>,
    ret: Type,
    in_fn: bool,
}

impl<'a> Checker<'a> {
    fn new(sigs: &'a HashMap<String, FuncSig>, ret: Type, in_fn: bool) -> Checker<'a> {
        Checker {
            scopes: Vec::new(),
            sigs,
            ret,
            in_fn,
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn lookup(&self, name: &str) -> Option<&Type> {
        for scope in self.scopes.iter().rev() {
            if let Some(t) = scope.get(name) {
                return Some(t);
            }
        }
        None
    }

    fn define(&mut self, name: &str, ty: Type, line: usize) -> Result<(), Error> {
        let scope = self.scopes.last_mut().expect("scope");
        if scope.contains_key(name) {
            return Err(Error::new(
                line,
                format!("variable `{}` is already defined in this scope", name),
            ));
        }
        scope.insert(name.to_string(), ty);
        Ok(())
    }

    fn block_stmts(&mut self, block: &mut Block) -> Result<(), Error> {
        for s in block.iter_mut() {
            self.stmt(s)?;
        }
        Ok(())
    }

    fn scoped_block(&mut self, block: &mut Block) -> Result<(), Error> {
        self.push_scope();
        let r = self.block_stmts(block);
        self.pop_scope();
        r
    }

    fn stmt(&mut self, s: &mut Stmt) -> Result<(), Error> {
        let line = s.line;
        match &mut s.kind {
            StmtKind::Let { name, ann, expr } => {
                let ty = if let Some(ann) = ann {
                    let t = self.expr(expr, Some(ann))?;
                    self.no_void(&t, expr.line)?;
                    if !t.assignable_to(ann) {
                        return Err(Error::new(
                            expr.line,
                            format!(
                                "cannot assign a value of type {} to `{}` of type {}",
                                t, name, ann
                            ),
                        ));
                    }
                    ann.clone()
                } else {
                    let t = self.expr(expr, None)?;
                    self.no_void(&t, expr.line)?;
                    t
                };
                self.define(name, ty, line)?;
            }
            StmtKind::Assign { name, expr } => {
                let var_ty = match self.lookup(name) {
                    Some(t) => t.clone(),
                    None => {
                        return Err(Error::new(
                            line,
                            format!("undefined variable `{}` (define it with `let` first)", name),
                        ))
                    }
                };
                let t = self.expr(expr, Some(&var_ty))?;
                self.no_void(&t, expr.line)?;
                if !t.assignable_to(&var_ty) {
                    return Err(Error::new(
                        expr.line,
                        format!(
                            "cannot assign a value of type {} to `{}` of type {}",
                            t, name, var_ty
                        ),
                    ));
                }
            }
            StmtKind::If {
                cond,
                then,
                elifs,
                else_,
            } => {
                let ct = self.expr(cond, None)?;
                self.require_bool(&ct, cond.line, "if")?;
                self.scoped_block(then)?;
                for (c, b) in elifs.iter_mut() {
                    let ct = self.expr(c, None)?;
                    self.require_bool(&ct, c.line, "elif")?;
                    self.scoped_block(b)?;
                }
                if let Some(b) = else_ {
                    self.scoped_block(b)?;
                }
            }
            StmtKind::While { cond, body } => {
                let ct = self.expr(cond, None)?;
                self.require_bool(&ct, cond.line, "while")?;
                self.scoped_block(body)?;
            }
            StmtKind::For { var, iter, body } => {
                let it = self.expr(iter, None)?;
                let elem = match &it {
                    Type::List(elem) => (**elem).clone(),
                    other => {
                        return Err(Error::new(
                            iter.line,
                            format!("`for` needs a list, found {}", other),
                        ))
                    }
                };
                self.push_scope();
                let r = (|| -> Result<(), Error> {
                    self.define(var, elem, line)?;
                    self.block_stmts(body)
                })();
                self.pop_scope();
                r?;
            }
            StmtKind::Return(value) => {
                if !self.in_fn {
                    return Err(Error::new(
                        line,
                        "`return` can only be used inside a function",
                    ));
                }
                let ret = self.ret.clone();
                match value {
                    None => {
                        if ret != Type::Void {
                            return Err(Error::new(
                                line,
                                format!("this function must return a value of type {}", ret),
                            ));
                        }
                    }
                    Some(e) => {
                        if ret == Type::Void {
                            return Err(Error::new(
                                e.line,
                                "cannot return a value from a function that returns void",
                            ));
                        }
                        let t = self.expr(e, Some(&ret))?;
                        self.no_void(&t, e.line)?;
                        if !t.assignable_to(&ret) {
                            return Err(Error::new(
                                e.line,
                                format!("cannot return a value of type {} from a function returning {}", t, ret),
                            ));
                        }
                    }
                }
            }
            StmtKind::Expr(e) => {
                self.expr(e, None)?;
            }
        }
        Ok(())
    }

    fn require_bool(&self, t: &Type, line: usize, what: &str) -> Result<(), Error> {
        if *t == Type::Bool {
            Ok(())
        } else {
            Err(Error::new(
                line,
                format!("`{}` condition must be bool, found {}", what, t),
            ))
        }
    }

    fn no_void(&self, t: &Type, line: usize) -> Result<(), Error> {
        if *t == Type::Void {
            Err(Error::new(line, "this expression has no value"))
        } else {
            Ok(())
        }
    }

    fn expr(&mut self, e: &mut Expr, expected: Option<&Type>) -> Result<Type, Error> {
        let line = e.line;
        let ty = match &mut e.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Str(_) => Type::Str,
            ExprKind::Var(name) => match self.lookup(name) {
                Some(t) => t.clone(),
                None => {
                    return Err(Error::new(
                        line,
                        format!("undefined variable `{}`", name),
                    ))
                }
            },
            ExprKind::List(items) => {
                let expected_elem = match expected {
                    Some(Type::List(t)) => Some((**t).clone()),
                    _ => None,
                };
                if items.is_empty() {
                    match expected_elem {
                        Some(t) => Type::list_of(t),
                        None => {
                            return Err(Error::new(
                                line,
                                "cannot infer the type of an empty list; add a type annotation, for example `let xs: [int] = []`",
                            ))
                        }
                    }
                } else if let Some(et) = expected_elem {
                    for item in items.iter_mut() {
                        let t = self.expr(item, Some(&et))?;
                        self.no_void(&t, item.line)?;
                        if !t.assignable_to(&et) {
                            return Err(Error::new(
                                item.line,
                                format!(
                                    "list element has type {}, expected {}",
                                    t, et
                                ),
                            ));
                        }
                    }
                    Type::list_of(et)
                } else {
                    let mut elem_ty: Option<Type> = None;
                    for item in items.iter_mut() {
                        // Later elements see the type inferred so far, so
                        // `[[1, 2], []]` can type the empty inner list.
                        let hint = elem_ty.clone();
                        let t = self.expr(item, hint.as_ref())?;
                        self.no_void(&t, item.line)?;
                        if t == Type::Unknown || t == Type::Error {
                            return Err(Error::new(
                                item.line,
                                "cannot infer list element type; add a type annotation",
                            ));
                        }
                        elem_ty = match elem_ty {
                            None => Some(t),
                            Some(prev) => {
                                if prev == t {
                                    Some(prev)
                                } else if let Some(p) = Type::promote(&prev, &t) {
                                    Some(p)
                                } else {
                                    return Err(Error::new(
                                        item.line,
                                        format!(
                                            "list elements must all have the same type (found {} and {})",
                                            prev, t
                                        ),
                                    ));
                                }
                            }
                        };
                    }
                    Type::list_of(elem_ty.unwrap_or(Type::Unknown))
                }
            }
            ExprKind::Unary { op, expr } => {
                let t = self.expr(expr, None)?;
                self.no_void(&t, expr.line)?;
                match op {
                    UnOp::Neg => match t {
                        Type::Int | Type::Float => t,
                        other => {
                            return Err(Error::new(
                                line,
                                format!("operator `-` needs a number, found {}", other),
                            ))
                        }
                    },
                    UnOp::Not => {
                        if t != Type::Bool {
                            return Err(Error::new(
                                line,
                                format!("operator `not` needs a bool, found {}", t),
                            ));
                        }
                        Type::Bool
                    }
                }
            }
            ExprKind::Binary { op, left, right } => {
                let lt = self.expr(left, None)?;
                let rt = self.expr(right, None)?;
                self.no_void(&lt, left.line)?;
                self.no_void(&rt, right.line)?;
                let op = *op;
                match op {
                    BinOp::Add => {
                        if lt == Type::Str || rt == Type::Str {
                            for (t, l) in [(&lt, left.line), (&rt, right.line)] {
                                match t {
                                    Type::Int | Type::Float | Type::Bool | Type::Str => {}
                                    other => {
                                        return Err(Error::new(
                                            l,
                                            format!("operator `+` cannot join str and {}", other),
                                        ))
                                    }
                                }
                            }
                            Type::Str
                        } else {
                            match Type::promote(&lt, &rt) {
                                Some(t) => t,
                                None => {
                                    return Err(Error::new(
                                        line,
                                        format!(
                                            "operator `+` cannot be used on {} and {}",
                                            lt, rt
                                        ),
                                    ))
                                }
                            }
                        }
                    }
                    BinOp::Sub | BinOp::Mul | BinOp::Div => match Type::promote(&lt, &rt) {
                        Some(t) => t,
                        None => {
                            return Err(Error::new(
                                line,
                                format!(
                                    "operator `{}` cannot be used on {} and {}",
                                    op.symbol(),
                                    lt,
                                    rt
                                ),
                            ))
                        }
                    },
                    BinOp::Mod => {
                        if lt == Type::Int && rt == Type::Int {
                            Type::Int
                        } else {
                            return Err(Error::new(
                                line,
                                format!(
                                    "operator `%` needs two ints, found {} and {}",
                                    lt, rt
                                ),
                            ));
                        }
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        if lt == Type::Str && rt == Type::Str {
                            Type::Bool
                        } else if Type::promote(&lt, &rt).is_some() {
                            Type::Bool
                        } else {
                            return Err(Error::new(
                                line,
                                format!(
                                    "operator `{}` cannot compare {} and {}",
                                    op.symbol(),
                                    lt,
                                    rt
                                ),
                            ));
                        }
                    }
                    BinOp::Eq | BinOp::Ne => {
                        let ok = (lt == Type::Str && rt == Type::Str)
                            || (lt == Type::Bool && rt == Type::Bool)
                            || Type::promote(&lt, &rt).is_some();
                        if ok {
                            Type::Bool
                        } else {
                            return Err(Error::new(
                                line,
                                format!(
                                    "operator `{}` cannot compare {} and {}",
                                    op.symbol(),
                                    lt,
                                    rt
                                ),
                            ));
                        }
                    }
                    BinOp::And | BinOp::Or => {
                        if lt == Type::Bool && rt == Type::Bool {
                            Type::Bool
                        } else {
                            return Err(Error::new(
                                line,
                                format!(
                                    "operator `{}` needs two bools, found {} and {}",
                                    op.symbol(),
                                    lt,
                                    rt
                                ),
                            ));
                        }
                    }
                }
            }
            ExprKind::Call { name, args } => self.call(name, args, line)?,
            ExprKind::Index { target, index } => {
                let tt = self.expr(target, None)?;
                let it = self.expr(index, None)?;
                self.no_void(&tt, target.line)?;
                if it != Type::Int {
                    return Err(Error::new(
                        index.line,
                        format!("index must be int, found {}", it),
                    ));
                }
                match tt {
                    Type::List(elem) => *elem,
                    Type::Str => Type::Str,
                    other => {
                        return Err(Error::new(
                            line,
                            format!("cannot index a value of type {}", other),
                        ))
                    }
                }
            }
        };
        e.ty = ty.clone();
        Ok(ty)
    }

    fn call(&mut self, name: &str, args: &mut [Expr], line: usize) -> Result<Type, Error> {
        match name {
            "print" => {
                for a in args.iter_mut() {
                    let t = self.expr(a, None)?;
                    self.no_void(&t, a.line)?;
                    if matches!(t, Type::List(_)) {
                        return Err(Error::new(
                            a.line,
                            "cannot print a list in v0.1",
                        ));
                    }
                }
                Ok(Type::Void)
            }
            "len" => {
                self.arity(name, args.len(), 1, line)?;
                let t = self.expr(&mut args[0], None)?;
                self.no_void(&t, args[0].line)?;
                match t {
                    Type::Str | Type::List(_) => Ok(Type::Int),
                    other => Err(Error::new(
                        line,
                        format!("`len` needs a str or a list, found {}", other),
                    )),
                }
            }
            "read_file" => {
                self.arity(name, args.len(), 1, line)?;
                self.check_arg(&mut args[0], &Type::Str, name, 0)?;
                Ok(Type::Str)
            }
            "write_file" => {
                self.arity(name, args.len(), 2, line)?;
                self.check_arg(&mut args[0], &Type::Str, name, 0)?;
                self.check_arg(&mut args[1], &Type::Str, name, 1)?;
                Ok(Type::Int)
            }
            "args" => {
                self.arity(name, args.len(), 0, line)?;
                Ok(Type::list_of(Type::Str))
            }
            _ => {
                let sig = match self.sigs.get(name) {
                    Some(s) => s.clone(),
                    None => {
                        return Err(Error::new(
                            line,
                            format!("unknown function `{}`", name),
                        ))
                    }
                };
                if args.len() != sig.params.len() {
                    return Err(Error::new(
                        line,
                        format!(
                            "function `{}` expects {} argument(s), found {}",
                            name,
                            sig.params.len(),
                            args.len()
                        ),
                    ));
                }
                for (i, a) in args.iter_mut().enumerate() {
                    let want = sig.params[i].clone();
                    self.check_arg(a, &want, name, i)?;
                }
                Ok(sig.ret)
            }
        }
    }

    fn arity(&self, name: &str, got: usize, want: usize, line: usize) -> Result<(), Error> {
        if got == want {
            Ok(())
        } else {
            Err(Error::new(
                line,
                format!(
                    "`{}` expects {} argument(s), found {}",
                    name, want, got
                ),
            ))
        }
    }

    fn check_arg(
        &mut self,
        arg: &mut Expr,
        want: &Type,
        fname: &str,
        idx: usize,
    ) -> Result<(), Error> {
        let t = self.expr(arg, Some(want))?;
        self.no_void(&t, arg.line)?;
        if !t.assignable_to(want) {
            return Err(Error::new(
                arg.line,
                format!(
                    "argument {} of `{}` has type {}, expected {}",
                    idx + 1,
                    fname,
                    t,
                    want,
                ),
            ));
        }
        Ok(())
    }
}
