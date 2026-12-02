// Echo latency test / Đo độ trễ vòng (echo).
// For a device or server that echoes what it receives (loopback cable, echo server…).
// Sends 20 numbered probes and reports min / average / max round-trip time.

const PROBES = 20;
const times = [];

for (let i = 0; i < PROBES; i++) {
  const token = `PING-${i}-${Date.now()}`;
  const t0 = Date.now();
  send(token + "\n");
  try {
    waitFor(token, { timeout: 2000 });
    times.push(Date.now() - t0);
  } catch (e) {
    warn(`probe ${i} lost`);
  }
  sleep(50);
}

expect(times.length === PROBES, `${times.length}/${PROBES} probes answered`);
if (times.length > 0) {
  const sum = times.reduce((a, b) => a + b, 0);
  log(`round trip: min ${Math.min(...times)} ms, avg ${(sum / times.length).toFixed(1)} ms, max ${Math.max(...times)} ms`);
}
