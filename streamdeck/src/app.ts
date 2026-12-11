import streamDeck from "@elgato/streamdeck";
import { EventEmitter } from "node:events";
import net from "node:net";
import readline from "node:readline";

const PIPE = "\\\\.\\pipe\\crystoleum";
const RETRY = 2000;

export interface State {
  replayEnabled: boolean;
  /** Instant replay is being kept right now. It can be enabled and still wait for a game. */
  replaying: boolean;
  replaySeconds: number;
  recording: boolean;
  recordedSeconds: number;
  paused: boolean;
  micMuted: boolean;
  desktopMuted: boolean;
  statsShown: boolean;
}

export type Command =
  | { command: "perform"; action: string }
  | { command: "setReplay"; on: boolean }
  | { command: "setReplayLength"; seconds: number };

type Message = { state: State } | { id: number; error: string | null };

/** The connection to the running app. Reconnects by itself when the app is closed and reopened. */
class App extends EventEmitter<{ change: [] }> {
  /** Absent while the app isn't running. */
  state?: State;
  #received = 0;
  #socket?: net.Socket;
  #lastId = 0;
  #waiting = new Map<number, PromiseWithResolvers<void>>();

  /** Length of the running recording, counted on from the last state received. */
  get recorded(): number {
    if (!this.state?.recording) return 0;
    const since = this.state.paused ? 0 : (performance.now() - this.#received) / 1000;
    return this.state.recordedSeconds + since;
  }

  connect(): void {
    const socket = net.connect(PIPE);
    socket.on("connect", () => (this.#socket = socket));
    const lines = readline.createInterface({ input: socket });
    lines.on("line", (line) => this.#receive(JSON.parse(line)));
    // Always followed by `close`. Without the app there is no pipe, so this isn't worth logging.
    // The line reader repeats the socket's errors, and one nobody listens for ends the plugin.
    socket.on("error", () => {});
    lines.on("error", () => {});
    socket.on("close", () => this.#closed());
  }

  /** Rejects with the app's reason if it couldn't do it. */
  send(command: Command): Promise<void> {
    if (!this.#socket) return Promise.reject(new Error("Crystoleum isn't running"));
    const id = ++this.#lastId;
    const reply = Promise.withResolvers<void>();
    this.#waiting.set(id, reply);
    this.#socket.write(`${JSON.stringify({ id, ...command })}\n`);
    return reply.promise;
  }

  #receive(message: Message): void {
    if ("state" in message) {
      this.state = message.state;
      this.#received = performance.now();
      this.emit("change");
      return;
    }
    const reply = this.#waiting.get(message.id);
    this.#waiting.delete(message.id);
    if (message.error === null) reply?.resolve();
    else reply?.reject(new Error(message.error));
  }

  #closed(): void {
    setTimeout(() => this.connect(), RETRY);
    if (!this.#socket) return;
    streamDeck.logger.info("Crystoleum closed");
    this.#socket = undefined;
    this.state = undefined;
    for (const reply of this.#waiting.values()) reply.reject(new Error("Crystoleum closed"));
    this.#waiting.clear();
    this.emit("change");
  }
}

export const app = new App();
