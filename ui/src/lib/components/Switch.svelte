<!-- A switch: a well track with a knob that slides by transform. -->
<script lang="ts">
  interface Props {
    label: string;
    checked: boolean;
    /** For a row that names itself: the label is read, not shown. */
    hideLabel?: boolean;
    onchange?: (checked: boolean) => void;
  }

  let { label, checked = $bindable(), hideLabel = false, onchange }: Props = $props();
</script>

<label>
  <input type="checkbox" role="switch" bind:checked onchange={() => onchange?.(checked)} />
  <span class="track" aria-hidden="true"></span>
  <span class={{ hidden: hideLabel }}>{label}</span>
</label>

<style>
  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 48px;
    min-height: 48px;
    cursor: pointer;
    user-select: none;
  }

  input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }

  .track {
    position: relative;
    flex: none;
    width: 34px;
    height: 20px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: 999px;
    transition: background 150ms;
  }

  .track::after {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    background: #fff;
    border-radius: 50%;
    transition: transform 150ms;
  }

  input:checked + .track {
    background: var(--seg);
    border-color: transparent;
  }

  input:checked + .track::after {
    transform: translateX(14px);
  }

  input:focus-visible + .track {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
