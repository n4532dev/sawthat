<script lang="ts">
  import { fileUrl, stripFrames, type EditorTrack, type Item } from '../api'
  import { clock, precise } from '../format'
  import Icon from '../ui/Icon.svelte'
  import Slider from '../ui/Slider.svelte'
  import { tooltip } from '../ui/tooltip'
  import type { Edits } from './edits.svelte'

  interface Props {
    item: Item
    tracks: EditorTrack[]
    edits: Edits
    time: number
    span: number
    onseek: (time: number) => void
  }
  let { item, tracks, edits, time, span = $bindable(), onseek }: Props = $props()

  const rulerHeight = 22
  const videoHeight = 46
  const audioHeight = 38
  const cornerRadius = 6
  const peaksPerSecond = 48000 / 1024

  let area: HTMLElement
  let canvas: HTMLCanvasElement
  let width = $state(0)
  let start = $state(0)
  let peaks = $state.raw<Uint8Array[]>([])
  let strip = $state.raw<HTMLImageElement | null>(null)
  let drag: { kind: 'seek' } | { kind: 'trim'; index: number; side: 0 | 1 } | null = null
  let muted: number[] = []

  const height = $derived(rulerHeight + videoHeight + 6 + tracks.length * audioHeight)
  const x = (t: number) => ((t - start) / span) * width
  const clampStart = (s: number) => Math.max(0, Math.min(item.duration - span, s))

  $effect(() => {
    const image = new Image()
    image.onload = () => (strip = image)
    image.src = fileUrl(item.strip)
  })

  $effect(() => {
    Promise.all(tracks.map((t) => fetch(fileUrl(t.peaks)).then((r) => r.arrayBuffer()))).then((all) => (peaks = all.map((b) => new Uint8Array(b))))
  })

  let lastSpan = 0
  $effect.pre(() => {
    if (span !== lastSpan) {
      const at = lastSpan ? Math.min(1, Math.max(0, (time - start) / lastSpan)) : 0
      start = clampStart(time - at * span)
      lastSpan = span
    }
  })
  $effect(() => {
    if (!drag && (time < start || time > start + span)) start = clampStart(time - span * 0.1)
  })

  $effect(() => {
    if (!width) return
    const ratio = devicePixelRatio
    canvas.width = width * ratio
    canvas.height = height * ratio
    const g = canvas.getContext('2d')!
    g.scale(ratio, ratio)
    drawRuler(g)
    drawLanes(g)
    drawStrip(g)
    tracks.forEach((_, i) => drawWave(g, i))
    fadeGaps(g)
  })

  function segmentShapes() {
    const shapes = new Path2D()
    for (const [a, b] of edits.segments) shapes.roundRect(x(a), rulerHeight, x(b) - x(a), height - rulerHeight, cornerRadius)
    return shapes
  }

  function drawLanes(g: CanvasRenderingContext2D) {
    g.fillStyle = '#111'
    g.fill(segmentShapes())
  }

  function fadeGaps(g: CanvasRenderingContext2D) {
    const outside = new Path2D()
    outside.rect(0, rulerHeight, width, height - rulerHeight)
    outside.addPath(segmentShapes())
    g.globalCompositeOperation = 'destination-out'
    g.fillStyle = 'rgb(0 0 0 / 0.84)'
    g.fill(outside, 'evenodd')
  }

  function drawRuler(g: CanvasRenderingContext2D) {
    const steps = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600]
    const step = steps.find((s) => (s / span) * width > 74) ?? 3600
    g.font = "11px 'Geist Mono Variable'"
    g.textBaseline = 'middle'
    for (let n = Math.floor(start / step); n * step <= start + span; n++) {
      const at = Math.round(x(n * step)) + 0.5
      g.fillStyle = '#333'
      g.fillRect(at, rulerHeight - 8, 1, 5)
      g.fillStyle = '#777'
      g.fillText(step < 1 ? precise(n * step, false).slice(0, -1) : clock(n * step), at + 5, rulerHeight / 2)
    }
  }

  function drawStrip(g: CanvasRenderingContext2D) {
    if (!strip) return
    const w = strip.width / stripFrames
    const tile = (videoHeight * w) / strip.height
    for (let left = 0; left < width; left += tile) {
      const t = start + ((left + tile / 2) / width) * span
      if (t > item.duration + (tile / width) * span) break
      const frame = Math.min(stripFrames - 1, Math.max(0, Math.floor((t / item.duration) * stripFrames)))
      g.drawImage(strip, frame * w, 0, w, strip.height, left, rulerHeight, tile, videoHeight)
    }
  }

  function drawWave(g: CanvasRenderingContext2D, i: number) {
    const data = peaks[i]
    const middle = rulerHeight + videoHeight + 6 + i * audioHeight + audioHeight / 2
    g.fillStyle = '#222'
    g.fillRect(0, middle, width, 1)
    if (!data) return
    const volume = edits.volumes[i] ?? 1
    g.fillStyle = volume ? '#929292' : '#444'
    const per = (span / width) * peaksPerSecond
    for (let px = 0; px < width; px++) {
      const from = Math.floor(start * peaksPerSecond + px * per)
      const to = Math.max(from + 1, Math.floor(from + per))
      let peak = 0
      for (let p = from; p < to && p < data.length; p++) if (data[p] > peak) peak = data[p]
      const h = Math.min(1, Math.sqrt(peak / 255) * (volume || 1)) * (audioHeight / 2 - 3)
      if (h > 0.4) g.fillRect(px, middle - h, 1, h * 2)
    }
  }

  function timeAt(e: PointerEvent) {
    const box = area.getBoundingClientRect()
    return Math.max(0, Math.min(item.duration, start + ((e.clientX - box.left) / width) * span))
  }

  function snap(t: number) {
    const near = (span / width) * 7
    return [time, 0, item.duration].find((s) => Math.abs(s - t) < near) ?? t
  }

  function down(e: PointerEvent) {
    if (e.button !== 0) return
    const handle = (e.target as HTMLElement).dataset
    area.setPointerCapture(e.pointerId)
    if (handle.side) {
      edits.mark()
      edits.selected = Number(handle.index)
      drag = { kind: 'trim', index: Number(handle.index), side: Number(handle.side) as 0 | 1 }
      return
    }
    const t = timeAt(e)
    const inRuler = e.clientY - area.getBoundingClientRect().top < rulerHeight
    const hit = edits.at(t)
    edits.selected = inRuler || hit < 0 ? null : hit
    drag = { kind: 'seek' }
    onseek(t)
  }

  function move(e: PointerEvent) {
    if (!drag) return
    if (drag.kind === 'seek') return onseek(timeAt(e))
    edits.trim(drag.index, drag.side, snap(timeAt(e)))
  }

  function up() {
    if (drag?.kind === 'trim') onseek(Math.max(0, edits.segments[drag.index][drag.side] - (drag.side ? 1 / item.fps : 0)))
    drag = null
  }

  function wheel(e: WheelEvent) {
    e.preventDefault()
    if (e.ctrlKey) {
      const box = area.getBoundingClientRect()
      const at = (e.clientX - box.left) / width
      const anchor = start + at * span
      const next = Math.max(Math.min(1, item.duration), Math.min(item.duration, span * Math.exp(e.deltaY * 0.0016)))
      lastSpan = span = next
      start = clampStart(anchor - at * next)
    } else {
      start = clampStart(start + ((e.deltaX || e.deltaY) / width) * span)
    }
  }

  function scroll(e: PointerEvent) {
    const bar = e.currentTarget as HTMLElement
    if (e.type === 'pointerdown') bar.setPointerCapture(e.pointerId)
    else if (!bar.hasPointerCapture(e.pointerId)) return
    const box = bar.getBoundingClientRect()
    start = clampStart(((e.clientX - box.left) / box.width) * item.duration - span / 2)
  }

  function toggleMute(i: number) {
    edits.mark()
    if (edits.volumes[i]) {
      muted[i] = edits.volumes[i]
      edits.volumes[i] = 0
    } else {
      edits.volumes[i] = muted[i] || 1
    }
  }
