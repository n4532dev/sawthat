<script lang="ts">
  import { listen } from '@tauri-apps/api/event'
  import { api, type Audio, type Devices, type Level, type Named, type Source, type SourceKind } from '../api'
  import { saveSettings } from '../state.svelte'
  import Icon from '../ui/Icon.svelte'
  import Select, { type Option } from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import { activeFilters, noFilters } from './filters'
  import Filters from './Filters.svelte'
  import Row from './Row.svelte'

  let { audio = $bindable(), other, otherName, mixed = false }: { audio: Audio; other: Audio; otherName: string; mixed?: boolean } = $props()

  let devices = $state<Devices>({ outputs: [], inputs: [], apps: [] })
  let levels = $state<Level[][]>([])
  let opened = $state('')

  const refresh = () => api.devices().then((d) => (devices = d))
  refresh()

  const shape = $derived(JSON.stringify(audio.tracks.map((t) => [t.volume, t.sources])))
  let started = false
  $effect(() => {
    shape
    const timer = setTimeout(() => api.startLevels($state.snapshot(audio) as Audio), started ? 250 : 0)
    started = true
    return () => clearTimeout(timer)
  })
  $effect(() => {
    const unlisten = listen<Level[][]>('levels', (e) => {
      const fall = (now: number, before = 0) => Math.max(now, before * 0.82)
      levels = e.payload.map((track, t) =>
        track.map((level, s) => ({ output: fall(level.output, levels[t]?.[s]?.output), gate: fall(level.gate, levels[t]?.[s]?.gate) })),
      )
    })
    return () => {
      unlisten.then((stop) => stop())
      api.stopLevels()
    }
  })

  const sonar = $derived.by(() => {
    const find = (list: Named[], word: string) => list.find((d) => d.name.toLowerCase().includes('sonar') && d.name.toLowerCase().includes(word))
    const found: [string, SourceKind, Named | undefined][] = [
      ['game', 'output', find(devices.outputs, 'gaming')],
      ['chat', 'output', find(devices.outputs, 'chat')],
      ['media', 'output', find(devices.outputs, 'media')],
      ['mic', 'input', find(devices.inputs, 'microphone')],
    ]
    return found[0][2] ? found.filter((f): f is [string, SourceKind, Named] => !!f[2]) : null
  })

  function useSonar() {
    const microphone = audio.tracks.flatMap((t) => t.sources).find((s) => s.kind === 'input' || s.kind === 'defaultInput')
    const filters = $state.snapshot(microphone?.filters) ?? noFilters()
    audio.tracks = sonar!.map(([name, kind, d]) => ({
      name,
      volume: 1,
      sources: [{ kind, id: d.id, name: d.name, volume: 1, filters: kind === 'input' ? filters : noFilters() }],
    }))
    opened = ''
    saveSettings()
  }

  function copyOther() {
    audio.tracks = $state.snapshot(other.tracks) as Audio['tracks']
    audio.separate = other.separate && !mixed
    opened = ''
    saveSettings()
  }

  const keyOf = (s: Source) => `${s.kind}|${s.id}`

  function optionsFor(source?: Source): Option<string>[] {
    const group = (name: string, kind: SourceKind, list: Named[]) => list.map((d) => ({ value: `${kind}|${d.id}`, label: d.name, group: name }))
    const list: Option<string>[] = [
      { value: 'game|', label: 'game', hint: 'whatever is being played', group: 'automatic' },
      { value: 'defaultOutput|', label: 'default output', group: 'automatic' },
      { value: 'defaultInput|', label: 'default input', group: 'automatic' },
      ...group('apps', 'app', devices.apps),
      ...group('outputs', 'output', devices.outputs),
      ...group('inputs', 'input', devices.inputs),
    ]
    if (source && !list.some((o) => o.value === keyOf(source))) {
      list.push({ value: keyOf(source), label: source.name || source.id, hint: source.kind === 'app' ? 'not running' : 'not connected', group: 'missing' })
    }
    return list
  }

  function fromKey(key: string, volume = 1, filters = noFilters()): Source {
    const [kind, id] = [key.slice(0, key.indexOf('|')) as SourceKind, key.slice(key.indexOf('|') + 1)]
    const name = [...devices.apps, ...devices.outputs, ...devices.inputs].find((d) => d.id === id)?.name ?? ''
    return { kind, id, name, volume, filters }
  }

  function addTrack() {
    audio.tracks.push({ name: `track ${audio.tracks.length + 1}`, volume: 1, sources: [] })
    saveSettings()
  }
</script>

