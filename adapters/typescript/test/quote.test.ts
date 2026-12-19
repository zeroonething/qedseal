import { describe, expect, it } from "vitest";
import { shellQuote } from "../src/stryker.js";

describe("shellQuote", () => {
  it("leaves plain arguments alone", () => {
    expect(shellQuote("src/pricing.ts", "linux")).toBe("src/pricing.ts");
    expect(shellQuote("--num-runs=200", "win32")).toBe("--num-runs=200");
  });

  it("quotes for sh", () => {
    expect(shellQuote("it's here", "linux")).toBe(`'it'\\''s here'`);
  });

  it("quotes for Windows with backslash and quote rules", () => {
    expect(shellQuote("C:\\Program Files\\x", "win32")).toBe(`"C:\\Program Files\\x"`);
    expect(shellQuote('say "hi"', "win32")).toBe(`"say \\"hi\\""`);
    expect(shellQuote('a\\"b', "win32")).toBe(`"a\\\\\\"b"`);
    expect(shellQuote("C:\\dir with space\\", "win32")).toBe(`"C:\\dir with space\\\\"`);
  });
});
