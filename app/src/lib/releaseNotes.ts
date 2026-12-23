// Patch notes the app shows once after it updates, and again from Settings.
// Written for the people using Crystoleum; the changelog on GitHub keeps the
// commit-level list.

export interface ReleaseNote {
  version: string;
  headline: string;
  features: { title: string; body: string }[];
  fixes: string[];
}

export const RELEASE_NOTES: ReleaseNote[] = [
  {
    version: "0.8.4",
    headline: "Updates you can see",
    features: [
      {
        title: "Update progress",
        body: "An update found when Crystoleum starts now opens the window and shows a progress bar while it downloads, instead of restarting the app without a word.",
      },
    ],
    fixes: ["Esc cancels a snip even when another window has the keyboard."],
  },
  {
    version: "0.8.3",
    headline: "Clips that are easier to scan",
    features: [
      {
        title: "Type icons",
        body: "Every clip carries a small icon that shows whether it is a video or a screenshot, in all four views.",
      },
      {
        title: "Filters stay put",
        body: "The search, filters and view buttons stay at the top while you scroll, and your filters are still on when you come back from another page.",
      },
    ],
    fixes: ["Long game names no longer squeeze the Name column in the Details view."],
  },
  {
    version: "0.8.2",
    headline: "A tidier Clips page",
    features: [
      {
        title: "Videos and Screenshots",
        body: "Two buttons at the top of Clips show only videos or only screenshots. Click one again to see everything.",
      },
      {
        title: "One Filter button",
        body: "Favourites, replays, recordings, shared copies and games are now in a single menu. The button shows what the list is narrowed to.",
      },
    ],
    fixes: [],
  },
  {
    version: "0.8.1",
    headline: "Quicker cuts, cleaner exports",
    features: [
      {
        title: "Split and Remove",
        body: "Press S to split a clip where the playhead is, pick a part and press Delete to drop it. Ctrl+Z brings it back.",
      },
      {
        title: "Export",
        body: "Copies clips to a folder in original quality. Choose which audio tracks to keep, or save each track as its own file for an editor.",
      },
      {
        title: "Drag a whole selection",
        body: "Select several clips and drag any one of them. They all go along, into a folder, a chat or an editor.",
      },
      {
        title: "Fewer dropped frames",
        body: "Frames now wait in a short queue for the encoder, so a busy graphics card costs far fewer of them.",
      },
      {
        title: "Updates from the tray",
        body: "New versions download while Crystoleum sits in the tray, and a notification tells you when one is ready.",
      },
    ],
    fixes: [
      "The selection toolbar fits narrow windows, with less-used actions under More.",
      "Recording and audio keep their timing while other programs are working hard.",
      "These notes: they show once after an update, and again from Settings.",
      "Uninstall is in Settings, under About.",
    ],
  },
  {
    version: "0.8.0",
    headline: "An overlay, a montage look and a cleaner microphone",
    features: [
      {
        title: "Overlay",
        body: "Opens over your game with your clips, a player and the recording controls.",
      },
      {
        title: "Montage look",
        body: "Shared copies can get richer colour and high frame rates blended down to a smooth 60.",
      },
      {
        title: "Microphone clean-up",
        body: "Noise suppression, echo cancellation and a compressor, each with its own switch.",
      },
      {
        title: "A track for every program",
        body: "Game, voice chat and music are recorded as separate audio tracks you can mute or trim afterwards.",
      },
      {
        title: "Snip",
        body: "A shortcut copies any part of the screen straight to the clipboard.",
      },
      {
        title: "Statistics",
        body: "Frame rate, graphics card and recording numbers in a corner of the screen.",
      },
    ],
    fixes: [
      "Right-click menus on clips and in the editor.",
      "Hover any setting or icon to see what it does.",
      "The replay buffer can live in a folder of your choice.",
      "A log file, with a button in Settings to find it.",
    ],
  },
];

/** Orders plain x.y.z versions numerically, so 0.10.0 comes after 0.9.0. */
export function compareVersions(a: string, b: string): number {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

/** The newest note after `from`, up to and including `to`. */
export function notesSince(from: string, to: string): ReleaseNote | undefined {
  return RELEASE_NOTES.filter((n) => compareVersions(n.version, from) > 0 && compareVersions(n.version, to) <= 0).sort(
    (a, b) => compareVersions(b.version, a.version),
  )[0];
}
