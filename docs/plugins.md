# Plugin · Plugins

[Tiếng Việt](#tiếng-việt) · [English](#english)

---

## Tiếng Việt

Plugin là một **thư mục** chứa file `plugin.json`. Plugin có thể thêm:

- **Bộ giải mã tuỳ chỉnh** (custom decoder) cho khung nhị phân của thiết bị — định nghĩa bằng JSON, không cần lập trình.
- **Mẫu workspace** (template) xuất hiện trong thư viện mẫu.
- **Script mẫu** (`.js`, xem [scripting.md](scripting.md)).

Plugin **không chứa mã thực thi native** — chỉ JSON và JavaScript chạy trong sandbox — nên cài plugin là an toàn.

### Cài đặt

1. Mở thư mục plugin (Cài đặt → Plugin → "Mở thư mục plugin").
2. Chép thư mục plugin vào đó, ví dụ `…/plugins/demo-sensor/plugin.json`.
3. Bấm **Tải lại plugin**. Plugin lỗi được liệt kê kèm thông báo lỗi; các plugin khác vẫn hoạt động.

Ví dụ đầy đủ: [`examples/plugins/demo-sensor`](../examples/plugins/demo-sensor).

### `plugin.json`

```json
{
  "id": "demo-sensor",
  "name": "Demo sensor",
  "version": "1.0.0",
  "description": "Cảm biến nhiệt độ/độ ẩm nhị phân",
  "decoders": ["decoders/demo-sensor.json"],
  "templates": ["templates/demo-sensor-bench.json"],
  "scripts": ["scripts/selftest.js"]
}
```

| khoá | bắt buộc | ý nghĩa |
|---|---|---|
| `id` | ✔ | 1–64 ký tự: chữ, số, `-`, `_`, `.` (không bắt đầu bằng `.`). Duy nhất. |
| `name` | ✔ | tên hiển thị |
| `version` | ✔ | chuỗi phiên bản, ví dụ `"1.2.0"` |
| `description` | | mô tả |
| `decoders` | | mảng: đối tượng decoder viết trực tiếp, hoặc đường dẫn tới file JSON |
| `templates` | | mảng: đối tượng `{ id, name, description, workspace }`, hoặc đường dẫn tới file JSON |
| `scripts` | | mảng đường dẫn tới file `.js` |

Quy tắc đường dẫn: chỉ đường dẫn **tương đối** nằm **bên trong** thư mục plugin
(`scripts/a.js`). Không chấp nhận đường dẫn tuyệt đối, `..`, `./`, `\`, `:`, hay symlink trỏ ra ngoài.
Mỗi file tối đa 1 MB, mã hoá UTF-8.

Một plugin bị coi là **lỗi** (và không thêm gì) nếu: JSON sai, thiếu khoá bắt buộc,
decoder không hợp lệ, trùng `id` (plugin, decoder hoặc template), file tham chiếu không tồn tại hoặc đường dẫn không hợp lệ.

### Mẫu workspace

File template có thể là:
- `{ "id", "name", "description", "workspace": { …workspace… } }`, hoặc
- một file workspace bình thường (như file `.json` lưu từ PortLab): khi đó `id` = tên file
  (không có đuôi), `name`/`description` lấy từ workspace.

Workspace cần `"schema": 1` và `"name"`; các khoá khác (sessions, macros, highlights,
autoResponses, decoders, layout) giống file workspace của PortLab.

### Bộ giải mã tuỳ chỉnh

```json
{
  "id": "demo-sensor",
  "name": "Demo sensor",
  "description": "AA 55 | seq | nhiệt độ | độ ẩm | pin | trạng thái | CRC",
  "fields": [
    { "name": "header", "type": "const", "expect": "AA 55" },
    { "name": "seq", "type": "u8" },
    { "name": "temperature", "type": "i16be", "scale": 0.1, "decimals": 1, "unit": "°C" },
    { "name": "humidity", "type": "u8", "unit": "%" },
    { "name": "battery", "type": "u16le", "scale": 0.001, "decimals": 2, "unit": "V" },
    { "name": "status", "type": "u8", "enum": { "0": "OK", "1": "Warming up", "2": "Sensor fault" } },
    { "name": "crc", "type": "checksum", "checksum": "crc16Modbus" }
  ]
}
```

Các trường được đọc **lần lượt từ đầu khung**. Khung `AA 55 07 00 FD 2D E4 0C 00 <CRC>` được hiển thị:
`temperature = 25.3 °C`, `battery = 3.30 V`, `status = OK (0)`, `crc ✓`.

Bảng kiểu dữ liệu, tuỳ chọn và quy tắc kiểm tra: xem [phần tham chiếu bên dưới](#custom-decoder-reference) (dùng chung cho hai ngôn ngữ).

Khi giải mã:
- khung ngắn hơn đặc tả → trường thiếu được đánh dấu lỗi, khung **không hợp lệ** (không bao giờ làm treo ứng dụng);
- `expect` / `const` / `checksum` sai → trường đó đỏ, khung không hợp lệ;
- thừa byte ở cuối → hiện trường `(extra)`, khung không hợp lệ.

---

## English

A plugin is a **folder** containing `plugin.json`. A plugin can add:

- **Custom decoders** for a device's binary frames — defined in JSON, no programming.
- **Workspace templates** shown in the template gallery.
- **Example scripts** (`.js`, see [scripting.md](scripting.md)).

Plugins contain **no native code** — only JSON and sandboxed JavaScript — so installing one is safe.

### Installing

1. Open the plugins folder (Settings → Plugins → "Open plugins folder").
2. Copy the plugin folder into it, e.g. `…/plugins/demo-sensor/plugin.json`.
3. Press **Reload plugins**. A broken plugin is listed with its error; the others keep working.

Complete example: [`examples/plugins/demo-sensor`](../examples/plugins/demo-sensor).

### `plugin.json`

```json
{
  "id": "demo-sensor",
  "name": "Demo sensor",
  "version": "1.0.0",
  "description": "Binary temperature/humidity sensor",
  "decoders": ["decoders/demo-sensor.json"],
  "templates": ["templates/demo-sensor-bench.json"],
  "scripts": ["scripts/selftest.js"]
}
```

| key | required | meaning |
|---|---|---|
| `id` | ✔ | 1–64 chars: letters, digits, `-`, `_`, `.` (not starting with `.`). Unique. |
| `name` | ✔ | display name |
| `version` | ✔ | version string, e.g. `"1.2.0"` |
| `description` | | description |
| `decoders` | | array of inline decoder objects or paths to JSON files |
| `templates` | | array of inline `{ id, name, description, workspace }` objects or paths to JSON files |
| `scripts` | | array of paths to `.js` files |

The folder name does not have to match `id`.

Path rules: only **relative** paths that stay **inside** the plugin folder
(`scripts/a.js`). Absolute paths, `..`, `./`, `\`, `:` and symlinks pointing outside are
rejected. Each file is at most 1 MB, UTF-8.

A plugin is **broken** (and contributes nothing) if: the JSON is invalid, a required key is
missing, a decoder spec is invalid, an `id` (plugin, decoder or template) is already taken,
or a referenced file is missing or has a disallowed path. Its `PluginInfo.error` explains why.

### Workspace templates

A template file is either:
- `{ "id", "name", "description", "workspace": { …workspace… } }`, or
- a plain workspace file (as saved by PortLab): then `id` = the file name without
  extension and `name`/`description` come from the workspace.

The workspace needs `"schema": 1` and `"name"`; everything else (sessions, macros,
highlights, autoResponses, decoders, layout) is the regular PortLab workspace format.
Leave serial `port` empty (`""`) so the user picks a device.

### Custom decoders

```json
{
  "id": "demo-sensor",
  "name": "Demo sensor",
  "description": "AA 55 | seq | temperature | humidity | battery | status | CRC",
  "fields": [
    { "name": "header", "type": "const", "expect": "AA 55" },
    { "name": "seq", "type": "u8" },
    { "name": "temperature", "type": "i16be", "scale": 0.1, "decimals": 1, "unit": "°C" },
    { "name": "humidity", "type": "u8", "unit": "%" },
    { "name": "battery", "type": "u16le", "scale": 0.001, "decimals": 2, "unit": "V" },
    { "name": "status", "type": "u8", "enum": { "0": "OK", "1": "Warming up", "2": "Sensor fault" } },
    { "name": "crc", "type": "checksum", "checksum": "crc16Modbus" }
  ]
}
```

Fields are read **in order from the start of the frame**. The frame
`AA 55 07 00 FD 2D E4 0C 00 <CRC>` decodes to `temperature = 25.3 °C`,
`battery = 3.30 V`, `status = OK (0)`, `crc ✓`.

Decoding never fails hard:
- a frame shorter than the spec → the missing field is flagged, the frame is **invalid**;
- a wrong `expect` / `const` / `checksum` → that field is flagged, the frame is invalid;
- extra bytes at the end → an `(extra)` field, the frame is invalid.

The summary line shows the decoder name and up to six value fields
(`Demo sensor: seq=7 (0x7), temperature=25.3 °C, …`).

<a id="custom-decoder-reference"></a>

### Custom decoder reference

#### Spec

| key | required | meaning |
|---|---|---|
| `id` | ✔ | 1–64 chars: letters, digits, `-`, `_`, `.`. Must not clash with a built-in (`modbus-rtu`, `modbus-tcp`, `nmea`) or another plugin's decoder. Workspaces refer to decoders by this id. |
| `name` | ✔ | display name |
| `description` | | shown in the decoder picker |
| `fields` | ✔ | 1–256 field objects, read in order |

#### Field types

| `type` | size | value shown |
|---|---|---|
| `u8`, `i8` | 1 | integer |
| `u16le`, `u16be`, `i16le`, `i16be` | 2 | integer (little / big endian) |
| `u32le`, `u32be`, `i32le`, `i32be` | 4 | integer |
| `f32le`, `f32be` | 4 | IEEE-754 float |
| `bytes` | `len` | hex (`01 02 0A`, first 64 bytes) |
| `ascii` | `len` or `until` | text (control characters escaped: `\r`, `\x01`) |
| `checksum` | 1, 2 or 4 (by kind) | checksum bytes, ✓ or ✗ with the expected value |
| `const` | length of `expect` | fixed bytes, e.g. a sync header |

Plain integers are shown as `170 (0xAA)`; with `scale`/`offset`/`unit`/`decimals` as `25.3 °C`.

#### Field options

| option | applies to | meaning |
|---|---|---|
| `name` | all (required) | unique within the spec |
| `len` | `bytes`, `ascii` | a number (bytes); the **name of an earlier integer field** holding the length (e.g. a length byte); or `"rest"` |
| `until` | `ascii` | terminator byte: a number (`10`) or one character (`"\n"`, `";"`). The terminator is consumed but not shown. |
| `expect` | integers, floats, `ascii`, `bytes`, `const` (required) | expected value: integer (`170` or `"0xAA"`), number, text, or hex string / byte array (`"AA 55"`, `[170, 85]`). A mismatch flags the field. |
| `scale`, `offset` | integers, floats | shown value = raw × `scale` + `offset` |
| `decimals` | integers, floats | fixed number of decimals (0–12); default: as many as needed |
| `unit` | integers, floats | appended to the value (max 32 chars) |
| `enum` | integers, `ascii` | `{ "raw value": "label" }`; keys may be decimal or `0x` hex for integers. Shown as `Label (raw)`. |
| `checksum` | `checksum` (required) | `crc16Modbus` (2 bytes, little-endian), `crc16Ccitt` (2 bytes, big-endian), `crc32` (4 bytes, little-endian), `xor8`, `sum8`, `lrc` (1 byte) |
| `from`, `to` | `checksum` | byte range `[from, to)` the checksum covers; defaults: `from = 0`, `to` = start of the checksum field |

A `bytes`/`ascii` field **without** `len`/`until` takes everything up to the fixed-size
fields that follow it — ideal for `header | payload… | crc`. It is an error if such a field
is followed by another variable-length field.

#### Validation

Specs are checked when plugins load; any error makes the plugin broken with a precise
message (`decoder 'x': field #3 'temp': unknown type 'i16'`). Checked: id/name, field count,
unknown keys (typos such as `"scal"`), types, option/type combinations, `len` references,
`expect` ranges (e.g. `300` for a `u8`), enum keys, checksum kind and range.

#### Example: length-prefixed packet

```json
{
  "id": "lp-packet",
  "name": "Length-prefixed packet",
  "fields": [
    { "name": "stx", "type": "u8", "expect": 2 },
    { "name": "len", "type": "u8" },
    { "name": "cmd", "type": "u8", "enum": { "0x10": "Read", "0x11": "Write" } },
    { "name": "payload", "type": "bytes", "len": "len" },
    { "name": "label", "type": "ascii", "until": ";" },
    { "name": "xor", "type": "checksum", "checksum": "xor8", "from": 1 }
  ]
}
```
