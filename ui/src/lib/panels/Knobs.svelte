<!-- The scene's knobs (macros): turned in the gallery and the editor, made in the editor. -->
<script lang="ts" module>
  // What left its knob, by scene, while the page is open: the gallery and the editor share it
  const memory: Record<string, ReadonlyMap<string, unknown>> = {};
</script>

<script lang="ts">
  import type { State } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import RangeField from "../components/RangeField.svelte";
  import type { Layer } from "../logic/layers";
  import type { Scene } from "../logic/library";
  import {
    detached,
    drivable,
    follow,
    MAX_MACROS,
    newMacro,
    targetKey,
    turn,
    type Macro,
    type MacroTarget,
  } from "../logic/macros";

  interface Props {
    scene: Scene;
    effects: State["effects"];
    /** The layers of this strip: a new knob drives these. */
    layers: readonly Layer[];
    /** Whether knobs can be made and changed, not only turned. */
    editing?: boolean;
    startDrag: StartDrag;
    newId: () => string;
    /** `said` offers Undo with that message. */
    onchange: (scene: Scene, said?: string) => void;
  }

  let { scene, effects, layers, editing = false, startDrag, newId, onchange }: Props = $props();

  const out = $derived.by(() => {
    const now = detached(scene, effects, memory[scene.id]);
    memory[scene.id] = now;
    return now;
  });
  const names = $derived(
    new Map(
      Object.values(scene.layers_by_role)
        .flat()
        .map((layer) => [layer.id, layer.name]),
    ),
  );
  const params = $derived(drivable(layers, effects));
  const labelOf = (param: string): string => params.find((p) => p.param === param)?.label ?? param;
  let chosen = $state("");
  const picked = $derived(
    params.find((p) => p.param === chosen) ?? params.find((p) => p.param === "gain") ?? params[0],
  );

  const isOut = (macro: Macro, target: MacroTarget): boolean => out.has(`${macro.id}/${targetKey(target)}`);
  const write = (id: string, change: Partial<Macro>, said?: string): void =>
    onchange({ ...scene, macros: scene.macros.map((m) => (m.id === id ? { ...m, ...change } : m)) }, said);

  function add(): void {
    const made = picked && newMacro(newId(), picked, layers, effects);
    if (made) onchange({ ...scene, macros: [...scene.macros, made] }, `Added the knob ${made.name}`);
  }

  function limit(macro: Macro, target: MacroTarget, change: Partial<MacroTarget>): void {
    const next = { ...target, ...change };
    const targets = macro.targets.map((t) => (t === target ? next : t));
    const changed = { ...scene, macros: scene.macros.map((m) => (m.id === macro.id ? { ...m, targets } : m)) };
    // What followed the knob still does
    onchange(isOut(macro, target) ? changed : follow(changed, macro.id, next, effects));
  }
</script>

{#each scene.macros as macro (macro.id)}
  <section aria-label={macro.name}>
    <RangeField
      label={macro.name}
      unit="%"
      min={0}
      max={1}
      step={0.01}
      scale={100}
      value={macro.value}
      {startDrag}
      onchange={(value) => onchange(turn(scene, macro.id, value, effects, out))}
    />
    {#each macro.targets.filter((t) => names.has(t.layer) && isOut(macro, t)) as target (targetKey(target))}
      <p class="row note">
        {names.get(target.layer)}: {labelOf(target.param)} was set by hand, so the knob leaves it.
        <button
          type="button"
          class="btn"
          aria-label={`Let ${macro.name} set ${labelOf(target.param)} of ${names.get(target.layer)} again`}
          onclick={() => onchange(follow(scene, macro.id, target, effects), `${macro.name} sets it again`)}
        >
          Follow the knob
        </button>
      </p>
    {/each}
    {#if editing}
      <div class="row">
        <input
          type="text"
          maxlength="24"
          aria-label={`Name of the knob ${macro.name}`}
          value={macro.name}
          onchange={(event) => {
            const name = event.currentTarget.value.trim() || "Knob";
            event.currentTarget.value = name;
            write(macro.id, { name });
          }}
        />
        <ConfirmButton
          label="Remove"
          confirm="Confirm"
          about={`the knob ${macro.name}`}
          onconfirm={() =>
            onchange(
              { ...scene, macros: scene.macros.filter((m) => m.id !== macro.id) },
              `Removed the knob ${macro.name}`,
            )}
        />
      </div>
      <details>
        <summary>What it sets</summary>
        <ul>
          {#each macro.targets as target (targetKey(target))}
            {const name = $derived(`${names.get(target.layer) ?? "A layer that is gone"}: ${labelOf(target.param)}`)}
            <li class="row">
              <span>{name}</span>
              <span class="row">
                <input
                  type="number"
                  step="any"
                  aria-label={`${name}, at 0%`}
                  value={Number(target.min.toFixed(3))}
                  onchange={(event) => {
                    const min = event.currentTarget.valueAsNumber;
                    if (Number.isFinite(min)) limit(macro, target, { min });
                  }}
                />
                to
                <input
                  type="number"
                  step="any"
                  aria-label={`${name}, at 100%`}
                  value={Number(target.max.toFixed(3))}
                  onchange={(event) => {
                    const max = event.currentTarget.valueAsNumber;
                    if (Number.isFinite(max)) limit(macro, target, { max });
                  }}
                />
                <button
                  type="button"
                  class="btn"
                  aria-label={`${macro.name} leaves ${name} alone`}
                  onclick={() =>
                    write(macro.id, { targets: macro.targets.filter((t) => t !== target) }, `${name} left the knob`)}
                >
                  ×
                </button>
              </span>
            </li>
          {/each}
        </ul>
      </details>
    {/if}
  </section>
{:else}
  <p class="note">
    {editing
      ? "One knob can set the same thing on every segment, such as the gain or the speed."
      : "This scene has no knobs. Make them under Edit."}
  </p>
{/each}
{#if editing && picked}
  <div class="row">
    <select
      aria-label="What a new knob sets"
      bind:value={() => picked?.param ?? "", (param) => (chosen = param)}
      disabled={scene.macros.length >= MAX_MACROS}
    >
      {#each params as { param, label } (param)}<option value={param}>{label}</option>{/each}
    </select>
    <button type="button" class="btn" disabled={scene.macros.length >= MAX_MACROS} onclick={add}>Add a knob</button>
  </div>
{/if}

<style>
  section,
  ul {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  li {
    justify-content: space-between;
  }

  summary {
    min-height: 40px;
    align-content: center;
    color: var(--muted);
    cursor: pointer;
  }

  input,
  select {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  input[type="number"] {
    width: 88px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
