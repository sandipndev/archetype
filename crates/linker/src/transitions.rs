//! Deterministic AST-stepping symbolic transition explorer for `es-entity` entities.
//!
//! Symbolically executes `IntoEvents`, `TryFromEvents`, `idempotency_guard!`, `matches!`,
//! closures, iterators, and helper methods in the entity's crate using 3-valued logic and
//! bounded path exploration to extract exact event-to-event transitions, recorded events,
//! and refusals.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;

use archetype_ir::{EventTransition, SourceLoc};
use archetype_loader::LoadedRepo;
use quote::ToTokens;
use rayon::prelude::*;
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::*;

const DEFAULT_STEP_BUDGET: usize = 15_000_000;

fn step_budget() -> usize {
    static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| {
        std::env::var("ARCHETYPE_STEP_BUDGET")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(DEFAULT_STEP_BUDGET)
    })
}

#[derive(Debug, Clone)]
pub struct EntityTarget {
    pub crate_name: String,
    pub entity_name: String,
    pub event_enum: String,
    pub builder_struct: String,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveredRejection {
    pub loc: Option<SourceLoc>,
    pub condition: Option<String>,
    pub via_helper: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TransitionAnalysis {
    pub capped: bool,
    pub transitions: Vec<EventTransition>,
    pub create_event_order: Vec<String>,
    pub cmd_events: BTreeMap<String, BTreeSet<String>>,
    pub cmd_rejections: BTreeMap<String, BTreeMap<String, DiscoveredRejection>>,
}

/// Analyze all target entities grouped by crate in parallel on a 32 MiB-stack rayon pool.
pub fn analyze_all(
    repo: &LoadedRepo,
    targets: &[EntityTarget],
) -> BTreeMap<(String, String), TransitionAnalysis> {
    // Group targets by crate so each crate's ASTs are parsed only once.
    let mut by_crate: BTreeMap<String, Vec<EntityTarget>> = BTreeMap::new();
    for t in targets {
        by_crate.entry(t.crate_name.clone()).or_default().push(t.clone());
    }

    let mut files_by_crate: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for f in &repo.files {
        if f.rel_path.ends_with(".rs")
            && by_crate.contains_key(&f.crate_name)
            && !f.rel_path.ends_with("tests.rs")
        {
            files_by_crate
                .entry(f.crate_name.clone())
                .or_default()
                .push((f.rel_path.as_str(), f.source.as_str()));
        }
    }

    let crate_jobs: Vec<(String, Vec<EntityTarget>)> = by_crate.into_iter().collect();

    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(32 * 1024 * 1024)
        .build();

    let run_jobs = || -> BTreeMap<(String, String), TransitionAnalysis> {
        // Flatten to per-entity jobs per crate? Building `Krate` per crate is cheap;
        // parallelizing per entity inside `par_iter` maximizes multi-core utilization
        // for large crates like `core-credit` and `core-payments`.
        let mut flat: Vec<(&str, &EntityTarget)> = Vec::new();
        for (cname, list) in &crate_jobs {
            for t in list {
                flat.push((cname.as_str(), t));
            }
        }
        let results: Vec<((String, String), TransitionAnalysis)> = flat
            .into_par_iter()
            .map(|(cname, target)| {
                let mut k = Krate::default();
                let mut parsed_files: BTreeMap<&str, syn::File> = BTreeMap::new();
                if let Some(files) = files_by_crate.get(cname) {
                    for (rel_path, source) in files {
                        if let Ok(ast) = parse_file(source) {
                            load(&mut k, &ast.items, rel_path);
                            parsed_files.insert(*rel_path, ast);
                        }
                    }
                }
                let mut res = analyze_entity(&k, target);
                for rej_map in res.cmd_rejections.values_mut() {
                    for rej_info in rej_map.values_mut() {
                        if let Some(loc) = &rej_info.loc
                            && let Some(ast) = parsed_files.get(loc.file.as_str())
                        {
                            let (cond, helper) =
                                extract_guard_condition_at(ast, loc.start_line, loc.end_line);
                            rej_info.condition = cond;
                            rej_info.via_helper = helper;
                        }
                    }
                }
                ((target.crate_name.clone(), target.entity_name.clone()), res)
            })
            .collect();
        results.into_iter().collect()
    };

    match pool {
        Ok(p) => p.install(run_jobs),
        Err(_) => run_jobs(),
    }
}

#[derive(Clone)]
enum V {
    Unk,
    Unit,
    Bool(bool),
    Int(i128),
    Str(String),
    Sym(u32),
    Cond(Rc<Cond>),
    OpenList(u32),
    Filtered(Rc<Filtered>),
    En(Rc<En>),
    List(Rc<Vec<V>>),
    Tup(Rc<Vec<V>>),
    Clo(Rc<Clo>),
    Func(String),
    LocalFn(Rc<Func>),
    Me,
    Build,
}

enum Cond {
    Eq(u32, u32),
    Not(Rc<Cond>),
    And(Rc<Cond>, Rc<Cond>),
    Or(Rc<Cond>, Rc<Cond>),
}

struct Filtered {
    must: Vec<V>,
    pred: V,
    proj_field: Option<String>,
}

struct En {
    ty: String,
    var: String,
    f: Vec<(String, V)>,
    loc: Option<SourceLoc>,
}

struct Clo {
    c: ExprClosure,
    env: Env,
    ty: String,
    file: String,
}

type Env = Vec<HashMap<String, V>>;

enum Ctl {
    Ret(V),
    Brk,
    Cont,
    Stop,
}

type R<T = V> = std::result::Result<T, Ctl>;

struct Func {
    ty: String,
    sig: Signature,
    block: Block,
    private: bool,
    inherent: bool,
    file: String,
    pure_: bool,
}

#[derive(Default)]
struct Krate {
    enums: BTreeMap<String, Vec<String>>,
    structs: BTreeMap<String, Vec<(String, String)>>,
    methods: BTreeMap<(String, String), Rc<Func>>,
    byname: BTreeMap<String, Vec<Rc<Func>>>,
    free: BTreeMap<String, Vec<Rc<Func>>>,
    consts: BTreeMap<String, Expr>,
    lits: BTreeMap<(String, String), Vec<Expr>>,
    standard: BTreeMap<String, String>,
    optional: BTreeMap<(String, String), Option<Expr>>,
}

fn upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_uppercase())
}

fn caps(s: &str) -> bool {
    s.len() > 1
        && s.chars()
            .all(|c| c.is_uppercase() || c == '_' || c.is_numeric())
}

fn en(ty: &str, var: &str, f: Vec<(String, V)>) -> V {
    V::En(Rc::new(En {
        ty: ty.into(),
        var: var.into(),
        f,
        loc: None,
    }))
}

fn en_loc(ty: &str, var: &str, f: Vec<(String, V)>, loc: Option<SourceLoc>) -> V {
    V::En(Rc::new(En {
        ty: ty.into(),
        var: var.into(),
        f,
        loc,
    }))
}

fn some(v: V) -> V {
    en("Option", "Some", vec![("0".into(), v)])
}

fn none() -> V {
    en("Option", "None", vec![])
}

fn ok(v: V) -> V {
    en("Result", "Ok", vec![("0".into(), v)])
}

fn list(v: Vec<V>) -> V {
    V::List(Rc::new(v))
}

fn truth(v: &V) -> Option<bool> {
    if let V::Bool(b) = v { Some(*b) } else { None }
}

fn tri(o: Option<bool>) -> V {
    o.map_or(V::Unk, V::Bool)
}

fn and3(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

fn segs(p: &Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}

fn eq3(a: &V, b: &V) -> Option<bool> {
    match (a, b) {
        (V::Bool(a), V::Bool(b)) => Some(a == b),
        (V::Int(a), V::Int(b)) => Some(a == b),
        (V::Str(a), V::Str(b)) => Some(a == b),
        (V::Unit, V::Unit) => Some(true),
        (V::En(a), V::En(b)) => {
            if a.var != b.var || (a.var.is_empty() && a.ty != b.ty) {
                return Some(false);
            }
            let mut r = Some(true);
            for (k, x) in &a.f {
                let y = b
                    .f
                    .iter()
                    .find(|(n, _)| n == k)
                    .map(|x| x.1.clone())
                    .unwrap_or(V::Unk);
                r = and3(r, eq3(x, &y));
            }
            r
        }
        (V::Tup(a), V::Tup(b)) if a.len() == b.len() => a
            .iter()
            .zip(b.iter())
            .fold(Some(true), |r, (x, y)| and3(r, eq3(x, y))),
        _ => None,
    }
}

fn repr(v: &V) -> String {
    match v {
        V::En(e) => {
            let known: Vec<String> = e
                .f
                .iter()
                .filter(|(_, v)| {
                    !matches!(
                        v,
                        V::Unk
                            | V::Sym(_)
                            | V::Cond(_)
                            | V::OpenList(_)
                            | V::Filtered(_)
                            | V::List(_)
                            | V::Clo(_)
                            | V::Func(_)
                            | V::LocalFn(_)
                            | V::Me
                            | V::Str(_)
                            | V::Int(_)
                    )
                })
                .map(|(k, v)| (k, repr(v)))
                .filter(|(_, r)| r != "_")
                .map(|(k, r)| {
                    if k.parse::<usize>().is_ok() {
                        r
                    } else {
                        format!("{k}: {r}")
                    }
                })
                .collect();
            let n = if e.var.is_empty() { &e.ty } else { &e.var };
            if known.is_empty() {
                n.clone()
            } else {
                format!("{n}({})", known.join(", "))
            }
        }
        V::Bool(b) => b.to_string(),
        V::Unit => "()".into(),
        V::List(l) => {
            if l.is_empty() {
                "[]".into()
            } else {
                format!("[_;{}]", l.len().min(2))
            }
        }
        V::Tup(t) => format!("({})", t.iter().map(repr).collect::<Vec<_>>().join(", ")),
        _ => "_".into(),
    }
}

fn sym_repr(v: &V) -> String {
    match v {
        V::Sym(id) => format!("#{id}"),
        V::En(e) => {
            let known: Vec<String> = e
                .f
                .iter()
                .filter(|(_, v)| {
                    !matches!(
                        v,
                        V::Unk
                            | V::Cond(_)
                            | V::OpenList(_)
                            | V::Filtered(_)
                            | V::List(_)
                            | V::Clo(_)
                            | V::Func(_)
                            | V::LocalFn(_)
                            | V::Me
                            | V::Str(_)
                            | V::Int(_)
                    )
                })
                .map(|(k, v)| (k, sym_repr(v)))
                .filter(|(_, r)| r != "_")
                .map(|(k, r)| {
                    if k.parse::<usize>().is_ok() {
                        r
                    } else {
                        format!("{k}: {r}")
                    }
                })
                .collect();
            let n = if e.var.is_empty() { &e.ty } else { &e.var };
            if known.is_empty() {
                n.clone()
            } else {
                format!("{n}({})", known.join(", "))
            }
        }
        V::Bool(b) => b.to_string(),
        V::Unit => "()".into(),
        V::List(l) => {
            if l.is_empty() {
                "[]".into()
            } else {
                format!("[{}]", l.iter().map(sym_repr).collect::<Vec<_>>().join(","))
            }
        }
        V::Tup(t) => format!("({})", t.iter().map(sym_repr).collect::<Vec<_>>().join(", ")),
        _ => "_".into(),
    }
}

fn canonicalize_state(
    evs: Vec<V>,
    neq: BTreeSet<(u32, u32)>,
    witnesses: BTreeMap<u32, Vec<V>>,
    sym_fields: BTreeMap<(u32, String), u32>,
) -> (
    Vec<V>,
    BTreeSet<(u32, u32)>,
    BTreeMap<u32, Vec<V>>,
    BTreeMap<(u32, String), u32>,
    u32,
) {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    let mut next: u32 = 0;

    fn remap(v: V, map: &mut BTreeMap<u32, u32>, next: &mut u32) -> V {
        match v {
            V::Sym(id) => {
                let nid = *map.entry(id).or_insert_with(|| {
                    let c = *next;
                    *next += 1;
                    c
                });
                V::Sym(nid)
            }
            V::En(e) => en_loc(
                &e.ty,
                &e.var,
                e.f.iter()
                    .map(|(k, x)| (k.clone(), remap(x.clone(), map, next)))
                    .collect(),
                e.loc.clone(),
            ),
            V::List(l) => list(l.iter().map(|x| remap(x.clone(), map, next)).collect()),
            V::Tup(l) => V::Tup(Rc::new(
                l.iter().map(|x| remap(x.clone(), map, next)).collect(),
            )),
            other => other,
        }
    }

    let cevs: Vec<V> = evs.into_iter().map(|v| remap(v, &mut map, &mut next)).collect();
    let mut cwits: BTreeMap<u32, Vec<V>> = BTreeMap::new();
    for (k, vs) in witnesses {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for v in vs {
            let live = match &v {
                V::Sym(id) => {
                    map.contains_key(id)
                        || sym_fields
                            .iter()
                            .any(|((base, _), fid)| base == id && map.contains_key(fid))
                }
                _ => false,
            };
            if live {
                let rv = remap(v, &mut map, &mut next);
                if seen.insert(sym_repr(&rv)) {
                    out.push(rv);
                }
            }
        }
        if !out.is_empty() {
            cwits.insert(k, out);
        }
    }
    let mut cfields: BTreeMap<(u32, String), u32> = BTreeMap::new();
    for ((base, fname), fid) in sym_fields {
        if let (Some(&nb), Some(&nf)) = (map.get(&base), map.get(&fid)) {
            cfields.insert((nb, fname), nf);
        }
    }
    let mut cneq: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (a, b) in neq {
        if let (Some(&na), Some(&nb)) = (map.get(&a), map.get(&b))
            && na != nb
        {
            cneq.insert(if na < nb { (na, nb) } else { (nb, na) });
        }
    }
    (cevs, cneq, cwits, cfields, next)
}

fn closure_field_proj(c: &ExprClosure) -> Option<String> {
    if c.inputs.len() != 1 {
        return None;
    }
    let param = match &c.inputs[0] {
        Pat::Ident(pi) => pi.ident.to_string(),
        Pat::Type(pt) => match &*pt.pat {
            Pat::Ident(pi) => pi.ident.to_string(),
            _ => return None,
        },
        _ => return None,
    };
    let mut e: &Expr = &c.body;
    loop {
        match e {
            Expr::Reference(r) => e = &r.expr,
            Expr::Paren(p) => e = &p.expr,
            Expr::Group(g) => e = &g.expr,
            Expr::MethodCall(mc)
                if matches!(
                    mc.method.to_string().as_str(),
                    "clone" | "to_owned" | "as_ref"
                ) =>
            {
                e = &mc.receiver;
            }
            _ => break,
        }
    }
    if let Expr::Field(f) = e
        && let Expr::Path(p) = &*f.base
        && p.path.is_ident(&param)
        && let Member::Named(id) = &f.member
    {
        return Some(id.to_string());
    }
    None
}

fn exact(v: &V, o: &mut String) -> bool {
    match v {
        V::Unk => o.push('_'),
        V::Unit => o.push_str("()"),
        V::Bool(b) => o.push_str(&b.to_string()),
        V::Int(i) => o.push_str(&i.to_string()),
        V::Str(s) => {
            o.push('"');
            o.push_str(s);
            o.push('"');
        }
        V::Func(f) => o.push_str(f),
        V::Me => o.push_str("Me"),
        V::En(e) => {
            o.push_str(&e.ty);
            o.push(':');
            o.push_str(&e.var);
            o.push('{');
            for (k, x) in &e.f {
                o.push_str(k);
                o.push('=');
                if !exact(x, o) {
                    return false;
                }
                o.push(',');
            }
            o.push('}');
        }
        V::List(l) | V::Tup(l) => {
            o.push('[');
            for x in l.iter() {
                if !exact(x, o) {
                    return false;
                }
                o.push(',');
            }
            o.push(']');
        }
        V::Clo(_) | V::LocalFn(_) | V::Build | V::Sym(_) | V::Cond(_) | V::OpenList(_) | V::Filtered(_) => return false,
    }
    true
}

fn ident_calls(ts: proc_macro2::TokenStream, out: &mut BTreeSet<String>) {
    use proc_macro2::TokenTree as T;
    let v: Vec<T> = ts.into_iter().collect();
    for (i, t) in v.iter().enumerate() {
        match t {
            T::Ident(id) => {
                if let Some(T::Group(g)) = v.get(i + 1) {
                    if g.delimiter() == proc_macro2::Delimiter::Parenthesis {
                        out.insert(id.to_string());
                    }
                } else if i > 1 && matches!(&v[i - 1], T::Punct(p) if p.as_char() == ':') {
                    out.insert(id.to_string());
                }
            }
            T::Group(g) => ident_calls(g.stream(), out),
            _ => {}
        }
    }
}

struct Guard {
    events: Expr,
    applied: Vec<(Pat, Option<Expr>)>,
    reset: Option<(Pat, Option<Expr>)>,
}

fn pat_if(i: ParseStream) -> Result<(Pat, Option<Expr>)> {
    let p = Pat::parse_multi_with_leading_vert(i)?;
    let g = if i.peek(Token![if]) {
        i.parse::<Token![if]>()?;
        Some(i.parse()?)
    } else {
        None
    };
    Ok((p, g))
}

fn parse_guard(i: ParseStream) -> Result<Guard> {
    let events: Expr = i.parse()?;
    let (mut applied, mut reset) = (vec![], None);
    while i.peek(Token![,]) {
        i.parse::<Token![,]>()?;
        if i.is_empty() {
            break;
        }
        let k: Ident = i.parse()?;
        i.parse::<Token![:]>()?;
        let p = pat_if(i)?;
        match k.to_string().as_str() {
            "already_applied" => applied.push(p),
            "resets_on" => reset = Some(p),
            "snapshot" => {}
            _ => return Err(i.error("unknown idempotency_guard key")),
        }
    }
    Ok(Guard {
        events,
        applied,
        reset,
    })
}

fn parse_matches(i: ParseStream) -> Result<(Expr, Pat, Option<Expr>)> {
    let e: Expr = i.parse()?;
    i.parse::<Token![,]>()?;
    let (p, g) = pat_if(i)?;
    let _ = i.parse::<Option<Token![,]>>()?;
    Ok((e, p, g))
}

struct Run<'a> {
    k: &'a Krate,
    entity: &'a str,
    events: Vec<V>,
    fields: BTreeMap<String, V>,
    build: BTreeMap<String, V>,
    bon: bool,
    init: Option<Vec<V>>,
    picks: Vec<(usize, usize)>,
    at: usize,
    steps: usize,
    depth: usize,
    over: bool,
    stack: Vec<*const Func>,
    memo: Rc<RefCell<HashMap<String, Option<Vec<V>>>>>,
    dirty: String,
    budget: &'a RefCell<usize>,
    cur_file: String,
    next_sym: u32,
    uf: BTreeMap<u32, u32>,
    neq: BTreeSet<(u32, u32)>,
    sym_fields: BTreeMap<(u32, String), u32>,
    witnesses: BTreeMap<u32, Vec<V>>,
}

