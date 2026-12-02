//! Built-in table of common USB-serial bridge chips and development boards.
//!
//! The goal is a short, recognisable name in the device picker ("Arduino Uno",
//! "USB Serial (CH340)", "FTDI FT232R") instead of a bare `/dev/cu.usbserial-0001`.
//! Identification is best effort: unknown devices fall back to the USB product /
//! manufacturer strings reported by the OS, then to `None` (the caller shows the
//! port name).

/// Chip family label for native USB CDC-ACM devices (boards with on-chip USB).
const CDC: &str = "CDC-ACM";

/// What a table entry describes.
#[derive(Clone, Copy)]
enum Kind {
    /// A USB-to-UART bridge chip; the friendly name is built from the chip name
    /// ("USB Serial (CH340)", or "ESP32 (CP2102)" when the strings hint at a board).
    Bridge,
    /// A complete board / probe; the friendly name is used as-is.
    Board,
}

struct Entry {
    vid: u16,
    /// `None` = any product id of this vendor (vendor-level fallback).
    pid: Option<u16>,
    kind: Kind,
    /// Chip model or board name.
    name: &'static str,
    /// Chip family reported in `PortInfo::chip`.
    chip: &'static str,
}

const fn bridge(vid: u16, pid: u16, name: &'static str, chip: &'static str) -> Entry {
    Entry {
        vid,
        pid: Some(pid),
        kind: Kind::Bridge,
        name,
        chip,
    }
}

const fn board(vid: u16, pid: u16, name: &'static str, chip: &'static str) -> Entry {
    Entry {
        vid,
        pid: Some(pid),
        kind: Kind::Board,
        name,
        chip,
    }
}

const fn vendor_board(vid: u16, name: &'static str, chip: &'static str) -> Entry {
    Entry {
        vid,
        pid: None,
        kind: Kind::Board,
        name,
        chip,
    }
}

const fn vendor_bridge(vid: u16, name: &'static str, chip: &'static str) -> Entry {
    Entry {
        vid,
        pid: None,
        kind: Kind::Bridge,
        name,
        chip,
    }
}

const VID_SILABS: u16 = 0x10C4;
const VID_WCH: u16 = 0x1A86;
const VID_FTDI: u16 = 0x0403;
const VID_PROLIFIC: u16 = 0x067B;
const VID_ARDUINO: u16 = 0x2341;
const VID_ARDUINO_ORG: u16 = 0x2A03;
const VID_ESPRESSIF: u16 = 0x303A;
const VID_RPI: u16 = 0x2E8A;
const VID_STM: u16 = 0x0483;
const VID_PJRC: u16 = 0x16C0;
const VID_MICROCHIP: u16 = 0x04D8;
const VID_ADAFRUIT: u16 = 0x239A;
const VID_SEEED: u16 = 0x2886;
const VID_SPARKFUN: u16 = 0x1B4F;
const VID_SEGGER: u16 = 0x1366;
const VID_ARM_MBED: u16 = 0x0D28;
const VID_OPENMOKO: u16 = 0x1D50;

