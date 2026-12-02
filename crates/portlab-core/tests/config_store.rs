//! ConfigStore: data dir layout, settings, device profiles, corruption handling.

use portlab_core::config::ConfigStore;
use portlab_core::{
    AppSettings, DeviceKey, DeviceProfile, ErrorCode, Framing, Parity, PortInfo, PortKind,
    SerialConfig, Theme, ViewSettings,
};
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn key(vid: Option<u16>, pid: Option<u16>, serial: Option<&str>, port: Option<&str>) -> DeviceKey {
    DeviceKey {
        vid,
        pid,
        serial_number: serial.map(Into::into),
        port: port.map(Into::into),
    }
}

fn profile(k: DeviceKey, baud: u32, last_used: u64) -> DeviceProfile {
    DeviceProfile {
        serial: SerialConfig {
            port: k.port.clone().unwrap_or_default(),
            baud,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: Default::default(),
            dtr: None,
            rts: None,
        },
        key: k,
        framing: Framing::Timeout { ms: 20 },
        view: ViewSettings::default(),
        last_used,
    }
}

fn corrupt_files(dir: &Path, prefix: &str) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(&format!("{prefix}.corrupt-")))
        .collect()
}

#[test]
fn creates_layout() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("nested/portlab");
    let store = ConfigStore::new(dir.clone()).unwrap();
    assert_eq!(store.dir(), dir.as_path());
    assert_eq!(store.plugins_dir(), dir.join("plugins"));
    assert_eq!(store.workspaces_dir(), dir.join("workspaces"));
    assert!(store.plugins_dir().is_dir());
    assert!(store.workspaces_dir().is_dir());
    assert_eq!(store.load_settings(), AppSettings::default());
    assert!(store.list_profiles().is_empty());
}

#[test]
fn settings_roundtrip_and_persist() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    let s = AppSettings {
        theme: Theme::Dark,
        language: "en".into(),
        max_log_frames: 5000,
        font_size: 15,
        last_workspace: Some("/tmp/lab.portlab.json".into()),
        ..AppSettings::default()
    };
    store.save_settings(&s).unwrap();
    assert_eq!(store.load_settings(), s);
    // No temp files left behind.
    let leftovers: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty());
    // Reopen.
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert_eq!(store.load_settings(), s);
    // File is camelCase JSON.
    let text = fs::read_to_string(tmp.path().join("settings.json")).unwrap();
    assert!(text.contains("\"maxLogFrames\": 5000"), "{text}");
}

#[test]
fn settings_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    let bad = AppSettings {
        max_log_frames: 0,
        ..AppSettings::default()
    };
    assert_eq!(
        store.save_settings(&bad).unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    let bad = AppSettings {
        font_size: 0,
        ..AppSettings::default()
    };
    assert_eq!(
        store.save_settings(&bad).unwrap_err().code,
        ErrorCode::InvalidConfig
    );
    assert_eq!(store.load_settings(), AppSettings::default());
}

#[test]
fn corrupt_settings_are_quarantined() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("settings.json"), b"{ this is not json").unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert_eq!(store.load_settings(), AppSettings::default());
    assert_eq!(corrupt_files(tmp.path(), "settings.json").len(), 1);
    assert!(!tmp.path().join("settings.json").exists());
    // Saving works afterwards.
    store.save_settings(&AppSettings::default()).unwrap();
    assert!(tmp.path().join("settings.json").exists());
}

#[test]
fn partially_bad_settings_keep_good_fields() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("settings.json"),
        "\u{feff}{\"theme\":\"dark\",\"language\":\"en\",\"fontSize\":\"big\",\"maxLogFrames\":1}",
    )
    .unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    let s = store.load_settings();
    assert_eq!(s.theme, Theme::Dark);
    assert_eq!(s.language, "en");
    assert_eq!(s.font_size, AppSettings::default().font_size);
    assert_eq!(s.max_log_frames, 100, "clamped into range");
    assert_eq!(corrupt_files(tmp.path(), "settings.json").len(), 1);
    // The cleaned file was rewritten and loads cleanly.
    let again = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert_eq!(again.load_settings(), s);
    assert_eq!(corrupt_files(tmp.path(), "settings.json").len(), 1);
}

#[test]
fn partial_settings_file_uses_defaults() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("settings.json"), r#"{"language":"en"}"#).unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    let s = store.load_settings();
    assert_eq!(s.language, "en");
    assert_eq!(s.max_log_frames, AppSettings::default().max_log_frames);
    assert!(corrupt_files(tmp.path(), "settings.json").is_empty());
}

