<script lang="ts">
  import { api, type Capture, type Display } from '../api'
  import { saveSettings } from '../state.svelte'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import Row from './Row.svelte'

  let { capture = $bindable(), live = false }: { capture: Capture; live?: boolean } = $props()
  let displays = $state<Display[]>([])

  api.displays().then((d) => (displays = d))

  const displayOptions = $derived([
    { value: '', label: 'main display' },
    ...displays.map((d) => ({ value: d.id, label: d.name, hint: `${d.width}x${d.height}` })),
    ...(capture.display && displays.length && !displays.some((d) => d.id === capture.display) ? [{ value: capture.display, label: 'display not connected' }] : []),
  ])
  const sizes = $derived((live ? [1440, 1080, 936, 720, 480] : [2160, 1440, 1080, 720, 480]).map((h) => ({ value: h, label: `${h}p` })))
  const perHour = $derived(((capture.bitrate * 3600) / 8 / 1000).toFixed(1))
</script>

<h2>capture</h2>
<div class="panel">
  <Row label="area" hint={capture.area === 'display' ? 'everything on one display' : live ? 'only the game window, and a black picture while no game is open' : 'only the game window, other windows stay out'}>
    <Select
      label="area"
      width="180px"
      bind:value={capture.area}
      onchange={saveSettings}
      options={[
        { value: 'game', label: 'game' },
        { value: 'display', label: 'full screen' },
      ]}
    />
  </Row>
  {#if !live || capture.area === 'display'}
    <Row label="display" hint={capture.area === 'game' ? 'used when no game is open' : undefined}>
      <Select label="display" width="180px" bind:value={capture.display} onchange={saveSettings} options={displayOptions} />
    </Row>
  {/if}
  <Row label="resolution">
    <Select
      label="resolution"
      width="180px"
      bind:value={capture.height}
      onchange={saveSettings}
      options={live ? sizes : [{ value: 0, label: 'same as source' }, ...sizes]}
    />
  </Row>
  <Row label="frame rate">
    <Select label="frame rate" width="180px" bind:value={capture.fps} onchange={saveSettings} options={(live ? [30, 60] : [30, 60, 90, 120, 144]).map((f) => ({ value: f, label: `${f} fps` }))} />
  </Row>
  <Row label="quality" hint={live ? `needs a steady upload of ${capture.bitrate + 1} mbps for each platform. most take up to 6, youtube takes more` : `up to ${perHour} gb per hour`}>
    <div class="slider"><Slider label="quality" bind:value={capture.bitrate} min={live ? 2 : 5} max={live ? 30 : 120} step={1} reset={live ? 6 : 30} text="{capture.bitrate} mbps" onchange={saveSettings} /></div>
    <span class="mono value">{capture.bitrate} mbps</span>
  </Row>
  {#if !live}
    <Row label="codec" hint={capture.codec === 'h264' ? 'plays everywhere' : 'smaller files, some apps cannot play them'}>
      <Select
        label="codec"
        width="180px"
        bind:value={capture.codec}
        onchange={saveSettings}
        options={[
          { value: 'h264', label: 'h.264' },
          { value: 'hevc', label: 'h.265' },
          { value: 'av1', label: 'av1' },
        ]}
      />
    </Row>
  {/if}
  <Row label="encode on" hint={capture.useGpu ? undefined : live ? 'slower' : 'slower, and always h.264'}>
    <Select
      label="encode on"
      width="180px"
      bind:value={() => (capture.useGpu ? 'gpu' : 'cpu'), (v) => (capture.useGpu = v === 'gpu')}
      onchange={saveSettings}
      options={[
        { value: 'gpu', label: 'graphics card' },
        { value: 'cpu', label: 'processor' },
      ]}
    />
  </Row>
  <Row label="show cursor"><Toggle label="show cursor" bind:checked={capture.cursor} onchange={saveSettings} /></Row>
</div>

<style>
  .slider {
    display: flex;
    width: 180px;
  }

  .value {
    width: 62px;
    text-align: right;
    color: var(--dim);
  }
</style>