/// Exact (vid, pid) entries first; vendor-level fallbacks (`pid: None`) last.
static TABLE: &[Entry] = &[
    // ── Silicon Labs CP210x ──
    bridge(VID_SILABS, 0xEA60, "CP2102", "CP210x"),
    bridge(VID_SILABS, 0xEA61, "CP210x", "CP210x"),
    bridge(VID_SILABS, 0xEA63, "CP210x", "CP210x"),
    bridge(VID_SILABS, 0xEA70, "CP2105", "CP210x"),
    bridge(VID_SILABS, 0xEA71, "CP2108", "CP210x"),
    bridge(VID_SILABS, 0xEA7A, "CP2105", "CP210x"),
    bridge(VID_SILABS, 0xEA7B, "CP2108", "CP210x"),
    // ── WCH ──
    bridge(VID_WCH, 0x7523, "CH340", "CH340"),
    bridge(VID_WCH, 0x7522, "CH340", "CH340"),
    bridge(VID_WCH, 0x5523, "CH341", "CH341"),
    bridge(VID_WCH, 0x55D2, "CH342", "CH342"),
    bridge(VID_WCH, 0x55D3, "CH343", "CH343"),
    bridge(VID_WCH, 0x55D4, "CH9102", "CH9102"),
    bridge(VID_WCH, 0x55D5, "CH344", "CH344"),
    bridge(VID_WCH, 0x55D8, "CH9101", "CH9101"),
    bridge(VID_WCH, 0x55DB, "CH347", "CH347"),
    bridge(VID_WCH, 0x55DD, "CH347", "CH347"),
    // ── FTDI ──
    bridge(VID_FTDI, 0x6001, "FT232R", "FTDI"),
    bridge(VID_FTDI, 0x6010, "FT2232", "FTDI"),
    bridge(VID_FTDI, 0x6011, "FT4232", "FTDI"),
    bridge(VID_FTDI, 0x6014, "FT232H", "FTDI"),
    bridge(VID_FTDI, 0x6015, "FT-X", "FTDI"),
    // ── Prolific ──
    bridge(VID_PROLIFIC, 0x2303, "PL2303", "PL2303"),
    bridge(VID_PROLIFIC, 0x23A3, "PL2303GC", "PL2303"),
    bridge(VID_PROLIFIC, 0x23B3, "PL2303GB", "PL2303"),
    bridge(VID_PROLIFIC, 0x23C3, "PL2303GT", "PL2303"),
    bridge(VID_PROLIFIC, 0x23D3, "PL2303GL", "PL2303"),
    bridge(VID_PROLIFIC, 0x23E3, "PL2303GE", "PL2303"),
    bridge(VID_PROLIFIC, 0x23F3, "PL2303GS", "PL2303"),
    // ── Microchip ──
    bridge(VID_MICROCHIP, 0x00DD, "MCP2221", "MCP2221"),
    bridge(VID_MICROCHIP, 0x00DF, "MCP2200", "MCP2200"),
    board(VID_MICROCHIP, 0x000A, "Microchip USB Serial", CDC),
    // ── Arduino (arduino.cc) ──
    board(VID_ARDUINO, 0x0001, "Arduino Uno", CDC),
    board(VID_ARDUINO, 0x0043, "Arduino Uno", CDC),
    board(VID_ARDUINO, 0x0243, "Arduino Uno", CDC),
    board(VID_ARDUINO, 0x0069, "Arduino Uno R4 Minima", CDC),
    board(VID_ARDUINO, 0x1002, "Arduino Uno R4 WiFi", CDC),
    board(VID_ARDUINO, 0x0010, "Arduino Mega 2560", CDC),
    board(VID_ARDUINO, 0x0042, "Arduino Mega 2560", CDC),
    board(VID_ARDUINO, 0x0242, "Arduino Mega 2560", CDC),
    board(VID_ARDUINO, 0x003F, "Arduino Mega ADK", CDC),
    board(VID_ARDUINO, 0x0044, "Arduino Mega ADK", CDC),
    board(VID_ARDUINO, 0x0036, "Arduino Leonardo (bootloader)", CDC),
    board(VID_ARDUINO, 0x8036, "Arduino Leonardo", CDC),
    board(VID_ARDUINO, 0x0037, "Arduino Micro (bootloader)", CDC),
    board(VID_ARDUINO, 0x8037, "Arduino Micro", CDC),
    board(VID_ARDUINO, 0x003D, "Arduino Due (programming port)", CDC),
    board(VID_ARDUINO, 0x003E, "Arduino Due", CDC),
    board(VID_ARDUINO, 0x004D, "Arduino Zero (bootloader)", CDC),
    board(VID_ARDUINO, 0x804D, "Arduino Zero", CDC),
    board(VID_ARDUINO, 0x0058, "Arduino Nano Every", CDC),
    board(VID_ARDUINO, 0x8057, "Arduino Nano 33 IoT", CDC),
    board(VID_ARDUINO, 0x805A, "Arduino Nano 33 BLE", CDC),
    board(VID_ARDUINO, 0x005E, "Arduino Nano RP2040 Connect", CDC),
    board(VID_ARDUINO, 0x0070, "Arduino Nano ESP32", CDC),
    board(VID_ARDUINO, 0x8054, "Arduino MKR WiFi 1010", CDC),
    board(VID_ARDUINO, 0x025B, "Arduino Portenta H7", CDC),
    // ── Arduino (arduino.org) ──
    board(VID_ARDUINO_ORG, 0x0043, "Arduino Uno", CDC),
    board(VID_ARDUINO_ORG, 0x0042, "Arduino Mega 2560", CDC),
    board(VID_ARDUINO_ORG, 0x8036, "Arduino Leonardo", CDC),
    board(VID_ARDUINO_ORG, 0x8037, "Arduino Micro", CDC),
    // ── Espressif native USB ──
    board(VID_ESPRESSIF, 0x1001, "ESP32-S3/C3 (USB JTAG/serial)", CDC),
    board(VID_ESPRESSIF, 0x0002, "ESP32-S2 (USB CDC)", CDC),
    board(VID_ESPRESSIF, 0x0009, "ESP32-S3 (USB CDC)", CDC),
    // ── Raspberry Pi ──
    board(VID_RPI, 0x0005, "Raspberry Pi Pico (MicroPython)", CDC),
    board(VID_RPI, 0x000A, "Raspberry Pi Pico", CDC),
    board(VID_RPI, 0x000C, "Raspberry Pi Debug Probe", CDC),
    board(VID_RPI, 0x0009, "Raspberry Pi Pico", CDC),
    // ── STMicroelectronics ──
    board(VID_STM, 0x5740, "STM32 Virtual COM Port", CDC),
    board(VID_STM, 0x374B, "ST-LINK/V2-1 (STM32 Nucleo)", "ST-LINK"),
    board(VID_STM, 0x374E, "ST-LINK/V3", "ST-LINK"),
    board(VID_STM, 0x374F, "ST-LINK/V3", "ST-LINK"),
    board(VID_STM, 0x3752, "ST-LINK/V2-1 (STM32 Nucleo)", "ST-LINK"),
    board(VID_STM, 0x3753, "ST-LINK/V3", "ST-LINK"),
    // ── PJRC Teensy ──
    board(VID_PJRC, 0x0483, "Teensy", CDC),
    // ── Debug probes ──
    board(VID_ARM_MBED, 0x0204, "DAPLink (micro:bit / mbed)", CDC),
    board(VID_OPENMOKO, 0x6018, "Black Magic Probe", CDC),
    // ── Vendor-level fallbacks ──
    vendor_bridge(VID_SILABS, "CP210x", "CP210x"),
    vendor_bridge(VID_WCH, "CH34x", "CH34x"),
    vendor_bridge(VID_FTDI, "FTDI", "FTDI"),
    vendor_bridge(VID_PROLIFIC, "PL2303", "PL2303"),
    vendor_board(VID_ARDUINO, "Arduino", CDC),
    vendor_board(VID_ARDUINO_ORG, "Arduino", CDC),
    vendor_board(VID_ESPRESSIF, "ESP32 (USB)", CDC),
    vendor_board(VID_RPI, "Raspberry Pi RP2040", CDC),
    vendor_board(VID_PJRC, "Teensy", CDC),
    vendor_board(VID_ADAFRUIT, "Adafruit", CDC),
    vendor_board(VID_SEEED, "Seeed", CDC),
    vendor_board(VID_SPARKFUN, "SparkFun", CDC),
    vendor_board(VID_SEGGER, "SEGGER J-Link", "J-Link"),
    vendor_board(VID_STM, "STMicroelectronics", CDC),
];

