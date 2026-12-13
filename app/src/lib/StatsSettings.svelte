<script lang="ts">
  import { hint } from "./hints.svelte";
  import { frameAccess, requestFrameAccess, type FrameAccess, type Settings, type Stat } from "./api";

  interface Props {
    stats: Settings["stats"];
    /** Games are being told apart from other programs. */
    games: boolean;
    onchange: (stats: Settings["stats"]) => void;
  }
  let { stats, games, onchange }: Props = $props();

  const choices: { stat: Stat; label: string }[] = [
    { stat: "fps", label: "FPS" },
    { stat: "low", label: "1% low" },
    { stat: "frameTime", label: "Frame time" },
    { stat: "gpu", label: "GPU usage" },
    { stat: "gpuTemperature", label: "GPU temperature" },
    { stat: "gpuMemory", label: "VRAM" },
    { stat: "gpuPower", label: "GPU power" },
    { stat: "cpu", label: "CPU usage" },
    { stat: "memory", label: "RAM" },
    { stat: "bitrate", label: "Bitrate" },
    { stat: "replay", label: "Replay length" },
    { stat: "recording", label: "Recording time" },
  ];
  const measured: Stat[] = ["fps", "low", "frameTime"];

  let access = $state<FrameAccess>("ready");
  let asking = $state(false);
  let problem = $state("");
  $effect(() => {
    frameAccess().then((allowed) => (access = allowed));
  });

  async function allow() {
    asking = true;
    problem = "";
    try {
      access = await requestFrameAccess();
    } catch (error) {
      problem = String(error);
    } finally {
      asking = false;
    }
  }

  function toggle(stat: Stat) {
    const items = stats.items.includes(stat) ? stats.items.filter((s) => s !== stat) : [...stats.items, stat];
    onchange({ ...stats, items });
  }
</script>

<section>
  <h2>Statistics</h2>
  <label class="row" {@attach hint("Shows live numbers such as fps in a corner of the screen.")}>
    <span>Statistics overlay</span>
    <input
      type="checkbox"
      role="switch"
      checked={stats.enabled}
      onchange={(e) => onchange({ ...stats, enabled: e.currentTarget.checked })}
    />
  </label>
  {#if games}
    <label class="row" {@attach hint("Hides the statistics while anything but a game is in front.")}>
      <span>Only in games</span>
      <input
        type="checkbox"
        role="switch"
        checked={stats.onlyInGames}
        onchange={(e) => onchange({ ...stats, onlyInGames: e.currentTarget.checked })}
      />
    </label>
  {/if}
  <div class="picks" role="group" aria-label="Statistics">
    {#each choices as { stat, label } (stat)}
      <button aria-pressed={stats.items.includes(stat)} onclick={() => toggle(stat)}>{label}</button>
    {/each}
  </div>
  {#if access !== "ready" && stats.items.some((stat) => measured.includes(stat))}
    <div class="row">
      <span class="stack">
        FPS permission
        {#if problem}
          <small class="problem">{problem}</small>
        {:else if access === "signOut"}
          <small>Sign out of Windows to finish</small>
        {:else}
          <small>Adds your account to Performance Log Users</small>
        {/if}
      </span>
      {#if access === "missing"}
        <button class="allow" disabled={asking} onclick={allow}>Allow</button>
      {/if}
    </div>
  {/if}
  <label class="row">
    <span>Position</span>
    <select
      value={stats.corner}
      onchange={(e) => onchange({ ...stats, corner: e.currentTarget.value as Settings["stats"]["corner"] })}
    >
      <option value="topLeft">Top left</option>
      <option value="topRight">Top right</option>
      <option value="bottomLeft">Bottom left</option>
      <option value="bottomRight">Bottom right</option>
    </select>
  </label>
  <label class="row">
    <span>Text size</span>
    <span class="slide">
      <input
        type="range"
        min="75"
        max="200"
        step="5"
        value={stats.size}
        onchange={(e) => onchange({ ...stats, size: Number(e.currentTarget.value) })}
      />
      <output class="numeric">{stats.size}%</output>
    </span>
  </label>
  <label class="row">
    <span>Opacity</span>
    <span class="slide">
      <input
        type="range"
        min="20"
        max="100"
        step="5"
        value={stats.opacity}
        onchange={(e) => onchange({ ...stats, opacity: Number(e.currentTarget.value) })}
      />
      <output class="numeric">{stats.opacity}%</output>
    </span>
  </label>
</section>

<style>
  .picks {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    padding: 0.5rem 0 0.75rem;
  }
  .picks button,
  .allow {
    flex: none;
    padding: 0.35rem 0.75rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: transparent;
    color: var(--dim);
  }
  .picks button:hover,
  .allow:hover {
    border-color: var(--dim);
  }
  .picks button[aria-pressed="true"] {
    border-color: var(--amber);
    color: var(--bone);
  }
  .allow {
    color: var(--bone);
  }
  .problem {
    color: var(--coral);
  }
  .slide {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .slide output {
    width: 3rem;
    text-align: right;
    color: var(--dim);
  }
</style>
