import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";


export interface Hotkeys {
  saveReplay: string;
  toggleRecording: string;
  toggleMic: string;
  screenshot: string;
  bookmark: string;
  pause: string;
  toggleDesktopAudio: string;
  overlay: string;
  stats: string;
  snip: string;
}

/** What gets captured: a monitor, one program's window, or the monitor a game is on while one is open. */
export type Source =
  | { kind: "screen"; monitor: number }
  | { kind: "window"; exe: string; title: string }
  | { kind: "games" };

export interface Sources {
  monitors: { index: number; name: string; width: number; height: number; primary: boolean }[];
  windows: { exe: string; title: string }[];
}

export type Action =
  | "saveReplay"
  | "toggleRecording"
  | "toggleMic"
  | "toggleDesktopAudio"
  | "screenshot"
  | "bookmark"
  | "togglePause"
  | "toggleOverlay"
  | "toggleStats"
  | "snip";

export interface HotkeyError {
  action: Action;
  keys: string;
  message: string;
}

export type Codec = "h264" | "hevc" | "av1";

export interface Settings {
  source: Source;
  codec: Codec;
  tenBit: boolean;
  replayEnabled: boolean;
  replaySeconds: number;
  /** Output height in lines, 0 for the screen's own. */
  resolution: number;
  fps: number;
  /** Most the encoder may spend, in Mbps. 0 follows the recommended bitrate. */
  bitrateMbps: number;
  stretch: boolean;
  cursor: boolean;
  systemAudio: boolean;
  /** Record every program's sound, or only the chosen ones. */
  audioMode: "all" | "apps";
  /** The programs recorded when only chosen ones are, each with a volume in percent. */
  audioApps: { exe: string; volume: number }[];
  /** Programs whose sound is never recorded while everything else is. */
  audioBlocked: string[];
  /** Hours the sound of a clip made with desktop audio muted can still be recovered. 0 is off. */
  keepMutedHours: number;
  /** Volumes in percent. */
  desktopVolume: number;
  micVolume: number;
  /** Even out the microphone as it's recorded. */
  micCompressor: boolean;
  /** Take the room out of the microphone as it's recorded. */
  micSuppression: boolean;
  /** Take what the speakers play out of the microphone as it's recorded. */
  micEcho: boolean;
  microphone: boolean;
  /** Recording devices to use, by id. Empty means the default one. */
  microphones: string[];
  separateTracks: boolean;
  outputDir: string;
  /** Where instant replay keeps what it's holding. */
  bufferDir: string;
  /** Record no frame for a moment in which the picture hasn't changed. */
  skipStill: boolean;
  /** What happens by itself while a game is open, by the game's name. */
  gameRules: Record<string, GameRule>;
  /** Games the launchers don't list, recognised by their program's file name. */
  addedGames: { name: string; exe: string }[];
  /** Most the clips folder may hold, in gigabytes. 0 for no limit. */
  storageLimitGb: number;
  /** Show the confirmation that appears on screen after an action. */
  notifications: boolean;
  notificationPosition: "topLeft" | "topRight" | "bottomLeft" | "bottomRight";
  /** The numbers shown over the game. */
  stats: {
    enabled: boolean;
    /** Hide them while anything but a game is in front. */
    onlyInGames: boolean;
    corner: Settings["notificationPosition"];
    /** Text size and opacity in percent. */
    size: number;
    opacity: number;
    items: Stat[];
  };
  /** Draw the overlay inside Vulkan games, where its windows can't always be seen. */
  vulkanOverlay: boolean;
  /** Everything to do with games. Off for someone who only records their screen. */
  gameFeatures: boolean;
  hotkeys: Hotkeys;
  welcomed: boolean;
  toured: boolean;
  trayNoticeShown: boolean;
}

export type Stat =
  | "fps"
  | "low"
  | "frameTime"
  | "gpu"
  | "gpuTemperature"
  | "gpuMemory"
  | "gpuPower"
  | "cpu"
  | "memory"
  | "bitrate"
  | "replay"
  | "recording";

/** Whether Windows lets the app read frame rates: yes, from the next sign-in, or not yet. */
export type FrameAccess = "ready" | "signOut" | "missing";

export type MatchRule = "off" | "all" | "ranked" | "normal" | "aram";

export interface GameRule {
  /** Record each match as its own file, for the games that can say when one is on. */
  matches: MatchRule;
  /** Keep instant replay while the game is open, even if it's otherwise off. */
  replay: boolean;
  /** Record from the moment the game opens until it closes. */
  record: boolean;
}

