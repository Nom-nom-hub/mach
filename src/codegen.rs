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
    descs: Vec<String>,
    desc_map: HashMap<String, String>,
    desc_count: usize,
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
    /// Scope depth at the start of each enclosing loop, for break/continue.
    loops: Vec<usize>,
}

fn is_heap(t: &Type) -> bool {
    matches!(
        t,
        Type::Str | Type::List(_) | Type::Map(_, _) | Type::Json
    )
}

fn ctype(t: &Type) -> &'static str {
    match t {
        Type::Int => "int64_t",
        Type::Float => "double",
        Type::Bool => "bool",
        Type::Str => "TkStr*",
        Type::List(_) => "TkList*",
        Type::Map(_, _) => "TkMap*",
        Type::Json => "TkJson*",
        Type::Void => "void",
        Type::Unknown | Type::Error => "void",
    }
}

fn release_call(ty: &Type, cname: &str) -> String {
    match ty {
        Type::Str => format!("tk_str_release({});", cname),
        Type::List(_) => format!("tk_list_release({});", cname),
        Type::Map(_, _) => format!("tk_map_release({});", cname),
        Type::Json => format!("tk_json_release({});", cname),
        _ => String::new(),
    }
}

fn elem_tag(ty: &Type) -> &'static str {
    match ty {
        Type::Str => "TK_ELEM_STR",
        Type::List(_) => "TK_ELEM_LIST",
        Type::Map(_, _) => "TK_ELEM_MAP",
        Type::Json => "TK_ELEM_JSON",
        _ => "TK_ELEM_PLAIN",
    }
}

fn list_getter(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "tk_list_get_int",
        Type::Float => "tk_list_get_float",
        Type::Bool => "tk_list_get_bool",
        Type::Str => "tk_list_get_str",
        Type::List(_) => "tk_list_get_list",
        Type::Map(_, _) => "tk_list_get_map",
        Type::Json => "tk_list_get_json",
        _ => unreachable!("bad list element type"),
    }
}

