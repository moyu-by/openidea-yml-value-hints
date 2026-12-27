mod config;
mod lang_hints;

use lang_hints::Snapshot;
use openidea_plugin::hover::{Hover, HoverProvider};
use openidea_plugin::inlay_hints::{InlayHint, InlayHints, InlayKind};
use openidea_plugin::providers::Document;
use openidea_plugin::text as otext;
use openidea_plugin::{
    Context, Error, Event, Invocation, NotificationLevel, PickItem, Plugin, Position, Range, host,
    register_plugin,
};
use std::cell::RefCell;

struct CacheEntry {
    doc_path: String,
    doc_version: u64,
    generation: u64,
    profile_key: String,
    snapshot: Snapshot,
}

#[derive(Default)]
struct YmlValueHints {
    cache: RefCell<Option<CacheEntry>>,
}

fn setting_or_bool(key: &str, default: bool) -> bool {
    host::setting_bool(key).unwrap_or(default)
}

fn profile_storage_key(root: &str) -> String {
    format!("profile_override:{}", root)
}

impl YmlValueHints {
    fn effective_profile_override(&self, root: &str) -> String {
        let from_setting = host::setting_string("defaultProfile").unwrap_or_default();
        if !from_setting.trim().is_empty() {
            return from_setting;
        }
        host::storage::get(&profile_storage_key(root)).ok().flatten().unwrap_or_default()
    }

    fn with_snapshot<T>(&mut self, doc: &Document, f: impl FnOnce(&Snapshot) -> T) -> Option<T> {
        let proj = host::project_of(&doc.path)?;
        let root = proj.root().ok()?;
        let generation = proj.generation().unwrap_or(0);
        let profile_key = self.effective_profile_override(&root);

        let hit = self
            .cache
            .borrow()
            .as_ref()
            .map(|c| {
                c.doc_path == doc.path
                    && c.doc_version == doc.version
                    && c.generation == generation
                    && c.profile_key == profile_key
            })
            .unwrap_or(false);

        if !hit {
            let snap = Snapshot::build(
                &root,
                &doc.path,
                &doc.text,
                &|p| proj.read_file(p).ok(),
                &|glob, limit| proj.find_files(glob, limit).unwrap_or_default(),
                if profile_key.trim().is_empty() { None } else { Some(&profile_key) },
            );
            *self.cache.borrow_mut() = Some(CacheEntry {
                doc_path: doc.path.clone(),
                doc_version: doc.version,
                generation,
                profile_key,
                snapshot: snap,
            });
        }
        let b = self.cache.borrow();
        b.as_ref().map(|c| f(&c.snapshot))
    }
}

impl Plugin for YmlValueHints {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        Ok(())
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "refresh" => {
                self.cache.borrow_mut().take();
                let _ = host::notify(NotificationLevel::Info, "YML Value Hints", "Configuration cache cleared.");
                Ok(None)
            }
            "switch-profile" => {
                let proj = ctx.project().or_else(host::invoking_project).ok_or_else(|| Error::Failed("No open project".into()))?;
                let root = proj.root()?;
                let mut profiles: Vec<String> = Vec::new();
                fn push_profiles(profiles: &mut Vec<String>, v: &str) {
                    for p in v.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                        if !profiles.iter().any(|x| x == p) {
                            profiles.push(p.to_string());
                        }
                    }
                }
                if let Ok(found) = proj.find_files("**/application*.yml", 40) {
                    for f in found {
                        if !f.contains("/target/") && !f.contains("/build/") {
                            if let Ok(text) = proj.read_file(&f) {
                                for d in crate::config::parse_spring_yaml(&text) {
                                    for (k, v) in d.pairs {
                                        if k == "spring.profiles.active" {
                                            push_profiles(&mut profiles, &v);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if let Ok(found) = proj.find_files("**/application*.properties", 40) {
                    for f in found {
                        if !f.contains("/target/") && !f.contains("/build/") {
                            if let Ok(text) = proj.read_file(&f) {
                                for (k, v) in crate::config::parse_properties(&text) {
                                    if k == "spring.profiles.active" {
                                        push_profiles(&mut profiles, &v);
                                    }
                                }
                            }
                        }
                    }
                }
                for pat in ["application-*.yml", "application-*.yaml", "application-*.properties"] {
                    if let Ok(found) = proj.find_files(&format!("**/{pat}"), 80) {
                        for f in found {
                            if f.contains("/target/") || f.contains("/build/") {
                                continue;
                            }
                            if let Some(name) = f.rsplit('/').next() {
                                if let Some((stem, _)) = name.strip_prefix("application-").and_then(|s| s.rsplit_once('.')) {
                                    if !profiles.iter().any(|x| x == stem) {
                                        profiles.push(stem.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                let items: Vec<PickItem> = profiles.iter().map(|p| PickItem::new(p, p)).collect();
                if let Some(chosen) = host::pick("Select active Spring profile for hints", &items)? {
                    let _ = host::storage::set(&profile_storage_key(&root), &chosen);
                    self.cache.borrow_mut().take();
                    return Ok(Some(format!("Active Spring profile for hints switched to `{chosen}`")));
                }
                Ok(None)
            }
            _ => Err(Error::NotFound(id.into())),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        for e in events {
            if matches!(e, Event::FilesChanged(_) | Event::FileSaved(_)) {
                self.cache.borrow_mut().take();
            }
        }
    }
}

impl InlayHints for YmlValueHints {
    fn inlay_hints(&mut self, doc: &Document, range: Range) -> Vec<InlayHint> {
        let is_yaml = doc.language == "yaml" || doc.path.ends_with(".yml") || doc.path.ends_with(".yaml");
        let is_props = doc.language == "properties" || doc.path.ends_with(".properties");
        let is_code = matches!(doc.language.as_str(), "java" | "kotlin");

        let show_yaml = setting_or_bool("showYamlHints", true);
        let show_value = setting_or_bool("showValueAnnotationHints", true);
        let show_cp = setting_or_bool("showConfigurationPropertiesHints", true);
        let show_source = setting_or_bool("showSourceTag", true);

        let mut hints = self.with_snapshot(doc, |snap| {
            if is_yaml && show_yaml {
                lang_hints::yaml_hints(&doc.text, snap, show_source)
            } else if is_props && show_yaml {
                lang_hints::properties_hints(&doc.text, snap, show_source)
            } else if is_code && (show_value || show_cp) {
                let is_kt = doc.language == "kotlin" || doc.path.ends_with(".kt");
                lang_hints::code_hints(&doc.text, is_kt, snap, show_value, show_cp, show_source)
            } else {
                Vec::new()
            }
        }).unwrap_or_default();

        hints.retain(|h| {
            let p = otext::position(&doc.text, h.offset);
            p.line >= range.start.line && p.line <= range.end.line
        });

        hints
            .into_iter()
            .map(|h| {
                InlayHint::new(otext::position(&doc.text, h.offset), h.label)
                    .kind(InlayKind::Other)
                    .tooltip(h.tooltip)
                    .padding_left()
            })
            .collect()
    }
}

impl HoverProvider for YmlValueHints {
    fn hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        let offset = otext::offset(&doc.text, at)?;
        self.with_snapshot(doc, |snap| lang_hints::hover_at(&doc.text, offset, snap)).flatten().map(Hover::new)
    }
}

register_plugin!(YmlValueHints, inlay_hints, hover);