#[test]
fn profiles_best_match_and_replace() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    let esp = key(
        Some(0x10C4),
        Some(0xEA60),
        Some("0001"),
        Some("/dev/cu.usbserial-0001"),
    );
    store
        .save_profile(profile(esp.clone(), 115200, 100))
        .unwrap();
    let ch340 = key(Some(0x1A86), Some(0x7523), None, Some("COM3"));
    store
        .save_profile(profile(ch340.clone(), 9600, 200))
        .unwrap();
    let pci = key(None, None, None, Some("COM1"));
    store.save_profile(profile(pci.clone(), 4800, 300)).unwrap();

    // Exact.
    assert_eq!(store.get_profile(&esp).unwrap().serial.baud, 115200);
    // Same model, other serial, other port → vid+pid tier.
    let other = key(
        Some(0x10C4),
        Some(0xEA60),
        Some("9999"),
        Some("/dev/cu.usbserial-9"),
    );
    assert_eq!(store.get_profile(&other).unwrap().serial.baud, 115200);
    // CH340 moved to COM5.
    let moved = key(Some(0x1A86), Some(0x7523), None, Some("COM5"));
    assert_eq!(store.get_profile(&moved).unwrap().serial.baud, 9600);
    // Port only.
    assert_eq!(
        store
            .get_profile(&key(None, None, None, Some("COM1")))
            .unwrap()
            .serial
            .baud,
        4800
    );
    // Unknown.
    assert!(store
        .get_profile(&key(Some(1), Some(1), None, Some("COM3")))
        .is_none());

    // Replace by identity (same serial, different port string) keeps one entry.
    let esp_new_port = key(
        Some(0x10C4),
        Some(0xEA60),
        Some("0001"),
        Some("/dev/cu.usbserial-77"),
    );
    store
        .save_profile(profile(esp_new_port, 230400, 400))
        .unwrap();
    assert_eq!(store.list_profiles().len(), 3);
    assert_eq!(store.get_profile(&esp).unwrap().serial.baud, 230400);
    // Most recent first.
    let order: Vec<u32> = store
        .list_profiles()
        .iter()
        .map(|p| p.serial.baud)
        .collect();
    assert_eq!(order, vec![230400, 4800, 9600]);

    // Persisted.
    let reopened = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert_eq!(reopened.list_profiles(), store.list_profiles());

    // Delete (idempotent).
    store.delete_profile(&pci).unwrap();
    store.delete_profile(&pci).unwrap();
    assert!(store
        .get_profile(&key(None, None, None, Some("COM1")))
        .is_none());
    assert_eq!(store.list_profiles().len(), 2);
}

#[test]
fn profile_validation_and_timestamps() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    let e = store
        .save_profile(profile(key(None, None, Some("x"), Some("  ")), 9600, 1))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidInput);
    store
        .save_profile(profile(key(None, None, None, Some("COM9")), 9600, 0))
        .unwrap();
    assert!(store.list_profiles()[0].last_used > 0);
}

#[test]
fn profiles_lru_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    for i in 0..210u64 {
        let port = format!("COM{i}");
        store
            .save_profile(profile(key(None, None, None, Some(&port)), 9600, 1000 + i))
            .unwrap();
    }
    let all = store.list_profiles();
    assert_eq!(all.len(), 200);
    // The 10 oldest were dropped.
    assert!(store
        .get_profile(&key(None, None, None, Some("COM0")))
        .is_none());
    assert!(store
        .get_profile(&key(None, None, None, Some("COM9")))
        .is_none());
    assert!(store
        .get_profile(&key(None, None, None, Some("COM10")))
        .is_some());
    assert_eq!(all[0].key.port.as_deref(), Some("COM209"));
}

#[test]
fn corrupt_profiles_are_quarantined_or_salvaged() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("profiles.json"), b"\x00\xff garbage").unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert!(store.list_profiles().is_empty());
    assert_eq!(corrupt_files(tmp.path(), "profiles.json").len(), 1);

    // Valid array with one bad entry: the good one survives.
    let tmp = tempfile::tempdir().unwrap();
    let good = profile(key(None, None, None, Some("COM4")), 19200, 5);
    let text = serde_json::to_string(&serde_json::json!([good, {"key": 42}])).unwrap();
    fs::write(tmp.path().join("profiles.json"), text).unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert_eq!(store.list_profiles(), vec![good]);
    assert_eq!(corrupt_files(tmp.path(), "profiles.json").len(), 1);

    // Wrong top-level type.
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("profiles.json"), b"{\"a\":1}").unwrap();
    let store = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert!(store.list_profiles().is_empty());
    assert_eq!(corrupt_files(tmp.path(), "profiles.json").len(), 1);
}