/// Chip model names that may appear in USB product strings, most specific first.
/// Used to refine a table hit (EA60 covers CP2102/CP2102N/CP2104...) and to name
/// the chip of unknown-VID devices (rebadged adapters).
static CHIP_HINTS: &[(&str, &str, &str)] = &[
    // (needle in upper-cased product, model, family)
    ("CP2102N", "CP2102N", "CP210x"),
    ("CP2102", "CP2102", "CP210x"),
    ("CP2104", "CP2104", "CP210x"),
    ("CP2105", "CP2105", "CP210x"),
    ("CP2108", "CP2108", "CP210x"),
    ("CP2109", "CP2109", "CP210x"),
    ("CP210", "CP210x", "CP210x"),
    ("CH9102", "CH9102", "CH9102"),
    ("CH343", "CH343", "CH343"),
    ("CH341", "CH341", "CH341"),
    ("CH340", "CH340", "CH340"),
    ("FT232R", "FT232R", "FTDI"),
    ("FT232H", "FT232H", "FTDI"),
    ("FT2232", "FT2232", "FTDI"),
    ("FT4232", "FT4232", "FTDI"),
    ("FT230X", "FT230X", "FTDI"),
    ("FT231X", "FT231X", "FTDI"),
    ("FT234X", "FT234X", "FTDI"),
    ("FT232", "FT232", "FTDI"),
    ("PL2303", "PL2303", "PL2303"),
    ("MCP2221", "MCP2221", "MCP2221"),
];

