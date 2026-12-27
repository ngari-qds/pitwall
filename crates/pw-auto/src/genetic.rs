//! Genetic engineering of an alpha: the operators it uses replaced by others that fit, one at a
//! time or all at once, so the same data and the same structure carry another mechanism.
//!
//! Each operator call (a *site*) is read for its shape: how many data inputs it takes, whether it
//! has a lookback and a grouping, and its keyword settings. A replacement must take as many data
//! inputs (or, when you allow it, one more, paired with a transformation of the same input), and is
//! written in one of the forms its usage rule gives ([`crate::oprules`]): its keywords as BRAIN
//! wants them, the site's lookback and grouping carried over (or the expression's own window and
//! the usual grouping when the site had none), vector operators only for vector operators. Nothing
//! reads another data field: every partner a form asks for is a transformation of the site's own
//! input. Every offspring is completed with its keyword defaults and checked by the compiler in the
//! alpha's scope by the caller, so an operator the account cannot use, a keyword BRAIN refused, or
//! a wrong type never reaches a simulation.

use std::collections::{BTreeSet, HashMap, HashSet};

use pw_fx::Catalog;
use pw_fx::ast::{Expr, ExprKind, StmtKind};
use serde::{Deserialize, Serialize};

use crate::oprules::Needs;

/// An operator that can take a site's place.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Replacement {
    pub operator: String,
    pub category: Option<String>,
    /// In the same family as the site's operator (time series for time series…).
    pub same_family: bool,
    /// It takes one more input than the site, paired with a transformation of the same input.
    pub more_inputs: bool,
}

/// One operator call in the expression.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    /// Its place among the calls, parents before children, as the expression reads.
    pub index: usize,
    pub operator: String,
    pub category: Option<String>,
    /// How many data inputs it takes.
    pub inputs: usize,
    pub lookback: Option<u32>,
    pub group: Option<String>,
    /// Its keyword settings as written (`rate=2`).
    pub keywords: Vec<String>,
    /// Its shape in words: `1 input · lookback 21`.
    pub shape: String,
    /// The call as written, shortened.
    pub text: String,
    /// The account's operators that can take its place.
    pub replacements: Vec<Replacement>,
}

/// What an expression is made of: the data it reads and its operator calls.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Anatomy {
    /// The data fields it reads, first used first: every variant keeps to these.
    pub fields: Vec<String>,
    pub sites: Vec<Site>,
}

/// How the chosen sites are replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Each chosen site on its own: one replacement per offspring.
    #[default]
    One,
    /// Every chosen site at once in each offspring.
    All,
}

/// A replacement chosen for a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteChoice {
    pub site: usize,
    pub operator: String,
}

/// What to breed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneticSpec {
    /// The sites to replace; empty: every one.
    pub sites: Vec<usize>,
    /// A replacement you chose for a site; the others take any that fits.
    pub choices: Vec<SiteChoice>,
    pub mode: Mode,
    /// Only operators of the same family as the one replaced.
    pub same_family: bool,
    /// Also operators that take one more input, paired with a transformation of the same input.
    pub more_inputs: bool,
    /// The most offspring.
    pub count: usize,
    /// Another seed breeds other offspring.
    pub seed: u64,
    /// Only these operators may come in (the Ladder's chosen set: all, your best, your usual,
    /// unused this quarter); empty: any the account uses.
    pub only: Vec<String>,
    /// Only replace sites whose operator is one of these (by name); empty: every site. Lets the
    /// caller engineer only the operators it names, the rest left as written.
    #[serde(default)]
    pub replace_ops: Vec<String>,
    /// Datafields to carry the structure onto: each is swapped in for a field of the same kind the
    /// alpha reads, one offspring per field (see [`crate::decorrelate::field_swap_variants`]).
    /// Empty: the operators are engineered but the data is left as written.
    #[serde(default)]
    pub swap_fields: Vec<String>,
}

impl Default for GeneticSpec {
    fn default() -> Self {
        Self {
            sites: Vec::new(),
            choices: Vec::new(),
            mode: Mode::One,
            same_family: false,
            more_inputs: false,
            count: 40,
            seed: 1,
            only: Vec::new(),
            replace_ops: Vec::new(),
            swap_fields: Vec::new(),
        }
    }
}

/// One offspring before checking: its text, what changed, and the operators it brought in.
#[derive(Debug, Clone, PartialEq)]
pub struct Offspring {
    pub expression: String,
    pub change: String,
    pub operators: Vec<String>,
}

/// What an argument of a call is.
#[derive(Debug, Clone, PartialEq)]
enum Role {
    Data,
    Lookback(u32),
    Group(String),
    Constant,
    Keyword,
}

