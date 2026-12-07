<script lang="ts">
  import { listGames, type GameRule, type Settings } from "./api";

  interface Props {
    settings: Settings;
    onchange: (settings: Settings) => void;
  }
  let { settings, onchange }: Props = $props();

  let installed = $state<string[] | null>(null);
  let query = $state("");
  $effect(() => {
    listGames().then((list) => (installed = list));
  });

  // A game with a rule stays listed after it's uninstalled, so the rule can still be turned off.
  const names = $derived(
    [...new Set([...(installed ?? []), ...Object.keys(settings.gameRules)])].sort((a, b) => a.localeCompare(b)),
  );
  const shown = $derived(names.filter((name) => name.toLowerCase().includes(query.trim().toLowerCase())));

  function set(name: string, key: keyof GameRule, value: boolean) {
    const current = settings.gameRules[name] ?? { replay: false, record: false };
    const rule = { ...current, [key]: value };
    onchange({ ...settings, gameRules: { ...settings.gameRules, [name]: rule } });
  }
</script>

<div class="panel">
  <section>
    <h2>Games</h2>
    {#if installed !== null && names.length === 0}
      <p class="none">No games found</p>
    {:else if installed !== null}
      {#if names.length > 10}
        <input type="search" placeholder="Search" aria-label="Search games" bind:value={query} />
      {/if}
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
            <tr>
              <td>{name}</td>
              <td>
                <input
                  type="checkbox"
                  role="switch"
                  aria-label="Instant replay for {name}"
                  title={settings.replayEnabled ? "On for everything" : undefined}
                  checked={settings.replayEnabled || rule?.replay}
                  disabled={settings.replayEnabled}
                  onchange={(e) => set(name, "replay", e.currentTarget.checked)}
                />
              </td>
              <td>
                <input
                  type="checkbox"
                  role="switch"
                  aria-label="Auto-record {name}"
                  checked={rule?.record}
                  onchange={(e) => set(name, "record", e.currentTarget.checked)}
                />
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </section>
</div>

<style>
  input[type="search"] {
    width: 16rem;
    margin: 0.5rem 0 0.25rem;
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
