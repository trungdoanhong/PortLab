// Demo sensor self-test / Tự kiểm tra cảm biến demo.
// Sends the read command (AA 55 01 + CRC) 5 times and checks every reply:
// header AA 55, length 10 bytes, temperature within -40..85 °C, status OK.
// Gửi lệnh đọc 5 lần và kiểm tra từng khung trả về.

const ROUNDS = 5;

for (let i = 1; i <= ROUNDS; i++) {
  sendHex("AA 55 01", { checksum: "crc16Modbus" });
  let frame;
  try {
    frame = waitFor("AA 55", { kind: "hex", timeout: 2000, bytes: true });
  } catch (e) {
    expect(false, `round ${i}: no reply (${e.message})`);
    continue;
  }
  log(`round ${i}: ${hex(frame)}`);
  expect(frame.length === 10, `round ${i}: frame is 10 bytes`);
  const raw = (frame[3] << 8) | frame[4];
  const temp = (raw & 0x8000 ? raw - 0x10000 : raw) / 10;
  expect(temp >= -40 && temp <= 85, `round ${i}: temperature ${temp} °C in range`);
  expect(frame[7] === 0, `round ${i}: status OK`);
  sleep(200);
}
