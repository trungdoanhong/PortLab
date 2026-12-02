// AT modem smoke test / Kiểm tra nhanh modem AT (ESP-AT, SIM800, 4G…).
// Run it from a serial session (115200, delimiter CRLF framing).
// Chạy từ một phiên serial; mỗi lệnh phải trả về "OK" trong thời gian cho phép.

const commands = [
  { cmd: "AT", expect: "OK" },
  { cmd: "ATE0", expect: "OK" },          // echo off: replies no longer repeat the command
  { cmd: "ATI", expect: "OK", show: true },
  { cmd: "AT+GMR", expect: "OK", show: true, timeout: 3000 },
  { cmd: "AT+CSQ", expect: "\\+CSQ: \\d+,\\d+", kind: "regex", show: true },
];

for (const c of commands) {
  send(c.cmd, { lineEnding: "crlf" });
  try {
    const reply = waitFor(c.expect, { kind: c.kind || "text", timeout: c.timeout || 1000 });
    if (c.show) log(`${c.cmd} → ${reply.trim()}`);
    expect(true, `${c.cmd} answered`);
  } catch (e) {
    expect(false, `${c.cmd}: ${e.message}`);
  }
  sleep(100);
}

// Signal quality: AT+CSQ → "+CSQ: <rssi>,<ber>", rssi 0-31 (99 = unknown).
send("AT+CSQ", { lineEnding: "crlf" });
const csq = read({ timeout: 1000 });
if (csq) {
  const m = /\+CSQ:\s*(\d+)/.exec(csq);
  if (m) {
    const rssi = Number(m[1]);
    expect(rssi !== 99, `signal known (rssi=${rssi}, ≈ ${-113 + 2 * rssi} dBm)`);
  }
}
