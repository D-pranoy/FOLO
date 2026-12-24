<!-- For a control key: what this page can't change, and how to get further. -->
<script lang="ts">
  interface Props {
    onsignout: () => void;
  }

  let { onsignout }: Props = $props();
</script>

<div role="note">
  <p>
    This device has everyday access. Scenes, brightness and switching zones work; adding or changing devices, sources
    and a zone's lights needs admin access.
  </p>
  <button type="button" class="btn" onclick={onsignout}>Use another key</button>
</div>

<style>
  div {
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

  p {
    flex: 1;
    min-width: 220px;
  }
</style>