#[test]
fn concurrent_saves_are_consistent() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Arc::new(ConfigStore::new(tmp.path().to_path_buf()).unwrap());
    let threads: Vec<_> = (0..4u64)
        .map(|t| {
            let store = store.clone();
            std::thread::spawn(move || {
                for i in 0..15u64 {
                    let port = format!("T{t}-{i}");
                    store
                        .save_profile(profile(
                            key(None, None, None, Some(&port)),
                            9600,
                            1 + t * 100 + i,
                        ))
                        .unwrap();
                    if i % 5 == 0 {
                        store.save_settings(&AppSettings::default()).unwrap();
                    }
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(store.list_profiles().len(), 60);
    let reopened = ConfigStore::new(tmp.path().to_path_buf()).unwrap();
    assert_eq!(reopened.list_profiles().len(), 60);
}

// ── port aliases ──

fn akey(vid: Option<u16>, pid: Option<u16>, serial: Option<&str>, port: &str) -> DeviceKey {
    DeviceKey {
        vid,
        pid,
        serial_number: serial.map(str::to_string),
        port: Some(port.to_string()),
    }
}

fn port_info(name: &str, vid: Option<u16>, pid: Option<u16>, serial: Option<&str>) -> PortInfo {
    PortInfo {
        name: name.into(),
        kind: PortKind::Usb,
        vid,
        pid,
        serial_number: serial.map(str::to_string),
        manufacturer: None,
        product: None,
        friendly_name: name.into(),
        chip: None,
        alias: None,
        alias_note: None,
    }
}

#[test]
fn alias_with_serial_follows_the_device_to_another_port() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(dir.path().to_path_buf()).unwrap();
    store
        .set_alias(
            &akey(Some(0x10c4), Some(0xea60), Some("A1"), "COM3"),
            Some("Bench PLC"),
            Some("left rack"),
        )
        .unwrap();
    let mut ports = vec![
        port_info("COM7", Some(0x10c4), Some(0xea60), Some("A1")),
        port_info("COM8", Some(0x10c4), Some(0xea60), Some("B2")),
    ];
    store.apply_aliases(&mut ports);
    assert_eq!(ports[0].alias.as_deref(), Some("Bench PLC"));
    assert_eq!(ports[0].alias_note.as_deref(), Some("left rack"));
    assert_eq!(
        ports[1].alias, None,
        "another adapter of the same model must not get the name"
    );
}

#[test]
fn alias_without_serial_is_tied_to_model_and_port() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(dir.path().to_path_buf()).unwrap();
    store
        .set_alias(
            &akey(Some(0x1a86), Some(0x7523), None, "COM5"),
            Some("GPS"),
            None,
        )
        .unwrap();
    let mut ports = vec![
        port_info("COM5", Some(0x1a86), Some(0x7523), None),
        port_info("COM6", Some(0x1a86), Some(0x7523), None),
        port_info("COM5", Some(0x0403), Some(0x6001), None),
    ];
    store.apply_aliases(&mut ports);
    assert_eq!(ports[0].alias.as_deref(), Some("GPS"));
    assert_eq!(ports[1].alias, None);
    assert_eq!(
        ports[2].alias, None,
        "a different chip on the same port is another device"
    );
}

#[test]
fn alias_rename_remove_validate_and_persist() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = ConfigStore::new(dir.path().to_path_buf()).unwrap();
        let k = akey(None, None, None, "/dev/ttys004");
        store.set_alias(&k, Some("  Modem  "), None).unwrap();
        assert_eq!(store.get_alias(&k).unwrap().name, "Modem");
        store.set_alias(&k, Some("Modem 2"), None).unwrap();
        assert_eq!(store.list_aliases().len(), 1, "renaming replaces");
        assert!(store.set_alias(&k, Some(&"x".repeat(65)), None).is_err());
        assert!(store.set_alias(&k, Some("bad\nname"), None).is_err());
        store
            .set_alias(&akey(None, None, None, "COM9"), Some("Scale"), None)
            .unwrap();
        store
            .set_alias(&akey(None, None, None, "COM9"), Some(""), None)
            .unwrap();
        assert!(
            store.get_alias(&akey(None, None, None, "COM9")).is_none(),
            "empty name removes"
        );
    }
    let store = ConfigStore::new(dir.path().to_path_buf()).unwrap();
    assert_eq!(
        store
            .get_alias(&akey(None, None, None, "/dev/ttys004"))
            .unwrap()
            .name,
        "Modem 2"
    );
}