fn is_group(id: &str, catalog: &dyn Catalog) -> bool {
    pw_fx::catalog::COMMON_GROUP_FIELDS.contains(&id)
        || catalog
            .field(id)
            .is_some_and(|f| f.kind == pw_fx::FieldKind::Group)
}

/// The role of each argument of a call to `op`, by BRAIN's signature where the catalog has it.
fn roles(op: &str, args: &[pw_fx::ast::Arg], catalog: &dyn Catalog) -> Vec<Role> {
    let info = catalog.operator(op);
    let params: Vec<String> = info
        .as_ref()
        .and_then(|o| o.signature.as_ref())
        .map(|s| s.params.iter().map(|p| p.name.to_ascii_lowercase()).collect())
        .unwrap_or_default();
    let temporal = op.starts_with("ts_")
        || info
            .as_ref()
            .and_then(|o| o.category.as_deref())
            .is_some_and(|c| c.eq_ignore_ascii_case("time series"));
    let mut positional = 0;
    args.iter()
        .map(|a| {
            if a.name.is_some() {
                return Role::Keyword;
            }
            let at = positional;
            positional += 1;
            let param = params.get(at).map(String::as_str).unwrap_or("");
            match &a.value.kind {
                ExprKind::Number { value, .. } => {
                    let lookback = matches!(param, "d" | "lookback" | "days" | "period" | "window")
                        || (param.is_empty() && temporal && at >= 1);
                    if lookback && *value >= 1.0 && value.fract() == 0.0 {
                        Role::Lookback(*value as u32)
                    } else {
                        Role::Constant
                    }
                }
                ExprKind::Str { .. } => Role::Constant,
                ExprKind::Ident(id) if is_group(id, catalog) || matches!(param, "group" | "g") => {
                    Role::Group(id.clone())
                }
                _ => Role::Data,
            }
        })
        .collect()
}

/// A vector operator (it takes a VECTOR field).
fn vector_op(name: &str, catalog: &dyn Catalog) -> bool {
    name.starts_with("vec_")
        || catalog
            .operator(name)
            .and_then(|o| o.category)
            .is_some_and(|c| c.eq_ignore_ascii_case("vector"))
}

fn category(name: &str, catalog: &dyn Catalog) -> Option<String> {
    catalog.operator(name).and_then(|o| o.category)
}

/// The operators the account may use (every rule's operator when the catalog lists none).
fn usable(catalog: &dyn Catalog) -> Vec<String> {
    if catalog.knows_operators() {
        catalog
            .operator_names()
            .into_iter()
            .filter(|n| catalog.withheld(n).is_none())
            .filter(|n| !crate::opref::blacklisted(n))
            .filter(|n| {
                catalog.operator(n).is_some_and(|o| {
                    o.scopes.is_empty() || o.scopes.contains(&pw_fx::catalog::Scope::Regular)
                })
            })
            .collect()
    } else {
        crate::oprules::RULES
            .iter()
            .map(|r| r.name.to_string())
            .filter(|n| !crate::opref::blacklisted(n))
            .collect()
    }
}

/// Operators that never take another's place: they round a signal away, need values only you
/// can give, blow it up, or measure trading rather than the data.
const NOT_REPLACEMENTS: &[&str] = &[
    "round",
    "round_down",
    "floor",
    "ceiling",
    "fraction",
    "replace",
    "exp",
    "inst_tvr",
    "inst_pnl",
    "ts_step",
    "ts_count_nans",
    "ts_delay",
    "ts_backfill",
    "days_from_last_change",
    "last_diff_value",
    "kth_element",
];

