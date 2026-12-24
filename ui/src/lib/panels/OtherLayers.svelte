<!-- The strip's layers that aren't segments: what changes the picture below it (brightness, mirror, blur,
     trail) and any effect this UI has no editor of its own for. Their controls come from the effect's schema. -->
<script lang="ts">
  import type { State } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Switch from "../components/Switch.svelte";
  import { fieldsOf, withValue, type Params } from "../logic/fields";
  import { HINTS } from "../logic/hints";
  import { effectLayer, isVisualizer, type Layer } from "../logic/layers";
  import type { ParamsSchema } from "../logic/params";
  import Fields from "./Fields.svelte";

  type Effect = State["effects"][number];

  interface Props {
    layers: readonly Layer[];
    effects: readonly Effect[];
    palettes: ReadonlyMap<string, readonly string[]>;
    startDrag: StartDrag;
    newId: () => string;
    /** A layer's settings changed. */
    onchange: (layer: Layer) => void;
    /** The whole stack changed: `said` is what the message says. */
    onstack: (said: string, layers: Layer[]) => void;
  }

  let { layers, effects, palettes, startDrag, newId, onchange, onstack }: Props = $props();

  const others = $derived(layers.filter((layer) => !isVisualizer(layer)));
  // The screen effect draws on canvases only
  const offered = $derived(
    effects.filter((e) => !isVisualizer({ effect: e } as unknown as Layer) && !e.inputs.includes("screen")),
  );
  const effectOf = (layer: Layer): Effect | undefined => effects.find((e) => e.id === layer.effect.id);
  /** The segments drawn after a layer, which it doesn't change. */
  const above = (layer: Layer): number => layers.slice(layers.indexOf(layer) + 1).filter(isVisualizer).length;

  const params = (layer: Layer): Params => layer.params as unknown as Params;
  const set = (layer: Layer, path: readonly string[], value: unknown): void =>
    onchange({ ...layer, params: withValue(params(layer), path, value) as unknown as Layer["params"] });
</script>

<p class="note">These work on what the segments below them show, for the whole strip.</p>
{#each others as layer (layer.id)}
  {const effect = $derived(effectOf(layer))}
  {const covered = $derived(above(layer))}
  <section aria-label={layer.name}>
    <div class="row">
      <h3>{layer.name}</h3>
      <Switch
        label={`${layer.name} on`}
        hideLabel
        checked={layer.enabled}
        onchange={(enabled) => onchange({ ...layer, enabled })}
      />
      <span class="end">
        {#if covered}
          <button
            type="button"
            class="btn"
            onclick={() =>
              onstack(`${layer.name} is on top`, [...layers.filter((other) => other !== layer), layer] as Layer[])}
          >
            Move to the top
          </button>
        {/if}
        <ConfirmButton
          label="Remove"
          confirm="Confirm"
          about={layer.name}
          onconfirm={() =>
            onstack(
              `Removed ${layer.name}`,
              layers.filter((other) => other !== layer),
            )}
        />
      </span>
    </div>
    {#if effect}
      <p class="note">{effect.description}</p>
      <Fields
        fields={fieldsOf(effect.params_schema as ParamsSchema, params(layer), HINTS[effect.id])}
        {palettes}
        {startDrag}
        titled
        onchange={(path, value) => set(layer, path, value)}
      />
    {:else}
      <p class="note">This controller has no effect “{layer.effect.id}”, so the layer shows nothing.</p>
    {/if}
    {#if covered}
      <p class="note">{covered} segment{covered === 1 ? " is" : "s are"} above it and not changed by it.</p>
    {/if}
  </section>
{/each}
<div class="row" role="group" aria-label="Add a layer">
  {#each offered as effect (effect.id)}
    <button
      type="button"
      class="btn"
      title={effect.description}
      onclick={() => onstack(`Added ${effect.name}`, [...layers, effectLayer(effect, newId())])}
    >
      + {effect.name}
    </button>
  {/each}
</div>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
  }

  .row,
  .end {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .end {
    margin-left: auto;
  }

  h3 {
    font-size: 13px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
