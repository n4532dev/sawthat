<script lang="ts">
  import { api, fileUrl, stripFrames, type Item, type Service } from '../api'
  import { bytes, clock, timeOfDay } from '../format'
  import { app, attempt, upload, uploadTarget } from '../state.svelte'
  import { serviceName } from '../services'
  import Icon from '../ui/Icon.svelte'
  import { tooltip } from '../ui/tooltip'

  interface Props {
    item: Item
    selected: boolean
    selecting: boolean
    renaming: boolean
    onopen: () => void
    onselect: (extend: boolean) => void
    onmenu: (e: MouseEvent) => void
    onrenamed: () => void
  }
  let { item, selected, selecting, renaming, onopen, onselect, onmenu, onrenamed }: Props = $props()

  let scrub = $state<number | null>(null)
  let broken = $state(false)
  const target = $derived(uploadTarget())
  const job = $derived(app.uploads.find((u) => u.item === item.id && u.state !== 'failed'))
  const places = $derived(Object.keys(item.uploads ?? {}).map((s) => serviceName[s as Service]))
  const frame = $derived(scrub === null ? 0 : Math.min(stripFrames - 1, Math.floor(scrub * stripFrames)))

  function hover(e: PointerEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
    scrub = Math.min(0.999, Math.max(0, (e.clientX - box.left) / box.width))
  }

  function click(e: MouseEvent) {
    if (selecting || e.ctrlKey || e.shiftKey) onselect(e.shiftKey)
    else onopen()
  }

  function rename(node: HTMLInputElement) {
    let cancelled = false
    node.focus()
    node.select()
    node.onkeydown = (e) => {
      e.stopPropagation()
      cancelled = e.key === 'Escape'
      if (e.key === 'Enter' || cancelled) node.blur()
    }
    node.onblur = () => {
      const title = node.value.trim()
      if (!cancelled && title && title !== item.title) attempt(api.updateItem(item.id, { title }))
      onrenamed()
    }
  }
</script>

<article class={{ selected }} oncontextmenu={onmenu}>
  <div class="frame" onpointermove={hover} onpointerleave={() => (scrub = null)}>
    <button class="open" aria-label="open {item.title}" onclick={click}>
      {#if !broken}<img src={fileUrl(item.thumb)} alt="" loading="lazy" draggable="false" onerror={() => (broken = true)} />{/if}
      {#if scrub !== null && !selecting}
        <i class="strip" style:background-image="url('{fileUrl(item.strip)}')" style:background-position="{(frame / (stripFrames - 1)) * 100}% 0"></i>
        <i class="line" style:left="{scrub * 100}%"></i>
      {/if}
    </button>
    <span class="length mono">{clock(item.duration)}</span>
    <button class={['check', { on: selected }]} role="checkbox" aria-checked={selected} aria-label="select {item.title}" onclick={(e) => onselect(e.shiftKey)}>
      {#if selected}<Icon name="check" size={13} />{/if}
    </button>
    <button class={['star', { on: item.favorite }]} {@attach tooltip(item.favorite ? 'remove favorite' : 'favorite')} onclick={() => attempt(api.updateItem(item.id, { favorite: !item.favorite }))}>
      <Icon name="star" filled={item.favorite} />
    </button>
    {#if target && !job}
      <button class="star upload" {@attach tooltip(`upload to ${serviceName[target]}`)} onclick={() => upload([item.id])}><Icon name="upload" /></button>
    {/if}
  </div>
  {#if renaming}
    <input class="title" value={item.title} {@attach rename} spellcheck="false" />
  {:else}
    <div class="title">{item.title}</div>
  {/if}
  <div class="meta mono">
    <span>{item.kind === 'clip' ? 'clip' : 'rec'}</span>
    <span>{timeOfDay(item.created)}</span>
    <span>{Math.min(item.width, item.height)}p{item.fps}</span>
    <span>{bytes(item.size)}</span>
    {#if job}
      <span class="shimmer">{job.state === 'uploading' ? `${Math.round(job.progress * 100)}%` : 'queued'}</span>
    {:else if places.length}
      <span class="uploaded" {@attach tooltip(`uploaded to ${places.join(', ')}`)}><Icon name="upload" size={12} /></span>
    {/if}
  </div>
</article>

<style>
  article {
    min-width: 0;
    content-visibility: auto;
    contain-intrinsic-size: auto 190px;
  }

  .frame {
    position: relative;
    aspect-ratio: 16 / 9;
    background: var(--surface);
    border-radius: var(--round-large);
    overflow: hidden;
  }

  .frame::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.06);
    pointer-events: none;
  }

  .selected .frame::after,
  .frame:has(.open:focus-visible)::after {
    box-shadow: inset 0 0 0 2px var(--accent);
  }

  .open,
  img,
  .strip {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
    border-radius: 0;
  }

  .open {
    outline: 0;
  }

  img {
    object-fit: cover;
  }

  .strip {
    background-size: 2400% 100%;
  }

  .line {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--accent);
  }

  .length {
    position: absolute;
    right: 8px;
    bottom: 8px;
    padding: 1px 6px;
    font-size: 11.5px;
    background: rgb(14 14 14 / 0.8);
    border-radius: 5px;
    pointer-events: none;
  }

  .check,
  .star {
    position: absolute;
    top: 8px;
    display: grid;
    place-items: center;
    background: rgb(14 14 14 / 0.8);
    opacity: 0;
    transition: opacity 0.2s var(--ease);
  }

  .check {
    left: 8px;
    width: 20px;
    height: 20px;
    border-radius: 5px;
    box-shadow: inset 0 0 0 1px var(--mid);
  }

  .check.on {
    background: var(--accent);
    box-shadow: none;
    color: var(--surface);
  }

  .star {
    right: 8px;
    width: 26px;
    height: 26px;
  }

  .star.on {
    color: var(--accent);
  }

  .upload {
    right: 40px;
  }

  .uploaded {
    display: flex;
    align-items: center;
    color: var(--accent);
  }

  article:hover .check,
  article:hover .star,
  .check:focus-visible,
  .star:focus-visible,
  .check.on,
  .star.on {
    opacity: 1;
  }

  .title {
    display: block;
    width: 100%;
    margin-top: 10px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  input.title {
    color: var(--accent);
    border-radius: 0;
  }

  .meta {
    display: flex;
    gap: 12px;
    margin-top: 2px;
    font-size: 11.5px;
    color: var(--dim);
    white-space: nowrap;
    overflow: hidden;
  }
</style>
