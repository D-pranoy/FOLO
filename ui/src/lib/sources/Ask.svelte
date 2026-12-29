<!--
  On a source: ask a controller to let this computer in without an invite, and
  confirm the code (ADR-0045). It asks once for each press of the button. The
  node takes all of this from its own browser only.
-->
<script lang="ts">
  import { ApiError } from "../api/client";
  import { holdFocus } from "../a11y/focus";
  import { fingerprint, isAddress } from "../codes/link";
  import type { Session } from "../stores/session";
  import CompareCodes from "./CompareCodes.svelte";
  import Release from "./Release.svelte";
  import { followAsked, isKey, isOpen, repeat, timeLeft, type AskedHere, type Controller } from "./requests";
  import Fingerprint from "./Fingerprint.svelte";
  import { findControllers, whyNotFound, type Search } from "./found";
  import Stranger from "./Stranger.svelte";
  import { words } from "./words";

  interface Props {
    session: Session;
    /** What it shows now, for a page around it. */
    asked?: AskedHere | null;
  }

  let { session, asked = $bindable(null) }: Props = $props();

  const POLL_MS = 1000;

  /** The open request, or the form to make one: what a pressed button goes from. */
  let place = $state<HTMLElement>();

  let failed = $state("");
  let busy = $state(false);
  let asking = $state(false);
  /** The person here said that the codes differ. */
  let differed = $state(false);
  /** A cancel came too late: both sides had said yes. */
  let late = $state(false);
  /** Some of the asked controller's claimed addresses were left out of the search's answer. */
  let cut = $state(false);
  let now = $state(Date.now());
  let manual = $state({ address: "", public_key: "" });
  let found = $state.raw<Search | null>(null);
  let searching = $state(false);

  const open = $derived(isOpen(asked));
  const fits = $derived(isAddress(manual.address.trim()) && isKey(manual.public_key.trim()));

  function told(cause: unknown): string {
    if (!(cause instanceof ApiError)) return (cause as Error).message;
    if (cause.code === "loopback_only") return "Open this page on the computer that is joining.";
    if (cause.code === "already_paired") return "This computer has a controller already, or an invite it is trying.";
    if (cause.code === "request_open") return "A request was open already. Cancel it to make another one.";
    return cause.message;
  }

  /** Each answer's turn, so that an older one changes nothing. */
  let turn = 0;

  async function read(): Promise<void> {
    const mine = ++turn;
    let answer: AskedHere | null;
    try {
      answer = await session.client.get("/system/join-request");
    } catch (cause) {
      // Without an answer the last state stays: the node may only be busy
      if (!(cause instanceof ApiError && cause.status === 404)) {
        if (mine === turn && !(cause instanceof ApiError && !cause.status)) failed = told(cause);
        return;
      }
      answer = null;
    }
    if (mine !== turn) return;
    asked = followAsked(asked, answer);
    // A code came from the right address: what was left out doesn't matter any more
    if (asked?.verification_code) cut = false;
    now = Date.now();
  }

  // Once on opening, for a request made before; then only while one is open
  let first = true;
  $effect(() => {
    if (!first && !open) return;
    first = false;
    const reader = repeat(read, () => POLL_MS);
    if (!open) reader.stop();
    return reader.stop;
  });

  /** Once for each press: the node never searches by itself (ADR-0058 D1). */
  async function look(): Promise<void> {
    const rescue = holdFocus();
    searching = true;
    failed = "";
    // The new rows come in another order: none may take an old one's place under a pointer
    found = null;
    try {
      found = await findControllers(session.client);
    } catch (cause) {
      found = null;
      failed = whyNotFound(cause);
    }
    searching = false;
    void rescue();
  }

  async function ask(controller: Controller, more = false): Promise<void> {
    const rescue = holdFocus();
    asking = true;
    failed = "";
    differed = late = false;
    cut = more;
    // The answer takes up to 10 s, and until then it can be cancelled
    const early = setTimeout(() => void read().then(() => asked && rescue(() => place)), 500);
    const { address, addresses, public_key, name } = controller;
    try {
      // A name with nothing left to show of it isn't kept as the controller's either
      const body = {
        address,
        public_key,
        // Also when empty: with the field the node takes the address for a found one, and
        // dials it only inside the LAN; without it, for one that a person typed (ADR-0058)
        ...(addresses ? { addresses } : {}),
        ...(name && words(name) ? { name } : {}),
      };
      await session.client.post("/system/join-request", { body });
    } catch (cause) {
      failed = told(cause);
    }
    clearTimeout(early);
    await read();
    asking = false;
    void rescue(() => place);
  }

  /** Clears an ended request away, but not an open one that another window made. */
  async function again(): Promise<void> {
    const rescue = holdFocus();
    const before = asked?.controller.id;
    asked = null;
    await read();
    const current = asked as AskedHere | null;
    // What was said of the one before isn't about another controller
    if (current?.controller.id !== before) late = differed = false;
    // One that was paired after all is what there is to see
    if (current && !isOpen(current) && current.state !== "connected") await cancel();
    void rescue(() => place);
  }

  async function confirm(code: string): Promise<void> {
    const rescue = holdFocus();
    busy = true;
    failed = "";
    try {
      await session.client.post("/system/join-request/confirm", { body: { verification_code: code } });
    } catch (cause) {
      failed = told(cause);
    }
    await read();
    busy = false;
    void rescue(() => place);
  }

  async function cancel(differ = false): Promise<void> {
    const rescue = holdFocus();
    busy = true;
    failed = "";
    try {
      await session.client.delete("/system/join-request");
    } catch (cause) {
      if (cause instanceof ApiError && cause.code === "already_paired") {
        // The controller is this source's owner, or is being stored as it
        late = true;
        differed = differ;
        await read();
        busy = false;
        return;
      }
      // Gone already is what was wanted
      if (!(cause instanceof ApiError && cause.status === 404)) {
        failed = `Couldn't cancel it: ${told(cause)}`;
        busy = false;
        return;
      }
    }
    turn++;
    asked = null;
    differed = differ;
    busy = false;
    void rescue(() => place);
  }
