<!--
  What a zone that shows a screen has to say: protected content is on it, or
  Windows' privacy setting refuses capture. Shows nothing otherwise.
-->
<script lang="ts">
  import type { Zone } from "../../api/types";
  import { LOCAL, sourceName } from "../../sources/sources";
  import type { Session } from "../../stores/session";
  import { watchSource } from "../../stores/topics";
  import PrivacySetting from "./PrivacySetting.svelte";
  import { screenSources, zoneNotice } from "./screen";

  interface Props {
    session: Session;
    zone: Zone;
  }

  let { session, zone }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { live, show, sources } = session;

  // As text, so that an edit that leaves them as they are asks for nothing again
  const watched = $derived($show.doc && zone.active ? screenSources(zone, $show.doc).join("\n") : "");
  $effect(() => {
    const stops = watched
      .split("\n")
      .filter(Boolean)
      .map((id) => watchSource(session, id, ["input"]));
    return () => stops.forEach((stop) => stop());
  });

  const notice = $derived($show.doc ? zoneNotice(zone, $show.doc, $live.status) : undefined);
  const name = $derived(notice ? sourceName($sources.doc?.sources ?? [], notice.source) : "");
</script>

<!-- There before it says anything, so that screen readers notice when it does -->
<div role="status">
  {#if notice?.kind === "protected"}
    <p class="banner">
      <strong>Protected content.</strong>
      {name} is showing video that can't be captured, so {zone.name} can't follow it. It goes on by itself once other content
      is on the screen.
    </p>
  {:else if notice?.settings}
    <div class="banner">
      <p><strong>Screen capture isn't allowed.</strong> {zone.name} can't follow the screen.</p>
      <PrivacySetting uri={notice.settings} source={notice.source === LOCAL ? "" : name} />
    </div>
  {/if}
</div>

<style>
  /* Takes no gap in a column while it says nothing, but stays there for screen readers */
  div[role="status"]:empty {
    position: absolute;
  }

  .banner {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    background: var(--panel-2);
    border: 1px solid var(--warn);
    border-radius: var(--radius-row);
  }

  p.banner {
    display: block;
  }
</style>
