// @vitest-environment node
import { describe, expect, it } from "vitest";
import { aliasError, portDisplayName } from "./portName";

describe("portDisplayName", () => {
  it("prefers the user's name", () => {
    expect(
      portDisplayName({
        alias: "Bench PLC",
        friendlyName: "USB Serial (CH340)",
      }),
    ).toBe("Bench PLC");
  });
  it("falls back to the friendly name for empty/missing aliases", () => {
    expect(
      portDisplayName({ alias: "  ", friendlyName: "ESP32 (CP2102)" }),
    ).toBe("ESP32 (CP2102)");
    expect(portDisplayName({ friendlyName: "ESP32 (CP2102)" })).toBe(
      "ESP32 (CP2102)",
    );
  });
});

describe("aliasError", () => {
  it("accepts normal names, including Vietnamese", () => {
    expect(aliasError("PLC tầng 2")).toBeNull();
  });
  it("rejects long names and control characters", () => {
    expect(aliasError("x".repeat(65))).toBe("tooLong");
    expect(aliasError("a\tb")).toBe("control");
  });
});
