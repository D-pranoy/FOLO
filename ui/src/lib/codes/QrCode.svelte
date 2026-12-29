<!-- A text as a QR code: dark on white with its quiet zone, whatever the theme, so cameras read it. -->
<script lang="ts">
  import { encodeQr, qrPath } from "./qr";

  interface Props {
    /** What it is, for screen readers; the text itself is never read out. */
    label: string;
    text: string;
  }

  let { label, text }: Props = $props();
  const code = $derived(qrPath(encodeQr(text)));
</script>

<svg viewBox="0 0 {code.size} {code.size}" role="img" aria-label={label} shape-rendering="crispEdges">
  <rect width={code.size} height={code.size} fill="#fff" />
  <path d={code.path} fill="#000" />
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    max-width: 320px;
    height: auto;
    border-radius: var(--radius-row);
  }
</style>
