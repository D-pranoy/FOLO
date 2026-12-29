<!-- A panel that folds under its title. Which ones are folded is remembered per browser. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  import { isCollapsed, setCollapsed } from "../collapsed";
  import Panel from "./Panel.svelte";

  interface Props {
    title: string;
    /** The key it is remembered by, the studio's. */
    key: string;
    /** Folded until it is opened. */
    folded?: boolean;
    children: Snippet;
  }

  let { title, key, folded = false, children }: Props = $props();
  const body = $props.id();
  // svelte-ignore state_referenced_locally
  let collapsed = $state(isCollapsed(key, folded));

  function toggle(): void {
    collapsed = !collapsed;
    setCollapsed(key, collapsed);
  }

  /** Opens a folded card, for a link into it. */
  export function open(): void {
    if (collapsed) toggle();
  }
</script>

<Panel>
  <h2>
    <button type="button" aria-expanded={!collapsed} aria-controls={body} onclick={toggle}>
      <span>{title}</span>
      <span class="chevron" aria-hidden="true">▾</span>
    </button>
  </h2>
  <!-- Always there, for the button to point at -->
  <div id={body} class="body" hidden={collapsed}>
    {#if !collapsed}
      {@render children()}
    {/if}
  </div>
</Panel>

<style>
  /* Laid out as the panel lays out its own children */
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .body[hidden] {
    display: none;
  }

  h2 {
    font-size: 14px;
    font-weight: 650;
  }

  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    min-height: 32px;
    padding: 0;
    background: none;
    border: 0;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  .chevron {
    color: var(--muted);
  }

  button[aria-expanded="false"] .chevron {
    transform: rotate(-90deg);
  }

  @media (pointer: coarse) {
    button {
      min-height: 48px;
    }
  }
</style>
