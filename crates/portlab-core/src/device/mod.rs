//! Port enumeration, hot-plug watching, friendly names, baud auto-detect.
//! OWNER: agent "device-config".

pub mod baud_detect;
pub mod usb_ids;
pub mod watcher;

use crate::error::Result;
use crate::types::{PortInfo, PortKind};
use std::cmp::Ordering;
use std::collections::HashSet;

pub use baud_detect::detect_baud;
pub use watcher::{spawn_watcher, spawn_watcher_enriched};

/// All serial ports, sorted: USB first, then by name. On macOS only `/dev/cu.*`
/// is listed (the `/dev/tty.*` twin is hidden). Bluetooth "incoming port" and
/// "debug-console" pseudo ports are hidden on macOS.
pub fn list_ports() -> Result<Vec<PortInfo>> {
    let raw = serialport::available_ports()?;
    Ok(build_port_list(raw, cfg!(target_os = "macos")))
}

/// Pure part of [`list_ports`]: maps, filters, dedups and sorts. `macos` selects
/// the macOS filtering rules (kept as a parameter so it is testable everywhere).
fn build_port_list(raw: Vec<serialport::SerialPortInfo>, macos: bool) -> Vec<PortInfo> {
    let names: HashSet<String> = raw.iter().map(|p| p.port_name.clone()).collect();
    let mut seen = HashSet::new();
    let mut ports: Vec<PortInfo> = raw
        .into_iter()
        .filter(|p| !macos || keep_on_macos(&p.port_name, &names))
        .filter(|p| seen.insert(p.port_name.clone()))
        .map(to_port_info)
        .collect();
    ports.sort_by(compare_ports);
    ports
}

/// macOS exposes every device twice (`/dev/tty.X` for dial-in, `/dev/cu.X` for
/// call-out); only the call-out device is useful for a terminal. A lone
/// `/dev/tty.X` without its twin is kept rather than losing the device.
fn keep_on_macos(name: &str, all: &HashSet<String>) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    let base_lower = base.to_ascii_lowercase();
    if base_lower.contains("bluetooth-incoming-port") || base_lower.contains("debug-console") {
        return false;
    }
    if let Some(rest) = name.strip_prefix("/dev/tty.") {
        return !all.contains(&format!("/dev/cu.{rest}"));
    }
    true
}

fn to_port_info(p: serialport::SerialPortInfo) -> PortInfo {
    let mut info = to_port_info_raw(p);
    if is_com0com(&info) {
        info.kind = PortKind::Virtual;
        info.chip = Some("com0com".into());
        info.friendly_name = format!("com0com virtual port ({})", info.name);
    }
    info
}

/// com0com null-modem pairs (Windows): default names CNCA<n>/CNCB<n>, or a product
/// string naming the driver ("com0com - serial port emulator").
fn is_com0com(p: &PortInfo) -> bool {
    let base = p.name.rsplit(['/', '\\']).next().unwrap_or(&p.name);
    let upper = base.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        upper
            .strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    numbered("CNCA")
        || numbered("CNCB")
        || [&p.product, &p.manufacturer]
            .into_iter()
            .flatten()
            .any(|s| s.to_ascii_lowercase().contains("com0com"))
}

fn to_port_info_raw(p: serialport::SerialPortInfo) -> PortInfo {
    let name = p.port_name;
    match p.port_type {
        serialport::SerialPortType::UsbPort(usb) => {
            let (friendly, chip) = usb_ids::identify(
                Some(usb.vid),
                Some(usb.pid),
                usb.manufacturer.as_deref(),
                usb.product.as_deref(),
            );
            PortInfo {
                friendly_name: friendly.unwrap_or_else(|| short_name(&name)),
                kind: PortKind::Usb,
                vid: Some(usb.vid),
                pid: Some(usb.pid),
                serial_number: non_empty(usb.serial_number),
                manufacturer: non_empty(usb.manufacturer),
                product: non_empty(usb.product),
                chip,
                name,
                alias: None,
                alias_note: None,
            }
        }
        other => {
            let kind = match other {
                serialport::SerialPortType::PciPort => PortKind::Pci,
                serialport::SerialPortType::BluetoothPort => PortKind::Bluetooth,
                _ => guess_kind(&name),
            };
            PortInfo {
                friendly_name: short_name(&name),
                kind,
                vid: None,
                pid: None,
                serial_number: None,
                manufacturer: None,
                product: None,
                chip: None,
                name,
                alias: None,
                alias_note: None,
            }
        }
    }
}

/// Classifies ports the OS could not: pseudo terminals / null-modem emulators
/// are virtual, "Bluetooth" names are Bluetooth.
fn guess_kind(name: &str) -> PortKind {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    if lower.contains("bluetooth") {
        PortKind::Bluetooth
    } else if lower.starts_with("/dev/pts/")
        || lower.starts_with("/dev/ttys")
        || base.starts_with("tnt")
        || base.starts_with("pty")
        || base.contains("virtual")
        || base.starts_with("vcom")
        || base.starts_with("cncb")
        || base.starts_with("cnca")
    {
        PortKind::Virtual
    } else {
        PortKind::Unknown
    }
}

/// "/dev/cu.usbserial-0001" → "usbserial-0001", "/dev/ttyUSB0" → "ttyUSB0", "COM3" → "COM3".
fn short_name(name: &str) -> String {
    let base = name.strip_prefix("/dev/").unwrap_or(name);
    let base = base.strip_prefix("cu.").unwrap_or(base);
    if base.is_empty() {
        name.to_string()
    } else {
        base.to_string()
    }
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| {
        s.trim_matches(|c: char| c.is_whitespace() || c == '\0')
            .to_string()
    })
    .filter(|s| !s.is_empty())
}

