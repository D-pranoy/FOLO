<!-- The controls of generated fields, whatever effect they are of (logic/fields.ts). -->
<script lang="ts">
  import type { StartDrag } from "../canvas/pointer";
  import Choice from "../components/Choice.svelte";
  import RangeField from "../components/RangeField.svelte";
  import Switch from "../components/Switch.svelte";
  import type { Field } from "../logic/fields";
  import PaletteEditor from "./PaletteEditor.svelte";

  interface Props {
    fields: readonly Field[];
    palettes: ReadonlyMap<string, readonly string[]>;
    startDrag: StartDrag;
    onchange: (path: readonly string[], value: unknown) => void;
    /** Names the choices above their buttons, where nothing else does. */
    titled?: boolean;
  }

  let { fields, palettes, startDrag, onchange, titled = false }: Props = $props();
</script>

{#each fields as field (field.path.join("."))}
  {#if field.kind === "number"}
    <RangeField
      label={field.label}
      unit={field.unit}
      min={field.min}
      max={field.max}
      step={field.step}
      digits={field.digits}
      scale={field.scale}
      log={field.log}
      power={field.power}
      value={Number(field.value)}
      {startDrag}
      onchange={(v) => onchange(field.path, v)}
    />
  {:else if field.kind === "choice"}
    {#if titled || field.path[0] === "beats"}<span class="note">{field.label}</span>{/if}
    <Choice
      label={field.label}
      options={field.options}
      value={field.value as string | number}
      onchange={(v) => onchange(field.path, v)}
    />
  {:else if field.kind === "switch"}
    <Switch label={field.label} checked={field.value === true} onchange={(v) => onchange(field.path, v)} />
  {:else if field.kind === "palette"}
    <PaletteEditor colors={field.value as string[]} {palettes} onchange={(v) => onchange(field.path, v)} />
  {:else}
    <label class="note">
      {field.label}
      <input
        maxlength={field.maxLength}
        value={String(field.value ?? "")}
        onchange={(event) => onchange(field.path, event.currentTarget.value)}
      />
    </label>
  {/if}
  {#if field.note}<p class="note">{field.note}</p>{/if}
{/each}

<style>
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  input {
    min-height: 40px;
    padding: 4px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }
</style>
