//! Plugin loading: the shipped example plugin, broken plugins, path traversal.

use portlab_core::features::plugins::{load_plugins, read_plugin_script};
use portlab_core::features::DecoderRegistry;
use portlab_core::pipeline::checksum::crc16_modbus;
use portlab_core::ErrorCode;
use std::fs;
use std::path::{Path, PathBuf};

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins")
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

const GOOD_DECODER: &str =
    r#"{ "id": "good-dec", "name": "Good", "fields": [ { "name": "a", "type": "u8" } ] }"#;

#[test]
fn demo_plugin_loads() {
    let mut reg = DecoderRegistry::new();
    let (plugins, templates) = load_plugins(&examples_dir(), &mut reg);
    let demo = plugins
        .iter()
        .find(|p| p.id == "demo-sensor")
        .expect("demo plugin");
    assert_eq!(demo.error, None, "{demo:#?}");
    assert_eq!(demo.version, "1.0.0");
    assert_eq!(demo.decoders, vec!["demo-sensor"]);
    assert_eq!(demo.templates, vec!["demo-sensor-bench"]);
    assert_eq!(demo.scripts, vec!["scripts/selftest.js"]);

    let t = templates
        .iter()
        .find(|t| t.id == "demo-sensor-bench")
        .unwrap();
    assert_eq!(t.source, "demo-sensor");
    assert_eq!(t.workspace.decoders, vec!["demo-sensor"]);
    assert_eq!(t.workspace.macros.len(), 2);

    // The decoder works on a real frame: seq 7, 25.3 °C, 45 %, 3.30 V, OK.
    let mut frame = vec![0xAA, 0x55, 0x07, 0x00, 0xFD, 45, 0xE4, 0x0C, 0x00];
    frame.extend_from_slice(&crc16_modbus(&frame).to_le_bytes());
    let d = reg.decode("demo-sensor", &frame).unwrap();
    assert!(d.valid, "{d:#?}");
    let v = |n: &str| d.fields.iter().find(|f| f.name == n).unwrap().value.clone();
    assert_eq!(v("temperature"), "25.3 °C");
    assert_eq!(v("battery"), "3.30 V");
    assert_eq!(v("status"), "OK (0)");

    let script = read_plugin_script(&examples_dir(), "demo-sensor", "scripts/selftest.js").unwrap();
    assert!(script.contains("sendHex"));
}

#[test]
fn example_scripts_parse() {
    // Every shipped example must at least be syntactically valid JavaScript.
    let rt = rquickjs::Runtime::new().unwrap();
    let ctx = rquickjs::Context::full(&rt).unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = vec![dir.join("plugins/demo-sensor/scripts/selftest.js")];
    for e in fs::read_dir(dir.join("scripts")).unwrap() {
        files.push(e.unwrap().path());
    }
    assert!(files.len() >= 4);
    for f in files {
        let code = fs::read_to_string(&f).unwrap();
        // Wrap in a never-called function: compiles without running.
        let wrapped = format!("(function () {{\n{code}\n}});");
        ctx.with(|ctx| {
            ctx.eval::<rquickjs::Value, _>(wrapped)
                .unwrap_or_else(|e| panic!("{}: {e} {:?}", f.display(), ctx.catch()));
        });
    }
}

