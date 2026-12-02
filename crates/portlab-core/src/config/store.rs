use super::fsutil::{atomic_write, io_error, quarantine, strip_bom};
use crate::error::{Error, Result};
use crate::types::{
    now_us, AppSettings, DeviceKey, DeviceProfile, PortAlias, PortInfo, StartupSession,
};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const SETTINGS_FILE: &str = "settings.json";
const PROFILES_FILE: &str = "profiles.json";
const ALIASES_FILE: &str = "aliases.json";
const STARTUP_FILE: &str = "startup.json";
/// Longest accepted port alias / note (characters).
pub const MAX_ALIAS_LEN: usize = 64;
pub const MAX_ALIAS_NOTE_LEN: usize = 500;
const PLUGINS_DIR: &str = "plugins";
const WORKSPACES_DIR: &str = "workspaces";

/// Maximum number of remembered device profiles (least recently used dropped).
pub const MAX_PROFILES: usize = 200;

/// Accepted range for `AppSettings::max_log_frames`.
pub const LOG_FRAMES_RANGE: std::ops::RangeInclusive<usize> = 100..=10_000_000;
/// Accepted range for `AppSettings::font_size`.
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<u8> = 6..=72;

/// Persistent app data. All writes are atomic (write temp file + rename).
/// Corrupt files are renamed to `*.corrupt-<ts>` and defaults are used.
///
/// Thread-safe: every method takes `&self`; settings and profiles are cached in
/// memory behind mutexes, and each write holds the lock while the file is
/// replaced, so concurrent saves are serialised.
pub struct ConfigStore {
    dir: PathBuf,
    settings: Mutex<AppSettings>,
    /// Sorted by `last_used`, most recent first.
    profiles: Mutex<Vec<DeviceProfile>>,
    aliases: Mutex<Vec<PortAlias>>,
    /// Sessions opened automatically when PortLab starts, in the user's order.
    startup: Mutex<Vec<StartupSession>>,
}

impl ConfigStore {
    /// Creates `dir` (and subfolders) if missing.
    ///
    /// Loads `settings.json` and `profiles.json` immediately. Unreadable JSON is
    /// quarantined (`*.corrupt-<ts>`); a structurally valid file with a few bad
    /// fields/entries keeps everything that still parses (the original is
    /// quarantined and the cleaned file rewritten).
    pub fn new(dir: PathBuf) -> Result<Self> {
        for d in [dir.clone(), dir.join(PLUGINS_DIR), dir.join(WORKSPACES_DIR)] {
            fs::create_dir_all(&d).map_err(|e| io_error(e, &d))?;
        }
        let settings = load_settings_file(&dir.join(SETTINGS_FILE));
        let profiles = load_profiles_file(&dir.join(PROFILES_FILE));
        let aliases = load_aliases_file(&dir.join(ALIASES_FILE));
        let startup = load_startup_file(&dir.join(STARTUP_FILE));
        Ok(Self {
            dir,
            settings: Mutex::new(settings),
            profiles: Mutex::new(profiles),
            aliases: Mutex::new(aliases),
            startup: Mutex::new(startup),
        })
    }

    /// The data directory passed to [`ConfigStore::new`].
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `<dir>/plugins`, one sub-folder per plugin.
    pub fn plugins_dir(&self) -> PathBuf {
        self.dir.join(PLUGINS_DIR)
    }

    /// `<dir>/workspaces`, default folder for workspace Save/Open dialogs.
    pub fn workspaces_dir(&self) -> PathBuf {
        self.dir.join(WORKSPACES_DIR)
    }

    /// Current settings (defaults if the file was missing or corrupt).
    pub fn load_settings(&self) -> AppSettings {
        self.settings.lock().clone()
    }

    /// Validates and persists `s`. Out-of-range values → `InvalidConfig`.
    pub fn save_settings(&self, s: &AppSettings) -> Result<()> {
        validate_settings(s)?;
        let mut cache = self.settings.lock();
        write_json(&self.dir.join(SETTINGS_FILE), s)?;
        *cache = s.clone();
        Ok(())
    }

