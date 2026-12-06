import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Quality = "medium" | "high" | "ultra";

export interface Hotkeys {
  saveReplay: string;
  toggleRecording: string;
  toggleMic: string;
}

export interface Settings {
  replayEnabled: boolean;
  replaySeconds: number;
  fps: number;
  quality: Quality;
  stretch: boolean;
  cursor: boolean;
  systemAudio: boolean;
  microphone: boolean;
  separateTracks: boolean;
  outputDir: string;
  hotkeys: Hotkeys;
}

export interface Status {
  capturing: boolean;
  recording: boolean;
  micMuted: boolean;
  error: string | null;
}

export interface AppState {
  settings: Settings;
  status: Status;
  hotkeyErrors: string[];
}

export interface Clip {
  name: string;
  path: string;
  bytes: number;
  modified: number;
}

export interface Saved {
  path: string;
  seconds: number;
}

export const getState = () => invoke<AppState>("get_state");
export const setSettings = (settings: Settings) => invoke<AppState>("set_settings", { settings });
export const saveReplay = () => invoke<void>("save_replay");
export const toggleRecording = () => invoke<void>("toggle_recording");
export const toggleMic = () => invoke<void>("toggle_mic");
export const listClips = () => invoke<Clip[]>("list_clips");
export const openClip = (path: string) => invoke<void>("open_clip", { path });
export const revealClip = (path: string) => invoke<void>("reveal_clip", { path });

export const onState = (handler: (state: AppState) => void) =>
  listen<AppState>("state", (event) => handler(event.payload));
export const onSaved = (handler: (saved: Saved) => void) =>
  listen<Saved>("saved", (event) => handler(event.payload));
export const onFailed = (handler: (message: string) => void) =>
  listen<string>("failed", (event) => handler(event.payload));

/** 125 -> "2:05" */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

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
