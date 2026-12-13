<script lang="ts">
  import { hint } from "./hints.svelte";
  import BackIcon from "@lucide/svelte/icons/arrow-left";
  import OpenIcon from "@lucide/svelte/icons/chevron-right";
  import GameIcon from "./GameIcon.svelte";
  import {
    listGames,
    listMatchGames,
    listSources,
    type GameRule,
    type MatchRule,
    type Settings,
    type Sources,
  } from "./api";

  interface Props {
    settings: Settings;
    /** The game that's open right now, if any. */
    running: string | null;
    /** When each game last had a clip saved, by name. */
    played: Record<string, number>;
    onchange: (settings: Settings) => void;
  }
  let { settings, running, played, onchange }: Props = $props();

  let installed = $state<string[] | null>(null);
  let query = $state("");

  // Programs with a window open, to add one the launchers don't know about.
  let open = $state<Sources["windows"]>([]);
  const refresh = () => listSources().then((list) => (open = list.windows));
  $effect(() => void refresh());
  const added = $derived(new Map(settings.addedGames.map((game) => [game.name, game.exe])));
  // One entry per program: some have several windows open.
  const addable = $derived(
    open.filter(
      (w, i) =>
        open.findIndex((other) => other.exe === w.exe) === i && !settings.addedGames.some((g) => g.exe === w.exe),
    ),
  );

  function add(exe: string) {
    const window = open.find((w) => w.exe === exe);
    if (!window) return;
    onchange({ ...settings, addedGames: [...settings.addedGames, { name: window.title, exe }] });
  }

  function remove(name: string) {
    const { [name]: _, ...gameRules } = settings.gameRules;
    onchange({ ...settings, gameRules, addedGames: settings.addedGames.filter((game) => game.name !== name) });
  }
  $effect(() => {
    listGames().then((list) => (installed = list));
  });
  // The games that can say when a match is on.
  let matchGames = $state<string[]>([]);
  $effect(() => {
    listMatchGames().then((list) => (matchGames = list));
  });

  // A game with a rule stays listed after it's uninstalled, so the rule can still be turned off.
  const names = $derived(
[...new Set([...(installed ?? []), ...added.keys(), ...Object.keys(settings.gameRules)])].sort((a, b) => a.localeCompare(b)),
  );
  // The running game first, then the ones with something set, then the most recently played.
  const managed = (name: string) => name in settings.gameRules || added.has(name);
  const shown = $derived(
    names
      .filter((name) => name.toLowerCase().includes(query.trim().toLowerCase()))
      .sort(
        (a, b) =>
          Number(b === running) - Number(a === running) ||
          Number(managed(b)) - Number(managed(a)) ||
          (played[b] ?? 0) - (played[a] ?? 0),
      ),
  );

  function set<K extends keyof GameRule>(name: string, key: K, value: GameRule[K]) {
    const current: GameRule = settings.gameRules[name] ?? { replay: false, record: false, matches: "off" };
    const rule = { ...current, [key]: value };
    onchange({ ...settings, gameRules: { ...settings.gameRules, [name]: rule } });
  }

  /** The game whose own settings are open, if any. */
  let open_game = $state<string | null>(null);

  type Recording = "off" | "session" | "matches";
  const recordingOf = (rule: GameRule | undefined): Recording =>
    rule?.matches && rule.matches !== "off" ? "matches" : rule?.record ? "session" : "off";

  function setRecording(name: string, recording: Recording) {
    const current: GameRule = settings.gameRules[name] ?? { replay: false, record: false, matches: "off" };
    const matches = recording === "matches" ? (current.matches === "off" ? "all" : current.matches) : "off";
    const rule: GameRule = { ...current, record: recording === "session", matches };
    onchange({ ...settings, gameRules: { ...settings.gameRules, [name]: rule } });
  }

  const matchKinds: { value: MatchRule; label: string }[] = [
    { value: "all", label: "All" },
    { value: "ranked", label: "Ranked" },
    { value: "normal", label: "Normal" },
    { value: "aram", label: "ARAM" },
  ];
</script>