    /// Best match: exact vid+pid+serial, then vid+pid, then port name.
    ///
    /// A port-name match is only used when the key or the stored profile has no
    /// vid/pid, so a different USB device that now owns the same COM number does
    /// not inherit another device's settings. Ties go to the most recently used.
    pub fn get_profile(&self, key: &DeviceKey) -> Option<DeviceProfile> {
        let key = normalize_key(key);
        let profiles = self.profiles.lock();
        best_match(&profiles, &key).cloned()
    }

    /// Insert or replace (by key). Keeps at most 200 profiles (LRU by last_used).
    ///
    /// Identity: vid+pid+serial when the device has a serial number, otherwise
    /// vid+pid+port, otherwise the port name alone. `last_used == 0` is replaced
    /// by the current time. An empty key → `InvalidInput`.
    pub fn save_profile(&self, p: DeviceProfile) -> Result<()> {
        let mut p = p;
        p.key = normalize_key(&p.key);
        if p.key.vid.is_none() && p.key.pid.is_none() && p.key.port.is_none() {
            return Err(Error::invalid_input(
                "device profile needs a vid/pid or a port name",
            ));
        }
        if p.last_used == 0 {
            p.last_used = now_us();
        }
        let mut cache = self.profiles.lock();
        let id = Identity::of(&p.key);
        let mut next: Vec<DeviceProfile> = cache
            .iter()
            .filter(|q| Identity::of(&q.key) != id)
            .cloned()
            .collect();
        next.push(p);
        sort_and_cap(&mut next);
        write_json(&self.dir.join(PROFILES_FILE), &next)?;
        *cache = next;
        Ok(())
    }

    /// All profiles, most recently used first.
    pub fn list_profiles(&self) -> Vec<DeviceProfile> {
        self.profiles.lock().clone()
    }

    /// Removes the profile with the same identity as `key` (see
    /// [`ConfigStore::save_profile`]). Deleting a missing profile is not an error.
    pub fn delete_profile(&self, key: &DeviceKey) -> Result<()> {
        let id = Identity::of(&normalize_key(key));
        let mut cache = self.profiles.lock();
        if !cache.iter().any(|q| Identity::of(&q.key) == id) {
            return Ok(());
        }
        let next: Vec<DeviceProfile> = cache
            .iter()
            .filter(|q| Identity::of(&q.key) != id)
            .cloned()
            .collect();
        write_json(&self.dir.join(PROFILES_FILE), &next)?;
        *cache = next;
        Ok(())
    }

    // ── startup sessions ──

    /// Every startup entry (enabled or not), in the saved order.
    pub fn list_startup(&self) -> Vec<StartupSession> {
        self.startup.lock().clone()
    }

    /// Inserts `entry`, or replaces the entry with the same id (keeping its place).
    /// An empty id → `InvalidInput`.
    pub fn save_startup(&self, entry: StartupSession) -> Result<()> {
        let mut entry = entry;
        entry.id = entry.id.trim().to_string();
        if entry.id.is_empty() {
            return Err(Error::invalid_input("startup session id is empty"));
        }
        let mut cache = self.startup.lock();
        let mut next = cache.clone();
        match next.iter_mut().find(|e| e.id == entry.id) {
            Some(slot) => *slot = entry,
            None => next.push(entry),
        }
        write_json(&self.dir.join(STARTUP_FILE), &next)?;
        *cache = next;
        Ok(())
    }

    /// Removes the entry with this id. Returns whether it existed (a missing id is
    /// not an error).
    pub fn remove_startup(&self, id: &str) -> Result<bool> {
        let id = id.trim();
        let mut cache = self.startup.lock();
        if !cache.iter().any(|e| e.id == id) {
            return Ok(false);
        }
        let next: Vec<StartupSession> = cache.iter().filter(|e| e.id != id).cloned().collect();
        write_json(&self.dir.join(STARTUP_FILE), &next)?;
        *cache = next;
        Ok(true)
    }

