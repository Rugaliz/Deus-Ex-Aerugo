//! Interpreter: evaluates compiled expression trees against object and frame memory.

use crate::ir::*;
use crate::{natives, ref_instance, Mem, Value, Vm, VmError};
use ue_package::object::PropertyKind;
use ue_registry::{ClassId, FuncLoc, PropDef, Target};

type Res<T> = Result<T, VmError>;

const CPF_PARM: u32 = 0x80;
const CPF_OUT: u32 = 0x100;
const CPF_RETURN: u32 = 0x400;
const FUNC_NATIVE: u32 = 0x400;
const MAX_DEPTH: usize = 128;
const MAX_STEPS: u64 = 5_000_000;

/// A function's call data (`Vm::call_plan`): its definition's fields, the parameter slots (property, frame offset) in
/// argument order, the return property and the name natives are dispatched by.
pub(crate) struct CallPlan {
    name: u32,
    flags: u32,
    export: (usize, usize),
    mem_size: u32,
    frame_size: u32,
    slots: Vec<(PropDef, usize)>,
    /// Per declared parameter (not the return value): its flags and element count, in order.
    params: Vec<(u32, u32)>,
    /// A native short-circuit operator: 1 `&&`, 2 `||` (the second operand is evaluated only when needed).
    short: u8,
    ret: Option<PropDef>,
    native_name: std::rc::Rc<str>,
    /// The compiled body, once first called (the code cache never changes an entry).
    code: std::cell::OnceCell<std::rc::Rc<crate::ir::Code>>,
    /// An Aerugo repair of the original's script to run before the body (`Vm::port_repair`; 0 none).
    repair: u8,
}

pub struct Frame {
    pub mem: Mem,
    /// Object the code runs on (`Self`); 0 when there is none.
    pub this: u32,
    /// While running inside `obj.expr` this is the object that wrote the whole expression: operands such as call
    /// arguments and array indices are evaluated against it, only the member access targets `this`.
    caller: Option<u32>,
    ret: Value,
}

impl Frame {
    pub(crate) fn new(mem: Mem, this: u32) -> Frame {
        Frame { mem, this, caller: None, ret: Value::Void }
    }
}

/// How a run of statements ended.
pub(crate) enum RunEnd {
    Done,
    /// State code stopped at a latent call; continue at this statement.
    Suspended(usize),
    /// State code was replaced by `GotoState` while running.
    Aborted,
}

struct IterState<'c> {
    /// One entry per visited item: the values of the iterator's out parameters, in declaration order (a walking
    /// iterator holds only its current item).
    items: Vec<Vec<Value>>,
    /// A walking iterator over the level's actor list: the next item is found when the loop comes round.
    walk: Option<crate::iterators::ActorWalk>,
    /// The out-parameter values when the loop runs out (`Void` = unchanged).
    end: Vec<Value>,
    idx: usize,
    outs: Vec<Option<&'c Expr>>,
    body_start: usize,
    end_idx: usize,
}

#[derive(Clone, Copy)]
enum MemId {
    Frame,
    Obj(usize),
    Def(ClassId),
    /// The header members of a package object (`Vm::headers`).
    Header(u32),
}

struct Loc<'c> {
    mem: MemId,
    off: u32,
    def: &'c PropDef,
}

fn rt<T: Into<String>>(s: T) -> VmError {
    VmError::Runtime(s.into())
}

fn rd4(m: &Mem, off: usize) -> Res<[u8; 4]> {
    m.data.get(off..off + 4).and_then(|s| s.try_into().ok()).ok_or_else(|| rt("memory read out of range"))
}

fn put(m: &mut Mem, off: usize, b: &[u8]) -> Res<()> {
    m.data.get_mut(off..off + b.len()).ok_or_else(|| rt("memory write out of range"))?.copy_from_slice(b);
    Ok(())
}

impl Vm {
    fn mem_ref<'a>(&'a self, f: &'a Frame, id: MemId) -> Res<&'a Mem> {
        match id {
            MemId::Frame => Ok(&f.mem),
            MemId::Obj(i) => self.objects.get(i).map(|o| &o.mem).ok_or_else(|| rt("bad object")),
            MemId::Def(c) => self.defaults.get(&c).ok_or_else(|| rt("defaults not loaded")),
            MemId::Header(r) => self.headers.get(&r).ok_or_else(|| rt("no header")),
        }
    }

    fn mem_mut<'a>(&'a mut self, f: &'a mut Frame, id: MemId) -> Res<&'a mut Mem> {
        match id {
            MemId::Frame => Ok(&mut f.mem),
            MemId::Obj(i) => self.objects.get_mut(i).map(|o| &mut o.mem).ok_or_else(|| rt("bad object")),
            MemId::Def(c) => self.defaults.get_mut(&c).ok_or_else(|| rt("defaults not loaded")),
            MemId::Header(r) => self.headers.get_mut(&r).ok_or_else(|| rt("no header")),
        }
    }

    /// Class of an object reference: live instances and class-path references.
    pub fn class_of_ref(&self, r: u32) -> Option<ClassId> {
        if r == 0 {
            return None;
        }
        match ref_instance(r) {
            // a destroyed actor waiting for `CleanupDestroyed` still answers calls (`execContext` only rejects null)
            Some(i) => self.objects.get(i).filter(|o| o.alive || self.pending_deleted_set.contains(&r)).map(|o| o.class),
            None => self.reg.class_by_path(self.reg.obj_path(ue_registry::ObjId(r))),
        }
    }

    /// The class of the object a reference designates: live instances, and resources of loaded packages (a font, a texture, a
    /// sound: their class comes from the export), unlike `class_of_ref`, which resolves class references.
    pub fn class_of_object_ref(&self, r: u32) -> Option<ClassId> {
        if r == 0 {
            return None;
        }
        if ref_instance(r).is_some() {
            return self.class_of_ref(r);
        }
        let path = self.reg.obj_path(ue_registry::ObjId(r));
        if let Some((pi, ei)) = self.reg.export_by_path(path) {
            if let Some(c) = self.reg.class_of_export(pi, ei) {
                return Some(c);
            }
        }
        self.class_of_ref(r)
    }

    /// The class path (`Engine.Font`) recorded for a resource of a loaded package.
    pub fn resource_class_path(&self, r: u32) -> Option<String> {
        if ref_instance(r).is_some() {
            return None;
        }
        let (pi, ei) = self.reg.export_by_path(self.reg.obj_path(ue_registry::ObjId(r)))?;
        self.reg.ref_path(pi, self.reg.packages[pi].pkg.exports.get(ei)?.class)
    }

    /// False for none and for destroyed objects.
    pub fn is_live(&self, r: u32) -> bool {
        r != 0 && ref_instance(r).map(|i| self.objects.get(i).map(|o| o.alive).unwrap_or(false)).unwrap_or(true)
    }

    pub fn is_a(&self, class: ClassId, ancestor: ClassId) -> bool {
        let (c, a) = (class.0 as usize, ancestor.0 as usize);
        let mut anc = self.ancestry.borrow_mut();
        if anc.len() <= c {
            anc.resize(c + 1, Vec::new());
        }
        if anc[c].is_empty() {
            // the class and everything above it, as bits indexed by class id
            let mut bits = vec![0u64; c / 64 + 1];
            let mut cur = Some(class);
            while let Some(k) = cur {
                let i = k.0 as usize;
                if bits.len() <= i / 64 {
                    bits.resize(i / 64 + 1, 0);
                }
                bits[i / 64] |= 1 << (i % 64);
                cur = self.reg.class(k).super_id;
            }
            anc[c] = bits;
        }
        anc[c].get(a / 64).map(|w| (w >> (a % 64)) & 1 == 1).unwrap_or(false)
    }

    // ---- memory <-> values -------------------------------------------------------------------------------

    pub(crate) fn read_from(&self, m: &Mem, def: &PropDef, off: usize) -> Res<Value> {
        Ok(match def.kind {
            PropertyKind::Byte => Value::Byte(*m.data.get(off).ok_or_else(|| rt("memory read out of range"))?),
            PropertyKind::Int => Value::Int(i32::from_le_bytes(rd4(m, off)?)),
            PropertyKind::Float => Value::Float(f32::from_le_bytes(rd4(m, off)?)),
            PropertyKind::Name => Value::Name(u32::from_le_bytes(rd4(m, off)?)),
            PropertyKind::Object | PropertyKind::Class => Value::Obj(u32::from_le_bytes(rd4(m, off)?)),
            PropertyKind::Bool => Value::Bool(u32::from_le_bytes(rd4(m, off)?) & def.bit_mask != 0),
            PropertyKind::Str | PropertyKind::String => {
                let h = u32::from_le_bytes(rd4(m, off)?) as usize;
                Value::Str(if h == 0 { String::new() } else { m.strings.get(h - 1).cloned().unwrap_or_default() })
            }
            PropertyKind::Struct => {
                let Target::Struct(sid) = def.target else { return Err(rt("struct property without type")) };
                if Some(sid) == self.vector {
                    let f = |i: usize| rd4(m, off + 4 * i).map(f32::from_le_bytes);
                    Value::Vector([f(0)?, f(1)?, f(2)?])
                } else if Some(sid) == self.rotator {
                    let f = |i: usize| rd4(m, off + 4 * i).map(i32::from_le_bytes);
                    Value::Rotator([f(0)?, f(1)?, f(2)?])
                } else {
                    let size = self.reg.struct_def(sid).size as usize;
                    let b = m.data.get(off..off + size).ok_or_else(|| rt("memory read out of range"))?;
                    Value::Struct(sid, b.to_vec())
                }
            }
            other => return Err(VmError::Unsupported(format!("reading {other:?} properties"))),
        })
    }

