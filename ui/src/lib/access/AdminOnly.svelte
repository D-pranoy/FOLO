<!-- In place of a card's content that the page's key doesn't reach. -->
<script lang="ts">
  interface Props {
    /** What is missing: "The log", say. */
    what: string;
  }

  let { what }: Props = $props();
</script>

<p>{what} needs admin access, and this device has everyday access only.</p>

<style>
  p {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
