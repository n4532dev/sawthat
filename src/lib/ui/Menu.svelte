<script lang="ts" module>
  export interface MenuItem {
    label: string
    key?: string
    run: () => void
  }
</script>

<script lang="ts">
  let { x, y, items, onclose }: { x: number; y: number; items: (MenuItem | null)[]; onclose: () => void } = $props()
  let menu: HTMLElement
  let left = $state(0)
  let top = $state(0)

  $effect(() => {
    const before = document.activeElement as HTMLElement | null
    left = Math.min(x, innerWidth - menu.offsetWidth - 6)
    top = Math.min(y, innerHeight - menu.offsetHeight - 6)
    menu.focus()
    return () => before?.focus()
  })

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key === 'Escape' || e.key === 'Tab') return onclose()
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (!by) return
    e.preventDefault()
    const buttons = [...menu.querySelectorAll('button')]
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement)
    buttons[(at + by + buttons.length + (at < 0 && by < 0 ? 1 : 0)) % buttons.length].focus()
  }
</script>

<svelte:window onpointerdown={(e) => !menu.contains(e.target as Node) && onclose()} onblur={onclose} onresize={onclose} />

<div class="menu popup" role="menu" tabindex="-1" bind:this={menu} style:left="{left}px" style:top="{top}px" onkeydown={key}>
  {#each items as item}
    {#if item}
      <button
        role="menuitem"
        onpointerenter={(e) => e.currentTarget.focus()}
        onclick={() => {
          onclose()
          item.run()
        }}
      >
        {item.label}
        {#if item.key}<kbd>{item.key}</kbd>{/if}
      </button>
    {:else}
      <hr />
    {/if}
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    z-index: 70;
    min-width: 184px;
    outline: 0;
    animation: fade 0.2s var(--ease);
  }

  button {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    height: 28px;
    padding: 0 10px;
    text-align: left;
    transition: none;
  }

  button:focus {
    background: var(--hover);
    outline: 0;
  }

  kbd {
    font: 11px var(--mono);
    color: var(--dim);
  }
</style>