    pub(crate) fn write_to(m: &mut Mem, def: &PropDef, off: usize, v: Value) -> Res<()> {
        if v == Value::Void {
            // Accessed-none or omitted value: store zero of the right width.
            let zeros = vec![0u8; if def.kind == PropertyKind::Struct { 0 } else { def.elem_size as usize }];
            if def.kind == PropertyKind::Bool {
                let mut w = u32::from_le_bytes(rd4(m, off)?);
                w &= !def.bit_mask;
                return put(m, off, &w.to_le_bytes());
            }
            if def.kind == PropertyKind::Struct {
                return Ok(());
            }
            return put(m, off, &zeros);
        }
        match (def.kind, v) {
            (PropertyKind::Byte, v) => put(m, off, &[v.as_i32().ok_or_else(|| rt("expected byte"))? as u8]),
            (PropertyKind::Int, v) => put(m, off, &v.as_i32().ok_or_else(|| rt("expected int"))?.to_le_bytes()),
            (PropertyKind::Float, v) => put(m, off, &v.as_f32().ok_or_else(|| rt("expected float"))?.to_le_bytes()),
            (PropertyKind::Name, Value::Name(n)) => put(m, off, &n.to_le_bytes()),
            (PropertyKind::Object | PropertyKind::Class, Value::Obj(o)) => put(m, off, &o.to_le_bytes()),
            (PropertyKind::Bool, v) => {
                let b = v.as_bool().ok_or_else(|| rt("expected bool"))?;
                let mut w = u32::from_le_bytes(rd4(m, off)?);
                if b {
                    w |= def.bit_mask;
                } else {
                    w &= !def.bit_mask;
                }
                put(m, off, &w.to_le_bytes())
            }
            (PropertyKind::Str | PropertyKind::String, Value::Str(s)) => {
                let h = u32::from_le_bytes(rd4(m, off)?) as usize;
                if h != 0 && h <= m.strings.len() {
                    m.strings[h - 1] = s;
                } else {
                    m.strings.push(s);
                    let nh = m.strings.len() as u32;
                    put(m, off, &nh.to_le_bytes())?;
                }
                Ok(())
            }
            (PropertyKind::Struct, Value::Vector(v)) => {
                for (i, x) in v.iter().enumerate() {
                    put(m, off + 4 * i, &x.to_le_bytes())?;
                }
                Ok(())
            }
            (PropertyKind::Struct, Value::Rotator(v)) => {
                for (i, x) in v.iter().enumerate() {
                    put(m, off + 4 * i, &x.to_le_bytes())?;
                }
                Ok(())
            }
            (PropertyKind::Struct, Value::Struct(_, b)) => put(m, off, &b),
            (k, v) => Err(rt(format!("cannot store {v:?} into a {k:?} property"))),
        }
    }

    fn read_loc(&self, f: &Frame, l: &Loc) -> Res<Value> {
        self.read_from(self.mem_ref(f, l.mem)?, l.def, l.off as usize)
    }

    fn write_loc(&mut self, f: &mut Frame, l: &Loc, v: Value) -> Res<()> {
        let m = self.mem_mut(f, l.mem)?;
        Self::write_to(m, l.def, l.off as usize, v)
    }

    pub(crate) fn read_prop(&self, m: &Mem, def: &PropDef, off: usize) -> Res<Value> {
        self.read_from(m, def, off)
    }

    pub(crate) fn write_prop(&mut self, obj: usize, def: &PropDef, off: usize, v: Value) -> Res<()> {
        Self::write_to(&mut self.objects[obj].mem, def, off, v)
    }

    /// The zero of the type of the variable at `p` (what a read gives when the place is inside a null object).
    fn zero_of_place(&self, p: &Place) -> Res<Value> {
        let def = match p {
            Place::Local(d) | Place::Instance(d) | Place::Default(d) | Place::Member(_, d) => d,
            Place::Elem(base, _) | Place::Ctx(_, base) => return self.zero_of_place(base),
        };
        let size = match (def.kind, &def.target) {
            (PropertyKind::Struct, Target::Struct(sid)) => self.reg.struct_def(*sid).size as usize,
            _ => def.elem_size as usize,
        };
        self.read_from(&Mem { data: vec![0; size.max(4)], strings: Vec::new() }, def, 0)
    }

    // ---- places --------------------------------------------------------------------------------------------

    /// Runs `body` with `Self` set to `o` (a context expression's target); operands go back to the writer's object.
    fn in_context<T>(&mut self, f: &mut Frame, o: u32, body: impl FnOnce(&mut Self, &mut Frame) -> T) -> T {
        let (saved, saved_caller) = (f.this, f.caller);
        if f.caller.is_none() {
            f.caller = Some(saved);
        }
        f.this = o;
        let r = body(self, f);
        f.this = saved;
        f.caller = saved_caller;
        r
    }

    /// Runs `body` as an operand of a (possibly context-qualified) expression: against the writer's object.
    fn as_operand<T>(&mut self, f: &mut Frame, body: impl FnOnce(&mut Self, &mut Frame) -> T) -> T {
        match f.caller.take() {
            Some(c) => {
                let this = std::mem::replace(&mut f.this, c);
                let r = body(self, f);
                f.this = this;
                f.caller = Some(c);
                r
            }
            None => body(self, f),
        }
    }