#[test]
fn broken_plugins_are_reported_and_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // good
    write(
        d,
        "a-good/plugin.json",
        &format!(
            r#"{{ "id": "good", "name": "Good", "version": "1.0", "decoders": [{GOOD_DECODER}],
                 "templates": [{{ "id": "good-t", "name": "T", "workspace": {{ "schema": 1, "name": "T" }} }}],
                 "scripts": ["s.js"] }}"#
        ),
    );
    write(d, "a-good/s.js", "log(1)");
    // invalid JSON
    write(d, "b-json/plugin.json", "{ nope");
    // invalid decoder spec (second decoder) → nothing of this plugin registered
    write(
        d,
        "c-spec/plugin.json",
        r#"{ "id": "spec", "name": "S", "version": "1",
             "decoders": [ { "id": "spec-ok", "name": "x", "fields": [ { "name": "a", "type": "u8" } ] },
                           { "id": "spec-bad", "name": "x", "fields": [ { "name": "a", "type": "u99" } ] } ] }"#,
    );
    // missing script
    write(
        d,
        "d-script/plugin.json",
        r#"{ "id": "script", "name": "S", "version": "1", "scripts": ["nope.js"] }"#,
    );
    // traversal in a decoder file reference
    write(
        d,
        "e-trav/plugin.json",
        r#"{ "id": "trav", "name": "T", "version": "1", "decoders": ["../a-good/s.js"] }"#,
    );
    // duplicate plugin id
    write(
        d,
        "f-dup/plugin.json",
        r#"{ "id": "good", "name": "Dup", "version": "1" }"#,
    );
    // duplicate decoder id (already registered by "good")
    write(
        d,
        "g-dupdec/plugin.json",
        &format!(
            r#"{{ "id": "dupdec", "name": "D", "version": "1", "decoders": [{GOOD_DECODER}] }}"#
        ),
    );
    // folder without manifest is ignored
    fs::create_dir_all(d.join("h-empty")).unwrap();

    let mut reg = DecoderRegistry::new();
    let (plugins, templates) = load_plugins(d, &mut reg);
    assert_eq!(plugins.len(), 7, "{plugins:#?}");
    let by_path = |name: &str| plugins.iter().find(|p| p.path.ends_with(name)).unwrap();

    assert_eq!(by_path("a-good").error, None);
    for broken in [
        "b-json", "c-spec", "d-script", "e-trav", "f-dup", "g-dupdec",
    ] {
        let p = by_path(broken);
        assert!(p.error.is_some(), "{broken} should be broken: {p:#?}");
        assert!(p.decoders.is_empty() && p.templates.is_empty() && p.scripts.is_empty());
    }
    assert!(by_path("c-spec").error.as_ref().unwrap().contains("u99"));
    assert_eq!(by_path("b-json").id, "b-json");
    assert_eq!(by_path("c-spec").id, "spec");

    assert!(reg.contains("good-dec"));
    assert!(
        !reg.contains("spec-ok"),
        "partial plugin must not register decoders"
    );
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].id, "good-t");

    // Missing plugins dir: nothing, no panic.
    let (p, t) = load_plugins(&d.join("does-not-exist"), &mut DecoderRegistry::new());
    assert!(p.is_empty() && t.is_empty());
}

#[test]
fn read_plugin_script_is_traversal_safe() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "my-folder/plugin.json",
        r#"{ "id": "mine", "name": "Mine", "version": "1", "scripts": ["scripts/a.js", "../secret.txt"] }"#,
    );
    write(d, "my-folder/scripts/a.js", "log('a')");
    write(d, "secret.txt", "top secret");

    // Folder name differs from the id: still found by scanning manifests.
    assert_eq!(
        read_plugin_script(d, "mine", "scripts/a.js").unwrap(),
        "log('a')"
    );

    for bad in [
        "../secret.txt",
        "/etc/passwd",
        "scripts/../../secret.txt",
        "plugin.json",
        "scripts\\a.js",
    ] {
        let err = read_plugin_script(d, "mine", bad).unwrap_err();
        assert!(
            matches!(err.code, ErrorCode::PermissionDenied | ErrorCode::NotFound),
            "{bad}: {err:?}"
        );
    }
    assert!(read_plugin_script(d, "../my-folder", "scripts/a.js").is_err());
    assert_eq!(
        read_plugin_script(d, "other", "scripts/a.js")
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

#[cfg(unix)]
#[test]
fn symlink_escape_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(d, "outside.js", "evil()");
    write(
        d,
        "p/plugin.json",
        r#"{ "id": "p", "name": "P", "version": "1", "scripts": ["link.js"] }"#,
    );
    std::os::unix::fs::symlink(d.join("outside.js"), d.join("p/link.js")).unwrap();
    let (plugins, _) = load_plugins(d, &mut DecoderRegistry::new());
    assert!(plugins[0].error.is_some(), "{plugins:#?}");
    assert!(read_plugin_script(d, "p", "link.js").is_err());
}
