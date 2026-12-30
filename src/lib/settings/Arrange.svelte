<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'
  import { onDestroy, tick, untrack } from 'svelte'
  import { api, fileUrl, type ElementKind, type ElementShape, type Font, type Named, type Overlay, type StreamElement } from '../api'
  import Drawing from '../editor/Drawing.svelte'
  import Handles from '../editor/Handles.svelte'
  import { create, fontOptions, ownFonts, render, restyle, textStyles } from '../editor/overlays'
  import { app, attempt, notify, saveSettings } from '../state.svelte'
  import Color from '../ui/Color.svelte'
  import Icon, { type IconName } from '../ui/Icon.svelte'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'

  let { tall, onclose }: { tall: boolean; onclose: () => void } = $props()

  interface Item {
    element: StreamElement
    overlay: Overlay
    drawn: string
  }

  const kinds: { kind: ElementKind; icon: IconName }[] = [
    { kind: 'webcam', icon: 'webcam' },
    { kind: 'chat', icon: 'chat' },
    { kind: 'text', icon: 'text' },
    { kind: 'image', icon: 'image' },
  ]
  const sample = ['first time here, hi', 'that was so close', 'gg', 'what sensitivity do you play on?', 'clip that']
  const whole = { x: 0, y: 0, w: 1, h: 1 }

  const scenes = $derived(app.settings!.streaming.scenes)
  let shape = $state<'wide' | 'tall'>(untrack(() => (tall ? 'tall' : 'wide')))
  let items = $state<Item[]>([])
  let selected = $state<number | null>(null)
  let cameras = $state<Named[]>([])
  let pictures = $state<Record<string, ImageBitmap | string>>({})
  let installed = $state.raw<Font[]>([])
  let room = $state({ width: 0, height: 0 })
  let input = $state<HTMLTextAreaElement>()
  let timer = 0

  const aspect = $derived(shape === 'tall' ? 9 / 16 : 16 / 9)
  const width = $derived(Math.min(room.width, room.height * aspect))
  const height = $derived(width / aspect)
  const item = $derived(selected === null ? null : items[selected])
  const element = $derived(item?.element)
  const overlay = $derived(item?.overlay)
  const backdrop = $derived(app.items[0]?.thumb)
  const fonts = $derived(fontOptions(installed))

  api.fonts().then((found) => (installed = found))
  api.cameras().then((found) => (cameras = found))

  const blank = (kind: ElementKind, { x, y, w, h }: StreamElement) => ({ kind, x: x + w / 2, y: y + h / 2, w, h, angle: 0, opacity: 1, start: 0, end: 1 }) as Overlay

  function load() {
    selected = null
    items = scenes[shape].map((element) => {
      const overlay = ($state.snapshot(element.design) as Overlay | null) ?? blank(element.kind, element)
      return { element: $state.snapshot(element) as StreamElement, overlay, drawn: JSON.stringify(overlay) }
    })
  }
  load()

  async function switchTo(next: 'wide' | 'tall') {
    await commit()
    shape = next
    load()
  }

  // same shape as the editor of a video, so its handles work here as well
  const edits = {
    get overlays() {
      return items.map((i) => i.overlay)
    },
    mark: () => later(),
    select: (_: 'overlay', index: number) => (selected = index),
    isSelected: (_: 'overlay', index: number) => selected === index,
  }

  function later() {
    clearTimeout(timer)
    timer = window.setTimeout(commit, 400)
  }

  $effect(() => {
    JSON.stringify(items)
    later()
  })

  async function commit() {
    clearTimeout(timer)
    const [target, frame] = [shape, shape === 'tall' ? [1440, 2560] : [2560, 1440]]
    const working = items
    for (const item of working) {
      const { element, overlay } = item
      const design = JSON.stringify(overlay)
      if (element.kind === 'webcam' || element.kind === 'chat') {
        Object.assign(element, { x: overlay.x - overlay.w / 2, y: overlay.y - overlay.h / 2, w: overlay.w, h: overlay.h })
        continue
      }
      if (item.drawn === design && element.picture) continue
      try {
        // the opacity stays out of the picture, so changing it does not need a new one
        const drawing = await render({ ...$state.snapshot(overlay), opacity: 1, fade: 0 }, frame[0], frame[1])
        if (!drawing?.image) continue
        element.picture = await api.saveElement(drawing.image)
        Object.assign(element, { x: drawing.x / frame[0], y: drawing.y / frame[1], w: drawing.w / frame[0], h: drawing.h / frame[1] })
        element.design = JSON.parse(design)
        item.drawn = design
      } catch (e) {
        notify(String(e))
      }
    }
    if (working !== items) return
    const next = $state.snapshot(working).map((i) => i.element as StreamElement)
    if (JSON.stringify(next) === JSON.stringify(scenes[target])) return
    scenes[target] = next
    saveSettings()
  }
  onDestroy(commit)

  async function add(kind: ElementKind) {
    const element: StreamElement = { id: crypto.randomUUID(), kind, x: 0, y: 0, w: 0, h: 0, hidden: false, opacity: 1, picture: '', camera: '', mirror: kind === 'webcam', shape: 'rounded', textSize: 0.026, design: null }
    let overlay: Overlay
    if (kind === 'webcam') {
      element.camera = cameras[0]?.id ?? ''
      const h = shape === 'tall' ? 0.22 : 0.3
      Object.assign(element, { w: (h * 16) / 9 / aspect, h, x: 0.02, y: shape === 'tall' ? 0.06 : 0.66 })
      overlay = blank(kind, element)
    } else if (kind === 'chat') {
      element.shape = 'square'
      Object.assign(element, shape === 'tall' ? { w: 0.8, h: 0.25, x: 0.05, y: 0.62, textSize: 0.017 } : { w: 0.24, h: 0.5, x: 0.74, y: 0.42 })
      overlay = blank(kind, element)
    } else {
      element.shape = 'square'
      let path = ''
      if (kind === 'image') {
        const chosen = await open({ filters: [{ name: 'pictures', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'] }] })
        if (!chosen || !(await attempt(api.importElement(chosen).then((copy) => (path = copy))))) return
      }
      try {
        overlay = await create(kind, 0, 1, whole, aspect, path)
      } catch (e) {
        return notify(String(e))
      }
    }
    items.push({ element, overlay, drawn: '' })
    selected = items.length - 1
    if (kind === 'text') {
      await tick()
      input?.select()
    }
  }

  function remove() {
    if (selected === null) return
    items.splice(selected, 1)
    selected = null
  }

  function raise() {
    if (selected === null) return
    items.push(...items.splice(selected, 1))
    selected = items.length - 1
  }

  const change = (values: Partial<Overlay>) => item && restyle(item.overlay, values, aspect)

  function setFont(name: string) {
    const font = [...ownFonts, ...installed].find((f) => f.name === name)
    if (font) change({ font })
  }

  async function lookThrough(id: string) {
    if (!id || pictures[id]) return
    pictures[id] = 'opening the webcam'
    try {
      const bytes = await api.cameraPicture(id)
      const [w, h] = new Uint32Array(bytes, 0, 2)
      pictures[id] = await createImageBitmap(new ImageData(new Uint8ClampedArray(bytes, 8), w, h))
    } catch (e) {
      pictures[id] = String(e)
    }
  }

  $effect(() => {
    for (const { element } of items) if (element.kind === 'webcam') lookThrough(element.camera)
  })

  const paint = (picture: ImageBitmap) => (canvas: HTMLCanvasElement) => {
    canvas.width = picture.width
    canvas.height = picture.height
    canvas.getContext('2d')!.drawImage(picture, 0, 0)
  }

  const visible = (element: StreamElement) => (element.hidden ? 0.15 : element.opacity)

  const corner = ({ shape }: StreamElement, o: Overlay) => `${({ square: 0, rounded: 0.08, round: 0.5 }[shape] ?? 0) * Math.min(o.w * width, o.h * height)}px`

  function key(e: KeyboardEvent) {
    const typing = (e.target as HTMLElement).matches('input, textarea')
    if (e.key === 'Escape') selected === null ? onclose() : (selected = null)
    else if (e.key === 'Delete' && !typing) remove()
  }
</script>

<svelte:window onkeydown={key} />

<section aria-label="on the stream">
  <header>
    <div class="shapes" role="group" aria-label="shape">
      {#each ['wide', 'tall'] as const as name}
        <button class={['side-item', { on: shape === name }]} aria-pressed={shape === name} onclick={() => switchTo(name)}>{name}</button>
      {/each}
    </div>
    <p>drag things to move them, pull the dots to resize. changes show up on a running stream right away.</p>
    <button class="button solid" onclick={onclose}>done</button>
  </header>

  <div class="room" bind:clientWidth={room.width} bind:clientHeight={room.height} onpointerdown={(e) => e.target === e.currentTarget && (selected = null)}>
    <div class="frame" style:width="{width}px" style:height="{height}px">
      {#if backdrop}<img src={fileUrl(backdrop)} alt="" />{/if}
      <button class="clear" tabindex="-1" aria-label="select nothing" onclick={() => (selected = null)}></button>
      {#each items as { element, overlay } (element.id)}
        {#if element.kind === 'webcam'}
          <div class="place webcam" style:left="{(overlay.x - overlay.w / 2) * 100}%" style:top="{(overlay.y - overlay.h / 2) * 100}%" style:width="{overlay.w * 100}%" style:height="{overlay.h * 100}%" style:opacity={visible(element)} style:border-radius={corner(element, overlay)}>
            {#if pictures[element.camera] instanceof ImageBitmap}
              <canvas class={{ mirror: element.mirror }} {@attach paint(pictures[element.camera] as ImageBitmap)}></canvas>
            {:else}
              <small>{pictures[element.camera] ?? 'choose a webcam'}</small>
            {/if}
          </div>
        {:else if element.kind === 'chat'}
          <div class="place chat" style:left="{(overlay.x - overlay.w / 2) * 100}%" style:top="{(overlay.y - overlay.h / 2) * 100}%" style:width="{overlay.w * 100}%" style:height="{overlay.h * 100}%" style:opacity={visible(element)} style:font-size="{element.textSize * height}px">
            {#each sample as text, i}<span><b style:color={['#90bce0', '#e0a890', '#a5d6a7', '#ce9fe0', '#e0d590'][i]}>viewer {i + 1}</b>&ensp;{text}</span>{/each}
          </div>
        {:else}
          <Drawing overlay={{ ...overlay, opacity: visible(element) }} time={0} steady {width} {height} />
        {/if}
      {/each}
      <Handles {edits} time={0} view={whole} onedit={() => input?.select()} />
    </div>
  </div>

  <div class="options" role="toolbar" aria-label="elements">
    {#if element && overlay}
      {#if element.kind === 'text'}
        <textarea class="field" rows="1" aria-label="text" spellcheck="false" bind:this={input} value={overlay.text} oninput={(e) => change({ text: e.currentTarget.value })}></textarea>
        <Select plain label="font" value={overlay.font.name} options={fonts} onchange={setFont} />
        <Select plain label="text style" value={overlay.style} options={textStyles} onchange={(style) => change({ style })} />
        <Color label="color" value={overlay.color} onpick={(color) => (overlay.color = color)} />
      {:else if element.kind === 'webcam'}
        <Select plain label="webcam" bind:value={element.camera} options={cameras.map((c) => ({ value: c.id, label: c.name }))} />
        <Select
          plain
          label="corners"
          bind:value={element.shape}
          options={[
            { value: 'square' as ElementShape, label: 'square' },
            { value: 'rounded', label: 'rounded' },
            { value: 'round', label: 'round' },
          ]}
        />
        <label>mirror <Toggle label="mirror" bind:checked={element.mirror} /></label>
      {:else if element.kind === 'chat'}
        <label class="slider">text <Slider label="text size" min={0.012} max={0.06} step={0.001} reset={0.026} bind:value={element.textSize} /></label>
      {/if}
      <label class="slider">opacity <Slider label="opacity" min={0.05} reset={1} bind:value={element.opacity} /></label>
      <button class={['icon-button', { on: !element.hidden }]} aria-pressed={!element.hidden} {@attach tooltip('show on the stream')} onclick={() => (element.hidden = !element.hidden)}><Icon name="eye" /></button>
      <button class="icon-button" {@attach tooltip('bring to front')} disabled={selected === items.length - 1} onclick={raise}><Icon name="front" /></button>
      <button class="icon-button" {@attach tooltip('delete|del')} onclick={remove}><Icon name="trash" /></button>
    {:else}
      {#each kinds as { kind, icon }}
        <button class="link add" disabled={items.length >= 20} {@attach tooltip(`add ${kind}`)} onclick={() => add(kind)}><Icon name={icon} size={14} />{kind}</button>
      {/each}
    {/if}
  </div>
</section>

<style>
  section {
    position: fixed;
    inset: 56px 0 0;
    z-index: 40;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    animation: fade 0.3s var(--ease);
  }

  header {
    display: flex;
    align-items: center;
    gap: 24px;
    height: 46px;
    padding: 0 24px;
    flex: none;
  }

  header p {
    flex: 1;
    color: var(--dim);
    font-size: 12.5px;
  }

  .shapes {
    display: flex;
    gap: 4px;
  }

  .room {
    display: grid;
    place-items: center;
    flex: 1;
    min-height: 0;
    margin: 12px 24px;
  }

  .frame {
    position: relative;
    background: var(--raised);
    outline: 1px solid var(--line-strong);
  }

  .frame > img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
    opacity: 0.55;
  }

  .clear {
    position: absolute;
    inset: 0;
    border-radius: 0;
  }

  .place {
    position: absolute;
    overflow: hidden;
    pointer-events: none;
  }

  .webcam {
    display: grid;
    place-items: center;
    background: var(--hover);
  }

  .webcam canvas {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .webcam small {
    padding: 8px;
    color: var(--mid);
    text-align: center;
  }

  .mirror {
    transform: scaleX(-1);
  }

  .chat {
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: 0.35em;
    line-height: 1.25;
    font-weight: 500;
    text-shadow: 0.06em 0.06em 0 rgb(0 0 0 / 0.75);
  }

  .chat b {
    font-weight: 700;
  }

  .options {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 4px;
    height: 54px;
    padding: 0 24px 10px;
    flex: none;
  }

  textarea {
    width: 220px;
    min-width: 90px;
    margin-right: 6px;
    padding: 5px 10px;
    font: inherit;
    color: inherit;
    line-height: 20px;
    border: 0;
    border-radius: var(--round);
    outline: 0;
    resize: none;
    scrollbar-width: none;
    text-transform: none;
  }

  label {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 6px;
    font: 12px var(--mono);
    color: var(--dim);
  }

  .slider {
    width: 126px;
  }

  .add {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 10px;
  }

  .add:hover {
    background: var(--raised);
  }
</style>