<h2>
  audio
  <span>
    {#if sonar}<button class="link" {@attach tooltip('one track per sonar channel, without the doubled headphone mix')} onclick={useSonar}>set up for sonar</button>{/if}
    <button class="link" onclick={copyOther}>copy from {otherName}</button>
  </span>
</h2>
{#if !mixed}
  <div class="panel">
    <Row label="separate tracks" hint={audio.separate ? 'each track is saved on its own, plus one with everything' : 'everything is mixed into one track'}>
      <Toggle label="separate tracks" bind:checked={audio.separate} onchange={saveSettings} />
    </Row>
  </div>
{/if}

{#each audio.tracks as track, t}
  <div class="track panel">
    <div class="line head">
      <b class="mono">{t + 1}</b>
      <input class="field" bind:value={track.name} aria-label="track name" maxlength="24" spellcheck="false" oninput={saveSettings} />
      <div class="slider"><Slider label="{track.name} volume" bind:value={track.volume} max={2} reset={1} onchange={saveSettings} /></div>
      <span class="mono">{Math.round(track.volume * 100)}</span>
      <button
        class="icon-button"
        {@attach tooltip('remove track')}
        onclick={() => {
          audio.tracks.splice(t, 1)
          opened = ''
          saveSettings()
        }}><Icon name="close" size={14} /></button
      >
    </div>
    {#each track.sources as source, s}
      <div class="line">
        <Select
          label="source"
          width="250px"
          value={keyOf(source)}
          options={optionsFor(source)}
          onopen={refresh}
          onchange={(key) => {
            track.sources[s] = fromKey(key, source.volume, source.filters)
            saveSettings()
          }}
        />
        <div class="meter" aria-hidden="true"><i style:transform="scaleX({Math.min(1, Math.sqrt(levels[t]?.[s]?.output ?? 0))})"></i></div>
        <div class="slider"><Slider label="source volume" bind:value={source.volume} max={2} reset={1} onchange={saveSettings} /></div>
        <span class="mono">{Math.round(source.volume * 100)}</span>
        <button
          class={['link', 'filters', { active: activeFilters(source) > 0 }]}
          aria-expanded={opened === `${t} ${s}`}
          onclick={() => (opened = opened === `${t} ${s}` ? '' : `${t} ${s}`)}
        >
          filters {#if activeFilters(source)}<b class="mono">{activeFilters(source)}</b>{/if}<Icon name="down" size={12} />
        </button>
        <button
          class="icon-button"
          {@attach tooltip('remove source')}
          onclick={() => {
            track.sources.splice(s, 1)
            opened = ''
            saveSettings()
          }}><Icon name="close" size={14} /></button
        >
      </div>
      {#if opened === `${t} ${s}`}
        <Filters bind:source={track.sources[s]} outputs={devices.outputs} gate={levels[t]?.[s]?.gate ?? 0} />
      {/if}
    {/each}
    <div class="line">
      <Select
        label="add source"
        value={null as string | null}
        options={optionsFor()}
        onopen={refresh}
        onchange={(key) => {
          track.sources.push(fromKey(key!))
          saveSettings()
        }}
      >
        {#snippet trigger()}<span class="add"><Icon name="plus" size={14} />source</span>{/snippet}
      </Select>
    </div>
  </div>
{/each}
{#if audio.tracks.length < 8}
  <button class="button more" onclick={addTrack}><Icon name="plus" size={14} />track</button>
{/if}

<style>
  h2 span {
    display: flex;
    gap: 18px;
    letter-spacing: 0;
  }

  .track {
    margin-top: 10px;
    padding: 8px 10px 8px 16px;
  }

  .line {
    display: flex;
    align-items: center;
    gap: 14px;
    height: 38px;
    padding-left: 28px;
  }

  .head {
    padding-left: 0;
  }

  b {
    width: 14px;
    font-weight: 400;
    color: var(--dim);
  }

  input {
    width: 250px;
  }

  input:not(:hover, :focus) {
    background: none;
  }

  .slider {
    display: flex;
    width: 130px;
    margin-left: auto;
  }

  .line > span {
    width: 26px;
    text-align: right;
    color: var(--dim);
  }

  .head > span {
    margin-right: 96px;
  }

  .meter {
    flex: 1;
    max-width: 150px;
    height: 4px;
    background: var(--line);
    border-radius: 2px;
    overflow: hidden;
  }

  .meter i {
    display: block;
    height: 100%;
    background: var(--accent);
    transform-origin: left;
  }

  .filters {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 5px;
    width: 82px;
  }

  .filters b {
    width: auto;
    color: var(--accent);
  }

  .filters.active,
  .filters[aria-expanded='true'] {
    color: var(--text);
  }

  .filters :global(svg) {
    flex: none;
    transition: transform 0.25s var(--ease);
  }

  .filters[aria-expanded='true'] :global(svg) {
    transform: rotate(180deg);
  }

  .add {
    display: flex;
    align-items: center;
    gap: 6px;
    font: 12px var(--mono);
  }

  .more {
    margin-top: 12px;
  }
</style>