export interface Microphone {
  id: string;
  name: string;
  default: boolean;
}

export interface Status {
  capturing: boolean;
  /** Instant replay is being kept right now. */
  replaying: boolean;
  recording: boolean;
  /** How long the recording in progress is so far, pauses left out. */
  recordedSeconds: number | null;
  paused: boolean;
  micMuted: boolean;
  desktopMuted: boolean;
  bufferedSeconds: number;
  /** Size of the file that saving the replay right now would write. */
  bufferedBytes: number;
  /** The disk limit, not the chosen length, is deciding how much replay is kept. */
  replayLimited: boolean;
  /** Name of the monitor or program being captured. */
  source: string | null;
  /** The game clips are currently filed under. */
  game: string | null;
  /** What capture is waiting for: a program's name, or "a game". */
  waiting: string | null;
  video: { encoder: string; width: number; height: number; fps: number } | null;
  error: string | null;
}

export interface Video {
  width: number;
  height: number;
  fps: number;
  /** Most the encoder may spend. */
  mbps: number;
  /** The bitrate suggested for this resolution and frame rate. */
  recommended: number;
}

/** What the video settings come to on this screen. */
export interface Output {
  screenWidth: number;
  screenHeight: number;
  video: Video;
}

export interface AppState {
  settings: Settings;
  status: Status;
  output: Output;
  hotkeyErrors: HotkeyError[];
  /** Bytes free on the drive clips are saved to. */
  diskFree: number | null;
}

export type ClipKind = "replay" | "recording" | "screenshot" | "shared";

export interface Clip {
  name: string;
  path: string;
  kind: ClipKind;
  favourite: boolean;
  /** Moments bookmarked while it was recorded, in seconds. */
  marks: number[];
  /** The game it was filed under. */
  game: string | null;
  bytes: number;
  modified: number;
  /** Its sound was muted when it was made and can be recovered until this time (seconds since 1970). */
  keptUntil: number | null;
  /** What each of its sound tracks holds, if it was recorded with separate tracks. */
  tracks: string[];
  /** It has the mix of them all as well, which is what plays when it's just watched. */
  mixed: boolean;
  /** Which of `tracks` are microphones. */
  mics: number[];
  /** Something was done to the microphones in the mix: noise suppression, the compressor, or both. */
  processed: boolean;
}

/** One sound track of a clip as a file of its own. */
export interface TrackFile {
  name: string;
  path: string;
  /** For a microphone: the same track processed. */
  voiced: string | null;
  /** Its loudest moments from start to end, 0 to 1. */
  peaks: number[];
}

/** How one sound track goes into a mixed copy: its level (1 as recorded) and the part heard, in seconds. */
export interface TrackEdit {
  gain: number;
  start: number;
  end: number;
  /** Stretches inside that part that are silenced, in seconds. */
  gaps: [number, number][];
  /** Process it as a microphone. */
  voice: boolean;
}

/** How long is left until `until`, as "23 h" or "40 min". */
export function timeLeft(until: number): string {
  const minutes = Math.max(1, Math.round((until * 1000 - Date.now()) / 60000));
  return minutes >= 90 ? `${Math.round(minutes / 60)} h` : `${minutes} min`;
}

export interface Saved {
  path: string;
  seconds: number;
}

export { clock, replayLengths } from "./length";

export const getState = () => invoke<AppState>("get_state");
export const setSettings = (settings: Settings) => invoke<AppState>("set_settings", { settings });
export const resetSettings = () => invoke<AppState>("reset_settings");
export const saveReplay = () => invoke<void>("save_replay");
export const toggleRecording = () => invoke<void>("toggle_recording");
export const toggleMic = () => invoke<void>("toggle_mic");
export const togglePause = () => invoke<void>("toggle_pause");
export const toggleDesktopAudio = () => invoke<void>("toggle_desktop_audio");
/** Says the panel has drawn itself. Answers whether it's on screen now and should slide in. */
export const overlayReady = () => invoke<boolean>("overlay_ready");
export type PanelKey = "escape" | "up" | "down" | "left" | "right" | "enter";
export const onOverlayEnter = (handler: () => void) => listen("overlay-enter", handler);
export const onOverlayLeave = (handler: () => void) => listen("overlay-leave", handler);
/** Keys pressed while the panel is open. It never has the focus, so they're passed on to it. */
export const onOverlayKey = (handler: (key: PanelKey) => void) =>
  listen<PanelKey>("overlay-key", (event) => handler(event.payload));
