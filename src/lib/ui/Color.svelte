<script lang="ts">
  import { tooltip } from './tooltip'

  let { value, label, onpick }: { value: string; label: string; onpick: (color: string) => void } = $props()

  const colors = ['#ffffff', '#929292', '#111111', '#ff4d4d', '#ff9f43', '#ffd93d', '#5ad67d', '#4dc4ff', '#5b7cfa', '#c77dff', '#ff7ac6', '#90bce0']
  let open = $state(false)
  let place = $state('')
  let button: HTMLButtonElement
  let popup = $state<HTMLElement>()

  function show() {
    const at = button.getBoundingClientRect()
    place = `left:${Math.min(at.left, innerWidth - 190)}px;bottom:${innerHeight - at.top + 6}px`
    open = true
  }

  $effect(() => popup?.querySelector<HTMLElement>('.on, .color')?.focus())

  function key(e: KeyboardEvent) {
    if (!open || e.key !== 'Escape') return
    e.stopPropagation()
    open = false
    button.focus()
  }

  function type(e: Event) {
    const input = e.currentTarget as HTMLInputElement
    const hex = input.value.trim().replace(/^#?/, '#').toLowerCase()
    if (/^#[0-9a-f]{6}$/.test(hex)) onpick(hex)
    else input.value = value
  }
</script>

<svelte:window onresize={() => (open = false)} onpointerdown={(e) => !popup?.contains(e.target as Node) && !button.contains(e.target as Node) && (open = false)} />

<div class="picker" role="presentation" onkeydown={key}>
  <button type="button" class="icon-button" bind:this={button} {@attach tooltip(label)} aria-expanded={open} onclick={() => (open ? (open = false) : show())}><i style:background={value}></i></button>
  {#if open}
    <div class="colors popup" role="dialog" aria-label={label} style={place} bind:this={popup}>
      {#each colors as color}
        <button type="button" class={['color', { on: color === value }]} aria-label={color} style:background={color} onclick={() => onpick(color)}></button>
      {/each}
      <input class="field mono" aria-label="hex color" {value} spellcheck="false" maxlength="7" onchange={type} onkeydown={(e) => e.key === 'Enter' && type(e)} />
    </div>
  {/if}
</div>

<style>
  .picker {
    display: contents;
  }

  i {
    width: 16px;
    height: 16px;
    border: 1px solid var(--line-strong);
    border-radius: 50%;
  }

  .colors {
    position: fixed;
    z-index: 60;
    display: grid;
    grid-template-columns: repeat(6, 22px);
    gap: 7px;
    padding: 10px;
    animation: fade 0.2s var(--ease);
  }

  .color {
    width: 22px;
    height: 22px;
    border: 1px solid var(--line-strong);
    border-radius: 50%;
  }

  .color:hover {
    border-color: var(--text);
  }

  .color.on {
    outline: 1px solid var(--accent);
    outline-offset: 2px;
  }

  input {
    grid-column: 1 / -1;
    width: 100%;
    margin-top: 3px;
  }
</style>
