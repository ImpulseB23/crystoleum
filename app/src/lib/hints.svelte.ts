import type { Attachment } from "svelte/attachments";

/** The one hint on screen, and what it's about. */
export const shown = $state<{ text: string; anchor: HTMLElement | null }>({ text: "", anchor: null });

const DELAY = 450;

/** Says what a setting does when it's hovered or reached with the keyboard. */
export function hint(text: string | null | undefined): Attachment<HTMLElement> {
  return (element) => {
    if (!text) return;
    const listening = new AbortController();
    const { signal } = listening;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const show = () => {
      shown.text = text;
      shown.anchor = element;
    };
    const hide = () => {
      clearTimeout(timer);
      if (shown.anchor === element) shown.anchor = null;
    };

    const control = element.querySelector<HTMLElement>("input, select, button, [role='slider']") ?? element;
    const named = control.getAttribute("aria-label") === text || control.textContent?.trim() === text;
    if (!named) control.setAttribute("aria-description", text);

    element.addEventListener(
      "pointerenter",
      () => {
        clearTimeout(timer);
        timer = setTimeout(show, DELAY);
      },
      { signal },
    );
    element.addEventListener("pointerleave", hide, { signal });
    element.addEventListener("pointerdown", hide, { signal });
    element.addEventListener(
      "focusin",
      (event) => {
        if ((event.target as Element).matches(":focus-visible")) show();
      },
      { signal },
    );
    element.addEventListener("focusout", hide, { signal });

    return () => {
      listening.abort();
      hide();
      control.removeAttribute("aria-description");
    };
  };
}