export const closeOverlay = () => invoke<void>("close_overlay");
/** Opens the main window, showing the clip at `clip` if one is given. */
export const openMain = (clip?: string) => invoke<void>("open_main", { clip: clip ?? null });
export const takePendingClip = () => invoke<string | null>("take_pending_clip");
export const onOpenClip = (handler: () => void) => listen("open-clip", handler);
export const takeScreenshot = () => invoke<void>("take_screenshot");
/** Puts clips on the clipboard as files. */
export const copyClips = (paths: string[]) => invoke<void>("copy_clips", { paths });
export const copyClip = (path: string) => copyClips([path]);
export const listClips = () => invoke<Clip[]>("list_clips");
export const openClip = (path: string) => invoke<void>("open_clip", { path });
export const revealClip = (path: string) => invoke<void>("reveal_clip", { path });
export interface ExportOptions {
  /** The sound tracks to keep, by name. */
  tracks: string[];
  mix: boolean;
  /** Each sound track as a file of its own next to the picture. */
  separate: boolean;
  /** Where to, in place of Downloads. */
  folder: string | null;
}
/** Copies clips out without encoding them again. Returns the first file written. */
export const exportClips = (paths: string[], options: ExportOptions) =>
  invoke<string>("export_clips", { paths, options });
export const openFolder = () => invoke<void>("open_folder");
export const openLogs = () => invoke<void>("open_logs");
export const frameAccess = () => invoke<FrameAccess>("frame_access");
/** Shows the administrator prompt, and returns what's allowed afterwards. */
export const requestFrameAccess = () => invoke<FrameAccess>("request_frame_access");
export const getStreamDeckPlugin = () => invoke<void>("get_stream_deck_plugin");
export const openChangelog = () => invoke<void>("open_changelog");
/** Opens the Windows uninstaller and closes the app. */
export const uninstallApp = () => invoke<void>("uninstall_app");
export const listSources = () => invoke<Sources>("list_sources");
export const listMicrophones = () => invoke<Microphone[]>("list_microphones");
/** Programs that have played sound, for choosing which ones to record. */
export const listAudioPrograms = () => invoke<string[]>("list_audio_programs");
export const listGames = () => invoke<string[]>("list_games");
const icons = new Map<string, Promise<string>>();

/** Object URL of a game's icon. A game without one is asked about again later: it gets one
 * the first time it's seen running. */
export function gameIcon(name: string): Promise<string> {
  let icon = icons.get(name);
  if (!icon) {
    icon = invoke<ArrayBuffer>("game_icon", { name }).then((bytes) =>
      // A PNG or a JPEG: an image element tells them apart by their contents.
      URL.createObjectURL(new Blob([bytes])),
    );
    icons.set(name, icon);
    icon.catch(() => icons.delete(name));
  }
  return icon;
}

/** The games whose matches can be recorded one by one. */
export const listMatchGames = () => invoke<string[]>("list_match_games");
/** The codecs this computer's graphics card can record in. */
export const listCodecs = () => invoke<Codec[]>("list_codecs");

/** The codecs among them that can be recorded in 10-bit. */
export const listTenBitCodecs = () => invoke<Codec[]>("list_ten_bit_codecs");
/** JPEG of what's being captured right now. Empty until the first frame has arrived. */
export const previewFrame = () => invoke<ArrayBuffer>("preview_frame");
/** Loudest the desktop audio and the microphones have been since the last call, 0 to 1. */
export const audioLevels = () => invoke<[number, number]>("audio_levels");
export const deleteClip = (path: string) => invoke<void>("delete_clip", { path });
export const setFavourite = (path: string, favourite: boolean) =>
  invoke<void>("set_favourite", { path, favourite });
export const renameClip = (path: string, name: string) => invoke<string>("rename_clip", { path, name });

/** What a shared copy of a clip would be. */
export interface ShareInfo {
  width: number;
  height: number;
  fps: number;
  seconds: number;
  /** Expected size; calm footage comes out smaller. */
  bytes: number;
  /** Nothing is re-encoded. */
  copy: boolean;
}

export interface Shared {
  path: string;
  bytes: number;
}

export type ShareLevel = "original" | "high" | "balanced" | "small" | "smallest";

/** Start and end of a part of a clip, in seconds. */
export type Range = [number, number];

/** What a copy of the `keep` parts of a clip would be, or of all of it when there are none. */
export const sharePlan = (path: string, level: ShareLevel, keep: Range[], codec: Codec) =>
  invoke<ShareInfo>("share_plan", { path, level, keep, codec });
/**
 * Writes a compressed copy of the `keep` parts into the Shared folder. `levels` says how loud
 * each of the clip's named sound tracks goes in, 1 as recorded and 0 left out, when not all of
 * them should.
 */
