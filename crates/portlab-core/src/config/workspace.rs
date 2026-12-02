use super::fsutil::{atomic_write, io_error, strip_bom};
use crate::error::{Error, Result};
use crate::types::{Workspace, WORKSPACE_SCHEMA};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::path::Path;

/// File extension of workspace files (including the leading dot).
pub const WORKSPACE_EXT: &str = ".portlab.json";

/// Name used when a workspace file has none and no file name is available.
const DEFAULT_NAME: &str = "Workspace";

/// Workspace files larger than this are rejected (they are a few KB normally).
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Read + migrate a `.portlab.json` workspace file.
///
/// A missing `name` is taken from the file name ("lab.portlab.json" → "lab").
/// Errors: I/O errors keep their code (NotFound, PermissionDenied...); invalid
/// JSON, wrong field types or a newer schema → `InvalidConfig` with the file
/// name, the JSON position or the offending field in the message.
pub fn load_workspace(path: &Path) -> Result<Workspace> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(e, path))?;
    if meta.is_dir() {
        return Err(Error::invalid_input(format!(
            "{} is a folder, not a workspace file",
            path.display()
        )));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(Error::invalid_config(format!(
            "{}: file is too large to be a workspace ({} bytes)",
            path.display(),
            meta.len()
        )));
    }
    let bytes = std::fs::read(path).map_err(|e| io_error(e, path))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::invalid_config(format!("{}: not a UTF-8 text file", path.display())))?;
    let mut value: Value = serde_json::from_str(strip_bom(&text)).map_err(|e| {
        Error::invalid_config(format!(
            "{}: not a valid workspace file (JSON error at line {}, column {}: {})",
            path.display(),
            e.line(),
            e.column(),
            e
        ))
    })?;
    if let Value::Object(obj) = &mut value {
        let has_name = obj
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if !has_name {
            if let Some(stem) = name_from_path(path) {
                obj.insert("name".into(), Value::String(stem));
            }
        }
    }
    migrate(value).map_err(|e| Error::new(e.code, format!("{}: {}", path.display(), e.message)))
}

/// Pretty-printed JSON, atomic write. Always writes the current `WORKSPACE_SCHEMA`.
///
/// Creates the parent folder if needed. The extension is not enforced; Save
/// dialogs should suggest [`WORKSPACE_EXT`].
pub fn save_workspace(path: &Path, ws: &Workspace) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| io_error(e, parent))?;
    }
    let mut ws = ws.clone();
    ws.schema = WORKSPACE_SCHEMA;
    let mut text = serde_json::to_string_pretty(&ws)
        .map_err(|e| Error::other(format!("serialize workspace: {e}")))?;
    text.push('\n');
    atomic_write(path, text.as_bytes())
}

/// Upgrade any older/partial JSON to the current schema. Files without `schema`
/// are treated as schema 1. Files with a newer schema than supported → InvalidConfig.
///
/// Missing or `null` fields get their defaults; unknown fields are ignored.
/// A field with the wrong type is an error naming the field (e.g.
/// "`macros[2]`: missing field `payload`") rather than silently dropping data.
pub fn migrate(value: Value) -> Result<Workspace> {
    let Value::Object(mut obj) = value else {
        return Err(Error::invalid_config(
            "not a PortLab workspace (expected a JSON object)",
        ));
    };
    let schema = match obj.get("schema") {
        None | Some(Value::Null) => 1,
        Some(v) => match v.as_u64() {
            Some(n) if n >= 1 => n,
            _ => {
                return Err(Error::invalid_config(format!(
                    "invalid workspace schema {v}"
                )))
            }
        },
    };
    if schema > u64::from(WORKSPACE_SCHEMA) {
        return Err(Error::invalid_config(format!(
            "this workspace was saved by a newer version of PortLab (schema {schema}; \
             this version supports up to {WORKSPACE_SCHEMA}). Please update PortLab to open it."
        )));
    }
    // Step-wise upgrades: schema N → N+1. None exist yet (current = 1).
    for from in schema..u64::from(WORKSPACE_SCHEMA) {
        upgrade_step(from, &mut obj)?;
    }

    let name = match obj.remove("name") {
        Some(Value::String(s)) if !s.trim().is_empty() => s,
        None | Some(Value::Null) | Some(Value::String(_)) => DEFAULT_NAME.to_string(),
        Some(other) => {
            return Err(Error::invalid_config(format!(
                "`name` must be a string, found {other}"
            )))
        }
    };
    Ok(Workspace {
        schema: WORKSPACE_SCHEMA,
        name,
        description: take(&mut obj, "description")?,
        sessions: take_list(&mut obj, "sessions")?,
        macros: take_list(&mut obj, "macros")?,
        highlights: take_list(&mut obj, "highlights")?,
        auto_responses: take_list(&mut obj, "autoResponses")?,
        decoders: take_list(&mut obj, "decoders")?,
        layout: obj.remove("layout").unwrap_or(Value::Null),
    })
}