/// Board hints in product / manufacturer strings of plain bridge chips. Many
/// dev boards keep the bridge's default strings, but some vendors customise them.
static BOARD_HINTS: &[(&str, &str)] = &[
    ("ESP32", "ESP32"),
    ("ESP8266", "ESP8266"),
    ("ESPRESSIF", "ESP32"),
    ("NODEMCU", "NodeMCU"),
    ("WEMOS", "Wemos"),
    ("ARDUINO", "Arduino"),
    ("MICRO:BIT", "micro:bit"),
];

/// Best-effort identification of USB-serial adapters and dev boards.
/// Returns (friendly_name, chip). Example: (Some("ESP32 (CP2102)"), Some("CP210x")).
///
/// Order of preference:
/// 1. Known board / probe by VID:PID ("Arduino Uno", "Raspberry Pi Pico").
/// 2. Known bridge chip by VID:PID, refined by the product string
///    ("USB Serial (CH340)", "FTDI FT232R", or "ESP32 (CP2102)" when the
///    product/manufacturer strings mention a board).
/// 3. Unknown VID: the cleaned product string, else manufacturer; the chip is
///    guessed from chip names inside those strings.
/// 4. `(None, None)`.
pub fn identify(
    vid: Option<u16>,
    pid: Option<u16>,
    manufacturer: Option<&str>,
    product: Option<&str>,
) -> (Option<String>, Option<String>) {
    let product = product.map(clean_usb_string).filter(|s| !s.is_empty());
    let manufacturer = manufacturer.map(clean_usb_string).filter(|s| !s.is_empty());
    let upper_strings = format!(
        "{} {}",
        product.as_deref().unwrap_or(""),
        manufacturer.as_deref().unwrap_or("")
    )
    .to_uppercase();

    if let Some(entry) = vid.and_then(|v| lookup(v, pid)) {
        return match entry.kind {
            Kind::Board => {
                let name = if entry.pid.is_none() {
                    vendor_board_name(entry.name, product.as_deref())
                } else {
                    entry.name.to_string()
                };
                (Some(name), Some(entry.chip.to_string()))
            }
            Kind::Bridge => {
                let model = refine_model(entry, &upper_strings);
                (
                    Some(bridge_name(entry.chip, &model, &upper_strings)),
                    Some(entry.chip.to_string()),
                )
            }
        };
    }

    // Unknown vendor: try to recognise the chip from the strings, else show them.
    let chip_hint = CHIP_HINTS
        .iter()
        .find(|(needle, _, _)| upper_strings.contains(needle));
    if let Some((_, model, family)) = chip_hint {
        if let Some(p) = product.as_deref().filter(|p| !is_generic_product(p)) {
            return (Some(p.to_string()), Some(family.to_string()));
        }
        return (
            Some(bridge_name(family, model, &upper_strings)),
            Some(family.to_string()),
        );
    }
    let name = product
        .filter(|p| !is_generic_product(p))
        .or_else(|| manufacturer.map(|m| format!("{m} USB Serial")));
    let is_cdc = upper_strings
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "CDC" || w == "ACM");
    let chip = name.as_ref().filter(|_| is_cdc).map(|_| CDC.to_string());
    (name, chip)
}

fn lookup(vid: u16, pid: Option<u16>) -> Option<&'static Entry> {
    TABLE
        .iter()
        .find(|e| e.vid == vid && e.pid.is_some() && e.pid == pid)
        .or_else(|| TABLE.iter().find(|e| e.vid == vid && e.pid.is_none()))
}

/// Picks the most specific chip model: product-string hint of the same family
/// beats the table's generic model ("CP2102N" over "CP2102").
fn refine_model(entry: &Entry, upper_strings: &str) -> String {
    CHIP_HINTS
        .iter()
        .find(|(needle, _, family)| *family == entry.chip && upper_strings.contains(needle))
        .map(|(_, model, _)| model.to_string())
        .unwrap_or_else(|| entry.name.to_string())
}

