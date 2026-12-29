<!-- How FOLO reaches a provider: its name, address and rate (parity checklist §13). Saved as a whole,
     because each change of the address connects again. -->
<script lang="ts">
  import type { ProviderInstance } from "../api/types";
  import { fieldsOf, problemOf, valuesOf, withConnection } from "./connection";

  interface Props {
    provider: ProviderInstance;
    onsave: (provider: ProviderInstance) => void;
    oncancel: () => void;
  }

  let { provider, onsave, oncancel }: Props = $props();

  // The form starts from what it was opened with
  // svelte-ignore state_referenced_locally
  let name = $state(provider.name);
  // svelte-ignore state_referenced_locally
  const values = $state<Record<string, string | number>>(valuesOf(provider));
  const fields = $derived(fieldsOf(provider));
  const problems = $derived(fields.flatMap((field) => problemOf(field, values[field.key]) ?? []));
</script>

<form
  onsubmit={(event) => {
    event.preventDefault();
    if (!problems.length) onsave(withConnection(provider, name, $state.snapshot(values)));
  }}
>
  <label><span>Name</span><input maxlength="64" bind:value={name} /></label>
  {#each fields as field (field.key)}
    <label>
      <span>{field.label}</span>
      {#if field.kind === "choice"}
        <select bind:value={values[field.key]}>
          {#each field.options as [value, text] (value)}<option {value}>{text}</option>{/each}
        </select>
      {:else if field.kind === "number"}
        <input type="number" step="1" min={field.min} max={field.max} bind:value={values[field.key]} />
        {field.unit}
      {:else}
        <input maxlength={field.maxLength} spellcheck="false" autocomplete="off" bind:value={values[field.key]} />
      {/if}
      {#if field.note}<small>{field.note}</small>{/if}
    </label>
  {/each}
  {#if problems.length}<p class="error" role="alert">{problems.join(". ")}.</p>{/if}
  <div class="row">
    <button type="submit" class="btn" disabled={problems.length > 0}>Save connection</button>
    <button type="button" class="btn" onclick={oncancel}>Cancel</button>
  </div>
  <p class="note">These are FOLO's settings. Nothing changes on the device.</p>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  label,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  label > span {
    width: 80px;
    color: var(--muted);
    font-size: 12.5px;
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
    width: 96px;
  }

  @media (pointer: coarse) {
    input,
    select {
      min-height: 48px;
    }
  }

  small,
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .error {
    color: var(--err-text);
  }
</style>
