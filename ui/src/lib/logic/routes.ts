// The sections of the page (docs/architecture/ui.md#navigation). They live in
// the URL's hash, so the node serves one file and a reload stays put.
export const ROUTES = [
  ["home", "Home"],
  ["zones", "Zones"],
  ["scenes", "Scenes"],
  ["sources", "Sources"],
  ["devices", "Devices"],
  ["system", "System"],
] as const;

export type Route = (typeof ROUTES)[number][0];

export const routeHref = (route: Route): string => `#/${route}`;

/** The section a hash names; anything else is Home. */
export function routeOf(hash: string): Route {
  const name = hash.replace(/^#\/?/, "").split("/")[0];
  return ROUTES.find(([route]) => route === name)?.[0] ?? "home";
}

/** The page within a section: `edit` of `#/scenes/edit`. */
export const subrouteOf = (hash: string): string => hash.replace(/^#\/?/, "").split("/")[1] ?? "";