export const exportClip = (
  path: string,
  level: ShareLevel,
  keep: Range[],
  codec: Codec,
  download: boolean,
  levels?: number[],
) => invoke<Shared>("export_clip", { path, options: { level, keep, codec, download, levels: levels ?? null } });
/**
 * Writes a copy with the montage look: vivid colours, high frame rates blended into a
 * smoother 60 fps, and a slow encode.
 */
export const montageClip = (
  path: string,
  keep: Range[],
  download: boolean,
  smaller: boolean,
  levels?: number[],
) =>
  invoke<Shared>("montage_clip", { path, options: { keep, download, smaller, levels: levels ?? null } });
/** Puts back the sound a clip would have had with desktop audio unmuted. */
export const recoverAudio = (path: string) => invoke<void>("recover_audio", { path });
/** Replaces a clip with a smaller version of itself and returns the new size in bytes. */
export const compressClip = (path: string, level: ShareLevel, codec: Codec) =>
  invoke<number>("compress_clip", { path, level, codec });
/** Starts dragging a clip out of the window as a file. Resolves once it's dropped or given up. */
export const dragClips = (paths: string[]) => invoke<void>("drag_clips", { paths });
/** Joins clips in the order given into a new clip next to the first, and returns its path. */
export const joinClips = (paths: string[]) => invoke<string>("join_clips", { paths });
/**
 * Saves the parts of a clip that are kept, one after another, as a new clip next to it, and
 * returns its path. `keep` holds them in seconds, in order.
 */
export const editClip = (path: string, keep: Range[]) => invoke<string>("edit_clip", { path, keep });
/** Address the window can play a clip from. */
export const clipUrl = (clip: Clip) => convertFileSrc(clip.path);
export const clipTracks = (path: string) => invoke<TrackFile[]>("clip_tracks", { path });
/** Saves a copy with the sound tracks mixed into one, each at its level and cut to its part. */
export const mixClip = (path: string, tracks: TrackEdit[]) => invoke<string>("mix_clip", { path, tracks });
export const onShareProgress = (handler: (fraction: number) => void) =>
  listen<number>("share-progress", (event) => handler(event.payload));
export const clipSeconds = (path: string) => invoke<number>("clip_seconds", { path });

const thumbnails = new Map<string, Promise<string>>();

/** Object URL of a clip's thumbnail. Cached for the life of the window. */
export function clipThumbnail(clip: Clip): Promise<string> {
  const key = `${clip.path}:${clip.modified}`;
  let url = thumbnails.get(key);
  if (!url) {
    url = invoke<ArrayBuffer>("clip_thumbnail", { path: clip.path }).then((bytes) =>
      URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })),
    );
    url.catch(() => thumbnails.delete(key));
    thumbnails.set(key, url);
  }
  return url;
}

export const onState = (handler: (state: AppState) => void) =>
  listen<AppState>("state", (event) => handler(event.payload));
export const onSaved = (handler: (saved: Saved) => void) =>
  listen<Saved>("saved", (event) => handler(event.payload));
export const onScreenshot = (handler: (path: string) => void) =>
  listen<string>("screenshot", (event) => handler(event.payload));
export const onFailed = (handler: (message: string) => void) =>
  listen<string>("failed", (event) => handler(event.payload));

/** 120 -> "2 minutes", 45 -> "45 seconds" */
export function span(seconds: number): string {
  if (seconds < 60) return `${seconds} seconds`;
  const minutes = seconds / 60;
  const text = Number.isInteger(minutes) ? String(minutes) : minutes.toFixed(1);
  return `${text} ${minutes === 1 ? "minute" : "minutes"}`;
}

export function fileSize(bytes: number): string {
  const mb = bytes / (1024 * 1024);
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb.toFixed(mb < 10 ? 1 : 0)} MB`;
}

/** Bitrates the knob stops at, in Mbps: single steps at the low end, wider ones further up. */
export const bitrates: readonly number[] = [
  ...Array.from({ length: 19 }, (_, i) => i + 2),
  ...Array.from({ length: 16 }, (_, i) => 25 + i * 5),
  ...Array.from({ length: 30 }, (_, i) => 110 + i * 10),
];

/** Largest file a video bitrate cap allows over `seconds`, with 160 kbps of audio. */
export function megabytes(mbps: number, seconds: number): string {
  const mb = ((mbps + 0.16) * seconds) / 8;
  if (mb >= 1000) return `${(mb / 1000).toFixed(1)} GB`;
  return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
}
