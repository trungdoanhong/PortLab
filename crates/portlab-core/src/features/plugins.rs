//! Plugin loading. A plugin is a folder `<plugins_dir>/<folder>/plugin.json`:
//!
//! ```json
//! {
//!   "id": "demo-sensor", "name": "Demo sensor", "version": "1.0.0",
//!   "description": "…",
//!   "decoders":  [ { "id": "…", "name": "…", "fields": [ … ] }, "decoders/other.json" ],
//!   "templates": [ { "id": "…", "name": "…", "description": "…", "workspace": { … } },
//!                  "templates/bench.json" ],
//!   "scripts":   [ "scripts/selftest.js" ]
//! }
//! ```
//!
//! Decoders and templates are given inline or as relative paths to JSON files
//! inside the plugin folder. Every path is checked: only plain relative paths
//! that stay inside the plugin folder (also after resolving symlinks) are read.
//! Format reference: docs/plugins.md.

use crate::error::{Error, Result};
use crate::features::decoders::{custom, custom::CustomDecoderSpec, DecoderRegistry};
use crate::types::{ErrorCode, PluginInfo, TemplateInfo, Workspace};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

pub const MANIFEST: &str = "plugin.json";
/// Largest manifest / decoder / template / script file we read.
const MAX_FILE: u64 = 1024 * 1024;
const MAX_ID_LEN: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplateDef {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    workspace: Workspace,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: Option<String>,
    /// Inline spec objects or relative file paths.
    #[serde(default)]
    decoders: Vec<serde_json::Value>,
    /// Inline template objects or relative file paths.
    #[serde(default)]
    templates: Vec<serde_json::Value>,
    #[serde(default)]
    scripts: Vec<String>,
}

/// Scans `dir/<id>/plugin.json`. A plugin may contribute custom decoders,
/// workspace templates and example scripts (format documented in docs/plugins.md).
/// A broken plugin is reported with `error` set; it never aborts loading others.
/// Returns (plugins, templates contributed by plugins).
pub fn load_plugins(
    dir: &Path,
    decoders: &mut DecoderRegistry,
) -> (Vec<PluginInfo>, Vec<TemplateInfo>) {
    let mut plugins = Vec::new();
    let mut templates: Vec<TemplateInfo> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (plugins, templates);
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join(MANIFEST).is_file())
        .collect();
    folders.sort();

    let mut seen_ids = HashSet::new();
    for folder in folders {
        let folder_name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match load_one(&folder, decoders, &templates, &seen_ids) {
            Ok((info, tpls)) => {
                seen_ids.insert(info.id.clone());
                templates.extend(tpls);
                plugins.push(info);
            }
            Err((partial, err)) => {
                tracing::warn!("plugin {}: {}", folder.display(), err.message);
                let (id, name, version, description) = match partial {
                    Some(m) => {
                        let m = *m;
                        (m.id, m.name, m.version, m.description)
                    }
                    None => (
                        folder_name.clone(),
                        folder_name.clone(),
                        String::new(),
                        None,
                    ),
                };
                plugins.push(PluginInfo {
                    id,
                    name,
                    version,
                    description,
                    path: folder.to_string_lossy().into_owned(),
                    decoders: Vec::new(),
                    templates: Vec::new(),
                    scripts: Vec::new(),
                    error: Some(err.message),
                });
            }
        }
    }
    (plugins, templates)
}

#[derive(Clone)]
struct ManifestHead {
    id: String,
    name: String,
    version: String,
    description: Option<String>,
}

type LoadErr = (Option<Box<ManifestHead>>, Error);

