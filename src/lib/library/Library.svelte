<script lang="ts" module>
  type Range = 'any' | 'today' | 'week' | 'month'
  type Length = 'any' | 'short' | 'medium' | 'long'
  type Sort = 'newest' | 'oldest' | 'longest' | 'largest'

  const ranges: Option<Range>[] = [
    { value: 'any', label: 'any date' },
    { value: 'today', label: 'today' },
    { value: 'week', label: 'last 7 days' },
    { value: 'month', label: 'last 30 days' },
  ]
  const lengths: Option<Length>[] = [
    { value: 'any', label: 'any length' },
    { value: 'short', label: 'under 1 min' },
    { value: 'medium', label: '1 to 10 min' },
    { value: 'long', label: 'over 10 min' },
  ]
  const sorts: Option<Sort>[] = [
    { value: 'newest', label: 'newest' },
    { value: 'oldest', label: 'oldest' },
    { value: 'longest', label: 'longest' },
    { value: 'largest', label: 'largest' },
  ]
</script>

<script lang="ts">
  import { api, type Item, type Service } from '../api'
  import { bytes, dayName, daysAgo } from '../format'
  import { serviceName } from '../services'
  import { app, attempt, connected, upload, uploadTarget } from '../state.svelte'
  import Icon from '../ui/Icon.svelte'
  import Menu, { type MenuItem } from '../ui/Menu.svelte'
  import Modal from '../ui/Modal.svelte'
  import Select, { type Option } from '../ui/Select.svelte'
  import Card from './Card.svelte'

  let category = $state<'all' | 'recording' | 'clip' | 'favorite'>('all')
  let game = $state<string | null>(null)
  let search = $state('')
  let range = $state<Range>('any')
  let length = $state<Length>('any')
  let sort = $state<Sort>('newest')
  let selected = $state<string[]>([])
  let renaming = $state<string | null>(null)
  let deleting = $state<string[] | null>(null)
  let menu = $state<{ x: number; y: number; items: (MenuItem | null)[] } | null>(null)
  let searchBox = $state<HTMLInputElement>()

  const inCategory = (item: Item) => category === 'all' || (category === 'favorite' ? item.favorite : item.kind === category)

  const categories = $derived([
    { id: 'all' as const, label: 'all', count: app.items.length },
    { id: 'recording' as const, label: 'recordings', count: app.items.filter((i) => i.kind === 'recording').length },
    { id: 'clip' as const, label: 'clips', count: app.items.filter((i) => i.kind === 'clip').length },
    { id: 'favorite' as const, label: 'favorites', count: app.items.filter((i) => i.favorite).length },
  ])

  const games = $derived.by(() => {
    const counts = new Map<string, number>()
    for (const item of app.items) counts.set(item.game, (counts.get(item.game) ?? 0) + (inCategory(item) ? 1 : 0))
    return [...counts].sort((a, b) => a[0].localeCompare(b[0]))
  })

  const shown = $derived.by(() => {
    const words = search.toLowerCase().split(/\s+/).filter(Boolean)
    const maxDays = { any: Infinity, today: 0, week: 6, month: 29 }[range]
    const [min, max] = { any: [0, Infinity], short: [0, 60], medium: [60, 600], long: [600, Infinity] }[length]
    const by = {
      newest: (a: Item, b: Item) => b.created - a.created,
      oldest: (a: Item, b: Item) => a.created - b.created,
      longest: (a: Item, b: Item) => b.duration - a.duration,
      largest: (a: Item, b: Item) => b.size - a.size,
    }[sort]
    return app.items
      .filter((i) => inCategory(i) && (!game || i.game === game))
      .filter((i) => i.duration >= min && i.duration < max && daysAgo(i.created) <= maxDays)
      .filter((i) => words.every((w) => `${i.title} ${i.game}`.toLowerCase().includes(w)))
      .sort(by)
  })

  const groups = $derived.by(() => {
    if (sort === 'longest' || sort === 'largest') return [{ name: sort === 'longest' ? 'longest first' : 'largest first', items: shown }]
    const days: { name: string; items: Item[] }[] = []
    for (const item of shown) {
      const name = dayName(item.created)
      if (days.at(-1)?.name === name) days.at(-1)!.items.push(item)
      else days.push({ name, items: [item] })
    }
    return days
  })

  const total = $derived(app.items.reduce((sum, i) => sum + i.size, 0))
  const filtered = $derived(!!search || range !== 'any' || length !== 'any' || !!game || category !== 'all')

  function clearFilters() {
    category = 'all'
    game = null
    search = ''
    range = 'any'
    length = 'any'
  }

  function select(id: string, extend: boolean) {
    if (extend && selected.length) {
      const order = shown.map((i) => i.id)
      const [a, b] = [order.indexOf(selected.at(-1)!), order.indexOf(id)].sort((x, y) => x - y)
      selected = [...new Set([...selected, ...order.slice(Math.max(0, a), b + 1), id])]
    } else {
      selected = selected.includes(id) ? selected.filter((s) => s !== id) : [...selected, id]
    }
  }

  function openMenu(e: MouseEvent, item: Item) {
    const ids = selected.includes(item.id) ? $state.snapshot(selected) : [item.id]
    const many = ids.length > 1
    const single: (MenuItem | null)[] = [
      { label: 'open', run: () => (app.open = item.id) },
      { label: 'rename', run: () => (renaming = item.id) },
      { label: item.favorite ? 'remove favorite' : 'favorite', run: () => attempt(api.updateItem(item.id, { favorite: !item.favorite })) },
      { label: 'show in folder', run: () => attempt(api.reveal(item.id)) },
    ]
    const places = many ? [] : (Object.entries(item.uploads ?? {}) as [Service, string][]).filter(([, url]) => url)
    const cloud: MenuItem[] = [
      ...connected().map((service) => ({ label: `upload to ${serviceName[service]}`, run: () => upload(ids, service) })),
      ...places.map(([service]) => ({ label: `open in ${serviceName[service]}`, run: () => attempt(api.openUpload(item.id, service)) })),
    ]
    menu = {
      x: e.clientX,
      y: e.clientY,
      items: [
        ...(many ? [] : single),
        { label: many ? `copy ${ids.length} files` : 'copy file', run: () => attempt(api.copy(ids)) },
        ...(cloud.length ? [null, ...cloud] : []),
        null,
        { label: many ? `delete ${ids.length}` : 'delete', run: () => (deleting = ids) },
      ],
    }
  }

  async function confirmDelete() {
    const ids = deleting!
    deleting = null
    selected = selected.filter((s) => !ids.includes(s))
    await attempt(api.deleteItems(ids))
  }

  function key(e: KeyboardEvent) {
    if (app.open || app.tab !== 'library' || deleting || menu) return
    const typing = document.activeElement instanceof HTMLInputElement
    if (e.ctrlKey && e.code === 'KeyF') {
      e.preventDefault()
      searchBox?.focus()
    } else if (e.key === 'Escape') {
      if (typing) (document.activeElement as HTMLElement).blur()
      else selected = []
    } else if (!typing && e.ctrlKey && e.code === 'KeyA') {
      e.preventDefault()
      selected = shown.map((i) => i.id)
    } else if (!typing && e.key === 'Delete' && selected.length) {
      deleting = $state.snapshot(selected)
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="library">
  <aside>
    <div class="list">
      {#each categories as c}
        <button class={['side-item', { on: category === c.id }]} onclick={() => (category = c.id)}><span>{c.label}</span><b>{c.count}</b></button>
      {/each}
    </div>
    <h3>games</h3>
    <div class="list games">
      <button class={['side-item', { on: !game }]} onclick={() => (game = null)}><span>every game</span></button>
      {#each games as [name, count] (name)}
        <button class={['side-item', { on: game === name, none: !count }]} onclick={() => (game = game === name ? null : name)}><span>{name}</span><b>{count}</b></button>
      {/each}
    </div>
    <footer>
      <span class="mono">{app.items.length ? bytes(total) : ''}</span>
      <button class="link" onclick={() => attempt(api.openFolder())}>open folder</button>
    </footer>
  </aside>

  <main>
    <div class="bar">
      {#if selected.length}
        <span>{selected.length} selected</span>
        <button class="link" onclick={() => attempt(api.copy(selected))}>copy files</button>
        {#if uploadTarget()}
          <button
            class="link"
            onclick={() => {
              upload($state.snapshot(selected))
              selected = []
            }}>upload</button
          >
        {/if}
        <button class="link" onclick={() => (deleting = $state.snapshot(selected))}>delete</button>
        <button class="link" onclick={() => (selected = [])}>clear</button>
      {:else}
        <label class="search">
          <Icon name="search" />
          <input placeholder="search" bind:value={search} bind:this={searchBox} spellcheck="false" />
        </label>
        <Select plain label="date" bind:value={range} options={ranges} />
        <Select plain label="length" bind:value={length} options={lengths} />
        <Select plain label="sort" bind:value={sort} options={sorts} />
      {/if}
    </div>

    <div class="scroll">
      {#each groups as group (group.name)}
        <section>
          <h2>{group.name}</h2>
          <div class="grid">
            {#each group.items as item (item.id)}
              <Card
                {item}
                selected={selected.includes(item.id)}
                selecting={selected.length > 0}
                renaming={renaming === item.id}
                onopen={() => (app.open = item.id)}
                onselect={(extend) => select(item.id, extend)}
                onmenu={(e) => openMenu(e, item)}
                onrenamed={() => (renaming = null)}
              />
            {/each}
          </div>
        </section>
      {:else}
        <div class="empty">
          {#if app.items.length && filtered}
            <h1>nothing matches.</h1>
            <p>no video fits these filters</p>
            <button class="button" onclick={clearFilters}>clear filters</button>
          {:else}
            <h1>no videos yet.</h1>
            {#if app.settings?.clipping.enabled}
              <p>open a game, then press <span class="mono shimmer">{app.settings.clipping.saveKey || 'the clip key'}</span> to keep the last {app.settings.clipping.length} seconds</p>
            {:else}
              <p>turn on clipping or recording in settings</p>
            {/if}
            <button class="button" onclick={() => (app.tab = 'settings')}>settings</button>
          {/if}
        </div>
      {/each}
    </div>
  </main>
</div>

{#if menu}<Menu {...menu} onclose={() => (menu = null)} />{/if}

{#if deleting}
  <Modal title={deleting.length > 1 ? `delete ${deleting.length} videos?` : 'delete this video?'} onclose={() => (deleting = null)}>
    <p class="hint">the {deleting.length > 1 ? 'files move' : 'file moves'} to the recycle bin</p>
    <div class="actions">
      <button class="button" onclick={() => (deleting = null)}>cancel</button>
      <button class="button solid" data-autofocus onclick={confirmDelete}>delete</button>
    </div>
  </Modal>
{/if}

<style>
  .library {
    display: flex;
    height: 100%;
  }

  aside {
    display: flex;
    flex-direction: column;
    width: 212px;
    padding: 8px 0 0 14px;
    flex: none;
  }

  h3 {
    padding: 24px 10px 6px;
    font: 12px var(--mono);
    color: #555;
  }

  .list span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .list b {
    font-weight: 400;
    opacity: 0.7;
  }

  .list .none:not(.on) {
    color: #555;
  }

  .games {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    height: 52px;
    padding: 0 10px;
    color: var(--dim);
  }

  main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 46px;
    padding: 0 28px;
    flex: none;
  }

  .bar > span {
    margin-right: 8px;
  }

  .bar .link {
    height: 30px;
    padding: 0 8px;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: 1;
    height: 32px;
    margin-right: 8px;
    padding: 0 11px;
    color: var(--dim);
    background: var(--raised);
    border-radius: var(--round);
    transition:
      color 0.2s var(--ease),
      background 0.2s var(--ease);
  }

  .search input {
    flex: 1;
    height: 100%;
    color: var(--text);
  }

  .search:hover,
  .search:focus-within {
    background: var(--hover);
  }

  .search:focus-within {
    color: var(--accent);
    outline: 1px solid var(--accent);
  }

  .search input:focus-visible {
    outline: 0;
  }

  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 16px 28px 40px;
  }

  section {
    margin-bottom: 36px;
  }

  h2 {
    margin-bottom: 12px;
    font-size: 16px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(232px, 1fr));
    gap: 24px 16px;
  }

  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    min-height: 100%;
    padding-bottom: 60px;
    text-align: center;
  }

  .empty h1 {
    font-size: 32px;
    font-weight: 600;
    letter-spacing: -0.8px;
    line-height: 1.2;
  }

  .empty p {
    margin-top: 8px;
    font-size: 15px;
  }

  .empty p,
  .hint {
    color: var(--mid);
  }

  .empty .mono {
    font-size: 14px;
  }

  .empty .button {
    margin-top: 24px;
  }
</style>