    /// Resolves a place; `None` means the place is inside a null object (reads give void, writes are dropped).
    fn place<'c>(&mut self, f: &mut Frame, p: &'c Place) -> Res<Option<Loc<'c>>> {
        Ok(match p {
            Place::Local(d) => Some(Loc { mem: MemId::Frame, off: d.offset, def: d }),
            Place::Instance(d) => match ref_instance(f.this) {
                Some(i) => Some(Loc { mem: MemId::Obj(i), off: d.offset, def: d }),
                // a package object (a class, a texture...): only Object's header members can be read
                None if f.this != 0 && self.package_header(f.this, d.offset) => Some(Loc { mem: MemId::Header(f.this), off: d.offset, def: d }),
                None => {
                    self.log.push("Accessed None (instance variable without an object)".into());
                    None
                }
            },
            Place::Default(d) => {
                let class = self.class_of_ref(f.this).ok_or_else(|| rt("default variable without a class"))?;
                self.class_default_mem(class)?;
                Some(Loc { mem: MemId::Def(class), off: d.offset, def: d })
            }
            Place::Elem(base, idx) => {
                let i = self.as_operand(f, |s, f| s.eval(f, idx))?.as_i32().ok_or_else(|| rt("array index is not an int"))?;
                let Some(l) = self.place(f, base)? else { return Ok(None) };
                // an index out of range is warned about and clamped into the array (probes `vm.array.*`)
                let dim = l.def.dim.max(1) as i32;
                let i = if i < 0 || i >= dim {
                    self.log.push(format!("Accessed array out of bounds ({i}/{dim})"));
                    i.clamp(0, dim - 1)
                } else {
                    i
                };
                Some(Loc { mem: l.mem, off: l.off + i as u32 * l.def.elem_size, def: l.def })
            }
            Place::Member(base, m) => {
                let Some(l) = self.place(f, base)? else { return Ok(None) };
                Some(Loc { mem: l.mem, off: l.off + m.offset, def: m })
            }
            Place::Ctx(obj, inner) => {
                let o = match self.eval(f, obj)? {
                    Value::Obj(o) => o,
                    _ => 0,
                };
                if !self.is_live(o) && !self.is_pending_deleted(o) {
                    let cls = self.accessed_none_place(f.this);
                    if trace_enabled() { eprintln!("!! Accessed None in {cls}"); }
                    self.log.push(format!("Accessed None in {cls}"));
                    return Ok(None);
                }
                self.in_context(f, o, |s, f| s.place(f, inner))?
            }
        })
    }

    fn place_of_expr<'c>(&mut self, f: &mut Frame, e: &'c Expr) -> Res<Option<Loc<'c>>> {
        match e {
            Expr::Load(p) => self.place(f, p),
            Expr::Context { obj, inner } => {
                let Expr::Load(p) = &**inner else { return Err(rt("out argument is not a variable")) };
                let o = match self.eval(f, obj)? {
                    Value::Obj(o) => o,
                    _ => 0,
                };
                if !self.is_live(o) && !self.is_pending_deleted(o) {
                    return Ok(None);
                }
                self.in_context(f, o, |s, f| s.place(f, p))
            }
            _ => Err(rt("out argument is not a variable")),
        }
    }

    // ---- expressions ---------------------------------------------------------------------------------------

    pub(crate) fn eval(&mut self, f: &mut Frame, e: &Expr) -> Res<Value> {
        Ok(match e {
            Expr::Nothing => Value::Void,
            Expr::Int(i) => Value::Int(*i),
            Expr::Float(x) => Value::Float(*x),
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::Name(n) => Value::Name(*n),
            Expr::Byte(b) => Value::Byte(*b),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Vector(v) => Value::Vector(*v),
            Expr::Rotator(v) => Value::Rotator(*v),
            Expr::NoObject => Value::Obj(0),
            Expr::SelfObj => Value::Obj(f.this),
            Expr::ObjConst(id) => Value::Obj(id.0),
            Expr::Load(p) => match self.place(f, p)? {
                Some(l) => self.read_loc(f, &l)?,
                None => self.zero_of_place(p)?,
            },
            Expr::Let(p, src) => {
                let v = self.eval(f, src)?;
                if let Some(l) = self.place(f, p)? {
                    self.write_loc(f, &l, v.clone())?;
                }
                v
            }
            Expr::Cast(op, x) => {
                let v = self.eval(f, x)?;
                natives::cast(self, *op, v)?
            }
            // 10130fa0: the value if it is a class derived from the target, else None
            Expr::MetaCast(id, x) => {
                let v = self.eval(f, x)?;
                let target = self.reg.class_by_path(self.reg.obj_path(*id));
                match (&v, target) {
                    (Value::Obj(r), Some(t)) if *r != 0 && ref_instance(*r).is_none() => match self.reg.class_by_path(self.reg.obj_path(ue_registry::ObjId(*r))) {
                        Some(c) if self.is_a(c, t) => v,
                        _ => Value::Obj(0),
                    },
                    (Value::Obj(_), _) => Value::Obj(0),
                    _ => v,
                }
            }
            Expr::DynCast(id, x) => {
                let v = self.eval(f, x)?;
                match v {
                    Value::Obj(r) if r != 0 => {
                        let target = self.reg.class_by_path(self.reg.obj_path(*id));
                        match (self.class_of_object_ref(r), target) {
                            (Some(c), Some(t)) if self.is_a(c, t) => Value::Obj(r),
                            // a native-only class without a class definition (`Font`): a resource of exactly that class passes
                            (_, None) if self.resource_class_path(r).map(|p| p.eq_ignore_ascii_case(self.reg.obj_path(*id))).unwrap_or(false) => Value::Obj(r),
                            _ => Value::Obj(0),
                        }
                    }
                    other => other,
                }
            }
            Expr::Skip(x) => self.eval(f, x)?,
            Expr::Context { obj, inner } => {
                let o = match self.eval(f, obj)? {
                    Value::Obj(o) => o,
                    _ => 0,
                };
                if !self.is_live(o) && !self.is_pending_deleted(o) {
                    let cls = self.accessed_none_place(f.this);
                    if trace_enabled() { eprintln!("!! Accessed None in {cls}"); }
                    self.log.push(format!("Accessed None in {cls}"));
                    // `UObject::execContext` (Core 10102964) skips the expression and zeroes the result (its size is
                    // stored after the skip): a variable read through None is its type's zero (a name reads None)
                    return match &**inner {
                        Expr::Load(p) => self.zero_of_place(p),
                        _ => Ok(Value::Void),
                    };
                }
                self.in_context(f, o, |s, f| s.eval(f, inner))?
            }
            Expr::Call(kind, args, site) => {
                // the site's last resolution, when the receiver's class and state are the same
                // (the receiver's class as `class_of_ref` gives it: none for a dead object; its state as
                // `resolve_function` reads it)
                let (class, state) = match ref_instance(f.this).and_then(|i| self.objects.get(i)) {
                    Some(o) => ((o.alive || self.pending_deleted_set.contains(&f.this)).then_some(o.class), o.state),
                    None => (self.class_of_ref(f.this), None),
                };
                let hit = site.0.borrow().as_ref().filter(|h| Some(h.class) == class && (h.state == state || !matches!(kind, Call::Virtual(_)))).map(|h| (h.loc, h.plan.clone()));
                if let Some((loc, plan)) = hit {
                    return self.invoke_planned(f, loc, &plan, args);
                }
                let loc = match kind {
                    Call::Final(l) => *l,
                    Call::Virtual(n) => self.resolve_function(f.this, *n).ok_or_else(|| {
                        rt(format!("function {} not found on {}", self.reg.names.str(*n), self.obj_to_string(f.this)))
                    })?,
                    Call::Global(n) => {
                        let class = self.class_of_ref(f.this).ok_or_else(|| rt("function call without an object"))?;
                        self.reg.find_function(class, *n).ok_or_else(|| {
                            rt(format!("function {} not found on {}", self.reg.names.str(*n), self.reg.class(class).path))
                        })?
                    }
                };
                let plan = self.call_plan(loc);
                if let Some(class) = class {
                    *site.0.borrow_mut() = Some(crate::ir::SiteHit { class, state, loc, plan: plan.clone() });
                }
                self.invoke_planned(f, loc, &plan, args)?
            }
            Expr::Native(idx, args, site) => {
                let hit = site.0.borrow().as_ref().map(|h| (h.loc, h.plan.clone()));
                let (loc, plan) = match hit {
                    Some(h) => h,
                    None => {
                        let locs = self.reg.natives_by_index(*idx);
                        let loc = *locs.first().ok_or_else(|| VmError::Unsupported(format!("native function index {idx}")))?;
                        let plan = self.call_plan(loc);
                        let class = loc.class;
                        *site.0.borrow_mut() = Some(crate::ir::SiteHit { class, state: None, loc, plan: plan.clone() });
                        (loc, plan)
                    }
                };
                self.invoke_planned(f, loc, &plan, args)?
            }
            Expr::Op(op, args) => self.eval_op(f, *op, args)?,
            Expr::StructCmp { eq, a, b, .. } => {
                let (x, y) = (self.eval(f, a)?, self.eval(f, b)?);
                Value::Bool((x == y) == *eq)
            }
            Expr::MemberOf(x, def) => {
                let v = self.eval(f, x)?;
                let bytes = match v {
                    Value::Vector(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
                    Value::Rotator(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
                    Value::Struct(_, b) => b,
                    Value::Void => return Ok(Value::Void),
                    _ => return Err(rt("member access on a non-struct value")),
                };
                self.read_from(&Mem { data: bytes, strings: Vec::new() }, def, def.offset as usize)?
            }
            Expr::New(args) => {
                // `execNew`: the outer defaults to the running object (an omitted argument leaves it), then the name,
                // the flags (only warned about) and the class
                let mut outer = if ref_instance(f.this).is_some() { f.this } else { 0 };
                let mut name = 0;
                let mut class_ref = 0;
                for (i, a) in args.iter().enumerate() {
                    if matches!(a, Expr::Nothing) {
                        continue;
                    }
                    let v = self.eval(f, a)?;
                    match (i, v) {
                        (0, Value::Obj(o)) => outer = o,
                        (1, Value::Name(n)) => name = n,
                        (1, Value::Str(s)) => name = if s.is_empty() { 0 } else { self.reg.names.intern(&s) },
                        (3, Value::Obj(c)) => class_ref = c,
                        _ => {}
                    }
                }
                let Some(class) = self.class_of_ref(class_ref) else {
                    self.log.push("new: no class".into());
                    return Ok(Value::Obj(0));
                };
                Value::Obj(self.new_script_object(class, outer, name)?)
            }
        })
    }

    /// A native operator in place (`Expr::Op`): its operands as `invoke` evaluates them (against the writer's object;
    /// `&&`/`||` evaluate the second only when needed, as the short-circuit call does), then the native's arithmetic.
    fn eval_op(&mut self, f: &mut Frame, op: Op, args: &[Expr]) -> Res<Value> {
        if matches!(op, Op::AndB | Op::OrB) {
            let a = self.eval(f, &args[0])?.as_bool().unwrap_or(false);
            return Ok(Value::Bool(if op == Op::AndB {
                a && self.eval(f, &args[1])?.as_bool().unwrap_or(false)
            } else {
                a || self.eval(f, &args[1])?.as_bool().unwrap_or(false)
            }));
        }
        let a = self.as_operand(f, |s, f| s.eval(f, &args[0]))?;
        let b = match args.get(1) {
            Some(x) => self.as_operand(f, |s, f| s.eval(f, x))?,
            None => Value::Void,
        };
        natives::op(op, a, b)
    }

    /// Evaluates arguments (resolving out parameters to places), calls, and copies out parameters back.
    #[allow(dead_code)]
    fn invoke(&mut self, f: &mut Frame, loc: FuncLoc, args: &[Expr]) -> Res<Value> {
        let plan = self.call_plan(loc);
        self.invoke_planned(f, loc, &plan, args)
    }

    /// `invoke` with the callee's plan in hand.
    fn invoke_planned<'c>(&mut self, f: &mut Frame, loc: FuncLoc, plan: &CallPlan, args: &'c [Expr]) -> Res<Value> {
        let flags = plan.flags;
        // Short-circuit operators evaluate their second operand only when needed.
        if plan.short != 0 && args.len() == 2 {
            let a = self.eval(f, &args[0])?.as_bool().unwrap_or(false);
            return Ok(Value::Bool(if plan.short == 1 {
                a && self.eval(f, &args[1])?.as_bool().unwrap_or(false)
            } else {
                a || self.eval(f, &args[1])?.as_bool().unwrap_or(false)
            }));
        }
        let this = f.this;
        let mut vals: Vec<Value> = self.arg_pool.pop().unwrap_or_default();
        vals.clear();
        // (value index, element count, place) of each out parameter
        let mut outs: Vec<(usize, u32, Option<Loc<'c>>)> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let (is_out, dim) = plan.params.get(i).map(|&(fl, d)| (fl & CPF_OUT != 0, d)).unwrap_or((false, 1));
            if dim > 1 {
                // a static array parameter takes the whole array (the instance-variable opcode copies the complete
                // value, `CopyCompleteValue`): its elements are consecutive values, natives see them so too
                let l = if matches!(a, Expr::Nothing) { None } else { self.as_operand(f, |s, f| s.place_of_expr(f, a))? };
                let start = vals.len();
                for k in 0..dim {
                    let v = match &l {
                        Some(l) if k < l.def.dim.max(1) => self.read_loc(f, &Loc { mem: l.mem, off: l.off + k * l.def.elem_size, def: l.def })?,
                        _ => Value::Void,
                    };
                    vals.push(v);
                }
                if is_out {
                    outs.push((start, dim, l));
                }
            } else if is_out && !matches!(a, Expr::Nothing) {
                let l = self.as_operand(f, |s, f| s.place_of_expr(f, a))?;
                let cur = match &l {
                    Some(l) => self.read_loc(f, l)?,
                    None => Value::Void,
                };
                outs.push((vals.len(), 1, l));
                vals.push(cur);
            } else {
                vals.push(self.as_operand(f, |s, f| s.eval(f, a))?);
            }
        }
        self.native_array_out = None;
        let ret = if self.profile_on { self.call_function(this, loc, &mut vals)? } else { self.call_planned(this, plan, &mut vals)? };
        for (i, n, l) in outs {
            if let Some(l) = l {
                for k in 0..n.min(l.def.dim.max(1)) {
                    let e = Loc { mem: l.mem, off: l.off + k * l.def.elem_size, def: l.def };
                    self.write_loc(f, &e, std::mem::replace(&mut vals[i + k as usize], Value::Void))?;
                }
            }
        }
        if self.arg_pool.len() < 64 {
            vals.clear();
            self.arg_pool.push(vals);
        }
        if flags & FUNC_NATIVE != 0 {
            if let Some((i, elems)) = self.native_array_out.take() {
                if let Some(a) = args.get(i).filter(|a| !matches!(a, Expr::Nothing)) {
                    if let Some(l) = self.as_operand(f, |s, f| s.place_of_expr(f, a))? {
                        let n = l.def.dim.max(1) as usize;
                        for (k, v) in elems.into_iter().take(n).enumerate() {
                            let e = Loc { mem: l.mem, off: l.off + k as u32 * l.def.elem_size, def: l.def };
                            self.write_loc(f, &e, v)?;
                        }
                    }
                }
            }
        }
        Ok(ret)
    }

    /// Does the function contain real code? Declarations without a body and `ignores` stubs do not.
    pub(crate) fn function_has_body(&mut self, loc: FuncLoc) -> bool {
        let (flags, export, mem_size) = {
            let d = self.reg.function(loc);
            (d.flags, d.export, d.script_mem_size)
        };
        if flags & FUNC_NATIVE != 0 {
            return true;
        }
        if mem_size == 0 {
            return false;
        }
        match self.code_for(export, mem_size) {
            Ok(code) => code.stmts.iter().any(|s| !matches!(s, Stmt::Nothing | Stmt::Return(Expr::Nothing))),
            Err(_) => true,
        }
    }

    /// `UObject::IsProbing`: will sending `event` to the object run any code in its current state?
    pub fn is_probing(&mut self, obj: u32, event: &str) -> bool {
        let Some(id) = self.reg.names.get(event) else { return false };
        match self.resolve_function(obj, id) {
            Some(loc) => self.function_has_body(loc),
            None => false,
        }
    }

    /// Calls a function with evaluated arguments. On return `args` holds the final value of each parameter
    /// (out parameters carry results back).
    pub fn call_function(&mut self, this: u32, loc: FuncLoc, args: &mut Vec<Value>) -> Res<Value> {
        if !self.profile_on {
            return self.call_function_inner(this, loc, args);
        }
        // `DX_VM_PROFILE=1`: self time and call counts per script function / native (see `Vm::profile_report`)
        let (name, native) = {
            let d = self.reg.function(loc);
            (d.name, d.flags & FUNC_NATIVE != 0)
        };
        let key = if native {
            format!("native {}", self.reg.names.str(name))
        } else {
            format!("{}.{}", self.class_of(this).map(|c| self.reg.class(c).path.clone()).unwrap_or_default(), self.reg.names.str(name))
        };
        self.profile_stack.push(0.0);
        let t0 = std::time::Instant::now();
        let r = self.call_function_inner(this, loc, args);
        let total = t0.elapsed().as_secs_f64();
        let child = self.profile_stack.pop().unwrap_or(0.0);
        if let Some(top) = self.profile_stack.last_mut() {
            *top += total;
        }
        let e = self.profile.entry(key).or_insert((0, 0.0));
        e.0 += 1;
        e.1 += total - child;
        r
    }

    /// The slowest functions by self time, one per line: seconds, calls, name.
    pub fn profile_report(&self, top: usize) -> String {
        let mut v: Vec<(&String, &(u64, f64))> = self.profile.iter().collect();
        v.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
        let total: f64 = v.iter().map(|x| x.1 .1).sum();
        let mut out = format!("total self time {total:.2} s\n");
        for (k, (n, s)) in v.into_iter().take(top) {
            out.push_str(&format!("{s:8.3} s {n:9} calls {k}\n"));
        }
        out
    }

    /// What a call of `loc` needs from its definition, worked out once (`call_plans`).
    fn call_plan(&mut self, loc: FuncLoc) -> std::rc::Rc<CallPlan> {
        if let Some(p) = self.call_plans.get(&loc) {
            return p.clone();
        }
        let d = self.reg.function(loc);
        // one value per parameter element (a static array parameter takes `dim` consecutive values)
        let slots: Vec<(PropDef, usize)> = d
            .props
            .iter()
            .filter(|p| p.flags & CPF_PARM != 0 && p.flags & CPF_RETURN == 0)
            .flat_map(|p| (0..p.dim.max(1) as usize).map(move |k| (p.clone(), p.offset as usize + k * p.elem_size as usize)))
            .collect();
        let params: Vec<(u32, u32)> = d.props.iter().filter(|p| p.flags & CPF_PARM != 0 && p.flags & CPF_RETURN == 0).map(|p| (p.flags, p.dim.max(1))).collect();
        let short = if d.flags & FUNC_NATIVE != 0 && params.len() == 2 {
            match self.reg.names.str(d.name) {
                "AndAnd_BoolBool" => 1,
                "OrOr_BoolBool" => 2,
                _ => 0,
            }
        } else {
            0
        };
        let plan = std::rc::Rc::new(CallPlan {
            params,
            short,
            name: d.name,
            flags: d.flags,
            export: d.export,
            mem_size: d.script_mem_size,
            frame_size: d.frame_size,
            slots,
            ret: d.props.iter().find(|p| p.flags & CPF_RETURN != 0).cloned(),
            native_name: self.reg.names.str(d.name).into(),
            code: Default::default(),
            repair: self.port_repair_of(d.export),
        });
        self.call_plans.insert(loc, plan.clone());
        plan
    }

    fn call_function_inner(&mut self, this: u32, loc: FuncLoc, args: &mut Vec<Value>) -> Res<Value> {
        let plan = self.call_plan(loc);
        self.call_planned(this, &plan, args)
    }

    /// `call_function` with the callee's plan in hand.
    fn call_planned(&mut self, this: u32, plan: &CallPlan, args: &mut Vec<Value>) -> Res<Value> {
        let (name, flags, export, mem_size, frame_size) = (plan.name, plan.flags, plan.export, plan.mem_size, plan.frame_size);
        if flags & FUNC_NATIVE != 0 {
            return natives::call(self, this, &plan.native_name, args);
        }
        if mem_size == 0 {
            return Ok(Value::Void);
        }
        if plan.repair != 0 {
            self.port_repair(plan.repair, this, args);
        }
        if self.depth >= MAX_DEPTH {
            return Err(rt("script call depth exceeded"));
        }
        if self.depth == 0 {
            self.steps = 0;
        }
        if trace_enabled() {
            let class = self.class_of(this).map(|c| self.reg.class(c).path.clone()).unwrap_or_default();
            eprintln!("{:indent$}{}.{}", "", class, self.reg.names.str(name), indent = self.depth * 2);
        }
        let code = match plan.code.get() {
            Some(c) => c.clone(),
            None => {
                let c = self.code_for(export, mem_size)?;
                let _ = plan.code.set(c.clone());
                c
            }
        };
        let mut data = self.frame_pool.pop().unwrap_or_default();
        data.clear();
        data.resize(frame_size as usize, 0);
        let mut frame = Frame { mem: Mem { data, strings: Vec::new() }, this, caller: None, ret: Value::Void };
        for (i, (p, off)) in plan.slots.iter().enumerate() {
            if let Some(v) = args.get(i) {
                Self::write_to(&mut frame.mem, p, *off, v.clone())?;
            }
        }
        self.depth += 1;
        self.func_stack.push(name);
        let r = self.run(&mut frame, &code);
        self.func_stack.pop();
        self.depth -= 1;
        let out = r.and_then(|_| {
            for (i, (p, off)) in plan.slots.iter().enumerate() {
                if i < args.len() {
                    args[i] = self.read_from(&frame.mem, p, *off)?;
                }
            }
            if frame.ret != Value::Void {
                return Ok(std::mem::replace(&mut frame.ret, Value::Void));
            }
            match &plan.ret {
                Some(p) => self.read_from(&frame.mem, p, p.offset as usize),
                None => Ok(Value::Void),
            }
        });
        if self.frame_pool.len() < 64 {
            self.frame_pool.push(std::mem::take(&mut frame.mem.data));
        }
        let mut out = out;
        if plan.repair != 0 {
            if let Ok(ret) = &mut out {
                self.port_repair_after(plan.repair, this, args, ret);
            }
        }
        out
    }

    /// `Class.Function` of the script code running on `this` (for "Accessed None" messages); state code shows the
    /// class only.
    fn accessed_none_place(&self, this: u32) -> String {
        let cls = self.class_of(this).map(|c| self.reg.class(c).path.clone()).unwrap_or_default();
        match self.func_stack.last() {
            Some(&n) => format!("{cls} ({})", self.reg.names.str(n)),
            None => cls,
        }
    }

    fn jump(code: &Code, target: u32) -> Res<usize> {
        code.index_of(target).ok_or_else(|| rt(format!("jump to bad offset {target}")))
    }

    fn run(&mut self, f: &mut Frame, code: &Code) -> Res<()> {
        self.run_at(f, code, 0, false).map(|_| ())
    }

    /// Runs a suspended or fresh state-code execution.
    pub(crate) fn run_state(&mut self, ex: &mut crate::StateExec) -> Res<RunEnd> {
        let code = ex.code.clone();
        self.run_at(&mut ex.frame, &code, ex.pc, true)
    }

    /// Source of an iterator loop: the items to visit and the expressions of the out variables they are stored in.
    #[allow(clippy::type_complexity)]
    fn iter_items<'c>(&mut self, f: &mut Frame, e: &'c Expr) -> Res<(Vec<Vec<Value>>, Vec<Value>, Vec<Option<&'c Expr>>, Option<crate::iterators::ActorWalk>)> {
        // `foreach other.Iterator(...)`: the iterator runs on `other`, its arguments belong to the writer
        let (e, target) = match e {
            Expr::Context { obj, inner } => match self.eval(f, obj)? {
                Value::Obj(r) if self.is_live(r) || self.is_pending_deleted(r) => (&**inner, r),
                _ => return Ok((Vec::new(), Vec::new(), Vec::new(), None)),
            },
            other => (other, f.this),
        };
        let Expr::Native(idx, args, _) = e else { return Err(VmError::Unsupported("iterator source is not a native call".into())) };
        let loc = *self
            .reg
            .natives_by_index(*idx)
            .first()
            .ok_or_else(|| VmError::Unsupported(format!("iterator native index {idx}")))?;
        let (name, param_flags) = {
            let d = self.reg.function(loc);
            let pf: Vec<u32> = d.props.iter().filter(|p| p.flags & CPF_PARM != 0 && p.flags & CPF_RETURN == 0).map(|p| p.flags).collect();
            (self.reg.names.str(d.name).to_string(), pf)
        };
        // in-parameters are evaluated now, out-parameters are kept as places
        let mut vals: Vec<Value> = Vec::with_capacity(args.len());
        let mut outs: Vec<Option<&'c Expr>> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if param_flags.get(i).map(|fl| fl & CPF_OUT != 0).unwrap_or(false) {
                // out-parameters are places; their current values go in too (`CycleActors` reads its index)
                vals.push(if matches!(a, Expr::Nothing) { Value::Void } else { self.eval(f, a)? });
                outs.push(if matches!(a, Expr::Nothing) { None } else { Some(a) });
            } else {
                vals.push(self.eval(f, a)?);
            }
        }
        if let Some(w) = self.actor_walk(&name, target, &vals)? {
            // the engine clears the out actor before every search: a finished loop leaves it None
            return Ok((Vec::new(), vec![Value::Obj(0)], outs, Some(w)));
        }
        let (items, end) = self.native_iterator(&name, target, &vals)?;
        Ok((items, end, outs, None))
    }

    fn iter_assign(&mut self, f: &mut Frame, items: &[Vec<Value>], idx: usize, outs: &[Option<&Expr>]) -> Res<()> {
        for (k, e) in outs.iter().enumerate() {
            if let (Some(e), Some(v)) = (e, items[idx].get(k)) {
                if let Some(l) = self.place_of_expr(f, e)? {
                    self.write_loc(f, &l, v.clone())?;
                }
            }
        }
        Ok(())
    }

    /// Writes the values an iterator leaves in its out-parameters when it runs out (`Void` entries are left alone).
    fn iter_assign_end(&mut self, f: &mut Frame, end: &[Value], outs: &[Option<&Expr>]) -> Res<()> {
        for (k, e) in outs.iter().enumerate() {
            if let (Some(e), Some(v)) = (e, end.get(k)) {
                if *v == Value::Void {
                    continue;
                }
                if let Some(l) = self.place_of_expr(f, e)? {
                    self.write_loc(f, &l, v.clone())?;
                }
            }
        }
        Ok(())
    }

    /// Number of `GotoState` calls the object has seen (0 for anything that is not a live object).
    fn goto_serial_of(&self, obj: u32) -> u64 {
        ref_instance(obj).and_then(|i| self.objects.get(i)).map(|o| o.goto_serial).unwrap_or(0)
    }

    pub(crate) fn run_at<'c>(&mut self, f: &mut Frame, code: &'c Code, start: usize, is_state: bool) -> Res<RunEnd> {
        let serial = self.goto_serial_of(f.this);
        let mut iters: Vec<IterState<'c>> = Vec::new();
        let mut pc = start;
        while pc < code.stmts.len() {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return Err(rt("script step limit exceeded"));
            }
            match &code.stmts[pc] {
                Stmt::Expr(e) => {
                    self.eval(f, e)?;
                    if is_state {
                        if self.goto_serial_of(f.this) != serial {
                            return Ok(RunEnd::Aborted);
                        }
                        if let Some(l) = self.pending_latent.take() {
                            if !iters.is_empty() {
                                return Err(VmError::Unsupported("latent call inside foreach".into()));
                            }
                            if let Some(i) = ref_instance(f.this) {
                                self.objects[i].latent = Some(l);
                            }
                            return Ok(RunEnd::Suspended(pc + 1));
                        }
                    } else {
                        self.pending_latent = None;
                    }
                }
                Stmt::Return(e) => {
                    let v = self.eval(f, e)?;
                    if v != Value::Void {
                        f.ret = v;
                    }
                    return Ok(RunEnd::Done);
                }
                Stmt::Jump(t) => {
                    pc = Self::jump(code, *t)?;
                    continue;
                }
                Stmt::JumpIfNot(t, e) => {
                    if !self.eval(f, e)?.as_bool().unwrap_or(false) {
                        pc = Self::jump(code, *t)?;
                        continue;
                    }
                }
                Stmt::Switch(e) => {
                    // the switch itself walks the case labels that follow it: a matching label starts execution right
                    // after it (labels with an empty body flow into the next label's body), no match goes to the next
                    // label's test, the default label matches anything
                    let v = self.eval(f, e)?;
                    let mut p = pc + 1;
                    loop {
                        match code.stmts.get(p) {
                            Some(Stmt::Case(next, Some(ce))) => {
                                let c = self.eval(f, ce)?;
                                if case_matches(&v, &c) {
                                    p += 1;
                                    break;
                                }
                                p = Self::jump(code, *next)?;
                            }
                            Some(Stmt::Case(_, None)) => {
                                p += 1;
                                break;
                            }
                            _ => break,
                        }
                    }
                    pc = p;
                    continue;
                }
                // reached by falling through from the previous label's body: nothing to test
                Stmt::Case(_, _) => {}
                Stmt::Stop => return Ok(RunEnd::Done),
                Stmt::Assert(line, e) => {
                    if !self.eval(f, e)?.as_bool().unwrap_or(false) {
                        return Err(rt(format!("assertion failed (line {line})")));
                    }
                }
                Stmt::Nothing | Stmt::LabelTable(_) => {}
                Stmt::EatString(e) => {
                    self.eval(f, e)?;
                }
                Stmt::GotoLabel(e) => {
                    let n = match self.eval(f, e)? {
                        Value::Name(n) => n,
                        _ => return Err(rt("Goto expects a name")),
                    };
                    pc = code.label_index(n).ok_or_else(|| rt(format!("label {} not found", self.reg.names.str(n))))?;
                    continue;
                }
                Stmt::Iterator(src, end_off) => {
                    let end_idx = Self::jump(code, *end_off)?;
                    let (items, end, outs, walk) = self.iter_items(f, src)?;
                    if let Some(mut w) = walk {
                        let Some(row) = self.walk_next(&mut w) else {
                            let end = Vm::walk_end(&w).unwrap_or(end);
                            self.iter_assign_end(f, &end, &outs)?;
                            pc = end_idx;
                            continue;
                        };
                        let items = vec![row];
                        self.iter_assign(f, &items, 0, &outs)?;
                        iters.push(IterState { items, walk: Some(w), end, idx: 0, outs, body_start: pc + 1, end_idx });
                        pc += 1;
                        continue;
                    }
                    let Some(first) = self.next_live_item(&items, 0) else {
                        self.iter_assign_end(f, &end, &outs)?;
                        pc = end_idx;
                        continue;
                    };
                    self.iter_assign(f, &items, first, &outs)?;
                    iters.push(IterState { items, walk: None, end, idx: first, outs, body_start: pc + 1, end_idx });
                }
                Stmt::IteratorNext => {
                    let Some(top) = iters.last_mut() else { return Err(rt("iterator next outside a loop")) };
                    if let Some(mut w) = top.walk.take() {
                        let (outs, body, end) = (top.outs.clone(), top.body_start, top.end_idx);
                        match self.walk_next(&mut w) {
                            Some(row) => {
                                let items = vec![row];
                                self.iter_assign(f, &items, 0, &outs)?;
                                let top = iters.last_mut().unwrap();
                                top.items = items;
                                top.walk = Some(w);
                                pc = body;
                            }
                            None => {
                                let end_vals = std::mem::take(&mut iters.last_mut().unwrap().end);
                                let end_vals = Vm::walk_end(&w).unwrap_or(end_vals);
                                self.iter_assign_end(f, &end_vals, &outs)?;
                                pc = end;
                            }
                        }
                        continue;
                    }
                    let (items, outs, from, body, end) = (std::mem::take(&mut top.items), top.outs.clone(), top.idx + 1, top.body_start, top.end_idx);
                    let next = self.next_live_item(&items, from);
                    match next {
                        Some(i) => {
                            self.iter_assign(f, &items, i, &outs)?;
                            let top = iters.last_mut().unwrap();
                            top.items = items;
                            top.idx = i;
                            pc = body;
                        }
                        None => {
                            let end_vals = std::mem::take(&mut iters.last_mut().unwrap().end);
                            self.iter_assign_end(f, &end_vals, &outs)?;
                            pc = end;
                        }
                    }
                    continue;
                }
                Stmt::IteratorPop => {
                    iters.pop();
                }
            }
            pc += 1;
        }
        Ok(RunEnd::Done)
    }
}

