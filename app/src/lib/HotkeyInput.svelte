<script lang="ts">
  interface Props {
    value: string;
    label: string;
    onchange: (value: string) => void;
  }
  let { value, label, onchange }: Props = $props();
  let listening = $state(false);

  const modifierCodes = /^(Control|Alt|Shift|Meta|OS)(Left|Right)$/;

  function keyName(code: string): string {
    if (code.startsWith("Key")) return code.slice(3);
    if (code.startsWith("Digit")) return code.slice(5);
    return code;
  }

  function capture(event: KeyboardEvent) {
    event.preventDefault();
    if (event.code === "Escape") {
      listening = false;
      return;
    }
    if (modifierCodes.test(event.code)) return;

    const parts = [];
    if (event.ctrlKey) parts.push("Ctrl");
    if (event.altKey) parts.push("Alt");
    if (event.shiftKey) parts.push("Shift");
    // A bare letter would fire while typing in every other app.
    if (parts.length === 0 && !/^F\d+$/.test(event.code)) return;
    parts.push(keyName(event.code));

    listening = false;
    onchange(parts.join("+"));
  }
</script>

<button
  class="hotkey numeric"
  class:listening
  aria-label="{label} shortcut, {value || 'not set'}. Press to change."
  onclick={() => (listening = true)}
  onkeydown={listening ? capture : undefined}
  onblur={() => (listening = false)}
>
  {listening ? "Press keys…" : value || "Not set"}
</button>

<style>
  .hotkey {
    min-width: 9.5rem;
    padding: 0.4rem 0.75rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--ink);
    text-align: center;
  }
  .hotkey:hover {
    border-color: var(--dim);
  }
  .listening {
    border-color: var(--amber);
    color: var(--amber);
  }
</style>