/// "FTDI FT232R" for FTDI parts (the brand is what people recognise),
/// "ESP32 (CP2102)" when a board is hinted, otherwise "USB Serial (CH340)".
fn bridge_name(family: &str, model: &str, upper_strings: &str) -> String {
    if let Some((_, board)) = BOARD_HINTS
        .iter()
        .find(|(needle, _)| upper_strings.contains(needle))
    {
        return format!("{board} ({model})");
    }
    if family == "FTDI" {
        if model == "FTDI" {
            "FTDI USB Serial".to_string()
        } else {
            format!("FTDI {model}")
        }
    } else {
        format!("USB Serial ({model})")
    }
}

/// Vendor-level board entries ("Adafruit", "Seeed") are more useful with the
/// actual product name: "Adafruit Feather M0".
fn vendor_board_name(vendor: &str, product: Option<&str>) -> String {
    match product.filter(|p| !is_generic_product(p)) {
        Some(p) if p.to_uppercase().contains(&vendor.to_uppercase()) => p.to_string(),
        Some(p) => format!("{vendor} {p}"),
        None => vendor.to_string(),
    }
}

/// Product strings that say nothing useful about the device.
fn is_generic_product(p: &str) -> bool {
    let u = p.to_uppercase();
    let u = u.trim();
    u.is_empty()
        || matches!(
            u,
            "USB SERIAL"
                | "USB-SERIAL"
                | "USB2.0-SERIAL"
                | "USB2.0-SER!"
                | "USB SERIAL PORT"
                | "USB SERIAL DEVICE"
                | "USB-SERIAL CONTROLLER"
                | "USB-SERIAL CONTROLLER D"
                | "USB TO UART"
                | "USB DEVICE"
                | "SERIAL"
                | "COMMUNICATIONS PORT"
        )
}

