use serde::Deserialize;
use serde_yaml_ng::Value;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Entry {
    pub value: String,
    pub source: String,
    pub rank: u32,
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub value: Option<String>,
    pub source: String,
    pub chain: Vec<(String, String, bool)>,
}

pub struct EnvMap {
    values: HashMap<String, Entry>,
    all_defs: HashMap<String, Vec<(String, String, u32)>>,
    pub active_profiles: Vec<String>,
}

fn strip_quotes(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

pub fn flatten_value(prefix: &str, val: &Value, out: &mut Vec<(String, String)>) {
    match val {
        Value::Mapping(map) => {
            for (k, v) in map {
                let key_str = match k {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                let full = if prefix.is_empty() { key_str } else { format!("{prefix}.{key_str}") };
                flatten_value(&full, v, out);
            }
        }
        Value::Sequence(seq) => {
            for (i, v) in seq.iter().enumerate() {
                let full = if prefix.is_empty() { format!("[{i}]") } else { format!("{prefix}[{i}]") };
                flatten_value(&full, v, out);
            }
        }
        Value::Null => out.push((prefix.to_string(), String::new())),
        Value::Bool(b) => out.push((prefix.to_string(), b.to_string())),
        Value::Number(n) => out.push((prefix.to_string(), n.to_string())),
        Value::Tagged(tagged) => flatten_value(prefix, &tagged.value, out),
        Value::String(s) => out.push((prefix.to_string(), s.clone())),
    }
}

fn segments(key: &str) -> Vec<String> {
    let mut segs = Vec::new();
    let mut cur = String::new();
    for c in key.chars() {
        match c {
            '.' => {
                if !cur.is_empty() {
                    segs.push(std::mem::take(&mut cur));
                }
            }
            '[' => {
                if !cur.is_empty() {
                    segs.push(std::mem::take(&mut cur));
                }
                cur.push('[');
            }
            ']' => {
                cur.push(']');
                segs.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        segs.push(cur);
    }
    segs
}

fn normalize_name(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

pub fn relaxed_match(want: &str, candidate: &str) -> bool {
    let w: Vec<String> = segments(want).into_iter().map(|s| normalize_name(&s)).collect();
    let c: Vec<String> = segments(candidate).into_iter().map(|s| normalize_name(&s)).collect();
    if w == c {
        return true;
    }
    let w_all: Vec<String> = want.split('.').map(normalize_name).collect();
    let c_all: Vec<String> = candidate.split(['.', '-', '_']).map(normalize_name).collect();
    w_all == c_all
}

pub fn parse_properties(text: &str) -> Vec<(String, String)> {
    let mut logical = Vec::new();
    let mut cur = String::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        cur.push_str(line);
        let slashes = cur.chars().rev().take_while(|c| *c == '\\').count();
        if slashes % 2 == 1 {
            cur.pop();
            continue;
        }
        logical.push(std::mem::take(&mut cur));
    }
    if !cur.trim().is_empty() {
        logical.push(cur);
    }
    let mut out = Vec::new();
    for l in logical {
        let l = l.trim();
        if let Some(eq) = l.find('=') {
            out.push((l[..eq].trim().to_string(), strip_quotes(l[eq + 1..].trim())));
        } else if let Some(colon) = l.find(':') {
            out.push((l[..colon].trim().to_string(), strip_quotes(l[colon + 1..].trim())));
        } else {
            out.push((l.to_string(), String::new()));
        }
    }
    out
}

fn lookup_path<'a>(mut cur: &'a Value, path: &[&str]) -> Option<&'a Value> {
    for part in path {
        match cur {
            Value::Mapping(m) => cur = m.get(Value::String(part.to_string()))?,
            _ => return None,
        }
    }
    Some(cur)
}

fn doc_on_profile(doc: &Value) -> Vec<String> {
    match lookup_path(doc, &["spring", "config", "activate", "on-profile"]) {
        Some(Value::String(s)) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        Some(Value::Sequence(seq)) => seq.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
        _ => Vec::new(),
    }
}

pub struct PropsDoc {
    pub pairs: Vec<(String, String)>,
    pub on_profile: Vec<String>,
}

pub fn parse_spring_yaml(text: &str) -> Vec<PropsDoc> {
    let mut docs = Vec::new();
    for doc in serde_yaml_ng::Deserializer::from_str(text) {
        let value = match Value::deserialize(doc) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let mut pairs = Vec::new();
        flatten_value("", &value, &mut pairs);
        let on_profile = doc_on_profile(&value);
        docs.push(PropsDoc { pairs, on_profile });
    }
    docs
}

pub fn env_var_candidates(key: &str) -> Vec<String> {
    vec![key.replace(['.', '-'], "_").to_uppercase()]
}

fn parse_dotenv(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw in text.lines() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let l = l.strip_prefix("export ").unwrap_or(l);
        if let Some(eq) = l.find('=') {
            map.insert(l[..eq].trim().to_string(), strip_quotes(l[eq + 1..].trim()));
        }
    }
    map
}

pub fn run_config_envs(project_root: &str, project: &dyn Fn(&str) -> Option<String>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(xml) = project(&format!("{project_root}/.idea/workspace.xml")) {
        let mut rest = xml.as_str();
        while let Some(start) = rest.find("<env ") {
            let tail = &rest[start + 5..];
            let tag_end = tail.find('>').unwrap_or(tail.len());
            let tag = &tail[..tag_end];
            if let Some(ni) = tag.find("name=\"") {
                let after = &tag[ni + 6..];
                if let Some(ne) = after.find('"') {
                    let name = &after[..ne];
                    if let Some(vi) = after.find("value=\"") {
                        let vt = &after[vi + 7..];
                        if let Some(ve) = vt.find('"') {
                            map.insert(name.to_string(), vt[..ve].to_string());
                        }
                    }
                }
            }
            rest = &tail[tag_end.min(tail.len())..];
        }
        let mut vrest = xml.as_str();
        while let Some(i) = vrest.find("-D") {
            let tail = &vrest[i + 2..];
            let tok: String = tail.chars().take_while(|c| !c.is_whitespace() && *c != '"' && *c != '\'').collect();
            if let Some(eq) = tok.find('=') {
                let k = tok[..eq].to_string();
                let v = tok[eq + 1..].to_string();
                if !k.is_empty() {
                    map.entry(format!("__prop__{k}")).or_insert(v);
                }
            }
            let step = (i + 2 + tok.len()).min(vrest.len());
            vrest = &vrest[step..];
        }
    }
    map
}

pub fn fname_label(path: &str) -> String {
    path.rsplit_once('/').map(|(_, f)| f.to_string()).unwrap_or_else(|| path.to_string())
}

fn classify_file(name: &str) -> Option<(String, Option<String>, String)> {
    for base in ["application", "bootstrap"] {
        for ext in ["yml", "yaml", "properties"] {
            if name == format!("{base}.{ext}") {
                return Some((base.to_string(), None, ext.to_string()));
            }
            let prefix = format!("{base}-");
            let suffix = format!(".{ext}");
            if let Some(rest) = name.strip_prefix(&prefix).and_then(|s| s.strip_suffix(&suffix)) {
                if !rest.is_empty() {
                    return Some((base.to_string(), Some(rest.to_string()), ext.to_string()));
                }
            }
        }
    }
    None
}

fn parse_pairs(text: &str, ext: &str) -> Vec<PropsDoc> {
    if ext == "properties" {
        vec![PropsDoc { pairs: parse_properties(text), on_profile: Vec::new() }]
    } else {
        parse_spring_yaml(text)
    }
}

impl EnvMap {
    pub fn build(
        project_root: &str,
        config_paths: &[String],
        doc_path: &str,
        doc_text: &str,
        project: &dyn Fn(&str) -> Option<String>,
        profile_override: Option<&str>,
    ) -> Self {
        let read_cached = |path: &str| -> Option<String> {
            if path == doc_path { Some(doc_text.to_string()) } else { project(path) }
        };

        let mut files: Vec<(String, Option<String>, String, String)> = Vec::new();
        for p in config_paths {
            if let Some((_, prof, ext)) = classify_file(&fname_label(p)) {
                if let Some(text) = read_cached(p) {
                    files.push((p.clone(), prof, ext, text));
                }
            }
        }

        let run_env = run_config_envs(project_root, project);
        let dotenv = project(&format!("{project_root}/.env")).map(|t| parse_dotenv(&t)).unwrap_or_default();

        let mut base_profiles: Vec<String> = Vec::new();
        for (_, prof, ext, text) in &files {
            if prof.is_none() {
                for d in parse_pairs(text, ext) {
                    for (k, v) in &d.pairs {
                        if k == "spring.profiles.active" {
                            for p in v.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                                if !base_profiles.iter().any(|x| x == p) {
                                    base_profiles.push(p.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut active_profiles: Vec<String> = if let Some(po) = profile_override.filter(|s| !s.trim().is_empty()) {
            po.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
        } else if let Some(po) = run_env.get("__prop__spring.profiles.active") {
            po.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
        } else {
            base_profiles
        };
        for cand in ["SPRING_PROFILES_ACTIVE"] {
            if let Some(v) = dotenv.get(cand) {
                active_profiles = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            }
        }

        let mut ranked: Vec<(String, String, String, u32)> = Vec::new();
        for (path, prof_opt, ext, text) in &files {
            let name = fname_label(path);
            let props_bonus = if ext == "properties" { 5 } else { 0 };
            for d in parse_pairs(text, ext) {
                if d.on_profile.is_empty() {
                    if prof_opt.is_none() {
                        let base_r = 20 + props_bonus;
                        for (k, v) in &d.pairs {
                            ranked.push((k.clone(), v.clone(), name.clone(), base_r));
                        }
                    } else if let Some(prof) = prof_opt {
                        if let Some(idx) = active_profiles.iter().position(|p| p == prof) {
                            let r = 100 + (idx as u32) * 20 + props_bonus;
                            for (k, v) in &d.pairs {
                                ranked.push((k.clone(), v.clone(), name.clone(), r));
                            }
                        }
                    }
                } else {
                    for op in &d.on_profile {
                        if let Some(idx) = active_profiles.iter().position(|p| p == op) {
                            let r = 130 + (idx as u32) * 20 + props_bonus;
                            for (k, v) in &d.pairs {
                                ranked.push((k.clone(), v.clone(), format!("{name} [on-profile:{op}]"), r));
                            }
                        }
                    }
                }
            }
        }

        let mut values: HashMap<String, Entry> = HashMap::new();
        let mut all_defs: HashMap<String, Vec<(String, String, u32)>> = HashMap::new();
        for (k, v, src, rank) in ranked {
            all_defs.entry(k.clone()).or_default().push((v.clone(), src.clone(), rank));
            let e = Entry { value: v, source: src, rank };
            match values.get_mut(&k) {
                Some(existing) if existing.rank > e.rank => {}
                _ => {
                    values.insert(k, e);
                }
            }
        }
        for defs in all_defs.values_mut() {
            defs.sort_by(|a, b| b.2.cmp(&a.2));
        }

        Self { values, all_defs, active_profiles }
    }

    pub fn resolve(&self, expr: &str, dotenv: &HashMap<String, String>, run_env: &HashMap<String, String>) -> Resolved {
        let chain = self.chain_for(expr, dotenv, run_env);
        let mut r = self.resolve_inner(expr, dotenv, run_env, 0);
        r.chain = chain;
        r
    }

    fn chain_for(&self, expr: &str, dotenv: &HashMap<String, String>, run_env: &HashMap<String, String>) -> Vec<(String, String, bool)> {
        let mut out: Vec<(String, String, bool)> = Vec::new();
        if let Some((key, _)) = split_placeholder(expr.trim()) {
            let key = key.trim();
            for cand in env_var_candidates(key) {
                if let Some(v) = dotenv.get(&cand) {
                    out.push((v.clone(), format!(".env ({cand})"), false));
                    break;
                }
            }
            for cand in env_var_candidates(key) {
                if let Some(v) = run_env.get(&cand) {
                    out.push((v.clone(), format!("Run configuration env {cand}"), false));
                    break;
                }
            }
            if let Some(v) = run_env.get(&format!("__prop__{key}")) {
                out.push((v.clone(), format!("VM option -D{key}"), false));
            }
            if let Some(e) = self.values.get(key) {
                let defs = self.all_defs.get(key).cloned().unwrap_or_default();
                for (val, src, _) in defs {
                    let v = self.resolve_inner(&val, dotenv, run_env, 1);
                    out.push((v.value.unwrap_or(val), src.clone(), src == e.source));
                }
            } else {
                for (k, v) in &self.values {
                    if relaxed_match(key, k) {
                        out.push((v.value.clone(), format!("{} (relaxed from {k})", v.source), true));
                        break;
                    }
                }
            }
        }
        if out.is_empty() {
            if let Some((_, Some(def))) = split_placeholder(expr.trim()) {
                out.push((def, "default value".into(), true));
            }
        }
        out
    }

    fn resolve_inner(&self, expr: &str, dotenv: &HashMap<String, String>, run_env: &HashMap<String, String>, depth: u8) -> Resolved {
        let empty_chain = Vec::new();
        if depth > 12 {
            return Resolved { value: None, source: "placeholder nesting too deep".into(), chain: empty_chain };
        }
        let trimmed = expr.trim();
        let single_ph = split_placeholder(trimmed);
        if single_ph.is_none() {
            if trimmed.contains("${") {
                let expanded = expand_embedded(trimmed, |inner| self.resolve_inner(inner, dotenv, run_env, depth + 1).value);
                return Resolved { value: expanded, source: "composite".into(), chain: Vec::new() };
            }
            return Resolved { value: Some(trimmed.to_string()), source: "literal".into(), chain: Vec::new() };
        }

        let (key, default_val) = single_ph.unwrap();
        let key = key.trim();
        for cand in env_var_candidates(key) {
            if let Some(ev) = dotenv.get(&cand) {
                return Resolved { value: Some(ev.clone()), source: format!(".env ({cand})"), chain: Vec::new() };
            }
        }
        for cand in env_var_candidates(key) {
            if let Some(ev) = run_env.get(&cand) {
                return Resolved { value: Some(ev.clone()), source: format!("Run configuration env {cand}"), chain: Vec::new() };
            }
        }
        if let Some(v) = run_env.get(&format!("__prop__{key}")) {
            return Resolved { value: Some(v.clone()), source: format!("VM option -D{key}"), chain: Vec::new() };
        }
        if let Some(e) = self.values.get(key) {
            let inner = self.resolve_inner(&e.value, dotenv, run_env, depth + 1);
            if inner.value.is_some() {
                let src = if inner.source == "literal" { e.source.clone() } else { format!("{} → {}", e.source, inner.source) };
                return Resolved { value: inner.value, source: src, chain: Vec::new() };
            }
        }
        let mut best: Option<&Entry> = None;
        for (k, v) in &self.values {
            if relaxed_match(key, k) {
                match best {
                    Some(prev) if prev.rank >= v.rank => {}
                    _ => best = Some(v),
                }
            }
        }
        if let Some(e) = best {
            let inner = self.resolve_inner(&e.value, dotenv, run_env, depth + 1);
            if inner.value.is_some() {
                return Resolved { value: inner.value, source: format!("{} (relaxed binding)", e.source), chain: Vec::new() };
            }
        }
        if let Some(def) = default_val {
            let r = self.resolve_inner(&def, dotenv, run_env, depth + 1);
            return Resolved { value: r.value, source: "default value".into(), chain: Vec::new() };
        }
        Resolved { value: None, source: "unresolved".into(), chain: Vec::new() }
    }
}

pub fn split_placeholder(s: &str) -> Option<(String, Option<String>)> {
    if !s.starts_with("${") || !s.ends_with('}') {
        return None;
    }
    let inner = &s[2..s.len() - 1];
    let mut depth = 0usize;
    for (i, ch) in inner.char_indices() {
        if ch == '$' && inner[i..].starts_with("${") {
            depth += 1;
        } else if ch == '}' {
            if depth == 0 {
                if i != inner.len() - 1 {
                    return None;
                }
            } else {
                depth -= 1;
            }
        } else if ch == ':' && depth == 0 {
            return Some((inner[..i].to_string(), Some(inner[i + 1..].to_string())));
        }
    }
    Some((inner.to_string(), None))
}

fn expand_embedded(text: &str, mut resolve: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let mut depth = 0i32;
        let mut end_idx = None;
        for (i, ch) in tail.char_indices() {
            if ch == '$' && tail[i..].starts_with("${") {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    end_idx = Some(i);
                    break;
                }
            }
        }
        let end = end_idx?;
        out.push_str(&resolve(&tail[2..end])?);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

pub fn dotenv_map(project_root: &str, project: &dyn Fn(&str) -> Option<String>) -> HashMap<String, String> {
    project(&format!("{project_root}/.env")).map(|t| parse_dotenv(&t)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_profile_and_builds_chain() {
        let paths = vec!["/p/src/main/resources/application.yml".into(), "/p/src/main/resources/application-dev.yml".into()];
        let reader = |p: &str| match p {
            x if x.ends_with("application.yml") => Some("spring:\n  profiles:\n    active: dev\nk:\n  v: ${k.v:fallback}\n".to_string()),
            x if x.ends_with("application-dev.yml") => Some("k:\n  v: from-dev\n".to_string()),
            _ => None,
        };
        let env = EnvMap::build("/p", &paths, &paths[0], &reader(&paths[0]).unwrap(), &reader, None);
        let r = env.resolve("${k.v}", &HashMap::new(), &HashMap::new());
        assert_eq!(r.value.as_deref(), Some("from-dev"));
        assert!(r.chain.len() >= 2);
        assert_eq!(r.chain[0].0, "from-dev");
        assert_eq!(split_placeholder("${a:${b:c}}").unwrap().0, "a");
    }
}
