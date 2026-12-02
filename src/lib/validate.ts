// Form validation for the network tab. Returns an i18n key or null when valid.

export function validateHost(host: string): string | null {
  const h = host.trim();
  if (!h) return "valid.hostRequired";
  if (/\s/.test(h)) return "valid.hostInvalid";
  if (/^[\d.]+$/.test(h)) {
    const parts = h.split(".");
    if (parts.length !== 4 || parts.some((p) => p === "" || Number(p) > 255 || p.length > 3)) return "valid.ipInvalid";
    return null;
  }
  if (h.startsWith("[") || h.includes(":")) {
    // IPv6 literal
    return /^\[?[0-9a-fA-F:.]+\]?$/.test(h) ? null : "valid.hostInvalid";
  }
  if (!/^[a-zA-Z0-9]([a-zA-Z0-9-]{0,62}[a-zA-Z0-9])?(\.[a-zA-Z0-9]([a-zA-Z0-9-]{0,62}[a-zA-Z0-9])?)*\.?$/.test(h))
    return "valid.hostInvalid";
  return null;
}

/** allowZero: 0 = let the OS pick (UDP local port). */
export function validatePort(value: string, allowZero = false): string | null {
  const v = value.trim();
  if (!v) return "valid.portRequired";
  if (!/^\d+$/.test(v)) return "valid.portInvalid";
  const n = Number(v);
  if (n > 65535 || (n === 0 && !allowZero)) return "valid.portRange";
  return null;
}

export function validateBaud(value: string): string | null {
  const v = value.trim();
  if (!/^\d+$/.test(v)) return "valid.baudInvalid";
  const n = Number(v);
  if (n < 50 || n > 20_000_000) return "valid.baudInvalid";
  return null;
}
