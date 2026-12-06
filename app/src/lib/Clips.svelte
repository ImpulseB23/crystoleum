<script lang="ts">
  import { fileSize, openClip, revealClip, type Clip } from "./api";

  interface Props {
    clips: Clip[];
    folder: string;
    saveKey: string;
  }
  let { clips, folder, saveKey }: Props = $props();

  const day = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });
  const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });

  const groups = $derived.by(() => {
    const byDay = new Map<string, Clip[]>();
    for (const clip of clips) {
      const key = day.format(clip.modified);
      byDay.set(key, [...(byDay.get(key) ?? []), clip]);
    }
    return [...byDay];
  });

  const kind = (clip: Clip) => (clip.name.includes("Recording") ? "Recording" : "Replay");
</script>

{#if clips.length === 0}
  <div class="empty">
    <p class="lead">Nothing saved yet.</p>
    <p>
      {#if saveKey}Press <kbd>{saveKey}</kbd> in a game to keep what just happened.{:else}Use the
        button on the left to keep what just happened.{/if}
      Clips land in <span class="folder">{folder}</span>.
    </p>
  </div>
{:else}
  {#each groups as [label, items]}
    <h2>{label}</h2>
    <ul>
      {#each items as clip (clip.path)}
        <li>
          <button class="open" onclick={() => openClip(clip.path)} title="Play {clip.name}">
            <span class="time numeric">{time.format(clip.modified)}</span>
            <span class="kind">{kind(clip)}</span>
            <span class="size numeric">{fileSize(clip.bytes)}</span>
          </button>
          <button class="reveal" onclick={() => revealClip(clip.path)}>Show in folder</button>
        </li>
      {/each}
    </ul>
  {/each}
{/if}

<style>
  h2 {
    margin: 1.25rem 0 0.25rem;
    font-size: var(--step--1);
    font-weight: 500;
    color: var(--dim);
  }
  h2:first-child {
    margin-top: 0;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    border-bottom: 1px solid var(--line);
  }

  button {
    border: 0;
    background: transparent;
  }
  .open {
    flex: 1;
    display: grid;
    grid-template-columns: 4.5rem 1fr auto;
    gap: 1rem;
    padding: 0.7rem 0.5rem 0.7rem 0;
    text-align: left;
  }
  .open:hover .kind {
    color: var(--amber);
  }
  .time {
    font-weight: 600;
  }
  .size,
  .reveal {
    color: var(--dim);
    font-size: var(--step--1);
  }
  .reveal {
    padding: 0.4rem 0 0.4rem 1rem;
    visibility: hidden;
  }
  li:hover .reveal,
  .reveal:focus-visible {
    visibility: visible;
  }
  .reveal:hover {
    color: var(--bone);
  }

  .empty {
    max-width: 30rem;
    padding-top: 3rem;
    color: var(--dim);
  }
  .lead {
    margin-bottom: 0.5rem;
    font-size: var(--step-2);
    font-weight: 600;
    color: var(--bone);
  }
  kbd {
    padding: 0.1rem 0.4rem;
    border: 1px solid var(--line);
    border-radius: 4px;
    font: inherit;
    color: var(--bone);
  }
  .folder {
    color: var(--bone);
    overflow-wrap: anywhere;
  }
</style>
