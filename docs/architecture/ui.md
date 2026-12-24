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
- **Rules:** one decision per screen; large primary buttons; every wizard can be skipped and resumed. The photosensitivity warning is shown even when the rest of the first run is skipped.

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
- **First run:** the full warning, before any light is driven, with a primary button "Turn on the flash limiter for all zones" and a secondary "Continue without it".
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

## Signing in

A browser on another computer or phone needs a client key ([client access](../specs/client-api.md#client-access)); one on the controller's own computer doesn't.

- **The sign-in form** takes the page's place whenever the API answers 401: at the first load, or later, when the key was revoked or the controller restarted. It takes a client key or a whole connect code. When the session ran out, edits that weren't saved yet are kept in the page and saved after signing in again.
- **Signing out** saves what it can first, and the rest goes with the person: whatever the controller answers, no edit of theirs is saved under the next key. The browser's other pages share the session, so they are told, forget their edits too, and load again when somebody signs in. A sign-out ends only the session it was pressed in: when that has ended while the last edits were being saved, nothing more is sent. After a sign-out that failed, the next edit that is saved shows that the person stayed.
- **The key** goes to `POST /auth/login` and nowhere else: the page doesn't keep it, and the session is in a cookie that scripts can't read. A connect code that names other addresses than the page's own isn't sent without asking, because it probably belongs to another controller.
- **Wrong keys:** the form says when a key isn't known, and while the controller makes the address wait (`Retry-After`) it counts the seconds down and sends nothing.
- **Scopes:** a page that uses a `control` key says so on the sections that hold configuration, and shows what is missing in place of the admin-only cards. The page learns its scope by reading `GET /auth/requests`, which needs `admin`. Another tab can change the session, so the page reads it again whenever its live channel comes back, and takes any `insufficient_scope` answer as `control`.
- **An edit that is refused for the scope** is taken back at once and never sent again: by the time it could be, the key may be another person's, who would save it unseen. A notice names what was refused (the item and its parts) until it is dismissed, also over the sign-in form. Edits that failed for another reason wait as before.

### Client devices and remote access

**System** has these cards on a controller. Without the `admin` scope, each says that it needs admin access.

- **Devices with access:** the clients with their scope and last use. **Add a device** takes a name and a scope, `control` unless the user picks `admin`, and shows the connect code once, as a QR code and a link, with the addresses to open in the device's browser. The code has a panel of its own, so folding a card or a changed scope doesn't take it away; it is gone when it is hidden or the page is left. Addresses that differ only in spelling (case, a trailing dot, forms of IPv6) are listed once. Removing a device asks first.
- **Devices asking for access** ([approval requests](../specs/client-api.md#approval-requests)): name, address, request id and when it runs out. The user compares the id with the one the device shows, picks the scope and approves with a second click, which a double-click doesn't count as, or rejects. The pick belongs to that one request (id, name, address and expiry), and is forgotten with it; the page reads the list again before it sends a decision, so that a later request with the same id isn't approved in its place. No live event announces a request, so the page reads the list every 5 s, only while the card is open and the page is visible.
- **Remote access:** the switch and the extra host names, applied together by a button. The host names count at once; the switch waits for a restart of FOLO, which the card says for as long as it does. A change that could shut out the browser that makes it (switching off, or taking away the name it uses, in any spelling) asks first; only a browser that needs no key isn't asked about switching off. That takes one of the names the Host check always accepts (`localhost`, `127.0.0.1`, `::1`) and the controller's word that the browser is on its computer, because a container's port or a tunnel has a loopback name too. Any other browser has a session, so **System** also shows it what its key may do, with **Sign out**. Another admin may change the setting while the card is open, and nothing tells the page: it reads the setting again just before it saves, and when that has moved it saves nothing, says what changed, and puts the person's own change on top of the new setting for them to apply.

## Clients and hosts

- Clients keep a **host list**. Each controller can have several addresses (LAN IP, mDNS name), tried in order. One host is **active** at a time, with switching from the host menu.
- The desktop app and the future Android app show each controller's own served UI, plus a small built-in **Hosts** screen for adding, listing and switching.
- Adding a host: scan or paste a connect code ([pairing and connect](../specs/pairing-and-connect.md#client-connect-code)).
- **In a browser,** the host menu in the header navigates to the other controller's own page ([below](#hosts-in-a-browser)).
- **Android (later):** a Tauri v2 Android build of the desktop app's shell. Groundwork in v1:
  - responsive, touch-first UI
  - per-client keys
  - the connect-code format
  - CORS rules admitting app origins
  - cleartext LAN traffic allowed in the app

### Hosts in a browser

A page can't ask another controller anything: the Content Security Policy keeps it to its own, and the other one's Origin check refuses it. So the host menu keeps a list and follows links.

- **Adding:** paste a connect code. The page shows its name, fingerprint and addresses first. It keeps those in this browser and drops the key, which is asked for on the other controller's page. Reading a QR code needs a camera, which browsers give to secure pages only, so the browser shows and pastes codes and never scans them.
- **A code for a controller that is in the list already** can't prove that it comes from it: the id and the name are only text. When its addresses, or their order, differ from the stored ones, the page shows both and asks before it replaces them. A code is cleared from its field as soon as it is read, taken or not.
- **Codes are untrusted.** A link only ever goes to `http://host:port/` of an address in the code. A public IP address is refused, because clients are on the LAN only ([ADR-0009](../decisions/ADR-0009-client-access.md) D1). A loopback address is left out unless the page itself is on this computer. A name can't be judged, so the menu shows every address in full. The stored list is checked the same way each time it is read.
- **Several addresses:** the page can't see whether another page opened. It opens the first address; when the user comes back, it offers the next one, in the code's order. The address that was opened last is the first one next time.
- **Each controller's page has a list of its own,** because browsers keep the storage of different addresses apart. Up to 32 hosts are kept.
