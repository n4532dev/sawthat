<script lang="ts">
  import type { Overlay } from '../api'
  import { blurSize, draw, prepare, visibility } from './overlays'

  let { overlay, time, steady, width, height }: { overlay: Overlay; time: number; steady: boolean; width: number; height: number } = $props()

  let canvas = $state<HTMLCanvasElement>()
  const opacity = $derived((steady ? 1 : visibility(overlay, time)) * overlay.opacity)

  $effect(() => {
    if (!canvas) return
    const target = canvas
    const o = $state.snapshot(overlay)
    const [frameWidth, frameHeight] = [width * devicePixelRatio, height * devicePixelRatio]
    let stale = false
    prepare(o)
      .catch(() => null)
      .then((image) => {
        if (stale) return
        target.width = Math.max(1, Math.round(o.w * frameWidth))
        target.height = Math.max(1, Math.round(o.h * frameHeight))
        const g = target.getContext('2d')!
        g.translate(target.width / 2, target.height / 2)
        draw(g, o, frameWidth, frameHeight, image)
      })
    return () => (stale = true)
  })
</script>

<div
  class="drawing"
  style:left="{(overlay.x - overlay.w / 2) * 100}%"
  style:top="{(overlay.y - overlay.h / 2) * 100}%"
  style:width="{overlay.w * 100}%"
  style:height="{overlay.h * 100}%"
  style:rotate="{overlay.angle}rad"
  style:opacity={overlay.kind === 'blur' ? 1 : opacity}
  style:backdrop-filter={overlay.kind === 'blur' ? `blur(${blurSize(overlay, height)}px)` : null}
>
  {#if overlay.kind !== 'blur'}<canvas bind:this={canvas}></canvas>{/if}
</div>

<style>
  .drawing {
    position: absolute;
    pointer-events: none;
  }

  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>
