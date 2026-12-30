<script lang="ts">
  import { api, type Link } from '../api'
  import { attempt } from '../state.svelte'
  import { tooltip } from '../ui/tooltip'

  const links: { to: Link; label: string; size: number; path: string }[] = [
    { to: 'github', label: 'github', size: 24, path: 'M12 .3a12 12 0 0 0-3.8 23.38c.6.12.83-.26.83-.57L9 21.07c-3.34.72-4.04-1.61-4.04-1.61-.55-1.39-1.34-1.76-1.34-1.76-1.08-.74.09-.73.09-.73 1.2.09 1.84 1.24 1.84 1.24 1.07 1.83 2.8 1.3 3.49 1 .1-.78.42-1.31.76-1.61-2.67-.3-5.47-1.33-5.47-5.93 0-1.31.47-2.38 1.24-3.22-.14-.3-.54-1.52.1-3.18 0 0 1-.32 3.3 1.23a11.5 11.5 0 0 1 6 0c2.28-1.55 3.29-1.23 3.29-1.23.64 1.66.24 2.88.12 3.18a4.65 4.65 0 0 1 1.23 3.22c0 4.61-2.8 5.63-5.48 5.92.42.36.81 1.1.81 2.22l-.01 3.29c0 .31.2.69.82.57A12 12 0 0 0 12 .3' },
    { to: 'website', label: 'noahdev.top', size: 1024, path: 'M512 0C794.77 0 1024 229.23 1024 512V1016C1024 1020.42 1020.42 1024 1016 1024H872C867.582 1024 864 1020.42 864 1016V528C864 333.596 706.404 176 512 176C317.596 176 160 333.596 160 528V1016C160 1020.42 156.418 1024 152 1024H8C3.58172 1024 0 1020.42 0 1016V512C0 229.23 229.23 0 512 0Z' },
  ]
</script>

<footer>
  <div>
    {#each links as { to, label, size, path }}
      <button class="icon-button" aria-label={label} onclick={() => attempt(api.openLink(to))} {@attach tooltip(label)}>
        <svg viewBox="0 0 {size} {size}" aria-hidden="true"><path d={path} /></svg>
      </button>
    {/each}
  </div>
  <span class="mono">sawthat by noah</span>
</footer>

<style>
  footer {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding-bottom: 18px;
    color: var(--dim);
  }

  div {
    display: flex;
    gap: 4px;
  }

  svg {
    width: 16px;
    height: 16px;
    fill: currentColor;
  }
</style>
