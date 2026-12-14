import { describe, expect, it } from "vitest";
import { compareVersions, notesSince, RELEASE_NOTES } from "./releaseNotes";

describe("compareVersions", () => {
  it("orders numerically, not as text", () => {
    expect(compareVersions("0.10.0", "0.9.0")).toBeGreaterThan(0);
    expect(compareVersions("0.8.1", "0.8.10")).toBeLessThan(0);
    expect(compareVersions("1.0.0", "1.0.0")).toBe(0);
  });
});

describe("notesSince", () => {
  it("gives the newest note in the range", () => {
    expect(notesSince("0.0.0", "0.8.1")?.version).toBe("0.8.1");
    expect(notesSince("0.7.0", "0.8.0")?.version).toBe("0.8.0");
  });

  it("has nothing for the same or an older version", () => {
    expect(notesSince("0.8.1", "0.8.1")).toBeUndefined();
    expect(notesSince("0.9.0", "0.8.1")).toBeUndefined();
  });
});

describe("RELEASE_NOTES", () => {
  it("lists each version once, newest first", () => {
    const versions = RELEASE_NOTES.map((n) => n.version);
    expect(new Set(versions).size).toBe(versions.length);
    expect(versions).toEqual([...versions].sort((a, b) => compareVersions(b, a)));
  });

  it("gives every note a headline and something to show", () => {
    for (const note of RELEASE_NOTES) {
      expect(note.headline).not.toBe("");
      expect(note.features.length).toBeGreaterThan(0);
    }
  });
});