/// Trims whitespace/NULs and drops a trailing Windows "(COM3)" suffix that
/// serialport includes in the product description on Windows.
fn clean_usb_string(s: &str) -> String {
    let mut s = s.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    if let Some(open) = s.rfind(" (COM") {
        if s.ends_with(')') {
            s = s[..open].trim_end();
        }
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(
        vid: u16,
        pid: u16,
        m: Option<&str>,
        p: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        identify(Some(vid), Some(pid), m, p)
    }

    #[test]
    fn arduino_boards() {
        let (n, c) = id(0x2341, 0x0043, Some("Arduino (www.arduino.cc)"), None);
        assert_eq!(n.as_deref(), Some("Arduino Uno"));
        assert_eq!(c.as_deref(), Some("CDC-ACM"));
        assert_eq!(
            id(0x2341, 0x0042, None, None).0.as_deref(),
            Some("Arduino Mega 2560")
        );
        assert_eq!(
            id(0x2341, 0x8036, None, None).0.as_deref(),
            Some("Arduino Leonardo")
        );
        // Unknown Arduino PID → vendor fallback, enriched with the product string.
        assert_eq!(
            id(0x2341, 0x7777, None, Some("Arduino Foo")).0.as_deref(),
            Some("Arduino Foo")
        );
        assert_eq!(id(0x2341, 0x7777, None, None).0.as_deref(), Some("Arduino"));
    }

    #[test]
    fn bridge_chips() {
        let (n, c) = id(0x1A86, 0x7523, None, Some("USB2.0-Serial"));
        assert_eq!(n.as_deref(), Some("USB Serial (CH340)"));
        assert_eq!(c.as_deref(), Some("CH340"));

        let (n, c) = id(0x1A86, 0x55D4, None, Some("USB Single Serial"));
        assert_eq!(n.as_deref(), Some("USB Serial (CH9102)"));
        assert_eq!(c.as_deref(), Some("CH9102"));

        let (n, c) = id(0x0403, 0x6001, Some("FTDI"), Some("FT232R USB UART"));
        assert_eq!(n.as_deref(), Some("FTDI FT232R"));
        assert_eq!(c.as_deref(), Some("FTDI"));

        let (n, _) = id(0x0403, 0x6015, Some("FTDI"), Some("FT230X Basic UART"));
        assert_eq!(n.as_deref(), Some("FTDI FT230X"));
        assert_eq!(
            id(0x0403, 0x6014, None, None).0.as_deref(),
            Some("FTDI FT232H")
        );

        let (n, c) = id(0x067B, 0x2303, Some("Prolific Technology Inc."), None);
        assert_eq!(n.as_deref(), Some("USB Serial (PL2303)"));
        assert_eq!(c.as_deref(), Some("PL2303"));

        let (n, c) = id(
            0x10C4,
            0xEA60,
            Some("Silicon Labs"),
            Some("CP2102N USB to UART Bridge Controller"),
        );
        assert_eq!(n.as_deref(), Some("USB Serial (CP2102N)"));
        assert_eq!(c.as_deref(), Some("CP210x"));
        assert_eq!(
            id(0x10C4, 0xEA70, None, None).0.as_deref(),
            Some("USB Serial (CP2105)")
        );
    }

    #[test]
    fn board_hint_on_bridge() {
        let (n, c) = id(
            0x10C4,
            0xEA60,
            Some("Silicon Labs"),
            Some("ESP32 Dev Module"),
        );
        assert_eq!(n.as_deref(), Some("ESP32 (CP2102)"));
        assert_eq!(c.as_deref(), Some("CP210x"));
        let (n, _) = id(0x1A86, 0x7523, Some("NodeMCU"), None);
        assert_eq!(n.as_deref(), Some("NodeMCU (CH340)"));
    }

    #[test]
    fn native_usb_boards() {
        let (n, c) = id(
            0x303A,
            0x1001,
            Some("Espressif"),
            Some("USB JTAG/serial debug unit"),
        );
        assert_eq!(n.as_deref(), Some("ESP32-S3/C3 (USB JTAG/serial)"));
        assert_eq!(c.as_deref(), Some("CDC-ACM"));
        assert_eq!(
            id(0x2E8A, 0x000A, None, None).0.as_deref(),
            Some("Raspberry Pi Pico")
        );
        assert_eq!(
            id(0x2E8A, 0x0005, None, None).0.as_deref(),
            Some("Raspberry Pi Pico (MicroPython)")
        );
        assert_eq!(
            id(0x0483, 0x5740, None, None).0.as_deref(),
            Some("STM32 Virtual COM Port")
        );
        assert_eq!(id(0x16C0, 0x0483, None, None).0.as_deref(), Some("Teensy"));
        assert_eq!(
            id(0x04D8, 0x00DD, None, None).0.as_deref(),
            Some("USB Serial (MCP2221)")
        );
        assert_eq!(
            id(0x239A, 0x800B, Some("Adafruit"), Some("Feather M0"))
                .0
                .as_deref(),
            Some("Adafruit Feather M0")
        );
        assert_eq!(
            id(0x239A, 0x800B, None, Some("Adafruit ItsyBitsy"))
                .0
                .as_deref(),
            Some("Adafruit ItsyBitsy")
        );
    }

    #[test]
    fn unknown_vendor_fallbacks() {
        // Product string wins.
        let (n, c) = id(0x1234, 0x5678, Some("Acme"), Some("Widget Console"));
        assert_eq!(n.as_deref(), Some("Widget Console"));
        assert_eq!(c, None);
        // Windows "(COM7)" suffix is dropped.
        let (n, _) = id(0x1234, 0x5678, None, Some("Widget Console (COM7)"));
        assert_eq!(n.as_deref(), Some("Widget Console"));
        // Generic product → manufacturer.
        let (n, _) = id(0x1234, 0x5678, Some("Acme"), Some("USB Serial"));
        assert_eq!(n.as_deref(), Some("Acme USB Serial"));
        // Rebadged chip recognised from strings.
        let (n, c) = id(0x1234, 0x5678, None, Some("USB-SERIAL CH340"));
        assert_eq!(n.as_deref(), Some("USB-SERIAL CH340"));
        assert_eq!(c.as_deref(), Some("CH340"));
        // CDC hint.
        let (_, c) = id(0x1234, 0x5678, None, Some("Gadget CDC Serial"));
        assert_eq!(c.as_deref(), Some("CDC-ACM"));
        // Nothing at all.
        assert_eq!(identify(None, None, None, None), (None, None));
        assert_eq!(
            identify(Some(0x1234), Some(1), Some("  "), Some("\0")),
            (None, None)
        );
    }
}
