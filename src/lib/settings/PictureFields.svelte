<script lang="ts">
  import type { Picture } from '../api'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Row from './Row.svelte'

  let { picture }: { picture: Picture } = $props()
</script>

<Row label="shape">
  <Select
    label="shape"
    width="180px"
    bind:value={() => (picture.tall ? 'tall' : 'wide'), (v) => (picture.tall = v === 'tall')}
    options={[
      { value: 'wide', label: 'wide, 16:9' },
      { value: 'tall', label: 'tall, 9:16' },
    ]}
  />
</Row>
<Row label="resolution"><Select label="resolution" width="180px" bind:value={picture.height} options={[1440, 1080, 936, 720, 480].map((h) => ({ value: h, label: `${h}p` }))} /></Row>
<Row label="frame rate"><Select label="frame rate" width="180px" bind:value={picture.fps} options={[30, 60].map((f) => ({ value: f, label: `${f} fps` }))} /></Row>
<Row label="quality">
  <div><Slider label="quality" bind:value={picture.bitrate} min={2} max={30} step={1} reset={6} text="{picture.bitrate} mbps" /></div>
  <span class="mono">{picture.bitrate} mbps</span>
</Row>

<style>
  div {
    display: flex;
    width: 110px;
  }

  span {
    width: 58px;
    text-align: right;
    color: var(--dim);
  }
</style>
