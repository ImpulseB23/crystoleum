import { expect, it } from "vitest";
import { clock, replayLengths } from "./length";

it("shows whole seconds as minutes and seconds", () => {
  expect(clock(0)).toBe("0:00");
  expect(clock(125)).toBe("2:05");
  expect(clock(60.7)).toBe("1:00");
});

it("rounds up a length a hair under a whole second", () => {
  expect(clock(59.9995)).toBe("1:00");
});

it("never goes below zero", () => {
  expect(clock(-3)).toBe("0:00");
});

it("offers replay lengths in rising order", () => {
  expect(replayLengths).toEqual([...replayLengths].sort((a, b) => a - b));
});