    // ── port aliases ──

    /// The alias for this device, using the strict rules documented on [`PortAlias`].
    pub fn get_alias(&self, key: &DeviceKey) -> Option<PortAlias> {
        let key = normalize_key(key);
        let id = Identity::of(&key);
        self.aliases
            .lock()
            .iter()
            .find(|a| alias_matches(&a.key, &id))
            .cloned()
    }

    /// Fill `alias`/`alias_note` of every port from the stored aliases.
    pub fn apply_aliases(&self, ports: &mut [PortInfo]) {
        let aliases = self.aliases.lock();
        for p in ports {
            let key = normalize_key(&p.device_key());
            let id = Identity::of(&key);
            match aliases.iter().find(|a| alias_matches(&a.key, &id)) {
                Some(a) => {
                    p.alias = Some(a.name.clone());
                    p.alias_note = a.note.clone();
                }
                None => {
                    p.alias = None;
                    p.alias_note = None;
                }
            }
        }
    }

    /// Set (or, with an empty/None `name`, remove) the alias of a device.
    /// Returns the stored alias, or None when it was removed.
    pub fn set_alias(
        &self,
        key: &DeviceKey,
        name: Option<&str>,
        note: Option<&str>,
    ) -> Result<Option<PortAlias>> {
        let key = normalize_key(key);
        if key.vid.is_none() && key.pid.is_none() && key.port.is_none() {
            return Err(Error::invalid_input(
                "a port alias needs a port name or USB ids",
            ));
        }
        let name = name.map(str::trim).filter(|s| !s.is_empty());
        let note = note.map(str::trim).filter(|s| !s.is_empty());
        if let Some(n) = name {
            if n.chars().count() > MAX_ALIAS_LEN {
                return Err(Error::invalid_input(format!(
                    "name is longer than {MAX_ALIAS_LEN} characters"
                )));
            }
            if n.chars().any(char::is_control) {
                return Err(Error::invalid_input("name contains control characters"));
            }
        }
        if note.is_some_and(|n| n.chars().count() > MAX_ALIAS_NOTE_LEN) {
            return Err(Error::invalid_input(format!(
                "note is longer than {MAX_ALIAS_NOTE_LEN} characters"
            )));
        }
        let id = Identity::of(&key);
        let mut cache = self.aliases.lock();
        let mut next: Vec<PortAlias> = cache
            .iter()
            .filter(|a| Identity::of(&a.key) != id)
            .cloned()
            .collect();
        let stored = name.map(|n| PortAlias {
            key: key.clone(),
            name: n.to_string(),
            note: note.map(str::to_string),
            updated: now_us(),
        });
        if let Some(a) = &stored {
            next.insert(0, a.clone());
        }
        write_json(&self.dir.join(ALIASES_FILE), &next)?;
        *cache = next;
        Ok(stored)
    }

    /// All aliases, most recently changed first.
    pub fn list_aliases(&self) -> Vec<PortAlias> {
        self.aliases.lock().clone()
    }
}

/// Strict alias matching (see [`PortAlias`]): never falls back to "same model".
fn alias_matches(stored: &DeviceKey, id: &Identity) -> bool {
    match id {
        // A serial number identifies the device on any port.
        Identity::Serial(..) => Identity::of(stored) == *id,
        // vid+pid without serial: same model on the same port.
        Identity::VidPidPort(..) => Identity::of(stored) == *id,
        // No USB ids: the port name is all we have.
        Identity::Port(port) => {
            port.is_some() && stored.vid.is_none() && stored.pid.is_none() && stored.port == *port
        }
    }
}

