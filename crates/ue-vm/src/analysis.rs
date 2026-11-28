//! Whole-game checks and statistics over compiled script code.

use crate::ir::*;
use crate::{Vm, VmError};
use std::collections::BTreeMap;
use ue_package::object::PropertyKind;
use ue_registry::{PropDef, Target};

#[derive(Debug, Default)]
pub struct CompileReport {
    pub functions: usize,
    pub states: usize,
    pub failed: usize,
    pub statements: usize,
    pub errors: BTreeMap<String, (usize, String)>,
}

fn kind_name(vm: &Vm, d: &PropDef) -> String {
    match d.kind {
        PropertyKind::Byte => "byte".into(),
        PropertyKind::Int => "int".into(),
        PropertyKind::Bool => "bool".into(),
        PropertyKind::Float => "float".into(),
        PropertyKind::Name => "name".into(),
        PropertyKind::Str | PropertyKind::String => "string".into(),
        PropertyKind::Object | PropertyKind::Class => "object".into(),
        PropertyKind::Struct => match d.target {
            Target::Struct(s) => vm.reg.struct_def(s).path.rsplit('.').next().unwrap_or("struct").to_string(),
            _ => "struct".into(),
        },
        other => format!("{other:?}").to_lowercase(),
    }
}

fn place_kind(vm: &Vm, p: &Place) -> Option<String> {
    Some(match p {
        Place::Local(d) | Place::Instance(d) | Place::Default(d) | Place::Member(_, d) => kind_name(vm, d),
        Place::Elem(b, _) => return place_kind(vm, b),
        Place::Ctx(_, p) => return place_kind(vm, p),
    })
}

fn expr_kind(vm: &Vm, e: &Expr) -> Option<String> {
    Some(match e {
        Expr::Int(_) => "int".into(),
        Expr::Float(_) => "float".into(),
        Expr::Str(_) => "string".into(),
        Expr::Name(_) => "name".into(),
        Expr::Byte(_) => "byte".into(),
        Expr::Bool(_) => "bool".into(),
        Expr::Vector(_) => "Vector".into(),
        Expr::Rotator(_) => "Rotator".into(),
        Expr::NoObject | Expr::SelfObj | Expr::ObjConst(_) => "object".into(),
        Expr::Load(p) => return place_kind(vm, p),
        Expr::Context { inner, .. } => return expr_kind(vm, inner),
        Expr::Call(Call::Final(loc), _, _) => return return_kind(vm, *loc),
        Expr::Native(i, _, _) => return vm.reg.natives_by_index(*i).first().and_then(|l| return_kind(vm, *l)),
        Expr::Cast(op, _) => format!("cast{op:02X}"),
        Expr::Op(op, _) => op.kinds().1.into(),
        _ => return None,
    })
}

fn return_kind(vm: &Vm, loc: ue_registry::FuncLoc) -> Option<String> {
    vm.reg.function(loc).props.iter().find(|p| p.flags & 0x400 != 0).map(|p| kind_name(vm, p))
}

fn param_kinds(vm: &Vm, loc: ue_registry::FuncLoc) -> Vec<String> {
    vm.reg.function(loc).props.iter().filter(|p| p.flags & 0x80 != 0 && p.flags & 0x400 == 0).map(|p| kind_name(vm, p)).collect()
}

/// For each cast opcode: counts of (operand kind -> kind expected by the context).
pub type CastStats = BTreeMap<u8, BTreeMap<(String, String), usize>>;

