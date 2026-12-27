use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::ledger::{
    AccountStructFact, LedgerMethodPostingFact, LedgerTemplateFact, VelocityLimitFact,
};
use archetype_ir::{
    DomainAtlas, EntityCaller, LedgerAccountSetModel, LedgerTemplateModel, ServiceStepKind,
    SourceMap,
};

#[allow(clippy::too_many_arguments)]
pub fn attach_ledger(
    atlas: &mut DomainAtlas,
    sourcemap: &mut SourceMap,
    crate_deps: &BTreeMap<String, BTreeSet<String>>,
    str_consts: &[(String, String, String)],
    ledger_templates: Vec<(String, LedgerTemplateFact)>,
    account_structs: Vec<(String, AccountStructFact)>,
    velocity_limits: Vec<(String, VelocityLimitFact)>,
    ledger_method_postings: Vec<(String, LedgerMethodPostingFact)>,
) {
    let mut crate_consts: BTreeMap<(String, String), String> = BTreeMap::new();
    for (c, k, v) in str_consts {
        crate_consts.insert((c.clone(), k.clone()), v.clone());
    }

    // 1. Index AccountStructFacts for AccountId<Purpose> enrichment AND emit first-class LedgerAccountSetModel
    let mut acc_by_crate: BTreeMap<(String, String), AccountStructFact> = BTreeMap::new();
    let mut acc_by_short: BTreeMap<String, AccountStructFact> = BTreeMap::new();
    for (cname, asf) in account_structs {
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            sourcemap.record(
                format!("ledger_acc:{cname}::{}", asf.struct_name),
                asf.loc.clone(),
            );
            cm.ledger_accounts.insert(
                asf.struct_name.clone(),
                LedgerAccountSetModel {
                    name: asf.struct_name.clone(),
                    generic_params: asf.generic_params.clone(),
                    fields: asf.field_purposes.clone(),
                    groups: asf.groups.clone(),
                },
            );
        }
        acc_by_crate.insert((cname, asf.struct_name.clone()), asf.clone());
        acc_by_short.entry(asf.struct_name.clone()).or_insert(asf);
    }

    // 2. Build LedgerTemplateModels and index const_name / code_const_name -> (crate, code)
    let mut built_templates: BTreeMap<(String, String), LedgerTemplateModel> = BTreeMap::new();
    let mut const_to_templates: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();

    for (cname, mut tf) in ledger_templates {
        // Resolve crate-level string constant for code & entity_type if needed
        if let Some(cc) = &tf.code_const_name
            && let Some(val) = crate_consts.get(&(cname.clone(), cc.clone()))
        {
            tf.code = val.clone();
        } else if let Some(val) = crate_consts.get(&(cname.clone(), tf.code.clone())) {
            tf.code = val.clone();
        }
        if let Some(et) = &tf.entity_type
            && let Some(val) = crate_consts.get(&(cname.clone(), et.clone()))
        {
            tf.entity_type = Some(val.clone());
        }

        // Enrich TemplateFamily leg account field names with AccountId<Purpose>
        if let Some(acc_struct) = &tf.accounts_struct {
            let asf = acc_by_crate
                .get(&(cname.clone(), acc_struct.clone()))
                .or_else(|| acc_by_short.get(acc_struct));
            if let Some(asf) = asf {
                let mut generic_subst: BTreeMap<&str, &str> = BTreeMap::new();
                for (gp, arg) in asf.generic_params.iter().zip(tf.accounts_type_args.iter()) {
                    generic_subst.insert(gp.as_str(), arg.as_str());
                }
                for entry in &mut tf.entries {
                    if let Some(raw_purpose) = asf.field_purposes.get(&entry.account) {
                        let resolved_purpose = generic_subst
                            .get(raw_purpose.as_str())
                            .copied()
                            .unwrap_or(raw_purpose.as_str());
                        entry.account = format!("{} ({resolved_purpose})", entry.account);
                    }
                }
            }
        }

        let key = (cname.clone(), tf.code.clone());
        sourcemap.record(format!("ledger_tpl:{cname}::{}", tf.code), tf.loc);

        if let Some(cn) = &tf.const_name {
            let v = const_to_templates.entry((cname.clone(), cn.clone())).or_default();
            if !v.contains(&key) {
                v.push(key.clone());
            }
        }
        if let Some(ccn) = &tf.code_const_name {
            let v = const_to_templates.entry((cname.clone(), ccn.clone())).or_default();
            if !v.contains(&key) {
                v.push(key.clone());
            }
        }
        // Also allow matching by exact code string as an uppercase const name
        let v = const_to_templates.entry((cname.clone(), tf.code.clone())).or_default();
        if !v.contains(&key) {
            v.push(key.clone());
        }

        built_templates.insert(
            key,
            LedgerTemplateModel {
                code: tf.code,
                side: tf.side,
                entity_type: tf.entity_type,
                journal: tf.journal,
                effective: tf.effective,
                entries: tf.entries,
                posted_by: Vec::new(),
            },
        );
    }

    // 3. Resolve `*Ledger::method` -> posted templates (with transitive self-helper inlining!)
    let mut posting_facts: BTreeMap<(String, String, String), LedgerMethodPostingFact> =
        BTreeMap::new();
    for (cname, pf) in ledger_method_postings {
        posting_facts.insert(
            (cname, pf.ledger_struct.clone(), pf.method_name.clone()),
            pf,
        );
    }

    let mut method_to_templates: BTreeMap<(String, String, String), BTreeSet<(String, String)>> =
        BTreeMap::new();
    let mut posted_by_map: BTreeMap<(String, String), BTreeSet<EntityCaller>> = BTreeMap::new();

    for (mkey, _) in &posting_facts {
        let mut visited = BTreeSet::new();
        let mut consts = BTreeSet::new();
        collect_ledger_consts(&mkey.0, &mkey.1, &mkey.2, &posting_facts, 0, &mut visited, &mut consts);

        let mut matched_tpls: BTreeSet<(String, String)> = BTreeSet::new();
        for c in consts {
            if let Some(tpls) = const_to_templates.get(&(mkey.0.clone(), c.clone())) {
                for tk in tpls {
                    matched_tpls.insert(tk.clone());
                }
            } else if let Some(deps) = crate_deps.get(&mkey.0) {
                for d in deps {
                    if let Some(tpls) = const_to_templates.get(&(d.clone(), c.clone())) {
                        for tk in tpls {
                            matched_tpls.insert(tk.clone());
                        }
                    }
                }
            }
        }

        if !matched_tpls.is_empty() {
            for tk in &matched_tpls {
                posted_by_map
                    .entry(tk.clone())
                    .or_default()
                    .insert(EntityCaller {
                        caller_crate: mkey.0.clone(),
                        caller_kind: "ledger".to_string(),
                        caller_name: format!("{}::{}", mkey.1, mkey.2),
                        method: mkey.2.clone(),
                    });
            }
            method_to_templates.insert(mkey.clone(), matched_tpls);
        }
    }

    // 4. Propagate Service & Effect `LedgerCall` steps onto `LedgerTemplateModel.posted_by`
    for (cname, cm) in &atlas.crates {
        for (sname, svc) in &cm.services {
            for (mname, m) in svc.operations.iter().chain(svc.queries.iter()) {
                for st in &m.steps {
                    if st.kind == ServiceStepKind::LedgerCall {
                        let lc = st.target_crate.as_deref().unwrap_or(cname.as_str()).to_string();
                        if let Some(tpls) = method_to_templates.get(&(lc, st.target.clone(), st.method.clone())) {
                            for tk in tpls {
                                posted_by_map
                                    .entry(tk.clone())
                                    .or_default()
                                    .insert(EntityCaller {
                                        caller_crate: cname.clone(),
                                        caller_kind: "service".to_string(),
                                        caller_name: format!("{sname}::{mname}"),
                                        method: mname.clone(),
                                    });
                            }
                        }
                    }
                }
            }
        }
        for (ename, eff) in &cm.effects {
            for stage in &eff.stages {
                for st in &stage.steps {
                    if st.kind == ServiceStepKind::LedgerCall {
                        let lc = st.target_crate.as_deref().unwrap_or(cname.as_str()).to_string();
                        if let Some(tpls) = method_to_templates.get(&(lc, st.target.clone(), st.method.clone())) {
                            for tk in tpls {
                                posted_by_map
                                    .entry(tk.clone())
                                    .or_default()
                                    .insert(EntityCaller {
                                        caller_crate: cname.clone(),
                                        caller_kind: "effect".to_string(),
                                        caller_name: ename.clone(),
                                        method: String::new(),
                                    });
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. Attach LedgerTemplates and VelocityLimits onto CrateModels
    for ((cname, code), mut tpl) in built_templates {
        if let Some(callers) = posted_by_map.remove(&(cname.clone(), code.clone())) {
            tpl.posted_by = callers.into_iter().collect();
        }
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            cm.ledger_templates.insert(code, tpl);
        }
    }

    for (cname, vf) in velocity_limits {
        sourcemap.record(format!("velocity:{cname}::{}", vf.model.name), vf.loc);
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            cm.velocity_limits.insert(vf.model.name.clone(), vf.model);
        }
    }
}

fn collect_ledger_consts(
    cname: &str,
    ledger_struct: &str,
    method_name: &str,
    facts: &BTreeMap<(String, String, String), LedgerMethodPostingFact>,
    depth: usize,
    visited: &mut BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    if depth > 4 || !visited.insert(method_name.to_string()) {
        return;
    }
    let Some(f) = facts.get(&(
        cname.to_string(),
        ledger_struct.to_string(),
        method_name.to_string(),
    )) else {
        return;
    };
    for c in &f.referenced_consts {
        out.insert(c.clone());
    }
    for sub in &f.called_self_methods {
        collect_ledger_consts(cname, ledger_struct, sub, facts, depth + 1, visited, out);
    }
}
