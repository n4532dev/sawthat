<script lang="ts" module>
  export interface Option<T> {
    value: T
    label: string
    hint?: string
    group?: string
    font?: string
  }
</script>

<script lang="ts" generics="T extends string | number | null">
  import { tick, type Snippet } from 'svelte'
  import Icon from './Icon.svelte'

  interface Props {
    value: T
    options: Option<T>[]
    label: string
    plain?: boolean
    width?: string
    trigger?: Snippet
    onopen?: () => void
    onchange?: (value: T) => void
  }
  let { value = $bindable(), options, label, plain = false, width, trigger, onopen, onchange }: Props = $props()

  let open = $state(false)
  let active = $state(0)
  let place = $state('')
  let button: HTMLButtonElement
  let list = $state<HTMLElement>()
  let typed = ''
  let typedAt = 0

  const current = $derived(options.find((o) => o.value === value))

  async function show() {
    onopen?.()
    active = Math.max(0, options.findIndex((o) => o.value === value))
    open = true
    const at = button.getBoundingClientRect()
    const below = innerHeight - at.bottom - 12
    const above = at.top - 12
    const up = below < 260 && above > below
    const side = at.left + 320 > innerWidth ? `right:${innerWidth - at.right}px` : `left:${at.left}px`
    place = `${side};min-width:${at.width}px;max-height:${Math.min(380, up ? above : below)}px;${up ? `bottom:${innerHeight - at.top + 4}px` : `top:${at.bottom + 4}px`}`
    await tick()
    reveal()
  }

  function reveal() {
    list?.querySelector('.active')?.scrollIntoView({ block: 'nearest' })
  }

  function pick(option: Option<T>) {
    open = false
    button.focus()
    if (option.value === value && !trigger) return
    value = option.value
    onchange?.(option.value)
  }

  async function key(e: KeyboardEvent) {
    if (!open) {
      if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(e.key)) {
        e.preventDefault()
        e.stopPropagation()
        show()
      }
      return
    }
    e.stopPropagation()
    const last = options.length - 1
    const moves: Record<string, number> = { ArrowDown: Math.min(last, active + 1), ArrowUp: Math.max(0, active - 1), Home: 0, End: last }
    if (e.key in moves) {
      e.preventDefault()
      active = moves[e.key]
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault()
      if (options[active]) pick(options[active])
    } else if (e.key === 'Escape' || e.key === 'Tab') {
      open = false
    } else if (e.key.length === 1) {
      typed = Date.now() - typedAt > 700 ? e.key : typed + e.key
      typedAt = Date.now()
      const match = options.findIndex((o) => o.label.toLowerCase().startsWith(typed.toLowerCase()))
      if (match >= 0) active = match
    }
    await tick()
    reveal()
  }
</script>

<svelte:window onresize={() => (open = false)} />

<button
  type="button"
  class={['select', { plain, custom: trigger }]}
  style:width
  bind:this={button}
  aria-haspopup="listbox"
  aria-expanded={open}
  aria-label={label}
  onclick={() => (open ? (open = false) : show())}
  onkeydown={key}
  onblur={() => (open = false)}
>
  {#if trigger}
    {@render trigger()}
  {:else}
    <span>{current?.label ?? 'choose'}</span>
    <Icon name="down" size={14} />
  {/if}
</button>

{#if open}
  <div class="list popup" role="listbox" tabindex="-1" aria-label={label} style={place} bind:this={list} onpointerdown={(e) => e.preventDefault()}>
    {#each options as option, i}
      {#if option.group && option.group !== options[i - 1]?.group}
        <div class="group">{option.group}</div>
      {/if}
      <div class={['option', { active: i === active }]} role="option" tabindex="-1" aria-selected={option.value === value} onpointermove={() => (active = i)} onclick={() => pick(option)}>
        <span>{option.label}</span>
        {#if option.hint}<small style:font={option.font} style:text-transform={option.font && 'none'}>{option.hint}</small>{/if}
        {#if option.value === value && !trigger}<Icon name="check" size={13} />{/if}
      </div>
    {:else}
      <div class="group">nothing to choose</div>
    {/each}
  </div>
{/if}

<style>
  .select {
    display: inline-flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: 30px;
    padding: 0 8px 0 11px;
    background: var(--raised);
    min-width: 0;
  }

  .select span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .select:hover,
  .select[aria-expanded='true'] {
    background: var(--hover);
  }

  .select > :global(svg) {
    color: var(--dim);
    flex: none;
  }

  .plain {
    padding: 0 6px 0 8px;
    gap: 5px;
    font: 12px var(--mono);
    color: var(--dim);
    background: none;
  }

  .plain:hover,
  .plain[aria-expanded='true'] {
    color: var(--text);
    background: var(--raised);
  }

  .custom,
  .custom:hover,
  .custom[aria-expanded='true'] {
    padding: 0;
    background: none;
  }

  .custom {
    color: var(--dim);
  }

  .custom:hover {
    color: var(--text);
  }

  .list {
    position: fixed;
    z-index: 60;
    overflow-y: auto;
    max-width: 380px;
    text-align: left;
    color: var(--text);
  }

  .group {
    padding: 8px 10px 4px;
    font: 11px var(--mono);
    color: var(--dim);
  }

  .option {
    display: flex;
    align-items: center;
    gap: 14px;
    height: 28px;
    padding: 0 10px;
    border-radius: var(--round);
    white-space: nowrap;
  }

  .option span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .option small {
    font-size: 12px;
    color: var(--dim);
  }

  .option.active {
    background: var(--hover);
  }

  .option.active small {
    color: var(--mid);
  }

  .option > :global(svg) {
    color: var(--accent);
  }
</style>