</script>

{#if asked}
  <div class="asked" role="group" aria-label="Request to join" tabindex="-1" bind:this={place}>
    <Fingerprint id={asked.controller.id} />
    {#if asked.state === "connecting"}
      <p role="status">Asking. The code comes as soon as the controller answers.</p>
    {:else if asked.state === "pending" && asked.verification_code}
      <CompareCodes
        code={asked.verification_code}
        where="the controller, under Sources, Requests"
        refuse="The codes differ"
        confirm="The codes match"
        {busy}
        onrefuse={() => void cancel(true)}
        onconfirm={(code) => void confirm(code)}
      />
    {:else if asked.state === "confirmed"}
      <p class="mono" role="status">
        {asked.verification_code?.slice(0, 3)}
        {asked.verification_code?.slice(3)}: confirmed here. {late
          ? "It is too late to cancel: the controller has approved it too."
          : "Now approve it on the controller."}
      </p>
    {:else if asked.state === "connected"}
      {#if late}
        <p class="warning" role="alert">
          Too late to cancel: that controller owns this computer now.
          {#if differed}You said that the codes differ, so someone may be between the two computers. Release it.{/if}
        </p>
      {:else}
        <p role="status">Paired. This computer now belongs to that controller.</p>
      {/if}
      <Release />
    {:else if asked.state === "rejected"}
      <p role="status">
        The controller rejected the request: someone there said no, or it takes no more requests for now. An invite
        works at any time.
      </p>
    {:else if asked.state === "failed"}
      <p role="status">
        The request ended: {asked.message ?? "no reason given"}.
        {asked.unknown ? "Press Ask again to see what became of it." : "This computer isn't paired."}
      </p>
      {#if cut}
        <p>
          More addresses were claimed for it than this list holds, so the right one may be missing. Type its address and
          public key, or use an invite.
        </p>
      {/if}
    {/if}
    <Stranger name={asked.controller.name} />
    {#if open}
      {#if asked.expires}<p class="note">{timeLeft(asked.expires, now)}.</p>{/if}
      <button type="button" class="btn" disabled={busy} onclick={() => void cancel()}>Cancel the request</button>
    {:else if asked.state !== "connected"}
      <button type="button" class="btn" disabled={busy} onclick={() => void again()}>Ask again</button>
    {/if}
  </div>
{:else}
  {#if differed}
    <p class="warning" role="alert">
      The request was stopped and nothing was paired. Someone may be between the two computers. Use an invite instead.
    </p>
  {/if}
  <button type="button" class="btn" disabled={searching} onclick={() => void look()}>
    {searching ? "Looking…" : found ? "Look again" : "Look for controllers"}
  </button>
  <div role="status">
    {#if found?.controllers.length}
      <p>
        Pick the fingerprint that the controller itself shows, under Sources, This controller. Anyone on the network can
        use any name. Then compare the code: only that is the proof.
      </p>
    {:else if found}
      <p>No controller answered. Type its address and public key, or use an invite.</p>
    {/if}
    {#if found?.more}<p>Too many answered, so one may be missing here. An invite works without this list.</p>{/if}
  </div>
  {#each found?.controllers ?? [] as controller (controller.id)}
    <div class="found" role="group" aria-label={`Computer ${fingerprint(controller.id)}`}>
      <div class="who">
        <Fingerprint id={controller.id} />
        <Stranger name={controller.ask.name ?? ""} />
        {#if controller.more}
          <p class="note">Too many addresses were claimed for it: some are left out, so asking it may fail.</p>
        {/if}
      </div>
      <button
        type="button"
        class="btn"
        aria-label={`Ask ${fingerprint(controller.id)} to join`}
        disabled={asking}
        onclick={() => void ask(controller.ask, controller.more)}
      >
        Ask to join
      </button>
    </div>
  {/each}
  <form
    aria-label="Ask a controller"
    tabindex="-1"
    bind:this={place}
    onsubmit={(event) => {
      event.preventDefault();
      if (fits) void ask({ address: manual.address.trim(), public_key: manual.public_key.trim() });
    }}
  >
    <label>
      <span class="note">Controller's address</span>
      <input
        class="mono"
        placeholder="folo.local:8777"
        autocomplete="off"
        spellcheck="false"
        bind:value={manual.address}
      />
    </label>
    <label>
      <span class="note">Controller's public key</span>
      <input class="mono" autocomplete="off" spellcheck="false" bind:value={manual.public_key} />
    </label>
    <button type="submit" class="btn" disabled={!fits || asking}>{asking ? "Asking…" : "Ask to join"}</button>
  </form>
{/if}
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
  .asked {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }

  .found {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 48px;
  }

  .who {
    flex: 1;
    min-width: 0;
  }

  form,
  label {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  input {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12.5px;
  }

  .btn {
    align-self: flex-start;
  }

  @media (pointer: coarse) {
    input {
      min-height: 48px;
    }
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