/// What each of the account's operators does to a signal (the grammar's roles): only operators
/// with a role replace one another, so a flag, a NaN test or a count never takes a transform's
/// place.
fn vocabulary(catalog: &dyn Catalog) -> crate::grammar::Vocabulary {
    let mut listed = pw_fx::MemoryCatalog::default();
    if catalog.knows_operators() {
        for name in catalog.operator_names() {
            if let Some(o) = catalog.operator(&name) {
                listed.add_operator(o);
            }
        }
    } else {
        for o in crate::opref::reference().values() {
            let scopes: Vec<pw_fx::catalog::Scope> = o
                .scopes
                .iter()
                .filter_map(|s| pw_fx::catalog::Scope::from_brain(s))
                .collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            listed.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
    }
    crate::grammar::Vocabulary::from_catalog(&listed, &[])
}

/// Whether `candidate` may take the place of `site` (by what each does), and whether it is of
/// the same family. A vector reducer only for a vector reducer; an operator that needs positive
/// input (`log`, `sqrt`) only for another; an operator with no role (an arithmetic of two
/// inputs) by another of its catalog category.
fn kin(
    site: &str,
    candidate: &str,
    vocab: &crate::grammar::Vocabulary,
    catalog: &dyn Catalog,
) -> Option<bool> {
    use crate::grammar::Role;
    if NOT_REPLACEMENTS.contains(&candidate) {
        return None;
    }
    let (a, b) = (vocab.role_of(site), vocab.role_of(candidate));
    match (a, b) {
        (Some(Role::Vector), Some(Role::Vector)) => Some(true),
        (Some(Role::Vector), _) | (_, Some(Role::Vector)) => None,
        (_, Some(Role::Compress)) if a != Some(Role::Compress) => None,
        (Some(x), Some(y)) => Some(x == y),
        (None, Some(_)) => Some(false),
        (Some(_), None) => None,
        (None, None) => {
            let (x, y) = (category(site, catalog), category(candidate, catalog));
            (x.is_some() && x == y).then_some(true)
        }
    }
}

/// The data inputs a form takes from the site (`{x}`, and `{y}` when it is there).
fn form_inputs(form: &str) -> usize {
    1 + usize::from(form.contains("{y}"))
}

/// The forms of `op` that can take a site's place: as many data inputs (or one more when
/// allowed), a vector form only for a vector operator, every helper operator in the account.
fn fitting_forms(
    op: &str,
    site: &Site,
    vector: bool,
    more_inputs: bool,
    names: &[String],
) -> Vec<&'static str> {
    let Some(rule) = crate::oprules::rule(op) else {
        return Vec::new();
    };
    rule.forms
        .iter()
        .filter(|(form, needs)| {
            let kind_ok = if vector {
                *needs == Needs::Vector
            } else {
                *needs == Needs::Any
            };
            let n = form_inputs(form);
            let inputs_ok = n == site.inputs.min(2) || (more_inputs && site.inputs == 1 && n == 2);
            kind_ok && inputs_ok && crate::oprules::fits_account(form, names)
        })
        .map(|(form, _)| *form)
        .collect()
}

/// Every call of the expression, parents before children, with its arguments' roles.
struct Call {
    name: String,
    roles: Vec<Role>,
    text: String,
    keywords: Vec<String>,
}

fn calls_of(expression: &str, catalog: &dyn Catalog) -> Option<Vec<Call>> {
    let parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return None;
    }
    let mut out = Vec::new();
    for stmt in &parsed.program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => return None,
        };
        value.walk(&mut |e| {
            if let ExprKind::Call { callee, args } = &e.kind {
                let text = pw_fx::printer::format_expr(e);
                out.push(Call {
                    name: callee.name.clone(),
                    roles: roles(&callee.name, args, catalog),
                    text: if text.chars().count() > 60 {
                        format!("{}…", text.chars().take(59).collect::<String>())
                    } else {
                        text
                    },
                    keywords: args
                        .iter()
                        .filter_map(|a| {
                            a.name
                                .as_ref()
                                .map(|n| format!("{}={}", n.name, pw_fx::printer::format_expr(&a.value)))
                        })
                        .collect(),
                });
            }
        });
    }
    Some(out)
}

/// The data fields an expression reads, first used first: identifiers that are not assigned in
/// it, not a keyword's value, not a grouping, and (when the catalog lists fields) are fields.
pub fn fields_of(expression: &str, catalog: &dyn Catalog) -> Vec<String> {
    fn visit(e: &Expr, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Ident(id) => {
                if !out.contains(id) {
                    out.push(id.clone());
                }
            }
            ExprKind::Call { args, .. } => {
                for a in args.iter().filter(|a| a.name.is_none()) {
                    visit(&a.value, out);
                }
            }
            ExprKind::Unary { expr, .. } => visit(expr, out),
            ExprKind::Binary { lhs, rhs, .. } => {
                visit(lhs, out);
                visit(rhs, out);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                visit(cond, out);
                visit(then, out);
                visit(otherwise, out);
            }
            ExprKind::Member { object, .. } => visit(object, out),
            ExprKind::Number { .. } | ExprKind::Str { .. } | ExprKind::Error => {}
        }
    }
    let parsed = pw_fx::parse(expression);
    let mut assigned: HashSet<String> = HashSet::new();
    let mut ids = Vec::new();
    for stmt in &parsed.program.stmts {
        match &stmt.kind {
            StmtKind::Assign { name, value } => {
                visit(value, &mut ids);
                assigned.insert(name.name.clone());
            }
            StmtKind::Expr(value) => visit(value, &mut ids),
            StmtKind::Error => {}
        }
    }
    ids.into_iter()
        .filter(|id| !assigned.contains(id) && !is_group(id, catalog))
        .filter(|id| !catalog.knows_fields() || catalog.field(id).is_some())
        .filter(|id| !["nan", "inf", "true", "false"].contains(&id.to_ascii_lowercase().as_str()))
        .collect()
}