fn load_aliases_file(path: &Path) -> Vec<PortAlias> {
    let Some(value) = read_json_value(path) else {
        return Vec::new();
    };
    match value {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| match serde_json::from_value::<PortAlias>(v) {
                Ok(mut a) => {
                    a.key = normalize_key(&a.key);
                    let ok = !a.name.trim().is_empty();
                    ok.then_some(a)
                }
                Err(e) => {
                    tracing::warn!("aliases: dropping invalid entry: {e}");
                    None
                }
            })
            .collect(),
        _ => {
            tracing::warn!(
                "aliases: {} is not a JSON array; ignoring it",
                path.display()
            );
            Vec::new()
        }
    }
}

// ───────────────────────────── settings ─────────────────────────────

fn validate_settings(s: &AppSettings) -> Result<()> {
    if !LOG_FRAMES_RANGE.contains(&s.max_log_frames) {
        return Err(Error::invalid_config(format!(
            "maxLogFrames must be between {} and {}",
            LOG_FRAMES_RANGE.start(),
            LOG_FRAMES_RANGE.end()
        )));
    }
    if !FONT_SIZE_RANGE.contains(&s.font_size) {
        return Err(Error::invalid_config(format!(
            "fontSize must be between {} and {}",
            FONT_SIZE_RANGE.start(),
            FONT_SIZE_RANGE.end()
        )));
    }
    if s.language.trim().is_empty() {
        return Err(Error::invalid_config("language must not be empty"));
    }
    Ok(())
}

/// Clamps values loaded from disk into the accepted ranges.
fn sanitize_settings(mut s: AppSettings) -> AppSettings {
    s.max_log_frames = s
        .max_log_frames
        .clamp(*LOG_FRAMES_RANGE.start(), *LOG_FRAMES_RANGE.end());
    s.font_size = s
        .font_size
        .clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end());
    if s.language.trim().is_empty() {
        s.language = AppSettings::default().language;
    }
    s
}

fn load_settings_file(path: &Path) -> AppSettings {
    let Some(value) = read_json_value(path) else {
        return AppSettings::default();
    };
    let (settings, clean) = match value {
        Value::Object(map) => salvage_object::<AppSettings>(map, &AppSettings::default()),
        _ => (AppSettings::default(), false),
    };
    let settings = sanitize_settings(settings);
    if !clean {
        quarantine(path);
        // Keep what could be salvaged on disk too.
        if let Err(e) = write_json(path, &settings) {
            tracing::warn!("could not rewrite {}: {e}", path.display());
        }
    }
    settings
}

/// Deserializes `map` into `T`. If the whole object fails, keeps the fields that
/// individually deserialize on top of `defaults`. Returns `(value, clean)` where
/// `clean == false` means some fields were dropped.
fn salvage_object<T: DeserializeOwned + Serialize + Clone>(
    map: serde_json::Map<String, Value>,
    defaults: &T,
) -> (T, bool) {
    if let Ok(v) = serde_json::from_value::<T>(Value::Object(map.clone())) {
        return (v, true);
    }
    let mut base = match serde_json::to_value(defaults) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    for (k, v) in map {
        let mut trial = base.clone();
        trial.insert(k.clone(), v.clone());
        if serde_json::from_value::<T>(Value::Object(trial)).is_ok() {
            base.insert(k, v);
        } else {
            tracing::warn!("settings: dropping invalid field `{k}`");
        }
    }
    let value =
        serde_json::from_value::<T>(Value::Object(base)).unwrap_or_else(|_| defaults.clone());
    (value, false)
}

// ───────────────────────────── profiles ─────────────────────────────

