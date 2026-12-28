use std::collections::HashMap;
use std::fmt::Write as _;

use crate::ast::*;
use crate::checker::FuncSig;

const RUNTIME: &str = include_str!("runtime.c");

struct Shared<'s> {
    sigs: &'s HashMap<String, FuncSig>,
    literals: Vec<String>,
    lit_map: HashMap<String, String>,
    lit_count: usize,
}

struct Temp {
    cname: String,
    ty: Type,
    consumed: bool,
}

struct Scope {
    vars: HashMap<String, (String, Type)>,
    heap: Vec<(String, Type)>,
}

struct FnGen<'s, 'a> {
    sh: &'a mut Shared<'s>,
    body: String,
    indent: usize,
    scopes: Vec<Scope>,
    temps: Vec<Temp>,
    counter: usize,
    ret: Type,
}

fn is_heap(t: &Type) -> bool {
    matches!(t, Type::Str | Type::List(_))
}

fn ctype(t: &Type) -> &'static str {
    match t {
        Type::Int => "int64_t",
        Type::Float => "double",
        Type::Bool => "bool",
        Type::Str => "TkStr*",
        Type::List(_) => "TkList*",
        Type::Void => "void",
        Type::Unknown | Type::Error => "void",
    }
}

fn release_call(ty: &Type, cname: &str) -> String {
    match ty {
        Type::Str => format!("tk_str_release({});", cname),
        Type::List(_) => format!("tk_list_release({});", cname),
        _ => String::new(),
    }
}

/// Cast a C expression from `from` to `to`. Only int -> float needs code.
fn cast(c: &str, from: &Type, to: &Type) -> String {
    if from == to {
        c.to_string()
    } else if *from == Type::Int && *to == Type::Float {
        format!("(double)({})", c)
    } else {
        c.to_string()
    }
}

fn c_float(v: f64) -> String {
    let s = format!("{:?}", v);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{}.0", s)
    }
}

fn c_escape(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{:03o}", b);
            }
        }
    }
    out
}

/// True when `e` is a `+` chain whose leftmost operand is the variable `name`.
fn is_str_append(e: &Expr, name: &str) -> bool {
    match &e.kind {
        ExprKind::Var(n) => e.ty == Type::Str && n == name,
        ExprKind::Binary {
            op: BinOp::Add,
            left,
            ..
        } if e.ty == Type::Str => left.ty == Type::Str && is_str_append(left, name),
        _ => false,
    }
}

pub fn generate(program: &Program, sigs: &HashMap<String, FuncSig>) -> String {
    let mut sh = Shared {
        sigs,
        literals: Vec::new(),
        lit_map: HashMap::new(),
        lit_count: 0,
    };

    let mut out = String::new();
    out.push_str(RUNTIME);
    out.push_str("\n/* ---- generated code ---- */\n");

    for f in &program.functions {
        let params: Vec<&str> = f.params.iter().map(|(_, t)| ctype(t)).collect();
        let plist = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        let _ = writeln!(
            out,
            "static {} fn_{}({});",
            ctype(&f.ret),
            f.name,
            plist
        );
    }
    out.push('\n');

    let mut fn_bodies = String::new();
    for f in &program.functions {
        let mut fc = FnGen::new(&mut sh, f.ret.clone());
        fc.push_scope();
        let mut pdecls: Vec<String> = Vec::new();
        for (name, ty) in &f.params {
            let cname = fc.new_var_name(name);
            fc.define(name, &cname, ty.clone());
            pdecls.push(format!("{} {}", ctype(ty), cname));
        }
        fc.gen_stmts(&f.body);
        fc.pop_scope();
        let plist = if pdecls.is_empty() {
            "void".to_string()
        } else {
            pdecls.join(", ")
        };
        let _ = writeln!(
            fn_bodies,
            "static {} fn_{}({}) {{\n{}}}\n",
            ctype(&f.ret),
            f.name,
            plist,
            fc.body
        );
    }

    let mut fc = FnGen::new(&mut sh, Type::Void);
    fc.push_scope();
    fc.gen_stmts(&program.main);
    fc.pop_scope();
    let main_body = fc.body;

    out.push_str("/* string literals */\n");
    for lit in &sh.literals {
        out.push_str(lit);
        out.push('\n');
    }
    out.push('\n');
    out.push_str(&fn_bodies);
    out.push_str("int main(int argc, char **argv) {\n    tk_argc = argc;\n    tk_argv = argv;\n");
    out.push_str(&main_body);
    out.push_str("    return 0;\n}\n");
    out
}