impl Vm {
    /// Index of the first item at or after `from` whose leading object value (if any) still exists: iterators over
    /// actors skip actors destroyed while the loop runs.
    fn next_live_item(&self, items: &[Vec<Value>], from: usize) -> Option<usize> {
        (from..items.len()).find(|&i| match items[i].first() {
            Some(Value::Obj(r)) => self.is_live(*r),
            _ => true,
        })
    }
}

/// `DX_VM_TRACE=1` prints every script function call (entry only) to stderr; for debugging script flow.
fn trace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DX_VM_TRACE").is_some())
}

impl Vm {
    /// Makes the header of package object `r` (`Name`: the last part of its path, `Class`: its class, `Outer`: the
    /// object its path leads to) when `off` lies in Object's native header; false for other members.
    fn package_header(&mut self, r: u32, off: u32) -> bool {
        let Some(obj) = self.reg.class_by_name("Object") else { return false };
        let defs: Vec<_> = ["Outer", "Name", "Class"].iter().filter_map(|n| self.reg.find_prop(obj, n).cloned()).collect();
        let end = defs.iter().map(|d| d.offset + d.elem_size.max(4)).max().unwrap_or(0);
        if off >= end {
            return false;
        }
        if self.headers.contains_key(&r) {
            return true;
        }
        let path = self.reg.obj_path(ue_registry::ObjId(r)).to_string();
        if path.is_empty() {
            return false;
        }
        let (outer_path, name) = match path.rsplit_once('.') {
            Some((o, n)) => (Some(o.to_string()), n.to_string()),
            None => (None, path.clone()),
        };
        let name = self.reg.names.intern(&name);
        let outer = outer_path.map(|o| self.reg.obj_id(&o).0).unwrap_or(0);
        // a class object's class is `Class`; other resources have their export's class
        let class = if self.reg.class_by_path(&path).is_some() { self.reg.class_by_name("Class") } else { self.class_of_object_ref(r) };
        let class = class.map(|c| {
            let p = self.reg.class(c).path.clone();
            self.reg.obj_id(&p).0
        }).unwrap_or(0);
        let mut mem = Mem { data: vec![0; end as usize], strings: Vec::new() };
        for d in &defs {
            let v = match self.reg.names.str(d.name) {
                "Outer" => Value::Obj(outer),
                "Name" => Value::Name(name),
                _ => Value::Obj(class),
            };
            let _ = Self::write_to(&mut mem, d, d.offset as usize, v);
        }
        self.headers.insert(r, mem);
        true
    }
}