fn walk(vm: &Vm, e: &Expr, expected: Option<String>, st: &mut CastStats) {
    match e {
        Expr::Cast(op, x) => {
            let operand = expr_kind(vm, x).unwrap_or_else(|| "?".into());
            *st.entry(*op).or_default().entry((operand, expected.unwrap_or_else(|| "?".into()))).or_default() += 1;
            walk(vm, x, None, st);
        }
        Expr::Let(p, src) => walk(vm, src, place_kind(vm, p), st),
        Expr::Call(call, args, _) => {
            let pk = match call {
                Call::Final(l) => param_kinds(vm, *l),
                _ => Vec::new(),
            };
            for (i, a) in args.iter().enumerate() {
                walk(vm, a, pk.get(i).cloned(), st);
            }
        }
        Expr::Native(idx, args, _) => {
            let pk = vm.reg.natives_by_index(*idx).first().map(|l| param_kinds(vm, *l)).unwrap_or_default();
            for (i, a) in args.iter().enumerate() {
                walk(vm, a, pk.get(i).cloned(), st);
            }
        }
        Expr::Op(op, args) => {
            for a in args {
                walk(vm, a, Some(op.kinds().0.into()), st);
            }
        }
        Expr::Skip(x) | Expr::MetaCast(_, x) | Expr::DynCast(_, x) | Expr::MemberOf(x, _) => walk(vm, x, None, st),
        Expr::Context { obj, inner } => {
            walk(vm, obj, None, st);
            walk(vm, inner, expected, st);
        }
        Expr::StructCmp { a, b, .. } => {
            walk(vm, a, None, st);
            walk(vm, b, None, st);
        }
        Expr::New(v) => v.iter().for_each(|x| walk(vm, x, None, st)),
        _ => {}
    }
}

fn walk_stmt(vm: &Vm, s: &Stmt, ret: &Option<String>, st: &mut CastStats) {
    match s {
        Stmt::Expr(e) | Stmt::Switch(e) | Stmt::Case(_, Some(e)) | Stmt::GotoLabel(e) | Stmt::Iterator(e, _) | Stmt::EatString(e) => {
            walk(vm, e, None, st)
        }
        Stmt::Return(e) => walk(vm, e, ret.clone(), st),
        Stmt::JumpIfNot(_, e) | Stmt::Assert(_, e) => walk(vm, e, Some("bool".into()), st),
        _ => {}
    }
}

impl Vm {
    /// Compiles every function and state of every class; returns statistics and failures.
    pub fn compile_all(&mut self) -> (CompileReport, CastStats) {
        let mut rep = CompileReport::default();
        let mut stats = CastStats::new();
        // per function or state: its export, script size, return kind and description
        type Job = ((usize, usize), u32, Option<String>, String);
        let mut jobs: Vec<Job> = Vec::new();
        for c in &self.reg.classes {
            let cname = self.reg.names.str(c.name).to_string();
            for f in &c.functions {
                let ret = f.props.iter().find(|p| p.flags & 0x400 != 0).map(|p| (p.kind, p.clone()));
                let _ = ret;
                jobs.push((f.export, f.script_mem_size, None, format!("{cname}.{}", self.reg.names.str(f.name))));
            }
            for s in &c.states {
                for f in &s.functions {
                    jobs.push((f.export, f.script_mem_size, None, format!("{cname}.{}.{}", self.reg.names.str(s.name), self.reg.names.str(f.name))));
                }
                jobs.push((s.export, s.script_mem_size, Some("state".into()), format!("{cname}.{} (state code)", self.reg.names.str(s.name))));
            }
        }
        for (export, size, kind, name) in jobs {
            if size == 0 {
                continue;
            }
            if kind.is_some() { rep.states += 1 } else { rep.functions += 1 }
            match self.code_for(export, size) {
                Ok(code) => {
                    rep.statements += code.stmts.len();
                    for s in &code.stmts {
                        walk_stmt(self, s, &None, &mut stats);
                    }
                }
                Err(e) => {
                    rep.failed += 1;
                    let key = match &e {
                        VmError::Compile(m) => m.chars().take(60).collect::<String>(),
                        other => other.to_string(),
                    };
                    let ent = rep.errors.entry(key).or_insert((0, name));
                    ent.0 += 1;
                }
            }
        }
        (rep, stats)
    }
}
