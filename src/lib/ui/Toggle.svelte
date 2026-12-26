<script lang="ts">
  let { checked = $bindable(), label, disabled = false, onchange }: { checked: boolean; label: string; disabled?: boolean; onchange?: () => void } = $props()

  function flip() {
    checked = !checked
    onchange?.()
  }
</script>

<button type="button" class={['toggle', { checked }]} role="switch" aria-checked={checked} aria-label={label} {disabled} onclick={flip}><i></i></button>

<style>
  .toggle {
    width: 34px;
    height: 20px;
    padding: 3px;
    background: var(--line-strong);
    border-radius: 10px;
    flex: none;
  }

  i {
    display: block;
    width: 14px;
    height: 14px;
    background: var(--mid);
    border-radius: 50%;
    transition:
      transform 0.25s var(--ease),
      background 0.25s var(--ease);
  }

  .toggle:hover:not(:disabled) i {
    background: var(--text);
  }

  .checked {
    background: var(--accent);
  }

  .checked i,
  .checked:hover:not(:disabled) i {
    background: var(--surface);
    transform: translateX(14px);
  }

  .toggle:disabled {
    opacity: 0.35;
  }
</style>
