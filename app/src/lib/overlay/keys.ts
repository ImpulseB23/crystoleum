import type { PanelKey } from "../api";

const ITEMS = ".row:not(:disabled), .grid button";

function centre(element: HTMLElement) {
  const box = element.getBoundingClientRect();
  return { x: box.left + box.width / 2, y: box.top + box.height / 2, top: box.top, bottom: box.bottom };
}

/** The closest row above or below. Into a grid from a row, that's its first picture; within a
 * grid, the picture straight above or below. */
function vertical(items: HTMLElement[], current: HTMLElement, down: boolean) {
  const from = centre(current);
  const column = current.closest(".grid") ? from.x : 0;
  const beyond = items
    .map((item) => ({ item, at: centre(item) }))
    .filter(({ at }) => (down ? at.top >= from.bottom - 1 : at.bottom <= from.top + 1));
  const distance = ({ at }: (typeof beyond)[number]) => (down ? at.top - from.bottom : from.top - at.bottom);
  const nearest = Math.min(...beyond.map(distance));
  return beyond
    .filter((entry) => distance(entry) <= nearest + 2)
    .sort((a, b) => Math.abs(a.at.x - column) - Math.abs(b.at.x - column))[0]?.item;
}

/** What gets picked when `key` is pressed with `current` picked, if that changes. */
export function move(page: HTMLElement, current: HTMLElement | undefined, key: PanelKey) {
  const items = [...page.querySelectorAll<HTMLElement>(ITEMS)];
  if (!current || !items.includes(current)) {
    if (key === "down") return items[0];
    return key === "up" ? items.at(-1) : undefined;
  }
  if (key === "up" || key === "down") return vertical(items, current, key === "down");
  const grid = current.closest(".grid");
  if (!grid) return undefined;
  const next = items[items.indexOf(current) + (key === "right" ? 1 : -1)];
  return next?.closest(".grid") ? next : undefined;
}

/** Does what `key` means on the picked row: press it, flip its switch or step its value. */
export function act(current: HTMLElement, key: PanelKey) {
  if (key === "enter") {
    if (current instanceof HTMLButtonElement) current.click();
    else current.querySelector<HTMLElement>("input, [data-main]")?.click();
    return;
  }
  const steps = current.querySelectorAll<HTMLButtonElement>(".stepper button");
  if (steps.length) steps[key === "right" ? steps.length - 1 : 0].click();
}