/// Invalid entries are dropped (the original file is kept as `*.corrupt-<ts>`).
fn load_startup_file(path: &Path) -> Vec<StartupSession> {
    let Some(value) = read_json_value(path) else {
        return Vec::new();
    };
    let Value::Array(items) = value else {
        quarantine(path);
        return Vec::new();
    };
    let total = items.len();
    let mut seen = std::collections::HashSet::new();
    let entries: Vec<StartupSession> = items
        .into_iter()
        .filter_map(|v| match serde_json::from_value::<StartupSession>(v) {
            Ok(e) if !e.id.trim().is_empty() && seen.insert(e.id.clone()) => Some(e),
            Ok(e) => {
                tracing::warn!("startup: dropping entry with empty/duplicate id {:?}", e.id);
                None
            }
            Err(e) => {
                tracing::warn!("startup: dropping invalid entry: {e}");
                None
            }
        })
        .collect();
    if entries.len() != total {
        quarantine(path);
        if let Err(e) = write_json(path, &entries) {
            tracing::warn!("could not rewrite {}: {e}", path.display());
        }
    }
    entries
}

fn load_profiles_file(path: &Path) -> Vec<DeviceProfile> {
    let Some(value) = read_json_value(path) else {
        return Vec::new();
    };
    let Value::Array(items) = value else {
        quarantine(path);
        return Vec::new();
    };
    let total = items.len();
    let mut profiles: Vec<DeviceProfile> = items
        .into_iter()
        .filter_map(|v| match serde_json::from_value::<DeviceProfile>(v) {
            Ok(mut p) => {
                p.key = normalize_key(&p.key);
                Some(p)
            }
            Err(e) => {
                tracing::warn!("profiles: dropping invalid entry: {e}");
                None
            }
        })
        .collect();
    let valid = profiles.len();
    sort_and_cap(&mut profiles);
    if valid != total {
        quarantine(path);
        if let Err(e) = write_json(path, &profiles) {
            tracing::warn!("could not rewrite {}: {e}", path.display());
        }
    }
    profiles
}

fn sort_and_cap(v: &mut Vec<DeviceProfile>) {
    v.sort_by_key(|p| std::cmp::Reverse(p.last_used));
    v.truncate(MAX_PROFILES);
}

fn norm_str(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn normalize_key(k: &DeviceKey) -> DeviceKey {
    DeviceKey {
        vid: k.vid,
        pid: k.pid,
        serial_number: norm_str(&k.serial_number),
        port: norm_str(&k.port),
    }
}

/// What makes two profile keys "the same device" for insert/replace/delete.
#[derive(PartialEq, Eq)]
enum Identity {
    Serial(u16, u16, String),
    VidPidPort(u16, u16, Option<String>),
    Port(Option<String>),
}

impl Identity {
    fn of(k: &DeviceKey) -> Self {
        match (k.vid, k.pid, &k.serial_number) {
            (Some(v), Some(p), Some(s)) => Identity::Serial(v, p, s.clone()),
            (Some(v), Some(p), None) => Identity::VidPidPort(v, p, k.port.clone()),
            _ => Identity::Port(k.port.clone()),
        }
    }
}

fn best_match<'a>(profiles: &'a [DeviceProfile], key: &DeviceKey) -> Option<&'a DeviceProfile> {
    // `profiles` is sorted most recent first, so `find` returns the most recent.
    if let (Some(v), Some(p)) = (key.vid, key.pid) {
        if let Some(serial) = &key.serial_number {
            let exact = profiles.iter().find(|q| {
                q.key.vid == Some(v)
                    && q.key.pid == Some(p)
                    && q.key.serial_number.as_ref() == Some(serial)
            });
            if exact.is_some() {
                return exact;
            }
        }
        let same_model = |q: &&DeviceProfile| q.key.vid == Some(v) && q.key.pid == Some(p);
        let by_port = key.port.as_ref().and_then(|port| {
            profiles
                .iter()
                .filter(same_model)
                .find(|q| q.key.port.as_ref() == Some(port))
        });
        if let Some(found) = by_port.or_else(|| profiles.iter().find(same_model)) {
            return Some(found);
        }
    }
    let port = key.port.as_ref()?;
    let key_has_ids = key.vid.is_some() && key.pid.is_some();
    profiles.iter().find(|q| {
        q.key.port.as_ref() == Some(port)
            && !(key_has_ids && q.key.vid.is_some() && q.key.pid.is_some())
    })
}