/// Load and validate one plugin. Nothing is registered unless everything is valid.
fn load_one(
    folder: &Path,
    decoders: &mut DecoderRegistry,
    existing_templates: &[TemplateInfo],
    seen_ids: &HashSet<String>,
) -> std::result::Result<(PluginInfo, Vec<TemplateInfo>), LoadErr> {
    let text = read_limited(&folder.join(MANIFEST)).map_err(|e| (None, e))?;
    let m: Manifest = serde_json::from_str(&text)
        .map_err(|e| (None, Error::invalid_config(format!("{MANIFEST}: {e}"))))?;
    let head = ManifestHead {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        description: m.description.clone(),
    };
    let fail = |e: Error| -> LoadErr { (Some(Box::new(head.clone())), e) };

    validate_id(&m.id).map_err(fail)?;
    if m.name.trim().is_empty() {
        return Err(fail(Error::invalid_config("plugin name is empty")));
    }
    if m.version.trim().is_empty() {
        return Err(fail(Error::invalid_config("plugin version is empty")));
    }
    if seen_ids.contains(&m.id) {
        return Err(fail(Error::invalid_config(format!(
            "another plugin already uses the id '{}'",
            m.id
        ))));
    }

    // Decoders: resolve, compile (validate), check id collisions — then register.
    let mut specs = Vec::new();
    for (i, d) in m.decoders.into_iter().enumerate() {
        let spec: CustomDecoderSpec = match d {
            serde_json::Value::String(rel) => {
                let text = read_plugin_file(folder, &rel).map_err(fail)?;
                serde_json::from_str(&text)
                    .map_err(|e| fail(Error::invalid_config(format!("{rel}: {e}"))))?
            }
            v => serde_json::from_value(v)
                .map_err(|e| fail(Error::invalid_config(format!("decoder #{}: {e}", i + 1))))?,
        };
        custom::compile(&spec).map_err(|e| {
            fail(Error::invalid_config(format!(
                "decoder #{}: {}",
                i + 1,
                e.message
            )))
        })?;
        if decoders.contains(&spec.id) || specs.iter().any(|s: &CustomDecoderSpec| s.id == spec.id)
        {
            return Err(fail(Error::invalid_config(format!(
                "decoder id '{}' is already in use",
                spec.id
            ))));
        }
        specs.push(spec);
    }

    // Templates.
    let mut tpls: Vec<TemplateInfo> = Vec::new();
    for (i, t) in m.templates.into_iter().enumerate() {
        let (value, origin, stem) = match t {
            serde_json::Value::String(rel) => {
                let text = read_plugin_file(folder, &rel).map_err(fail)?;
                let v: serde_json::Value = serde_json::from_str(&text)
                    .map_err(|e| fail(Error::invalid_config(format!("{rel}: {e}"))))?;
                let stem = Path::new(&rel)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned());
                (v, rel, stem)
            }
            v => (v, format!("template #{}", i + 1), None),
        };
        let info = parse_template(value, stem, &m.id)
            .map_err(|e| fail(Error::invalid_config(format!("{origin}: {}", e.message))))?;
        if existing_templates
            .iter()
            .chain(tpls.iter())
            .any(|t| t.id == info.id)
        {
            return Err(fail(Error::invalid_config(format!(
                "{origin}: template id '{}' is already in use",
                info.id
            ))));
        }
        tpls.push(info);
    }

    // Scripts must exist and stay inside the folder.
    for s in &m.scripts {
        resolve_inside(folder, s).map_err(fail)?;
    }

    let decoder_ids: Vec<String> = specs.iter().map(|s| s.id.clone()).collect();
    for spec in specs {
        // Cannot fail: validated and collision-checked above.
        decoders.register_custom(spec, &m.id).map_err(fail)?;
    }
    let info = PluginInfo {
        id: m.id,
        name: m.name,
        version: m.version,
        description: m.description,
        path: folder.to_string_lossy().into_owned(),
        decoders: decoder_ids,
        templates: tpls.iter().map(|t| t.id.clone()).collect(),
        scripts: m.scripts,
        error: None,
    };
    Ok((info, tpls))
}

/// Template JSON: `{ id, name, description, workspace }`, or a bare workspace
/// file (then id = file stem, name/description from the workspace).
fn parse_template(
    v: serde_json::Value,
    stem: Option<String>,
    plugin: &str,
) -> Result<TemplateInfo> {
    if v.get("workspace").is_some() {
        let t: TemplateDef = serde_json::from_value(v)?;
        validate_id(&t.id)?;
        if t.name.trim().is_empty() {
            return Err(Error::invalid_config("template name is empty"));
        }
        Ok(TemplateInfo {
            id: t.id,
            name: t.name,
            description: t.description.unwrap_or_default(),
            source: plugin.to_string(),
            workspace: t.workspace,
        })
    } else {
        let ws: Workspace = serde_json::from_value(v)?;
        let id = stem.ok_or_else(|| {
            Error::invalid_config("inline template needs 'id', 'name' and 'workspace'")
        })?;
        validate_id(&id)?;
        Ok(TemplateInfo {
            id,
            name: ws.name.clone(),
            description: ws.description.clone().unwrap_or_default(),
            source: plugin.to_string(),
            workspace: ws,
        })
    }
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > MAX_ID_LEN
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || id.starts_with('.')
    {
        return Err(Error::invalid_config(format!(
            "invalid id '{id}': use 1-{MAX_ID_LEN} letters, digits, '-', '_' or '.'"
        )));
    }
    Ok(())
}

