<!--
  The first run of a controller, a source or a client (RB-11 step 10). It shows
  nothing once finished or skipped; `resume()` opens it again. Keep it mounted:
  it also carries the flash limiter choice to zones made later.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  import CodePaste from "../codes/CodePaste.svelte";
  import type { ConnectCode } from "../codes/link";
  import Ask from "../sources/Ask.svelte";
  import Fingerprint from "../sources/Fingerprint.svelte";
  import type { AskedHere } from "../sources/requests";
  import type { Session } from "../stores/session";
  import FirstRunPage, { hasPage } from "./FirstRunPage.svelte";
  import { FLOWS, type Flow, type StepId } from "./flows";
  import { limitAll, limitZones, NO_CHOICE, noted, owed, present, type Choice } from "./limiter";
  import { WARNING_TEXT, WARNING_TITLE } from "./warning";
  import Wizard from "./Wizard.svelte";
  import * as wizard from "./wizard";

  interface Props {
    session: Session;
    /** By default the node's role; a client's shell says `client`. */
    flow?: Flow;
    /** The pages that do a step's work, in place of its text. */
    pages?: Partial<Record<StepId, Snippet>>;
    /** A client keeps the controller it was given. */
    onhost?: (code: ConnectCode) => void;
    /** Finished, or left for later. */
    onclose?: () => void;
    /** Whether it is showing, for the page to make room. */
    open?: boolean;
    /** Whether the photosensitivity warning is answered: nothing may light a light before (ADR-0033 D4). */
    warned?: boolean;
    /** Shows nothing for now: a task wizard is open over it. */
    paused?: boolean;
  }

  let {
    session,
    flow,
    pages = {},
    onhost,
    onclose,
    open = $bindable(false),
    warned = $bindable(false),
    paused = false,
  }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { app, zones } = session;

  const which = $derived(flow ?? $app.info?.role);
  const steps = $derived(which ? FLOWS[which] : []);

  // What has changed since the page loaded; the rest is read from storage
  let changed = $state.raw<Partial<Record<Flow, wizard.Progress>>>({});
  const progress = $derived(which ? wizard.due(steps, changed[which] ?? wizard.load(which, wizard.START)) : undefined);
  const step = $derived(progress && !progress.closed ? wizard.current(steps, progress) : undefined);
  const position = $derived(step ? steps.indexOf(step) : 0);
  const page = $derived(step ? pages[step.id] : undefined);

  $effect(() => {
    open = !!step;
    warned = !!progress && !wizard.owes(steps, progress);
  });

  function move(change: (s: typeof steps, p: wizard.Progress) => wizard.Progress): void {
    if (!which || !progress) return;
    const next = change(steps, progress);
    if (next === progress) return;
    changed = { ...changed, [which]: next };
    wizard.store(which, next);
    problem = "";
    if (next.closed && !progress.closed) onclose?.();
  }
  const forward = (): void => move(wizard.complete);

  export function resume(): void {
    move(wizard.resume);
  }

  let problem = $state("");
  let busy = $state(false);

  async function attempt(action: () => Promise<void>): Promise<void> {
    busy = true;
    problem = "";
    try {
      await action();
    } catch (cause) {
      problem = cause instanceof Error ? cause.message : String(cause);
    } finally {
      busy = false;
    }
  }

  // The flash limiter choice, kept by this browser
  let choice = $state.raw(wizard.load("limiter", NO_CHOICE));
  const doc = $derived($zones.doc);
  const waiting = $derived(doc ? owed(doc.zones, choice) : []);
  let limiting = false;
  /** The node refused it for the key's scope: asking again would go on for ever. */
  let barred = false;

  function keep(next: Choice): void {
    choice = next;
    wizard.store("limiter", next);
  }

  $effect(() => {
    if (doc) {
      const kept = present(choice, doc.zones);
      if (kept !== choice) keep(kept);
    }
  });

  async function limit(ids: string[]): Promise<void> {
    limiting = true;
    try {
      if (await limitZones(zones, ids)) keep(noted(choice, ids));
      else barred = zones.saveState !== "failed";
    } finally {
      limiting = false;
    }
  }

  $effect(() => {
    // A failed save waits for the session's retry, or this would loop
    // A client may lack the scope: the controller's own flow made the choice
    if (waiting.length && !limiting && !barred && which !== "client" && $zones.save !== "failed") void limit(waiting);
  });

  function turnOn(): void {
    void attempt(async () => {
      keep({ on: true, zones: choice.zones });
      const ids = await limitAll(zones);
      if (!ids) throw new Error("The flash limiter couldn't be saved. Try again.");
      keep(noted(choice, ids));
      forward();
    });
  }

  // Takes an earlier choice back, so zones made later keep their default
  function without(): void {
    keep(NO_CHOICE);
    forward();
  }

  let joined = $state("");
  // Without an invite: the source asks, and a code is compared (ADR-0045)
  let withoutInvite = $state(wizard.load("ask", { on: false }).on);
  // Kept, so that a reload shows the request that is open
  function ask(on: boolean): void {
    withoutInvite = on;
    wizard.store("ask", { on });
  }
  let asked = $state.raw<AskedHere | null>(null);
  // It only lets the setup go on: how it came to it, and how to undo it, stays Ask's to say
  const paired = $derived(asked?.state === "connected");

  function join(code: string): void {
    void attempt(async () => {
      const result = await session.client.post("/system/join", { body: { code } });
      if (!result || result.state === "rejected") {
        throw new Error("The controller refused the invite. Make a new one there.");
      }
      joined =
        result.state === "connected"
          ? `Connected to ${result.controller.name}.`
          : `Still connecting to ${result.controller.name}; it keeps trying.`;
    });
  }

  const primary = $derived.by(() => {
    if (!step) return undefined;
    if (step.id === "warning") {
      // Only a controller has zones of its own
      return which === "controller"
        ? { label: "Turn on the flash limiter for all zones", onclick: turnOn, disabled: busy || !doc }
        : { label: "Continue", onclick: forward };
    }
    if (step.id === "join" && !joined && !paired && !pages.join) return undefined;
    if (step.id === "connect" && !pages.connect) return undefined;
    const label = step.id === "welcome" ? "Start" : step.id === "done" ? "Finish" : "Continue";
    return { label, onclick: forward };
  });

  // Turned on before, in every zone there is, and only read again: going on
  // takes nothing back, also in a setup that starts over
  const kept = $derived(choice.on && !waiting.length && !problem);
  const secondary = $derived(
    step?.id === "warning" && which === "controller"
      ? kept
        ? { label: "Continue", onclick: forward, disabled: busy }
        : { label: "Continue without it", onclick: without, disabled: busy }
      : undefined,
  );
  // Answered or passed over, the warning and its limiter button stay one press away
  const warning = $derived(steps.find((s) => s.id === "warning"));
  const find = $derived(
    warning && step && step !== warning && warned
      ? { label: warning.title, onclick: () => move((s, p) => wizard.goTo(s, p, warning.id)) }
      : undefined,
  );
  const skippable = $derived(
    !!step && !step.required && step.id !== "done" && !(step.id === "join" && (joined || paired)),
  );
