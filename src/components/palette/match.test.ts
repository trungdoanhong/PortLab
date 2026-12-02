// @vitest-environment node
import { describe, expect, it } from "vitest";
import { filterAndRank, normalize, scoreCommand } from "./match";

const cmds = [
  { id: "chart", title: "Thêm bảng: Biểu đồ dữ liệu", group: "Bảng", keywords: ["chart", "plot"] },
  { id: "decoder", title: "Thêm bảng: Giải mã giao thức", group: "Bảng", keywords: ["modbus", "nmea"] },
  { id: "save", title: "Lưu workspace", group: "Workspace", keywords: ["save"] },
  { id: "settings", title: "Cài đặt", group: "Ứng dụng", keywords: ["settings", "preferences"] },
  { id: "dong", title: "Đóng phiên", group: "Kết nối" },
];

describe("palette normalization", () => {
  it("strips Vietnamese diacritics and đ", () => {
    expect(normalize("Biểu đồ Dữ LIỆU")).toBe("bieu do du lieu");
    expect(normalize("  Đóng   phiên ")).toBe("dong phien");
    expect(normalize("Cài đặt")).toBe("cai dat");
  });
});

describe("palette matching", () => {
  it("matches without diacritics", () => {
    expect(scoreCommand("bieu do", cmds[0])).toBeGreaterThan(0);
    expect(scoreCommand("dong", cmds[4])).toBeGreaterThan(0);
    expect(scoreCommand("cai dat", cmds[3])).toBeGreaterThan(0);
  });
  it("matches keywords and requires every word", () => {
    expect(scoreCommand("modbus", cmds[1])).toBeGreaterThan(0);
    expect(scoreCommand("modbus bieu", cmds[1])).toBe(0);
  });
  it("supports fuzzy subsequences", () => {
    expect(scoreCommand("lws", cmds[2])).toBeGreaterThan(0);
    expect(scoreCommand("zzz", cmds[2])).toBe(0);
  });
  it("ranks prefix matches first", () => {
    expect(filterAndRank(cmds, "cai")[0].id).toBe("settings");
    expect(filterAndRank(cmds, "giai ma")[0].id).toBe("decoder");
    expect(filterAndRank(cmds, "save").map((c) => c.id)).toEqual(["save"]);
  });
  it("returns everything for an empty query, in order", () => {
    expect(filterAndRank(cmds, "  ").map((c) => c.id)).toEqual(cmds.map((c) => c.id));
  });
});
