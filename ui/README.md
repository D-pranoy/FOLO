# ui/

FOLO's user interface: Svelte 5, TypeScript (strict) and Vite ([ADR-0016](../docs/decisions/ADR-0016-user-interface.md)). It is being built in [RB-11](../docs/runbooks/m4-interface.md): so far the scaffold, the [visual design](../docs/specs/visual-design.md) foundation and the API layer. Until it reaches parity, the studio's UI in `web/` is the one that works.

Needs Node.js 22. Run everything in this folder after `npm ci`.

| Task                                                                                          | Command                                                                                                                            |
| --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| Development server                                                                            | `npm run dev`                                                                                                                      |
| Build `dist/`, which the node embeds when it is built (`cargo build -p folo-node` after this) | `npm run build`                                                                                                                    |
| Lint and format check, format                                                                 | `npm run lint`, `npm run format`                                                                                                   |
| Type check (Svelte and the generated API types)                                               | `npm run check`                                                                                                                    |
| Unit tests, with the contrast of the text tokens                                              | `npm test`                                                                                                                         |
| Export `src/styles/tokens.json` after changing `tokens.css`                                   | `npm run tokens`                                                                                                                   |
| End-to-end tests of the build in Chromium and WebKit; screenshots land in `screenshots/`      | `npx playwright install chromium webkit` once, then `npm run e2e`. Each checkout serves on its own port; `FOLO_E2E_PORT` picks one |

`src/lib/api/schema.ts` is generated from `specs/openapi.yaml` ([contracts](../AGENTS.md#contracts-specs-rb-02)). `gallery.html` is the [component gallery](../docs/specs/visual-design.md#component-gallery).

`src/lib/api/` is the fetch client and the live channel. `src/lib/stores/` keeps the documents and live data, with the [edit flow](../docs/specs/ui-parity-checklist.md#3-edit-flow-and-live-data) of the studio: `createSession()` is what the sections build on.
