use std::collections::{BTreeMap, BTreeSet, VecDeque};

use archetype_ir::{EmittedEvent, EntityMethodModel, EntityModel, EventTransition};

/// Item #6: Infers the exact reachable event lifecycle via finite-state-machine BFS over
/// `(last_event, tracked_state_vars)` driven by:
/// 1. `apply:` (`TryFromEvents` + event-derived queries like `status()`) + single-event mutations
/// 2. Command refusal guards & expanded emission conditions
/// 3. Sequential same-call emissions (`PaymentAllocated` followed by `Completed` in one call)
/// 4. Unconditional vs per-key idempotency (`idempotency_guard!`, `resets_on`)
pub fn infer_event_order(ent: &EntityModel) -> Vec<EventTransition> {
    // 1. Collect per-event state effects: event -> (field -> value)
    let mut event_effects: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (ev, changes) in &ent.hydration {
        let entry = event_effects.entry(ev.clone()).or_default();
        for ch in changes {
            if ch.op == "=" && is_discrete_state_value(&ch.value) {
                entry.insert(ch.field.clone(), normalize_val(&ch.value));
            }
        }
    }
    // Supplement with single-event command mutations when not already in hydration
    for cmd in ent.commands.values() {
        if cmd.emitted_events.len() == 1 {
            let ev = &cmd.emitted_events[0].variant;
            let entry = event_effects.entry(ev.clone()).or_default();
            for ch in &cmd.mutated_fields {
                if ch.op == "=" && is_discrete_state_value(&ch.value) {
                    entry
                        .entry(ch.field.clone())
                        .or_insert_with(|| normalize_val(&ch.value));
                }
            }
        }
    }

    let known_events: BTreeSet<String> = ent
        .events
        .iter()
        .map(|v| v.name.clone())
        .chain(ent.hydration.keys().cloned())
        .collect();

    // 2. Parse each command (and creation) into executable transitions with preconditions
    let mut actions: Vec<CommandAction> = Vec::new();
    let mut referenced_fields: BTreeSet<String> = BTreeSet::new();

    // Creation events: first event is root; subsequent events are conditional/sequential steps
    let mut root_event: Option<String> = None;
    let mut birth_steps: Vec<(String, Constraints)> = Vec::new();
    if let Some(cr) = &ent.created_by {
        if let Some(first) = cr.initial_events.first() {
            root_event = Some(first.variant.clone());
        }
        for ev in cr.initial_events.iter().skip(1) {
            let mut c = Constraints::default();
            if let Some(cond) = &ev.condition {
                parse_positive_condition(cond, &mut c);
            }
            c.collect_fields(&mut referenced_fields);
            birth_steps.push((ev.variant.clone(), c));
        }
    }
    if root_event.is_none() {
        root_event = ent
            .events
            .iter()
            .find(|v| v.name == "Initialized" || v.name == "Created")
            .map(|v| v.name.clone());
    }
    let Some(root_ev) = root_event else {
        return Vec::new();
    };

    for (cmd_name, cmd) in &ent.commands {
        if cmd.emitted_events.is_empty() {
            continue;
        }
        let mut base_constraints = Constraints::default();
        for g in &cmd.guards {
            parse_guard_constraints(&g.condition, &known_events, &mut base_constraints);
        }

        // Partition emitted events into entry events vs same-call follow-up events:
        // If an unconditional event `E_prev` is emitted earlier in the same command,
        // subsequent events in that command ALWAYS immediately follow `E_prev`!
        let mut last_uncond_idx: Option<usize> = None;
        let mut entry_events: Vec<(usize, &EmittedEvent)> = Vec::new();
        let mut followups_of: BTreeMap<usize, Vec<&EmittedEvent>> = BTreeMap::new();

        for (idx, ev) in cmd.emitted_events.iter().enumerate() {
            if let Some(prev_idx) = last_uncond_idx {
                followups_of.entry(prev_idx).or_default().push(ev);
                if ev.condition.is_none() {
                    last_uncond_idx = Some(idx);
                }
            } else {
                entry_events.push((idx, ev));
                if ev.condition.is_none() {
                    last_uncond_idx = Some(idx);
                }
            }
        }

        for (idx, ev) in entry_events {
            let mut c = base_constraints.clone();
            if let Some(cond) = &ev.condition {
                parse_positive_condition(cond, &mut c);
            }
            c.collect_fields(&mut referenced_fields);

            let at_most_once = is_unconditionally_idempotent(cmd, &ev.variant);
            let resets_on = collect_resets_on(cmd, &known_events);
            let followups: Vec<String> = followups_of
                .get(&idx)
                .map(|v| v.iter().map(|e| e.variant.clone()).collect())
                .unwrap_or_default();

            actions.push(CommandAction {
                cmd_name: cmd_name.clone(),
                entry_event: ev.variant.clone(),
                followups,
                constraints: c,
                at_most_once,
                resets_on,
            });
        }
    }

    // Track ONLY state variables that are both produced by events AND referenced in constraints
    let tracked_fields: Vec<String> = referenced_fields
        .into_iter()
        .filter(|f| event_effects.values().any(|m| m.contains_key(f)))
        .collect();

    // 3. Exact finite-state-machine BFS over (last_event, tracked_state_values)
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct FsmState {
        last_event: String,
        vars: Vec<(String, String)>,
        /// At-most-once events already emitted (cleared on `resets_on`)
        done_once: Vec<String>,
    }

    let apply_ev = |vars: &[(String, String)], ev: &str| -> Vec<(String, String)> {
        let mut map: BTreeMap<String, String> = vars.iter().cloned().collect();
        if let Some(effs) = event_effects.get(ev) {
            for f in &tracked_fields {
                if let Some(v) = effs.get(f) {
                    map.insert(f.clone(), v.clone());
                }
            }
        }
        map.into_iter().collect()
    };

    let init_vars = apply_ev(&[], &root_ev);
    let init_state = FsmState {
        last_event: root_ev.clone(),
        vars: init_vars,
        done_once: Vec::new(),
    };

    // Map (from, to) -> set of `via` command names
    let mut edge_vias: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut visited: BTreeSet<FsmState> = BTreeSet::new();
    let mut queue: VecDeque<FsmState> = VecDeque::new();

    visited.insert(init_state.clone());
    queue.push_back(init_state.clone());

    // Process birth steps from `IntoEvents` starting at `init_state`
    {
        let mut cur = init_state;
        for (bev, bcons) in &birth_steps {
            if bcons.satisfied_by(&cur.vars, &cur.done_once, &cur.last_event) {
                edge_vias
                    .entry((cur.last_event.clone(), bev.clone()))
                    .or_default()
                    .insert("create".to_string());
                let next_vars = apply_ev(&cur.vars, bev);
                let next_state = FsmState {
                    last_event: bev.clone(),
                    vars: next_vars,
                    done_once: Vec::new(),
                };
                if visited.insert(next_state.clone()) {
                    queue.push_back(next_state.clone());
                }
                cur = next_state;
            }
        }
    }

    let max_states = 512usize;
    while let Some(st) = queue.pop_front() {
        for act in &actions {
            if act.at_most_once && st.done_once.contains(&act.entry_event) {
                continue;
            }
            if !act
                .constraints
                .satisfied_by(&st.vars, &st.done_once, &st.last_event)
            {
                continue;
            }
            // Don't emit meaningless self-loops for at-most-once events
            if act.at_most_once && st.last_event == act.entry_event {
                continue;
            }

            edge_vias
                .entry((st.last_event.clone(), act.entry_event.clone()))
                .or_default()
                .insert(act.cmd_name.clone());

            let next_vars = apply_ev(&st.vars, &act.entry_event);
            let mut next_done = st.done_once.clone();
            // Clear any events whose `resets_on` matches `act.entry_event`
            next_done.retain(|ev_name| {
                !actions
                    .iter()
                    .any(|a| a.entry_event == *ev_name && a.resets_on.contains(&act.entry_event))
            });
            if act.at_most_once && !next_done.contains(&act.entry_event) {
                next_done.push(act.entry_event.clone());
                next_done.sort();
            }

            let next_st = FsmState {
                last_event: act.entry_event.clone(),
                vars: next_vars.clone(),
                done_once: next_done.clone(),
            };
            if visited.len() < max_states && visited.insert(next_st.clone()) {
                queue.push_back(next_st);
            }

            // Follow any same-call follow-up events (e.g. PaymentAllocated -> Completed)
            let mut prev_ev = act.entry_event.clone();
            let mut prev_vars = next_vars;
            let mut prev_done = next_done;
            for f_ev in &act.followups {
                edge_vias
                    .entry((prev_ev.clone(), f_ev.clone()))
                    .or_default()
                    .insert(act.cmd_name.clone());
                let f_vars = apply_ev(&prev_vars, f_ev);
                let f_st = FsmState {
                    last_event: f_ev.clone(),
                    vars: f_vars.clone(),
                    done_once: prev_done.clone(),
                };
                if visited.len() < max_states && visited.insert(f_st.clone()) {
                    queue.push_back(f_st);
                }
                prev_ev = f_ev.clone();
                prev_vars = f_vars;
                prev_done = prev_done.clone();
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

    sort_topologically(&[root_ev], transitions)
}

struct CommandAction {
    cmd_name: String,
    entry_event: String,
    followups: Vec<String>,
    constraints: Constraints,
    at_most_once: bool,
    resets_on: BTreeSet<String>,
}

#[derive(Debug, Clone, Default)]
struct Constraints {
    /// field must equal one of these values
    required_eq: Vec<(String, Vec<String>)>,
    /// field must NOT equal any of these values
    forbidden_eq: Vec<(String, Vec<String>)>,
    /// field must be `Some(...)` (not `None`)
    required_some: Vec<String>,
    /// field must be `None` (not `Some(...)`)
    forbidden_some: Vec<String>,
    /// event variant(s) that must have already occurred
    required_events: BTreeSet<String>,
}

impl Constraints {
    fn collect_fields(&self, out: &mut BTreeSet<String>) {
        for (f, _) in &self.required_eq {
            out.insert(f.clone());
        }
        for (f, _) in &self.forbidden_eq {
            out.insert(f.clone());
        }
        for f in &self.required_some {
            out.insert(f.clone());
        }
        for f in &self.forbidden_some {
            out.insert(f.clone());
        }
    }

    fn satisfied_by(
        &self,
        vars: &[(String, String)],
        done_once: &[String],
        last_event: &str,
    ) -> bool {
        let lookup = |field: &str| -> Option<&str> {
            vars.iter()
                .find(|(k, _)| k == field)
                .map(|(_, v)| v.as_str())
        };

        for (field, allowed) in &self.required_eq {
            if let Some(cur) = lookup(field)
                && !allowed.iter().any(|av| values_match(cur, av))
            {
                return false;
            }
        }
        for (field, forbidden) in &self.forbidden_eq {
            if let Some(cur) = lookup(field)
                && forbidden.iter().any(|fv| values_match(cur, fv))
            {
                return false;
            }
        }
        for field in &self.required_some {
            if let Some(cur) = lookup(field)
                && cur == "None"
            {
                return false;
            }
        }
        for field in &self.forbidden_some {
            if let Some(cur) = lookup(field)
                && cur.starts_with("Some")
            {
                return false;
            }
        }
        for req_ev in &self.required_events {
            if last_event != req_ev && !done_once.contains(req_ev) {
                return false;
            }
        }
        true
    }
}

fn is_unconditionally_idempotent(cmd: &EntityMethodModel, variant: &str) -> bool {
    for idem in &cmd.idempotent_if {
        let aa = &idem.already_applied;
        if aa.starts_with("when ") || aa.starts_with("!(") {
            continue;
        }
        // Per-key guarded idempotency (`if *id == payment_id`) allows repeated calls for different keys!
        if aa.contains(" if ") {
            continue;
        }
        if aa.contains(&format!("::{variant}")) || contains_ident(aa, variant) {
            return true;
        }
    }
    false
}

fn collect_resets_on(cmd: &EntityMethodModel, known_events: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for idem in &cmd.idempotent_if {
        if let Some(resets) = &idem.resets_on {
            for ev in extract_event_variants_in_text(resets, known_events) {
                out.insert(ev);
            }
        }
    }
    out
}

fn is_discrete_state_value(val: &str) -> bool {
    let v = val.trim();
    v == "true"
        || v == "false"
        || v == "None"
        || v.starts_with("Some(")
        || v.contains("::")
            && v.rsplit("::")
                .next()
                .and_then(|s| s.chars().next())
                .is_some_and(|c| c.is_ascii_uppercase())
}

fn parse_guard_constraints(cond: &str, known_events: &BTreeSet<String>, out: &mut Constraints) {
    // Strip optional `(via ...)` suffix added by branch rule expansion
    let c = cond.split(" (via ").next().unwrap_or(cond).trim();

    if c.contains("events") && c.starts_with('!') {
        for ev in extract_event_variants_in_text(c, known_events) {
            out.required_events.insert(ev);
        }
    }

    // Compound OR refusal: `A || B` means BOTH `!A` and `!B` are required!
    if c.contains(" || ") {
        for part in c.split(" || ") {
            parse_guard_constraints(part, known_events, out);
        }
        return;
    }

    if let Some((lhs, rhs)) = c.split_once(" != ")
        && let Some(field) = extract_state_field(lhs)
    {
        let val = normalize_val(rhs);
        if !val.is_empty() {
            out.required_eq.push((field, vec![val]));
        }
        return;
    }

    if let Some((lhs, rhs)) = c.split_once(" == ")
        && let Some(field) = extract_state_field(lhs)
    {
        let val = normalize_val(rhs);
        if !val.is_empty() {
            out.forbidden_eq.push((field, vec![val]));
        }
        return;
    }

    if let Some(inner) = strip_matches_macro(c, true)
        && let Some((lhs, pats)) = inner.split_once(',')
        && let Some(field) = extract_state_field(lhs)
    {
        let vals: Vec<String> = pats
            .split('|')
            .map(normalize_val)
            .filter(|v| !v.is_empty())
            .collect();
        if !vals.is_empty() {
            out.required_eq.push((field, vals));
        }
        return;
    }

    if let Some(inner) = strip_matches_macro(c, false)
        && let Some((lhs, pats)) = inner.split_once(',')
        && let Some(field) = extract_state_field(lhs)
    {
        let vals: Vec<String> = pats
            .split('|')
            .map(normalize_val)
            .filter(|v| !v.is_empty())
            .collect();
        if !vals.is_empty() {
            out.forbidden_eq.push((field, vals));
        }
        return;
    }

    if let Some(prefix) = c
        .strip_suffix(".is_none()")
        .or_else(|| c.strip_suffix(" is None"))
        && let Some(field) = extract_state_field(prefix)
    {
        out.required_some.push(field);
        return;
    }
    if c.starts_with("!(let Some(")
        && let Some((_, rhs)) = c.split_once(" = ")
        && let Some(field) = extract_state_field(rhs.trim_end_matches(')'))
    {
        out.required_some.push(field);
        return;
    }

    if let Some(prefix) = c.strip_suffix(".is_some()")
        && let Some(field) = extract_state_field(prefix)
    {
        out.forbidden_some.push(field);
        return;
    }

    if let Some((lhs, pat)) = c.split_once(" matches ")
        && let Some(field) = extract_state_field(lhs)
    {
        let pat_clean = pat.split(" if ").next().unwrap_or(pat).trim();
        if pat_clean == "None" {
            out.required_some.push(field);
        } else if pat_clean.starts_with("Some(") {
            out.forbidden_some.push(field);
        } else if pat_clean != "_" {
            let vals: Vec<String> = pat_clean
                .split('|')
                .map(normalize_val)
                .filter(|v| !v.is_empty() && v != "_")
                .collect();
            if !vals.is_empty() {
                out.forbidden_eq.push((field, vals));
            }
        }
    }
}

fn parse_positive_condition(cond: &str, out: &mut Constraints) {
    for part in cond.split(" && ") {
        let p = part.trim();
        if let Some((lhs, rhs)) = p.split_once(" == ")
            && let Some(field) = extract_state_field(lhs)
        {
            out.required_eq.push((field, vec![normalize_val(rhs)]));
        } else if let Some((lhs, rhs)) = p.split_once(" != ")
            && let Some(field) = extract_state_field(lhs)
        {
            out.forbidden_eq.push((field, vec![normalize_val(rhs)]));
        } else if let Some((lhs, pat)) = p.split_once(" matches ")
            && let Some(field) = extract_state_field(lhs)
        {
            let pat_clean = pat.split(" if ").next().unwrap_or(pat).trim();
            if pat_clean.starts_with("Some(") {
                out.required_some.push(field);
            } else if pat_clean == "None" {
                out.forbidden_some.push(field);
            } else if pat_clean != "_" {
                let vals: Vec<String> = pat_clean
                    .split('|')
                    .map(normalize_val)
                    .filter(|v| !v.is_empty() && v != "_")
                    .collect();
                if !vals.is_empty() {
                    out.required_eq.push((field, vals));
                }
            }
        }
    }
}

fn strip_matches_macro(c: &str, negated: bool) -> Option<&str> {
    let prefixes = if negated {
        ["!matches!(", "!matches !("]
    } else {
        ["matches!(", "matches !("]
    };
    for pref in prefixes {
        if let Some(rest) = c.strip_prefix(pref)
            && let Some(inner) = rest.strip_suffix(')')
        {
            return Some(inner);
        }
    }
    None
}

/// Extracts a state variable name from `self.status`, `self.status()`, or bare `status`
/// (as used inside helper methods like `next_step(&self, status: ObligationStatus, ...)`).
fn extract_state_field(expr: &str) -> Option<String> {
    let s = expr.trim().trim_start_matches('&').trim();
    let rest = s.strip_prefix("self.").unwrap_or(s);
    let rest = rest.strip_suffix("()").unwrap_or(rest);
    if rest.is_empty() {
        return None;
    }
    if rest
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
    {
        return Some(rest.to_string());
    }
    None
}

fn normalize_val(raw: &str) -> String {
    let s = raw.trim().trim_start_matches('&').trim();
    s.split('{')
        .next()
        .unwrap_or(s)
        .split('(')
        .next()
        .unwrap_or(s)
        .trim()
        .to_string()
}

fn values_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let a_tail = a.rsplit("::").next().unwrap_or(a);
    let b_tail = b.rsplit("::").next().unwrap_or(b);
    a_tail == b_tail && a_tail.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn extract_event_variants_in_text(text: &str, known_events: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    for ev in known_events {
        if text.contains(&format!("::{ev}")) || contains_ident(text, ev) {
            found.push(ev.clone());
        }
    }
    found
}

fn contains_ident(haystack: &str, needle: &str) -> bool {
    for (idx, _) in haystack.match_indices(needle) {
        let before_ok = idx == 0
            || !haystack[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let end = idx + needle.len();
        let after_ok = end == haystack.len()
            || !haystack[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if before_ok && after_ok {
            return true;
        }
    }
    false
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
            if tr.from == cur && !depth.contains_key(&tr.to) {
                depth.insert(tr.to.clone(), d + 1);
                queue.push_back(tr.to.clone());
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
