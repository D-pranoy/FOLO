<!--
  The frame of a wizard (docs/architecture/ui.md#wizards): one decision per
  screen, with a large primary button. What is left out isn't offered.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  import { rescueFocus } from "../a11y/focus";
  import Panel from "../components/Panel.svelte";

  interface Action {
    label: string;
    onclick: () => void;
    disabled?: boolean;
  }

  interface Props {
    title: string;
    /** This step's number, from 1, and how many there are. */
    step: number;
    steps: number;
    primary?: Action;
    secondary?: Action;
    onback?: () => void;
    /** A step people look for again, from any other. */
    find?: Action;
    /** Leaves this decision for later. */
    onskip?: () => void;
    /** What leaving it is called. */
    skip?: string;
    /** Leaves the whole wizard for later. */
    onskipall?: () => void;
    /** What leaving the whole wizard is called. */
    leave?: string;
    children: Snippet;
  }

  let {
    title,
    step,
    steps,
    primary,
    secondary,
    onback,
    find,
    onskip,
    skip = "Skip this step",
    onskipall,
    leave = "Skip setup",
    children,
  }: Props = $props();
  let heading = $state<HTMLHeadingElement>();
  let frame: HTMLElement | undefined;

  // Each new step starts at its title, for keyboards and screen readers
  $effect(() => {
    void title;
    heading?.focus();
    // One that opens above what was pressed: WebKit doesn't always follow the focus
    heading?.scrollIntoView({ block: "nearest" });
  });

  // The button that was pressed may go within a step, as while a bridge is asked
  $effect.pre(() => {
    void [primary, secondary, onback, onskip];
    if (frame?.contains(document.activeElement)) void rescueFocus();
  });

  /** Unavailable, but still focusable: a disabled button would drop the focus it has. */
  const press = (action: Action): void => {
    if (!action.disabled) action.onclick();
  };
</script>

<div class="wizard" bind:this={frame}>
  <Panel>
    <p class="section-label">Step {step} of {steps}</p>
    <h2 bind:this={heading} data-page-start tabindex="-1">{title}</h2>
    <div class="body">
      {@render children()}
    </div>
    <div class="answers">
      {#if primary}
        <button type="button" class="btn primary" aria-disabled={!!primary.disabled} onclick={() => press(primary)}>
          {primary.label}
        </button>
      {/if}
      {#if secondary}
        <button type="button" class="btn" aria-disabled={!!secondary.disabled} onclick={() => press(secondary)}>
          {secondary.label}
        </button>
      {/if}
    </div>
    {#if onback || find || onskip || onskipall}
      <div class="ways">
        {#if onback}<button type="button" class="btn" onclick={onback}>Back</button>{/if}
        {#if find}<button type="button" class="btn" onclick={find.onclick}>{find.label}</button>{/if}
        <span></span>
        {#if onskip}<button type="button" class="btn" onclick={onskip}>{skip}</button>{/if}
        {#if onskipall}<button type="button" class="btn" onclick={onskipall}>{leave}</button>{/if}
      </div>
    {/if}
  </Panel>
</div>

<style>
  .wizard {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 480px;
    margin: 0 auto;
  }

  h2 {
    font-size: 20px;
    font-weight: 650;
  }

  .body,
  .answers {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .body {
    margin: 12px 0 16px;
  }

  .answers .btn {
    min-height: 48px;
    font-size: 14px;
  }

  .primary {
    background: color-mix(in srgb, var(--accent) 28%, transparent);
    border-color: var(--accent);
    font-weight: 650;
  }

  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }

  .ways span {
    flex: 1;
  }
</style>