impl Run<'_> {
    fn fresh_sym(&mut self) -> u32 {
        let id = self.next_sym;
        self.next_sym = self.next_sym.saturating_add(1);
        id
    }

    fn sym_field(&mut self, base: u32, field: &str) -> u32 {
        let root = self.find(base);
        let key = (root, field.to_string());
        if let Some(&id) = self.sym_fields.get(&key) {
            self.find(id)
        } else {
            let id = self.fresh_sym();
            self.sym_fields.insert(key, id);
            id
        }
    }

    fn find(&self, mut x: u32) -> u32 {
        while let Some(&p) = self.uf.get(&x) {
            if p == x {
                break;
            }
            x = p;
        }
        x
    }

    fn unify(&mut self, a: u32, b: u32) -> bool {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return true;
        }
        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
        if self.neq.contains(&(lo, hi)) {
            return false;
        }
        // Check if remapping hi -> lo creates any (x, x) contradiction in neq
        let mut updated = BTreeSet::new();
        for &(x, y) in &self.neq {
            let nx = if x == hi { lo } else { x };
            let ny = if y == hi { lo } else { y };
            if nx == ny {
                return false;
            }
            updated.insert(if nx < ny { (nx, ny) } else { (ny, nx) });
        }
        self.uf.insert(hi, lo);
        self.neq = updated;
        // Also unify any common projected fields of hi and lo
        let hi_fields: Vec<(String, u32)> = self
            .sym_fields
            .iter()
            .filter_map(|((b, f), &fid)| (*b == hi).then(|| (f.clone(), fid)))
            .collect();
        for (f, fid) in hi_fields {
            if let Some(&lfid) = self.sym_fields.get(&(lo, f.clone())) {
                if !self.unify(lfid, fid) {
                    return false;
                }
            } else {
                self.sym_fields.insert((lo, f), fid);
            }
        }
        true
    }

    fn assert_neq(&mut self, a: u32, b: u32) -> bool {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return false;
        }
        let pair = if ra < rb { (ra, rb) } else { (rb, ra) };
        self.neq.insert(pair);
        true
    }

    fn eval_cond(&self, c: &Cond) -> Option<bool> {
        match c {
            Cond::Eq(a, b) => {
                let ra = self.find(*a);
                let rb = self.find(*b);
                if ra == rb {
                    Some(true)
                } else if self.neq.contains(&(ra.min(rb), ra.max(rb))) {
                    Some(false)
                } else {
                    None
                }
            }
            Cond::Not(inner) => self.eval_cond(inner).map(|x| !x),
            Cond::And(a, b) => and3(self.eval_cond(a), self.eval_cond(b)),
            Cond::Or(a, b) => {
                let ea = self.eval_cond(a);
                let eb = self.eval_cond(b);
                match (ea, eb) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                }
            }
        }
    }

    fn assert_cond(&mut self, c: &Cond, want: bool) -> R<()> {
        match c {
            Cond::Eq(a, b) => {
                let ok = if want {
                    self.unify(*a, *b)
                } else {
                    self.assert_neq(*a, *b)
                };
                if !ok {
                    return Err(Ctl::Stop);
                }
                Ok(())
            }
            Cond::Not(inner) => self.assert_cond(inner, !want),
            Cond::And(a, b) => {
                if want {
                    self.assert_cond(a, true)?;
                    self.assert_cond(b, true)
                } else {
                    match (self.eval_cond(a), self.eval_cond(b)) {
                        (Some(false), _) | (_, Some(false)) => Ok(()),
                        (Some(true), _) => self.assert_cond(b, false),
                        (_, Some(true)) => self.assert_cond(a, false),
                        _ => {
                            if self.pick(2) == 0 {
                                self.assert_cond(a, false)
                            } else {
                                self.assert_cond(b, false)
                            }
                        }
                    }
                }
            }
            Cond::Or(a, b) => {
                if !want {
                    self.assert_cond(a, false)?;
                    self.assert_cond(b, false)
                } else {
                    match (self.eval_cond(a), self.eval_cond(b)) {
                        (Some(true), _) | (_, Some(true)) => Ok(()),
                        (Some(false), _) => self.assert_cond(b, true),
                        (_, Some(false)) => self.assert_cond(a, true),
                        _ => {
                            if self.pick(2) == 0 {
                                self.assert_cond(a, true)
                            } else {
                                self.assert_cond(b, true)
                            }
                        }
                    }
                }
            }
        }
    }

    fn truth_val(&self, v: &V) -> Option<bool> {
        match v {
            V::Bool(b) => Some(*b),
            V::Cond(c) => self.eval_cond(c),
            _ => None,
        }
    }

    fn maybe_val(&mut self, v: &V) -> R<bool> {
        match v {
            V::Bool(b) => Ok(*b),
            V::Cond(c) => {
                if let Some(b) = self.eval_cond(c) {
                    Ok(b)
                } else {
                    let b = self.pick(2) == 0;
                    self.assert_cond(c, b)?;
                    Ok(b)
                }
            }
            _ => Ok(self.pick(2) == 0),
        }
    }

    fn not_val(&self, v: V) -> V {
        match v {
            V::Bool(b) => V::Bool(!b),
            V::Cond(c) => {
                if let Some(b) = self.eval_cond(&c) {
                    V::Bool(!b)
                } else {
                    V::Cond(Rc::new(Cond::Not(c)))
                }
            }
            _ => V::Unk,
        }
    }

    fn and_val(&self, a: V, b: V) -> V {
        match (self.truth_val(&a), self.truth_val(&b)) {
            (Some(false), _) | (_, Some(false)) => V::Bool(false),
            (Some(true), Some(true)) => V::Bool(true),
            (Some(true), None) => b,
            (None, Some(true)) => a,
            _ => match (a, b) {
                (V::Cond(ca), V::Cond(cb)) => V::Cond(Rc::new(Cond::And(ca, cb))),
                _ => V::Unk,
            },
        }
    }

    fn or_val(&self, a: V, b: V) -> V {
        match (self.truth_val(&a), self.truth_val(&b)) {
            (Some(true), _) | (_, Some(true)) => V::Bool(true),
            (Some(false), Some(false)) => V::Bool(false),
            (Some(false), None) => b,
            (None, Some(false)) => a,
            _ => match (a, b) {
                (V::Cond(ca), V::Cond(cb)) => V::Cond(Rc::new(Cond::Or(ca, cb))),
                _ => V::Unk,
            },
        }
    }

    fn eq_val(&self, a: &V, b: &V) -> V {
        match (a, b) {
            (V::Sym(x), V::Sym(y)) => {
                let rx = self.find(*x);
                let ry = self.find(*y);
                if rx == ry {
                    V::Bool(true)
                } else if self.neq.contains(&(rx.min(ry), rx.max(ry))) {
                    V::Bool(false)
                } else {
                    V::Cond(Rc::new(Cond::Eq(rx, ry)))
                }
            }
            (V::Bool(a), V::Bool(b)) => V::Bool(a == b),
            (V::Int(a), V::Int(b)) => V::Bool(a == b),
            (V::Str(a), V::Str(b)) => V::Bool(a == b),
            (V::Unit, V::Unit) => V::Bool(true),
            (V::En(a), V::En(b)) => {
                if a.var != b.var || (a.var.is_empty() && a.ty != b.ty) {
                    return V::Bool(false);
                }
                let mut acc = V::Bool(true);
                for (k, x) in &a.f {
                    let y = b
                        .f
                        .iter()
                        .find(|(n, _)| n == k)
                        .map(|x| x.1.clone())
                        .unwrap_or(V::Unk);
                    acc = self.and_val(acc, self.eq_val(x, &y));
                    if matches!(acc, V::Bool(false)) {
                        return acc;
                    }
                }
                acc
            }
            (V::Tup(a), V::Tup(b)) if a.len() == b.len() => {
                let mut acc = V::Bool(true);
                for (x, y) in a.iter().zip(b.iter()) {
                    acc = self.and_val(acc, self.eq_val(x, y));
                    if matches!(acc, V::Bool(false)) {
                        return acc;
                    }
                }
                acc
            }
            _ => V::Unk,
        }
    }

    fn resolve_val(&self, v: &V) -> V {
        match v {
            V::Sym(id) => V::Sym(self.find(*id)),
            V::En(e) => en_loc(
                &e.ty,
                &e.var,
                e.f.iter().map(|(k, x)| (k.clone(), self.resolve_val(x))).collect(),
                e.loc.clone(),
            ),
            V::List(l) => list(l.iter().map(|x| self.resolve_val(x)).collect()),
            V::Tup(l) => V::Tup(Rc::new(l.iter().map(|x| self.resolve_val(x)).collect())),
            other => other.clone(),
        }
    }

    fn mk_loc<T: Spanned>(&self, node: &T) -> Option<SourceLoc> {
        if self.cur_file.is_empty() {
            return None;
        }
        let sp = node.span();
        Some(SourceLoc {
            file: self.cur_file.clone(),
            start_line: sp.start().line,
            end_line: sp.end().line,
        })
    }
    fn pick(&mut self, n: usize) -> usize {
        if self.at == self.picks.len() {
            self.picks.push((0, n));
        }
        let c = self.picks[self.at].0;
        self.at += 1;
        c
    }

    fn maybe(&mut self, t: Option<bool>) -> bool {
        match t {
            Some(b) => b,
            None => self.pick(2) == 0,
        }
    }

    fn bind(&self, env: &mut Env, n: String, v: V) {
        env.last_mut().unwrap().insert(n, v);
    }

    fn isvar(&self, s: &[String], v: &V) -> Option<bool> {
        let last = s.last()?;
        match v {
            V::En(e) => Some(if e.var.is_empty() {
                e.ty == *last || s.len() == 1
            } else {
                e.var == *last
            }),
            V::Unk | V::Sym(_) => {
                let owner = if s.len() > 1 { &s[s.len() - 2] } else { "" };
                if self.k.enums.get(owner).is_some_and(|x| x.len() == 1) {
                    return Some(true);
                }
                if s.len() == 1
                    && !matches!(last.as_str(), "Some" | "None" | "Ok" | "Err")
                    && self.k.structs.contains_key(last)
                {
                    Some(true)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn pm(&mut self, p: &Pat, v: &V, env: &mut Env, ty: &str) -> R<Option<bool>> {
        Ok(match p {
            Pat::Wild(_) | Pat::Rest(_) => Some(true),
            Pat::Ident(i) => {
                let n = i.ident.to_string();
                if let Some((_, sub)) = &i.subpat {
                    let r = self.pm(sub, v, env, ty)?;
                    self.bind(env, n, v.clone());
                    return Ok(r);
                }
                if upper(&n) && i.by_ref.is_none() && i.mutability.is_none() {
                    return Ok(self.isvar(&[n], v));
                }
                self.bind(env, n, v.clone());
                Some(true)
            }
            Pat::Reference(r) => self.pm(&r.pat, v, env, ty)?,
            Pat::Paren(r) => self.pm(&r.pat, v, env, ty)?,
            Pat::Type(r) => self.pm(&r.pat, v, env, ty)?,
            Pat::Lit(l) => {
                let x = self.ev(&Expr::Lit(l.clone()), env, ty)?;
                eq3(&x, v)
            }
            Pat::Or(o) => {
                let mut r = Some(false);
                for c in &o.cases {
                    match self.pm(c, v, env, ty)? {
                        Some(true) => return Ok(Some(true)),
                        None => r = None,
                        _ => {}
                    }
                }
                r
            }
            Pat::Path(p) => self.isvar(&segs(&p.path), v),
            Pat::TupleStruct(t) => {
                let mut r = self.isvar(&segs(&t.path), v);
                if r == Some(false) {
                    return Ok(r);
                }
                for (i, q) in t.elems.iter().enumerate() {
                    if matches!(q, Pat::Rest(_)) {
                        break;
                    }
                    let x = self.get(v, &i.to_string());
                    r = and3(r, self.pm(q, &x, env, ty)?);
                }
                r
            }
            Pat::Struct(s) => {
                let mut r = self.isvar(&segs(&s.path), v);
                if r == Some(false) {
                    return Ok(r);
                }
                for f in &s.fields {
                    let n = match &f.member {
                        Member::Named(i) => i.to_string(),
                        Member::Unnamed(i) => i.index.to_string(),
                    };
                    let x = self.get(v, &n);
                    r = and3(r, self.pm(&f.pat, &x, env, ty)?);
                }
                r
            }
            Pat::Tuple(t) => {
                let mut r = Some(true);
                for (i, q) in t.elems.iter().enumerate() {
                    let x = if let V::Tup(vs) = v {
                        vs.get(i).cloned().unwrap_or(V::Unk)
                    } else {
                        V::Unk
                    };
                    r = and3(r, self.pm(q, &x, env, ty)?);
                }
                r
            }
            Pat::Slice(t) => {
                for q in &t.elems {
                    self.pm(q, &V::Unk, env, ty)?;
                }
                None
            }
            _ => None,
        })
    }

    fn get(&mut self, v: &V, n: &str) -> V {
        match v {
            V::Me if n == "events" => list(self.events.clone()),
            V::Me => self.fields.get(n).cloned().unwrap_or(V::Unk),
            V::Sym(id) => V::Sym(self.sym_field(*id, n)),
            V::En(e)
                if n == "event"
                    && e.ty == format!("{}Event", self.entity)
                    && !e.f.iter().any(|x| x.0 == "event") =>
            {
                v.clone()
            }
            V::En(e) => e
                .f
                .iter()
                .find(|(k, _)| k == n)
                .map(|x| x.1.clone())
                .unwrap_or(V::Unk),
            V::Tup(t) => n
                .parse::<usize>()
                .ok()
                .and_then(|i| t.get(i).cloned())
                .unwrap_or(V::Unk),
            _ => V::Unk,
        }
    }

    fn block(&mut self, b: &Block, env: &mut Env, ty: &str) -> R {
        env.push(HashMap::new());
        let depth = env.len();
        let r = self.stmts(b, env, ty);
        env.truncate(depth);
        env.pop();
        r
    }

    fn stmts(&mut self, b: &Block, env: &mut Env, ty: &str) -> R {
        let mut last = V::Unit;
        for s in &b.stmts {
            last = V::Unit;
            match s {
                Stmt::Local(l) => {
                    let v = match &l.init {
                        Some(i) => self.ev(&i.expr, env, ty)?,
                        None => V::Unk,
                    };
                    let t = self.pm(&l.pat, &v, env, ty)?;
                    if let Some(LocalInit {
                        diverge: Some((_, d)),
                        ..
                    }) = &l.init
                        && !self.maybe(t)
                    {
                        self.ev(d, env, ty)?;
                        return Err(Ctl::Stop);
                    }
                }
                Stmt::Expr(e, semi) => {
                    let v = self.ev(e, env, ty)?;
                    if semi.is_none() {
                        last = v;
                    }
                }
                Stmt::Macro(m) => {
                    let v = self.mac(&m.mac, env, ty)?;
                    if m.semi_token.is_none() {
                        last = v;
                    }
                }
                Stmt::Item(Item::Fn(f)) if !test_only(&f.attrs) => {
                    let fname = f.sig.ident.to_string();
                    let func = Rc::new(Func {
                        pure_: pure_fn(&f.sig, &f.block),
                        ty: ty.to_string(),
                        sig: f.sig.clone(),
                        block: (*f.block).clone(),
                        private: true,
                        inherent: false,
                        file: self.cur_file.clone(),
                    });
                    self.bind(env, fname, V::LocalFn(func));
                }
                Stmt::Item(_) => {}
            }
        }
        Ok(last)
    }

    fn has_let(e: &Expr) -> bool {
        match e {
            Expr::Let(_) => true,
            Expr::Binary(b) if matches!(b.op, BinOp::And(_)) => {
                Self::has_let(&b.left) || Self::has_let(&b.right)
            }
            Expr::Paren(p) => Self::has_let(&p.expr),
            _ => false,
        }
    }

    fn cond(&mut self, e: &Expr, env: &mut Env, ty: &str) -> R<bool> {
        match e {
            Expr::Let(l) => {
                let v = self.ev(&l.expr, env, ty)?;
                let t = self.pm(&l.pat, &v, env, ty)?;
                Ok(self.maybe(t))
            }
            Expr::Binary(b) if Self::has_let(e) => {
                Ok(self.cond(&b.left, env, ty)? && self.cond(&b.right, env, ty)?)
            }
            _ => {
                let v = self.ev(e, env, ty)?;
                self.maybe_val(&v)
            }
        }
    }

    fn assign(&mut self, to: &Expr, v: V, env: &mut Env, ty: &str) -> R<()> {
        match to {
            Expr::Path(p) if p.path.get_ident().is_some() => {
                let n = p.path.get_ident().unwrap().to_string();
                for s in env.iter_mut().rev() {
                    if let Some(x) = s.get_mut(&n) {
                        *x = v;
                        return Ok(());
                    }
                }
            }
            Expr::Unary(u) => return self.assign(&u.expr, v, env, ty),
            Expr::Paren(p) => return self.assign(&p.expr, v, env, ty),
            Expr::Field(f) => {
                let base = self.ev(&f.base, env, ty)?;
                if let (V::Me, Member::Named(n)) = (&base, &f.member) {
                    self.dirty.push_str(&format!("{n}="));
                    exact(&v, &mut self.dirty);
                    self.fields.insert(n.to_string(), v);
                } else if let (V::En(e), Member::Named(n)) = (&base, &f.member) {
                    let n = n.to_string();
                    let (ty0, var, mut fs, loc) =
                        (e.ty.clone(), e.var.clone(), e.f.clone(), e.loc.clone());
                    match fs.iter_mut().find(|x| x.0 == n) {
                        Some(x) => x.1 = v,
                        None => fs.push((n, v)),
                    }
                    return self.assign(&f.base, en_loc(&ty0, &var, fs, loc), env, ty);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn items(&mut self, v: &V) -> Option<Vec<V>> {
        match v {
            V::List(l) => Some(l.to_vec()),
            V::En(e) if e.ty == "Option" => Some(e.f.iter().map(|x| x.1.clone()).collect()),
            _ => None,
        }
    }

    fn mac(&mut self, m: &Macro, env: &mut Env, ty: &str) -> R {
        let Some(last_seg) = m.path.segments.last() else {
            return Ok(V::Unk);
        };
        let n = last_seg.ident.to_string();
        match n.as_str() {
            "matches" => {
                let Ok((e, p, g)) = parse_matches.parse2(m.tokens.clone()) else {
                    return Ok(V::Unk);
                };
                let v = self.ev(&e, env, ty)?;
                env.push(HashMap::new());
                let t = self.pm(&p, &v, env, ty)?;
                let out = if t == Some(false) {
                    V::Bool(false)
                } else if let Some(g) = g {
                    let gv = self.ev(&g, env, ty)?;
                    self.and_val(tri(t), gv)
                } else {
                    tri(t)
                };
                env.pop();
                Ok(out)
            }
            "idempotency_guard" => {
                let Ok(g) = parse_guard.parse2(m.tokens.clone()) else {
                    self.over = true;
                    return Ok(V::Unk);
                };
                let evs = self.ev(&g.events, env, ty)?;
                let Some(evs) = self.items(&evs) else {
                    return if self.pick(2) == 0 {
                        Ok(V::Unit)
                    } else {
                        Err(Ctl::Ret(en("Idempotent", "AlreadyApplied", vec![])))
                    };
                };
                for e in evs {
                    let e = match &e {
                        V::En(x) if x.ty == "Replay" => x.f[0].1.clone(),
                        _ => e,
                    };
                    for (i, (p, c)) in g
                        .applied
                        .iter()
                        .map(|x| (0, x))
                        .chain(g.reset.iter().map(|x| (1, x)))
                        .map(|(i, x)| (i, (&x.0, &x.1)))
                    {
                        env.push(HashMap::new());
                        let t = self.pm(p, &e, env, ty)?;
                        let matched = if t == Some(false) {
                            V::Bool(false)
                        } else if let Some(c) = c {
                            let cv = self.ev(c, env, ty)?;
                            self.and_val(tri(t), cv)
                        } else {
                            tri(t)
                        };
                        env.pop();
                        if self.maybe_val(&matched)? {
                            return if i == 0 {
                                Err(Ctl::Ret(en("Idempotent", "AlreadyApplied", vec![])))
                            } else {
                                Ok(V::Unit)
                            };
                        }
                    }
                }
                Ok(V::Unit)
            }
            "vec" => {
                let Ok(a) = punctuated::Punctuated::<Expr, Token![,]>::parse_terminated
                    .parse2(m.tokens.clone())
                else {
                    return Ok(V::Unk);
                };
                let mut o = vec![];
                for e in &a {
                    o.push(self.ev(e, env, ty)?);
                }
                Ok(list(o))
            }
            "unreachable" | "panic" | "todo" | "unimplemented" => Err(Ctl::Stop),
            _ => Ok(V::Unk),
        }
    }

    fn invoke(&mut self, f: &Rc<Func>, me: Option<V>, args: Vec<V>) -> R {
        if self.depth > 14 || self.stack.contains(&Rc::as_ptr(f)) {
            return Ok(V::Unk);
        }
        if self.depth > 0 && f.pure_ {
            let mut key = format!("{:p}|{}|", Rc::as_ptr(f), self.dirty);
            let fine = me.as_ref().is_none_or(|m| exact(m, &mut key))
                && args.iter().all(|a| {
                    key.push('|');
                    exact(a, &mut key)
                });
            if fine {
                let known = self.memo.borrow().get(&key).cloned();
                let answers = match known {
                    Some(a) => a,
                    None => {
                        let mut over = false;
                        let mut out: Vec<V> = vec![];
                        let mut seen = HashSet::new();
                        let mut hard = false;
                        let mut st = self.stack.clone();
                        st.push(Rc::as_ptr(f));
                        let all = all_paths(300, &mut over, |p| {
                            let mut r = Run {
                                k: self.k,
                                entity: self.entity,
                                events: self.events.clone(),
                                fields: self.fields.clone(),
                                build: BTreeMap::new(),
                                bon: false,
                                init: None,
                                picks: p,
                                at: 0,
                                steps: 0,
                                depth: self.depth,
                                over: false,
                                stack: st.clone(),
                                memo: self.memo.clone(),
                                dirty: self.dirty.clone(),
                                budget: self.budget,
                                cur_file: f.file.clone(),
                                next_sym: self.next_sym,
                                uf: self.uf.clone(),
                                neq: self.neq.clone(),
                                sym_fields: self.sym_fields.clone(),
                                witnesses: self.witnesses.clone(),
                            };
                            let init_uf = r.uf.len();
                            let init_neq = r.neq.len();
                            let init_wit: usize = r.witnesses.values().map(Vec::len).sum();
                            let x = r.body(f, me.clone(), args.clone()).ok().map(|v| {
                                let mutated = r.uf.len() != init_uf
                                    || r.neq.len() != init_neq
                                    || r.witnesses.values().map(Vec::len).sum::<usize>() != init_wit;
                                (v, mutated)
                            });
                            (r.picks, r.over, x)
                        });
                        for (v, mutated) in all {
                            let mut e = String::new();
                            if mutated || !exact(&v, &mut e) {
                                hard = true;
                                break;
                            }
                            if seen.insert(e) {
                                out.push(v);
                            }
                        }
                        let a = if hard {
                            None
                        } else if over || out.len() > 12 {
                            Some(vec![V::Unk])
                        } else {
                            Some(out)
                        };
                        self.memo.borrow_mut().insert(key, a.clone());
                        a
                    }
                };
                if let Some(mut a) = answers {
                    return match a.len() {
                        0 => Err(Ctl::Stop),
                        1 => Ok(a.remove(0)),
                        n => {
                            let i = self.pick(n);
                            Ok(a.remove(i))
                        }
                    };
                }
            }
        }
        self.stack.push(Rc::as_ptr(f));
        let r = self.body(f, me, args);
        self.stack.pop();
        r
    }

    fn body(&mut self, f: &Rc<Func>, me: Option<V>, args: Vec<V>) -> R {
        self.depth += 1;
        let prev_file = std::mem::replace(&mut self.cur_file, f.file.clone());
        let mut env: Env = vec![HashMap::new()];
        if let Some(m) = me {
            env[0].insert("self".into(), m);
        }
        let mut it = args.into_iter();
        for a in &f.sig.inputs {
            if let FnArg::Typed(t) = a {
                let v = it.next().unwrap_or_else(|| {
                    if self.depth == 1 {
                        V::Sym(self.fresh_sym())
                    } else {
                        V::Unk
                    }
                });
                self.pm(&t.pat, &v, &mut env, &f.ty)?;
            }
        }
        let r = self.block(&f.block, &mut env, &f.ty);
        self.cur_file = prev_file;
        self.depth -= 1;
        match r {
            Ok(v) | Err(Ctl::Ret(v)) => Ok(v),
            Err(Ctl::Stop) => Err(Ctl::Stop),
            _ => Ok(V::Unk),
        }
    }

    fn apply(&mut self, c: &V, args: Vec<V>) -> R {
        match c {
            V::Clo(c) => {
                let mut env = c.env.clone();
                env.push(HashMap::new());
                for (p, a) in c.c.inputs.iter().zip(args) {
                    self.pm(p, &a, &mut env, &c.ty)?;
                }
                let prev_file = std::mem::replace(&mut self.cur_file, c.file.clone());
                let res = match self.ev(&c.c.body, &mut env, &c.ty) {
                    Err(Ctl::Ret(v)) => Ok(v),
                    x => x,
                };
                self.cur_file = prev_file;
                res
            }
            V::En(e) if e.f.is_empty() => Ok(en_loc(
                &e.ty,
                &e.var,
                args.into_iter()
                    .enumerate()
                    .map(|(i, a)| (i.to_string(), a))
                    .collect(),
                e.loc.clone(),
            )),
            V::LocalFn(f) => self.invoke(f, None, args),
            V::Func(n) => {
                let p: Vec<&str> = n.split("::").collect();
                match (n.as_str(), p.len()) {
                    ("Some", _) => Ok(some(args.into_iter().next().unwrap_or(V::Unk))),
                    ("Ok", _) => Ok(ok(args.into_iter().next().unwrap_or(V::Unk))),
                    (_, 2) => {
                        if let Some(f) = self.k.methods.get(&(p[0].into(), p[1].into())).cloned() {
                            let mut a = args.into_iter();
                            if f.sig.receiver().is_some() {
                                let me = a.next();
                                self.invoke(&f, me, a.collect())
                            } else {
                                self.invoke(&f, None, a.collect())
                            }
                        } else {
                            Ok(V::Unk)
                        }
                    }
                    _ => {
                        if let Some(fs) = self.k.free.get(n)
                            && fs.len() == 1
                        {
                            let f = fs[0].clone();
                            return self.invoke(&f, None, args);
                        }
                        Ok(V::Unk)
                    }
                }
            }
            _ => Ok(V::Unk),
        }
    }

    fn test(&mut self, c: &V, x: V) -> R<bool> {
        let v = self.apply(c, vec![x])?;
        self.maybe_val(&v)
    }

    fn method(&mut self, r: V, n: &str, a: Vec<V>) -> R {
        let a0 = a.first().cloned().unwrap_or(V::Unk);
        if let V::En(e) = &r
            && let Some(f) = self.k.methods.get(&(e.ty.clone(), n.to_string())).cloned()
            && f.sig.receiver().is_some()
        {
            return self.invoke(&f, Some(r.clone()), a);
        }
        if n == "initial_events" {
            if let Some(l) = a
                .iter()
                .find(|x| matches!(x, V::List(_)))
                .cloned()
                .and_then(|x| self.items(&x))
            {
                self.init = Some(l);
            }
            return Ok(V::Unk);
        }
        if let (V::Unk, "then" | "then_some") = (&r, n) {
            return if self.pick(2) == 0 {
                let v = if n == "then" {
                    self.apply(&a0, vec![])?
                } else {
                    a0
                };
                Ok(some(v))
            } else {
                Ok(none())
            };
        }
        if matches!(
            n,
            "clone"
                | "cloned"
                | "copied"
                | "to_owned"
                | "into"
                | "as_ref"
                | "as_mut"
                | "as_deref"
                | "as_deref_mut"
                | "borrow"
                | "by_ref"
                | "classify"
                | "lift"
                | "narrow_rejected"
                | "iter_all"
                | "iter_persisted"
                | "iter"
                | "iter_mut"
                | "into_iter"
                | "to_vec"
                | "as_slice"
                | "collect"
                | "peekable"
                | "fuse"
                | "map_err"
                | "inspect"
                | "into_inner"
        ) {
            return Ok(r);
        }
        match &r {
            V::Build => {
                if n == "build" {
                    return Ok(ok(V::Build));
                }
                let f = n.strip_prefix("maybe_").unwrap_or(n);
                let opt = self
                    .k
                    .structs
                    .get(self.entity)
                    .and_then(|s| s.iter().find(|x| x.0 == f))
                    .is_some_and(|x| x.1.starts_with("Option"));
                let v = if self.bon && opt && !n.starts_with("maybe_") {
                    some(a0)
                } else {
                    a0
                };
                self.build.insert(f.to_string(), v);
                return Ok(V::Build);
            }
            V::Bool(b) => {
                return Ok(match n {
                    "then" => {
                        if *b {
                            some(self.apply(&a0, vec![])?)
                        } else {
                            none()
                        }
                    }
                    "then_some" => {
                        if *b {
                            some(a0)
                        } else {
                            none()
                        }
                    }
                    "not" => V::Bool(!b),
                    _ => V::Unk,
                });
            }
            V::List(l) => {
                let l = l.to_vec();
                return Ok(match n {
                    "rev" => list(l.into_iter().rev().collect()),
                    "replay" => list(
                        l.into_iter()
                            .map(|e| en("Replay", "Event", vec![("0".into(), e)]))
                            .collect(),
                    ),
                    "any" => {
                        for x in l {
                            if self.test(&a0, x)? {
                                return Ok(V::Bool(true));
                            }
                        }
                        V::Bool(false)
                    }
                    "all" => {
                        for x in l {
                            if !self.test(&a0, x)? {
                                return Ok(V::Bool(false));
                            }
                        }
                        V::Bool(true)
                    }
                    "find" => {
                        for x in l {
                            if self.test(&a0, x.clone())? {
                                return Ok(some(x));
                            }
                        }
                        none()
                    }
                    "find_map" => {
                        for x in l {
                            let v = self.apply(&a0, vec![x])?;
                            match &v {
                                V::En(e) if e.var == "None" => {}
                                V::En(_) => return Ok(v),
                                _ => {
                                    if self.pick(2) == 0 {
                                        return Ok(some(V::Unk));
                                    }
                                }
                            }
                        }
                        none()
                    }
                    "filter" => {
                        let mut o = vec![];
                        for x in l {
                            if self.test(&a0, x.clone())? {
                                o.push(x);
                            }
                        }
                        list(o)
                    }
                    "filter_map" | "flat_map" => {
                        let mut o = vec![];
                        for x in l {
                            let v = self.apply(&a0, vec![x])?;
                            match self.items(&v) {
                                Some(i) => o.extend(i),
                                None => {
                                    if self.pick(2) == 0 {
                                        o.push(V::Unk);
                                    }
                                }
                            }
                        }
                        list(o)
                    }
                    "map" => {
                        let mut o = vec![];
                        for x in l {
                            o.push(self.apply(&a0, vec![x])?);
                        }
                        list(o)
                    }
                    "for_each" => {
                        for x in l {
                            self.apply(&a0, vec![x])?;
                        }
                        V::Unit
                    }
                    "take_while" | "map_while" => {
                        let mut o = vec![];
                        for x in l {
                            if n == "map_while" {
                                let v = self.apply(&a0, vec![x])?;
                                match self.items(&v) {
                                    Some(i) if i.is_empty() => break,
                                    Some(i) => o.extend(i),
                                    None => {
                                        if self.pick(2) == 0 {
                                            o.push(V::Unk);
                                        } else {
                                            break;
                                        }
                                    }
                                }
                            } else if self.test(&a0, x.clone())? {
                                o.push(x);
                            } else {
                                break;
                            }
                        }
                        list(o)
                    }
                    "skip_while" => {
                        let mut o = vec![];
                        let mut on = false;
                        for x in l {
                            if !on && self.test(&a0, x.clone())? {
                                continue;
                            }
                            on = true;
                            o.push(x);
                        }
                        list(o)
                    }
                    "fold" => {
                        let f = a.get(1).cloned().unwrap_or(V::Unk);
                        let mut acc = a0;
                        for x in l {
                            acc = self.apply(&f, vec![acc, x])?;
                        }
                        acc
                    }
                    "last" | "next_back" => l.last().cloned().map_or(none(), some),
                    "next" | "first" => l.first().cloned().map_or(none(), some),
                    "is_empty" => V::Bool(l.is_empty()),
                    "count" | "len" => {
                        if l.is_empty() {
                            V::Int(0)
                        } else {
                            V::Unk
                        }
                    }
                    "contains" => {
                        let mut acc = V::Bool(false);
                        for x in &l {
                            acc = self.or_val(acc, self.eq_val(x, &a0));
                            if matches!(acc, V::Bool(true)) {
                                break;
                            }
                        }
                        acc
                    }
                    "chain" => match self.items(&a0) {
                        Some(i) => list(l.into_iter().chain(i).collect()),
                        None => list(l),
                    },
                    "max" | "min" | "max_by_key" | "min_by_key" | "max_by" | "min_by"
                    | "reduce" => {
                        if l.is_empty() {
                            none()
                        } else {
                            some(V::Unk)
                        }
                    }
                    "entity_first_persisted_at" | "entity_last_modified_at" => some(V::Unk),
                    _ => V::Unk,
                });
            }
            V::En(e) if e.ty == "Option" || e.ty == "Result" => {
                let good = matches!(e.var.as_str(), "Some" | "Ok");
                let x = e.f.first().map(|x| x.1.clone()).unwrap_or(V::Unk);
                let wrap = |v: V| en(&e.ty, &e.var, vec![("0".into(), v)]);
                return Ok(match n {
                    "is_some" | "is_ok" => V::Bool(good),
                    "is_none" | "is_err" => V::Bool(!good),
                    "is_some_and" | "is_ok_and" => {
                        if good {
                            let v = self.apply(&a0, vec![x])?;
                            tri(truth(&v))
                        } else {
                            V::Bool(false)
                        }
                    }
                    "is_none_or" => {
                        if good {
                            let v = self.apply(&a0, vec![x])?;
                            tri(truth(&v))
                        } else {
                            V::Bool(true)
                        }
                    }
                    "map" => {
                        if good {
                            wrap(self.apply(&a0, vec![x])?)
                        } else {
                            r.clone()
                        }
                    }
                    "and_then" => {
                        if good {
                            self.apply(&a0, vec![x])?
                        } else {
                            r.clone()
                        }
                    }
                    "or" => {
                        if good {
                            r.clone()
                        } else {
                            a0
                        }
                    }
                    "or_else" => {
                        if good {
                            r.clone()
                        } else {
                            self.apply(&a0, vec![])?
                        }
                    }
                    "unwrap_or" => {
                        if good {
                            x
                        } else {
                            a0
                        }
                    }
                    "unwrap_or_else" => {
                        if good {
                            x
                        } else {
                            self.apply(&a0, vec![x])?
                        }
                    }
                    "unwrap_or_default" => {
                        if good {
                            x
                        } else {
                            V::Unk
                        }
                    }
                    "map_or" => {
                        if good {
                            let f = a.get(1).cloned().unwrap_or(V::Unk);
                            self.apply(&f, vec![x])?
                        } else {
                            a0
                        }
                    }
                    "map_or_else" => {
                        if good {
                            let f = a.get(1).cloned().unwrap_or(V::Unk);
                            self.apply(&f, vec![x])?
                        } else {
                            self.apply(&a0, vec![])?
                        }
                    }
                    "ok_or" => {
                        if good {
                            ok(x)
                        } else {
                            en("Result", "Err", vec![("0".into(), a0)])
                        }
                    }
                    "ok_or_else" => {
                        if good {
                            ok(x)
                        } else {
                            let v = self.apply(&a0, vec![])?;
                            en("Result", "Err", vec![("0".into(), v)])
                        }
                    }
                    "ok" => {
                        if good {
                            some(x)
                        } else {
                            none()
                        }
                    }
                    "err" => {
                        if good {
                            none()
                        } else {
                            some(x)
                        }
                    }
                    "filter" => {
                        if good && self.test(&a0, x.clone())? {
                            r.clone()
                        } else {
                            none()
                        }
                    }
                    "flatten" => {
                        if good {
                            match x {
                                V::En(_) => x,
                                _ => {
                                    if self.pick(2) == 0 {
                                        some(V::Unk)
                                    } else {
                                        none()
                                    }
                                }
                            }
                        } else {
                            r.clone()
                        }
                    }
                    "zip" => {
                        if !good {
                            none()
                        } else {
                            match &a0 {
                                V::En(o) if o.var == "None" => none(),
                                V::En(o) if o.var == "Some" => {
                                    some(V::Tup(Rc::new(vec![x, o.f[0].1.clone()])))
                                }
                                _ => {
                                    if self.pick(2) == 0 {
                                        some(V::Tup(Rc::new(vec![x, V::Unk])))
                                    } else {
                                        none()
                                    }
                                }
                            }
                        }
                    }
                    "unwrap" | "expect" => {
                        if good {
                            x
                        } else {
                            return Err(Ctl::Stop);
                        }
                    }
                    "chain" => {
                        let mut l: Vec<V> = e.f.iter().map(|x| x.1.clone()).collect();
                        if let Some(i) = self.items(&a0) {
                            l.extend(i);
                        }
                        list(l)
                    }
                    _ => V::Unk,
                });
            }
            V::En(e) if e.ty == "Idempotent" => {
                let done = e.var == "Executed";
                let x = e.f.first().map(|x| x.1.clone()).unwrap_or(V::Unk);
                return Ok(match n {
                    "did_execute" | "is_executed" => V::Bool(done),
                    "was_already_applied"
                    | "was_ignored"
                    | "is_already_applied"
                    | "did_not_execute" => V::Bool(!done),
                    "map" => {
                        if done {
                            en("Idempotent", "Executed", vec![("0".into(), self.apply(&a0, vec![x])?)])
                        } else {
                            r.clone()
                        }
                    }
                    "unwrap" | "expect" => {
                        if done {
                            x
                        } else {
                            return Err(Ctl::Stop);
                        }
                    }
                    "executed" | "ok" => {
                        if done {
                            some(x)
                        } else {
                            none()
                        }
                    }
                    _ => V::Unk,
                });
            }
            V::OpenList(oid) => {
                let oid = *oid;
                return Ok(match n {
                    "find" => {
                        if self.pick(2) == 0 {
                            let elem = V::Sym(self.fresh_sym());
                            let pred_res = self.apply(&a0, vec![elem.clone()])?;
                            if !self.maybe_val(&pred_res)? {
                                return Err(Ctl::Stop);
                            }
                            self.witnesses.entry(oid).or_default().push(elem.clone());
                            some(elem)
                        } else {
                            none()
                        }
                    }
                    "filter" => {
                        let wits = self.witnesses.get(&oid).cloned().unwrap_or_default();
                        let mut must = Vec::new();
                        for w in wits {
                            let pv = self.apply(&a0, vec![w.clone()])?;
                            if self.truth_val(&pv) == Some(true) {
                                must.push(w);
                            }
                        }
                        if must.is_empty() && matches!(a0, V::Clo(_)) {
                            let probe = V::Sym(self.fresh_sym());
                            let pv = self.apply(&a0, vec![probe])?;
                            if self.truth_val(&pv) == Some(false) {
                                return Ok(list(vec![]));
                            }
                        }
                        V::Filtered(Rc::new(Filtered {
                            must,
                            pred: a0,
                            proj_field: None,
                        }))
                    }
                    "any" => {
                        let wits = self.witnesses.get(&oid).cloned().unwrap_or_default();
                        for w in wits {
                            let pv = self.apply(&a0, vec![w])?;
                            if self.truth_val(&pv) == Some(true) {
                                return Ok(V::Bool(true));
                            }
                        }
                        if matches!(a0, V::Clo(_)) {
                            let probe = V::Sym(self.fresh_sym());
                            let pv = self.apply(&a0, vec![probe])?;
                            if self.truth_val(&pv) == Some(false) {
                                return Ok(V::Bool(false));
                            }
                        }
                        V::Unk
                    }
                    "is_empty" => {
                        if self.witnesses.get(&oid).is_some_and(|w| !w.is_empty()) {
                            V::Bool(false)
                        } else {
                            V::Unk
                        }
                    }
                    _ => V::Unk,
                });
            }
            V::Filtered(fl) => {
                let fl = fl.clone();
                return Ok(match n {
                    "map" => {
                        let proj = if let V::Clo(c) = &a0 {
                            closure_field_proj(&c.c)
                        } else {
                            None
                        };
                        V::Filtered(Rc::new(Filtered {
                            must: fl.must.clone(),
                            pred: fl.pred.clone(),
                            proj_field: proj.or_else(|| fl.proj_field.clone()),
                        }))
                    }
                    "is_empty" => {
                        if !fl.must.is_empty() {
                            V::Bool(false)
                        } else {
                            V::Unk
                        }
                    }
                    "len" | "count" => {
                        if !fl.must.is_empty() {
                            V::Int(fl.must.len() as i128)
                        } else {
                            V::Unk
                        }
                    }
                    "next" | "first" => {
                        if let Some(w) = fl.must.first() {
                            let out = match &fl.proj_field {
                                Some(f) => self.get(w, f),
                                None => w.clone(),
                            };
                            some(out)
                        } else if self.pick(2) == 0 {
                            some(V::Sym(self.fresh_sym()))
                        } else {
                            none()
                        }
                    }
                    "contains" => {
                        for w in &fl.must {
                            let wp = match &fl.proj_field {
                                Some(f) => self.get(w, f),
                                None => w.clone(),
                            };
                            if self.truth_val(&self.eq_val(&wp, &a0)) == Some(true) {
                                return Ok(V::Bool(true));
                            }
                        }
                        // Upper bound / necessity: target in xs.filter(pred).map(proj)
                        // requires pred(elem) where proj(elem) == target.
                        let elem = if let Some(f) = &fl.proj_field {
                            let eid = self.fresh_sym();
                            if let V::Sym(tid) = a0 {
                                let rtid = self.find(tid);
                                self.sym_fields.insert((eid, f.clone()), rtid);
                            }
                            V::Sym(eid)
                        } else {
                            a0.clone()
                        };
                        self.apply(&fl.pred, vec![elem])?
                    }
                    _ => V::Unk,
                });
            }
            _ => {}
        }
        let makes = |c: &V| {
            if let V::Clo(c) = c {
                let t = c.c.to_token_stream().to_string();
                t.contains("Event ::") || t.contains("events . push")
            } else {
                false
            }
        };
        if matches!(r, V::Unk | V::Sym(_)) {
            if n == "zip"
                && let V::En(o) = &a0
                && o.var == "None"
            {
                return Ok(none());
            }
            if n == "filter"
                && matches!(a0, V::Clo(_))
            {
                let v = self.apply(&a0, vec![V::Unk])?;
                if truth(&v) == Some(false) {
                    return Ok(list(vec![]));
                }
            }
            if let Some(c) = a.iter().find(|c| makes(c)).cloned() {
                return if self.pick(2) == 0 {
                    let v = self.apply(&c, vec![V::Unk; 3])?;
                    Ok(if n == "map" { some(v) } else { v })
                } else {
                    Ok(none())
                };
            }
            if let Some(fs) = self.k.byname.get(n) {
                let fs: Vec<_> = fs
                    .iter()
                    .filter(|f| f.inherent && f.sig.receiver().is_some())
                    .collect();
                if fs.len() == 1 && fs[0].ty != self.entity {
                    let f = fs[0].clone();
                    return self.invoke(&f, Some(V::Unk), a);
                }
            }
        }
        Ok(V::Unk)
    }

    fn my_events(&mut self, e: &Expr, env: &Env) -> bool {
        if let Expr::Field(f) = e
            && let (Expr::Path(p), Member::Named(m)) = (&*f.base, &f.member)
        {
            return m == "events" && p.path.is_ident("self") && matches!(look(env, "self"), Some(V::Me));
        }
        false
    }

    fn ev(&mut self, e: &Expr, env: &mut Env, ty: &str) -> R {
        self.steps += 1;
        {
            let mut b = self.budget.borrow_mut();
            *b = b.saturating_add(1);
            if *b > step_budget() {
                self.over = true;
                return Err(Ctl::Stop);
            }
        }
        if self.steps > 40_000 {
            self.over = true;
            return Err(Ctl::Stop);
        }
        Ok(match e {
            Expr::Lit(l) => match &l.lit {
                Lit::Bool(b) => V::Bool(b.value),
                Lit::Int(i) => i.base10_parse().map(V::Int).unwrap_or(V::Unk),
                Lit::Str(s) => V::Str(s.value()),
                _ => V::Unk,
            },
            Expr::Paren(p) => self.ev(&p.expr, env, ty)?,
            Expr::Group(p) => self.ev(&p.expr, env, ty)?,
            Expr::Reference(p) => self.ev(&p.expr, env, ty)?,
            Expr::Cast(p) => self.ev(&p.expr, env, ty)?,
            Expr::Unary(u) => {
                let v = self.ev(&u.expr, env, ty)?;
                match u.op {
                    UnOp::Deref(_) => v,
                    UnOp::Not(_) => self.not_val(v),
                    _ => V::Unk,
                }
            }
            Expr::Block(b) => self.block(&b.block, env, ty)?,
            Expr::Path(p) => {
                let s = segs(&p.path);
                if s.is_empty() {
                    return Ok(V::Unk);
                }
                if s.len() == 1 {
                    if let Some(v) = look(env, &s[0]) {
                        return Ok(v);
                    }
                    if s[0] == "None" {
                        return Ok(none());
                    }
                    if let Some(c) = self.k.consts.get(&s[0]).cloned() {
                        return self.ev(&c, &mut vec![HashMap::new()], ty);
                    }
                    return Ok(if upper(&s[0]) && !caps(&s[0]) {
                        if s[0] == "Some" || s[0] == "Ok" {
                            V::Func(s[0].clone())
                        } else {
                            en_loc(&s[0], "", vec![], self.mk_loc(e))
                        }
                    } else {
                        V::Func(s[0].clone())
                    });
                }
                let last = s.last().unwrap();
                let own = if s[s.len() - 2] == "Self" {
                    ty.to_string()
                } else {
                    s[s.len() - 2].clone()
                };
                if upper(last) && !caps(last) {
                    en_loc(&own, last, vec![], self.mk_loc(e))
                } else if caps(last) {
                    V::Unk
                } else {
                    V::Func(format!("{own}::{last}"))
                }
            }
            Expr::Field(f) => {
                let b = self.ev(&f.base, env, ty)?;
                let n = match &f.member {
                    Member::Named(i) => i.to_string(),
                    Member::Unnamed(i) => i.index.to_string(),
                };
                self.get(&b, &n)
            }
            Expr::Binary(b) => {
                let l = self.ev(&b.left, env, ty)?;
                match b.op {
                    BinOp::And(_) => {
                        if self.truth_val(&l) == Some(false) {
                            return Ok(V::Bool(false));
                        }
                        if matches!(l, V::Cond(_)) && !self.maybe_val(&l)? {
                            return Ok(V::Bool(false));
                        }
                        let r = self.ev(&b.right, env, ty)?;
                        self.and_val(l, r)
                    }
                    BinOp::Or(_) => {
                        if self.truth_val(&l) == Some(true) {
                            return Ok(V::Bool(true));
                        }
                        if matches!(l, V::Cond(_)) && self.maybe_val(&l)? {
                            return Ok(V::Bool(true));
                        }
                        let r = self.ev(&b.right, env, ty)?;
                        self.or_val(l, r)
                    }
                    BinOp::Eq(_) => {
                        let r = self.ev(&b.right, env, ty)?;
                        self.eq_val(&l, &r)
                    }
                    BinOp::Ne(_) => {
                        let r = self.ev(&b.right, env, ty)?;
                        let eq = self.eq_val(&l, &r);
                        self.not_val(eq)
                    }
                    BinOp::Lt(_) | BinOp::Gt(_) | BinOp::Le(_) | BinOp::Ge(_) => {
                        let r = self.ev(&b.right, env, ty)?;
                        if let (V::Int(x), V::Int(y)) = (&l, &r) {
                            V::Bool(match b.op {
                                BinOp::Lt(_) => x < y,
                                BinOp::Gt(_) => x > y,
                                BinOp::Le(_) => x <= y,
                                _ => x >= y,
                            })
                        } else {
                            V::Unk
                        }
                    }
                    BinOp::AddAssign(_)
                    | BinOp::SubAssign(_)
                    | BinOp::MulAssign(_)
                    | BinOp::DivAssign(_) => {
                        self.ev(&b.right, env, ty)?;
                        self.assign(&b.left, V::Unk, env, ty)?;
                        V::Unit
                    }
                    _ => {
                        self.ev(&b.right, env, ty)?;
                        V::Unk
                    }
                }
            }
            Expr::Assign(a) => {
                let v = self.ev(&a.right, env, ty)?;
                self.assign(&a.left, v, env, ty)?;
                V::Unit
            }
            Expr::If(i) => {
                env.push(HashMap::new());
                let c = match self.cond(&i.cond, env, ty) {
                    Ok(c) => c,
                    Err(x) => {
                        env.pop();
                        return Err(x);
                    }
                };
                let r = if c {
                    self.block(&i.then_branch, env, ty)
                } else {
                    env.pop();
                    env.push(HashMap::new());
                    match &i.else_branch {
                        Some((_, e)) => self.ev(e, env, ty),
                        None => Ok(V::Unit),
                    }
                };
                env.pop();
                r?
            }
            Expr::Let(_) => V::Bool(self.cond(e, env, ty)?),
            Expr::Match(m) => {
                let v = self.ev(&m.expr, env, ty)?;
                let n = m.arms.len();
                for (i, a) in m.arms.iter().enumerate() {
                    env.push(HashMap::new());
                    let t = self.pm(&a.pat, &v, env, ty)?;
                    let matched = if t == Some(false) {
                        V::Bool(false)
                    } else if let Some((_, g)) = &a.guard {
                        let gv = self.ev(g, env, ty)?;
                        self.and_val(tri(t), gv)
                    } else if t.is_none() && i == n - 1 && a.guard.is_none() {
                        V::Bool(true)
                    } else {
                        tri(t)
                    };
                    if self.maybe_val(&matched)? {
                        let r = self.ev(&a.body, env, ty);
                        env.pop();
                        return r;
                    }
                    env.pop();
                }
                return Err(Ctl::Stop);
            }
            Expr::Return(r) => {
                let v = match &r.expr {
                    Some(e) => self.ev(e, env, ty)?,
                    None => V::Unit,
                };
                return Err(Ctl::Ret(v));
            }
            Expr::Break(_) => return Err(Ctl::Brk),
            Expr::Continue(_) => return Err(Ctl::Cont),
            Expr::Try(t) => {
                let v = self.ev(&t.expr, env, ty)?;
                match &v {
                    V::En(e) if e.var == "Err" || (e.ty == "Option" && e.var == "None") => {
                        return Err(Ctl::Ret(v.clone()));
                    }
                    V::En(e) if e.ty == "Option" || e.ty == "Result" => {
                        e.f.first().map(|x| x.1.clone()).unwrap_or(V::Unk)
                    }
                    _ => v,
                }
            }
            Expr::Tuple(t) => {
                if t.elems.is_empty() {
                    return Ok(V::Unit);
                }
                let mut o = vec![];
                for x in &t.elems {
                    o.push(self.ev(x, env, ty)?);
                }
                V::Tup(Rc::new(o))
            }
            Expr::Array(t) => {
                let mut o = vec![];
                for x in &t.elems {
                    o.push(self.ev(x, env, ty)?);
                }
                list(o)
            }
            Expr::Struct(s) => {
                let p = segs(&s.path);
                let mut f = vec![];
                for x in &s.fields {
                    let n = match &x.member {
                        Member::Named(i) => i.to_string(),
                        Member::Unnamed(i) => i.index.to_string(),
                    };
                    f.push((n, self.ev(&x.expr, env, ty)?));
                }
                let Some(last) = p.last() else {
                    return Ok(V::Unk);
                };
                if p.len() > 1 {
                    let own = if p[p.len() - 2] == "Self" {
                        ty.to_string()
                    } else {
                        p[p.len() - 2].clone()
                    };
                    if upper(&own) {
                        en_loc(&own, last, f, self.mk_loc(s))
                    } else {
                        en_loc(last, "", f, self.mk_loc(s))
                    }
                } else {
                    en_loc(if last == "Self" { ty } else { last }, "", f, self.mk_loc(s))
                }
            }
            Expr::Closure(c) => V::Clo(Rc::new(Clo {
                c: c.clone(),
                env: env.clone(),
                ty: ty.into(),
                file: self.cur_file.clone(),
            })),
            Expr::Macro(m) => self.mac(&m.mac, env, ty)?,
            Expr::ForLoop(f) => {
                let it = self.ev(&f.expr, env, ty)?;
                let l = match self.items(&it) {
                    Some(l) => l,
                    None => {
                        if self.pick(2) == 0 {
                            vec![V::Unk]
                        } else {
                            vec![]
                        }
                    }
                };
                for x in l {
                    env.push(HashMap::new());
                    let d = env.len();
                    let r = match self.pm(&f.pat, &x, env, ty) {
                        Ok(_) => self.block(&f.body, env, ty),
                        Err(x) => Err(x),
                    };
                    env.truncate(d);
                    env.pop();
                    match r {
                        Ok(_) | Err(Ctl::Cont) => {}
                        Err(Ctl::Brk) => break,
                        Err(x) => return Err(x),
                    }
                }
                V::Unit
            }
            Expr::While(w) => {
                for _ in 0..3 {
                    env.push(HashMap::new());
                    let c = self.cond(&w.cond, env, ty)?;
                    if !c {
                        env.pop();
                        return Ok(V::Unit);
                    }
                    let r = self.block(&w.body, env, ty);
                    env.pop();
                    match r {
                        Ok(_) | Err(Ctl::Cont) => {}
                        Err(Ctl::Brk) => return Ok(V::Unit),
                        Err(x) => return Err(x),
                    }
                }
                return Err(Ctl::Stop);
            }
            Expr::Loop(w) => {
                for _ in 0..3 {
                    match self.block(&w.body, env, ty) {
                        Ok(_) | Err(Ctl::Cont) => {}
                        Err(Ctl::Brk) => return Ok(V::Unk),
                        Err(x) => return Err(x),
                    }
                }
                return Err(Ctl::Stop);
            }
            Expr::Call(c) => {
                let mut a = vec![];
                for x in &c.args {
                    a.push(self.ev(x, env, ty)?);
                }
                let Expr::Path(p) = &*c.func else {
                    let f = self.ev(&c.func, env, ty)?;
                    return self.apply(&f, a);
                };
                let s = segs(&p.path);
                let Some(last) = s.last().cloned() else {
                    return Ok(V::Unk);
                };
                let own = if s.len() > 1 {
                    if s[s.len() - 2] == "Self" {
                        ty.to_string()
                    } else {
                        s[s.len() - 2].clone()
                    }
                } else {
                    String::new()
                };
                if s.len() == 1 {
                    match last.as_str() {
                        "Some" => return Ok(some(a.into_iter().next().unwrap_or(V::Unk))),
                        "Ok" => return Ok(ok(a.into_iter().next().unwrap_or(V::Unk))),
                        "Err" => {
                            return Ok(en(
                                "Result",
                                "Err",
                                vec![("0".into(), a.into_iter().next().unwrap_or(V::Unk))],
                            ));
                        }
                        "Self" => {
                            return Ok(en(
                                ty,
                                "",
                                a.into_iter()
                                    .enumerate()
                                    .map(|(i, x)| (i.to_string(), x))
                                    .collect(),
                            ));
                        }
                        _ => {}
                    }
                    if let Some(f) = look(env, &last) {
                        return self.apply(&f, a);
                    }
                }
                if upper(&last) && !caps(&last) {
                    let f = a
                        .into_iter()
                        .enumerate()
                        .map(|(i, x)| (i.to_string(), x))
                        .collect();
                    let loc = self.mk_loc(c);
                    return Ok(if own.is_empty() || !upper(&own) {
                        en_loc(&last, "", f, loc)
                    } else {
                        en_loc(&own, &last, f, loc)
                    });
                }
                if own == self.entity && last == "hydrator" {
                    self.bon = true;
                    return Ok(V::Build);
                }
                if own == format!("{}Builder", self.entity) && last == "default" {
                    return Ok(V::Build);
                }
                if matches!(own.as_str(), "HashSet" | "BTreeSet" | "Vec")
                    && matches!(last.as_str(), "new" | "default" | "with_capacity")
                {
                    return Ok(list(vec![]));
                }
                if last == "default"
                    && !self.k.methods.iter().any(|((t, n), f)| {
                        *t == own
                            && (n == "default"
                                || f.sig
                                    .receiver()
                                    .is_some_and(|r| r.mutability.is_some() && r.reference.is_some()))
                    })
                    && let Some(fs) = self.k.structs.get(&own)
                {
                    let fs = fs
                        .iter()
                        .map(|(n, t)| {
                            (
                                n.clone(),
                                if t.starts_with("Option") {
                                    none()
                                } else if t == "bool" {
                                    V::Bool(false)
                                } else {
                                    self.k
                                        .standard
                                        .get(t)
                                        .map_or(V::Unk, |x| en(t, x, vec![]))
                                },
                            )
                        })
                        .collect();
                    return Ok(en(&own, "", fs));
                }
                if own == "EntityEvents" && last == "init" {
                    if let Some(l) = a
                        .iter()
                        .find(|x| matches!(x, V::List(_)))
                        .cloned()
                        .and_then(|x| self.items(&x))
                    {
                        self.init = Some(l);
                    }
                    return Ok(V::Unk);
                }
                if let Some(f) = self.k.methods.get(&(own.clone(), last.clone())).cloned() {
                    return if f.sig.receiver().is_some() {
                        let mut it = a.into_iter();
                        let me = it.next();
                        self.invoke(&f, me, it.collect())
                    } else {
                        self.invoke(&f, None, a)
                    };
                }
                if !upper(&own)
                    && let Some(fs) = self.k.free.get(&last)
                    && fs.len() == 1
                {
                    let f = fs[0].clone();
                    return self.invoke(&f, None, a);
                }
                // External 1-arg `T::from(x)` preserves symbolic identity (like `.into()`)
                if last == "from" && a.len() == 1 {
                    return Ok(a.into_iter().next().unwrap_or(V::Unk));
                }
                // External 0-arg ID constructors (`FooId::new()`) get a fresh symbolic ID
                if last == "new" && a.is_empty() && upper(&own) {
                    return Ok(V::Sym(self.fresh_sym()));
                }
                V::Unk
            }
            Expr::MethodCall(m) => {
                let n = m.method.to_string();
                if self.my_events(&m.receiver, env)
                    && matches!(n.as_str(), "push" | "extend")
                    && !m.args.is_empty()
                {
                    let v = self.ev(&m.args[0], env, ty)?;
                    if n == "push" {
                        exact(&v, &mut self.dirty);
                        self.events.push(v);
                    } else if let Some(l) = self.items(&v) {
                        self.events.extend(l);
                    }
                    return Ok(V::Unit);
                }
                if matches!(n.as_str(), "push" | "extend" | "push_back" | "insert" | "remove")
                    && !m.args.is_empty()
                    && let Expr::Path(p) = &*m.receiver
                    && let Some(id) = p.path.get_ident()
                    && let Some(V::List(l)) = look(env, &id.to_string())
                {
                    let v = self.ev(&m.args[0], env, ty)?;
                    let mut l = l.to_vec();
                    match n.as_str() {
                        "extend" => {
                            if let Some(i) = self.items(&v) {
                                l.extend(i);
                            }
                            self.assign(&m.receiver, list(l), env, ty)?;
                            return Ok(V::Unit);
                        }
                        "insert" => {
                            let has = l
                                .iter()
                                .any(|x| self.truth_val(&self.eq_val(x, &v)) == Some(true));
                            if !has {
                                l.push(v);
                            }
                            self.assign(&m.receiver, list(l), env, ty)?;
                            return Ok(if has { V::Bool(false) } else { V::Unk });
                        }
                        "remove" => {
                            if l.is_empty() {
                                return Ok(V::Bool(false));
                            }
                            let mut removed = false;
                            let mut keep = Vec::with_capacity(l.len());
                            for x in l {
                                let eq = self.eq_val(&x, &v);
                                if self.maybe_val(&eq)? {
                                    removed = true;
                                } else {
                                    keep.push(x);
                                }
                            }
                            if removed {
                                self.assign(&m.receiver, list(keep), env, ty)?;
                            }
                            return Ok(V::Bool(removed));
                        }
                        _ => {
                            l.push(v);
                            self.assign(&m.receiver, list(l), env, ty)?;
                            return Ok(V::Unit);
                        }
                    }
                }
                let r = self.ev(&m.receiver, env, ty)?;
                let mut a = vec![];
                for x in &m.args {
                    a.push(self.ev(x, env, ty)?);
                }
                if let V::Me = r {
                    if n == "events" {
                        return Ok(list(self.events.clone()));
                    }
                    if let Some(f) = self
                        .k
                        .methods
                        .get(&(self.entity.to_string(), n.clone()))
                        .cloned()
                    {
                        return self.invoke(&f, Some(V::Me), a);
                    }
                    return Ok(V::Unk);
                }
                self.method(r, &n, a)?
            }
            _ => V::Unk,
        })
    }
}

fn look(env: &Env, n: &str) -> Option<V> {
    env.iter().rev().find_map(|s| s.get(n).cloned())
}

struct Lits<'a> {
    ty: String,
    out: &'a mut BTreeMap<(String, String), Vec<Expr>>,
}

impl<'b> Visit<'b> for Lits<'_> {
    fn visit_expr_struct(&mut self, s: &'b ExprStruct) {
        let p = segs(&s.path);
        if p.len() == 1 {
            let t = if p[0] == "Self" {
                self.ty.clone()
            } else {
                p[0].clone()
            };
            if t.starts_with("New") {
                for f in &s.fields {
                    if let Member::Named(n) = &f.member {
                        self.out
                            .entry((t.clone(), n.to_string()))
                            .or_default()
                            .push(f.expr.clone());
                    }
                }
            }
        }
        syn::visit::visit_expr_struct(self, s);
    }

    fn visit_expr_method_call(&mut self, m: &'b ExprMethodCall) {
        if m.args.len() == 1 {
            let mut r: &Expr = &m.receiver;
            loop {
                match r {
                    Expr::MethodCall(x) => r = &x.receiver,
                    Expr::Try(x) => r = &x.expr,
                    _ => break,
                }
            }
            if let Expr::Call(c) = r
                && let Expr::Path(p) = &*c.func
            {
                let s = segs(&p.path);
                if s.len() == 2 && s[0].starts_with("New") {
                    self.out
                        .entry((s[0].clone(), m.method.to_string()))
                        .or_default()
                        .push(m.args[0].clone());
                }
            }
        }
        syn::visit::visit_expr_method_call(self, m);
    }
}

fn pure_fn(s: &Signature, b: &Block) -> bool {
    !s.inputs.iter().any(|a| match a {
        FnArg::Receiver(r) => r.mutability.is_some() && r.reference.is_some(),
        FnArg::Typed(t) => t.ty.to_token_stream().to_string().starts_with("& mut"),
    }) && !b.to_token_stream().to_string().contains("events . push")
        && !matches!(
            s.ident.to_string().as_str(),
            "into_events" | "try_from_events"
        )
}

fn test_only(a: &[Attribute]) -> bool {
    a.iter().any(|a| {
        let t = a.to_token_stream().to_string().replace(' ', "");
        t.contains("cfg(test)") || t.starts_with("#[test]") || t.starts_with("#[tokio::test")
    })
}

fn load(k: &mut Krate, items: &[Item], file: &str) {
    for it in items {
        match it {
            Item::Mod(m) if !test_only(&m.attrs) && m.ident != "tests" => {
                if let Some((_, i)) = &m.content {
                    load(k, i, file);
                }
            }
            Item::Enum(e) => {
                if let Some(v) = e
                    .variants
                    .iter()
                    .find(|v| v.attrs.iter().any(|a| a.path().is_ident("default")))
                {
                    k.standard.insert(e.ident.to_string(), v.ident.to_string());
                }
                k.enums.insert(
                    e.ident.to_string(),
                    e.variants.iter().map(|v| v.ident.to_string()).collect(),
                );
            }
            Item::Struct(s) => {
                for f in &s.fields {
                    for a in &f.attrs {
                        if a.path().is_ident("builder") {
                            let t = a.meta.to_token_stream().to_string();
                            if (t.contains("default") || t.contains("skip"))
                                && !t.contains("start_fn")
                            {
                                let e = t
                                    .split("default =")
                                    .nth(1)
                                    .or_else(|| t.split("skip =").nth(1))
                                    .and_then(|x| {
                                        parse_str::<Expr>(
                                            x.trim()
                                                .trim_end_matches(')')
                                                .split(',')
                                                .next()
                                                .unwrap_or(""),
                                        )
                                        .ok()
                                    });
                                if let Some(i) = &f.ident {
                                    k.optional.insert((s.ident.to_string(), i.to_string()), e);
                                }
                            }
                        }
                    }
                }
                k.structs.insert(
                    s.ident.to_string(),
                    s.fields
                        .iter()
                        .enumerate()
                        .map(|(i, f)| {
                            (
                                f.ident.as_ref().map_or(i.to_string(), |x| x.to_string()),
                                f.ty.to_token_stream().to_string().replace(' ', ""),
                            )
                        })
                        .collect(),
                );
            }
            Item::Const(c) => {
                k.consts.insert(c.ident.to_string(), (*c.expr).clone());
            }
            Item::Fn(f) if !test_only(&f.attrs) => {
                Lits {
                    ty: String::new(),
                    out: &mut k.lits,
                }
                .visit_block(&f.block);
                k.free
                    .entry(f.sig.ident.to_string())
                    .or_default()
                    .push(Rc::new(Func {
                        pure_: pure_fn(&f.sig, &f.block),
                        ty: String::new(),
                        sig: f.sig.clone(),
                        block: (*f.block).clone(),
                        private: false,
                        inherent: false,
                        file: file.into(),
                    }));
            }
            Item::Impl(i) if !test_only(&i.attrs) => {
                let Type::Path(t) = &*i.self_ty else {
                    continue;
                };
                let Some(seg) = t.path.segments.last() else {
                    continue;
                };
                let ty = seg.ident.to_string();
                for x in &i.items {
                    if let ImplItem::Fn(f) = x {
                        if test_only(&f.attrs) {
                            continue;
                        }
                        Lits {
                            ty: ty.clone(),
                            out: &mut k.lits,
                        }
                        .visit_block(&f.block);
                        let n = f.sig.ident.to_string();
                        let g = Rc::new(Func {
                            pure_: pure_fn(&f.sig, &f.block),
                            ty: ty.clone(),
                            sig: f.sig.clone(),
                            block: f.block.clone(),
                            private: matches!(f.vis, Visibility::Inherited),
                            inherent: i.trait_.is_none(),
                            file: file.into(),
                        });
                        k.byname.entry(n.clone()).or_default().push(g.clone());
                        if i.trait_.is_none() || !k.methods.contains_key(&(ty.clone(), n.clone())) {
                            k.methods.insert((ty.clone(), n), g);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

struct Named<'a> {
    event: &'a str,
    out: BTreeSet<String>,
}

impl<'b> Visit<'b> for Named<'_> {
    fn visit_pat(&mut self, p: &'b Pat) {
        let path = match p {
            Pat::Struct(s) => Some(&s.path),
            Pat::TupleStruct(s) => Some(&s.path),
            Pat::Path(s) => Some(&s.path),
            _ => None,
        };
        if let Some(p) = path {
            let s = segs(p);
            if s.len() > 1 && (s[s.len() - 2] == self.event || s[s.len() - 2] == "Self") {
                self.out.insert(s.last().unwrap().clone());
            }
        }
        syn::visit::visit_pat(self, p);
    }

    fn visit_macro(&mut self, m: &'b Macro) {
        let t = m.tokens.to_string();
        let key = format!("{} :: ", self.event);
        for (i, _) in t.match_indices(&key) {
            self.out.insert(
                t[i + key.len()..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric())
                    .collect(),
            );
        }
    }
}

struct Arms<'a> {
    event: &'a str,
    out: BTreeSet<String>,
}

impl<'b> Visit<'b> for Arms<'_> {
    fn visit_arm(&mut self, a: &'b Arm) {
        let empty = matches!(&*a.body, Expr::Block(b) if b.block.stmts.is_empty())
            || matches!(&*a.body, Expr::Tuple(t) if t.elems.is_empty());
        if !empty {
            let mut n = Named {
                event: self.event,
                out: BTreeSet::new(),
            };
            n.visit_pat(&a.pat);
            self.out.extend(n.out);
        }
        syn::visit::visit_arm(self, a);
    }
}

fn all_paths<T>(
    cap: usize,
    over: &mut bool,
    mut go: impl FnMut(Vec<(usize, usize)>) -> (Vec<(usize, usize)>, bool, Option<T>),
) -> Vec<T> {
    let (mut picks, mut out, mut n) = (vec![], vec![], 0);
    loop {
        let (p, o, r) = go(picks);
        picks = p;
        *over |= o;
        out.extend(r);
        n += 1;
        if n > cap {
            *over = true;
            break;
        }
        while let Some((c, m)) = picks.last_mut() {
            if *c + 1 < *m {
                *c += 1;
                break;
            }
            picks.pop();
        }
        if picks.is_empty() {
            break;
        }
    }
    out
}

fn val_name(v: &V) -> String {
    if let V::En(e) = v {
        if e.var.is_empty() {
            e.ty.clone()
        } else {
            e.var.clone()
        }
    } else {
        "?".into()
    }
}

fn analyze_entity(k: &Krate, target: &EntityTarget) -> TransitionAnalysis {
    let entity = target.entity_name.as_str();
    let event = target.event_enum.as_str();
    let new = target.builder_struct.as_str();

    let mut over = false;
    let budget = RefCell::new(0usize);
    let memo: Rc<RefCell<HashMap<String, Option<Vec<V>>>>> = Rc::new(RefCell::new(HashMap::new()));

    let run = |events: Vec<V>,
               fields: BTreeMap<String, V>,
               picks: Vec<(usize, usize)>,
               next_sym: u32,
               neq: BTreeSet<(u32, u32)>,
               witnesses: BTreeMap<u32, Vec<V>>,
               sym_fields: BTreeMap<(u32, String), u32>| Run {
        k,
        entity,
        events,
        fields,
        build: BTreeMap::new(),
        bon: false,
        init: None,
        picks,
        at: 0,
        steps: 0,
        depth: 0,
        over: false,
        stack: vec![],
        memo: memo.clone(),
        dirty: String::new(),
        budget: &budget,
        cur_file: String::new(),
        next_sym,
        uf: BTreeMap::new(),
        neq,
        sym_fields,
        witnesses,
    };

    // 1. Initial event sequences from `IntoEvents::into_events`
    let mut start = vec![];
    let mut seen0 = BTreeSet::new();
    if let Some(f) = k.methods.get(&(new.to_string(), "into_events".to_string())) {
        for l in all_paths(400, &mut over, |p| {
            let mut r = run(
                vec![],
                BTreeMap::new(),
                p,
                0,
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
            );
            let mut fs = vec![];
            for (n, _) in k.structs.get(new).cloned().unwrap_or_default() {
                let mut vals: Vec<V> = vec![];
                if let Some(es) = k.lits.get(&(new.to_string(), n.clone())) {
                    for e in es {
                        let v = r.ev(e, &mut vec![HashMap::new()], "").unwrap_or(V::Unk);
                        let known = matches!(&v, V::En(x) if x.f.is_empty() && !x.var.is_empty());
                        if !known {
                            vals.clear();
                            break;
                        }
                        if !vals.iter().any(|x| repr(x) == repr(&v)) {
                            vals.push(v);
                        }
                    }
                }
                if let Some(d) = k.optional.get(&(new.to_string(), n.clone())) {
                    let v = match d {
                        Some(e) => r.ev(e, &mut vec![HashMap::new()], "").unwrap_or(V::Unk),
                        None => {
                            let t = &k.structs[new].iter().find(|x| x.0 == n).unwrap().1;
                            if t.starts_with("Option") {
                                none()
                            } else if t == "bool" {
                                V::Bool(false)
                            } else {
                                k.standard
                                    .get(t)
                                    .map_or(V::Unk, |x| en(t, x, vec![]))
                            }
                        }
                    };
                    if repr(&v) == "_" {
                        vals.clear();
                    } else if (!vals.is_empty()
                        || !k.lits.contains_key(&(new.to_string(), n.clone())))
                        && !vals.iter().any(|x| repr(x) == repr(&v))
                    {
                        vals.push(v);
                    }
                }
                let v = match vals.len() {
                    0 => V::Unk,
                    1 => vals.remove(0),
                    m => {
                        let c = r.pick(m);
                        vals.remove(c)
                    }
                };
                fs.push((n, v));
            }
            let _ = r.invoke(f, Some(en(new, "", fs)), vec![]);
            let i = r.init.take();
            (r.picks, r.over, i)
        }) {
            let l: Vec<V> = l
                .into_iter()
                .filter(|v| matches!(v, V::En(e) if e.ty == event))
                .collect();
            let s = l.iter().map(repr).collect::<Vec<_>>().join(" ");
            if !l.is_empty() && seen0.insert(s) {
                start.push(l);
            }
        }
    }
    if start.is_empty() {
        start.push(vec![en(event, "Initialized", vec![])]);
    }

    // 2. Non-private `&mut self` commands
    let cmds: Vec<(String, Rc<Func>)> = k
        .methods
        .iter()
        .filter(|((t, _), f)| {
            t == entity
                && f.inherent
                && !f.private
                && f.sig
                    .receiver()
                    .is_some_and(|r| r.mutability.is_some() && r.reference.is_some())
        })
        .map(|((_, n), f)| (n.clone(), f.clone()))
        .collect();

    // 3. Which events the code ever inspects
    let (mut names, mut todo, mut matter) = (
        BTreeSet::new(),
        cmds.iter().map(|c| c.1.clone()).collect::<Vec<_>>(),
        BTreeSet::new(),
    );
    while let Some(f) = todo.pop() {
        let mut n = Named {
            event,
            out: BTreeSet::new(),
        };
        n.visit_block(&f.block);
        matter.extend(n.out);
        let mut c = BTreeSet::new();
        ident_calls(f.block.to_token_stream(), &mut c);
        for x in c {
            if names.insert(x.clone()) {
                todo.extend(
                    k.byname
                        .get(&x)
                        .into_iter()
                        .flatten()
                        .filter(|g| g.ty == entity || g.file == f.file)
                        .cloned(),
                );
                todo.extend(k.free.get(&x).into_iter().flatten().cloned());
            }
        }
    }
    if let Some(f) = k
        .methods
        .get(&(entity.to_string(), "try_from_events".to_string()))
    {
        let mut a = Arms {
            event,
            out: BTreeSet::new(),
        };
        a.visit_block(&f.block);
        matter.extend(a.out);
    }

    let squeeze = |l: &[V]| -> Vec<V> {
        let mut o: Vec<V> = vec![];
        // Count how many distinct symbolic instances of each variant appear later
        for (i, v) in l.iter().enumerate() {
            let r = sym_repr(v);
            let vn = val_name(v);
            let later_same = l[i + 1..].iter().any(|x| sym_repr(x) == r);
            let later_var_count = l[i + 1..]
                .iter()
                .filter(|x| val_name(x) == vn)
                .map(sym_repr)
                .collect::<BTreeSet<_>>()
                .len();
            if i == 0 || (!later_same && later_var_count < 2 && matter.contains(&vn)) {
                if i > 0 && r == sym_repr(&l[0]) {
                    continue;
                }
                o.push(v.clone());
            }
        }
        o
    };

    let hydrate = |events: &[V],
                   next_sym: u32,
                   neq: &BTreeSet<(u32, u32)>,
                   witnesses: &BTreeMap<u32, Vec<V>>,
                   sym_fields: &BTreeMap<(u32, String), u32>,
                   over: &mut bool|
     -> BTreeMap<String, V> {
        let Some(f) = k
            .methods
            .get(&(entity.to_string(), "try_from_events".to_string()))
        else {
            return BTreeMap::new();
        };
        let outs = all_paths(300, over, |p| {
            let mut r = run(
                vec![],
                BTreeMap::new(),
                p,
                next_sym,
                neq.clone(),
                witnesses.clone(),
                sym_fields.clone(),
            );
            let x = r.invoke(f, None, vec![list(events.to_vec())]);
            let b = if x.is_ok() {
                Some(std::mem::take(&mut r.build))
            } else {
                None
            };
            (r.picks, r.over, b)
        });
        let mut o: BTreeMap<String, V> = BTreeMap::new();
        let Some(first) = outs.first() else {
            return o;
        };
        for (fidx, (n, t)) in k
            .structs
            .get(entity)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let d = if t.starts_with("Option") {
                none()
            } else {
                V::Unk
            };
            let v = first.get(&n).cloned().unwrap_or(d.clone());
            let same = outs
                .iter()
                .all(|m| repr(m.get(&n).unwrap_or(&d)) == repr(&v));
            let val = if same { v } else { V::Unk };
            // Unknown Vec fields (like `EodProcess.phases`) become witness-tracked OpenLists!
            let val = if matches!(val, V::Unk | V::Sym(_)) && t.starts_with("Vec<") {
                V::OpenList(fidx as u32)
            } else {
                val
            };
            o.insert(n, val);
        }
        o
    };

    // 4. Explore reachable states deterministically
    struct St {
        ev: Vec<V>,
        next_sym: u32,
        neq: BTreeSet<(u32, u32)>,
        witnesses: BTreeMap<u32, Vec<V>>,
        sym_fields: BTreeMap<(u32, String), u32>,
        cmds: BTreeMap<String, Vec<(Vec<String>, usize)>>,
    }

    let mut states: Vec<St> = vec![];
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue = VecDeque::new();
    let mut capped = false;
    let state_key = |ev: &[V],
                     neq: &BTreeSet<(u32, u32)>,
                     wits: &BTreeMap<u32, Vec<V>>,
                     sfs: &BTreeMap<(u32, String), u32>| {
        let ek = ev.iter().map(sym_repr).collect::<Vec<_>>().join(" > ");
        if neq.is_empty() && wits.is_empty() && sfs.is_empty() {
            ek
        } else {
            let wk = wits
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{k}:[{}]",
                        v.iter().map(sym_repr).collect::<Vec<_>>().join(",")
                    )
                })
                .collect::<Vec<_>>()
                .join(";");
            format!("{ek}||{neq:?}||{wk}||{sfs:?}")
        }
    };

    for l in &start {
        let s = squeeze(l);
        let (s, neq0, wits0, sfs0, nsym0) =
            canonicalize_state(s, BTreeSet::new(), BTreeMap::new(), BTreeMap::new());
        let kk = state_key(&s, &neq0, &wits0, &sfs0);
        if !ids.contains_key(&kk) {
            ids.insert(kk, states.len());
            queue.push_back(states.len());
            states.push(St {
                ev: s,
                next_sym: nsym0,
                neq: neq0,
                witnesses: wits0,
                sym_fields: sfs0,
                cmds: BTreeMap::new(),
            });
        }
    }
    let begins: Vec<(usize, Vec<String>)> = start
        .iter()
        .map(|l| {
            let (s, neq0, wits0, sfs0, _) =
                canonicalize_state(squeeze(l), BTreeSet::new(), BTreeMap::new(), BTreeMap::new());
            (
                ids[&state_key(&s, &neq0, &wits0, &sfs0)],
                l.iter().map(val_name).collect(),
            )
        })
        .collect();
    let create_event_order: Vec<String> = begins
        .iter()
        .map(|(_, l)| l)
        .max_by_key(|l| l.len())
        .cloned()
        .unwrap_or_default();

    let mut same: BTreeMap<String, usize> = BTreeMap::new();
    let mut alias: BTreeMap<usize, usize> = BTreeMap::new();
    let mut cmd_events: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut cmd_rejections: BTreeMap<String, BTreeMap<String, DiscoveredRejection>> =
        BTreeMap::new();

    let asks: Vec<Rc<Func>> = k
        .methods
        .iter()
        .filter(|((t, _), f)| {
            t == entity
                && f.inherent
                && f.sig.inputs.len() == 1
                && f.sig
                    .receiver()
                    .is_some_and(|r| r.mutability.is_none() && r.reference.is_some())
                && names.contains(&f.sig.ident.to_string())
        })
        .map(|x| x.1.clone())
        .collect();

    while let Some(i) = queue.pop_front() {
        if *budget.borrow() > step_budget() {
            capped = true;
            break;
        }
        memo.borrow_mut().clear();
        let ev = states[i].ev.clone();
        let st_nsym = states[i].next_sym;
        let st_neq = states[i].neq.clone();
        let st_wits = states[i].witnesses.clone();
        let st_sfs = states[i].sym_fields.clone();
        let fields = hydrate(&ev, st_nsym, &st_neq, &st_wits, &st_sfs, &mut over);
        let mut answers: Vec<String> = asks
            .iter()
            .map(|f| {
                let mut o = false;
                let vs: BTreeSet<String> = all_paths(60, &mut o, |p| {
                    let mut r = run(
                        ev.clone(),
                        fields.clone(),
                        p,
                        st_nsym,
                        st_neq.clone(),
                        st_wits.clone(),
                        st_sfs.clone(),
                    );
                    let x = r
                        .invoke(f, Some(V::Me), vec![])
                        .ok()
                        .map(|v| repr(&v));
                    (r.picks, r.over, x)
                })
                .into_iter()
                .collect();
                format!(
                    "{}={}",
                    f.sig.ident,
                    vs.into_iter().collect::<Vec<_>>().join("|")
                )
            })
            .collect();
        answers.extend(fields.iter().map(|(n, v)| format!("{n}:{}", repr(v))));
        answers.sort();

        type CmdOut = (
            Vec<String>,
            Vec<V>,
            BTreeSet<(u32, u32)>,
            BTreeMap<u32, Vec<V>>,
            BTreeMap<(u32, String), u32>,
            u32,
        );
        let mut done: Vec<(String, Vec<CmdOut>)> = vec![];
        for (n, f) in &cmds {
            let outs = all_paths(1500, &mut over, |p| {
                let mut r = run(
                    ev.clone(),
                    fields.clone(),
                    p,
                    st_nsym,
                    st_neq.clone(),
                    st_wits.clone(),
                    st_sfs.clone(),
                );
                let x = match r.invoke(f, Some(V::Me), vec![]) {
                    Ok(mut v) => {
                        while let V::En(e) = &v {
                            if e.var == "Ok" {
                                let z = e.f.first().map(|x| x.1.clone()).unwrap_or(V::Unk);
                                v = z;
                            } else {
                                break;
                            }
                        }
                        let new_len = r.events.len().saturating_sub(ev.len());
                        Some(match &v {
                            V::En(e) if e.var == "Err" => {
                                let inner = e.f.first().map(|x| &x.1);
                                let rname = inner.map_or("?".into(), val_name);
                                let rloc = inner.and_then(|x| {
                                    if let V::En(ie) = x {
                                        ie.loc.clone()
                                    } else {
                                        None
                                    }
                                });
                                (None, Some((format!("!{rname}"), rloc)))
                            }
                            _ if new_len == 0 => (None, Some(("=".to_string(), None))),
                            _ => {
                                let new_names: Vec<String> =
                                    r.events[ev.len()..].iter().map(val_name).collect();
                                let resolved_evs: Vec<V> =
                                    r.events.iter().map(|x| r.resolve_val(x)).collect();
                                let resolved_wits: BTreeMap<u32, Vec<V>> = r
                                    .witnesses
                                    .iter()
                                    .map(|(&k, vs)| {
                                        (k, vs.iter().map(|x| r.resolve_val(x)).collect())
                                    })
                                    .collect();
                                let resolved_sfs: BTreeMap<(u32, String), u32> = r
                                    .sym_fields
                                    .iter()
                                    .map(|((b, fname), &fid)| {
                                        ((r.find(*b), fname.clone()), r.find(fid))
                                    })
                                    .collect();
                                let sq = squeeze(&resolved_evs);
                                let (cev, cneq, cwits, csfs, cnsym) = canonicalize_state(
                                    sq,
                                    r.neq.clone(),
                                    resolved_wits,
                                    resolved_sfs,
                                );
                                (Some((new_names, cev, cneq, cwits, csfs, cnsym)), None)
                            }
                        })
                    }
                    Err(_) => None,
                };
                (r.picks, r.over, x)
            });
            let mut no = BTreeSet::new();
            let mut did: BTreeSet<String> = BTreeSet::new();
            let mut news: Vec<CmdOut> = vec![];
            let mut obs_outs: BTreeSet<String> = BTreeSet::new();
            for (out_opt, why) in outs {
                if let Some((w, rloc)) = why {
                    if let Some(rej) = w.strip_prefix('!')
                        && rej != "?"
                    {
                        let entry = cmd_rejections
                            .entry(n.clone())
                            .or_default()
                            .entry(rej.to_string())
                            .or_default();
                        if entry.loc.is_none() && rloc.is_some() {
                            entry.loc = rloc;
                        }
                    }
                    no.insert(w);
                    continue;
                }
                if let Some((new_names, cev, cneq, cwits, csfs, cnsym)) = out_opt {
                    obs_outs.insert(new_names.join(" > "));
                    let dedup_k = format!(
                        "{}::{}",
                        new_names.join(" > "),
                        state_key(&cev, &cneq, &cwits, &csfs)
                    );
                    if did.insert(dedup_k) {
                        for ev_n in &new_names {
                            if ev_n != "?" {
                                cmd_events.entry(n.clone()).or_default().insert(ev_n.clone());
                            }
                        }
                        news.push((new_names, cev, cneq, cwits, csfs, cnsym));
                    }
                }
            }
            answers.push(format!(
                "{n} -> {} / {}",
                obs_outs.into_iter().collect::<Vec<_>>().join(" or "),
                no.iter().cloned().collect::<Vec<_>>().join(",")
            ));
            done.push((n.clone(), news));
        }

        let sig = answers.join("\n");
        if let Some(j) = same.get(&sig) {
            alias.insert(i, *j);
            continue;
        }
        same.insert(sig, i);

        for (n, news) in done {
            let mut rec: Vec<(Vec<String>, usize)> = vec![];
            for (ns, cev, cneq, cwits, csfs, cnsym) in news {
                let kk = state_key(&cev, &cneq, &cwits, &csfs);
                let j = *ids.entry(kk).or_insert_with(|| {
                    queue.push_back(states.len());
                    states.push(St {
                        ev: cev,
                        next_sym: cnsym,
                        neq: cneq,
                        witnesses: cwits,
                        sym_fields: csfs,
                        cmds: BTreeMap::new(),
                    });
                    states.len() - 1
                });
                if !rec.contains(&(ns.clone(), j)) {
                    rec.push((ns, j));
                }
            }
            states[i].cmds.insert(n, rec);
        }

        if same.len() > 600 || states.len() > 6000 {
            capped = true;
            break;
        }
    }

    let incomplete = capped || over;

    // Remap aliased states
    let keep: Vec<usize> = (0..states.len())
        .filter(|i| !alias.contains_key(i))
        .collect();
    let place: BTreeMap<usize, usize> = keep.iter().enumerate().map(|(a, b)| (*b, a)).collect();
    let states: Vec<St> = states
        .into_iter()
        .enumerate()
        .filter(|(i, _)| place.contains_key(i))
        .map(|(_, mut s)| {
            for r in s.cmds.values_mut() {
                for x in r.iter_mut() {
                    let resolved = *alias.get(&x.1).unwrap_or(&x.1);
                    if let Some(&new_idx) = place.get(&resolved) {
                        x.1 = new_idx;
                    }
                }
            }
            s
        })
        .collect();

    // 5. Extract exact command-level atomic transitions: `resting_state -> event_or_batch (via cmd)`
    // Left of `->` is strictly a resting (persisted) event; right of `->` is the exact ordered
    // event (or `[E1, E2, ...]` atomic batch) emitted in a single call/transaction.
    let mut edge_vias: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut walk_seen: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut walk_q: VecDeque<(usize, String)> = VecDeque::new();
    let mut roots: Vec<String> = Vec::new();

    for (raw_i, evs) in &begins {
        let resolved = *alias.get(raw_i).unwrap_or(raw_i);
        let Some(&i) = place.get(&resolved) else {
            continue;
        };
        if let Some(first) = evs.first()
            && !roots.contains(first)
        {
            roots.push(first.clone());
        }
        if evs.len() > 1 {
            let from = evs[0].clone();
            let to = format_event_batch(&evs[1..]);
            edge_vias
                .entry((from, to))
                .or_default()
                .insert("create".to_string());
        }
        if let Some(last) = evs.last()
            && walk_seen.insert((i, last.clone()))
        {
            walk_q.push_back((i, last.clone()));
        }
    }

    while let Some((i, last)) = walk_q.pop_front() {
        if let Some(st) = states.get(i) {
            for (cmd_name, outs) in &st.cmds {
                for (evs, j) in outs {
                    if evs.is_empty() {
                        continue;
                    }
                    let to = format_event_batch(evs);
                    edge_vias
                        .entry((last.clone(), to))
                        .or_default()
                        .insert(cmd_name.clone());
                    let next_last = evs.last().unwrap().clone();
                    if walk_seen.insert((*j, next_last.clone())) {
                        walk_q.push_back((*j, next_last));
                    }
                }
            }
        }
    }

    let transitions: Vec<EventTransition> = edge_vias
        .into_iter()
        .map(|((from, to), vias)| EventTransition {
            from,
            to,
            via: vias.into_iter().collect::<Vec<_>>().join(", "),
            condition: None,
        })
        .collect();

    let transitions = sort_topologically(&roots, transitions);

    TransitionAnalysis {
        capped: incomplete,
        transitions,
        create_event_order,
        cmd_events,
        cmd_rejections,
    }
}

fn format_event_batch(evs: &[String]) -> String {
    let mut deduped: Vec<&str> = Vec::with_capacity(evs.len());
    for e in evs {
        if deduped.last().copied() != Some(e.as_str()) {
            deduped.push(e.as_str());
        }
    }
    if deduped.len() == 1 {
        deduped[0].to_string()
    } else {
        format!("[{}]", deduped.join(", "))
    }
}

fn batch_last_event(to: &str) -> &str {
    to.strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .and_then(|s| s.rsplit(',').next())
        .map(str::trim)
        .unwrap_or(to)
}

fn sort_topologically(
    initial_events: &[String],
    mut transitions: Vec<EventTransition>,
) -> Vec<EventTransition> {
    let mut depth: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for init in initial_events {
        if !depth.contains_key(init) {
            depth.insert(init.clone(), 0);
            queue.push_back(init.clone());
        }
    }
    while let Some(cur) = queue.pop_front() {
        let d = depth[&cur];
        for tr in &transitions {
            if tr.from == cur {
                let target = batch_last_event(&tr.to);
                if !depth.contains_key(target) {
                    depth.insert(target.to_string(), d + 1);
                    queue.push_back(target.to_string());
                }
            }
        }
    }
    transitions.sort_by(|a, b| {
        let da = depth.get(&a.from).copied().unwrap_or(usize::MAX);
        let db = depth.get(&b.from).copied().unwrap_or(usize::MAX);
        da.cmp(&db)
            .then_with(|| a.from.cmp(&b.from))
            .then_with(|| a.to.cmp(&b.to))
    });
    transitions
}

fn compact_syn<T: ToTokens>(node: &T) -> String {
    archetype_hooks::ast_util::compact_tokens(node)
}

fn format_cond_expr(cond: &Expr) -> String {
    match cond {
        Expr::Let(el) => format!("{} matches {}", compact_syn(&el.expr), compact_syn(&el.pat)),
        Expr::Binary(b) if matches!(b.op, BinOp::And(_)) => {
            format!("{} && {}", format_cond_expr(&b.left), format_cond_expr(&b.right))
        }
        Expr::Paren(p) => format_cond_expr(&p.expr),
        _ => compact_syn(cond),
    }
}

fn span_contains(node: &impl Spanned, start: usize, end: usize) -> bool {
    let sp = node.span();
    sp.start().line <= start && end <= sp.end().line
}

fn stmt_always_returns(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr(Expr::Return(_), _) => true,
        Stmt::Expr(Expr::Block(b), _) => b.block.stmts.last().is_some_and(stmt_always_returns),
        _ => false,
    }
}

fn extract_guard_condition_at(
    ast: &syn::File,
    target_start: usize,
    target_end: usize,
) -> (Option<String>, Option<String>) {
    struct Finder {
        target_start: usize,
        target_end: usize,
        cur_owner: Option<String>,
        cur_fn: Option<String>,
        conds: Vec<String>,
        found_cond: Option<String>,
        found_fn: Option<String>,
    }

    impl Finder {
        fn record_hit(&mut self) {
            if self.found_fn.is_none() {
                self.found_fn = match (&self.cur_owner, &self.cur_fn) {
                    (Some(o), Some(f)) => Some(format!("{o}::{f}")),
                    (None, Some(f)) => Some(f.clone()),
                    _ => None,
                };
            }
            if self.found_cond.is_none()
                && let Some(c) = self.conds.last()
            {
                self.found_cond = Some(c.clone());
            }
        }

        fn visit_stmts_in_block(&mut self, block: &Block) {
            let saved = self.conds.len();
            for stmt in &block.stmts {
                if span_contains(stmt, self.target_start, self.target_end) {
                    self.visit_stmt(stmt);
                    break;
                }
                // Earlier early-return `if cond { return Ok(...); }` means subsequent code runs when `!(cond)`
                if let Stmt::Expr(Expr::If(i), _) = stmt
                    && i.else_branch.is_none()
                    && i.then_branch.stmts.last().is_some_and(stmt_always_returns)
                {
                    let body_txt = compact_syn(&i.then_branch);
                    if body_txt.contains("Ok(") && !body_txt.contains("Err(") {
                        self.conds.push(format!("!({})", format_cond_expr(&i.cond)));
                    }
                }
            }
            self.conds.truncate(saved);
        }
    }

    impl<'ast> Visit<'ast> for Finder {
        fn visit_item_impl(&mut self, imp: &'ast ItemImpl) {
            if !span_contains(imp, self.target_start, self.target_end) {
                return;
            }
            let prev = self.cur_owner.take();
            if let Type::Path(tp) = &*imp.self_ty
                && let Some(seg) = tp.path.segments.last()
            {
                self.cur_owner = Some(seg.ident.to_string());
            }
            syn::visit::visit_item_impl(self, imp);
            self.cur_owner = prev;
        }

        fn visit_impl_item_fn(&mut self, f: &'ast ImplItemFn) {
            if !span_contains(f, self.target_start, self.target_end) {
                return;
            }
            let prev = self.cur_fn.replace(f.sig.ident.to_string());
            self.visit_stmts_in_block(&f.block);
            self.record_hit();
            self.cur_fn = prev;
        }

        fn visit_item_fn(&mut self, f: &'ast ItemFn) {
            if !span_contains(f, self.target_start, self.target_end) {
                return;
            }
            let prev = self.cur_fn.replace(f.sig.ident.to_string());
            self.visit_stmts_in_block(&f.block);
            self.record_hit();
            self.cur_fn = prev;
        }

        fn visit_block(&mut self, b: &'ast Block) {
            if !span_contains(b, self.target_start, self.target_end) {
                return;
            }
            self.visit_stmts_in_block(b);
        }

        fn visit_local(&mut self, l: &'ast Local) {
            if !span_contains(l, self.target_start, self.target_end) {
                return;
            }
            if let Some(init) = &l.init {
                if let Some((_, diverge)) = &init.diverge
                    && span_contains(diverge, self.target_start, self.target_end)
                {
                    let c = format!(
                        "!({} matches {})",
                        compact_syn(&init.expr),
                        compact_syn(&l.pat)
                    );
                    self.conds.push(c);
                    self.visit_expr(diverge);
                    self.record_hit();
                    self.conds.pop();
                    return;
                }
                self.visit_expr(&init.expr);
            }
        }

        fn visit_expr_if(&mut self, i: &'ast ExprIf) {
            if !span_contains(i, self.target_start, self.target_end) {
                return;
            }
            let cond_str = format_cond_expr(&i.cond);
            if span_contains(&i.then_branch, self.target_start, self.target_end) {
                self.conds.push(cond_str);
                self.visit_stmts_in_block(&i.then_branch);
                self.record_hit();
                self.conds.pop();
            } else if let Some((_, else_expr)) = &i.else_branch
                && span_contains(else_expr, self.target_start, self.target_end)
            {
                self.conds.push(format!("!({cond_str})"));
                self.visit_expr(else_expr);
                self.record_hit();
                self.conds.pop();
            } else {
                self.visit_expr(&i.cond);
            }
        }

        fn visit_expr_match(&mut self, m: &'ast ExprMatch) {
            if !span_contains(m, self.target_start, self.target_end) {
                return;
            }
            let scrut = compact_syn(&m.expr);
            for (idx, arm) in m.arms.iter().enumerate() {
                if span_contains(arm, self.target_start, self.target_end) {
                    let is_wild = matches!(arm.pat, Pat::Wild(_)) && arm.guard.is_none();
                    let c = if is_wild && idx == 1 && m.arms.len() == 2 {
                        let prev = &m.arms[0];
                        let pg = prev
                            .guard
                            .as_ref()
                            .map(|(_, g)| format!(" if {}", compact_syn(g)))
                            .unwrap_or_default();
                        format!("!({scrut} matches {}{pg})", compact_syn(&prev.pat))
                    } else {
                        let g = arm
                            .guard
                            .as_ref()
                            .map(|(_, g)| format!(" if {}", compact_syn(g)))
                            .unwrap_or_default();
                        format!("{scrut} matches {}{g}", compact_syn(&arm.pat))
                    };
                    self.conds.push(c);
                    self.visit_expr(&arm.body);
                    self.record_hit();
                    self.conds.pop();
                    return;
                }
            }
            self.visit_expr(&m.expr);
        }

        fn visit_expr_method_call(&mut self, mc: &'ast ExprMethodCall) {
            if !span_contains(mc, self.target_start, self.target_end) {
                return;
            }
            let m = mc.method.to_string();
            if matches!(m.as_str(), "ok_or" | "ok_or_else" | "map_err")
                && mc
                    .args
                    .iter()
                    .any(|a| span_contains(a, self.target_start, self.target_end))
            {
                let suffix = if m == "map_err" { "fails" } else { "is None" };
                let c = format!("{} {suffix}", compact_syn(&mc.receiver));
                self.conds.push(c);
                self.record_hit();
                self.conds.pop();
                return;
            }
            syn::visit::visit_expr_method_call(self, mc);
        }
    }

    let mut finder = Finder {
        target_start,
        target_end,
        cur_owner: None,
        cur_fn: None,
        conds: Vec::new(),
        found_cond: None,
        found_fn: None,
    };
    finder.visit_file(ast);
    (finder.found_cond, finder.found_fn)
}