/// `rel` must be a plain relative path ("scripts/a.js"): no absolute paths, drive
/// prefixes, "..", or "." tricks; after resolving symlinks it must still be inside `base`.
fn resolve_inside(base: &Path, rel: &str) -> Result<PathBuf> {
    let denied = || {
        Error::new(
            ErrorCode::PermissionDenied,
            format!("path '{rel}' is not allowed"),
        )
    };
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') || rel.contains(':') {
        return Err(denied());
    }
    let p = Path::new(rel);
    if p.is_absolute() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(denied());
    }
    let base_canon = base.canonicalize().map_err(Error::from)?;
    let full = base_canon.join(p);
    let canon = full
        .canonicalize()
        .map_err(|e| Error::new(Error::from(e).code, format!("'{rel}' not found in plugin")))?;
    if !canon.starts_with(&base_canon) {
        return Err(denied());
    }
    if !canon.is_file() {
        return Err(Error::not_found(format!("'{rel}' is not a file")));
    }
    Ok(canon)
}

fn read_limited(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_FILE {
        return Err(Error::invalid_config(format!(
            "{} is too large (max {} KiB)",
            path.file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default(),
            MAX_FILE / 1024
        )));
    }
    let bytes = std::fs::read(path)?;
    String::from_utf8(bytes)
        .map_err(|_| Error::invalid_config(format!("{} is not UTF-8", path.display())))
}

fn read_plugin_file(folder: &Path, rel: &str) -> Result<String> {
    let p = resolve_inside(folder, rel)?;
    read_limited(&p)
}

/// Find the folder of plugin `plugin_id`: `dir/<plugin_id>` if its manifest
/// says so, otherwise any folder whose manifest has that id.
fn find_plugin_folder(dir: &Path, plugin_id: &str) -> Result<(PathBuf, Manifest)> {
    validate_id(plugin_id)?;
    let read = |folder: &Path| -> Option<Manifest> {
        let text = read_limited(&folder.join(MANIFEST)).ok()?;
        serde_json::from_str::<Manifest>(&text).ok()
    };
    let direct = dir.join(plugin_id);
    if let Some(m) = read(&direct).filter(|m| m.id == plugin_id) {
        return Ok((direct, m));
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|_| Error::not_found(format!("plugin '{plugin_id}' not found")))?;
    let mut folders: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    folders.sort();
    for f in folders {
        if f.is_dir() {
            if let Some(m) = read(&f).filter(|m| m.id == plugin_id) {
                return Ok((f, m));
            }
        }
    }
    Err(Error::not_found(format!("plugin '{plugin_id}' not found")))
}

/// Read a plugin's script file by name (as listed in PluginInfo.scripts).
pub fn read_plugin_script(
    dir: &Path,
    plugin_id: &str,
    script: &str,
) -> crate::error::Result<String> {
    let (folder, manifest) = find_plugin_folder(dir, plugin_id)?;
    if !manifest.scripts.iter().any(|s| s == script) {
        return Err(Error::not_found(format!(
            "script '{script}' is not listed by plugin '{plugin_id}'"
        )));
    }
    read_plugin_file(&folder, script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_paths() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ok.js"), "1").unwrap();
        assert!(resolve_inside(dir.path(), "ok.js").is_ok());
        for bad in [
            "../x.js",
            "/etc/passwd",
            "a/../ok.js",
            "./ok.js",
            "",
            "C:\\x",
            "a\\..\\b",
            "sub/../../x",
        ] {
            assert!(resolve_inside(dir.path(), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ids() {
        assert!(validate_id("demo-sensor.v2_x").is_ok());
        for bad in ["", "a/b", "..", ".hidden", "a b", "ü"] {
            assert!(validate_id(bad).is_err(), "{bad}");
        }
    }
}