/// Upgrades the raw object from schema `from` to `from + 1`.
fn upgrade_step(from: u64, _obj: &mut Map<String, Value>) -> Result<()> {
    Err(Error::invalid_config(format!(
        "no migration from workspace schema {from}"
    )))
}

fn take<T: DeserializeOwned + Default>(obj: &mut Map<String, Value>, key: &str) -> Result<T> {
    match obj.remove(key) {
        None | Some(Value::Null) => Ok(T::default()),
        Some(v) => {
            serde_json::from_value(v).map_err(|e| Error::invalid_config(format!("`{key}`: {e}")))
        }
    }
}

fn take_list<T: DeserializeOwned>(obj: &mut Map<String, Value>, key: &str) -> Result<Vec<T>> {
    match obj.remove(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                serde_json::from_value(v)
                    .map_err(|e| Error::invalid_config(format!("`{key}[{i}]`: {e}")))
            })
            .collect(),
        Some(other) => Err(Error::invalid_config(format!(
            "`{key}` must be a list, found {}",
            json_type(&other)
        ))),
    }
}

fn json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// "lab.portlab.json" → "lab", "foo.json" → "foo".
fn name_from_path(path: &Path) -> Option<String> {
    let file = path.file_name()?.to_string_lossy().into_owned();
    let stem = file
        .strip_suffix(WORKSPACE_EXT)
        .or_else(|| file.strip_suffix(".json"))
        .unwrap_or(&file)
        .trim()
        .to_string();
    (!stem.is_empty()).then_some(stem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ErrorCode;
    use serde_json::json;

    #[test]
    fn minimal_and_partial() {
        let ws = migrate(json!({})).unwrap();
        assert_eq!(ws.schema, WORKSPACE_SCHEMA);
        assert_eq!(ws.name, DEFAULT_NAME);
        assert!(ws.sessions.is_empty() && ws.macros.is_empty());
        assert_eq!(ws.layout, Value::Null);

        let ws = migrate(json!({"name": "Lab", "macros": null, "decoders": ["nmea"], "extra": 1}))
            .unwrap();
        assert_eq!(ws.name, "Lab");
        assert_eq!(ws.decoders, vec!["nmea".to_string()]);
    }

    #[test]
    fn schema_checks() {
        assert!(migrate(json!({"schema": 1, "name": "x"})).is_ok());
        let e = migrate(json!({"schema": 99, "name": "x"})).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidConfig);
        assert!(e.message.contains("newer version"), "{}", e.message);
        assert!(migrate(json!({"schema": "1"})).is_err());
        assert!(migrate(json!({"schema": 0})).is_err());
        assert!(migrate(json!([1, 2])).is_err());
    }

    #[test]
    fn errors_name_the_field() {
        let e = migrate(
            json!({"macros": [{"id": "a", "label": "A", "payload": {"data": "x"}}, {"id": "b"}]}),
        )
        .unwrap_err();
        assert!(e.message.contains("`macros[1]`"), "{}", e.message);
        let e = migrate(json!({"highlights": "nope"})).unwrap_err();
        assert!(e.message.contains("must be a list"), "{}", e.message);
    }

    #[test]
    fn names_from_paths() {
        assert_eq!(
            name_from_path(Path::new("/a/lab.portlab.json")).as_deref(),
            Some("lab")
        );
        assert_eq!(name_from_path(Path::new("x.json")).as_deref(), Some("x"));
        assert_eq!(name_from_path(Path::new("/")), None);
    }
}