<div class="panel">
  {#if open_game}
    {@const name = open_game}
    {@const rule = settings.gameRules[name]}
    {@const recording = recordingOf(rule)}
    <section>
      <header>
        <button class="back" aria-label="Back" {@attach hint("Back")} onclick={() => (open_game = null)}><BackIcon size={18} /></button>
        <GameIcon {name} size={28} />
        <h2>{name}</h2>
        {#if name === running}<small class="live">Running</small>{/if}
      </header>

      <label class="row">
        <span>Instant replay</span>
        {#if settings.replayEnabled}
          <span class="always">On</span>
        {:else}
          <input
            type="checkbox"
            role="switch"
            checked={rule?.replay}
            onchange={(e) => set(name, "replay", e.currentTarget.checked)}
          />
        {/if}
      </label>

      <div class="row">
        <span>Auto-record</span>
        <div class="choice" role="radiogroup" aria-label="Auto-record">
          <button role="radio" aria-checked={recording === "off"} onclick={() => setRecording(name, "off")}>Off</button>
          <button role="radio" aria-checked={recording === "session"} onclick={() => setRecording(name, "session")}>
            Session
          </button>
          {#if matchGames.includes(name)}
            <button role="radio" aria-checked={recording === "matches"} onclick={() => setRecording(name, "matches")}>
              Matches
            </button>
          {/if}
        </div>
      </div>
      {#if recording === "matches"}
        <div class="row device">
          <span>Matches</span>
          <div class="choice" role="radiogroup" aria-label="Matches">
            {#each matchKinds as kind}
              <button role="radio" aria-checked={rule?.matches === kind.value} onclick={() => set(name, "matches", kind.value)}>
                {kind.label}
              </button>
            {/each}
          </div>
        </div>
      {/if}

      {#if added.has(name)}
        <div class="row">
          <span class="stack">Program<small>{added.get(name)}</small></span>
          <button
            class="plain"
            onclick={() => {
              remove(name);
              open_game = null;
            }}
          >
            Remove
          </button>
        </div>
      {/if}
    </section>
  {:else}
  <section>
    <h2>Games</h2>
    {#if installed !== null && names.length === 0}
      <p class="none">No games found</p>
    {:else if installed !== null}
      <div class="top">
        {#if names.length > 10}
          <input type="search" placeholder="Search" aria-label="Search games" bind:value={query} />
        {/if}
        <select aria-label="Add a game" value="" onfocus={refresh} onchange={(e) => {
          add(e.currentTarget.value);
          e.currentTarget.value = "";
        }}>
          <option value="">Add a game</option>
          {#each addable as window (window.exe)}
            <option value={window.exe}>{window.title} ({window.exe})</option>
          {/each}
        </select>
      </div>
      <table>
        <thead>
          <tr>
            <th>Game</th>
            <th>Instant replay</th>
            <th>Auto-record</th>
          </tr>
        </thead>
        <tbody>
          {#each shown as name (name)}
            {@const rule = settings.gameRules[name]}
            {@const recording = recordingOf(rule)}
            <tr>
              <td>
                <button class="game" onclick={() => (open_game = name)}>
                  <GameIcon {name} size={20} />{name}
                </button>
                {#if name === running}<small class="live">Running</small>{/if}
              </td>
              <td>
                {#if settings.replayEnabled}
                  <span class="always">On</span>
                {:else}
                  <input
                    type="checkbox"
                    role="switch"
                    aria-label="Instant replay for {name}"
                    checked={rule?.replay}
                    onchange={(e) => set(name, "replay", e.currentTarget.checked)}
                  />
                {/if}
              </td>
              <td>
                <button class="summary" onclick={() => (open_game = name)}>
                  {#if recording === "matches"}
                    {matchKinds.find((kind) => kind.value === rule?.matches)?.label ?? "All"} matches
                  {:else if recording === "session"}
                    Session
                  {:else}
                    Off
                  {/if}
                  <OpenIcon size={15} />
                </button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </section>
  {/if}
</div>

<style>
  .always {
    color: var(--dim);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin: 0.5rem 0 0.25rem;
  }
  .top select {
    margin-left: auto;
    max-width: 16rem;
  }
  .game {
    display: inline-flex;
    align-items: center;
    gap: 0.6rem;
    vertical-align: middle;
    padding: 0;
    border: 0;
    background: transparent;
    text-align: left;
  }
  .game:hover {
    color: var(--amber);
  }
  .summary {
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
    padding: 0.2rem 0;
    border: 0;
    background: transparent;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .summary:hover {
    color: var(--bone);
  }
  header {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 0.75rem;
  }
  header h2 {
    margin: 0;
  }
  .back {
    display: flex;
    padding: 0.35rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    color: var(--dim);
  }
  .back:hover {
    color: var(--bone);
  }
  .game :global(svg) {
    color: var(--dim);
  }
  .live {
    color: var(--amber);
  }
  input[type="search"] {
    width: 16rem;
    padding: 0.4rem 0.6rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--ink);
    user-select: text;
    -webkit-user-select: text;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    padding: 0.6rem 0;
    border-bottom: 1px solid var(--line);
    text-align: left;
    font-size: var(--step--1);
    font-weight: 500;
    color: var(--dim);
  }
  td {
    padding: 0.55rem 0;
    border-bottom: 1px solid var(--line);
  }
  th:not(:first-child),
  td:not(:first-child) {
    width: 8rem;
    text-align: right;
  }
  td input {
    vertical-align: middle;
  }
  .none {
    color: var(--dim);
  }
</style>