</script>

{#if step && !paused}
  <Wizard
    title={step.title}
    step={position + 1}
    steps={steps.length}
    {...primary ? { primary } : {}}
    {...secondary ? { secondary } : {}}
    {...position > 0 ? { onback: () => move(wizard.back) } : {}}
    {...find ? { find } : {}}
    {...skippable ? { onskip: () => move(wizard.skip) } : {}}
    {...step.id !== "done" && !step.required ? { onskipall: () => move(wizard.skipAll) } : {}}
  >
    {#if step.id === "warning"}
      <p class="warning"><strong>{WARNING_TITLE}</strong> {WARNING_TEXT}</p>
      {#if which !== "controller"}
        <p>The flash limiter is in the controller's Settings.</p>
      {:else if kept}
        <p>You turned the flash limiter on here before, and new zones get it too.</p>
        <button type="button" class="btn" disabled={busy} onclick={without}>Don't turn it on in new zones</button>
      {/if}
    {:else}
      {#if step.text}<p>{step.text}</p>{/if}
      {#if page}
        {@render page()}
      {:else if hasPage(step.id)}
        <FirstRunPage {session} page={step.id} />
      {:else if step.id === "join"}
        {#if $app.info}
          <p>This computer's fingerprint, as the controller shows it:</p>
          <Fingerprint id={$app.info.id} />
        {/if}
        {#if joined}
          <p role="status">{joined}</p>
        {:else if withoutInvite}
          <Ask {session} bind:asked />
          {#if !paired}
            <button type="button" class="btn" onclick={() => ask(false)}>I have an invite</button>
          {/if}
        {:else}
          <p>On the controller, open Sources and create an invite. Paste it here.</p>
          <CodePaste kind="join" action="Join" {busy} oncode={(code) => code.kind === "join" && join(code.code)} />
          <button type="button" class="btn" onclick={() => ask(true)}>Ask without an invite</button>
        {/if}
      {:else if step.id === "connect"}
        <CodePaste
          kind="connect"
          action="Connect"
          oncode={(code) => {
            if (code.kind !== "connect") return;
            onhost?.(code);
            forward();
          }}
        />
      {/if}
    {/if}
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  </Wizard>
{/if}

<style>
  .warning {
    color: var(--warn);
  }

  .problem {
    color: var(--err-text);
  }
</style>
