<script lang="ts">
  import { api, type GameRule, type InstalledGame, type Keep, type Named } from '../api'
  import { app, notify, saveSettings } from '../state.svelte'
  import Icon from '../ui/Icon.svelte'
  import Select from '../ui/Select.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import { keeps } from './options'
  import Row from './Row.svelte'

  const settings = $derived(app.settings!)
  let installed = $state<InstalledGame[]>([])
  let open = $state<Named[]>([])
  let search = $state('')

  const fresh: GameRule = { name: '', record: true, clip: true, keep: null, added: false, blacklisted: false }
  const isFolder = (key: string) => key.includes('\\')

  const matches = (...texts: string[]) => texts.join(' ').toLowerCase().includes(search.trim().toLowerCase())

  const games = $derived.by(() => {
    const names = new Set(installed.map((g) => g.name))
    const others = Object.entries(settings.games)
      .filter(([key, rule]) => !installed.some((g) => g.key === key) && !isFolder(key) && (rule.added || !names.has(rule.name)))
      .map(([key, rule]) => ({ key, name: rule.name, launcher: '' }))
    return [...installed, ...others]
      .map((g) => ({ ...g, rule: settings.games[g.key] ?? fresh }))
      .filter((g) => !g.rule.blacklisted)
      .sort((a, b) => a.name.localeCompare(b.name))
  })
  const shown = $derived(games.filter((g) => matches(g.rule.name, g.name, g.key)))
  const blacklist = $derived(
    Object.entries(settings.games)
      .filter(([key, rule]) => rule.blacklisted && matches(rule.name, key))
      .map(([key, rule]) => ({ key, name: rule.name }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  )
  const candidates = $derived(open.filter((a) => !games.some((g) => g.key === a.id)).map((a) => ({ value: a.id as string | null, label: a.name, hint: a.id })))
  const keepOptions = [{ value: null as Keep | null, label: 'default' }, ...keeps]

  const refresh = () => api.openApps().then((a) => (open = a))
  refresh()
  api.games().then((found) => (installed = found))

  function change(key: string, part: Partial<GameRule>) {
    settings.games[key] = { ...(settings.games[key] ?? fresh), ...part }
    saveSettings()
  }

  function add(exe: string | null) {
    if (exe) change(exe, { name: exe.replace(/\.exe$/, ''), added: true })
  }

  const restore = (key: string) => change(key, { blacklisted: false })

  function remove(key: string, name: string) {
    if (settings.games[key]?.added) {
      delete settings.games[key]
      saveSettings()
      return
    }
    change(key, { name, blacklisted: true })
    notify(`${name} is blacklisted`, { label: 'undo', run: () => restore(key) })
  }
</script>

<h1>games</h1>
<p>installed games are found on their own, others the first time they are opened. add anything that is missed, and remove what should never be used.</p>

<div class="tools">
  <input class="search field" bind:value={search} placeholder="search {games.length} games" aria-label="search games" spellcheck="false" />
  <Select label="add an open app" value={null as string | null} options={candidates} onopen={refresh} onchange={add}>
    {#snippet trigger()}<span class="button"><Icon name="plus" size={14} />add an open app</span>{/snippet}
  </Select>
</div>

{#if shown.length}
  <div class="table panel">
    <div class="head"><span>game</span><span>record</span><span>clip</span><span>keep</span></div>
    {#each shown as { key, name, launcher, rule } (key)}
      <div>
        <div class="name">
          <input
            value={rule.name || name}
            aria-label="name of {name}"
            spellcheck="false"
            oninput={(e) => change(key, { name: e.currentTarget.value.trim() })}
            onblur={(e) => (e.currentTarget.value ||= name)}
          />
          <small class="mono" {@attach tooltip(key)}>{launcher || (isFolder(key) ? 'folder' : key)}</small>
        </div>
        <Toggle label="record {name}" bind:checked={() => rule.record, (record) => change(key, { record })} />
        <Toggle label="clip {name}" bind:checked={() => rule.clip, (clip) => change(key, { clip })} />
        <Select plain label="keep for {name}" bind:value={() => rule.keep, (keep) => change(key, { keep })} options={keepOptions} />
        <button class="icon-button" {@attach tooltip(rule.added ? 'remove' : 'remove and blacklist')} onclick={() => remove(key, rule.name || name)}><Icon name="close" size={14} /></button>
      </div>
    {/each}
  </div>
{:else if games.length && !blacklist.length}
  <p>nothing matches "{search}"</p>
{/if}

{#if blacklist.length}
  <h2>blacklisted</h2>
  <p class="about">never recorded, clipped or found again until you restore them</p>
  <div class="panel">
    {#each blacklist as { key, name } (key)}
      <Row label={name} hint={key}><button class="button" aria-label="restore {name}" onclick={() => restore(key)}>restore</button></Row>
    {/each}
  </div>
{/if}

<style>
  .tools {
    display: flex;
    gap: 8px;
    margin: 18px 0 14px;
  }

  .tools .button {
    color: var(--text);
  }

  .search {
    flex: 1;
  }

  .about {
    margin-bottom: 10px;
  }

  .table > div {
    display: grid;
    grid-template-columns: 1fr 64px 64px 124px 30px;
    align-items: center;
    min-height: 54px;
    padding: 0 10px 0 16px;
  }

  .table > div + div {
    border-top: 1px solid var(--line);
  }

  .table .head {
    min-height: 36px;
    color: var(--dim);
    font: 12px var(--mono);
  }

  .head span:last-child {
    padding-left: 8px;
  }

  .name {
    min-width: 0;
    padding-right: 20px;
  }

  .name input {
    display: block;
    width: 100%;
    border-radius: 0;
  }

  .name input:focus {
    color: var(--accent);
    outline: 0;
  }

  small {
    color: var(--dim);
  }
</style>
