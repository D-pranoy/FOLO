<!--
  The first run of a controller, a source or a client (RB-11 step 10). It shows
  nothing once finished or skipped; `resume()` opens it again. On a controller
  the node keeps the answer to the photosensitivity warning (ADR-0049): while
  there is none, this opens at the warning.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  import CodeCard from "../codes/CodeCard.svelte";
  import CodePaste from "../codes/CodePaste.svelte";
  import type { ConnectCode } from "../codes/link";
  import Panel from "../components/Panel.svelte";
  import { ApiError } from "../api/client";
  import type { Session } from "../stores/session";
  import { FLOWS, type Flow, type StepId } from "./flows";
  import { WARNING_TEXT, WARNING_TITLE, withAnswer } from "./warning";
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
    /** Whether it has the page to itself: while it is showing, and while a controller's warning isn't answered. */
    open?: boolean;
    /** The unanswered warning was left to an admin; `review()` shows it again. */
    left?: boolean;
  }

  let {
    session,
    flow,
    pages = {},
    onhost,
    onclose,
    open = $bindable(false),
    left = $bindable(false),
  }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { app } = session;

  const which = $derived(flow ?? $app.info?.role);
  const steps = $derived(which ? FLOWS[which] : []);

  // What has changed since the page loaded; the rest is read from storage
  let changed = $state.raw<Partial<Record<Flow, wizard.Progress>>>({});
  const answered = $derived(!!$app.flashWarning?.answered);
  const progress = $derived.by(() => {
    if (!which) return undefined;
    const kept = changed[which] ?? wizard.load(which, wizard.START);
    // Only a controller drives lights, so only its warning is the node's to keep
    return which === "controller" ? withAnswer(kept, answered) : kept;
  });
  // Leaving the warning answers nothing: it lasts until someone has answered, or
  // the page is loaded again, and nothing else opens meanwhile
  const owing = $derived(which === "controller" && !answered);
  const waiting = $derived(left && owing);
  const step = $derived(progress && !progress.closed && !waiting ? wizard.current(steps, progress) : undefined);
  const position = $derived(step ? steps.indexOf(step) : 0);
  const page = $derived(step ? pages[step.id] : undefined);

  $effect(() => {
    open = !!step || owing;
  });

  function move(change: (s: typeof steps, p: wizard.Progress) => wizard.Progress, from = progress): void {
    if (!which || !from) return;
    const next = change(steps, from);
    if (next === from) return;
    changed = { ...changed, [which]: next };
    wizard.store(which, next);
    problem = "";
    if (next.closed && !from.closed) onclose?.();
  }
  const forward = (): void => move(wizard.complete);

  export function resume(): void {
    left = false;
    move(wizard.resume);
  }

  /** Shows the unanswered warning again to someone who left it. */
  export function review(): void {
    left = false;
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

  // The answer goes to the node, which holds its light output until then
  let refused = $state(false);
  function answer(limiter: boolean): void {
    // As it is before the answer closes the way it was shown
    const from = progress;
    void attempt(async () => {
      try {
        await session.answerWarning(limiter);
      } catch (cause) {
        if (!(cause instanceof ApiError && cause.code === "insufficient_scope")) throw cause;
        refused = true;
        throw new Error("Only someone with an admin key can answer this.", { cause });
      }
      refused = false;
      move(wizard.complete, from);
    });
  }

  function leave(): void {
    left = true;
  }

  const LIMIT = "Turn on the flash limiter for all zones";
  const limited = $derived(!!$app.flashWarning?.limiter);

  let invite = $state("");
  function createInvite(): void {
    void attempt(async () => {
      invite = (await session.client.post("/sources/invites", { body: {} }))?.code ?? "";
    });
  }

  let joined = $state("");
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
      return which === "controller" && !answered
        ? { label: LIMIT, onclick: () => answer(true), disabled: busy }
        : { label: "Continue", onclick: forward };
    }
    if (step.id === "join" && !joined && !pages.join) return undefined;
    if (step.id === "connect" && !pages.connect) return undefined;
    if (step.id === "add" && !pages.add && !invite) {
      return { label: "Create an invite", onclick: createInvite, disabled: busy };
    }
    const label = step.id === "welcome" ? "Start" : step.id === "done" ? "Finish" : "Continue";
    return { label, onclick: forward };
  });

  const secondary = $derived.by(() => {
    if (step?.id !== "warning" || which !== "controller") return undefined;
    if (refused) return { label: "Leave it to an admin", onclick: leave };
    if (!answered) return { label: "Continue without it", onclick: () => answer(false), disabled: busy };
    // Gone back to: the choice can be changed, and no zone loses its limiter
    return limited
      ? { label: "Don't turn it on in new zones", onclick: () => answer(false), disabled: busy }
      : { label: LIMIT, onclick: () => answer(true), disabled: busy };
  });
  const skippable = $derived(!!step && !step.required && step.id !== "done" && !(step.id === "join" && joined));
</script>

{#if waiting}
  <Panel title="Waiting for an admin">
    <p>
      Someone with an admin key has to answer the warning, here or in their own browser. This page goes on by itself
      once they have.
    </p>
  </Panel>
{:else if step}
  <Wizard
    title={step.title}
    step={position + 1}
    steps={steps.length}
    {...primary ? { primary } : {}}
    {...secondary ? { secondary } : {}}
    {...position > 0 ? { onback: () => move(wizard.back) } : {}}
    {...skippable ? { onskip: () => move(wizard.skip) } : {}}
    {...step.id !== "done" && !step.required ? { onskipall: () => move(wizard.skipAll) } : {}}
  >
    {#if step.id === "warning"}
      <p class="warning"><strong>{WARNING_TITLE}</strong> {WARNING_TEXT}</p>
      {#if which !== "controller"}
        <p>The flash limiter is in the controller's Settings.</p>
      {:else if answered}
        <p>
          {limited
            ? "The flash limiter was turned on for all zones, and new zones get it too."
            : "This was answered without turning on the flash limiter."}
        </p>
      {/if}
    {:else}
      {#if step.text}<p>{step.text}</p>{/if}
      {#if page}
        {@render page()}
      {:else if step.id === "add" && invite}
        <CodeCard label="Invite for a source" code={invite} />
        <p>Paste it on the other computer within 10 minutes. It works once.</p>
      {:else if step.id === "join"}
        {#if joined}
          <p role="status">{joined}</p>
        {:else}
          <CodePaste kind="join" action="Join" {busy} oncode={(code) => code.kind === "join" && join(code.code)} />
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
