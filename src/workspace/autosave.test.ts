// @vitest-environment node
import { describe, expect, it } from "vitest";
import { joinPath, workspaceContent } from "./autosave";
import { emptyWorkspace } from "./store";

describe("joinPath", () => {
  it("uses the separator of the directory", () => {
    expect(
      joinPath("/Users/a/Library/x/workspaces", "autosave.portlab.json"),
    ).toBe("/Users/a/Library/x/workspaces/autosave.portlab.json");
    expect(joinPath("C:\\Users\\a\\AppData\\workspaces", "f.json")).toBe(
      "C:\\Users\\a\\AppData\\workspaces\\f.json",
    );
    expect(joinPath("/tmp/", "f.json")).toBe("/tmp/f.json");
  });
});

describe("workspaceContent", () => {
  it("ignores layout-only differences and sees macro changes", () => {
    const a = emptyWorkspace("W");
    const b = { ...a, layout: { v: 1 } };
    expect(workspaceContent(a)).toBe(workspaceContent(b));
    const c = {
      ...a,
      macros: [{ id: "m1", label: "AT", payload: { data: "AT" } }],
    };
    expect(workspaceContent(a)).not.toBe(workspaceContent(c));
  });
});