/// Whether `expression` reads no data field outside `allowed` (a grouping is not data).
pub fn reads_only(expression: &str, allowed: &BTreeSet<String>, catalog: &dyn Catalog) -> bool {
    fields_of(expression, catalog).iter().all(|f| allowed.contains(f))
}

/// The expression's operator calls and the data it reads, with the replacements that fit each.
pub fn anatomy(expression: &str, catalog: &dyn Catalog) -> Anatomy {
    let Some(calls) = calls_of(expression, catalog) else {
        return Anatomy::default();
    };
    let names = usable(catalog);
    let vocab = vocabulary(catalog);
    let sites = calls
        .into_iter()
        .enumerate()
        .map(|(index, c)| {
            let inputs = c.roles.iter().filter(|r| **r == Role::Data).count();
            let lookback = c.roles.iter().find_map(|r| match r {
                Role::Lookback(d) => Some(*d),
                _ => None,
            });
            let group = c.roles.iter().find_map(|r| match r {
                Role::Group(g) => Some(g.clone()),
                _ => None,
            });
            let mut shape = vec![format!("{inputs} input{}", if inputs == 1 { "" } else { "s" })];
            if let Some(d) = lookback {
                shape.push(format!("lookback {d}"));
            }
            if let Some(g) = &group {
                shape.push(format!("group {g}"));
            }
            if !c.keywords.is_empty() {
                shape.push(c.keywords.join(", "));
            }
            let cat = category(&c.name, catalog);
            let mut site = Site {
                index,
                operator: c.name.clone(),
                category: cat.clone(),
                inputs,
                lookback,
                group,
                keywords: c.keywords,
                shape: shape.join(" · "),
                text: c.text,
                replacements: Vec::new(),
            };
            let vector = vector_op(&c.name, catalog);
            if inputs > 0 && inputs <= 2 {
                site.replacements = names
                    .iter()
                    .filter(|n| **n != c.name && vector_op(n, catalog) == vector)
                    .filter_map(|n| {
                        let family = kin(&c.name, n, &vocab, catalog)?;
                        let same = !fitting_forms(n, &site, vector, false, &names).is_empty();
                        let more = !same && !fitting_forms(n, &site, vector, true, &names).is_empty();
                        (same || more).then(|| Replacement {
                            operator: n.clone(),
                            same_family: family,
                            category: category(n, catalog),
                            more_inputs: more,
                        })
                    })
                    .collect();
                site.replacements.sort_by(|a, b| {
                    b.same_family
                        .cmp(&a.same_family)
                        .then(a.more_inputs.cmp(&b.more_inputs))
                        .then(a.operator.cmp(&b.operator))
                });
            }
            site
        })
        .collect();
    Anatomy {
        fields: fields_of(expression, catalog),
        sites,
    }
}

/// A form written for a site: its inputs, the site's lookback and grouping, partners as
/// transformations of the site's own input.
fn written(form: &str, inputs: &[String], lookback: u32, group: &str) -> String {
    let x = crate::oprules::operand(&inputs[0]);
    let y = inputs
        .get(1)
        .map(|y| crate::oprules::operand(y))
        .unwrap_or_else(|| "ts_delta({x}, 1)".into());
    form.replace("{y}", &y)
        .replace("{z}", "ts_mean({x}, {d})")
        .replace("{vol}", "abs(ts_delta({x}, 1))")
        .replace("{size}", "ts_mean({x}, {d})")
        .replace("{x}", &x)
        .replace("{d}", &lookback.to_string())
        .replace("{g}", group)
}

/// What a site becomes in one offspring.
#[derive(Debug, Clone)]
struct Swap {
    operator: String,
    form: &'static str,
}

