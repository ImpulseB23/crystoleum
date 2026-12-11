import { convertFileSrc } from "@tauri-apps/api/core";
import type { TrackFile } from "./api";

/**
 * Plays a clip's sound tracks side by side, in step with its picture. A video element only ever
 * plays its first sound track, so each one is loaded as its own file; the video's own sound has
 * to be silenced by the caller. `level` says how loud a track is at a moment of the clip and
 * `master` how loud all of it is. Both are asked every frame. Returns what stops it.
 */
export function playTracks(
  tracks: TrackFile[],
  video: HTMLVideoElement,
  level: (track: number, seconds: number) => number,
  master: () => number,
): () => void {
  const context = new AudioContext();
  const out = context.createGain();
  // Silent until the first levels have been asked for.
  out.gain.value = 0;
  out.connect(context.destination);
  const players = tracks.map((track) => {
    const element = new Audio();
    element.crossOrigin = "anonymous";
    element.preload = "auto";
    element.src = convertFileSrc(track.path);
    const gain = context.createGain();
    context.createMediaElementSource(element).connect(gain).connect(out);
    return { element, gain };
  });

  /** Puts every track where the picture is and in the same state: playing or paused. */
  function follow() {
    for (const { element } of players) {
      if (Math.abs(element.currentTime - video.currentTime) > 0.07) element.currentTime = video.currentTime;
      element.playbackRate = video.playbackRate;
      if (video.paused && !element.paused) element.pause();
      if (!video.paused && element.paused) {
        void context.resume();
        void element.play().catch(() => {});
      }
    }
  }
  const events = ["play", "pause", "seeking", "seeked", "ratechange", "timeupdate"];
  for (const name of events) video.addEventListener(name, follow);
  follow();

  // Levels follow the picture frame by frame, so a track goes quiet exactly where its part ends.
  let frame = requestAnimationFrame(function apply() {
    players.forEach(({ gain }, i) => (gain.gain.value = level(i, video.currentTime)));
    out.gain.value = master();
    frame = requestAnimationFrame(apply);
  });

  return () => {
    cancelAnimationFrame(frame);
    for (const name of events) video.removeEventListener(name, follow);
    for (const { element } of players) {
      element.pause();
      element.removeAttribute("src");
      element.load();
    }
    void context.close();
  };
}
