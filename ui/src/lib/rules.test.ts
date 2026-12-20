import { describe, expect, it } from "vitest";
import { effectiveConfig, inQuietHours, parseHhmm } from "./termutil";

describe("follow OS theme", () => {
  const c = { theme: "Campbell", ui_theme: "Honeycomb", follow_os_theme: true, light_theme: "Solarized Light", light_ui_theme: "Porcelain" };
  it("swaps in the light pair only in light mode with following on", () => {
    expect(effectiveConfig(c, false).theme).toBe("Campbell");
    expect(effectiveConfig(c, true)).toMatchObject({ theme: "Solarized Light", ui_theme: "Porcelain" });
    expect(effectiveConfig({ ...c, follow_os_theme: false }, true).theme).toBe("Campbell");
    expect(effectiveConfig({ ...c, light_theme: undefined, light_ui_theme: undefined }, true)).toMatchObject({ theme: "Hivetty Light", ui_theme: "match" });
  });
});

describe("quiet hours", () => {
  it("matches the backend rule", () => {
    expect(parseHhmm("07:05")).toBe(425);
    expect(parseHhmm("24:00")).toBeNull();
    const night = { enabled: true, start: "22:00", end: "08:00" };
    expect(inQuietHours(night, 23 * 60)).toBe(true);
    expect(inQuietHours(night, 7 * 60 + 59)).toBe(true);
    expect(inQuietHours(night, 8 * 60)).toBe(false);
    expect(inQuietHours({ ...night, enabled: false }, 23 * 60)).toBe(false);
    expect(inQuietHours({ enabled: true, start: "12:00", end: "13:30" }, 12 * 60 + 45)).toBe(true);
    expect(inQuietHours({ enabled: true, start: "12:00", end: "bogus" }, 12 * 60 + 45)).toBe(false);
    expect(inQuietHours(undefined, 0)).toBe(false);
  });
});
