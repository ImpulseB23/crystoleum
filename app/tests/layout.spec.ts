// Opens every screen of the built app at a range of window sizes and fails on anything that
// spills out of its place: a page that scrolls sideways, an element past the edge of the
// window, two controls on top of each other, or text cut off without an ellipsis.
//
// It drives the real app over the webview's debugging port and only looks: it touches no
// clip, and the only setting it can change is marking the first-run tour as seen.
import { spawn, type ChildProcess } from "node:child_process";
import { fileURLToPath } from "node:url";
import { chromium, expect, test, type Browser, type Page } from "@playwright/test";

const exe = fileURLToPath(new URL("../../target/release/crystoleum.exe", import.meta.url));
const port = 9333;

const sizes = [
  [820, 560],
  [820, 860],
  [960, 640],
  [1040, 860],
  [1280, 800],
  [1600, 1000],
  [2560, 1400],
] as const;

let app: ChildProcess;
let browser: Browser;
let page: Page;

test.beforeAll(async () => {
  app = spawn(exe, [], {
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` },
  });
  await expect
    .poll(() => fetch(`http://127.0.0.1:${port}/json/version`).then((r) => r.ok, () => false), { timeout: 20_000 })
    .toBe(true);
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  page = browser.contexts()[0].pages()[0];
  await page.locator("nav").waitFor();
  // The first-run tour covers the window; skipping it is the one thing this writes.
  const skip = page.locator(".tour button", { hasText: "Skip" });
  if (await skip.count()) await skip.click();
});

test.afterAll(async () => {
  await browser?.close();
  app?.kill();
});

/** Everything on the page that's out of place right now, described for a person. */
function problems(): string[] {
  const found: string[] = [];
  const name = (el: Element) => {
    const label = el.getAttribute("aria-label") ?? el.textContent?.trim().replace(/\s+/g, " ").slice(0, 30) ?? "";
    return `<${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? "." + el.className.split(" ")[0] : ""}> "${label}"`;
  };
  const shown = (el: Element) => {
    const box = el.getBoundingClientRect();
    const style = getComputedStyle(el);
    // One pixel or less is the usual way to keep a label for screen readers only.
    return box.width > 1 && box.height > 1 && style.visibility !== "hidden" && Number(style.opacity) > 0;
  };
  // What an element is clipped by: the nearest ancestor that scrolls or hides overflow.
  const clipper = (el: Element) => {
    for (let up = el.parentElement; up; up = up.parentElement) {
      const { overflowX, overflowY } = getComputedStyle(up);
      if (overflowX !== "visible" || overflowY !== "visible") return up;
    }
    return document.documentElement;
  };

  for (const el of document.querySelectorAll<HTMLElement>("body *")) {
    if (!shown(el) || el.closest("svg")) continue;
    const box = el.getBoundingClientRect();
    const style = getComputedStyle(el);

    // Sideways scrolling is only meant where it's asked for.
    if (el.scrollWidth > el.clientWidth + 1 && ["auto", "scroll"].includes(style.overflowX) && !el.matches(".sideways")) {
      found.push(`scrolls sideways: ${name(el)}`);
    }
    // Text cut off with nothing to show for it.
    if (
      el.scrollWidth > el.clientWidth + 1 &&
      style.overflowX === "hidden" &&
      style.textOverflow !== "ellipsis" &&
      [...el.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent?.trim())
    ) {
      found.push(`text cut off: ${name(el)}`);
    }
    // A bordered box whose contents run out over its own edge.
    if (
      el.scrollWidth > el.clientWidth + 1 &&
      style.overflowX === "visible" &&
      parseFloat(style.borderRightWidth) > 0 &&
      style.display !== "inline"
    ) {
      found.push(`contents spill out of: ${name(el)}`);
    }
    // Sticking out of what holds it, sideways. Things scrolled out of view up or down are fine.
    const frame = clipper(el).getBoundingClientRect();
    const inView = box.bottom > frame.top && box.top < frame.bottom;
    if (inView && getComputedStyle(clipper(el)).overflowX === "visible" && (box.right > innerWidth + 1 || box.left < -1)) {
      found.push(`past the edge of the window: ${name(el)}`);
    }
  }

  // A line marked as one line has to stay one: nothing in it may drop to a second row.
  for (const line of document.querySelectorAll<HTMLElement>("[data-one-line]")) {
    const kids = [...line.querySelectorAll<HTMLElement>(":scope > *, :scope > .chosen > *")].filter(shown);
    const tops = kids.map((kid) => kid.getBoundingClientRect().top + kid.getBoundingClientRect().height / 2);
    if (Math.max(...tops) - Math.min(...tops) > 8) found.push(`wrapped onto a second line: ${name(line)}`);
  }

  // Two controls in the same place: the middle of each one has to be its own.
  for (const el of document.querySelectorAll<HTMLElement>("button, select, input, a, [role=slider]")) {
    if (!shown(el) || (el as HTMLButtonElement).disabled) continue;
    const box = el.getBoundingClientRect();
    const frame = clipper(el).getBoundingClientRect();
    const x = box.left + box.width / 2;
    const y = box.top + box.height / 2;
    if (x < frame.left || x > frame.right || y < frame.top || y > frame.bottom) continue;
    if (x < 0 || y < 0 || x > innerWidth || y > innerHeight) continue;
    const top = document.elementFromPoint(x, y);
    if (top && top !== el && !el.contains(top) && !top.contains(el)) {
      const other = top.closest("button, select, input, a, [role=slider]") ?? top;
      if (other !== el && !el.contains(other) && !other.contains(el)) found.push(`covered: ${name(el)} by ${name(other)}`);
    }
  }
  return [...new Set(found)];
}

const tab = (label: string) => page.locator("nav button", { hasText: label }).click();
const clipsView = async (label: string) => {
  await tab("Clips");
  await page.locator(`.views button[aria-label="${label}"]`).click();
};

const screens: Record<string, () => Promise<void>> = {
  "clips, large": () => clipsView("Large"),
  "clips, small": () => clipsView("Small"),
  "clips, list": () => clipsView("List"),
  "clips, details": () => clipsView("Details"),
  "clips, selecting": async () => {
    await clipsView("List");
    await page.locator("button.select").click();
    // With everything ticked the bar shows every action it has.
    await page.locator("div.chosen button", { hasText: "Select all" }).click();
  },
  capture: () => tab("Capture"),
  games: () => tab("Games"),
  "a game": async () => {
    await tab("Games");
    await page.locator("button.game").first().click();
  },
  settings: () => tab("Settings"),
  player: async () => {
    await clipsView("Large");
    await page.locator("article .frame").first().click();
    await page.locator(".player").waitFor();
  },
  "player, audio tracks": async () => {
    await clipsView("Large");
    await page.locator("article .frame").first().click();
    await page.locator(".player").waitFor();
    // A screenshot has no sound, so the button is only there for a video.
    const tracks = page.locator('.player button[aria-label="Audio tracks"]');
    if (await tracks.count()) {
      await tracks.click();
      await page.locator(".lanes .wave, .lanes p").first().waitFor();
    }
  },
};

/** Puts the page back to plain Clips so one screen doesn't leak into the next. */
async function reset() {
  await page.keyboard.press("Escape");
  const back = page.locator('.player button[aria-label="Back to clips"]');
  if (await back.count()) await back.click();
  const done = page.locator("div.chosen .done");
  if (await done.count()) await done.click();
}

for (const [label, open] of Object.entries(screens)) {
  test(label, async ({}, testInfo) => {
    await reset();
    await open();
    const failures: string[] = [];
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      await page.waitForTimeout(250);
      expect(await page.evaluate(() => [innerWidth, innerHeight])).toEqual([width, height]);
      for (const problem of await page.evaluate(problems)) failures.push(`${width}x${height}  ${problem}`);
      // A picture of the narrowest size, to look over by eye.
      if (width === 820 && height === 860) await page.screenshot({ path: testInfo.outputPath("narrow.png") });
    }
    await reset();
    expect(failures).toEqual([]);
  });
}
