<!--
  The token of a program that was just added, shown this once. It counts from
  the moment it is made, so nothing but the person may take it away.
-->
<script lang="ts">
  import Panel from "../components/Panel.svelte";
  import { endpoint, type IssuedToken } from "./ingest";

  interface Props {
    issued: IssuedToken;
    onhide: () => void;
  }

  let { issued, onhide }: Props = $props();

  let heading = $state<HTMLElement>();
  let field = $state<HTMLTextAreaElement>();
  let told = $state("");

  // The button that made it is further down
  $effect(() => heading?.scrollIntoView({ block: "nearest" }));

  async function copy(): Promise<void> {
    try {
      // Only secure pages have the clipboard; a controller on the LAN is plain HTTP
      await navigator.clipboard.writeText(issued.token);
      told = "Copied";
    } catch {
      field?.select();
      told = "Selected: copy it with your keyboard or the menu";
    }
  }
</script>

<Panel>
  <h2 bind:this={heading}>Token for <bdi>{issued.info.name}</bdi></h2>
  <p class="note">This token is shown only now. Treat it like a password.</p>
  <textarea bind:this={field} class="mono" aria-label="Ingest token" readonly rows="2" value={issued.token}></textarea>
  <button type="button" class="btn" onclick={() => void copy()}>Copy token</button>
  <p class="note" aria-live="polite">{told}</p>
  <p class="note">
    The program connects to <span class="mono">{endpoint(window.location, issued.info.kind === "local")}</span> and
    sends the token in the header <span class="mono">Authorization: Bearer</span>.
  </p>
  <button type="button" class="btn" onclick={onhide}>Done, hide the token</button>
</Panel>

<style>
  h2 {
    font-size: 14px;
    font-weight: 650;
    overflow-wrap: anywhere;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }

  textarea {
    width: 100%;
    padding: 8px 10px;
    background: var(--well);
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12px;
    word-break: break-all;
    resize: vertical;
  }

  button {
    align-self: flex-start;
  }
</style>
