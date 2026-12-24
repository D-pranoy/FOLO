# User interface

Status: Accepted · Implementation: Partial (the scaffold, visual design foundation, API layer, pure logic, rendering model and canvases, [RB-11](../runbooks/m4-interface.md#rb-11-user-interface) steps 1 to 6, and the spectrum, LED, segment list, inspector, range colour, reactive preset, zone control, ambient light, music, audio input and settings panels of step 7)

Decided in [ADR-0016](../decisions/ADR-0016-user-interface.md). Clients and hosts are covered in [ADR-0009](../decisions/ADR-0009-client-access.md).

## Principles

- **Simple by default, full granularity on demand.**
- **Touch-first and responsive.** Every screen works on phones, tablets and desktops.
- **Feature parity** with the current studio: every feature in the [UI parity checklist](../specs/ui-parity-checklist.md) is kept.
- **Version-locked.** Each controller serves its own UI.
- **Offline.** No CDN; system fonts; everything bundled.

## Technology

- Svelte 5, TypeScript (strict) and Vite. Canvases (analyzer, strip, track, zone map) stay imperative components.
- Types are generated from the OpenAPI contract ([client API](../specs/client-api.md)).
- The live WebSocket client handles reconnect with backoff, topic subscriptions and binary frame decoding.
- The edit model keeps today's conflict rules (edit sequence, revision and server id, stale detection; see the parity checklist §3).
- Tests: vitest for logic; Playwright end-to-end in Chromium and WebKit (WebKit approximates Linux WebKitGTK), at phone, tablet and desktop sizes with touch emulation.

## Navigation

| Section | Contents |
|---|---|
| **Home** | The header: status, now-playing chip, tempo pill with beat dot, audio-reactive switch (On, Auto, Off), ambient indicator, master brightness, output on/off. Then zones with their active scene and source, and the **Music** panel (now playing, player controls, album colours, beats of the bar, beat timing). |
| **Zones** | Zone list and editor: placement, surfaces, Hue sync, **reactive mode and ambient light** (colour, solid or breathe, brightness, "switch after", on pause) |
| **Scenes** | Gallery, apply to a zone, macros, **Edit** (the advanced editor) |
| **Sources** | Sources and their **inputs**: the audio input (listen to output, input or app; meters, stats, gain, auto level), screens, media session. Pairing, per-surface priority, external ingest tokens. |
| **Devices** | Providers: Hyperion, WLED, Hue. Discovery, pairing and basic administration. |
| **System** | Client devices and keys, remote access, start at sign-in, service status, updates, logs, backup and restore |

An **Advanced** switch reveals surfaces, mappings, calibration and raw configuration.

## Zone setup

Modelled on the Hue app's entertainment area setup:

1. **Type:** Music, TV/Screen, Desk, Room or Custom.
2. **Add lights:** from every provider's discovered targets, with capability badges (RGB, white, CCT; 1/7/150 elements; rate).
3. **Place:** a top-down room map with the reference object (TV, listening position, desk).
   - Drag point lights; draw lines with a direction arrow and power side; place grids with their wiring origin.
   - Set height with a slider that snaps to floor / seated / TV / ceiling.
   - Hue and Hyperion positions import automatically.
   - A **live position test pattern** runs on the real lights while placing.
4. **Test:**
   - **Identify** blinks each light.
   - **Sweeps** run left→right, front→back and floor→ceiling.
   - **Quick fixes** reverse or rotate a strip.
5. **Save**, then choose a scene.

Test patterns go to real lights only after the user confirms.

## Advanced editor (parity)

The current studio's editor becomes **Scenes → Edit** for a surface:
- the spectrum analyzer with draggable frequency and threshold boxes
- the LED/cell track with lanes
- the segment list, the inspector, palette editing, Colours by range, reactive presets

The inspector is **generated from each effect's parameter schema**, so effects that are new to the UI get controls automatically.

## Wizards

- **First run on a controller:** Welcome → Photosensitivity warning ([below](#photosensitivity)) → Role → Audio (live meter) → Find lights (discovery; the Hue link-button step) → Create zone → Pick a scene → Add a phone or source (QR) → Done.
- **First run on a source:** join a controller (scan or paste an invite, or pick a discovered controller and approve there); check inputs.
- **First run on a client:** scan or paste a controller's connect code.
- **Task wizards:** add WLED, pair Hue, add a source, create a zone, add a device, enable screen sync. The screen-sync wizard includes picking the screen, the operating system's consent step, a black-bar preview, and turning on start at sign-in. The preview is drawn from the black bars the capture agent reports, over the zone's surface; the UI never receives screen frames ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D9). A zone using screen sync shows a banner while the source reports protected content, and a link to the Windows privacy setting when that is what refuses capture.
  - **Where:** each section offers its own, and the first run opens them for its steps. A wizard has the page to itself, at `#/setup/<task>`, so a reload resumes it. "Finish later" keeps its place in this browser; codes are never kept.
  - **Add a source:** by invite, or by the source's own [request](#join-requests); then its name and the surfaces it drives. "Joined" names the source that answered this invite or this request, with its fingerprint. The node does not say who used an invite, so when it was used and more than one source could have, or one that was listed before linked again, a person picks it by its fingerprint. Before the source gets a name or a surface, the wizard asks to check that the other computer shows the same fingerprint; a source shows its own in its Sources page and its setup, in the same form. An invite that was used, cancelled or is over takes its code off the screen; one left open is told on coming back, and a new one ends it.
  - **Create a zone:** type, name, lights, places, test, turning it on, scene. The zone is made after the lights are chosen, turned off; what comes after can be left out.
  - **Add WLED:** search or address, whether it answers and with which lights, then a zone for it.
- **The first runs' steps** work on what the sections edit, so nothing is asked twice: Role explains both roles and how to start the other one, Audio and Check inputs hold the source's inputs, Find lights searches and adds devices, Create zone opens that task, and Pick a scene applies one at once. A source's Join step takes an invite, or [asks without one](#join-requests).
- **Rules:** one decision per screen; large primary buttons; every wizard can be skipped and resumed. The photosensitivity warning is shown even when the rest of the first run is skipped. Until this browser has answered it, no section, task or later step opens, whatever the address or the stored progress says; the task in the address opens right after the answer. Once answered, every other step of the first run has a **Flashing lights** button that goes back to the warning and its limiter button, and then on from where it was; setup opened again without an answer starts there.

## Join requests

The screens of [pairing without an invite](../specs/pairing-and-connect.md#join-request), decided in [ADR-0045](../decisions/ADR-0045-join-request-verification.md). The node decides when there is a code; the UI never makes, guesses or remembers one.

- **Controller, Sources → Requests:** each request with the source's name, fingerprint, platform, code and time left. While the controller takes no more requests, the page says until when, and offers an invite.
- **Source, Sources → Join without an invite:** asks one controller once, each time a person presses the button: never on opening the page, on a reload or after a failure. **Look for controllers** searches the network once for each press ([ADR-0058](../decisions/ADR-0058-picking-a-controller-to-ask.md)). Each entry is a fingerprint, with the name below it as what that computer calls itself. The page says that anyone can use any name, which screen of the controller shows the right fingerprint, and that only the code is the proof. No entry is marked as known or right. An entry some of whose claimed addresses were left out says so, and so does the request when it then fails. It shows the code as soon as the node gives it.
- **Controller, Sources → This controller,** and the add-a-source wizard: its own fingerprint, address and public key, for the person at the source.
- **The comparison is one component on both screens,** so both show the code alike:
  - It asks for both screens to be in view, or for a call with someone who sees the other one.
  - The refusing button comes first. The confirming button isn't styled as the primary one, never gets the focus by itself, and takes a click only after it and its code have been in one place on the screen for a second. So neither a double click nor something that moves on the page can confirm.
  - Confirming sends the code that is on the screen, never one that was read later.
- **A request on screen is never replaced.** One that ended keeps its place and its height and says so until it is dismissed, and nothing that changes by itself is above the requests, so no other request moves under a pointer or finger. When the source's node answers with another code, another controller, or a request that has no code yet, the first one has ended: its code goes, the screen says so, and nothing takes its place until a person presses Ask again.
- An approval or a rejection that the controller didn't take says so in its request until the next answer to it, and that the request is still open.
- **A cancel that comes too late** is refused once the controller owns the source. The source's screen then says that this controller owns the computer, repeats the warning when a person had said that the codes differ, and says how to release it: at the machine, with `folo pair reset`. The first run shows all of this too: being paired only lets it go on.
- **How a request ended comes from the node:** the two people answer in either order, and the source is paired when the node lists it (one that was listed before: when it has linked again). Until the list tells, the screen says that it is looking, and it never says that nothing was paired because an answer is missing.
- **"The codes differ"** ends the request, and says that someone may be in between and to use an invite.
- **What the other computer says of itself can't pass for the code.** A request is named by the fingerprint of its key. The name comes below the answers, small, in a line that says it is what the computer calls itself, and in quotes. It is cut to one line of 32 characters, without direction marks, line breaks or stacked marks, and with every digit hidden when there are more than four. A name that holds something like a fingerprint is shown as no usable name. The system is shown only when it is one FOLO knows, in FOLO's words.
- The header says when a source asks to join, with a link to the requests, on every page but Sources itself, wizards and the first run.

## Responsive and touch rules

| Width | Layout |
|---|---|
| Under 600 px | Single column, bottom navigation, inspectors as bottom sheets |
| 600–1024 px | Two panes |
| Over 1024 px | Three columns (navigation, editor, inspector) |

- Touch targets are at least 48 dp. On coarse pointers, canvas hit tolerance grows from 6 px to 16 px and handles get bigger.
- **No hover-only controls.** Every hover affordance has a visible or long-press alternative:
  - Previews animate while pressed, or when the item is active.
  - Double-click resets (gain, beat timing) become reset buttons.
- Pinch and pan on the zone map and the track. Steppers next to sliders.
- **Phones:** everything is editable, but the phone layout is optimised for control. The advanced editor defaults to lists and sliders, and nothing requires the canvases.

## Accessibility

- A keyboard path for every edit: numeric fields and lane up/down replace canvas drags.
- Focus management when views rebuild; `aria-controls` on disclosure buttons.
- WCAG 2.2 AA contrast and target sizes outside the canvases.

## Photosensitivity

The flash limiter is off by default ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md)), so the UI makes sure people know it exists. Wherever the warning appears in full, it uses ADR-0033's text.
- **First run:** the full warning, before any light is driven, with a primary button "Turn on the flash limiter for all zones" and a secondary "Continue without it". Where it was turned on in this browser before, the secondary button is "Continue", which keeps that, and not turning it on in new zones is a choice of its own.
- **Zone settings:** the flash limiter switch, with a short warning and a link to the full text beside it while it's off.
- **Settings:** the full warning and a switch that turns the limiter on or off for all zones.
- **Effects menu:** a "Flashing" badge on built-in effects that flash quickly: the beat trigger on half beats or every beat, Strobe, Bar and similar. The badge links to the warning.

## Visual design

The [visual design specification](../specs/visual-design.md) defines the look of every screen ([ADR-0029](../decisions/ADR-0029-visual-design-language.md)):
- **Glass:** frosted, translucent panels over a fixed background of Deep Night glows.
- **Depth:** a surface hierarchy of panels, rows, wells and raised controls.
- **Single source:** design tokens defined once.
- **Quiet at rest:** no motion unless data or the user moves something.
- **Comfort settings:** a Reduce transparency setting, and dark only in v1.

## Performance

The UI's **performance rules** are normative ([visual design](../specs/visual-design.md#performance-rules)):
- draw only on invalidation (stream data, input, resize, state change)
- no CSS animation at rest
- static canvas layers cached offscreen
- live bars moved by `transform`
- hidden pages close the live stream
- no nested backdrop filters

**Budget:** no measurable CPU use at rest. While streaming, the page must stay at or below the current studio's figure (about 0.6 browser cores at 1920×1080, 144 Hz).

## Clients and hosts

- Clients keep a **host list**. Each controller can have several addresses (LAN IP, mDNS name), tried in order. One host is **active** at a time, with switching from the host menu.
- The desktop app and the future Android app show each controller's own served UI, plus a small built-in **Hosts** screen for adding, listing and switching.
- Adding a host: scan or paste a connect code ([pairing and connect](../specs/pairing-and-connect.md#client-connect-code)).
- **Android (later):** a Tauri v2 Android build of the desktop app's shell. Groundwork in v1:
  - responsive, touch-first UI
  - per-client keys
  - the connect-code format
  - CORS rules admitting app origins
  - cleartext LAN traffic allowed in the app
