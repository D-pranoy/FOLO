<!--
  Where Windows' privacy setting for screen capture is. The link opens a
  setting of the computer the browser runs on, so only that computer gets one.
-->
<script lang="ts">
  import { opensSettings } from "./screen";

  interface Props {
    /** An `ms-settings:` link, checked. */
    uri: string;
    /** The computer it is on; empty for the one FOLO runs on. */
    source?: string;
  }

  let { uri, source = "" }: Props = $props();
</script>

<p>
  On {source || "the computer FOLO runs on"}, open Settings, Privacy &amp; security, Screenshots and screen recording,
  and allow it.
</p>
{#if !source && opensSettings(navigator.userAgent, location.hostname)}
  <a class="btn" href={uri} rel="external">Open the Windows setting</a>
{/if}

<style>
  .btn {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    text-decoration: none;
  }
</style>
