# Script kiểm thử (JavaScript) · Test scripts

[Tiếng Việt](#tiếng-việt) · [English](#english)

---

## Tiếng Việt

PortLab chạy script JavaScript để tự động hoá việc kiểm thử thiết bị: gửi lệnh,
chờ phản hồi, kiểm tra kết quả và đếm số lần đạt / không đạt. Script chạy bằng
QuickJS (ES2023: `let`/`const`, arrow function, template string, destructuring,
`async`/`await`…) trong một môi trường cách ly.

### Chạy script

- Mở bảng **Script** (nút "+ Thêm bảng" hoặc Ctrl/Cmd+K → "Script"), dán hoặc mở
  một file `.js` rồi bấm **Chạy**.
- Script chạy trên **phiên đang mở** (phiên mặc định). Có thể chọn phiên khác cho
  từng lệnh bằng tuỳ chọn `{ session: id }`.
- Bấm **Dừng** để dừng ngay lập tức, kể cả khi script đang kẹt trong vòng lặp vô hạn.
- Khi kết thúc, PortLab hiển thị số kiểm tra **đạt / không đạt**, thời gian chạy và lỗi (nếu có).

Kết quả `ok` chỉ đúng khi script chạy hết **và** không có `expect()` nào thất bại.

### Ví dụ nhanh

```js
// Kiểm tra modem AT
send("AT", { lineEnding: "crlf" });
const reply = waitFor("OK", { timeout: 1000 });
expect(reply.includes("OK"), "modem trả lời OK");

send("AT+CSQ", { lineEnding: "crlf" });
const csq = waitFor("\\+CSQ: (\\d+)", { kind: "regex" });
log("Sóng:", csq.trim());
```

### Tham chiếu API

Tất cả hàm đều **đồng bộ**: script dừng lại chờ cho tới khi lệnh xong (không cần
`await`, nhưng có thể dùng `await` nếu muốn).

#### `send(data, opts?)` → số byte đã gửi

Gửi dữ liệu tới phiên.

| tham số | ý nghĩa |
|---|---|
| `data` | chuỗi, hoặc mảng byte `[0x01, 0x03]` / `Uint8Array` |
| `opts.format` | `"ascii"` (mặc định), `"hex"` (`"01 03 0A FF"`), `"escaped"` (`"AT\\r\\n"`, `\xNN`) |
| `opts.checksum` | `"none"`, `"crc16Modbus"`, `"crc16Ccitt"`, `"crc32"`, `"xor8"`, `"sum8"`, `"lrc"` — nối vào cuối dữ liệu |
| `opts.lineEnding` | `"none"` (mặc định), `"cr"`, `"lf"`, `"crlf"` — nối sau checksum |
| `opts.session` | id phiên (mặc định: phiên đang chạy script) |
| `opts.peer` | TCP server / UDP: gửi cho một client cụ thể, ví dụ `"192.168.1.20:50123"` (mặc định: tất cả) |

Chuỗi JavaScript đã hỗ trợ sẵn `\r`, `\n`, `\x1B`… nên `send("AT\r\n")` là đủ.

#### `sendHex(hex, opts?)` → số byte đã gửi

Như `send(hex, { format: "hex", ... })`. Ví dụ `sendHex("01 03 00 00 00 0A", { checksum: "crc16Modbus" })`.

#### `waitFor(pattern, opts?)` → nội dung khung khớp

Chờ khung **nhận (RX)** khớp với mẫu. Ném lỗi khi hết thời gian.

| tham số | ý nghĩa |
|---|---|
| `pattern` | chuỗi cần tìm |
| `opts.kind` | `"text"` (mặc định, tìm chuỗi con), `"regex"`, `"hex"` (`"0D 0A"`, `"??"` = byte bất kỳ) |
| `opts.timeout` | mili-giây, mặc định 5000. Có thể truyền thẳng một số: `waitFor("OK", 2000)` |
| `opts.session` | chỉ xét khung của phiên này (mặc định: phiên của script) |
| `opts.caseSensitive` | mặc định `true` |
| `opts.bytes` | `true` → trả về mảng byte thay vì chuỗi (dùng cho giao thức nhị phân) |

Cách hoạt động:
- PortLab **ghi nhớ mọi khung nhận được từ lúc script bắt đầu**, nên phản hồi đến
  ngay sau `send()` (trước khi gọi `waitFor()`) vẫn không bị mất.
- Mỗi khung được so khớp riêng (theo cách chia khung của phiên). Khung khớp và mọi
  khung trước nó (của cùng phiên) được "tiêu thụ" — lần `waitFor()` sau chỉ xét khung mới hơn.
- Chuỗi trả về là UTF-8 (byte lỗi hiển thị thành `�`); dùng `bytes: true` để lấy dữ liệu gốc.

#### `read(opts?)` → chuỗi, mảng byte hoặc `null`

Lấy khung nhận kế tiếp (chưa được tiêu thụ). Trả về `null` nếu hết thời gian.
Tuỳ chọn: `timeout` (mặc định 5000), `session`, `bytes`.

#### `expect(điều_kiện, thông_báo)` → `true`/`false`

Ghi nhận một kiểm tra: tăng bộ đếm **đạt** hoặc **không đạt** và in `✔ thông_báo`
hoặc `✘ thông_báo`. **Không** ném lỗi — script chạy tiếp.

#### `sleep(ms)`

Tạm dừng. Có thể dừng ngay bằng nút **Dừng**.

#### `log(...)`, `warn(...)`, `error(...)`, `console.log/info/warn/error/debug`

In ra bảng Script. Đối tượng được in dạng JSON.

#### `sessions()` → `[{ id, name, state }]`

Danh sách phiên đang mở. `state`: `"connecting"`, `"connected"`, `"reconnecting"`, `"closed"`, `"error"`.

#### `hex(x)` / `ascii(bytes)`

- `hex("AT")` → `"41 54"`; `hex([1, 255])` → `"01 FF"`.
- `ascii([79, 75])` → `"OK"`.

#### Lỗi

Lỗi không được bắt (`throw`, `waitFor` hết giờ, lỗi cú pháp…) kết thúc script, kèm số dòng:
`Error: waitFor timeout after 1000 ms: 'OK' (line 3)`. Dùng `try { … } catch (e) { … }` để tự xử lý.

### Giới hạn và an toàn

- Không có truy cập file, mạng, `require`/`import` hay tiến trình — script chỉ nói
  chuyện với thiết bị qua các hàm ở trên.
- Bộ nhớ tối đa **64 MB**; thời gian tối đa **10 phút** mỗi lần chạy (mặc định).
- Không có `setTimeout`/`setInterval`: dùng `sleep()` và vòng lặp.
- Tối đa 16 script chạy cùng lúc; mã nguồn tối đa 1 MB.
- In quá 1000 dòng/giây sẽ bị lược bớt (có cảnh báo).
- Vòng lặp vô hạn, đệ quy quá sâu hay dùng hết bộ nhớ chỉ làm **script đó** dừng với lỗi;
  ứng dụng vẫn chạy bình thường.

### Ví dụ có sẵn

Thư mục [`examples/scripts`](../examples/scripts):

| file | nội dung |
|---|---|
| `at-modem-smoke.js` | gửi AT, ATE0, ATI, AT+GMR, AT+CSQ và kiểm tra phản hồi |
| `modbus-poll.js` | đọc 4 thanh ghi Modbus RTU mỗi giây, tách giá trị từ khung nhị phân |
| `echo-latency.js` | đo độ trễ vòng (min / trung bình / max) với thiết bị echo |

Plugin mẫu [`examples/plugins/demo-sensor`](../examples/plugins/demo-sensor) có thêm `scripts/selftest.js`.

---

## English

PortLab runs JavaScript test scripts to automate device testing: send commands,
wait for replies, check results and count passes / failures. Scripts run on
QuickJS (ES2023: `let`/`const`, arrow functions, template strings, destructuring,
`async`/`await`…) in a sandbox.

### Running a script

- Open the **Script** panel ("+ Add panel" or Ctrl/Cmd+K → "Script"), paste or open a
  `.js` file and press **Run**.
- The script runs against the **current session** (the default session). Any call can
  target another session with `{ session: id }`.
- **Stop** ends the run immediately, even inside an infinite loop.
- When the run ends PortLab shows the **passed / failed** counts, the duration and the error, if any.

A run is `ok` only if the script ran to the end **and** no `expect()` failed.

### Quick example

```js
// AT modem check
send("AT", { lineEnding: "crlf" });
const reply = waitFor("OK", { timeout: 1000 });
expect(reply.includes("OK"), "modem answers OK");

send("AT+CSQ", { lineEnding: "crlf" });
const csq = waitFor("\\+CSQ: (\\d+)", { kind: "regex" });
log("Signal:", csq.trim());
```

### API reference

Every function is **synchronous**: the script blocks until the call finishes (no
`await` needed, though top-level `await` works too).

#### `send(data, opts?)` → bytes written

| parameter | meaning |
|---|---|
| `data` | a string, or a byte array `[0x01, 0x03]` / `Uint8Array` |
| `opts.format` | `"ascii"` (default), `"hex"` (`"01 03 0A FF"`), `"escaped"` (`"AT\\r\\n"`, `\xNN`) |
| `opts.checksum` | `"none"`, `"crc16Modbus"`, `"crc16Ccitt"`, `"crc32"`, `"xor8"`, `"sum8"`, `"lrc"` — appended to the data |
| `opts.lineEnding` | `"none"` (default), `"cr"`, `"lf"`, `"crlf"` — appended after the checksum |
| `opts.session` | session id (default: the script's session) |
| `opts.peer` | TCP server / UDP: send to one client, e.g. `"192.168.1.20:50123"` (default: all) |

JavaScript strings already understand `\r`, `\n`, `\x1B`…, so `send("AT\r\n")` just works.
Unknown option names are an error (catches typos such as `lineending`).

#### `sendHex(hex, opts?)` → bytes written

Same as `send(hex, { format: "hex", ... })`, e.g. `sendHex("01 03 00 00 00 0A", { checksum: "crc16Modbus" })`.

#### `waitFor(pattern, opts?)` → text of the matching frame

Waits for a **received (RX)** frame that matches. Throws on timeout.

| parameter | meaning |
|---|---|
| `pattern` | what to look for |
| `opts.kind` | `"text"` (default, substring), `"regex"`, `"hex"` (`"0D 0A"`, `"??"` = any byte) |
| `opts.timeout` | milliseconds, default 5000. A plain number works too: `waitFor("OK", 2000)` |
| `opts.session` | only frames of this session (default: the script's session) |
| `opts.caseSensitive` | default `true` |
| `opts.bytes` | `true` → return a byte array instead of text (binary protocols) |

How it works:
- PortLab **buffers every frame received since the script started**, so a reply that
  arrives right after `send()` — before `waitFor()` is called — is never missed.
- Each frame is matched on its own (as split by the session's framing). The matching
  frame and every earlier frame of the same session are consumed; the next `waitFor()`
  only sees newer frames.
- The returned text is lossy UTF-8; use `bytes: true` for the raw data.

#### `read(opts?)` → text, byte array or `null`

Returns the next unconsumed RX frame, or `null` on timeout. Options: `timeout`
(default 5000), `session`, `bytes`.

#### `expect(condition, message)` → `true`/`false`

Records a check: increments **passed** or **failed** and logs `✔ message` or
`✘ message`. It does **not** throw; the script continues.

#### `sleep(ms)`

Pauses the script; **Stop** interrupts it immediately.

#### `log(...)`, `warn(...)`, `error(...)`, `console.log/info/warn/error/debug`

Write to the Script panel. Objects are printed as JSON.

#### `sessions()` → `[{ id, name, state }]`

Open sessions. `state` is `"connecting"`, `"connected"`, `"reconnecting"`, `"closed"` or `"error"`.

#### `hex(x)` / `ascii(bytes)`

- `hex("AT")` → `"41 54"`; `hex([1, 255])` → `"01 FF"`.
- `ascii([79, 75])` → `"OK"`.

#### Errors

An uncaught error (`throw`, a `waitFor` timeout, a syntax error…) ends the run and is
reported with its line: `Error: waitFor timeout after 1000 ms: 'OK' (line 3)`.
Use `try { … } catch (e) { … }` to handle errors yourself.

### Limits and safety

- No file, network, `require`/`import` or process access — scripts only talk to
  devices through the functions above.
- **64 MB** memory and **10 minutes** run time per run (default; the UI may pass another limit).
- No `setTimeout`/`setInterval`: use `sleep()` and loops.
- At most 16 scripts run at once; source code up to 1 MB.
- More than 1000 log lines per second are dropped (with a warning).
- Infinite loops, runaway recursion or memory exhaustion only end **that script** with
  an error; the app keeps running.

### Events (for UI / integrators)

| event | when |
|---|---|
| `scriptLog { runId, level, message }` | every `log`/`warn`/`error`/`expect` line, and the final error |
| `scriptDone { result: { runId, ok, passed, failed, durationMs, error } }` | once, when the run ends (`error` is `"stopped"` after Stop, `"timeout after N ms"` on timeout) |

### Bundled examples

[`examples/scripts`](../examples/scripts):

| file | what it does |
|---|---|
| `at-modem-smoke.js` | sends AT, ATE0, ATI, AT+GMR, AT+CSQ and checks the replies |
| `modbus-poll.js` | reads 4 Modbus RTU holding registers every second and parses the binary reply |
| `echo-latency.js` | measures round-trip time (min / avg / max) against an echo device |

The sample plugin [`examples/plugins/demo-sensor`](../examples/plugins/demo-sensor) adds `scripts/selftest.js`.