fn compare_ports(a: &PortInfo, b: &PortInfo) -> Ordering {
    let rank = |p: &PortInfo| if p.kind == PortKind::Usb { 0 } else { 1 };
    rank(a)
        .cmp(&rank(b))
        .then_with(|| natural_cmp(&a.name, &b.name))
}

/// Case-insensitive comparison where digit runs compare numerically,
/// so COM2 < COM10 and ttyUSB2 < ttyUSB10.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take_num = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let na = take_num(&mut ai);
                let nb = take_num(&mut bi);
                let ta = na.trim_start_matches('0');
                let tb = nb.trim_start_matches('0');
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serialport::{SerialPortInfo, SerialPortType, UsbPortInfo};

    fn usb(name: &str, vid: u16, pid: u16, product: Option<&str>) -> SerialPortInfo {
        SerialPortInfo {
            port_name: name.into(),
            port_type: SerialPortType::UsbPort(UsbPortInfo {
                vid,
                pid,
                serial_number: Some("0001".into()),
                manufacturer: None,
                product: product.map(Into::into),
            }),
        }
    }

    fn plain(name: &str, t: SerialPortType) -> SerialPortInfo {
        SerialPortInfo {
            port_name: name.into(),
            port_type: t,
        }
    }

    #[test]
    fn macos_filtering_and_sorting() {
        let raw = vec![
            plain("/dev/tty.Bluetooth-Incoming-Port", SerialPortType::Unknown),
            plain("/dev/cu.Bluetooth-Incoming-Port", SerialPortType::Unknown),
            plain("/dev/cu.debug-console", SerialPortType::Unknown),
            usb("/dev/tty.usbserial-0001", 0x10C4, 0xEA60, None),
            usb("/dev/cu.usbserial-0001", 0x10C4, 0xEA60, None),
            usb("/dev/cu.usbmodem1101", 0x2341, 0x0043, None),
            plain("/dev/cu.Headphones", SerialPortType::BluetoothPort),
            plain("/dev/tty.lonely", SerialPortType::Unknown),
        ];
        let ports = build_port_list(raw, true);
        let names: Vec<_> = ports.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "/dev/cu.usbmodem1101",
                "/dev/cu.usbserial-0001",
                "/dev/cu.Headphones",
                "/dev/tty.lonely",
            ]
        );
        assert_eq!(ports[0].friendly_name, "Arduino Uno");
        assert_eq!(ports[1].friendly_name, "USB Serial (CP2102)");
        assert_eq!(ports[1].chip.as_deref(), Some("CP210x"));
        assert_eq!(ports[1].serial_number.as_deref(), Some("0001"));
        assert_eq!(ports[2].kind, PortKind::Bluetooth);
        assert_eq!(ports[2].friendly_name, "Headphones");
    }

    #[test]
    fn linux_and_windows_lists() {
        let raw = vec![
            plain("/dev/ttyS0", SerialPortType::PciPort),
            usb("/dev/ttyUSB10", 0x1A86, 0x7523, None),
            usb("/dev/ttyUSB2", 0x0403, 0x6001, Some("FT232R USB UART")),
            usb("/dev/ttyACM0", 0x2E8A, 0x000A, None),
            plain("/dev/ttyS0", SerialPortType::PciPort),
        ];
        let ports = build_port_list(raw, false);
        let names: Vec<_> = ports.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "/dev/ttyACM0",
                "/dev/ttyUSB2",
                "/dev/ttyUSB10",
                "/dev/ttyS0"
            ]
        );
        assert_eq!(ports[3].kind, PortKind::Pci);
        assert_eq!(ports[3].friendly_name, "ttyS0");

        let raw = vec![
            plain("COM10", SerialPortType::Unknown),
            plain("COM2", SerialPortType::PciPort),
            plain("COM1", SerialPortType::PciPort),
        ];
        let names: Vec<_> = build_port_list(raw, false)
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, vec!["COM1", "COM2", "COM10"]);
    }

    #[test]
    fn com0com_ports_are_virtual() {
        let raw = vec![
            plain("CNCB0", SerialPortType::Unknown),
            plain("CNCA0", SerialPortType::PciPort),
            plain("CNCAX", SerialPortType::Unknown),
            usb(
                "COM7",
                0x1234,
                0x5678,
                Some("com0com - serial port emulator"),
            ),
        ];
        let ports = build_port_list(raw, false);
        let by = |n: &str| ports.iter().find(|p| p.name == n).unwrap().clone();
        for n in ["CNCA0", "CNCB0"] {
            let p = by(n);
            assert_eq!(p.kind, PortKind::Virtual);
            assert_eq!(p.chip.as_deref(), Some("com0com"));
            assert_eq!(p.friendly_name, format!("com0com virtual port ({n})"));
        }
        assert_eq!(by("COM7").kind, PortKind::Virtual);
        assert_eq!(by("COM7").friendly_name, "com0com virtual port (COM7)");
        assert_ne!(by("CNCAX").chip.as_deref(), Some("com0com"));
    }

    #[test]
    fn helpers() {
        assert_eq!(guess_kind("/dev/pts/3"), PortKind::Virtual);
        assert_eq!(guess_kind("/dev/tnt0"), PortKind::Virtual);
        assert_eq!(guess_kind("COM5"), PortKind::Unknown);
        assert_eq!(short_name("/dev/cu.usbserial-1"), "usbserial-1");
        assert_eq!(short_name("COM3"), "COM3");
        assert_eq!(natural_cmp("COM9", "COM10"), Ordering::Less);
        assert_eq!(natural_cmp("com1", "COM1"), Ordering::Greater);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Less);
    }

    #[test]
    fn real_listing_does_not_panic() {
        // Whatever the machine has, listing must not panic.
        let _ = list_ports();
    }
}
