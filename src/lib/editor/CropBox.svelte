<script lang="ts">
  import type { Crop } from '../api'

  let { crop = $bindable(), ratio, onstart }: { crop: Crop; ratio: number | null; onstart: () => void } = $props()

  const minSize = 0.08
  const handles = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']
  let box: HTMLElement
  let from: { x: number; y: number; crop: Crop; handle: string } | null = null

  const clamp = (v: number, min: number, max: number) => Math.max(min, Math.min(max, v))

  function down(e: PointerEvent) {
    if (e.button !== 0) return
    onstart()
    box.setPointerCapture(e.pointerId)
    from = { x: e.clientX, y: e.clientY, crop: { ...crop }, handle: (e.target as HTMLElement).dataset.handle ?? 'move' }
  }

  function move(e: PointerEvent) {
    if (!from) return
    const area = box.parentElement!.getBoundingClientRect()
    resize(from.handle, from.crop, (e.clientX - from.x) / area.width, (e.clientY - from.y) / area.height)
  }

  function resize(handle: string, c: Crop, dx: number, dy: number) {
    if (handle === 'move') {
      crop = { ...c, x: clamp(c.x + dx, 0, 1 - c.w), y: clamp(c.y + dy, 0, 1 - c.h) }
      return
    }
    let [left, top, right, bottom] = [c.x, c.y, c.x + c.w, c.y + c.h]
    if (handle.includes('w')) left = clamp(left + dx, 0, right - minSize)
    if (handle.includes('e')) right = clamp(right + dx, left + minSize, 1)
    if (handle.includes('n')) top = clamp(top + dy, 0, bottom - minSize)
    if (handle.includes('s')) bottom = clamp(bottom + dy, top + minSize, 1)
    if (ratio) {
      const west = handle.includes('w')
      const north = handle.includes('n')
      const roomX = west ? right : 1 - left
      const roomY = north ? bottom : 1 - top
      const wanted = handle === 'n' || handle === 's' ? (bottom - top) * ratio : right - left
      const w = clamp(wanted, minSize, Math.min(roomX, roomY * ratio))
      if (west) left = right - w
      else right = left + w
      if (north) top = bottom - w / ratio
      else bottom = top + w / ratio
    }
    crop = { x: left, y: top, w: right - left, h: bottom - top }
  }

  function key(e: KeyboardEvent) {
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]
    if (!by) return
    e.preventDefault()
    e.stopPropagation()
    onstart()
    resize(e.shiftKey ? 'se' : 'move', { ...crop }, by[0] * 0.005, by[1] * 0.005)
  }
</script>

<div
  class="crop"
  role="group"
  aria-label="crop area, arrows move it, shift and arrows resize it"
  tabindex="0"
  bind:this={box}
  style:left="{crop.x * 100}%"
  style:top="{crop.y * 100}%"
  style:width="{crop.w * 100}%"
  style:height="{crop.h * 100}%"
  onpointerdown={down}
  onpointermove={move}
  onpointerup={() => (from = null)}
  onpointercancel={() => (from = null)}
  onkeydown={key}
>
  <i class="thirds"></i>
  {#each handles as handle}<i class="handle {handle}" data-handle={handle}></i>{/each}
</div>

<style>
  .crop {
    position: absolute;
    outline: 1px solid var(--accent);
    outline-offset: 0;
    box-shadow: 0 0 0 9999px rgb(0 0 0 / 0.66);
    cursor: move;
    touch-action: none;
  }

  .thirds {
    position: absolute;
    inset: 0;
    pointer-events: none;
    background:
      linear-gradient(90deg, transparent calc(33.33% - 0.5px), rgb(255 255 255 / 0.28) 0 calc(33.33% + 0.5px), transparent 0 calc(66.66% - 0.5px), rgb(255 255 255 / 0.28) 0 calc(66.66% + 0.5px), transparent 0),
      linear-gradient(transparent calc(33.33% - 0.5px), rgb(255 255 255 / 0.28) 0 calc(33.33% + 0.5px), transparent 0 calc(66.66% - 0.5px), rgb(255 255 255 / 0.28) 0 calc(66.66% + 0.5px), transparent 0);
  }

  .handle {
    position: absolute;
    width: 20px;
    height: 20px;
    margin: -10px;
  }

  .handle::after {
    content: '';
    position: absolute;
    inset: 5px;
    background: var(--text);
    border-radius: 50%;
  }

  .n,
  .s {
    left: 50%;
    cursor: ns-resize;
  }

  .e,
  .w {
    top: 50%;
    cursor: ew-resize;
  }

  .n,
  .nw,
  .ne {
    top: 0;
  }

  .s,
  .sw,
  .se {
    top: 100%;
  }

  .w,
  .nw,
  .sw {
    left: 0;
  }

  .e,
  .ne,
  .se {
    left: 100%;
  }

  .nw,
  .se {
    cursor: nwse-resize;
  }

  .ne,
  .sw {
    cursor: nesw-resize;
  }
</style>
