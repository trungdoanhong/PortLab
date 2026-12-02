// Built-in example snippets for the Script panel (API: docs/scripting.md).

export interface ScriptExample {
  id: string;
  /** i18n key of the menu label */
  labelKey: string;
  code: string;
}

export const EXAMPLES: ScriptExample[] = [
  {
    id: "at",
    labelKey: "script.ex.at",
    code: `// AT modem smoke test
const cmds = [
  ["AT", "OK"],
  ["ATE0", "OK"],
  ["ATI", "OK"],
  ["AT+GMR", "OK"],
];

for (const [cmd, want] of cmds) {
  send(cmd, { lineEnding: "crlf" });
  try {
    const reply = waitFor(want, { timeout: 1500 });
    expect(reply.includes(want), \`\${cmd} → \${want}\`);
  } catch (e) {
    expect(false, \`\${cmd}: \${e.message}\`);
  }
  sleep(100);
}

send("AT+CSQ", { lineEnding: "crlf" });
const csq = read({ timeout: 1000 });
log("CSQ:", csq ?? "(no reply)");
`,
  },
  {
    id: "modbus",
    labelKey: "script.ex.modbus",
    code: `// Modbus RTU poll: read 4 holding registers from slave 1, 5 times
for (let i = 0; i < 5; i++) {
  sendHex("01 03 00 00 00 04", { checksum: "crc16Modbus" });
  const b = waitFor("01 03 08", { kind: "hex", timeout: 1000, bytes: true });
  const regs = [];
  for (let r = 0; r < 4; r++) regs.push((b[3 + r * 2] << 8) | b[4 + r * 2]);
  expect(b.length >= 13, \`poll \${i + 1}: \${regs.join(", ")}\`);
  sleep(1000);
}
`,
  },
  {
    id: "latency",
    labelKey: "script.ex.latency",
    code: `// Round-trip latency with an echo device
const N = 20;
const times = [];
for (let i = 0; i < N; i++) {
  const token = "PING" + i;
  const t0 = Date.now();
  send(token, { lineEnding: "lf" });
  try {
    waitFor(token, { timeout: 1000 });
    times.push(Date.now() - t0);
  } catch (e) {
    warn("lost", token);
  }
}
expect(times.length === N, \`\${times.length}/\${N} replies\`);
if (times.length) {
  const avg = times.reduce((a, b) => a + b, 0) / times.length;
  log(\`min \${Math.min(...times)} ms · avg \${avg.toFixed(1)} ms · max \${Math.max(...times)} ms\`);
}
`,
  },
];

export const DEFAULT_CODE = `// Ctrl/Cmd+Enter to run. API: send, sendHex, waitFor, read, expect, sleep, log
send("AT", { lineEnding: "crlf" });
const reply = waitFor("OK", { timeout: 1000 });
expect(reply.includes("OK"), "device answers OK");
`;
