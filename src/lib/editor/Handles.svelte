<script lang="ts">
  import type { Crop, Overlay } from '../api'
  import type { Edits } from './edits.svelte'
  import { isShown } from './overlays'

  interface Props {
    edits: Pick<Edits, 'overlays' | 'mark' | 'select' | 'isSelected'>
    time: number
    view: Crop
    onedit: () => void
  }
  let { edits, time, view, onedit }: Props = $props()

  const smallest = 0.015
  const corners = [
    [-1, -1],
    [1, -1],
    [1, 1],
    [-1, 1],
  ]
  const sides = [
    [0, -1],
    [1, 0],
    [0, 1],
    [-1, 0],
  ]

  let area: HTMLElement
  let guides = $state({ x: false, y: false })
  let from: { x: number; y: number; overlay: Overlay; side: number[] | 'move' | 'rotate' } | null = null

  const keepsShape = (o: Overlay) => o.kind === 'text' || o.kind === 'image'
  const rotates = (o: Overlay) => !['blur', 'webcam', 'chat'].includes(o.kind)
  const shown = $derived(edits.overlays.map((o, i) => ({ o, i, selected: edits.isSelected('overlay', i) })).filter(({ o }) => isShown(o, time)))

  function down(e: PointerEvent, i: number) {
    if (e.button !== 0) return
    const { side } = (e.target as HTMLElement).dataset
    edits.mark()
    edits.select('overlay', i)
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    from = { x: e.clientX, y: e.clientY, overlay: $state.snapshot(edits.overlays[i]), side: side === 'rotate' ? 'rotate' : side ? side.split(',').map(Number) : 'move' }
  }

  function move(e: PointerEvent, i: number) {
    if (!from) return
    const box = area.getBoundingClientRect()
    const [dx, dy] = [e.clientX - from.x, e.clientY - from.y]
    if (from.side === 'move') return place(i, from.overlay.x + dx / box.width, from.overlay.y + dy / box.height, box)
    if (from.side === 'rotate') {
      const angle = Math.atan2(e.clientY - box.top - from.overlay.y * box.height, e.clientX - box.left - from.overlay.x * box.width) + Math.PI / 2
      const step = Math.round(angle / (Math.PI / 4)) * (Math.PI / 4)
      edits.overlays[i].angle = Math.abs(angle - step) < 0.06 ? step : angle
      return
    }
    resize(edits.overlays[i], from.overlay, from.side, dx, dy, box.width, box.height)
  }

  function place(i: number, x: number, y: number, box?: DOMRect) {
    const o = edits.overlays[i]
    const [middleX, middleY] = [view.x + view.w / 2, view.y + view.h / 2]
    guides = { x: !!box && Math.abs(x - middleX) * box.width < 6, y: !!box && Math.abs(y - middleY) * box.height < 6 }
    o.x = Math.max(0, Math.min(1, guides.x ? middleX : x))
    o.y = Math.max(0, Math.min(1, guides.y ? middleY : y))
  }

  function resize(o: Overlay, was: Overlay, [sx, sy]: number[], dx: number, dy: number, width: number, height: number) {
    const [cos, sin] = [Math.cos(was.angle), Math.sin(was.angle)]
    const [localX, localY] = [dx * cos + dy * sin, dy * cos - dx * sin]
    const [w, h] = [was.w * width, was.h * height]
    const least = smallest * height
    let [nextW, nextH] = [Math.max(least, w + sx * localX), Math.max(least, h + sy * localY)]
    if (keepsShape(was)) {
      const scale = Math.max(least / Math.min(w, h), 1 + (sx * localX * w + sy * localY * h) / (w * w + h * h))
      ;[nextW, nextH] = [w * scale, h * scale]
    }
    const [shiftX, shiftY] = [(sx * (nextW - w)) / 2, (sy * (nextH - h)) / 2]
    o.w = nextW / width
    o.h = nextH / height
    o.x = was.x + (shiftX * cos - shiftY * sin) / width
    o.y = was.y + (shiftX * sin + shiftY * cos) / height
  }

  function up() {
    from = null
    guides = { x: false, y: false }
  }

  function key(e: KeyboardEvent, i: number) {
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]
    if (!by) return
    e.preventDefault()
    e.stopPropagation()
    edits.mark()
    const o = edits.overlays[i]
    const { width, height } = area.getBoundingClientRect()
    if (e.shiftKey) resize(o, $state.snapshot(o), [1, 1], by[0] * 4, by[1] * 4, width, height)
    else place(i, o.x + by[0] * 0.005, o.y + by[1] * 0.005)
  }
</script>

<div class="handles" bind:this={area}>
  {#each shown as { o, i, selected } (i)}
    <div
      class={['hit', { selected }]}
      role="group"
      aria-label="{o.kind}, arrows move it, shift and arrows resize it"
      tabindex="0"
      style:left="{(o.x - o.w / 2) * 100}%"
      style:top="{(o.y - o.h / 2) * 100}%"
      style:width="{o.w * 100}%"
      style:height="{o.h * 100}%"
      style:rotate="{o.angle}rad"
      onfocus={() => edits.select('overlay', i)}
      onpointerdown={(e) => down(e, i)}
      onpointermove={(e) => move(e, i)}
      onpointerup={up}
      onpointercancel={up}
      onkeydown={(e) => key(e, i)}
      ondblclick={onedit}
    >
      {#if selected}
        {#each keepsShape(o) ? corners : [...sides, ...corners] as [sx, sy]}
          <i data-side="{sx},{sy}" style:left="{(sx + 1) * 50}%" style:top="{(sy + 1) * 50}%" style:cursor={sx && sy ? (sx === sy ? 'nwse-resize' : 'nesw-resize') : sx ? 'ew-resize' : 'ns-resize'}></i>
        {/each}
        {#if rotates(o)}<i class="rotate" data-side="rotate"></i>{/if}
      {/if}
    </div>
  {/each}
  {#if guides.x}<b class="vertical" style:left="{(view.x + view.w / 2) * 100}%"></b>{/if}
  {#if guides.y}<b class="horizontal" style:top="{(view.y + view.h / 2) * 100}%"></b>{/if}
</div>

<style>
  .handles {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }

  .hit {
    position: absolute;
    cursor: move;
    pointer-events: auto;
    touch-action: none;
    outline: 1px solid transparent;
    outline-offset: 0;
    transition: outline-color 0.2s var(--ease);
  }

  .hit:hover {
    outline-color: var(--mid);
  }

  .selected,
  .selected:hover {
    z-index: 1;
    outline-color: var(--accent);
  }

  .hit i {
    position: absolute;
    width: 20px;
    height: 20px;
    margin: -10px;
  }

  .hit i::after {
    content: '';
    position: absolute;
    inset: 5px;
    background: var(--text);
    border-radius: 50%;
  }

  .hit .rotate {
    left: 50%;
    top: -20px;
    cursor: grab;
  }

  .hit .rotate::after {
    background: var(--accent);
  }

  b {
    position: absolute;
    background: var(--accent);
  }

  .vertical {
    top: 0;
    bottom: 0;
    width: 1px;
  }

  .horizontal {
    left: 0;
    right: 0;
    height: 1px;
  }
</style>