/// The expression with the swaps applied (sites numbered parents before children), its calls
/// rewritten after their inputs, so nested swaps take the already swapped inputs.
fn apply(
    expression: &str,
    swaps: &HashMap<usize, Swap>,
    catalog: &dyn Catalog,
    window: u32,
    group: &str,
) -> Option<String> {
    fn rebuild(
        e: &mut Expr,
        counter: &mut usize,
        swaps: &HashMap<usize, Swap>,
        catalog: &dyn Catalog,
        window: u32,
        group: &str,
    ) -> Option<()> {
        let here = matches!(e.kind, ExprKind::Call { .. }).then(|| {
            let i = *counter;
            *counter += 1;
            i
        });
        match &mut e.kind {
            ExprKind::Call { args, .. } => {
                for a in args.iter_mut() {
                    rebuild(&mut a.value, counter, swaps, catalog, window, group)?;
                }
            }
            ExprKind::Unary { expr, .. } => rebuild(expr, counter, swaps, catalog, window, group)?,
            ExprKind::Binary { lhs, rhs, .. } => {
                rebuild(lhs, counter, swaps, catalog, window, group)?;
                rebuild(rhs, counter, swaps, catalog, window, group)?;
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                rebuild(cond, counter, swaps, catalog, window, group)?;
                rebuild(then, counter, swaps, catalog, window, group)?;
                rebuild(otherwise, counter, swaps, catalog, window, group)?;
            }
            ExprKind::Member { object, .. } => rebuild(object, counter, swaps, catalog, window, group)?,
            ExprKind::Number { .. } | ExprKind::Str { .. } | ExprKind::Ident(_) | ExprKind::Error => {}
        }
        let (Some(i), ExprKind::Call { callee, args }) = (here, &e.kind) else {
            return Some(());
        };
        let Some(swap) = swaps.get(&i) else {
            return Some(());
        };
        let roles = roles(&callee.name, args, catalog);
        let inputs: Vec<String> = args
            .iter()
            .zip(&roles)
            .filter(|(_, r)| **r == Role::Data)
            .map(|(a, _)| pw_fx::printer::format_expr(&a.value))
            .collect();
        if inputs.is_empty() {
            return None;
        }
        let lookback = roles
            .iter()
            .find_map(|r| match r {
                Role::Lookback(d) => Some(*d),
                _ => None,
            })
            .unwrap_or(window);
        let grouping = roles
            .iter()
            .find_map(|r| match r {
                Role::Group(g) => Some(g.clone()),
                _ => None,
            })
            .unwrap_or_else(|| group.to_string());
        let text = written(swap.form, &inputs, lookback, &grouping);
        let parsed = pw_fx::parse(&text);
        if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
            return None;
        }
        *e = parsed.program.result()?.clone();
        Some(())
    }
    let mut parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return None;
    }
    let mut counter = 0;
    let mut parts = Vec::new();
    for stmt in &mut parsed.program.stmts {
        match &mut stmt.kind {
            StmtKind::Assign { name, value } => {
                rebuild(value, &mut counter, swaps, catalog, window, group)?;
                parts.push(format!("{} = {}", name.name, pw_fx::printer::format_expr(value)));
            }
            StmtKind::Expr(value) => {
                rebuild(value, &mut counter, swaps, catalog, window, group)?;
                parts.push(pw_fx::printer::format_expr(value));
            }
            StmtKind::Error => return None,
        }
    }
    Some(parts.join("; "))
}

/// `expression` with every use of the field `from` read as `to` (whole identifiers only).
pub fn swap_field(expression: &str, from: &str, to: &str) -> String {
    let parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return expression.to_string();
    }
    let mut spans = Vec::new();
    for stmt in &parsed.program.stmts {
        let expr = match &stmt.kind {
            StmtKind::Assign { name, .. } if name.name == to => return expression.to_string(),
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        expr.walk(&mut |node| {
            if matches!(&node.kind, ExprKind::Ident(id) if id == from) {
                spans.push(node.span);
            }
        });
    }
    let mut out = expression.to_string();
    spans.sort_by_key(|span| std::cmp::Reverse(span.start));
    for span in spans {
        out.replace_range(span.start..span.end, to);
    }
    out
}

/// `expression` with every lookback (by BRAIN's signatures) passed through `map`; the changes as
/// `(from, to)`. `None` when it does not parse.
pub fn retune(
    expression: &str,
    catalog: &dyn Catalog,
    map: &dyn Fn(u32) -> u32,
) -> Option<(String, Vec<(u32, u32)>)> {
    fn visit(e: &mut Expr, catalog: &dyn Catalog, map: &dyn Fn(u32) -> u32, changed: &mut Vec<(u32, u32)>) {
        match &mut e.kind {
            ExprKind::Call { callee, args } => {
                let r = roles(&callee.name, args, catalog);
                for (a, role) in args.iter_mut().zip(r) {
                    if let Role::Lookback(d) = role {
                        let to = map(d);
                        if to != d {
                            a.value.kind = ExprKind::Number {
                                value: f64::from(to),
                                raw: to.to_string(),
                            };
                            changed.push((d, to));
                        }
                    } else {
                        visit(&mut a.value, catalog, map, changed);
                    }
                }
            }
            ExprKind::Unary { expr, .. } => visit(expr, catalog, map, changed),
            ExprKind::Binary { lhs, rhs, .. } => {
                visit(lhs, catalog, map, changed);
                visit(rhs, catalog, map, changed);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                visit(cond, catalog, map, changed);
                visit(then, catalog, map, changed);
                visit(otherwise, catalog, map, changed);
            }
            ExprKind::Member { object, .. } => visit(object, catalog, map, changed),
            ExprKind::Number { .. } | ExprKind::Str { .. } | ExprKind::Ident(_) | ExprKind::Error => {}
        }
    }
    let mut parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return None;
    }
    let mut changed = Vec::new();
    let mut parts = Vec::new();
    for stmt in &mut parsed.program.stmts {
        match &mut stmt.kind {
            StmtKind::Assign { name, value } => {
                visit(value, catalog, map, &mut changed);
                parts.push(format!("{} = {}", name.name, pw_fx::printer::format_expr(value)));
            }
            StmtKind::Expr(value) => {
                visit(value, catalog, map, &mut changed);
                parts.push(pw_fx::printer::format_expr(value));
            }
            StmtKind::Error => return None,
        }
    }
    Some((parts.join("; "), changed))
}

