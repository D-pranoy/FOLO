<!-- The effects menu: every scene of the installed packs (parity checklist §2). -->
<script lang="ts">
  import { rescueFocus } from "../a11y/focus";
  import { fmtHz } from "../canvas/paint";
  import { longPress } from "../gestures/longpress";
  import type { Layer } from "../logic/layers";
  import {
    entrySegments,
    flashes,
    fullRef,
    groupsOf,
    matches,
    rangesOf,
    SAVED_PACK,
    savedItem,
    toEntry,
    visibleTags,
    type Category,
    type Entry,
    type Scene,
  } from "../logic/library";
  import { matchesPreset } from "../logic/preset-match";
  import type { Reaction } from "../logic/reactions";
  import type { Segment } from "../logic/segment";
  import type { Session } from "../stores/session";
  import { showMenu } from "../stores/sheets";
  import { toast, undoToast } from "../stores/toasts";
  import PresetForm from "./PresetForm.svelte";

  interface Props {
    session: Session;
    segments: readonly Segment[];
    layers: readonly Layer[];
    /** The knobs of the scene that plays, saved with it. */
    macros: Scene["macros"];
    ledCount: number;
    reactions: readonly Reaction[];
    onapply: (entry: Entry) => void;
    /** Takes the person to the photosensitivity warning. */
    onwarning: () => void;
    newId: () => string;
  }

  let { session, segments, layers, macros, ledCount, reactions, onapply, onwarning, newId }: Props = $props();

  // svelte-ignore state_referenced_locally
  const show = session.show;
  const OPEN = "studio.openCategories";
  const uid = $props.id();
  let root: HTMLElement;

  let entries = $state.raw<Entry[]>([]);
  let categories = $state.raw<readonly Category[]>([]);
  let query = $state("");
  let expanded = $state<string | null>(null);
  let editing = $state<string | null>(null);
  let saving = $state(false);
  let open = $state.raw<readonly string[] | null>(remembered());

  function remembered(): string[] | null {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem(OPEN) ?? "null");
      return Array.isArray(saved) ? saved.filter((v): v is string => typeof v === "string") : null;
    } catch {
      return null;
    }
  }

  function setOpen(id: string, is: boolean): void {
    const others = (open ?? shownOpen).filter((other) => other !== id);
    open = is ? [...others, id] : others;
    try {
      localStorage.setItem(OPEN, JSON.stringify(open));
    } catch {
      // Storage is unavailable: it just isn't remembered
    }
  }

  async function load(): Promise<void> {
    try {
      const items = await session.client.get("/library/items", { query: { type: "scenes" } });
      entries = items.map(toEntry);
      const core = await session.client.get("/library/packs/{pack}", { path: { pack: "folo/core" } });
      categories = (core as unknown as { categories?: Category[] }).categories ?? [];
    } catch (cause) {
      toast(`Couldn't load the effects: ${(cause as Error).message}`);
    }
  }
  $effect(() => void load());

  const defaultRef = $derived(fullRef($show.doc?.default_scene ?? ""));
  // Built once per strip length, for matching, searching and the previews
  const built = $derived(
    new Map(
      entries.map((e) => {
        const made = entrySegments(e, ledCount);
        return [e.ref, { segments: made, ranges: rangesOf(made, reactions), flashing: flashes(made) }];
      }),
    ),
  );
  const active = $derived(
    new Set(entries.filter((e) => matchesPreset(segments, built.get(e.ref)?.segments ?? [])).map((e) => e.ref)),
  );
  const groups = $derived(groupsOf(entries, categories, defaultRef));
  const terms = $derived(query.trim());
  const shown = $derived(
    groups
      .map((g) => ({
        ...g,
        entries: terms ? g.entries.filter((e) => matches(e, g.name, built.get(e.ref)?.ranges ?? [], terms)) : g.entries,
      }))
      .filter((g) => g.entries.length || (!terms && g.id === "mine")),
  );
  // Without a choice of theirs: mine, and where the playing effect is, or else the first with any
  const playing = $derived(groups.filter((g) => g.entries.some((e) => active.has(e.ref))));
  const shownOpen = $derived(
    open ?? [
      "mine",
      ...(playing.length ? playing : groups.filter((g) => g.entries.length).slice(0, 1)).map((g) => g.id),
    ],
  );

  const itemPath = (id: string) => ({ path: { pack: SAVED_PACK, type: "scenes", item: id } }) as const;

  async function write(done: string, request: () => Promise<unknown>, undo?: () => void): Promise<void> {
    try {
      await request();
      if (undo) undoToast(done, undo);
      else toast(done);
    } catch (cause) {
      toast(`Couldn't change the preset: ${(cause as Error).message}`);
    }
    await load();
  }

  function saveCurrent(name: string, tags: string[]): void {
    const id = newId();
    saving = false;
    setOpen("mine", true);
    const body = savedItem(id, name, tags, layers, ledCount, macros);
    void write(`Saved ${name} to My presets`, () =>
      session.client.put("/library/packs/{pack}/items/{type}/{item}", {
        ...itemPath(id),
        body: body as unknown as Record<string, never>,
      }),
    );
  }

  function saveEdit(entry: Entry, name: string, tags: string[]): void {
    editing = null;
    // Everything else the preset held stays with it
    const body = { ...entry.item, scene: { ...entry.scene, name, tags } };
    void write(`Saved ${name}`, () =>
      session.client.put("/library/packs/{pack}/items/{type}/{item}", {
        ...itemPath(entry.id),
        body: body as unknown as Record<string, never>,
      }),
    );
  }

  function setDefault(ref: string, name: string): void {
    session.show.edit("default", (doc) => (doc.default_scene = ref));
    toast(ref ? `${name} is now the default` : "No default preset: Reset all restores the basic three segments");
  }

  function remove(entry: Entry): void {
    editing = expanded = null;
    void rescueFocus(() => root.querySelector("summary"));
    const wasDefault = defaultRef === entry.ref;
    if (wasDefault) session.show.edit("default", (doc) => (doc.default_scene = ""));
    const restore = (): void => {
      const body = entry.item as unknown as Record<string, never>;
      void write(`Restored ${entry.name}`, async () => {
        await session.client.put("/library/packs/{pack}/items/{type}/{item}", { ...itemPath(entry.id), body });
        if (wasDefault) session.show.edit("default", (doc) => (doc.default_scene = entry.ref));
      });
    };
    void write(
      `Deleted ${entry.name}`,
      () => session.client.delete("/library/packs/{pack}/items/{type}/{item}", itemPath(entry.id)),
      restore,
    );
  }

  /** A long press on an effect: what its details offer, without opening them first. */
  function menu(entry: Entry): void {
    const isDefault = defaultRef === entry.ref;
    showMenu(entry.name, [
      { label: "Apply", run: () => onapply(entry) },
      { label: "Details", run: () => (expanded = entry.ref) },
      {
        label: isDefault ? "Stop using as the default" : "Make default",
        run: () => setDefault(isDefault ? "" : entry.ref, entry.name),
      },
      ...(entry.source === "Saved" ? [{ label: "Edit", run: () => (expanded = editing = entry.ref) }] : []),
    ]);
  }

  const gradient = (entry: Entry): string => {
    const colors = (built.get(entry.ref)?.ranges ?? []).flatMap((r) => r.palette);
    return `linear-gradient(90deg, ${[...colors, colors[0] ?? "#4B00FF"].join(",")})`;
  };
