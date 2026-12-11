import streamDeck, { type KeyDownEvent, SingletonAction, type WillAppearEvent } from "@elgato/streamdeck";

import { clock } from "../../app/src/lib/length";
import { app, type Command, type State } from "./app";

interface Spec {
  /** What a press asks for. `wanted` is the state picked for the key inside a multi action. */
  press: (state: State | undefined, wanted?: number) => Command | undefined;
  /** Which of the key's two images to show. */
  look?: (state: State | undefined) => 0 | 1;
  title?: (state: State | undefined) => string | undefined;
  /** Show a check mark when it worked, for presses that don't change how the key looks. */
  confirm?: boolean;
}

const perform = (action: string): Command => ({ command: "perform", action });

/** A press that flips something, left out when a multi action finds it the way it should be. */
const toggle =
  (action: string, look: (state: State | undefined) => 0 | 1): Spec["press"] =>
  (state, wanted) =>
    state && wanted === look(state) ? undefined : perform(action);

const recording = (state?: State) => (state?.recording ? 1 : 0);
const paused = (state?: State) => (state?.paused ? 1 : 0);
const micMuted = (state?: State) => (state?.micMuted ? 1 : 0);
const desktopMuted = (state?: State) => (state?.desktopMuted ? 1 : 0);
const statsHidden = (state?: State) => (state?.statsShown ? 0 : 1);

const specs: Record<string, Spec> = {
  save: {
    press: () => perform("saveReplay"),
    look: (state) => (state?.replaying ? 0 : 1),
    confirm: true,
  },
  replay: {
    press: (state, wanted) => ({
      command: "setReplay",
      on: wanted === undefined ? !state?.replayEnabled : wanted === 0,
    }),
    look: (state) => (state?.replayEnabled ? 0 : 1),
  },
  record: {
    press: toggle("toggleRecording", recording),
    look: recording,
    title: (state) => (state?.recording ? clock(app.recorded) : undefined),
  },
  pause: { press: toggle("togglePause", paused), look: paused },
  bookmark: { press: () => perform("bookmark"), confirm: true },
  screenshot: { press: () => perform("screenshot"), confirm: true },
  snip: { press: () => perform("snip") },
  mic: { press: toggle("toggleMic", micMuted), look: micMuted },
  desktop: { press: toggle("toggleDesktopAudio", desktopMuted), look: desktopMuted },
  overlay: { press: () => perform("toggleOverlay") },
  stats: { press: toggle("toggleStats", statsHidden), look: statsHidden },
};

class Key extends SingletonAction {
  override readonly manifestId: string;

  constructor(
    name: string,
    private readonly spec: Spec,
  ) {
    super();
    this.manifestId = `app.crystoleum.streamdeck.${name}`;
  }

  override onWillAppear(ev: WillAppearEvent): Promise<void> | void {
    if (ev.action.isKey()) return this.draw(ev.action);
  }

  override async onKeyDown(ev: KeyDownEvent): Promise<void> {
    const wanted = ev.payload.isInMultiAction ? ev.payload.userDesiredState : undefined;
    const command = this.spec.press(app.state, wanted);
    if (!command) return;
    try {
      await app.send(command);
      if (this.spec.confirm) await ev.action.showOk();
    } catch (e) {
      streamDeck.logger.warn(`${this.manifestId}: ${e}`);
      await ev.action.showAlert();
    }
  }

  async draw(key: KeyDownEvent["action"]): Promise<void> {
    if (key.isInMultiAction()) return;
    if (this.spec.look) await key.setState(this.spec.look(app.state));
    if (this.spec.title) await key.setTitle(this.spec.title(app.state));
  }

  redraw(): void {
    for (const action of this.actions) if (action.isKey()) void this.draw(action);
  }
}

export function registerKeys(): void {
  const keys = Object.entries(specs).map(([name, spec]) => new Key(name, spec));
  for (const key of keys) streamDeck.actions.registerAction(key);
  app.on("change", () => keys.forEach((key) => key.redraw()));

  const timed = keys.filter((_, i) => Object.values(specs)[i].title);
  setInterval(() => {
    if (app.state?.recording && !app.state.paused) timed.forEach((key) => key.redraw());
  }, 1000);
}
