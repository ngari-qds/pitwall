//! The compiler catalog built from the local database, with data categories filled in, so the
//! Fast Expression compiler can classify structure (single field, single dataset, cross-dataset).

use pw_fx::{FieldInfo, FieldKind, MemoryCatalog, Scope};
use pw_store::Store;

/// Operators and fields stored locally, with each field's dataset and category. `None` when the
/// catalog has never been synced.
pub fn compiler_catalog(store: &Store) -> pw_store::Result<Option<MemoryCatalog>> {
    load_compiler_catalog(store, true)
}

/// Build a compiler view using only existing catalog entries and saved refusals.
pub fn read_only_compiler_catalog(store: &Store) -> pw_store::Result<Option<MemoryCatalog>> {
    load_compiler_catalog(store, false)
}

fn load_compiler_catalog(store: &Store, learn_refusals: bool) -> pw_store::Result<Option<MemoryCatalog>> {
    let ops = store.operators(true)?;
    let fields = store.all_fields()?;
    if ops.is_empty() && fields.is_empty() {
        return Ok(None);
    }
    let categories = store.dataset_categories()?;
    let mut cat = MemoryCatalog::default();
    for o in &ops {
        let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
        let definition = o.definition.clone().unwrap_or_else(|| format!("{}()", o.name));
        // BRAIN's catalog leaves K out of the signature, but documents the lookback in its
        // description and accepts the second argument in saved, active SuperAlphas.
        let definition = if definition == "self_corr(input)"
            && o.description.as_deref().is_some_and(|text| text.contains("lookback"))
        {
            "self_corr(input, lookback)".into()
        } else {
            definition
        };
        cat.add_named_operator(&o.name, &definition, &scopes, o.category.as_deref());
    }
    for (id, kind, dataset) in fields {
        let category = dataset.as_ref().and_then(|d| categories.get(d).cloned());
        cat.add_field(FieldInfo {
            id,
            kind: FieldKind::from_brain(&kind),
            dataset,
            category,
        });
    }
    // What BRAIN said in this account's own failed simulations, including ones from before.
    if learn_refusals {
        let _ = crate::refusals::learn_from_history(store);
    }
    add_refusals(&mut cat, &store.fx_refusals()?);
    add_params(&mut cat, &store.fx_params()?);
    add_quoting(&mut cat, &store.fx_quoting()?);
    // Operators BRAIN lists that this account does not use, so a hand-written one says why.
    for o in store.operators(false)? {
        if o.available && !o.usable() {
            cat.withheld.insert(o.name.clone(), withheld_reason(&o));
        }
    }
    Ok(Some(cat))
}

/// Why this account does not use an operator, in a sentence.
pub fn withheld_reason(o: &pw_store::catalog::OperatorRow) -> String {
    match o.access.as_str() {
        "denied" => format!(
            "BRAIN refused it here ({})",
            o.access_note
                .as_deref()
                .unwrap_or("not accessible to this account")
        ),
        "off" => "you turned it off".into(),
        "gone" => "BRAIN's operator list for this account does not include it".into(),
        _ => "not usable in this account".into(),
    }
}

/// How BRAIN wants keyword values written in this account.
pub fn add_quoting(cat: &mut MemoryCatalog, quoting: &[pw_store::refusals::FxQuoting]) {
    // A choice BRAIN fixes (`one_side`'s `side`) is written its own way, whatever was learned.
    for q in quoting
        .iter()
        .filter(|q| pw_fx::catalog::fixed_choices(&q.operator, &q.param).is_none())
    {
        if let Some(sig) = cat
            .operators
            .get_mut(&q.operator)
            .and_then(|o| o.signature.as_mut())
        {
            sig.learn_quoting(&q.param, q.quoted);
        }
    }
}

/// Parameters BRAIN said are required, or taken by name only, so the compiler asks for them.
pub fn add_params(cat: &mut MemoryCatalog, params: &[pw_store::refusals::FxParam]) {
    for p in params
        .iter()
        .filter(|p| pw_fx::catalog::fixed_choices(&p.operator, &p.param).is_none())
    {
        let Some(op) = cat.operators.get_mut(&p.operator) else {
            continue;
        };
        if op.signature.is_none() {
            op.signature = pw_fx::catalog::builtin_signature(&op.name)
                .or_else(|| pw_fx::catalog::fallback_signature(&op.name));
        }
        if let Some(sig) = op.signature.as_mut() {
            sig.learn(&p.param, p.by_name);
        }
    }
}

/// Keyword arguments BRAIN refused before, so the compiler refuses them too.
pub fn add_refusals(cat: &mut MemoryCatalog, refusals: &[pw_store::refusals::FxRefusal]) {
    for r in refusals
        .iter()
        .filter(|r| pw_fx::catalog::fixed_choices(&r.operator, &r.keyword).is_none())
    {
        let entry = cat
            .refusals
            .entry(format!("{}.{}", r.operator, r.keyword))
            .or_insert_with(|| pw_fx::Refusal {
                message: String::new(),
                values: Vec::new(),
            });
        entry.message = r.message.clone();
        if !entry.values.contains(&r.value) {
            entry.values.push(r.value.clone());
        }
    }
}

/// The catalog as one scope sees it. In a scope whose fields were never synced, an unrecognised
/// field is left for BRAIN to judge instead of being refused (it may simply not be synced yet); in
/// a synced scope, a field found nowhere is refused before a simulation is spent on it.
pub struct ScopedCatalog<'a> {
    inner: &'a dyn pw_fx::Catalog,
    synced: bool,
    /// Fields whose type in this scope differs from the catalog's (another scope's listing).
    kinds: std::collections::HashMap<String, pw_fx::FieldKind>,
}

impl<'a> ScopedCatalog<'a> {
    pub fn new(
        store: &Store,
        inner: &'a dyn pw_fx::Catalog,
        settings: &pw_brain::Settings,
    ) -> pw_store::Result<Self> {
        let scope = pw_store::catalog::ScopeKey::new(
            &settings.instrument_type,
            &settings.region,
            settings.delay,
            &settings.universe,
        );
        let synced = inner.knows_fields() && store.scope_has_fields(&scope)?;
        let kinds = if synced {
            store
                .scope_kind_differences(&scope)?
                .into_iter()
                .map(|(id, k)| (id, pw_fx::FieldKind::from_brain(&k)))
                .collect()
        } else {
            Default::default()
        };
        Ok(Self { inner, synced, kinds })
    }
}

impl pw_fx::Catalog for ScopedCatalog<'_> {
    fn field(&self, id: &str) -> Option<FieldInfo> {
        let mut f = self.inner.field(id)?;
        if let Some(k) = self.kinds.get(id) {
            f.kind = *k;
        }
        Some(f)
    }
    fn operator(&self, name: &str) -> Option<pw_fx::OperatorInfo> {
        self.inner.operator(name)
    }
    fn knows_fields(&self) -> bool {
        self.synced
    }
    fn knows_operators(&self) -> bool {
        self.inner.knows_operators()
    }
    fn refusal(&self, operator: &str, keyword: &str) -> Option<pw_fx::Refusal> {
        self.inner.refusal(operator, keyword)
    }
    fn operator_names(&self) -> Vec<String> {
        self.inner.operator_names()
    }
    fn withheld(&self, name: &str) -> Option<String> {
        self.inner.withheld(name)
    }
}
