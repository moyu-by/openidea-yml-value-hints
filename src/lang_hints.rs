use crate::config::{EnvMap, Resolved, dotenv_map, run_config_envs};
use std::collections::HashMap;

pub struct HintOut {
    pub offset: usize,
    pub label: String,
    pub tooltip: String,
}

pub struct Snapshot {
    pub env: EnvMap,
    pub dotenv: HashMap<String, String>,
    pub run_env: HashMap<String, String>,
}

impl Snapshot {
    pub fn build(
        root: &str,
        doc_path: &str,
        doc_text: &str,
        project: &dyn Fn(&str) -> Option<String>,
        find_files: &dyn Fn(&str, u32) -> Vec<String>,
        profile_override: Option<&str>,
    ) -> Self {
        let mut candidate_dirs: Vec<String> = Vec::new();
        if let Some(dir) = doc_path.rsplit_once('/').map(|(d, _)| d.to_string()) {
            if !candidate_dirs.contains(&dir) {
                candidate_dirs.push(dir);
            }
        }
        for sub in ["", "src/main/resources", "src/main/resources/config", "src/test/resources", "config"] {
            let d = if sub.is_empty() { root.to_string() } else { format!("{root}/{sub}") };
            if !candidate_dirs.contains(&d) {
                candidate_dirs.push(d);
            }
        }

        let mut paths: Vec<String> = Vec::new();
        for pat in ["**/application*.yml", "**/application*.yaml", "**/application*.properties", "**/bootstrap*.yml"] {
            for p in find_files(pat, 80) {
                let skip = p.contains("/target/") || p.contains("/build/") || p.contains("/.git/");
                if !skip && is_application_config(&p) && !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
        // Ensure well-known locations and the current directory are present even if index lags.
        for d in &candidate_dirs {
            for base in ["application", "bootstrap"] {
                for ext in ["yml", "yaml", "properties"] {
                    let p = format!("{d}/{base}.{ext}");
                    if (p == doc_path || project(&p).is_some()) && !paths.contains(&p) {
                        paths.push(p);
                    }
                }
            }
        }
        if !paths.contains(&doc_path.to_string()) && is_application_config(doc_path) {
            paths.push(doc_path.to_string());
        }
        // Cap reads so the snapshot reliably fits within the editor's inlay budget (~50 ms):
        // keep files near the current document first, then standard resource roots.
        let cur_dir = doc_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        paths.sort_by_key(|p| {
            let dir = p.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            if dir == cur_dir { 0 } else if dir.ends_with("src/main/resources") { 1 } else { 2 }
        });
        paths.truncate(24);

        let env = EnvMap::build(root, &paths, doc_path, doc_text, project, profile_override);
        let dotenv = dotenv_map(root, project);
        let run_env = run_config_envs(root, project);
        Self { env, dotenv, run_env }
    }

    pub fn resolve(&self, expr: &str) -> Resolved {
        self.env.resolve(expr, &self.dotenv, &self.run_env)
    }

    pub fn profiles_label(&self) -> String {
        if self.env.active_profiles.is_empty() { "default".into() } else { self.env.active_profiles.join(", ") }
    }
}

fn is_application_config(p: &str) -> bool {
    let name = p.rsplit('/').next().unwrap_or(p);
    for base in ["application", "bootstrap"] {
        for ext in [".yml", ".yaml", ".properties"] {
            if name == format!("{base}{ext}") {
                return true;
            }
            if let Some(rest) = name.strip_prefix(&format!("{base}-")).and_then(|s| s.strip_suffix(ext)) {
                if !rest.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

fn short_value(val: &str) -> String {
    let flat = val.replace('\n', "\\n").replace('\r', "");
    if flat.chars().count() > 72 {
        let mut s: String = flat.chars().take(72).collect();
        s.push('…');
        s
    } else {
        flat
    }
}

fn source_tag(source: &str) -> String {
    if source.starts_with('.')
        || source.starts_with("Run configuration")
        || source.starts_with("VM option")
        || source == "default value"
        || source == "unresolved"
    {
        return format!("[{}]", source);
    }
    let file_part = source.split(" → ").next().unwrap_or(source);
    format!("[{file_part}]")
}

fn label_for(res: &Resolved, show_source: bool) -> String {
    match &res.value {
        Some(v) => {
            let mut l = format!("⇒ {}", short_value(v));
            if show_source {
                l.push(' ');
                l.push_str(&source_tag(&res.source));
            }
            l
        }
        None => "⇒ unresolved".into(),
    }
}

fn tooltip_for(expr: &str, res: &Resolved, snap: &Snapshot) -> String {
    let mut chain_md = String::new();
    for (val, src, active) in &res.chain {
        let mark = if *active { "** ← effective**" } else { "" };
        chain_md.push_str(&format!("  - `{}` — {}{}\n", val.replace('`', "'"), src, mark));
    }
    let chain_block = if chain_md.is_empty() { String::new() } else { format!("\n**Override chain (high → low):**\n{chain_md}") };
    format!(
        "**Effective Spring configuration**\n\n- Expression: `{}`\n- Value: `{}`\n- Resolved from: {}{}\n- Active profiles: `{}`",
        expr,
        res.value.as_deref().unwrap_or("<unresolved>").replace('`', "'"),
        res.source,
        chain_block,
        snap.profiles_label()
    )
}

fn placeholders_in_line(line: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let trimmed_before_check = line.trim_start();
    if trimmed_before_check.starts_with('#') || trimmed_before_check.starts_with("//") {
        return out;
    }
    let mut idx = 0;
    while let Some(rel) = line[idx..].find("${") {
        let start = idx + rel;
        let bytes = line.as_bytes();
        let mut depth = 1i32;
        let mut end = None;
        let mut i = start + 2;
        while i < bytes.len() {
            if line[i..].starts_with("${") {
                depth += 1;
                i += 2;
                continue;
            }
            if bytes[i] == b'}' {
                depth -= 1;
                if depth == 0 {
                    end = Some(i + 1);
                    break;
                }
            }
            i += 1;
        }
        let Some(e) = end else { break };
        out.push((start, line[start..e].to_string()));
        idx = e;
    }
    out
}

fn value_end_offset(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut comment_at = line.len();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && q == b'"' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'#' && (i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            comment_at = i;
            break;
        }
        i += 1;
    }
    let sep = yaml_value_start(line);
    let end = line[..comment_at].trim_end().len();
    end.max(sep)
}

fn yaml_value_start(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if line[i..].starts_with("${") {
            depth += 1;
            i += 2;
            continue;
        } else if b == b'}' && depth > 0 {
            depth -= 1;
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b':' && depth == 0 {
            return i + 1;
        }
        i += 1;
    }
    0
}

fn prop_value_start(line: &str) -> Option<usize> {
    let mut depth = 0i32;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if line[i..].starts_with("${") {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'}' && depth > 0 {
            depth -= 1;
        } else if depth == 0 && (bytes[i] == b'=' || bytes[i] == b':') {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

pub fn yaml_hints(text: &str, snap: &Snapshot, show_source: bool) -> Vec<HintOut> {
    let mut out = Vec::new();
    let mut line_start = 0usize;
    for line in text.split('\n') {
        let phs = placeholders_in_line(line);
        if !phs.is_empty() {
            let vstart = yaml_value_start(line);
            let vend = value_end_offset(line);
            let expr = if vstart <= vend && line[vstart..vend].contains("${") {
                line[vstart..vend].trim().to_string()
            } else {
                phs[0].1.clone()
            };
            let res = snap.resolve(&expr);
            if res.value.is_some() || expr.contains(':') {
                out.push(HintOut {
                    offset: line_start + vend,
                    label: label_for(&res, show_source),
                    tooltip: tooltip_for(&expr, &res, snap),
                });
            }
        }
        line_start += line.len() + 1;
    }
    out
}

pub fn properties_hints(text: &str, snap: &Snapshot, show_source: bool) -> Vec<HintOut> {
    let mut out = Vec::new();
    let mut line_start = 0usize;
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('#') && !trimmed.starts_with('!') && line.contains("${") {
            if let Some(eq) = prop_value_start(line) {
                let expr = line[eq..].trim();
                let res = snap.resolve(expr);
                let end = line.trim_end().len();
                out.push(HintOut {
                    offset: line_start + end,
                    label: label_for(&res, show_source),
                    tooltip: tooltip_for(expr, &res, snap),
                });
            }
        }
        line_start += line.len() + 1;
    }
    out
}

fn extract_quoted_after(text: &str, from: usize) -> Option<(usize, String)> {
    let tail = &text[from.min(text.len())..];
    let q = tail.find('"')?;
    let open = from + q + 1;
    let rest = &text[open..];
    let close = rest.find('"')?;
    Some((open + close, rest[..close].to_string()))
}

fn camel_to_kebab(name: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit()) {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else if c == '_' {
            out.push('-');
        } else {
            out.push(c);
        }
    }
    out
}

fn line_end_before_comment(text: &str, line_start: usize, line_end: usize) -> usize {
    let slice = &text[line_start..line_end];
    let trimmed = slice.trim_end();
    let mut end = line_start + trimmed.len();
    if let Some(cc) = trimmed.find("//") {
        end = line_start + trimmed[..cc].trim_end().len();
    }
    end
}

fn extract_prefix(ann_text: &str) -> Option<String> {
    for kw in ["prefix", "value"] {
        if let Some(pos) = ann_text.find(kw) {
            if let Some((_, val)) = extract_quoted_after(ann_text, pos + kw.len()) {
                return Some(val.trim_end_matches('.').to_string());
            }
        }
    }
    extract_quoted_after(ann_text, 0).map(|(_, v)| v.trim_end_matches('.').to_string())
}

fn find_matching(text: &str, open_pos: usize, open_ch: u8, close_ch: u8) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut i = open_pos;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let q = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == open_ch {
            depth += 1;
        } else if b == close_ch {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    text.len()
}

fn field_name_from_java(line: &str) -> Option<String> {
    let l = line.trim();
    if l.starts_with("//") || l.starts_with('*') || l.starts_with('@') {
        return None;
    }
    if l.contains('(') || l.contains("static ") || l.contains("class ") || l.contains("interface ") {
        return None;
    }
    let stop = l.find([';', '=']).unwrap_or(l.len());
    let decl = l[..stop].trim();
    let last = decl.split_whitespace().last()?;
    if last.is_empty() || !last.chars().next()?.is_alphabetic() {
        return None;
    }
    Some(last.to_string())
}

fn field_name_from_kotlin(line: &str) -> Option<String> {
    let l = line.trim();
    if l.starts_with("//") {
        return None;
    }
    for kw in ["private var ", "private val ", "public var ", "public val ", "internal var ", "internal val ", "lateinit var ", "var ", "val "] {
        if let Some(p) = l.find(kw) {
            let rest = l[p + kw.len()..].trim_start();
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

pub fn code_hints(text: &str, is_kotlin: bool, snap: &Snapshot, show_value_ann: bool, show_config_props: bool, show_source: bool) -> Vec<HintOut> {
    let mut out: Vec<HintOut> = Vec::new();

    if show_value_ann {
        let mut search = 0usize;
        while let Some(rel) = text[search..].find("@Value") {
            let start = search + rel;
            let open_paren = match text[start..].find('(') {
                Some(p) if p < 20 => start + p,
                _ => { search = start + 6; continue; }
            };
            let close_paren = find_matching(text, open_paren, b'(', b')');
            let inside = &text[open_paren + 1..close_paren];
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[close_paren..].find('\n').map(|i| close_paren + i).unwrap_or(text.len());
            let offset = line_end_before_comment(text, line_start, line_end).max(close_paren + 1).min(text.len());
            for (_, expr) in placeholders_in_line(inside) {
                let res = snap.resolve(&expr);
                out.push(HintOut {
                    offset,
                    label: label_for(&res, show_source),
                    tooltip: tooltip_for(&expr, &res, snap),
                });
            }
            search = close_paren + 1;
        }
    }

    if show_config_props {
        let mut search = 0usize;
        while let Some(rel) = text[search..].find("@ConfigurationProperties") {
            let ann_start = search + rel;
            let ann_end = match text[ann_start..].find('(') {
                Some(p) if p < 60 => {
                    let op = ann_start + p;
                    find_matching(text, op, b'(', b')') + 1
                }
                _ => ann_start + "@ConfigurationProperties".len(),
            };
            let Some(prefix) = extract_prefix(&text[ann_start..ann_end]) else {
                search = ann_end;
                continue;
            };

            let region = &text[ann_end..];
            if let Some(cp_rel) = region.find("class ") {
                let after_class = ann_end + cp_rel + 6;

                // Kotlin primary constructor: class Foo(val secretKey: String, ...)
                if is_kotlin {
                    let tail = &text[after_class..];
                    if let Some(p_open_rel) = tail.find('(') {
                        if p_open_rel < 80 {
                            let p_open = after_class + p_open_rel;
                            let p_close = find_matching(text, p_open, b'(', b')');
                            let body = &text[p_open + 1..p_close];
                            let mut base = p_open + 1;
                            for param in body.split(',') {
                                if let Some(name) = field_name_from_kotlin(param) {
                                    let param_end = (base + param.len()).min(text.len());
                                    push_cp_hint(text, param_end, &prefix, &name, snap, show_source, &mut out);
                                }
                                base += param.len() + 1;
                            }
                        }
                    }
                }

                if let Some(brace_rel) = text[after_class..].find('{') {
                    if brace_rel < 4000 {
                        let brace_open = after_class + brace_rel;
                        let brace_close = find_matching(text, brace_open, b'{', b'}');
                        let body = &text[brace_open + 1..brace_close];
                        let mut base = brace_open + 1;
                        for line in body.split('\n') {
                            let fname = if is_kotlin { field_name_from_kotlin(line) } else { field_name_from_java(line) };
                            if let Some(name) = fname {
                                let mut end_pos = line_end_before_comment(text, base, base + line.len());
                                if let Some(eq_pos) = line.find('=') {
                                    end_pos = base + eq_pos;
                                }
                                push_cp_hint(text, end_pos, &prefix, &name, snap, show_source, &mut out);
                            }
                            base += line.len() + 1;
                        }
                    }
                }
            }
            search = ann_end;
        }
    }

    out.sort_by_key(|h| h.offset);
    out.dedup_by(|a, b| a.offset == b.offset);
    out
}

fn push_cp_hint(text: &str, pos: usize, prefix: &str, field: &str, snap: &Snapshot, show_source: bool, out: &mut Vec<HintOut>) {
    if pos >= text.len() {
        return;
    }
    let pos = line_end_before_comment(text, pos.min(text.len()), text[pos..].find('\n').map(|i| pos + i).unwrap_or(text.len()));
    if let Some(val) = resolve_cp_field(snap, prefix, field) {
        let key = format!("{}.{}", prefix, camel_to_kebab(field));
        out.push(HintOut {
            offset: pos,
            label: label_for(&val, show_source),
            tooltip: format!("**@ConfigurationProperties**\n\n- Property: `{key}`\n- Field: `{field}`\n- Value: `{}`\n- Source: {}\n- Active profiles: `{}`",
                val.value.as_deref().unwrap_or("<unresolved>"), val.source, snap.profiles_label()),
        });
    }
}

fn resolve_cp_field(snap: &Snapshot, prefix: &str, field: &str) -> Option<Resolved> {
    let kebab = camel_to_kebab(field);
    let candidates = [
        format!("{prefix}.{kebab}"),
        format!("{prefix}.{field}"),
        format!("{}.{}", prefix, field.to_ascii_lowercase()),
    ];
    let mut fallback: Option<Resolved> = None;
    for key in &candidates {
        let r = snap.resolve(&format!("${{{key}}}"));
        if r.value.is_some() && r.source != "default value" {
            return Some(r);
        }
        if fallback.is_none() {
            fallback = Some(r);
        }
    }
    fallback
}

pub fn hover_at(text: &str, byte_offset: usize, snap: &Snapshot) -> Option<String> {
    let off = byte_offset.min(text.len());
    let line_start = text[..off].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[off..].find('\n').map(|i| off + i).unwrap_or(text.len());
    let line = &text[line_start..line_end];
    let local = off - line_start;

    for (start, ph) in placeholders_in_line(line) {
        if local >= start && local <= start + ph.len() {
            let res = snap.resolve(&ph);
            return Some(tooltip_for(&ph, &res, snap));
        }
    }

    if let Some(field) = word_at(line, local) {
        if let Some(prefix) = enclosing_cp_prefix(text, line_start) {
            if field != "class" && field != "private" && field != "public" && field != "val" && field != "var" {
                let res = resolve_cp_field(snap, &prefix, &field)?;
                let key = format!("{prefix}.{}", camel_to_kebab(&field));
                return Some(format!("**@ConfigurationProperties**\n\n- Property: `{key}`\n- Value: `{}`\n- Source: {}\n- Active profiles: `{}`",
                    res.value.as_deref().unwrap_or("<unresolved>"), res.source, snap.profiles_label()));
            }
        }
    }
    None
}

fn word_at(line: &str, local: usize) -> Option<String> {
    let bytes = line.as_bytes();
    let mut s = local.min(bytes.len());
    while s > 0 && (bytes[s - 1].is_ascii_alphanumeric() || bytes[s - 1] == b'_') {
        s -= 1;
    }
    let mut e = local.min(bytes.len());
    while e < bytes.len() && (bytes[e].is_ascii_alphanumeric() || bytes[e] == b'_') {
        e += 1;
    }
    if s == e { None } else { Some(line[s..e].to_string()) }
}

fn enclosing_cp_prefix(text: &str, before: usize) -> Option<String> {
    let head = &text[..before];
    let pos = head.rfind("@ConfigurationProperties")?;
    let tail = &head[pos..];
    let close = tail.find(')').unwrap_or(tail.len().min(120));
    extract_prefix(&tail[..close])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Snapshot {
        let dir = "/p/src/main/resources";
        let app = format!("{dir}/application.yml");
        let dev = format!("{dir}/application-dev.yml");
        let app_txt = "spring:\n  profiles:\n    active: dev\n  datasource:\n    password: ${database.password}\nsecurity:\n  jwt:\n    secret-key: ${security.jwt.secret-key}\n";
        let dev_txt = "database:\n  password: devpass\nsecurity:\n  jwt:\n    secret-key: jwtsecret\n";
        let reader = |p: &str| match p {
            x if x == app => Some(app_txt.to_string()),
            x if x == dev => Some(dev_txt.to_string()),
            _ => None,
        };
        let all = vec![app.clone(), dev.clone()];
        Snapshot::build("/p", &app, app_txt, &reader, &|_, _| all.clone(), None)
    }

    #[test]
    fn hints_for_yaml_java_kotlin() {
        let snap = fixture();
        let yh = yaml_hints("    password: ${database.password}  # c\n", &snap, true);
        assert_eq!(yh.len(), 1);
        assert!(yh[0].label.contains("devpass"));

        let java = "@ConfigurationProperties(prefix = \"security.jwt\")\npublic class Jwt {\n    private String secretKey;\n    @Value(\"${database.password}\") private String pw;\n}\n";
        let labels: Vec<String> = code_hints(java, false, &snap, true, true, true).into_iter().map(|h| h.label).collect();
        assert!(labels.iter().any(|l| l.contains("jwtsecret")), "{:?}", labels);
        assert!(labels.iter().any(|l| l.contains("devpass")), "{:?}", labels);

        let kt = "@ConfigurationProperties(prefix = \"security.jwt\")\nclass Jwt(\n    private val secretKey: String,\n)\n";
        let klabels: Vec<String> = code_hints(kt, true, &snap, true, true, true).into_iter().map(|h| h.label).collect();
        assert!(klabels.iter().any(|l| l.contains("jwtsecret")), "{:?}", klabels);
    }
}
