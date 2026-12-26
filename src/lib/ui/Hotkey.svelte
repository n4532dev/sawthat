<script lang="ts">
  import { api } from '../api'

  let { value = $bindable(), label, onchange }: { value: string; label: string; onchange: () => void } = $props()
  let waiting = $state(false)

  async function learn() {
    waiting = true
    const key = await api.learnHotkey()
    waiting = false
    if (!key || key === 'escape') return
    value = key === 'backspace' ? '' : key
    onchange()
  }

  function block(e: KeyboardEvent) {
    if (!waiting) return
    e.preventDefault()
    e.stopPropagation()
  }
</script>

<svelte:window onkeydowncapture={block} onkeyupcapture={block} />

<button type="button" class={['mono', { waiting }]} aria-label="{label}, {value || 'not set'}" onclick={() => waiting || learn()}>
  {waiting ? 'press a key' : value || 'not set'}
</button>
{#if waiting}<small>esc to cancel, backspace to clear</small>{/if}

<style>
  button {
    order: 1;
    min-width: 112px;
    height: 30px;
    padding: 0 12px;
    background: var(--raised);
  }

  button:hover {
    background: var(--hover);
  }

  .waiting {
    color: var(--accent);
    outline: 1px solid var(--accent);
  }

  small {
    font-size: 12px;
    color: var(--dim);
  }
</style>
