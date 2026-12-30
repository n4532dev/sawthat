<script lang="ts">
  import { tick } from 'svelte'
  import { api, type Category, type Info } from '../api'
  import Icon from '../ui/Icon.svelte'

  let { info, onchange }: { info: Info; onchange: () => void } = $props()

  interface Choice {
    label: string
    on: boolean
    pick: () => void
  }

  let open = $state(false)
  let search = $state('')
  let found = $state<Category[]>([])
  let note = $state('')
  let active = $state(0)
  let place = $state('')
  let button: HTMLButtonElement
  let input = $state<HTMLInputElement>()
  let timer = 0

  const set = (followGame: boolean, category: Category | null) => () => Object.assign(info, { followGame, category })
  const choices = $derived<Choice[]>([
    ...(search
      ? []
      : [
          { label: 'the game i am playing', on: info.followGame, pick: set(true, null) },
          { label: 'leave it as it is', on: !info.followGame && !info.category, pick: set(false, null) },
        ]),
    ...found.map((c) => ({ label: c.name, on: info.category?.id === c.id, pick: set(false, c) })),
  ])
  const current = $derived(info.followGame ? 'the game i am playing' : (info.category?.name ?? 'leave it as it is'))

  async function show() {
    const at = button.getBoundingClientRect()
    const up = innerHeight - at.bottom < 300
    place = `right:${innerWidth - at.right}px;${up ? `bottom:${innerHeight - at.top + 4}px` : `top:${at.bottom + 4}px`}`
    search = note = ''
    found = []
    active = 0
    open = true
    await tick()
    input?.focus()
  }

  function close() {
    open = false
    clearTimeout(timer)
  }

  function look() {
    clearTimeout(timer)
    active = 0
    const wanted = search.trim()
    if (!wanted) return (found = [])
    timer = window.setTimeout(async () => {
      try {
        const categories = await api.findCategories(wanted)
        if (search.trim() !== wanted) return
        found = categories
        note = categories.length ? '' : 'nothing found'
      } catch (e) {
        note = String(e)
      }
    }, 300)
  }

  function pick(choice: Choice) {
    choice.pick()
    close()
    button.focus()
    onchange()
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (by) active = Math.max(0, Math.min(choices.length - 1, active + by))
    else if (e.key === 'Enter' && choices[active]) pick(choices[active])
    else if (e.key === 'Escape') {
      close()
      button.focus()
    } else return
    e.preventDefault()
  }
</script>

<svelte:window onresize={close} />

<button type="button" class="field" aria-haspopup="listbox" aria-expanded={open} aria-label="game" bind:this={button} onclick={() => (open ? close() : show())}>
  <span>{current}</span>
  <Icon name="down" size={14} />
</button>

{#if open}
  <div class="popup" style={place} onpointerdown={(e) => e.target !== input && e.preventDefault()}>
    <input class="field" placeholder="search on twitch" aria-label="search for a game" spellcheck="false" bind:this={input} bind:value={search} oninput={look} onkeydown={key} onblur={close} />
    <div class="list" role="listbox" aria-label="games">
      {#each choices as choice, i (choice.label)}
        <div class={['option', { active: i === active }]} role="option" tabindex="-1" aria-selected={choice.on} onpointermove={() => (active = i)} onclick={() => pick(choice)}>
          <span>{choice.label}</span>
          {#if choice.on}<Icon name="check" size={13} />{/if}
        </div>
      {:else}
        <small>{note || 'searching'}</small>
      {/each}
    </div>
  </div>
{/if}

<style>
  button {
    display: inline-flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: var(--field, 260px);
    padding: 0 8px 0 11px;
  }

  span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  button > :global(svg) {
    color: var(--dim);
    flex: none;
  }

  .popup {
    position: fixed;
    z-index: 60;
    width: 300px;
  }

  input {
    width: 100%;
    margin-bottom: 5px;
  }

  .list {
    max-height: 220px;
    overflow-y: auto;
  }

  .option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 28px;
    padding: 0 10px;
    border-radius: var(--round);
  }

  .option.active {
    background: var(--hover);
  }

  .option > :global(svg) {
    color: var(--accent);
    flex: none;
  }

  small {
    display: block;
    padding: 5px 10px;
    color: var(--dim);
  }
</style>
