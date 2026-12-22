<!-- A status pill: a dot and a label. -->
<script lang="ts">
  interface Props {
    label: string;
    status?: "ok" | "warn" | "err" | "off";
  }

  let { label, status = "off" }: Props = $props();
</script>

<span class="pill {status}">
  <i aria-hidden="true"></i>
  <span>{label}</span>
</span>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    max-width: 260px;
    padding: 4px 10px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 999px;
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
  }

  span span {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  i {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--faint);
  }

  .ok,
  .warn,
  .err {
    color: var(--text);
  }

  .ok i {
    background: var(--ok);
    box-shadow: 0 0 8px var(--ok);
  }

  .warn i {
    background: var(--warn);
    box-shadow: 0 0 8px var(--warn);
  }

  .err i {
    background: var(--err);
    box-shadow: 0 0 8px var(--err);
  }
</style>
