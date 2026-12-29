<!-- A saved preset's name, genres and tags. -->
<script lang="ts">
  import { opened } from "../a11y/focus";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import { ALL_GENRES, GENRES, mergeTags } from "../logic/library";

  interface Props {
    title: string;
    saveLabel: string;
    name?: string;
    tags?: readonly string[];
    onsave: (name: string, tags: string[]) => void;
    oncancel: () => void;
    ondelete?: () => void;
  }

  let { title, saveLabel, name = "", tags = [], onsave, oncancel, ondelete }: Props = $props();

  const ALL: readonly string[] = [...GENRES, ALL_GENRES];
  // The form starts from what it was opened with
  // svelte-ignore state_referenced_locally
  let typed = $state(name);
  // svelte-ignore state_referenced_locally
  let chosen = $state.raw(tags.filter((t) => ALL.includes(t)));
  // svelte-ignore state_referenced_locally
  let other = $state(tags.filter((t) => !ALL.includes(t)).join(", "));

  const toggle = (tag: string): void => {
    chosen = chosen.includes(tag) ? chosen.filter((t) => t !== tag) : [...chosen, tag];
  };
  const save = (): void =>
    onsave(
      typed.trim() || "My preset",
      mergeTags(
        ALL.filter((t) => chosen.includes(t)),
        other,
      ),
    );
</script>

<!-- Escape is Cancel, wherever in the form it is pressed -->
<div class="form" role="group" aria-label={title} {@attach opened("input", () => oncancel())}>
  <strong>{title}</strong>
  <label>Name <input type="text" maxlength="40" aria-label="Preset name" bind:value={typed} /></label>
  <div class="chips" role="group" aria-label="Genres">
    {#each ALL as tag (tag)}
      <button type="button" class="btn" aria-pressed={chosen.includes(tag)} onclick={() => toggle(tag)}>{tag}</button>
    {/each}
  </div>
  <label>
    More tags
    <input type="text" placeholder="e.g. Party, Gaming" aria-label="More tags, comma separated" bind:value={other} />
  </label>
  <div class="chips">
    <button type="button" class="btn" onclick={save}>{saveLabel}</button>
    <button type="button" class="btn" onclick={oncancel}>Cancel</button>
    {#if ondelete}
      <ConfirmButton label="Delete" confirm="Confirm delete" onconfirm={ondelete} />
    {/if}
  </div>
</div>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-row);
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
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

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  button[aria-pressed="true"] {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 28%, transparent);
  }
</style>
