<!-- The zone's brightness, on Home and in the editor (parity checklist §1): perceptual, with the keys [ and ]. -->
<script lang="ts">
  import type { StartDrag } from "../canvas/pointer";
  import RangeField from "../components/RangeField.svelte";
  import { percentFromScale, scaleFromPercent } from "../logic/brightness";

  interface Props {
    /** 0-1 of full output. */
    master: number;
    startDrag: StartDrag;
    onchange: (master: number) => void;
  }

  let { master, startDrag, onchange }: Props = $props();

  const percent = $derived(percentFromScale(master));

  function keys(event: KeyboardEvent): void {
    const target = event.target as HTMLElement;
    if (event.defaultPrevented || target.closest("input, textarea, select")) return;
    if (event.key !== "[" && event.key !== "]") return;
    event.preventDefault();
    onchange(scaleFromPercent(percent + (event.key === "]" ? 5 : -5)));
  }
</script>

<svelte:window onkeydown={keys} />

<RangeField
  label="Brightness"
  unit="%"
  gradient
  min={0}
  max={100}
  step={1}
  value={percent}
  {startDrag}
  onchange={(v) => onchange(scaleFromPercent(v))}
/>
