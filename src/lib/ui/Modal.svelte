<script lang="ts">
  import type { Snippet } from 'svelte'

  let { title, onclose, children }: { title: string; onclose: () => void; children: Snippet } = $props()
  let box: HTMLElement

  $effect(() => {
    const before = document.activeElement as HTMLElement | null
    ;(box.querySelector<HTMLElement>('[data-autofocus]') ?? box).focus()
    return () => before?.focus()
  })

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key === 'Escape') onclose()
    if (e.key !== 'Tab') return
    const stops = [...box.querySelectorAll<HTMLElement>('button:not(:disabled), input, [tabindex="0"]')]
    const edge = e.shiftKey ? stops[0] : stops.at(-1)
    if (document.activeElement === edge || document.activeElement === box) {
      e.preventDefault()
      ;(e.shiftKey ? stops.at(-1) : stops[0])?.focus()
    }
  }
</script>

<div class="shade" onpointerdown={(e) => e.target === e.currentTarget && onclose()} onkeydown={key}>
  <div class="modal" role="dialog" aria-modal="true" aria-label={title} tabindex="-1" bind:this={box}>
    <h2>{title}</h2>
    {@render children()}
  </div>
</div>

<style>
  .shade {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    background: rgb(8 8 8 / 0.72);
    animation: fade 0.25s var(--ease);
  }

  .modal {
    width: 420px;
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    padding: 22px 24px 24px;
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-radius: 12px;
    box-shadow: var(--shadow);
    outline: 0;
    animation: rise 0.35s var(--ease);
  }

  .shade .modal h2 {
    margin: 0 0 10px;
    font-size: 18px;
    font-weight: 600;
    letter-spacing: -0.025em;
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(10px);
    }
  }
</style>