</script>

<div class="body" bind:this={root}>
  <div class="top">
    <input type="search" placeholder="Search effects" aria-label="Search effects" bind:value={query} />
    <button
      type="button"
      class="btn"
      aria-expanded={saving}
      aria-controls={saving ? `${uid}-save` : undefined}
      onclick={() => (saving = !saving)}
    >
      Save current
    </button>
  </div>
  <p class="note">Click an effect to apply it; Undo brings yours back. ★ marks the default that Reset all restores.</p>
  {#if saving}
    <div id={`${uid}-save`}>
      <PresetForm
        title="Save the current segments"
        saveLabel="Save preset"
        onsave={saveCurrent}
        oncancel={() => (saving = false)}
      />
    </div>
  {/if}
  {#each shown as group (group.id)}
    <details open={!!terms || shownOpen.includes(group.id)}>
      <!-- The click is taken, so that the list alone says what is open -->
      <summary
        onclick={(event) => {
          event.preventDefault();
          if (!terms) setOpen(group.id, !shownOpen.includes(group.id));
        }}
      >
        <span>{group.name}</span>
        {#if group.entries.some((e) => active.has(e.ref))}<i class="dot" title="Active"></i>{/if}
        <span class="count">{group.entries.length}</span>
      </summary>
      {#if group.description}<p class="note">{group.description}</p>{/if}
      <ul class="entries">
        {#each group.entries as entry (entry.ref)}
          {const made = $derived(built.get(entry.ref))}
          <li class={{ active: active.has(entry.ref) }}>
            <div class="row">
              <button
                type="button"
                class="apply"
                aria-current={active.has(entry.ref) ? "true" : undefined}
                aria-label={`Apply ${entry.name} (${entry.source}), ${entry.tempo}${defaultRef === entry.ref ? ", default" : ""}${made?.flashing && entry.source !== "Saved" ? ", flashing" : ""}`}
                onclick={() => onapply(entry)}
                data-long-press
                {@attach longPress(() => menu(entry))}
              >
                <span class="preview" aria-hidden="true"><i style:background={gradient(entry)}></i></span>
                <span class="name">{entry.name}</span>
                <span class="badge">{entry.source}</span>
                {#if defaultRef === entry.ref}<span aria-hidden="true">★</span>{/if}
                <span class={["tempo", entry.tempo.replace(" ", "-").toLowerCase()]} title={entry.tempo}></span>
              </button>
              {#if made?.flashing && entry.source !== "Saved"}
                <!-- Beside the button, so that it is a link of its own -->
                <a
                  class="badge flash"
                  href="#photosensitivity-warning"
                  aria-label={`Flashing: ${entry.name}, read the photosensitivity warning`}
                  onclick={(event) => {
                    event.preventDefault();
                    onwarning();
                  }}
                >
                  Flashing
                </a>
              {/if}
              <button
                type="button"
                class="btn"
                aria-expanded={expanded === entry.ref}
                aria-controls={expanded === entry.ref ? `${uid}-details` : undefined}
                aria-label={`Details for ${entry.name}`}
                onclick={() => {
                  expanded = expanded === entry.ref ? null : entry.ref;
                  editing = null;
                }}
              >
                ▾
              </button>
            </div>
            {#if expanded === entry.ref}
              <div class="details" id={`${uid}-details`}>
                {#if entry.description}<small>{entry.description}</small>{/if}
                <ul class="ranges">
                  {#each made?.ranges ?? [] as range, i (i)}
                    <li>
                      <i style:background={`linear-gradient(90deg, ${[...range.palette, range.palette[0]].join(",")})`}
                      ></i>
                      <b>{range.role}</b>
                      <span class="mono">{fmtHz(range.lo)}–{fmtHz(range.hi)}</span>
                      <span>{range.reaction}</span>
                    </li>
                  {/each}
                </ul>
                {#if visibleTags(entry.tags).length}<small>{visibleTags(entry.tags).join(" · ")}</small>{/if}
                <div class="row">
                  <button
                    type="button"
                    class="btn"
                    aria-pressed={defaultRef === entry.ref}
                    onclick={() => setDefault(defaultRef === entry.ref ? "" : entry.ref, entry.name)}
                  >
                    {defaultRef === entry.ref ? "★ Default" : "☆ Make default"}
                  </button>
                  {#if entry.source === "Saved"}
                    <button
                      type="button"
                      class="btn"
                      aria-expanded={editing === entry.ref}
                      aria-controls={editing === entry.ref ? `${uid}-edit` : undefined}
                      onclick={() => (editing = editing === entry.ref ? null : entry.ref)}
                    >
                      Edit
                    </button>
                  {/if}
                </div>
                {#if editing === entry.ref}
                  <div id={`${uid}-edit`}>
                    <PresetForm
                      title="Edit preset"
                      saveLabel="Save changes"
                      name={entry.name}
                      tags={entry.tags}
                      onsave={(name, tags) => saveEdit(entry, name, tags)}
                      oncancel={() => (editing = null)}
                      ondelete={() => remove(entry)}
                    />
                  </div>
                {/if}
              </div>
            {/if}
          </li>
        {:else}
          <li class="note">Nothing saved yet. Use Save current to keep your setup here.</li>
        {/each}
      </ul>
    </details>
  {:else}
    {#if terms}<p class="note">No effects match “{terms}”.</p>{/if}
  {/each}
</div>

<style>
  .body,
  .details {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .top,
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  input[type="search"] {
    flex: 1;
    min-width: 0;
    min-height: 40px;
    padding: 4px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  .note,
  small {
    color: var(--muted);
    font-size: 12.5px;
  }

  summary {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 40px;
    font-weight: 600;
    cursor: pointer;
  }

  .count {
    margin-left: auto;
    color: var(--muted);
    font-size: 12px;
  }

  .dot {
    width: 8px;
    height: 8px;
    background: var(--ok);
    border-radius: 50%;
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  /* As many columns as fit */
  .entries {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(300px, 100%), 1fr));
    align-items: start;
    gap: 6px 14px;
  }

  .entries > li {
    min-width: 0;
    container-type: inline-size;
  }

  /* The name comes first. A phone leaves the source to its label for screen readers */
  @media (max-width: 599.98px) {
    .apply .badge {
      display: none;
    }
  }

  @container (max-width: 360px) {
    .row:has(> .flash) .preview {
      width: 28px;
    }
  }

  li.active > .row .apply {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .apply {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 48px;
    padding: 6px 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .preview {
    flex: none;
    width: 56px;
    height: 14px;
    overflow: hidden;
    border-radius: 4px;
  }

  /* Twice as wide as its window, so that it can slide by transform */
  .preview i {
    display: block;
    width: 200%;
    height: 100%;
  }

  /* Nothing moves at rest: only under the pointer or focus, and on touch while pressed */
  .apply:is(:hover, :focus-visible, :active) .preview i {
    animation: slide 2s linear infinite alternate;
  }

  /* A finger leaves :hover behind on what it tapped last */
  @media (hover: none) {
    .apply:hover:not(:active, :focus-visible) .preview i {
      animation: none;
    }
  }

  @keyframes slide {
    to {
      transform: translateX(-50%);
    }
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  a.flash {
    display: inline-flex;
    align-items: center;
    min-height: 32px;
  }

  @media (pointer: coarse) {
    a.flash {
      min-height: 48px;
    }
  }

  .badge {
    padding: 1px 6px;
    border: 1px solid var(--line-2);
    border-radius: 999px;
    color: var(--muted);
    font-size: 11px;
  }

  .flash {
    color: var(--warn);
  }

  .tempo {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }

  .very-fast {
    background: var(--err);
  }

  .fast {
    background: var(--warn);
  }

  .medium {
    background: var(--accent);
  }

  .details {
    padding: 8px 10px;
  }

  .ranges li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
  }

  .ranges i {
    width: 22px;
    height: 10px;
    border-radius: 3px;
  }
</style>
