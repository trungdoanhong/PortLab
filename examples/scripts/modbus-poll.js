// Modbus RTU poll loop / Đọc thanh ghi Modbus RTU theo chu kỳ.
// Reads holding registers 0..3 of slave 1 every second, 10 times, and logs the values.
// Use a serial session (e.g. 9600 8N1) with timeout framing (≈ 10 ms).

const SLAVE = 1;
const START = 0;
const COUNT = 4;
const ROUNDS = 10;

const h2 = (n) => n.toString(16).padStart(2, "0");
const request = [SLAVE, 0x03, START >> 8, START & 0xff, COUNT >> 8, COUNT & 0xff].map(h2).join(" ");

for (let i = 1; i <= ROUNDS; i++) {
  sendHex(request, { checksum: "crc16Modbus" }); // CRC appended low byte first
  let frame;
  try {
    // Reply: slave, 0x03, byte count, data…, CRC (or slave, 0x83, code, CRC on error).
    frame = waitFor(h2(SLAVE) + " ??", { kind: "hex", timeout: 1000, bytes: true });
  } catch (e) {
    expect(false, `poll ${i}: no reply`);
    continue;
  }
  if (frame[1] === 0x83) {
    expect(false, `poll ${i}: exception code ${frame[2]}`);
  } else if (frame[1] === 0x03 && frame[2] === COUNT * 2 && frame.length === 5 + COUNT * 2) {
    const regs = [];
    for (let r = 0; r < COUNT; r++) regs.push((frame[3 + 2 * r] << 8) | frame[4 + 2 * r]);
    log(`poll ${i}: ${regs.join(", ")}`);
    expect(true, `poll ${i}: ${COUNT} registers`);
  } else {
    expect(false, `poll ${i}: unexpected frame ${hex(frame)}`);
  }
  sleep(1000);
}
