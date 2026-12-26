<script lang="ts">
  import { api, type Filters, type Named, type Source } from '../api'
  import { attempt, saveSettings } from '../state.svelte'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import { activeFilters, isMicrophone, noFilters } from './filters'
  import Row from './Row.svelte'

  let { source = $bindable(), outputs, gate }: { source: Source; outputs: Named[]; gate: number } = $props()

  const filters = $derived(source.filters)
  const heard = $derived(Math.min(1, Math.max(0, (20 * Math.log10(gate || 1e-6) + 80) / 70)))
  const signed = (n: number) => (n > 0 ? `+${n}` : `${n}`)

  const noiseHints: Record<Filters['noise'], string> = {
    off: 'fans, hiss and room noise',
    light: 'takes a little off steady noise',
    medium: 'takes down fans and hiss',
    strong: 'takes down loud steady noise',
    voice: 'keeps talking and takes down the rest, even typing',
  }

  const echoDevices = $derived([
    { value: '', label: 'default output' },
    ...outputs.map((d) => ({ value: d.id, label: d.name })),
    ...(filters.echoDevice && outputs.length && !outputs.some((d) => d.id === filters.echoDevice) ? [{ value: filters.echoDevice, label: 'output not connected' }] : []),
  ])

  let stage = $state<'idle' | 'ready' | 'recording' | 'playing'>('idle')
  let player: AudioContext | undefined
  let closed = false

  async function listen() {
    stage = 'ready'
    const timer = setTimeout(() => (stage = 'recording'), 1000)
    let samples = new Float32Array()
    const recorded = await attempt(api.recordSample($state.snapshot(source) as Source).then((data) => (samples = new Float32Array(data))))
    clearTimeout(timer)
    if (closed) return
    if (!recorded) {
      stage = 'idle'
      return
    }
    player = new AudioContext({ sampleRate: 48000 })
    const buffer = player.createBuffer(2, samples.length / 2, 48000)
    for (const channel of [0, 1]) {
      buffer.getChannelData(channel).forEach((_, i, out) => (out[i] = samples[i * 2 + channel]))
    }
    const playback = player.createBufferSource()
    playback.buffer = buffer
    playback.connect(player.destination)
    playback.onended = stop
    playback.start()
    stage = 'playing'
  }

  function stop() {
    player?.close()
    player = undefined
    stage = 'idle'
  }

  $effect(() => () => {
    closed = true
    player?.close()
  })
</script>

<div class="filters">
  <Row label="noise removal" hint={noiseHints[filters.noise]}>
    <Select
      label="noise removal"
      width="180px"
      bind:value={filters.noise}
      onchange={saveSettings}
      options={[
        { value: 'off', label: 'off' },
        { value: 'light', label: 'light' },
        { value: 'medium', label: 'medium' },
        { value: 'strong', label: 'strong' },
        { value: 'voice', label: 'voice only' },
      ]}
    />
  </Row>
  {#if isMicrophone(source)}
    <Row label="echo removal" hint="takes out what your speakers play into the microphone">
      {#if filters.echo}
        <Select label="speakers" width="180px" bind:value={filters.echoDevice} onchange={saveSettings} options={echoDevices} />
      {/if}
      <Toggle label="echo removal" bind:checked={filters.echo} onchange={saveSettings} />
    </Row>
  {/if}
  <Row label="gain" hint="loud parts are limited, so it never clips">
    <div class="slider"><Slider label="gain" bind:value={filters.gain} min={-20} max={30} step={0.5} reset={0} text="{filters.gain} db" onchange={saveSettings} /></div>
    <span class="mono">{signed(filters.gain)} db</span>
  </Row>
  <Row label="auto gain" hint="brings quiet and loud talking to the same level">
    <Toggle label="auto gain" bind:checked={filters.autoGain} onchange={saveSettings} />
  </Row>
  <Row label="noise gate" hint="silent until something is louder than this">
    {#if filters.gate}
      <div class="slider gate">
        <Slider label="gate level" bind:value={filters.gateLevel} min={-80} max={-10} step={1} reset={-45} text="{filters.gateLevel} db" onchange={saveSettings} />
        <div class="heard" aria-hidden="true"><i class={{ open: heard > (filters.gateLevel + 80) / 70 }} style:transform="scaleX({heard})"></i></div>
      </div>
      <span class="mono">{filters.gateLevel} db</span>
    {/if}
    <Toggle label="noise gate" bind:checked={filters.gate} onchange={saveSettings} />
  </Row>
  <Row label="compressor" hint="loud parts get quieter and quiet parts louder">
    <Select
      label="compressor"
      width="180px"
      bind:value={filters.compressor}
      onchange={saveSettings}
      options={[
        { value: 'off', label: 'off' },
        { value: 'light', label: 'light' },
        { value: 'medium', label: 'medium' },
        { value: 'strong', label: 'strong' },
      ]}
    />
  </Row>
  <Row label="low cut" hint="removes rumble, desk bumps and mains hum">
    <Toggle label="low cut" bind:checked={filters.lowCut} onchange={saveSettings} />
  </Row>
  <Row label="channels" hint="for microphones that are only heard on one side">
    <Select
      label="channels"
      width="180px"
      bind:value={filters.channels}
      onchange={saveSettings}
      options={[
        { value: 'stereo', label: 'stereo' },
        { value: 'mono', label: 'mono' },
        { value: 'left', label: 'left on both sides' },
        { value: 'right', label: 'right on both sides' },
      ]}
    />
  </Row>
  <Row label="delay" hint="moves this source if it is out of sync">
    <div class="slider"><Slider label="delay" bind:value={filters.offset} min={-100} max={1000} step={5} reset={0} text="{filters.offset} ms" onchange={saveSettings} /></div>
    <span class="mono">{signed(filters.offset)} ms</span>
  </Row>
  <div class="foot">
    <button
      class="button"
      disabled={stage === 'ready' || stage === 'recording'}
      {@attach tooltip('records five seconds with these filters and plays them back')}
      onclick={stage === 'playing' ? stop : listen}
    >
      {{ idle: 'test it', ready: 'get ready', recording: 'recording', playing: 'stop' }[stage]}
    </button>
    {#if activeFilters(source)}
      <button
        class="link"
        onclick={() => {
          source.filters = noFilters()
          saveSettings()
        }}>reset filters</button
      >
    {/if}
  </div>
</div>

<style>
  .filters {
    margin: 4px 0 10px 28px;
    border: 1px solid var(--line);
    border-radius: var(--round);
    animation: fade 0.4s var(--ease);
  }

  .slider {
    display: flex;
    width: 180px;
  }

  .gate {
    position: relative;
  }

  .heard {
    position: absolute;
    inset: auto 6px 1px;
    height: 2px;
  }

  .heard i {
    display: block;
    height: 100%;
    background: var(--line-strong);
    border-radius: 1px;
    transform-origin: left;
  }

  .heard .open {
    background: var(--accent);
  }

  span {
    width: 58px;
    text-align: right;
    color: var(--dim);
  }

  .foot {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 12px 16px;
    border-top: 1px solid var(--line);
  }
</style>