impl<'s, 'a> FnGen<'s, 'a> {
    fn new(sh: &'a mut Shared<'s>, ret: Type) -> FnGen<'s, 'a> {
        FnGen {
            sh,
            body: String::new(),
            indent: 1,
            scopes: Vec::new(),
            temps: Vec::new(),
            counter: 0,
            ret,
        }
    }

    fn emit(&mut self, line: &str) {
        for _ in 0..self.indent {
            self.body.push_str("    ");
        }
        self.body.push_str(line);
        self.body.push('\n');
    }

    fn new_tmp_name(&mut self) -> String {
        self.counter += 1;
        format!("t{}", self.counter)
    }

    fn new_var_name(&mut self, name: &str) -> String {
        self.counter += 1;
        format!("v_{}_{}", name, self.counter)
    }

    fn push_scope(&mut self) {
        self.scopes.push(Scope {
            vars: HashMap::new(),
            heap: Vec::new(),
        });
    }

    fn pop_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            for (cname, ty) in scope.heap.into_iter().rev() {
                let line = release_call(&ty, &cname);
                self.emit(&line);
            }
        }
    }

    fn release_all_locals(&mut self) {
        let mut lines: Vec<String> = Vec::new();
        for scope in self.scopes.iter().rev() {
            for (cname, ty) in scope.heap.iter().rev() {
                lines.push(release_call(ty, cname));
            }
        }
        for line in lines {
            self.emit(&line);
        }
    }

    fn define(&mut self, name: &str, cname: &str, ty: Type) {
        let scope = self.scopes.last_mut().expect("scope");
        if is_heap(&ty) {
            scope.heap.push((cname.to_string(), ty.clone()));
        }
        scope
            .vars
            .insert(name.to_string(), (cname.to_string(), ty));
    }

    fn define_hidden(&mut self, cname: &str, ty: Type) {
        let scope = self.scopes.last_mut().expect("scope");
        if is_heap(&ty) {
            scope.heap.push((cname.to_string(), ty));
        }
    }

    fn lookup(&self, name: &str) -> Option<(String, Type)> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.vars.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    fn add_temp(&mut self, cname: &str, ty: &Type) {
        if is_heap(ty) {
            self.temps.push(Temp {
                cname: cname.to_string(),
                ty: ty.clone(),
                consumed: false,
            });
        }
    }

    fn mark_consumed(&mut self, cname: &str) {
        for t in self.temps.iter_mut() {
            if t.cname == cname {
                t.consumed = true;
            }
        }
    }

    fn flush_temps(&mut self) {
        let temps = std::mem::take(&mut self.temps);
        for t in temps.into_iter().rev() {
            if !t.consumed {
                let line = release_call(&t.ty, &t.cname);
                self.emit(&line);
            }
        }
    }

    fn str_literal(&mut self, s: &str) -> String {
        if let Some(name) = self.sh.lit_map.get(s) {
            return format!("(&{})", name);
        }
        let name = format!("tk_lit_{}", self.sh.lit_count);
        self.sh.lit_count += 1;
        let def = format!(
            "static TkStr {} = {{ TK_IMMORTAL, {}, 0, (char*)\"{}\" }};",
            name,
            s.len(),
            c_escape(s)
        );
        self.sh.literals.push(def);
        self.sh.lit_map.insert(s.to_string(), name.clone());
        format!("(&{})", name)
    }

    fn gen_stmts(&mut self, block: &Block) {
        for s in block {
            self.stmt(s);
        }
    }

    fn gen_block(&mut self, block: &Block) {
        self.emit("{");
        self.indent += 1;
        self.push_scope();
        self.gen_stmts(block);
        self.pop_scope();
        self.indent -= 1;
        self.emit("}");
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let { name, ann, expr } => {
                let target_ty = ann.clone().unwrap_or_else(|| expr.ty.clone());
                let c = self.gen_expr(expr, false);
                let c = cast(&c, &expr.ty, &target_ty);
                let cname = self.new_var_name(name);
                self.emit(&format!("{} {} = {};", ctype(&target_ty), cname, c));
                if is_heap(&target_ty) {
                    self.mark_consumed(&c);
                }
                self.define(name, &cname, target_ty);
                self.flush_temps();
            }
            StmtKind::Assign { name, expr } => {
                let (cname, ty) = self.lookup(name).expect("checked assignment target");
                let append = ty == Type::Str && is_str_append(expr, name);
                let c = self.gen_expr(expr, append);
                let c = cast(&c, &expr.ty, &ty);
                if is_heap(&ty) {
                    self.mark_consumed(&c);
                    if !append {
                        let rel = release_call(&ty, &cname);
                        self.emit(&rel);
                    }
                }
                self.emit(&format!("{} = {};", cname, c));
                self.flush_temps();
            }
            StmtKind::If {
                cond,
                then,
                elifs,
                else_,
            } => {
                self.gen_if_chain(cond, then, elifs, else_.as_ref());
            }
            StmtKind::While { cond, body } => {
                self.emit("for (;;) {");
                self.indent += 1;
                let c = self.gen_expr(cond, false);
                let cname = self.new_tmp_name();
                self.emit(&format!("bool {} = {};", cname, c));
                self.flush_temps();
                self.emit(&format!("if (!{}) break;", cname));
                self.gen_block(body);
                self.indent -= 1;
                self.emit("}");
            }
            StmtKind::For { var, iter, body } => {
                let elem_ty = match &iter.ty {
                    Type::List(t) => (**t).clone(),
                    _ => unreachable!("checker guarantees a list"),
                };
                self.emit("{");
                self.indent += 1;
                self.push_scope();
                let list_c = self.gen_expr(iter, false);
                let list_var = self.new_var_name("list");
                self.emit(&format!("TkList* {} = {};", list_var, list_c));
                self.mark_consumed(&list_c);
                self.define_hidden(&list_var, iter.ty.clone());
                let idx = self.new_tmp_name();
                self.emit(&format!("int64_t {} = 0;", idx));
                self.flush_temps();
                self.emit(&format!("while ({} < {}->len) {{", idx, list_var));
                self.indent += 1;
                self.push_scope();
                let var_c = self.new_var_name(var);
                let getter = match &elem_ty {
                    Type::Int => "tk_list_get_int",
                    Type::Float => "tk_list_get_float",
                    Type::Bool => "tk_list_get_bool",
                    Type::Str => "tk_list_get_str",
                    Type::List(_) => "tk_list_get_list",
                    _ => unreachable!(),
                };
                self.emit(&format!(
                    "{} {} = {}({}, {}, {});",
                    ctype(&elem_ty),
                    var_c,
                    getter,
                    list_var,
                    idx,
                    s.line
                ));
                self.define(var, &var_c, elem_ty);
                self.gen_stmts(body);
                self.pop_scope();
                self.emit(&format!("{} = {} + 1;", idx, idx));
                self.indent -= 1;
                self.emit("}");
                self.pop_scope();
                self.indent -= 1;
                self.emit("}");
            }
            StmtKind::Return(value) => match value {
                None => {
                    self.flush_temps();
                    self.release_all_locals();
                    self.emit("return;");
                }
                Some(e) => {
                    let ret = self.ret.clone();
                    let c = self.gen_expr(e, false);
                    let c = cast(&c, &e.ty, &ret);
                    if is_heap(&ret) {
                        self.mark_consumed(&c);
                    }
                    self.flush_temps();
                    self.release_all_locals();
                    self.emit(&format!("return {};", c));
                }
            },
            StmtKind::Expr(e) => {
                self.gen_expr(e, false);
                self.flush_temps();
            }
        }
    }

    /// Emit `if` / `elif` / `else` as nested else blocks, so each condition
    /// is still evaluated only when it is reached.
    fn gen_if_chain(
        &mut self,
        cond: &Expr,
        then: &Block,
        rest: &[(Expr, Block)],
        else_: Option<&Block>,
    ) {
        let c = self.gen_expr(cond, false);
        let cname = self.new_tmp_name();
        self.emit(&format!("bool {} = {};", cname, c));
        self.flush_temps();
        self.emit(&format!("if ({}) {{", cname));
        self.indent += 1;
        self.push_scope();
        self.gen_stmts(then);
        self.pop_scope();
        self.indent -= 1;
        if let Some(((ec, eb), tail)) = rest.split_first() {
            self.emit("} else {");
            self.indent += 1;
            self.gen_if_chain(ec, eb, tail, else_);
            self.indent -= 1;
            self.emit("}");
        } else if let Some(eb) = else_ {
            self.emit("} else {");
            self.indent += 1;
            self.push_scope();
            self.gen_stmts(eb);
            self.pop_scope();
            self.indent -= 1;
            self.emit("}");
        } else {
            self.emit("}");
        }
    }

    fn scalar_bin(&mut self, ty: &Type, expr: &str) -> String {
        let t = self.new_tmp_name();
        self.emit(&format!("{} {} = {};", ctype(ty), t, expr));
        t
    }

    fn gen_to_str(&mut self, e: &Expr, transfer: bool) -> String {
        match &e.ty {
            Type::Str => self.gen_expr(e, transfer),
            Type::Int => {
                let c = self.gen_expr(e, false);
                let t = self.new_tmp_name();
                self.emit(&format!("TkStr* {} = tk_int_to_str({});", t, c));
                self.add_temp(&t, &Type::Str);
                t
            }
            Type::Float => {
                let c = self.gen_expr(e, false);
                let t = self.new_tmp_name();
                self.emit(&format!("TkStr* {} = tk_float_to_str({});", t, c));
                self.add_temp(&t, &Type::Str);
                t
            }
            Type::Bool => {
                let c = self.gen_expr(e, false);
                let t = self.new_tmp_name();
                self.emit(&format!("TkStr* {} = tk_bool_to_str({});", t, c));
                self.add_temp(&t, &Type::Str);
                t
            }
            other => unreachable!("cannot convert {} to str", other),
        }
    }

    fn gen_expr(&mut self, e: &Expr, transfer: bool) -> String {
        match &e.kind {
            ExprKind::Int(v) => {
                if *v == i64::MIN {
                    "INT64_MIN".to_string()
                } else {
                    format!("INT64_C({})", v)
                }
            }
            ExprKind::Float(v) => c_float(*v),
            ExprKind::Bool(b) => {
                if *b {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            ExprKind::Str(s) => self.str_literal(s),
            ExprKind::Var(name) => {
                let (cname, ty) = self.lookup(name).expect("checked variable");
                if is_heap(&ty) {
                    if transfer {
                        return cname;
                    }
                    let t = self.new_tmp_name();
                    match ty {
                        Type::Str => {
                            self.emit(&format!("TkStr* {} = tk_str_retain({});", t, cname))
                        }
                        Type::List(_) => {
                            self.emit(&format!("TkList* {} = tk_list_retain({});", t, cname))
                        }
                        _ => unreachable!(),
                    }
                    self.add_temp(&t, &ty);
                    t
                } else {
                    cname
                }
            }
            ExprKind::List(items) => {
                let elem_ty = match &e.ty {
                    Type::List(t) => (**t).clone(),
                    _ => unreachable!(),
                };
                let tag = match &elem_ty {
                    Type::Str => "TK_ELEM_STR",
                    Type::List(_) => "TK_ELEM_LIST",
                    _ => "TK_ELEM_PLAIN",
                };
                let t = self.new_tmp_name();
                self.emit(&format!(
                    "TkList* {} = tk_list_new({}, {});",
                    t,
                    items.len(),
                    tag
                ));
                self.add_temp(&t, &e.ty);
                let setter = match &elem_ty {
                    Type::Int => "tk_list_set_int",
                    Type::Float => "tk_list_set_float",
                    Type::Bool => "tk_list_set_bool",
                    Type::Str | Type::List(_) => "tk_list_set_ptr",
                    _ => unreachable!(),
                };
                for (i, item) in items.iter().enumerate() {
                    let c = self.gen_expr(item, false);
                    let c = cast(&c, &item.ty, &elem_ty);
                    if is_heap(&elem_ty) {
                        self.mark_consumed(&c);
                    }
                    self.emit(&format!("{}({}, {}, {});", setter, t, i, c));
                }
                t
            }
            ExprKind::Unary { op, expr } => {
                let c = self.gen_expr(expr, false);
                match op {
                    UnOp::Neg => {
                        let ty = e.ty.clone();
                        self.scalar_bin(&ty, &format!("(-({}))", c))
                    }
                    UnOp::Not => self.scalar_bin(&Type::Bool, &format!("(!({}))", c)),
                }
            }
            ExprKind::Binary { op, left, right } => match op {
                BinOp::And | BinOp::Or => {
                    let a = self.gen_expr(left, false);
                    let t = self.new_tmp_name();
                    self.emit(&format!("bool {} = {};", t, a));
                    self.flush_temps();
                    if *op == BinOp::And {
                        self.emit(&format!("if ({}) {{", t));
                    } else {
                        self.emit(&format!("if (!{}) {{", t));
                    }
                    self.indent += 1;
                    let b = self.gen_expr(right, false);
                    self.emit(&format!("{} = {};", t, b));
                    self.flush_temps();
                    self.indent -= 1;
                    self.emit("}");
                    t
                }
                BinOp::Add if e.ty == Type::Str => {
                    let a = self.gen_to_str(left, transfer);
                    let b = self.gen_to_str(right, false);
                    self.mark_consumed(&a);
                    self.mark_consumed(&b);
                    let t = self.new_tmp_name();
                    self.emit(&format!("TkStr* {} = tk_str_concat({}, {});", t, a, b));
                    self.add_temp(&t, &Type::Str);
                    t
                }
                BinOp::Eq | BinOp::Ne if left.ty == Type::Str && right.ty == Type::Str => {
                    let a = self.gen_expr(left, false);
                    let b = self.gen_expr(right, false);
                    let expr = if *op == BinOp::Eq {
                        format!("tk_str_eq({}, {})", a, b)
                    } else {
                        format!("!tk_str_eq({}, {})", a, b)
                    };
                    self.scalar_bin(&Type::Bool, &expr)
                }
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                    if left.ty == Type::Str && right.ty == Type::Str =>
                {
                    let a = self.gen_expr(left, false);
                    let b = self.gen_expr(right, false);
                    let cmp = match op {
                        BinOp::Lt => "< 0",
                        BinOp::Le => "<= 0",
                        BinOp::Gt => "> 0",
                        BinOp::Ge => ">= 0",
                        _ => unreachable!(),
                    };
                    self.scalar_bin(&Type::Bool, &format!("tk_str_cmp({}, {}) {}", a, b, cmp))
                }
                _ => {
                    let a = self.gen_expr(left, false);
                    let b = self.gen_expr(right, false);
                    let op_ty = match op {
                        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                            Type::promote(&left.ty, &right.ty).expect("numeric comparison")
                        }
                        _ => e.ty.clone(),
                    };
                    let ca = cast(&a, &left.ty, &op_ty);
                    let cb = cast(&b, &right.ty, &op_ty);
                    let expr = match op {
                        BinOp::Add => format!("{} + {}", ca, cb),
                        BinOp::Sub => format!("{} - {}", ca, cb),
                        BinOp::Mul => format!("{} * {}", ca, cb),
                        BinOp::Div => {
                            if op_ty == Type::Int {
                                format!("tk_div_int({}, {}, {})", ca, cb, e.line)
                            } else {
                                format!("{} / {}", ca, cb)
                            }
                        }
                        BinOp::Mod => format!("tk_mod_int({}, {}, {})", ca, cb, e.line),
                        BinOp::Eq => format!("{} == {}", ca, cb),
                        BinOp::Ne => format!("{} != {}", ca, cb),
                        BinOp::Lt => format!("{} < {}", ca, cb),
                        BinOp::Le => format!("{} <= {}", ca, cb),
                        BinOp::Gt => format!("{} > {}", ca, cb),
                        BinOp::Ge => format!("{} >= {}", ca, cb),
                        BinOp::And | BinOp::Or => unreachable!(),
                    };
                    let ty = e.ty.clone();
                    self.scalar_bin(&ty, &expr)
                }
            },
            ExprKind::Call { name, args } => self.gen_call(e, name, args),
            ExprKind::Index { target, index } => {
                let tv = self.gen_expr(target, false);
                let iv = self.gen_expr(index, false);
                match &target.ty {
                    Type::List(elem) => {
                        let getter = match &**elem {
                            Type::Int => "tk_list_get_int",
                            Type::Float => "tk_list_get_float",
                            Type::Bool => "tk_list_get_bool",
                            Type::Str => "tk_list_get_str",
                            Type::List(_) => "tk_list_get_list",
                            _ => unreachable!(),
                        };
                        let call = format!("{}({}, {}, {})", getter, tv, iv, e.line);
                        if is_heap(elem) {
                            let t = self.new_tmp_name();
                            self.emit(&format!(
                                "{} {} = {};",
                                ctype(elem),
                                t,
                                call
                            ));
                            self.add_temp(&t, elem);
                            t
                        } else {
                            let elem_ty = (**elem).clone();
                            self.scalar_bin(&elem_ty, &call)
                        }
                    }
                    Type::Str => {
                        let t = self.new_tmp_name();
                        self.emit(&format!(
                            "TkStr* {} = tk_str_char({}, {}, {});",
                            t, tv, iv, e.line
                        ));
                        self.add_temp(&t, &Type::Str);
                        t
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    fn gen_call(&mut self, e: &Expr, name: &str, args: &[Expr]) -> String {
        match name {
            "print" => {
                for (i, a) in args.iter().enumerate() {
                    let c = self.gen_expr(a, false);
                    if i > 0 {
                        self.emit("tk_print_sep();");
                    }
                    let f = match &a.ty {
                        Type::Int => "tk_print_int",
                        Type::Float => "tk_print_float",
                        Type::Bool => "tk_print_bool",
                        Type::Str => "tk_print_str",
                        _ => unreachable!(),
                    };
                    self.emit(&format!("{}({});", f, c));
                }
                self.emit("tk_print_nl();");
                String::new()
            }
            "len" => {
                let a = &args[0];
                let c = self.gen_expr(a, false);
                let f = if a.ty == Type::Str {
                    "tk_str_len"
                } else {
                    "tk_list_len"
                };
                self.scalar_bin(&Type::Int, &format!("{}({})", f, c))
            }
            "read_file" => {
                let p = self.gen_expr(&args[0], false);
                let t = self.new_tmp_name();
                self.emit(&format!(
                    "TkStr* {} = tk_read_file({}, {});",
                    t, p, e.line
                ));
                self.add_temp(&t, &Type::Str);
                t
            }
            "write_file" => {
                let p = self.gen_expr(&args[0], false);
                let c = self.gen_expr(&args[1], false);
                self.scalar_bin(
                    &Type::Int,
                    &format!("tk_write_file({}, {}, {})", p, c, e.line),
                )
            }
            "args" => {
                let t = self.new_tmp_name();
                self.emit(&format!("TkList* {} = tk_args();", t));
                let ty = Type::list_of(Type::Str);
                self.add_temp(&t, &ty);
                t
            }
            _ => {
                let sig = self
                    .sh
                    .sigs
                    .get(name)
                    .expect("checked function call")
                    .clone();
                let mut cargs: Vec<String> = Vec::new();
                let mut heap_args: Vec<String> = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let c = self.gen_expr(a, false);
                    let c = cast(&c, &a.ty, &sig.params[i]);
                    if is_heap(&sig.params[i]) {
                        heap_args.push(c.clone());
                    }
                    cargs.push(c);
                }
                for h in &heap_args {
                    self.mark_consumed(h);
                }
                let call = format!("fn_{}({})", name, cargs.join(", "));
                if sig.ret == Type::Void {
                    self.emit(&format!("{};", call));
                    String::new()
                } else {
                    let t = self.new_tmp_name();
                    self.emit(&format!(
                        "{} {} = {};",
                        ctype(&sig.ret),
                        t,
                        call
                    ));
                    if is_heap(&sig.ret) {
                        self.add_temp(&t, &sig.ret);
                    }
                    t
                }
            }
        }
    }
}