/// `execCase`: a string label matches without regard to case (`appStricmp`), other values by their bytes (a float's
/// bits: -0 is not 0); bytes and ints compare as numbers (probes `vm.switch.*`).
fn case_matches(v: &Value, c: &Value) -> bool {
    match (v, c) {
        (Value::Str(a), Value::Str(b)) => a.eq_ignore_ascii_case(b),
        (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
        _ => v == c || v.as_i32().is_some() && v.as_i32() == c.as_i32(),
    }
}

/// Aerugo repairs of the original's scripts: defects of the shipped game code that hurt play (as the map repairs
/// do for its data). Each is a step run before one script function's body, chosen once per function.
impl Vm {
    /// Which repair, if any, function `export` (package, export of its code) gets.
    fn port_repair_of(&self, export: (usize, usize)) -> u8 {
        let Some(pkg) = self.reg.packages.get(export.0) else { return 0 };
        let path = pkg.pkg.object_path(ue_package::ObjectRef::Export(export.1)).unwrap_or_default();
        match (pkg.name.as_str(), path.as_str()) {
            // `Barrel1.TakeDamage` (state Active) gives its gas clouds the barrel's `Instigator` before
            // `Super.TakeDamage` sets it to the attacker: a barrel broken by its first hit let out gas that belonged to
            // nobody, so the people it hurt never reacted (no pain animation, no anger, no flight: `ReactToInjury`
            // needs an instigator). The barrel takes the attacker as its `Instigator` first.
            ("DeusEx", "Barrel1.Active.TakeDamage") => 1,
            // Ford Schick, rescued in mission 2, should wait at the Smuggler's in mission 8 (`Mission08.FirstFrame` shows
            // him when `FordSchickRescued` is set). The only thing that sets the flag is a trigger in the sewers, with the
            // default expiration (the end of mission 2); `Mission02.PreTravel`'s own setting with expiration 9 waits on
            // `MS_FordFollowing`, which nothing ever sets. So Ford never came back. Leaving any mission 2 level keeps a
            // set `FordSchickRescued` until mission 9, as `Mission02` means it to.
            ("DeusEx", "Mission02.PreTravel") => 2,
            // Castle Clinton (`Mission02.Timer`, Battery Park): `BatteryParkSlaughter` ("the player must have killed 2 or
            // more", the script's own comment) is set once 2 of the 5 terrorists are dead, whoever killed them, so the
            // UNATCO troopers' kills made everyone treat JC as a butcher. The flag is all the check does (the troopers it
            // would send wandering are looked up as `ClintonGuard`, the map tags them `ClintonGuards`: nobody, kept).
            // Aerugo sets it only for JC's own kills, as `TenderloinSlaughter` counts them.
            ("DeusEx", "Mission02.Timer") => 3,
            // Paul in the 'Ton (04_NYC_Hotel): JC leaving by the window kills Paul unless Paul already got out through
            // the lobby (the map's `StopKill`); `Mission05.FirstFrame` then removes the living Paul from the MJ12 lab
            // whenever JC took the window, saved or not, and his body because he is not dead: a Paul saved this way was
            // simply gone, though the rest of the game counts him alive. `PlayerBailedOutWindow` (read nowhere else) is
            // cleared before it when Paul is alive.
            ("DeusEx", "Mission05.FirstFrame") => 4,
            // The Universal Constructor's self-destruct (06_HongKong_Storage): the keypad's code fires `Self_Destruct`,
            // a Dispatcher whose events toggle (the control rod and the shocker doors, the electricity, the warning
            // lights and siren, a projectile generator); a second entry of the code fired them again and switched the
            // hazards back off. The keypad runs it once: later entries find its event cleared.
            ("DeusEx", "Keypad.RunEvents") => 5,
            // `SkillAwardTrigger` gives its points when touched or triggered; `bTriggerOnceOnly` stops only the touch (the
            // base Trigger turns collision off), so a once-only award fired by anything repeatable (a button, a
            // re-touchable flag trigger) paid again and again (the community's "infinite skill point loops"). Once a
            // once-only award has paid, it pays nothing more.
            ("DeusEx", "SkillAwardTrigger.Trigger") => 6,
            ("DeusEx", "SkillAwardTrigger.Touch") => 7,
            // An unconscious body (`DeusExCarcass.bNotDead`) shot, blown up or burnt is torn apart when damaged enough,
            // but never becomes dead first: it keeps the name "Unconscious" and no killer, so the mission scripts
            // (which count bodies by that name and by `KillerBindName`) count it as alive. Lethal damage now kills it
            // first.
            ("DeusEx", "DeusExCarcass.TakeDamage") => 8,
            // The hazmat suit's description promises protection against fire, electricity and EMP as well as gases,
            // radiation and poison; `DXReduceDamage` applies it only to the latter (the community patch's fix): the
            // former now get the same share (repair 9, after the function).
            ("DeusEx", "DeusExPlayer.DXReduceDamage") => 9,
            // A third-person conversation puts away what the player holds (`PutInHand(None)`), which drops a carried
            // decoration with `DropDecoration`: thrown forward at the person the player has just turned to (the TNT crate
            // in Gunther's face). Dropped as the conversation starts, it is set down instead (no throw velocity, as the
            // script does when the player leans).
            ("DeusEx", "DeusExPlayer.DropDecoration") => 10,
            // Aggressive Defense "detonates missiles and grenades" (its description); the game's data marks every other
            // projectile `bIgnoresNanoDefense` (darts, throwing knives, flamethrower fire, plasma bolts, gas, tracers),
            // but `FindNearestProjectile` honours the flag only in multiplayer: in single player it blew up darts,
            // knives and fire. Repair 11 finds the nearest again with the flag honoured.
            ("DeusEx", "AugDefense.FindNearestProjectile") => 11,
            // The new game screen: the pistol skill starts trained for nothing (`SkillWeaponPistol.PreBeginPlay`), but
            // downgrading it refunds a trained level's price (the "pistol downgrade trick": free skill points). A skill
            // cannot go below the level it starts at there: the button is greyed and the downgrade does nothing.
            ("DeusEx", "MenuScreenNewGame.DowngradeSkill") => 12,
            ("DeusEx", "MenuScreenNewGame.EnableButtons") => 13,
            // A cinematic conversation (`bForcePlay`: the intro, the endings) letterboxes the picture to 16:9 and shows
            // the subtitles in the lower bar (`ConWindowActive.CalculateWindowSizes`). The bar is half of what is left
            // of the height, so on a 16:9 or wider screen it has no height and the subtitles were gone (issue #5).
            // When the bar is thinner than at 4:3 (an eighth of the height), the subtitles take the box the game uses
            // over the picture in first-person conversations (`ConWindow.ConfigurationChanged`), darkening the picture.
            ("DeusEx", "ConWindowActive.CalculateWindowSizes") => 14,
            // A door blown up (`DeusExMover.BlowItUp`) destroys the decals based on it, but a decal is based on whoever
            // spawned it (`AttachDecal`'s `SetBase(Owner)`): an explosion's scorch belongs to the grenade, so it stayed,
            // and the pieces folded onto the frame and the wall around the door (the door's own piece goes away with
            // the door) were left as a ring with nothing in the middle; with Aerugo's kept decals, for good. Every
            // decal with a piece on the door goes with it.
            ("DeusEx", "DeusExMover.BlowItUp") => 15,
            // Not a defect: with Aerugo's dialogue keys on (`AerugoSettings.DialogueKeys`, see `ui_dialogue_key`), a
            // choice shows the number key that picks it, "1. " .. "9. " and "0. " for the tenth, in place of the
            // original's "~ " mark (repair 16, after the function).
            ("DeusEx", "ConWindowActive.AddButton") => 16,
            _ => 0,
        }
    }

    /// Castle Clinton (repair 3): the dead terrorists JC killed himself, the `TerroristCarcass`es tagged `ClintonTerrorist`
    /// with `KillerBindName` "JCDenton" (unconscious ones do not count); and whether the original's check fires now
    /// (living plus unconscious terrorists at most 3).
    fn clinton_counts(&mut self) -> (usize, bool) {
        let tag = self.reg.names.intern("ClintonTerrorist");
        let (Some(t), Some(c)) = (self.reg.class_by_name("Terrorist"), self.reg.class_by_name("TerroristCarcass")) else { return (0, false) };
        let (mut standing, mut by_jc) = (0, 0);
        for a in self.live_actors() {
            let Some(k) = self.class_of(a) else { continue };
            if self.get_prop(a, "Tag", 0).ok() != Some(Value::Name(tag)) {
                continue;
            }
            let text = |vm: &mut Self, n: &str| match vm.get_prop(a, n, 0) { Ok(Value::Str(s)) => s, _ => String::new() };
            if self.is_a(k, t) {
                standing += 1;
            } else if self.is_a(k, c) {
                if text(self, "itemName") == "Unconscious" {
                    standing += 1;
                } else if text(self, "KillerBindName") == "JCDenton" {
                    by_jc += 1;
                }
            }
        }
        (by_jc, standing <= 3)
    }

    /// The mission script's flag base and whether it runs Battery Park (for repair 3).
    fn clinton_flags(&mut self, this: u32) -> Option<u32> {
        let url = match self.get_prop(this, "localURL", 0) { Ok(Value::Str(s)) => s, _ => return None };
        match self.get_prop(this, "flags", 0) {
            Ok(Value::Obj(f)) if f != 0 && url.eq_ignore_ascii_case("02_NYC_BATTERYPARK") => Some(f),
            _ => None,
        }
    }

    fn get_flag(&mut self, flags: u32, name: &str) -> bool {
        let n = self.reg.names.intern(name);
        matches!(self.call_by_name(flags, "GetBool", vec![Value::Name(n)]), Ok(Value::Bool(true)))
    }

    fn set_flag(&mut self, flags: u32, name: &str, value: bool, expiration: i32) {
        let n = self.reg.names.intern(name);
        let _ = self.call_by_name(flags, "SetBool", vec![Value::Name(n), Value::Bool(value), Value::Void, Value::Int(expiration)]);
    }

    /// Is a skill at (or below) the level a new character starts it at? The pistol starts trained in a standalone game
    /// (`SkillWeaponPistol.PreBeginPlay`), the others untrained.
    fn skill_at_start_level(&mut self, skill: u32) -> bool {
        let start = if self.is_class(skill, "SkillWeaponPistol") { 1 } else { 0 };
        self.ip(skill, "CurrentLevel") <= start
    }

    /// `DeusExPlayer.UsingChargedPickup`: an item of exactly class `class` in the inventory, active.
    fn using_charged_pickup(&mut self, player: u32, class: &str) -> bool {
        let mut item = self.op(player, "Inventory");
        let mut guard = 0;
        while item != 0 && guard < 1000 {
            if self.class_of(item).is_some_and(|c| self.reg.class(c).path.rsplit('.').next() == Some(class)) && self.bp(item, "bActive") {
                return true;
            }
            item = self.op(item, "Inventory");
            guard += 1;
        }
        false
    }

    /// `SkillSystem.GetSkillLevelValue(class'<skill>')` of a player.
    fn skill_level_value(&mut self, player: u32, skill: &str) -> f32 {
        let system = self.op(player, "SkillSystem");
        let class_ref = self.reg.obj_id(&format!("DeusEx.{skill}")).0;
        match self.call_by_name(system, "GetSkillLevelValue", vec![Value::Obj(class_ref)]) {
            Ok(v) => v.as_f32().unwrap_or(1.0),
            Err(_) => 1.0,
        }
    }

    /// An unconscious body (`bNotDead`) becomes a dead one, killed by `by` (a pawn, or 0: drowned): the name of a dead
    /// body (its class's), the killer's bind name and alliance, and a dead body's smell, as `InitFor` gives a body that
    /// was dead from the start.
    pub(crate) fn carcass_dies(&mut self, carcass: u32, by: u32) {
        if !self.bp(carcass, "bNotDead") {
            return;
        }
        self.set_bp(carcass, "bNotDead", false);
        let class = self.class_of(carcass).map(|c| self.reg.class(c).path.rsplit('.').next().unwrap_or("").to_string());
        if let Some(Value::Str(name)) = class.and_then(|c| self.default_value_of(&c, "itemName", 0)) {
            if !self.bp(carcass, "bAnimalCarcass") {
                let _ = self.set_prop(carcass, "itemName", 0, Value::Str(name));
            }
        }
        if by != 0 && self.is_live(by) {
            let bind = self.get_prop(by, "BindName", 0).unwrap_or(Value::Str(String::new()));
            let _ = self.set_prop(carcass, "KillerBindName", 0, bind);
            if let Ok(al) = self.get_prop(by, "Alliance", 0) {
                let _ = self.set_prop(carcass, "KillerAlliance", 0, al);
            }
        }
        if !self.is_class(carcass, "Robot") && !self.bp(carcass, "bAnimalCarcass") {
            self.set_bp(carcass, "bEmitCarcass", true);
        }
    }

    /// Repair 14 (see `port_repair_of`): a cinematic conversation window on a screen wider than 4:3 shows its subtitles
    /// in the first-person conversation box, over the picture, instead of in a letterbox bar too thin to hold them.
    fn cinematic_subtitles_over_picture(&mut self, this: u32) {
        const DSTY_NORMAL: i32 = 1;
        const DSTY_MODULATED: i32 = 4;
        if !self.bp(this, "bForcePlay") {
            return;
        }
        let lower = self.op(this, "lowerConWindow");
        if lower == 0 {
            return;
        }
        let root = self.op(this, "root");
        let (rw, rh) = if root != 0 { (self.wf_pub(root, "width"), self.wf_pub(root, "height")) } else { (0.0, 0.0) };
        let (width, height) = (self.wf_pub(this, "width"), self.wf_pub(this, "height"));
        // the script's bar: `int(0.5 * (root.height - root.height * 0.5625 * (root.width / root.height)))`
        let bar = (0.5 * (rh - rh * (0.5625 * (rw / rh)))).trunc();
        let over_picture = rh > 0.0 && bar < (rh / 8.0).trunc();
        // the box darkens what is behind it as the vision augmentation darkens the screen (`ConWindowBackground`,
        // modulated); the bar has the window's own texture, drawn normally
        let (style, background) = if over_picture {
            (DSTY_MODULATED, self.reg.obj_id("DeusExUI.UserInterface.ConWindowBackground").0)
        } else {
            (DSTY_NORMAL, self.op(this, "conTexture"))
        };
        let _ = self.call_by_name(lower, "SetBackground", vec![Value::Obj(background)]);
        let _ = self.call_by_name(lower, "SetBackgroundStyle", vec![Value::Byte(style as u8)]);
        if !over_picture {
            return;
        }
        // `ConWindow.ConfigurationChanged`'s box: 15% of the height, 75 in from the sides, 30 above the bottom
        let box_h = height * 0.15;
        let box_y = height - box_h - 30.0;
        let _ = self.call_by_name(lower, "ConfigureChild", vec![Value::Float(75.0), Value::Float(box_y), Value::Float(width - 150.0), Value::Float(box_h)]);
        let upper = self.op(this, "upperConWindow");
        if upper != 0 {
            let _ = self.call_by_name(upper, "ConfigureChild", vec![Value::Float(0.0), Value::Float(0.0), Value::Float(width), Value::Float(bar.max(0.0))]);
        }
        // what sits above the lower window follows it, as `CalculateWindowSizes` places it
        let received = self.op(this, "winReceived");
        if received != 0 {
            let (w, h) = (self.wf_pub(received, "width"), self.wf_pub(received, "height"));
            let _ = self.call_by_name(received, "ConfigureChild", vec![Value::Float(10.0), Value::Float(box_y - h - 5.0), Value::Float(w), Value::Float(h)]);
        }
        let _ = self.call_by_name(this, "ConfigureCameraWindow", vec![Value::Float(box_y)]);
    }

    /// Repair 16: the choice button `ConWindowActive.AddButton` has just added (`conChoices[numChoices - 1]`) gets
    /// the number key that picks it, "1. " .. "9. ", "0. " for the tenth, in place of its leading "~" mark (one space
    /// after it for a choice, two for a skill choice). Only while the dialogue keys are on.
    fn number_dialogue_choice(&mut self, this: u32) {
        if self.default_value_of("AerugoSettings", "DialogueKeys", 0).and_then(|v| v.as_i32()) == Some(0) {
            return;
        }
        let n = self.wi_pub(this, "numChoices");
        if !(1..=10).contains(&n) {
            return;
        }
        let button = match self.get_prop(this, "conChoices", (n - 1) as u32) {
            Ok(Value::Obj(b)) if b != 0 => b,
            _ => return,
        };
        let Ok(Value::Str(text)) = self.get_prop(button, "text", 0) else { return };
        let Some(rest) = text.strip_prefix('~') else { return };
        let label = format!("{}. {}", n % 10, rest.trim_start_matches(' '));
        let _ = self.call_by_name(button, "SetText", vec![Value::Str(label)]);
    }

    /// The part of a repair that runs after the repaired function (see `port_repair`).
    fn port_repair_after(&mut self, repair: u8, this: u32, args: &mut [Value], ret: &mut Value) {
        if repair == 16 {
            self.number_dialogue_choice(this);
            return;
        }
        if repair == 14 {
            self.cinematic_subtitles_over_picture(this);
            return;
        }
        if repair == 12 {
            let skill = std::mem::take(&mut self.repair_skill);
            if skill != 0 {
                let _ = self.set_prop(this, "selectedSkill", 0, Value::Obj(skill));
            }
            return;
        }
        if repair == 13 {
            let skill = self.op(this, "selectedSkill");
            if skill != 0 && self.skill_at_start_level(skill) {
                let button = self.op(this, "btnDowngrade");
                if button != 0 {
                    let _ = self.call_by_name(button, "EnableWindow", vec![Value::Bool(false)]);
                }
            }
            return;
        }
        if repair == 11 {
            let Some(proj_class) = self.reg.class_by_name("DeusExProjectile") else { return };
            let player = self.op(this, "Player");
            let me = self.vp(player, "Location");
            let skip = ["Cloud", "Tracer", "GreaselSpit", "GraySpit"];
            let (mut best, mut best_d) = (0u32, 999999.0f32);
            for p in self.live_actors() {
                let Some(c) = self.class_of(p) else { continue };
                if !self.is_a(c, proj_class) || self.bp(p, "bIgnoresNanoDefense") {
                    continue;
                }
                if skip.iter().any(|k| self.reg.class_by_name(k).is_some_and(|kc| self.is_a(c, kc))) || self.op(p, "Owner") == player {
                    continue;
                }
                let v = self.vp(p, "Velocity");
                if (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() <= 100.0 {
                    continue;
                }
                let l = self.vp(p, "Location");
                let d = ((me[0] - l[0]).powi(2) + (me[1] - l[1]).powi(2) + (me[2] - l[2]).powi(2)).sqrt();
                if d < best_d {
                    best_d = d;
                    best = p;
                }
            }
            if self.u8p(self.level, "NetMode") == 0 {
                *ret = Value::Obj(best);
            }
            let _ = &args;
            return;
        }
        if repair == 10 {
            let deco = std::mem::take(&mut self.repair_deco);
            if deco != 0 && self.is_live(deco) {
                let _ = self.set_prop(deco, "Velocity", 0, Value::Vector([0.0; 3]));
            }
            let _ = (&args, &ret);
            return;
        }
        if repair == 9 {
            // the suit's share for fire, electricity and EMP, as for the gases: x 0.75 x the environmental skill
            let kind = match args.get(1) { Some(Value::Name(n)) => self.reg.names.str(*n).to_ascii_lowercase(), _ => return };
            if !["burned", "flamed", "shocked", "emp"].contains(&kind.as_str()) || !self.using_charged_pickup(this, "HazMatSuit") {
                return;
            }
            let damage = args.first().and_then(|v| v.as_i32()).unwrap_or(0);
            let adjusted = args.get(3).and_then(|v| v.as_i32()).unwrap_or(damage);
            let skill = self.skill_level_value(this, "SkillEnviro");
            let reduced = (adjusted as f32 * 0.75 * skill) as i32;
            if reduced < adjusted {
                args[3] = Value::Int(reduced);
                let check_only = args.get(4).and_then(|v| v.as_bool()).unwrap_or(false);
                if reduced < damage && damage > 0 {
                    *ret = Value::Bool(true);
                    if !check_only {
                        let pct = 1.0 - reduced as f32 / damage as f32;
                        let _ = self.call_by_name(this, "SetDamagePercent", vec![Value::Float(pct)]);
                    }
                }
            }
            return;
        }
        if repair == 6 || repair == 7 {
            if let Some((player, before)) = self.repair_points.take() {
                let now = self.get_prop(player, "SkillPointsTotal", 0).ok().and_then(|v| v.as_i32()).unwrap_or(before);
                if now > before && self.bp(this, "bTriggerOnceOnly") {
                    let _ = self.set_prop(this, "skillPointsAdded", 0, Value::Int(0));
                }
            }
            return;
        }
        if repair == 3 {
            // the flag stood in for "checked" during the call: back to what JC did (this also clears it in a game where
            // the original had already blamed him)
            let Some(flags) = self.clinton_flags(this) else { return };
            if self.clinton_counts().0 < 2 && self.get_flag(flags, "BatteryParkSlaughter") {
                self.set_flag(flags, "BatteryParkSlaughter", false, 6);
            }
        }
    }

    fn port_repair(&mut self, repair: u8, this: u32, args: &[Value]) {
        if repair == 15 {
            let on_door: Vec<u32> = self.decals.iter().filter(|(_, p)| p.surfs.iter().any(|e| e.mover == this)).map(|(&d, _)| d).collect();
            for d in on_door {
                if self.is_live(d) {
                    let _ = self.call_by_name(d, "Destroy", vec![]);
                }
            }
            return;
        }
        if repair == 12 {
            self.repair_skill = 0;
            let skill = self.op(this, "selectedSkill");
            if skill != 0 && self.skill_at_start_level(skill) {
                self.repair_skill = skill;
                let _ = self.set_prop(this, "selectedSkill", 0, Value::Obj(0));
            }
            return;
        }
        if repair == 10 {
            self.repair_deco = 0;
            if matches!(self.state_name(this), Some("Conversation")) {
                self.repair_deco = self.op(this, "CarriedDecoration");
            }
            return;
        }
        if repair == 8 {
            let (Some(Value::Int(damage)), Some(Value::Name(kind))) = (args.first(), args.get(4)) else { return };
            let lethal = ["Shot", "Sabot", "Exploded", "Munch", "Tantalus", "Burned", "Flamed", "Drowned"];
            if *damage > 0 && lethal.iter().any(|k| self.reg.names.str(*kind).eq_ignore_ascii_case(k)) {
                let by = match args.get(1) { Some(Value::Obj(o)) => *o, _ => 0 };
                self.carcass_dies(this, by);
            }
            return;
        }
        if repair == 6 || repair == 7 {
            // the one the points would go to: the instigator of a trigger, the toucher
            let who = match args.get(if repair == 6 { 1 } else { 0 }) { Some(Value::Obj(o)) => *o, _ => 0 };
            self.repair_points = (who != 0 && self.is_class(who, "DeusExPlayer"))
                .then(|| (who, self.get_prop(who, "SkillPointsTotal", 0).ok().and_then(|v| v.as_i32()).unwrap_or(0)));
            let _ = this;
            return;
        }
        if repair == 5 {
            let destruct = self.reg.names.intern("Self_Destruct");
            let map = self.reg.obj_path(ue_registry::ObjId(self.xlevel)).split('.').next().unwrap_or("").to_string();
            if !map.eq_ignore_ascii_case("06_HongKong_Storage") || args.get(1) != Some(&Value::Bool(true)) || self.get_prop(this, "Event", 0).ok() != Some(Value::Name(destruct)) {
                return;
            }
            let Some(Value::Obj(player)) = args.first().cloned() else { return };
            let Ok(Value::Obj(flags)) = self.get_prop(player, "FlagBase", 0) else { return };
            if flags == 0 {
                return;
            }
            if self.get_flag(flags, "AerugoUCSelfDestructRun") {
                let none = self.reg.names.intern("None");
                let _ = self.set_prop(this, "Event", 0, Value::Name(none));
            } else {
                self.set_flag(flags, "AerugoUCSelfDestructRun", true, 7);
            }
            return;
        }
        if repair == 4 {
            let url = match self.get_prop(this, "localURL", 0) { Ok(Value::Str(s)) => s, _ => String::new() };
            let Ok(Value::Obj(flags)) = self.get_prop(this, "flags", 0) else { return };
            if flags != 0 && url.eq_ignore_ascii_case("05_NYC_UNATCOMJ12LAB") && self.get_flag(flags, "PlayerBailedOutWindow") && !self.get_flag(flags, "PaulDenton_Dead") {
                self.set_flag(flags, "PlayerBailedOutWindow", false, 6);
            }
            return;
        }
        if repair == 3 {
            // the check would fire without JC having killed two: it reads the flag as set and skips (reset after the call)
            let Some(flags) = self.clinton_flags(this) else { return };
            let (by_jc, fires) = self.clinton_counts();
            if fires && by_jc < 2 {
                self.set_flag(flags, "BatteryParkSlaughter", true, 6);
            }
            return;
        }
        if repair == 2 {
            let Ok(Value::Obj(flags)) = self.get_prop(this, "flags", 0) else { return };
            let (rescued, dead) = (self.reg.names.intern("FordSchickRescued"), self.reg.names.intern("FordSchick_Dead"));
            let get = |vm: &mut Self, n| matches!(vm.call_by_name(flags, "GetBool", vec![Value::Name(n)]), Ok(Value::Bool(true)));
            if flags != 0 && get(self, rescued) && !get(self, dead) {
                let _ = self.call_by_name(flags, "SetBool", vec![Value::Name(rescued), Value::Bool(true), Value::Void, Value::Int(9)]);
            }
        }
        if repair == 1 {
            if let (Some(Value::Obj(by)), Ok(Value::Obj(0))) = (args.get(1), self.get_prop(this, "Instigator", 0)) {
                if *by != 0 {
                    let _ = self.set_prop(this, "Instigator", 0, Value::Obj(*by));
                }
            }
        }
    }
}
