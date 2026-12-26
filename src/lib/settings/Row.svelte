<script lang="ts">
  import type { Snippet } from 'svelte'

  let { label, hint, off = false, children }: { label: string; hint?: string; off?: boolean; children: Snippet } = $props()
</script>

<div class={['row', { off }]}>
  <div class="text">
    <span>{label}</span>
    {#if hint}<small>{hint}</small>{/if}
  </div>
  <div class="control">{@render children()}</div>
</div>

<style>
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 32px;
    min-height: 50px;
    padding: 9px 16px;
  }

  .row + :global(.row) {
    border-top: 1px solid var(--line);
  }

  .off .text {
    opacity: 0.45;
  }

  small {
    display: block;
    font-size: 12.5px;
    color: var(--dim);
  }

  .control {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 12px;
    flex: none;
  }
</style>
