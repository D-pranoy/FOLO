<!-- The task wizards a section offers; one that was left half way says so. -->
<script lang="ts">
  import type { Route } from "../logic/routes";
  import { BUILT } from "./registry";
  import { fits, taskHref, TASKS, type TaskId } from "./tasks";
  import * as wizard from "./wizard";

  let { section, role }: { section: Route; role: string | undefined } = $props();

  const offered = $derived(
    (Object.keys(TASKS) as TaskId[])
      .filter((id) => TASKS[id].section === section && BUILT[id] && fits(id, role))
      .map((id) => ({
        id,
        name: TASKS[id].name,
        started: wizard.halfway(wizard.load(TASKS[id].kept ?? id, wizard.START)),
      })),
  );
</script>

{#if offered.length}
  <nav aria-label="Step by step">
    {#each offered as { id, name, started } (id)}
      <a class="btn" href={taskHref(id)}>{started ? `Continue: ${name}` : `${name}, step by step`}</a>
    {/each}
  </nav>
{/if}

<style>
  nav {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  a {
    display: inline-flex;
    align-items: center;
    text-decoration: none;
  }
</style>