</script>

<div class="timeline">
  <div class="heads" style:padding-top="{rulerHeight}px">
    <div style:height="{videoHeight + 6}px"><span>video</span></div>
    {#each tracks as track, i}
      <div class="track" style:height="{audioHeight}px">
        <span>{track.name}</span>
        <button class="icon-button" {@attach tooltip(edits.volumes[i] ? 'mute' : 'unmute')} onclick={() => toggleMute(i)}><Icon name={edits.volumes[i] ? 'volume' : 'muted'} /></button>
        <div class="volume" onpointerdowncapture={() => edits.mark()} onkeydowncapture={() => edits.mark()}>
          <Slider bind:value={edits.volumes[i]} max={2} reset={1} label="{track.name} volume" text="{Math.round(edits.volumes[i] * 100)}%" />
        </div>
        <b class="mono">{Math.round(edits.volumes[i] * 100)}</b>
      </div>
    {/each}
  </div>

  <div class="lanes">
    <div class="area" style:height="{height}px" bind:this={area} bind:clientWidth={width} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up} onwheel={wheel}>
      <canvas bind:this={canvas}></canvas>
      {#each edits.segments as [a, b], i}
        <div class={['segment', { selected: edits.selected === i }]} style:left="{x(a)}px" style:width="{x(b) - x(a)}px" style:top="{rulerHeight}px">
          <i data-index={i} data-side="0"></i>
          <i data-index={i} data-side="1"></i>
        </div>
      {/each}
      <div class="playhead" style:transform="translateX({x(time)}px)"></div>
    </div>
    <div class={['scrollbar', { full: span >= item.duration - 0.01 }]} onpointerdown={scroll} onpointermove={scroll}>
      <i style:left="{(start / item.duration) * 100}%" style:width="{(span / item.duration) * 100}%"></i>
    </div>
  </div>
</div>

<style>
  .timeline {
    display: flex;
    max-height: 290px;
    padding-bottom: 8px;
    overflow: hidden auto;
  }

  .heads {
    width: 232px;
    flex: none;
  }

  .heads > div {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 12px 0 24px;
  }

  .heads span {
    width: 54px;
    font: 12px var(--mono);
    color: var(--mid);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: none;
  }

  .volume {
    display: flex;
    flex: 1;
  }

  .heads b {
    width: 26px;
    text-align: right;
    font-weight: 400;
    color: var(--dim);
  }

  .lanes {
    flex: 1;
    min-width: 0;
    padding: 0 24px 0 0;
  }

  .area {
    position: relative;
    overflow: hidden;
    touch-action: none;
  }

  canvas {
    position: absolute;
    width: 100%;
    height: 100%;
  }

  .segment {
    position: absolute;
    bottom: 0;
    border: 1px solid var(--line-strong);
    border-radius: var(--round);
    overflow: hidden;
  }

  .segment.selected {
    border-color: var(--accent);
  }

  .segment i {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 10px;
    cursor: ew-resize;
  }

  .segment i::after {
    content: '';
    position: absolute;
    inset: 0 auto 0 0;
    width: 4px;
    background: var(--dim);
    transition: background 0.2s var(--ease);
  }

  .segment i:last-child {
    right: 0;
  }

  .segment i:first-child {
    left: 0;
  }

  .segment i:last-child::after {
    inset: 0 0 0 auto;
  }

  .segment i:hover::after {
    background: var(--text);
  }

  .selected i::after {
    background: var(--accent);
  }

  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: 1px;
    background: var(--text);
    pointer-events: none;
  }

  .playhead::before {
    content: '';
    position: absolute;
    top: 0;
    left: -4px;
    width: 9px;
    height: 9px;
    background: var(--text);
    border-radius: 3px 3px 5px 5px;
  }

  .scrollbar {
    position: relative;
    height: 14px;
    touch-action: none;
  }

  .scrollbar i {
    position: absolute;
    top: 6px;
    height: 4px;
    min-width: 12px;
    background: var(--line-strong);
    border-radius: 2px;
  }

  .scrollbar:hover i {
    background: var(--dim);
  }

  .full {
    visibility: hidden;
  }
</style>
