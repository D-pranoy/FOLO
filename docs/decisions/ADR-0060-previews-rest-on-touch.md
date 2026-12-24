# ADR-0060: Effect previews rest on touch

Status: Proposed. The lead maintainer has not accepted it yet.
Date: 2026-12-25
Amends: [ADR-0029](ADR-0029-visual-design-language.md) D6 (previews on touch devices)

## Context

ADR-0029 says two things about effect previews:
- **D3**, normative: no CSS animation at rest.
- **D6:** on touch devices, previews animate "while pressed or active".

An active effect stays active for as long as it plays, so on a phone or a tablet its preview in the scenes gallery never stopped. The parity suite found it. Any running animation makes the browser repaint the whole page at the display's refresh rate ([performance rules](../specs/visual-design.md#performance-rules)), so an open gallery used power while nobody touched it.

## Decision

- **D1.** On touch devices, an effect's preview moves only while it is pressed.
- **D2.** The active effect is marked without motion, by its ring.
- **D3.** With a mouse or a keyboard nothing changes: a preview moves while it is hovered or focused.

This replaces "or active" in ADR-0029 D6 and follows its D3. ADR-0029's other decisions stand.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| **The active preview rests (chosen)** | An idle gallery costs nothing; one rule for every device | On touch, the active effect shows its motion only while pressed |
| Keep the active one moving | It stands out, and shows its motion without a press | An exception to a normative rule: the page repaints for as long as the gallery is open, on the devices that run on a battery |

## Consequences

- The visual design specification, the [user interface](../architecture/ui.md#responsive-and-touch-rules), the [parity checklist](../specs/ui-parity-checklist.md) and [RB-11](../runbooks/m4-interface.md) step 11 follow this decision, provisionally until it is accepted.
- `ui/e2e/idle-previews.spec.ts` checks that no animation runs in the gallery at rest while an effect is active.
- If it is rejected, those documents, the gallery's style and that test go back, and ADR-0029 D3 needs the exception written into it.