fn plain_list_setter(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "tk_list_set_int",
        Type::Float => "tk_list_set_float",
        Type::Bool => "tk_list_set_bool",
        _ => "tk_list_set_ptr",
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
        descs: Vec::new(),
        desc_map: HashMap::new(),
        desc_count: 0,
    };

    let mut prototypes = String::new();
    for f in &program.functions {
        let params: Vec<&str> = f.params.iter().map(|(_, t)| ctype(t)).collect();
        let plist = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        let _ = writeln!(
            prototypes,
            "static {} fn_{}({});",
            ctype(&f.ret),
            f.name,
            plist
        );
    }
    prototypes.push('\n');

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

    let mut out = String::new();
    out.push_str(RUNTIME);
    out.push_str("\n/* ---- generated code ---- */\n");
    out.push_str(&prototypes);
    out.push_str("/* string literals */\n");
    for lit in &sh.literals {
        out.push_str(lit);
        out.push('\n');
    }
    out.push('\n');
    if !sh.descs.is_empty() {
        out.push_str("/* json type descriptors */\n");
        for d in &sh.descs {
            out.push_str(d);
            out.push('\n');
        }
        out.push('\n');
    }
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
            loops: Vec::new(),
        }
    }

    fn desc_for(&mut self, ty: &Type) -> String {
        let key = format!("{}", ty);
        if let Some(name) = self.sh.desc_map.get(&key) {
            return format!("&{}", name);
        }
        let (kind, inner) = match ty {
            Type::Int => ("TK_TD_INT", None),
            Type::Float => ("TK_TD_FLOAT", None),
            Type::Bool => ("TK_TD_BOOL", None),
            Type::Str => ("TK_TD_STR", None),
            Type::Json => ("TK_TD_JSON", None),
            Type::List(t) => ("TK_TD_LIST", Some((**t).clone())),
            Type::Map(_, v) => ("TK_TD_MAP", Some((**v).clone())),
            other => unreachable!("no json descriptor for {}", other),
        };
        let inner_c = match inner {
            Some(t) => self.desc_for(&t),
            None => "NULL".to_string(),
        };
        let name = format!("tk_td_{}", self.sh.desc_count);
        self.sh.desc_count += 1;
        self.sh.descs.push(format!(
            "static const TkTypeDesc {} = {{ {}, {} }};",
            name, kind, inner_c
        ));
        self.sh.desc_map.insert(key, name.clone());
        format!("&{}", name)
    }

    /// Convert a C expression from `from` to `to`, emitting code when a json
    /// value is converted to or from a concrete JSON-compatible type.
    fn cast_c(&mut self, c: &str, from: &Type, to: &Type, line: usize) -> String {
        if from == to {
            return c.to_string();
        }
        if *from == Type::Int && *to == Type::Float {
            return format!("(double)({})", c);
        }
        if *from == Type::Json {
            match to {
                Type::Int => return format!("tk_json_dec_int({}, {})", c, line),
                Type::Float => return format!("tk_json_dec_float({}, {})", c, line),
                Type::Bool => return format!("tk_json_dec_bool({}, {})", c, line),
                Type::Str => {
                    let t = self.new_tmp_name();
                    self.emit(&format!(
                        "TkStr* {} = tk_json_dec_str({}, {});",
                        t, c, line
                    ));
                    self.add_temp(&t, &Type::Str);
                    return t;
                }
                Type::List(_) => {
                    let d = self.desc_for(to);
                    let t = self.new_tmp_name();
                    self.emit(&format!(
                        "TkList* {} = tk_json_dec_list({}, {}, {});",
                        t, c, line, d
                    ));
                    self.add_temp(&t, to);
                    return t;
                }
                Type::Map(_, _) => {
                    let d = self.desc_for(to);
                    let t = self.new_tmp_name();
                    self.emit(&format!(
                        "TkMap* {} = tk_json_dec_map({}, {}, {});",
                        t, c, line, d
                    ));
                    self.add_temp(&t, to);
                    return t;
                }
                other => unreachable!("cannot convert json to {}", other),
            }
        }
        if *to == Type::Json {
            let t = self.new_tmp_name();
            match from {
                Type::Int => self.emit(&format!("TkJson* {} = tk_json_enc_int({});", t, c)),
                Type::Float => self.emit(&format!("TkJson* {} = tk_json_enc_float({});", t, c)),
                Type::Bool => self.emit(&format!("TkJson* {} = tk_json_enc_bool({});", t, c)),
                Type::Str => self.emit(&format!("TkJson* {} = tk_json_enc_str({});", t, c)),
                Type::List(_) => {
                    let d = self.desc_for(from);
                    self.emit(&format!(
                        "TkJson* {} = tk_json_enc_list({}, {});",
                        t, c, d
                    ));
                }
                Type::Map(_, _) => {
                    let d = self.desc_for(from);
                    self.emit(&format!(
                        "TkJson* {} = tk_json_enc_map({}, {});",
                        t, c, d
                    ));
                }
                other => unreachable!("cannot convert {} to json", other),
            }
            self.add_temp(&t, &Type::Json);
            return t;
        }
        c.to_string()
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
                let c = self.cast_c(&c, &expr.ty, &target_ty, expr.line);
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
                let c = self.cast_c(&c, &expr.ty, &ty, expr.line);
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
            StmtKind::AssignIndex { name, index, value } => {
                let (cname, ty) = self.lookup(name).expect("checked index assignment target");
                match ty {
                    Type::List(elem) => {
                        let iv = self.gen_expr(index, false);
                        let idx_t = self.new_tmp_name();
                        self.emit(&format!("int64_t {} = {};", idx_t, iv));
                        let v = self.gen_expr(value, false);
                        let v = self.cast_c(&v, &value.ty, &elem, value.line);
                        if is_heap(&elem) {
                            self.mark_consumed(&v);
                        }
                        self.flush_temps();
                        let f = match &*elem {
                            Type::Int => "tk_list_set_at_int",
                            Type::Float => "tk_list_set_at_float",
                            Type::Bool => "tk_list_set_at_bool",
                            _ => "tk_list_set_at_ptr",
                        };
                        self.emit(&format!(
                            "{}({}, {}, {}, {});",
                            f, cname, idx_t, v, s.line
                        ));
                    }
                    Type::Map(_, val_ty) => {
                        let kv = self.gen_expr(index, false);
                        let vt = self.gen_expr(value, false);
                        let vt = self.cast_c(&vt, &value.ty, &val_ty, value.line);
                        if is_heap(&val_ty) {
                            self.mark_consumed(&vt);
                        }
                        let f = match &*val_ty {
                            Type::Int => "tk_map_set_int",
                            Type::Float => "tk_map_set_float",
                            Type::Bool => "tk_map_set_bool",
                            _ => "tk_map_set_ptr",
                        };
                        self.emit(&format!("{}({}, {}, {});", f, cname, kv, vt));
                        self.flush_temps();
                    }
                    Type::Json => {
                        let is_str_key = index.ty == Type::Str;
                        let kv = self.gen_expr(index, false);
                        let vt = self.gen_expr(value, false);
                        let vt = self.cast_c(&vt, &value.ty, &Type::Json, value.line);
                        self.mark_consumed(&vt);
                        let f = if is_str_key {
                            "tk_json_set"
                        } else {
                            "tk_json_set_idx"
                        };
                        self.emit(&format!(
                            "{}({}, {}, {}, {});",
                            f, cname, kv, vt, s.line
                        ));
                        self.flush_temps();
                    }
                    _ => unreachable!("checker guarantees a mutable target"),
                }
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
                self.loops.push(self.scopes.len());
                self.gen_block(body);
                self.loops.pop();
                self.indent -= 1;
                self.emit("}");
            }
            StmtKind::For { var, iter, body } => {
                if iter.ty == Type::Json {
                    self.emit("{");
                    self.indent += 1;
                    self.push_scope();
                    let src = self.gen_expr(iter, false);
                    let jvar = self.new_var_name("json");
                    self.emit(&format!("TkJson* {} = {};", jvar, src));
                    self.mark_consumed(&src);
                    self.define_hidden(&jvar, Type::Json);
                    let len = self.new_tmp_name();
                    self.emit(&format!(
                        "int64_t {} = tk_json_array_len({}, {});",
                        len, jvar, s.line
                    ));
                    let idx = self.new_tmp_name();
                    self.emit(&format!("int64_t {} = 0;", idx));
                    self.flush_temps();
                    self.emit(&format!("for (; {} < {}; {}++) {{", idx, len, idx));
                    self.indent += 1;
                    self.push_scope();
                    self.loops.push(self.scopes.len() - 1);
                    let var_c = self.new_var_name(var);
                    self.emit(&format!(
                        "TkJson* {} = tk_json_array_get({}, {}, {});",
                        var_c, jvar, idx, s.line
                    ));
                    self.define(var, &var_c, Type::Json);
                    self.gen_stmts(body);
                    self.pop_scope();
                    self.loops.pop();
                    self.indent -= 1;
                    self.emit("}");
                    self.pop_scope();
                    self.indent -= 1;
                    self.emit("}");
                } else {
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
                    self.emit(&format!(
                        "for (; {} < {}->len; {}++) {{",
                        idx, list_var, idx
                    ));
                    self.indent += 1;
                    self.push_scope();
                    self.loops.push(self.scopes.len() - 1);
                    let var_c = self.new_var_name(var);
                    let getter = list_getter(&elem_ty);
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
                    self.loops.pop();
                    self.indent -= 1;
                    self.emit("}");
                    self.pop_scope();
                    self.indent -= 1;
                    self.emit("}");
                }
            }
            StmtKind::Break | StmtKind::Continue => {
                let is_break = matches!(&s.kind, StmtKind::Break);
                self.flush_temps();
                let base = *self.loops.last().expect("checked loop");
                let mut lines: Vec<String> = Vec::new();
                for scope in self.scopes[base..].iter().rev() {
                    for (cname, ty) in scope.heap.iter().rev() {
                        lines.push(release_call(ty, cname));
                    }
                }
                for l in lines {
                    self.emit(&l);
                }
                self.emit(if is_break { "break;" } else { "continue;" });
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
                    let c = self.cast_c(&c, &e.ty, &ret, e.line);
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
                        Type::Map(_, _) => {
                            self.emit(&format!("TkMap* {} = tk_map_retain({});", t, cname))
                        }
                        Type::Json => {
                            self.emit(&format!("TkJson* {} = tk_json_retain({});", t, cname))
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
                let tag = elem_tag(&elem_ty);
                let t = self.new_tmp_name();
                self.emit(&format!(
                    "TkList* {} = tk_list_new({}, {});",
                    t,
                    items.len(),
                    tag
                ));
                self.add_temp(&t, &e.ty);
                let setter = plain_list_setter(&elem_ty);
                for (i, item) in items.iter().enumerate() {
                    let c = self.gen_expr(item, false);
                    let c = self.cast_c(&c, &item.ty, &elem_ty, item.line);
                    if is_heap(&elem_ty) {
                        self.mark_consumed(&c);
                    }
                    self.emit(&format!("{}({}, {}, {});", setter, t, i, c));
                }
                t
            }
            ExprKind::Map(pairs) => {
                let val_ty = match &e.ty {
                    Type::Map(_, v) => (**v).clone(),
                    _ => unreachable!("checker guarantees a map"),
                };
                let tag = elem_tag(&val_ty);
                let t = self.new_tmp_name();
                self.emit(&format!("TkMap* {} = tk_map_new({});", t, tag));
                self.add_temp(&t, &e.ty);
                let setter = match &val_ty {
                    Type::Int => "tk_map_set_int",
                    Type::Float => "tk_map_set_float",
                    Type::Bool => "tk_map_set_bool",
                    _ => "tk_map_set_ptr",
                };
                for (k, v) in pairs {
                    let kc = self.gen_expr(k, false);
                    let vc = self.gen_expr(v, false);
                    let vc = self.cast_c(&vc, &v.ty, &val_ty, v.line);
                    if is_heap(&val_ty) {
                        self.mark_consumed(&vc);
                    }
                    self.emit(&format!("{}({}, {}, {});", setter, t, kc, vc));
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
                BinOp::In => {
                    let a = self.gen_expr(left, false);
                    let b = self.gen_expr(right, false);
                    let expr = if right.ty == Type::Json {
                        format!("tk_json_has({}, {})", b, a)
                    } else {
                        format!("tk_map_has({}, {})", b, a)
                    };
                    self.scalar_bin(&Type::Bool, &expr)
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
                        BinOp::And | BinOp::Or | BinOp::In => unreachable!(),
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
                        let getter = list_getter(elem);
                        let call = format!("{}({}, {}, {})", getter, tv, iv, e.line);
                        if is_heap(elem) {
                            let t = self.new_tmp_name();
                            self.emit(&format!("{} {} = {};", ctype(elem), t, call));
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
                    Type::Map(_, val_ty) => {
                        let getter = match &**val_ty {
                            Type::Int => "tk_map_get_int",
                            Type::Float => "tk_map_get_float",
                            Type::Bool => "tk_map_get_bool",
                            Type::Str => "tk_map_get_str",
                            Type::List(_) => "tk_map_get_list",
                            Type::Map(_, _) => "tk_map_get_map",
                            Type::Json => "tk_map_get_json",
                            other => unreachable!("bad map value type {}", other),
                        };
                        let call = format!("{}({}, {}, {})", getter, tv, iv, e.line);
                        if is_heap(val_ty) {
                            let t = self.new_tmp_name();
                            self.emit(&format!("{} {} = {};", ctype(val_ty), t, call));
                            self.add_temp(&t, val_ty);
                            t
                        } else {
                            let vt = (**val_ty).clone();
                            self.scalar_bin(&vt, &call)
                        }
                    }
                    Type::Json => {
                        let call = if index.ty == Type::Str {
                            format!("tk_json_get({}, {}, {})", tv, iv, e.line)
                        } else {
                            format!("tk_json_get_idx({}, {}, {})", tv, iv, e.line)
                        };
                        let t = self.new_tmp_name();
                        self.emit(&format!("TkJson* {} = {};", t, call));
                        self.add_temp(&t, &Type::Json);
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
                        Type::Json => "tk_print_json",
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
                let call = match &a.ty {
                    Type::Str => format!("tk_str_len({})", c),
                    Type::List(_) => format!("tk_list_len({})", c),
                    Type::Map(_, _) => format!("tk_map_len({})", c),
                    Type::Json => format!("tk_json_len({}, {})", c, e.line),
                    _ => unreachable!(),
                };
                self.scalar_bin(&Type::Int, &call)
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
            "push" => {
                let elem_ty = match &args[0].ty {
                    Type::List(t) => (**t).clone(),
                    _ => unreachable!("checker guarantees a list"),
                };
                let lc = self.gen_expr(&args[0], false);
                let vc = self.gen_expr(&args[1], false);
                let vc = self.cast_c(&vc, &args[1].ty, &elem_ty, args[1].line);
                if is_heap(&elem_ty) {
                    self.mark_consumed(&vc);
                }
                let f = match &elem_ty {
                    Type::Int => "tk_list_push_int",
                    Type::Float => "tk_list_push_float",
                    Type::Bool => "tk_list_push_bool",
                    _ => "tk_list_push_ptr",
                };
                self.emit(&format!("{}({}, {});", f, lc, vc));
                String::new()
            }
            "split" => {
                let s = self.gen_expr(&args[0], false);
                let sep = self.gen_expr(&args[1], false);
                let t = self.new_tmp_name();
                self.emit(&format!(
                    "TkList* {} = tk_str_split({}, {}, {});",
                    t, s, sep, e.line
                ));
                let ty = Type::list_of(Type::Str);
                self.add_temp(&t, &ty);
                t
            }
            "join" => {
                let l = self.gen_expr(&args[0], false);
                let sep = self.gen_expr(&args[1], false);
                let t = self.new_tmp_name();
                self.emit(&format!("TkStr* {} = tk_str_join({}, {});", t, l, sep));
                self.add_temp(&t, &Type::Str);
                t
            }
            "keys" => {
                let m = self.gen_expr(&args[0], false);
                let t = self.new_tmp_name();
                if args[0].ty == Type::Json {
                    self.emit(&format!("TkList* {} = tk_json_keys({}, {});", t, m, e.line));
                } else {
                    self.emit(&format!("TkList* {} = tk_map_keys({});", t, m));
                }
                let ty = Type::list_of(Type::Str);
                self.add_temp(&t, &ty);
                t
            }
            "values" => {
                let m = self.gen_expr(&args[0], false);
                let t = self.new_tmp_name();
                if args[0].ty == Type::Json {
                    self.emit(&format!(
                        "TkJson* {} = tk_json_values({}, {});",
                        t, m, e.line
                    ));
                } else {
                    self.emit(&format!("TkList* {} = tk_map_values({});", t, m));
                }
                let ty = e.ty.clone();
                self.add_temp(&t, &ty);
                t
            }
            "json_parse" => {
                let s = self.gen_expr(&args[0], false);
                let t = self.new_tmp_name();
                self.emit(&format!("TkJson* {} = tk_json_parse({}, {});", t, s, e.line));
                self.add_temp(&t, &Type::Json);
                t
            }
            "json_write" => {
                let c = self.gen_expr(&args[0], false);
                let j = self.cast_c(&c, &args[0].ty, &Type::Json, args[0].line);
                let t = self.new_tmp_name();
                self.emit(&format!("TkStr* {} = tk_json_write({});", t, j));
                self.add_temp(&t, &Type::Str);
                t
            }
            "run_cmd" => {
                let c = self.gen_expr(&args[0], false);
                let t = self.new_tmp_name();
                self.emit(&format!("TkMap* {} = tk_run_cmd({}, {});", t, c, e.line));
                let ty = Type::Map(Box::new(Type::Str), Box::new(Type::Json));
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
                    let c = self.cast_c(&c, &a.ty, &sig.params[i], a.line);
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
