use crate::types::TemplateInfo;
use std::sync::OnceLock;

/// Embedded template sources: (id, JSON). Each JSON is a complete `Workspace`
/// (camelCase, schema 1). Serial sessions use `"port": ""`, meaning "let the
/// user pick the device" when the template is applied.
const SOURCES: &[(&str, &str)] = &[
    (
        "at-modem",
        include_str!("../../../../templates/at-modem.json"),
    ),
    (
        "modbus-rtu",
        include_str!("../../../../templates/modbus-rtu.json"),
    ),
    (
        "iot-tcp-server",
        include_str!("../../../../templates/iot-tcp-server.json"),
    ),
    (
        "nmea-gps",
        include_str!("../../../../templates/nmea-gps.json"),
    ),
    (
        "udp-broadcast",
        include_str!("../../../../templates/udp-broadcast.json"),
    ),
];

/// Templates shipped in the binary (`include_str!` of /templates/*.json at repo root):
/// "at-modem", "modbus-rtu", "iot-tcp-server", "nmea-gps", "udp-broadcast".
///
/// `name`/`description` come from the template JSON (Vietnamese). Parsed once
/// and cached. A template that fails to parse is logged and skipped (a unit test
/// guarantees this never happens in a release).
pub fn builtin_templates() -> Vec<TemplateInfo> {
    static CACHE: OnceLock<Vec<TemplateInfo>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            SOURCES
                .iter()
                .filter_map(|(id, json)| match parse(id, json) {
                    Ok(t) => Some(t),
                    Err(e) => {
                        tracing::error!("built-in template {id} is invalid: {e}");
                        None
                    }
                })
                .collect()
        })
        .clone()
}

fn parse(id: &str, json: &str) -> crate::error::Result<TemplateInfo> {
    let value: serde_json::Value = serde_json::from_str(json)?;
    let workspace = super::workspace::migrate(value)?;
    Ok(TemplateInfo {
        id: id.to_string(),
        name: workspace.name.clone(),
        description: workspace.description.clone().unwrap_or_default(),
        source: "builtin".to_string(),
        workspace,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_parses_strictly() {
        for (id, json) in SOURCES {
            // Strict serde parse (not only the lenient migrate path).
            let ws: crate::types::Workspace =
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(ws.schema, crate::types::WORKSPACE_SCHEMA, "{id}");
            parse(id, json).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        assert_eq!(builtin_templates().len(), SOURCES.len());
    }
}
