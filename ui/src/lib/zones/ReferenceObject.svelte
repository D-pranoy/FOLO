<!-- What the room is arranged around: which thing, how big, how high and which way it faces. The map moves it. -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import Choice from "../components/Choice.svelte";
  import RangeField from "../components/RangeField.svelte";
  import { referenceAs } from "./draft";
  import type { Reference } from "./zone-edit";

  interface Props {
    zone: Zone;
    startDrag: StartDrag;
    /** `said` offers Undo with that message. */
    onchange: (reference: Reference, said?: string) => void;
  }

  let { zone, startDrag, onchange }: Props = $props();

  const KINDS = [
    ["tv", "TV"],
    ["listening", "Where you sit"],
    ["desk", "Desk"],
    ["none", "Nothing"],
  ] as const;

  const reference = $derived(zone.reference);

  // What each kind was while this is open, so that going back to one finds it as it was
  const had: Partial<Record<Reference["kind"], Reference>> = {};

  function pick(kind: Reference["kind"], name: string): void {
    if (kind === reference.kind) return;
    had[reference.kind] = $state.snapshot(reference) as Reference;
    onchange(had[kind] ?? referenceAs(reference, kind), `The room is arranged around: ${name}`);
  }

  const size = (change: Partial<Reference["size"]>): void =>
    onchange({ ...reference, size: { ...reference.size, ...change } });
</script>

<h3 class="section-label">The room is arranged around</h3>
<Choice
  label="The room is arranged around"
  options={KINDS}
  value={reference.kind}
  onchange={(kind) => pick(kind, KINDS.find(([k]) => k === kind)?.[1] ?? "")}
/>
{#if reference.kind === "tv" || reference.kind === "desk"}
  <RangeField
    label="Width"
    unit="m"
    min={0.3}
    max={4}
    step={0.05}
    digits={2}
    value={reference.size.width}
    {startDrag}
    onchange={(width) => size({ width })}
  />
{/if}
{#if reference.kind === "tv"}
  <RangeField
    label="Screen height"
    unit="m"
    min={0.2}
    max={2.5}
    step={0.05}
    digits={2}
    value={reference.size.height}
    {startDrag}
    onchange={(height) => size({ height })}
  />
  <RangeField
    label="Its middle at"
    unit="m"
    min={0}
    max={zone.bounds.z}
    step={0.05}
    digits={2}
    value={reference.position.z}
    {startDrag}
    onchange={(z) => onchange({ ...reference, position: { ...reference.position, z } })}
  />
{/if}
{#if reference.kind === "tv" || reference.kind === "desk"}
  <RangeField
    label="Turned"
    unit="°"
    min={-180}
    max={180}
    step={5}
    value={reference.orientation.yaw}
    {startDrag}
    onchange={(yaw) => onchange({ ...reference, orientation: { ...reference.orientation, yaw } })}
  />
{/if}
