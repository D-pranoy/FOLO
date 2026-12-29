<!--
  The other controllers of this browser, each a link to its own page
  (docs/architecture/ui.md#hosts-in-a-browser). Codes are pasted, not scanned:
  the camera needs a secure page.
-->
<script lang="ts">
  import { opened as opening } from "../a11y/focus";
  import CodePaste from "../codes/CodePaste.svelte";
  import { fingerprint, type Code } from "../codes/link";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Panel from "../components/Panel.svelte";
  import Row from "../components/Row.svelte";
  import { originOf } from "./address";
  import {
    addHost,
    firstAddress,
    lastAttempt,
    loadHosts,
    newAddresses,
    nextAddress,
    noteAttempt,
    opened,
    replaceHost,
    saveHosts,
    type Added,
    type Change,
    type Host,
  } from "./hosts";

  interface Props {
    /** The controller this page is from, once known. */
    own: { id: string; name: string } | null;
    open?: boolean;
  }

  let { own, open = $bindable(false) }: Props = $props();

  let hosts = $state.raw(loadHosts(location.hostname));
  // svelte-ignore state_referenced_locally
  let attempt = $state.raw(lastAttempt(hosts));
  let message = $state("");
  let failed = $state("");
  /** A code that would change a known controller's addresses, without its key. */
  let asking = $state.raw<Change | null>(null);
  /** A code is cleared from its field once it is read, and its key with it, taken or not. */
  let taken = $state(0);

  const tried = $derived(attempt && hosts.find(({ id }) => id === attempt?.id));
  const another = $derived(tried && attempt ? nextAddress(tried, attempt.address) : null);

  function keep(next: Host[]): void {
    hosts = next;
    failed = saveHosts(next) ? "" : "This browser keeps nothing for this page, so the list is gone when you leave it.";
  }

  function add(code: Code): void {
    if (code.kind !== "connect") return;
    taken++;
    // Another tab may have changed the list
    const added = addHost(loadHosts(location.hostname), code, location.hostname, own?.id);
    take(added, `Added ${code.name || "the controller"}. Its page asks for the key: paste the same code there.`);
  }

  function take(added: Added, done: string): void {
    message = failed = "";
    asking = added.change ?? null;
    if (added.problem) failed = added.problem;
    if (!added.hosts) return;
    keep(added.hosts);
    message = done;
  }

  function replace(change: Change): void {
    take(
      replaceHost(loadHosts(location.hostname), change),
      `${change.old.name || "The controller"} has the new addresses.`,
    );
  }

  function remove(host: Host): void {
    asking = null;
    keep(loadHosts(location.hostname).filter(({ id }) => id !== host.id));
    message = "";
  }

  /** Notes which link is followed; the browser does the rest. */
  function follow(id: string, address: string): void {
    keep(opened(loadHosts(location.hostname), { id, address }));
    noteAttempt({ id, address });
  }

  function settle(): void {
    noteAttempt(null);
    attempt = null;
  }
</script>

<!-- Coming back, the page may be as it was left rather than loaded again -->
<svelte:window
  onpageshow={() => {
    hosts = loadHosts(location.hostname);
    attempt = lastAttempt(hosts);
  }}
/>

{#snippet link(host: Host, address: string, text: string, about?: string)}
  {const origin = $derived(originOf(address))}
  {#if origin}
    <a
      class="btn"
      href="{origin}/"
      rel="noreferrer"
      aria-label={about}
      onclick={() => follow(host.id, address)}
      onauxclick={(event) => event.button === 1 && follow(host.id, address)}
    >
      {text}
    </a>
  {/if}
{/snippet}

{#if tried && attempt}
  <div class="again" role="status">
    <p>
      Did <bdi>{tried.name || "the controller"}</bdi> not open at <span class="mono">{attempt.address}</span>?
      {#if !another}Check that it is on, and that this device is on the same network.{/if}
    </p>
    {#if another}{@render link(tried, another, `Try ${another}`)}{/if}
    <button type="button" class="btn" onclick={settle}>Dismiss</button>
  </div>
{/if}

{#if open}
  <div id="controllers" {@attach opening(".list", () => (open = false))}>
    <!-- The focus goes to the list, so that no field opens an on-screen keyboard -->
    <div class="list" role="group" aria-label="Controllers" tabindex="-1">
      <Panel title="Controllers">
        {#if own}
          <Row selected>
            <span class="grow">
              <bdi>{own.name}</bdi>
              <span class="note">This page, <span class="mono">{fingerprint(own.id)}</span></span>
            </span>
          </Row>
        {/if}
        {#each hosts as host (host.id)}
          <Row>
            <span class="grow">
              <bdi>{host.name || "Unnamed controller"}</bdi>
              <span class="note mono">{fingerprint(host.id)}</span>
              <span class="note mono">{host.addresses.join(", ")}</span>
            </span>
            {@render link(host, firstAddress(host), "Open", `Open ${host.name} at ${firstAddress(host)}`)}
            <ConfirmButton label="Remove" confirm="Remove it?" about={host.name} onconfirm={() => remove(host)} />
          </Row>
        {/each}
        <h3 class="section-label">Add a controller</h3>
        <p class="note">
          On the other controller, open System and add a device. Then paste the link here. Add only codes you made
          yourself.
        </p>
        {#key taken}
          <CodePaste kind="connect" action="Add" oncode={add} />
        {/key}
        {#if asking}
          {const change = $derived(asking)}
          <div class="change" role="alert">
            <p>
              This code gives <bdi>{change.old.name || "a controller you know"}</bdi> other addresses. Nothing in a code proves
              that it comes from that controller: a false address can lead to a copy of its page that takes your key.
            </p>
            <dl>
              <dt>Now</dt>
              <dd class="mono">{change.old.addresses.join(", ")}</dd>
              <dt>In the code</dt>
              <dd class="mono">{change.next.addresses.join(", ")}</dd>
              {#if newAddresses(change).length}
                <dt>Not known before</dt>
                <dd class="mono warning">{newAddresses(change).join(", ")}</dd>
              {/if}
            </dl>
            <p>Replace them only if you made this code yourself, on that controller.</p>
            <div class="choices">
              <button type="button" class="btn" onclick={() => (asking = null)}>Keep the old ones</button>
              <button type="button" class="btn danger" onclick={() => replace(change)}>Replace the addresses</button>
            </div>
          </div>
        {/if}
        {#if message}<p class="note" role="status">{message}</p>{/if}
        {#if failed}<p class="warning" role="alert">{failed}</p>{/if}
        <p class="note">The list stays in this browser, for this controller's page. Keys aren't kept in it.</p>
      </Panel>
    </div>
  </div>
{/if}

<style>
  .again {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
    padding: 10px 14px;
    background: var(--panel-2);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-row);
    font-size: 13px;
  }

  .again p {
    flex: 1;
    min-width: 220px;
    overflow-wrap: anywhere;
  }

  .change {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    border: 1px solid var(--warn);
    border-radius: var(--radius-row);
    font-size: 13px;
  }

  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 4px 12px;
    margin: 0;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .grow {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  a {
    display: inline-flex;
    align-items: center;
    text-decoration: none;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
