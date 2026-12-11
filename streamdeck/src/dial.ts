import streamDeck, {
  action,
  type DialDownEvent,
  type DialRotateEvent,
  SingletonAction,
  type TouchTapEvent,
  type WillAppearEvent,
} from "@elgato/streamdeck";

import { clock, replayLengths } from "../../app/src/lib/length";
import { app, type Command } from "./app";

/** How long the dial rests before the new length is applied. */
const SETTLE = 300;

/** The app's knob: an open ring that fills up with the replay length. */
function ring(index: number, on: boolean): string {
  const start = 135;
  const sweep = 270;
  const at = (degrees: number) => {
    const a = (degrees * Math.PI) / 180;
    return `${(40 + 29 * Math.cos(a)).toFixed(2)} ${(40 + 29 * Math.sin(a)).toFixed(2)}`;
  };
  const arc = (length: number) => `M ${at(start)} A 29 29 0 ${length > 180 ? 1 : 0} 1 ${at(start + length)}`;
  const filled = (sweep * index) / (replayLengths.length - 1);
  const [x, y] = at(start + filled).split(" ");
  const color = on ? "#f2b33d" : "#7d7388";
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80" fill="none" stroke-width="7" stroke-linecap="round"><path d="${arc(sweep)}" stroke="#3a3147"/>${filled ? `<path d="${arc(filled)}" stroke="${color}"/>` : ""}<circle cx="${x}" cy="${y}" r="7" fill="#17131c" stroke="${color}" stroke-width="4"/><circle cx="40" cy="40" r="10" fill="${on ? "#ece6dc" : "#7d7388"}"/></svg>`;
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString("base64")}`;
}

/** The stop closest to a length, which can be any number when it was set elsewhere. */
const nearest = (seconds: number) =>
  replayLengths.reduce(
    (best, length, i) => (Math.abs(length - seconds) < Math.abs(replayLengths[best] - seconds) ? i : best),
    0,
  );

@action({ UUID: "app.crystoleum.streamdeck.dial" })
class ReplayDial extends SingletonAction {
  /** Where the dial was turned to, until the app has taken it over. */
  #turned?: number;
  #settling?: NodeJS.Timeout;

  override onWillAppear(ev: WillAppearEvent): Promise<void> | void {
    if (ev.action.isDial()) return this.draw(ev.action);
  }

  override async onDialRotate(ev: DialRotateEvent): Promise<void> {
    if (!app.state) return ev.action.showAlert();
    const from = this.#turned ?? nearest(app.state.replaySeconds);
    this.#turned = Math.min(replayLengths.length - 1, Math.max(0, from + ev.payload.ticks));
    this.redraw();
    clearTimeout(this.#settling);
    this.#settling = setTimeout(() => void this.apply(ev.action), SETTLE);
  }

  override onDialDown(ev: DialDownEvent): Promise<void> {
    return this.ask(ev.action, { command: "perform", action: "saveReplay" });
  }

  override onTouchTap(ev: TouchTapEvent): Promise<void> {
    return this.ask(ev.action, { command: "setReplay", on: !app.state?.replayEnabled });
  }

  async apply(dial: DialDownEvent["action"]): Promise<void> {
    const target = this.#turned;
    if (target === undefined) return;
    await this.ask(dial, { command: "setReplayLength", seconds: replayLengths[target] });
    // Turned further in the meantime: the next apply takes over.
    if (this.#turned !== target) return;
    this.#turned = undefined;
    this.redraw();
  }

  async ask(dial: DialDownEvent["action"], command: Command): Promise<void> {
    try {
      await app.send(command);
    } catch (e) {
      streamDeck.logger.warn(`${this.manifestId}: ${e}`);
      await dial.showAlert();
    }
  }

  async draw(dial: DialDownEvent["action"]): Promise<void> {
    const { state } = app;
    const seconds = this.#turned === undefined ? state?.replaySeconds : replayLengths[this.#turned];
    const on = state?.replayEnabled ?? false;
    await dial.setFeedback({
      ring: ring(seconds === undefined ? 0 : nearest(seconds), on),
      length: { value: seconds === undefined ? "--" : clock(seconds), color: on ? "#ece6dc" : "#7d7388" },
      status: !state ? "Not running" : !on ? "Replay off" : state.replaying ? "Replay on" : "Waiting",
    });
  }

  redraw(): void {
    for (const action of this.actions) if (action.isDial()) void this.draw(action);
  }
}

export function registerDial(): void {
  const dial = new ReplayDial();
  streamDeck.actions.registerAction(dial);
  app.on("change", () => dial.redraw());
}
