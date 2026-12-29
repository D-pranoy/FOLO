<!--
  Runs a task wizard: which step it is at, kept in this browser until it is
  finished. "Finish later" keeps the place; opening the task again resumes it.
-->
<script lang="ts" generics="Id extends string">
  import type { Snippet } from "svelte";

  import type { TaskId, TaskStep } from "./tasks";
  import * as wizard from "./wizard";
  import Wizard from "./Wizard.svelte";

  interface Action {
    label: string;
    onclick: () => void;
    disabled?: boolean;
  }

  interface Props {
    task: TaskId;
    steps: readonly TaskStep<Id>[];
    /** The answers of a step. `forward` goes on, and from the last step out, to `next` if there is one. */
    answers: (step: Id, forward: (next?: TaskId) => void) => { primary?: Action; secondary?: Action };
    /** It is over: what was kept for it can go. */
    onfinish: () => void;
    /** Leaves it, finished or not. */
    onclose: (next?: TaskId) => void;
    problem?: string;
    children: Snippet<[Id, () => void]>;
  }

  let { task, steps, answers, onfinish, onclose, problem = "", children }: Props = $props();

  // A task is opened anew each time, so its name never changes here
  // svelte-ignore state_referenced_locally
  let progress = $state.raw(wizard.load(task, wizard.START));
  const step = $derived(wizard.current(steps, progress));
  const position = $derived(steps.indexOf(step));

  function move(change: typeof wizard.complete, next?: TaskId): void {
    const moved = change(steps, progress);
    if (moved.closed) {
      wizard.store(task, wizard.START);
      onfinish();
      onclose(next);
      return;
    }
    progress = moved;
    wizard.store(task, moved);
  }

  const forward = (next?: TaskId): void => move(wizard.complete, next);
  const answer = $derived(answers(step.id, forward));

  /** Starts over, as when what the steps were about is gone. */
  export function restart(): void {
    progress = wizard.START;
    wizard.store(task, progress);
  }
</script>

<Wizard
  title={step.title}
  step={position + 1}
  steps={steps.length}
  leave="Finish later"
  {...answer.primary ? { primary: answer.primary } : {}}
  {...answer.secondary ? { secondary: answer.secondary } : {}}
  {...position > 0 && !step.fixed ? { onback: () => move(wizard.back) } : {}}
  {...step.optional ? { onskip: () => move(wizard.skip) } : {}}
  onskipall={() => onclose()}
>
  {@render children(step.id, () => forward())}
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
</Wizard>

<style>
  .problem {
    color: var(--err-text);
  }
</style>
