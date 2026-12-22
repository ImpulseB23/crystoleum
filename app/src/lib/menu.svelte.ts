import type { Component } from "svelte";

export interface MenuItem {
  label: string;
  icon?: Component<{ size?: number | string }>;
  /** The key that does the same. */
  hint?: string;
  disabled?: boolean;
  /** Set on the choices of a group that one is picked from: a tick marks the current one. */
  checked?: boolean;
  action: () => void;
}

export type MenuEntry = MenuItem | "separator";

/** The one menu on screen, and where its corner goes. */
export const menu = $state<{ at: { x: number; y: number } | null; items: MenuEntry[] }>({
  at: null,
  items: [],
});

export function openMenuAt(x: number, y: number, items: MenuEntry[]) {
  menu.items = items;
  menu.at = { x, y };
}

/** Opens a menu where a right-click landed. */
export function openMenu(event: MouseEvent, items: MenuEntry[]) {
  event.preventDefault();
  event.stopPropagation();
  openMenuAt(event.clientX, event.clientY, items);
}