// ───────────────────────────── file helpers ─────────────────────────────

/// Reads and parses a JSON file. Missing file → `None`. Unreadable bytes or
/// invalid JSON → the file is quarantined and `None` is returned. Other I/O
/// errors (permissions...) are logged and `None` is returned without touching
/// the file.
fn read_json_value(path: &Path) -> Option<Value> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("cannot read {}: {e}; using defaults", path.display());
            return None;
        }
    };
    let parsed = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(strip_bom(s)).ok());
    if parsed.is_none() {
        quarantine(path);
    }
    parsed
}

fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)
        .map_err(|e| Error::other(format!("serialize {}: {e}", path.display())))?;
    text.push('\n');
    atomic_write(path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Framing, SerialConfig, ViewSettings};

    fn profile(
        vid: Option<u16>,
        pid: Option<u16>,
        serial: Option<&str>,
        port: &str,
        baud: u32,
        t: u64,
    ) -> DeviceProfile {
        DeviceProfile {
            key: DeviceKey {
                vid,
                pid,
                serial_number: serial.map(Into::into),
                port: Some(port.into()),
            },
            serial: SerialConfig {
                port: port.into(),
                baud,
                data_bits: 8,
                parity: Default::default(),
                stop_bits: 1,
                flow: Default::default(),
                dtr: None,
                rts: None,
            },
            framing: Framing::default(),
            view: ViewSettings::default(),
            last_used: t,
        }
    }

    #[test]
    fn best_match_tiers() {
        let mut v = vec![
            profile(Some(1), Some(2), Some("A"), "COM3", 9600, 10),
            profile(Some(1), Some(2), None, "COM4", 19200, 30),
            profile(None, None, None, "COM7", 57600, 5),
            profile(Some(9), Some(9), None, "COM8", 4800, 1),
        ];
        sort_and_cap(&mut v);
        let key = |vid, pid, s: Option<&str>, port: Option<&str>| DeviceKey {
            vid,
            pid,
            serial_number: s.map(Into::into),
            port: port.map(Into::into),
        };
        // Exact serial wins over the more recent vid+pid profile.
        let m = best_match(&v, &key(Some(1), Some(2), Some("A"), Some("COM9"))).unwrap();
        assert_eq!(m.serial.baud, 9600);
        // Unknown serial → vid+pid, preferring the same port.
        let m = best_match(&v, &key(Some(1), Some(2), Some("B"), Some("COM3"))).unwrap();
        assert_eq!(m.serial.baud, 9600);
        let m = best_match(&v, &key(Some(1), Some(2), Some("B"), None)).unwrap();
        assert_eq!(m.serial.baud, 19200);
        // Port only.
        let m = best_match(&v, &key(None, None, None, Some("COM7"))).unwrap();
        assert_eq!(m.serial.baud, 57600);
        // A USB key with other ids may use a port-only profile...
        let m = best_match(&v, &key(Some(5), Some(5), None, Some("COM7"))).unwrap();
        assert_eq!(m.serial.baud, 57600);
        // ...but not another USB device's profile on the same port.
        assert!(best_match(&v, &key(Some(5), Some(5), None, Some("COM8"))).is_none());
        assert!(best_match(&v, &key(None, None, None, None)).is_none());
    }

    #[test]
    fn salvage_keeps_good_fields() {
        let map = serde_json::json!({
            "theme": "dark",
            "language": "en",
            "fontSize": "huge",
            "maxLogFrames": 5000
        });
        let Value::Object(map) = map else {
            unreachable!()
        };
        let (s, clean) = salvage_object::<AppSettings>(map, &AppSettings::default());
        assert!(!clean);
        assert_eq!(s.language, "en");
        assert_eq!(s.theme, crate::types::Theme::Dark);
        assert_eq!(s.max_log_frames, 5000);
        assert_eq!(s.font_size, AppSettings::default().font_size);
    }
}
