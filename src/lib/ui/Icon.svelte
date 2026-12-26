<script lang="ts" module>
  const paths = {
    back: 'M10 3 5 8l5 5',
    close: 'm4 4 8 8M12 4l-8 8',
    minimize: 'M3.5 8h9',
    maximize: 'M4 4h8v8H4z',
    down: 'm4.5 6.5 3.5 3.5 3.5-3.5',
    check: 'm3.5 8.5 3 3 6-7',
    plus: 'M8 3.5v9M3.5 8h9',
    search: 'M7 11.5a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9Zm3.3-1.2 3.2 3.2',
    star: 'm8 2.5 1.7 3.5 3.8.5-2.8 2.7.7 3.8L8 11.2l-3.4 1.8.7-3.8L2.5 6.5l3.8-.5z',
    folder: 'M2.5 4.5v8h11v-6.5H8L6.5 4.5z',
    copy: 'M5.5 5.5h7v7h-7zM3.5 10.5v-7h7',
    trash: 'M3 4.5h10M6.5 4.5v-2h3v2M4.5 4.5l.5 8.5h6l.5-8.5',
    undo: 'M3 6.5h6.5a3 3 0 0 1 0 6H7M5.5 4 3 6.5 5.5 9',
    redo: 'M13 6.5H6.5a3 3 0 0 0 0 6H9M10.5 4 13 6.5 10.5 9',
    split: 'M8 2v12M5.5 5H2.5v6h3M10.5 5h3v6h-3',
    crop: 'M4.5 1.5v10h10M1.5 4.5h10v10',
    volume: 'M2.5 6.5v3h2L8 12.5v-9L4.5 6.5zM10.5 6a3 3 0 0 1 0 4M12 4a6 6 0 0 1 0 8',
    muted: 'M2.5 6.5v3h2L8 12.5v-9L4.5 6.5zM10.5 6.5l3 3M13.5 6.5l-3 3',
    stepBack: 'M10.5 4 6.5 8l4 4M4.5 4v8',
    stepForward: 'M5.5 4l4 4-4 4M11.5 4v8',
    jumpBack: 'M8 4 4 8l4 4M12.5 4l-4 4 4 4',
    jumpForward: 'M8 4l4 4-4 4M3.5 4l4 4-4 4',
  }
  const solid = {
    play: 'M4.5 2.5v11l9-5.5z',
    pause: 'M4 3h3v10H4zM9 3h3v10H9z',
  }
  export const logo =
    'M512 0C794.77 0 1024 229.23 1024 512V1016C1024 1020.42 1020.42 1024 1016 1024H872C867.582 1024 864 1020.42 864 1016V528C864 333.596 706.404 176 512 176C317.596 176 160 333.596 160 528V1016C160 1020.42 156.418 1024 152 1024H8C3.58172 1024 0 1020.42 0 1016V512C0 229.23 229.23 0 512 0Z'
  export type IconName = keyof typeof paths | keyof typeof solid
</script>

<script lang="ts">
  let { name, size = 16, filled = false }: { name: IconName; size?: number; filled?: boolean } = $props()
</script>

<svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
  {#if name in solid}
    <path d={solid[name as keyof typeof solid]} fill="currentColor" />
  {:else}
    <path d={paths[name as keyof typeof paths]} fill={filled ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="1.2" />
  {/if}
</svg>
