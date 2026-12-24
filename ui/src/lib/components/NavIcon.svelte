<!-- The line icon of a section, in the text's colour. -->
<script lang="ts">
  import type { Route } from "../logic/routes";

  let { route }: { route: Route } = $props();

  const PATHS: Record<Route, string> = {
    home: "M4 11l8-7 8 7v9h-5v-6H9v6H4z",
    zones: "M4 4h16v16H4zM4 13h7V4M15 20v-5h5",
    scenes:
      "M12 4a8 8 0 1 0 0 16c2 0 2-1.5 1.3-2.5C12.5 16 13.5 15 15 15h2a3 3 0 0 0 3-3c0-4.5-3.6-8-8-8zM8 11h.01M12 8h.01M16 11h.01",
    sources: "M4 10v4M8 7v10M12 4v16M16 8v8M20 10v4",
    devices: "M9 18h6M10 21h4M8 14a6 6 0 1 1 8 0c-.7.7-1 1.3-1 2H9c0-.7-.3-1.3-1-2z",
    system: "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
  };
</script>

<svg viewBox="0 0 24 24" aria-hidden="true"><path d={PATHS[route]} /></svg>

<style>
  svg {
    flex: none;
    width: 22px;
    height: 22px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