/// How much a replacement suits the goal: what cuts turnover for a turnover goal, what cuts a
/// drawdown for a drawdown goal, another family for a correlation goal.
fn weight(op: &str, r: &Replacement, goal: crate::decorrelate::Goal) -> f64 {
    use crate::decorrelate::{DRAWDOWN_CUTTERS, Goal, TURNOVER_CUTTERS};
    match goal {
        Goal::Turnover => {
            if TURNOVER_CUTTERS.iter().any(|(n, _)| *n == op) {
                4.0
            } else {
                1.0
            }
        }
        Goal::Drawdown => {
            if DRAWDOWN_CUTTERS.iter().any(|(n, _)| *n == op) {
                4.0
            } else {
                1.0
            }
        }
        // Both kinds help: another family changes more, the same family keeps the idea closer.
        Goal::Correlation => {
            let _ = r;
            1.0
        }
    }
}

/// Offspring of `expression` as `spec` asks, before checking: each chosen site (or every one)
/// replaced by an operator that fits, in one of its rule's forms. The caller completes keywords,
/// checks each in the scope, keeps only those that read the original's data, and drops repeats.
pub fn breed(
    expression: &str,
    catalog: &dyn Catalog,
    spec: &GeneticSpec,
    goal: crate::decorrelate::Goal,
) -> Vec<Offspring> {
    let anatomy = anatomy(expression, catalog);
    let names = usable(catalog);
    let window = crate::crew::window_literals(expression)
        .first()
        .copied()
        .unwrap_or(21);
    let group = ["subindustry", "industry", "sector"]
        .into_iter()
        .find(|g| !catalog.knows_fields() || catalog.field(g).is_some())
        .unwrap_or("subindustry");
    let chosen: Vec<&Site> = anatomy
        .sites
        .iter()
        .filter(|s| spec.sites.is_empty() || spec.sites.contains(&s.index))
        .filter(|s| {
            spec.replace_ops.is_empty()
                || spec
                    .replace_ops
                    .iter()
                    .any(|o| o.eq_ignore_ascii_case(&s.operator))
        })
        .filter(|s| !s.replacements.is_empty())
        .collect();
    let mut rng = crate::rng::Rng::new(spec.seed.max(1) ^ 0x9e37_79b9_7f4a_7c15);
    // Every (operator, form) that may take each chosen site's place, best for the goal first.
    let options: HashMap<usize, Vec<(Swap, f64)>> = chosen
        .iter()
        .map(|site| {
            let pick = spec
                .choices
                .iter()
                .find(|c| c.site == site.index)
                .map(|c| c.operator.clone());
            let vector = vector_op(&site.operator, catalog);
            let mut v: Vec<(Swap, f64)> = Vec::new();
            for r in &site.replacements {
                if pick.as_ref().is_some_and(|p| *p != r.operator) {
                    continue;
                }
                if !spec.only.is_empty() && !spec.only.contains(&r.operator) {
                    continue;
                }
                if pick.is_none() && spec.same_family && !r.same_family {
                    continue;
                }
                if r.more_inputs && !spec.more_inputs && pick.is_none() {
                    continue;
                }
                for form in fitting_forms(
                    &r.operator,
                    site,
                    vector,
                    spec.more_inputs || r.more_inputs,
                    &names,
                ) {
                    v.push((
                        Swap {
                            operator: r.operator.clone(),
                            form,
                        },
                        weight(&r.operator, r, goal) * (0.5 + rng.uniform()),
                    ));
                }
            }
            v.sort_by(|a, b| b.1.total_cmp(&a.1));
            (site.index, v)
        })
        .collect();
    let describe = |swaps: &[(usize, &Swap)]| -> String {
        swaps
            .iter()
            .map(|(i, s)| {
                let from = &anatomy.sites[*i].operator;
                format!("{from} → {}", s.operator)
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    let mut out: Vec<Offspring> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let count = spec.count.clamp(1, 200);
    let mut keep = |swaps: Vec<(usize, &Swap)>, out: &mut Vec<Offspring>| {
        let map: HashMap<usize, Swap> = swaps.iter().map(|(i, s)| (*i, (*s).clone())).collect();
        if let Some(e) = apply(expression, &map, catalog, window, group)
            && e != expression
            && seen.insert(e.clone())
        {
            out.push(Offspring {
                expression: e,
                change: describe(&swaps),
                operators: swaps.iter().map(|(_, s)| s.operator.clone()).collect(),
            });
        }
    };
    match spec.mode {
        Mode::One => {
            // Round-robin over the sites, so each one is represented within the count.
            let mut at = 0;
            loop {
                let mut any = false;
                for site in &chosen {
                    let Some(v) = options.get(&site.index) else {
                        continue;
                    };
                    if let Some((s, _)) = v.get(at) {
                        any = true;
                        if out.len() < count {
                            keep(vec![(site.index, s)], &mut out);
                        }
                    }
                }
                at += 1;
                if !any || out.len() >= count {
                    break;
                }
            }
        }
        Mode::All => {
            let usable_sites: Vec<&Site> = chosen
                .iter()
                .copied()
                .filter(|s| options.get(&s.index).is_some_and(|v| !v.is_empty()))
                .collect();
            if usable_sites.is_empty() {
                return out;
            }
            for _ in 0..count * 6 {
                if out.len() >= count {
                    break;
                }
                let swaps: Vec<(usize, &Swap)> = usable_sites
                    .iter()
                    .map(|site| {
                        let v = &options[&site.index];
                        // Weighted by suitability: the best are drawn most, the rest still drawn.
                        let total: f64 = v.iter().map(|(_, w)| w).sum();
                        let mut t = rng.uniform() * total;
                        let mut pick = &v[0].0;
                        for (s, w) in v {
                            if t < *w {
                                pick = s;
                                break;
                            }
                            t -= w;
                        }
                        (site.index, pick)
                    })
                    .collect();
                keep(swaps, &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> pw_fx::MemoryCatalog {
        use pw_fx::catalog::Scope;
        let mut c = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            c.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        for (id, kind) in [
            ("fnd90_sales", pw_fx::FieldKind::Matrix),
            ("returns", pw_fx::FieldKind::Matrix),
            ("volume", pw_fx::FieldKind::Matrix),
            ("nws_vec", pw_fx::FieldKind::Vector),
        ] {
            c.add_field(pw_fx::FieldInfo {
                id: id.into(),
                kind,
                dataset: Some("d".into()),
                category: Some("c".into()),
            });
        }
        c
    }

    /// The sites read as BRAIN's signatures say: inputs, lookback, grouping, keywords; the data is
    /// the expression's own fields only.
    #[test]
    fn an_expression_is_read_site_by_site() {
        let c = account();
        let a = anatomy(
            "group_rank(ts_mean(fnd90_sales, 21), subindustry) * rank(fnd90_sales, rate=0)",
            &c,
        );
        assert_eq!(a.fields, ["fnd90_sales"]);
        let ops: Vec<&str> = a.sites.iter().map(|s| s.operator.as_str()).collect();
        assert_eq!(ops, ["group_rank", "ts_mean", "rank"], "parents before children");
        assert_eq!(a.sites[0].group.as_deref(), Some("subindustry"));
        assert_eq!(a.sites[0].inputs, 1);
        assert_eq!(a.sites[1].lookback, Some(21));
        assert_eq!(a.sites[2].keywords, ["rate=0"]);
        let ts: Vec<&str> = a.sites[1]
            .replacements
            .iter()
            .map(|r| r.operator.as_str())
            .collect();
        assert!(ts.contains(&"ts_median"), "{ts:?}");
        // ts_decay_linear is blacklisted from alpha creation, so it is never offered as a replacement.
        assert!(
            !ts.contains(&"ts_decay_linear"),
            "blacklisted replacement: {ts:?}"
        );
        assert!(
            ts.iter().all(|o| !o.starts_with("vec_")),
            "no vector operator for matrix data"
        );
        assert!(a.sites[1].replacements.first().is_some_and(|r| r.same_family));
        let v = anatomy("rank(vec_avg(nws_vec))", &c);
        assert!(
            v.sites[1]
                .replacements
                .iter()
                .all(|r| r.operator.starts_with("vec_")),
            "a vector operator only for a vector operator"
        );
    }

    /// One at a time: each site replaced on its own, the lookback and grouping carried over,
    /// keywords as the rule writes them, every offspring compiling and reading only the original's
    /// data. All at once: every site replaced in each offspring.
    #[test]
    fn offspring_keep_the_data_shape_and_keyword_rules() {
        use crate::decorrelate::Goal;
        let c = account();
        let original = "group_rank(ts_mean(fnd90_sales, 21), subindustry)";
        let allowed: BTreeSet<String> = ["fnd90_sales".to_string()].into();
        let one = breed(
            original,
            &c,
            &GeneticSpec {
                count: 60,
                ..GeneticSpec::default()
            },
            Goal::Correlation,
        );
        assert!(one.len() >= 20, "{}", one.len());
        assert!(one.iter().any(|o| o.change.starts_with("group_rank → ")));
        assert!(one.iter().any(|o| o.change.starts_with("ts_mean → ")));
        assert!(one.iter().all(|o| !o.change.contains(';')), "one site each");
        // A time-series replacement takes the site's lookback.
        let ts: Vec<&Offspring> = one
            .iter()
            .filter(|o| o.change.starts_with("ts_mean → ts_"))
            .collect();
        assert!(!ts.is_empty());
        assert!(
            ts.iter().all(|o| o.expression.contains(", 21")),
            "the lookback carried over: {:?}",
            ts.iter().map(|o| &o.expression).collect::<Vec<_>>()
        );
        // Never a flag, a NaN test or a count in a transform's place.
        assert!(
            one.iter().all(|o| ![
                "is_nan",
                "is_not_finite",
                "inst_pnl",
                "group_count",
                "keep",
                "round"
            ]
            .contains(&o.operators[0].as_str())),
            "{:?}",
            one.iter().map(|o| &o.change).collect::<Vec<_>>()
        );
        for o in &one {
            let e = pw_fx::complete_keywords(&o.expression, &c).unwrap_or(o.expression.clone());
            let r = pw_fx::check(&e, &c, &pw_fx::CheckOptions::default());
            assert!(r.is_simulatable(), "{e}: {:?}", r.diagnostics);
            assert!(reads_only(&e, &allowed, &c), "{e} reads other data");
            assert!(!e.contains("returns") && !e.contains("volume"), "{e}");
        }
        // Chosen: the time-series operator becomes ts_zscore; every site at once. (ts_decay_linear
        // is blacklisted from alpha creation, so it is never offered as a replacement or choice.)
        let all = breed(
            original,
            &c,
            &GeneticSpec {
                mode: Mode::All,
                choices: vec![SiteChoice {
                    site: 1,
                    operator: "ts_zscore".into(),
                }],
                count: 10,
                ..GeneticSpec::default()
            },
            Goal::Turnover,
        );
        assert!(!all.is_empty());
        for o in &all {
            assert!(
                o.expression.contains("ts_zscore(fnd90_sales, 21"),
                "{}",
                o.expression
            );
            assert!(!o.expression.starts_with("group_rank("), "{}", o.expression);
            assert_eq!(o.operators.len(), 2);
        }
        // Same family only: a group operator for a group operator.
        let fam = breed(
            original,
            &c,
            &GeneticSpec {
                sites: vec![0],
                same_family: true,
                count: 30,
                ..GeneticSpec::default()
            },
            Goal::Correlation,
        );
        assert!(!fam.is_empty());
        assert!(
            fam.iter().all(|o| o.operators[0].starts_with("group_")),
            "{fam:?}"
        );
        // A program: an assignment's operators are sites too.
        let p = breed(
            "a = ts_delta(fnd90_sales, 5); rank(a)",
            &c,
            &GeneticSpec::default(),
            Goal::Correlation,
        );
        assert!(
            p.iter()
                .any(|o| o.expression.starts_with("a = ") && !o.expression.contains("ts_delta"))
        );
    }

    /// `replace_ops` engineers only the operators it names; the rest of the expression is left as
    /// written (the Ladder's "which operators to engineer", like the Decorrelate bench).
    #[test]
    fn replace_ops_targets_only_the_named_operators() {
        use crate::decorrelate::Goal;
        let c = account();
        let original = "group_rank(ts_mean(fnd90_sales, 21), subindustry)";
        let only_mean = breed(
            original,
            &c,
            &GeneticSpec {
                count: 60,
                replace_ops: vec!["ts_mean".into()],
                ..GeneticSpec::default()
            },
            Goal::Correlation,
        );
        assert!(!only_mean.is_empty());
        assert!(
            only_mean.iter().all(|o| o.change.starts_with("ts_mean → ")),
            "only ts_mean is engineered: {:?}",
            only_mean.iter().map(|o| &o.change).collect::<Vec<_>>()
        );
        assert!(
            only_mean.iter().all(|o| o.expression.starts_with("group_rank(")),
            "group_rank stays as written: {:?}",
            only_mean.iter().map(|o| &o.expression).collect::<Vec<_>>()
        );
    }
}
