import { describe, expect, it } from "vitest";
import { MEDIA_PATH, resolveMediaPath } from "./medialinks";

const find = (s: string) => [...s.matchAll(MEDIA_PATH)].map((m) => m[1]);

describe("media links", () => {
  it("finds media paths in output", () => {
    expect(find(String.raw`Saved screenshot to C:\dev\app\shots\home.png`)).toEqual([String.raw`C:\dev\app\shots\home.png`]);
    expect(find("wrote ./out/frame-01.jpg and ../clip.mp4")).toEqual(["./out/frame-01.jpg", "../clip.mp4"]);
    expect(find('"assets/logo.svg",')).toEqual(["assets/logo.svg"]);
    expect(find("open /c/Users/me/a.webp now")).toEqual(["/c/Users/me/a.webp"]);
    expect(find("see shot.PNG")).toEqual(["shot.PNG"]);
    expect(find(String.raw`Recording saved: C:\Users\me\Documents\Hivetty\recordings\ws-20261217-101500.cast`)).toEqual([String.raw`C:\Users\me\Documents\Hivetty\recordings\ws-20261217-101500.cast`]);
  });

  it("ignores non-media and urls", () => {
    expect(find("src/main.rs and notes.txt")).toEqual([]);
    expect(find("https://example.com/a.png")).toEqual([]);
    expect(find("image.pngx")).toEqual([]);
  });

  it("resolves paths", () => {
    expect(resolveMediaPath("./out/a.png", String.raw`C:\dev\app`)).toBe(String.raw`C:\dev\app\out\a.png`);
    expect(resolveMediaPath("../a.png", String.raw`C:\dev\app`)).toBe(String.raw`C:\dev\a.png`);
    expect(resolveMediaPath("C:/x/a.png", undefined)).toBe(String.raw`C:\x\a.png`);
    expect(resolveMediaPath("/d/pics/a.gif", undefined)).toBe(String.raw`D:\pics\a.gif`);
    expect(resolveMediaPath("a.png", undefined)).toBeNull();
  });
});
