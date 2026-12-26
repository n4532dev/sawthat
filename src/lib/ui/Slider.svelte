<script lang="ts">
  interface Props {
    value: number
    min?: number
    max?: number
    step?: number
    label: string
    text?: string
    reset?: number
    disabled?: boolean
    oninput?: () => void
    onchange?: () => void
  }
  let { value = $bindable(), min = 0, max = 1, step = 0.01, label, text, reset, disabled = false, oninput, onchange }: Props = $props()

  let track: HTMLElement
  const percent = $derived(((Math.min(max, Math.max(min, value)) - min) / (max - min)) * 100)

  function set(next: number) {
    const snapped = Math.round((next - min) / step) * step + min
    const clean = Number(Math.min(max, Math.max(min, snapped)).toFixed(4))
    if (clean === value) return
    value = clean
    oninput?.()
  }

  function drag(e: PointerEvent) {
    const box = track.getBoundingClientRect()
    set(min + ((e.clientX - box.left) / box.width) * (max - min))
  }

  function down(e: PointerEvent) {
    if (disabled || e.button !== 0) return
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    drag(e)
  }

  function move(e: PointerEvent) {
    if ((e.currentTarget as HTMLElement).hasPointerCapture(e.pointerId)) drag(e)
  }

  function key(e: KeyboardEvent) {
    const big = (max - min) / 10
    const by: Record<string, number> = { ArrowLeft: -step, ArrowDown: -step, ArrowRight: step, ArrowUp: step, PageDown: -big, PageUp: big, Home: min - max, End: max - min }
    if (!(e.key in by) || disabled) return
    e.preventDefault()
    e.stopPropagation()
    set(value + by[e.key])
    onchange?.()
  }

  function restore() {
    if (reset === undefined || disabled) return
    set(reset)
    onchange?.()
  }
</script>

<div
  class={['slider', { disabled }]}
  role="slider"
  tabindex={disabled ? -1 : 0}
  aria-label={label}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={value}
  aria-valuetext={text}
  aria-disabled={disabled}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={() => onchange?.()}
  ondblclick={restore}
  onkeydown={key}
>
  <div class="track" bind:this={track}>
    <div class="fill" style:width="{percent}%"></div>
    <div class="thumb" style:left="{percent}%"></div>
  </div>
</div>

<style>
  .slider {
    flex: 1;
    min-width: 48px;
    padding: 9px 6px;
    border-radius: var(--round);
    touch-action: none;
  }

  .track {
    position: relative;
    height: 4px;
    background: var(--line-strong);
    border-radius: 2px;
  }

  .fill {
    height: 100%;
    background: var(--mid);
    border-radius: 2px;
    transition: background 0.2s var(--ease);
  }

  .thumb {
    position: absolute;
    top: -4px;
    width: 12px;
    height: 12px;
    margin-left: -6px;
    background: var(--text);
    border-radius: 50%;
    transition: transform 0.2s var(--ease);
  }

  .slider:hover:not(.disabled) .fill,
  .slider:focus-visible .fill {
    background: var(--accent);
  }

  .slider:hover:not(.disabled) .thumb {
    transform: scale(1.17);
  }

  .disabled {
    opacity: 0.35;
  }
</style>
