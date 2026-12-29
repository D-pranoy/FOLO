# User interface

Status: Accepted · Implementation: Partial ([RB-11](../runbooks/m4-interface.md#rb-11-user-interface) has the status by step: every section has its page, with zone setup, the first runs, the task wizards, signing in, the host menu, the keyboard paths and the phone and tablet layouts. Not built: the add-a-device wizard, start at sign-in, a switch for the flash limiter of one zone, re-applying a scene with changes kept, a WLED PIN, Hyperion's light positions, and Hue administration beyond pairing, sync and who uses the bridge)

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
| **Home** | The header: status (audio, lights, frames a second), now-playing chip, tempo pill with beat dot, audio-reactive switch (On, Auto, Off), ambient indicator, master brightness, and the **Lights** switch, which turns the zone's lights on and off and names the zone when there are more. Then zones with their active scene and source, each with a link to its scenes, and the **Music** panel (now playing, player controls, album colours, beats of the bar, beat timing). |
| **Zones** | Zone list and editor: placement, surfaces, Hue sync, **reactive mode and ambient light** (colour, solid or breathe, brightness, "switch after", on pause) |
| **Scenes** | Gallery, apply to a zone, macros, **Edit** (the advanced editor) |
| **Sources** | Sources and their **inputs**: the audio input (listen to output, input or app; meters, stats, gain, auto level), screens, media session. Pairing, per-surface priority, external ingest tokens. |
| **Devices** | Providers: Hyperion, WLED, Hue. Discovery, pairing, the connection (name, address, port, priority, rate and the like) and basic administration. |
| **System** | Client devices and keys, remote access, start at sign-in, service status, updates, logs, backup and restore, [switching the role](#switching-the-role) |

An **Advanced** switch reveals surfaces, mappings, calibration and raw configuration.

### Switching the role

Decided in [ADR-0056](../decisions/ADR-0056-role-switching.md). The System page has one card for it, which only a browser on the node's own computer can use:
- **Join another controller,** on a controller: paste the other one's invite. The page says what stops, offers to move this controller's sources first and lists what became of each, and then asks twice.
- **Leave controller,** on a source: asks twice.

Still missing: picking a controller from a list, and saving the scenes as a pack before the switch.

## Zone setup

Modelled on the Hue app's entertainment area setup:

1. **Type:** Music, TV/Screen, Desk, Room or Custom.
2. **Add lights:** from every provider's discovered targets, with capability badges (RGB, white, CCT; 1/7/150 elements; rate).
3. **Place:** a top-down room map with the reference object (TV, listening position, desk).
   - Drag point lights; draw lines with a direction arrow and power side; place grids with their wiring origin.
   - The reference object can be changed, moved, sized and turned. A screen zone's `canvas.screen` stays on its TV.
   - Set height with a slider that snaps to floor / seated / TV / ceiling.
   - Hue and Hyperion positions import automatically.
   - A **live position test pattern** runs on the real lights while placing.
4. **Test:**
   - **Identify** blinks each light.
   - **Sweeps** run left→right, front→back and floor→ceiling by the lights' places on the map, and along each light as it is wired ([test patterns](../specs/client-api.md#test-patterns)).
   - **Quick fixes** reverse or rotate a strip.
5. **Save**, then choose a scene.

A zone that exists already takes more lights, and gives them up, in the same editor. A strip's LED count is read again from a WLED device on request; Hyperion's is followed by the node ([ADR-0039](../decisions/ADR-0039-following-a-changed-led-count.md)).

Test patterns go to real lights only after the user confirms.

## Advanced editor (parity)

The current studio's editor becomes **Scenes → Edit** for a surface:
- the spectrum analyzer with draggable frequency and threshold boxes
- the LED/cell track with lanes
- the segment list, the inspector, palette editing, Colours by range, reactive presets
- the zone's brightness, the second of the two sliders beside Home's
- the strip's other layers: the post-processing effects (brightness, mirror, blur, trail) and any effect the UI has no editor for

The inspector is **generated from each effect's parameter schema**, so effects that are new to the UI get controls automatically. The UI keeps names, units and help for the parameters it knows; a parameter it doesn't know shows under its schema's name.

## Wizards

- **First run on a controller:** Welcome → Photosensitivity warning ([below](#photosensitivity)) → Role → Audio (live meter) → Find lights (discovery; the Hue link-button step) → Create zone → Pick a scene → Add a phone or source (QR) → Done.
- **First run on a source:** join a controller (scan or paste an invite, or pick a discovered controller and approve there); check inputs.
- **First run on a client:** scan or paste a controller's connect code.
- **Task wizards:** add WLED, pair Hue, add a source, create a zone, add a device, enable screen sync. The screen-sync wizard includes picking the screen, the operating system's consent step, a black-bar preview, and turning on start at sign-in. The preview is drawn from the black bars the capture agent reports, over the zone's surface; the UI never receives screen frames ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D9). A zone using screen sync shows a banner while the source reports protected content, and a link to the Windows privacy setting when that is what refuses capture.
  - **Where:** each section offers its own, and the first run opens them for its steps. A wizard has the page to itself, at `#/setup/<task>`, so a reload resumes it. "Finish later" keeps its place in this browser; codes are never kept.
  - **Add a source:** by invite, or by the source's own [request](#join-requests); then its name and the surfaces it drives. "Joined" names the source that answered this invite or this request, with its fingerprint. The node does not say who used an invite, so when it was used and more than one source could have, or one that was listed before linked again, a person picks it by its fingerprint. Before the source gets a name or a surface, the wizard asks to check that the other computer shows the same fingerprint; a source shows its own in its Sources page and its setup, in the same form. An invite that was used, cancelled or is over takes its code off the screen; one left open is told on coming back, and a new one ends it.
  - **Create a zone:** type, name, lights, places, test, turning it on, scene. The zone is made after the lights are chosen, turned off; what comes after can be left out.
  - **Add WLED:** search or address, whether it answers and with which lights, then a zone for it.
  - **Pair a Hue bridge:** the [pairing screens](../integrations/hue.md#screens), opened for the bridge that Find lights found or was given. It keeps the bridge, not the pairing: a reload comes back to the link button.
- **The first runs' steps** work on what the sections edit, so nothing is asked twice: Role explains both roles and how to start the other one, Audio and Check inputs hold the source's inputs, Find lights searches, adds devices and pairs Hue bridges, Create zone opens that task, and Pick a scene applies one at once or opens screen sync. A source's Join step takes an invite, or [asks without one](#join-requests).
- **The screen-sync wizard**, a task like the others and also opened from a source's Screens for that source, has these steps:
  1. **Source**, only when there are several.
  2. **Screen.** One screen per source is captured in v1, so the one chosen takes the place of the others. The choice is saved with the zone, not before, and as the last of its saves: the zone, its surface and its scene come first. A setup that fails or is left half way switches no screen. A failed switch is taken back. When another screen of the source was on, the zone shows that one until then; after a failed switch the wizard says that it is being captured until Undo or a retry. When it can't be told which screen is on, they go off. The step also names the other sources on the surface that have a screen on, as those are captured too.
  3. **Zone.** Capture is wanted only while an active zone shows the screen ([ADR-0037](../decisions/ADR-0037-display-capture-agent.md) D3), so without this step the operating system would never be asked. The wizard takes the zone's `canvas.screen` surface, or else another canvas. It puts the source first on that surface, which has the source render it ([ADR-0057](../decisions/ADR-0057-surfaces-a-source-renders.md)), and gives the zone a copy of its scene in which that surface has one Screen layer. The scene it had is kept. A zone that is off is turned on; taking lights over from another zone is confirmed first. **Undo** takes back all of it, as a leftover can keep a screen captured: the scene and the added copy, the order of the surface's sources, the zones turned on and off, and which of the source's screens was on. Black-bar settings stay, and the step says so. What was there before is noted in the same step as the save that changes it, and is kept until the setup is finished, undone or left; a retry goes on with it. A reload forgets it. After a failed save the wizard says what was saved and what wasn't, offers Undo beside it, and takes no other zone or source until then. Undo goes in the reverse order, the screen first, and tries each part whatever became of the others. It reads the documents anew, puts back only what is still as the wizard left it, never takes lights that found other use, and names what it couldn't put back. When the source's screens were switched since, it switches none on: the wizard's goes off, and the message says so. It ends a running **Try again**.
  4. **Permission.** Follows the source's `screen` state: `waiting_consent` says to answer on that computer, `paused` with a `settings_uri` shows the privacy setting, and an error or `unavailable` shows its message. After an error, a declined dialog say, the agent stays as it is until the wish for a capture changes ([display capture](../integrations/display-capture.md)). **Try again** brings that about: it turns the source's screens that are on off, waits until the state is `off`, and turns them on. It goes on once the screen is captured, or can be skipped. A paired source's state isn't reported to the controller yet; the wizard says so.
  5. **Black bars.** The presets, and the preview.
  6. **Done.**

  Turning on start at sign-in joins them with the desktop app ([RB-19](../runbooks/m8-release.md#rb-19-desktop-app)); until then the API [refuses it](../specs/client-api.md#before-their-run-books), so the wizard leaves it out.
- **The `ms-settings:` link** opens a setting of the computer the browser runs on, so it is a link only in a browser on Windows that has the page open on loopback. Elsewhere the banner names the computer and the setting.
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
| 600–1024 px | Two panes, navigation in a row above them |
| Over 1024 px | Three columns (navigation, editor, inspector) |

- Touch targets are at least 48 dp. On coarse pointers, canvas hit tolerance grows from 6 px to 16 px and handles get bigger.
- **No hover-only controls.** Every hover affordance has a visible or long-press alternative:
  - Previews animate while pressed. The active item is marked by its ring, without motion.
  - Double-click resets (gain, beat timing) become reset buttons.
  - Tooltips open as an info sheet on a long press.
- **Long-press menus** repeat actions that have a visible control elsewhere, and never hold one of their own. A right click and the keyboard's menu key open the same menu.
- **One finger on a canvas** (spectrum, track, zone map):
  - A swipe that starts on an empty part scrolls the page. It never draws, moves or selects anything. A tap there deselects, on the track and the map.
  - Drawing a new segment takes a deliberate start: press and hold for half a second, then drag. The Add segment button does it without the canvas.
  - A finger that lands on a segment, a handle or a light drags it, as before.
  - On a zoomed map the empty floor pans instead of scrolling. At 1.0× there is nothing to pan, so it scrolls.
  - A mouse and a pen draw at once, and never scroll.
- **Pinch and pan** on the zone map and the track:
  - Two fingers zoom and pan. So does the wheel with Ctrl (a trackpad's pinch), at the pointer.
  - A second finger always starts the pinch. It ends the first one's drag, puts back what that had moved, and leaves the selection as it was.
  - Zoom out, zoom in and Fit buttons do the same without a gesture, centred on the selected item.
- **Steppers** next to sliders on coarse pointers. Holding one repeats it.
- **Phones:** everything is editable, but the phone layout is optimised for control. On Home, the Lights switch comes first and stands apart from the audio mode, whose Off leaves the ambient light on, and a zone's scenes are one tap away. The advanced editor defaults to lists and sliders, and nothing requires the canvases:
  - The segment list comes first. Tapping a segment opens its inspector in a sheet.
  - The spectrum and the LED track are folded below it until they are opened.

## Accessibility

WCAG 2.2 AA for everything outside the canvases' own drawing, and **a keyboard path for every edit**. Nothing needs the canvases: numeric fields, buttons and lists make every change that a drag makes.

**Canvas keys.** The spectrum, the segment track and the zone map take keyboard focus. A key makes the change a drag would make, with the same clamps and rounding, and holding a key is one drag. As with a drag, edits are saved while it goes on; what its end brings (pinned rows, changes from elsewhere that waited) comes when the key is released.

**When the keys edit.** They do once the keyboard reached the canvas (Tab), or after **Enter** on a canvas that was clicked. A click by itself starts nothing: the arrow, Page and Space keys go on scrolling the page, so scrolling never changes a segment or a light unnoticed. While the keys edit, the canvas has the focus ring and shows what they do; another click ends it, also while an arrow key is down, and so does Escape. After Escape the ring stays, since the canvas still has the focus, and the hint says that Enter starts editing again.

| Key | Spectrum | Segment track | Zone map |
|---|---|---|---|
| ← → | Frequency, 1/24 octave | 1 LED | 5 cm left or right |
| ↑ ↓ | Level, 0.5 dB | The next row up or down where it fits | 5 cm forward or back |
| Shift + arrow | 1/3 octave, 5 dB | 10 LEDs | 50 cm |
| Enter or Space | Next part: whole box, low edge, high edge, threshold, full brightness | Next part: whole segment, first LED, last LED | Next part of a line: whole line, then each of its points |
| Page Up, Page Down | Previous or next segment | Previous or next segment | Previous or next light |
| Escape, one thing each time | Takes back a drag in progress; then back to the whole box; then ends editing; then clears the selection | The same | The same |

- One edge or line moves with either pair of arrows: → and ↑ raise it.
- On the zone map a light is moved, by drag, key or number, only as far as the walls. One that is partly outside stays there until it is moved, and then may only come back. One longer than the room moves freely while some of it stays inside.
- A press on a part with the pointer also picks that part for the keys.
- **Buttons instead of keys:** the track shows left, right, row up and row down for the selected segment, and the zone map's lights have number fields for each point.
- **The strip** only selects, which the segment list does by keyboard, so it is an image, not a tab stop.

**Shortcuts.** Delete, Escape, Ctrl/⌘+D, Ctrl/⌘+Z, `[` and `]` do nothing while typing in a field. **Delete** removes a segment only with the focus on the segment: its row in the list, which removes that one, or the spectrum, strip or track, which removes the selected one. On a slider, a switch, a button or an open menu it does nothing. Ctrl/⌘+Z takes the Undo a message offers. `[` and `]` are single characters, so Settings can turn them off (WCAG 2.1.4).

**Focus** is never lost when the page changes under it:
- **Another section:** focus goes to the start of the page, and the document's title names the section. "Go to the page", which skips the header and the sections, is the first tab stop. During the first run or a task it leads to the title of the step, never past the photosensitivity warning.
- **A step of a wizard or of zone setup:** its title. When the first run or a task closes: the start of the page. The document's title names the task.
- **A wizard in place** (Hue pairing in Devices, Hue sync in a zone, a source's screen sync): its title, and back to what opened it, to the mode chosen now, or to the start of the page.
- **A button that goes, or is unavailable while something is asked:** the button itself once it is back, else the title of the wizard or sheet around it, else the start of the page. A wizard's own buttons stay focusable while unavailable. Nothing moves the focus to a button that confirms a code.
- **A confirmation or a form that opens in place:** its Cancel button or its first field. Escape cancels it. Closing returns focus to what opened it.
- **One Escape does one thing, the innermost:** in a form with an armed confirm button, the first one disarms the button and the next one closes the form.
- **A segment deleted or duplicated:** the row of the segment that is now selected, or **Add segment** when none is left.
- **A message's button that vanishes on use:** what had focus before it. A message stays while it is hovered or focused.
- An armed confirm button stays armed while it has focus when it was pressed by keyboard; otherwise it disarms after 3 s.

**What screen readers hear:**
- Every button that unfolds something has `aria-expanded` and `aria-controls`.
- Canvases have a name, and a description of what the arrow keys do in the mode the canvas is in, how to change it (Enter starts editing, Escape ends it), and the item and part the keys move. After a key they say what the change came to.
- On a zoomed track or map the view follows what the keys move, once that is out of sight.
- Status changes (offline and back, a failed save and its recovery, a source that asks to join, the audio and output status) and messages are polite live regions. A region speaks only once its text has settled, so a held key, a meter or live data never announces at frame rate. "Unsaved" is shown but not spoken, since every edit passes through it.
- Meters and beat dots are labelled images, never live regions.
- Sliders with a curved scale say their value, not their position.

## Photosensitivity

The flash limiter is off by default ([ADR-0033](../decisions/ADR-0033-flash-limiter-off-by-default.md)), so the UI makes sure people know it exists. Wherever the warning appears in full, it uses ADR-0033's text.
- **First run:** the full warning, before any light is driven, with a primary button "Turn on the flash limiter for all zones" and a secondary "Continue without it". On a controller either one answers the warning on the node, which holds the light output until then ([ADR-0049](../decisions/ADR-0049-holding-light-output-until-the-warning-is-answered.md), proposed):
  - While it is unanswered, the interface opens at the warning, whatever the browser remembers. Once it is answered, no other browser asks.
  - **Output held:** while the node holds its output, every page says "Light output is off until the photosensitivity warning is answered."
  - Someone without an admin key can't answer. They are told so, and can leave it to an admin. That answers nothing: the note stays, with a button that opens the warning again, no section opens, and the next one to open the page gets the warning. Once an admin has answered, in any browser, the page goes on by itself.
- **Switching a limiter off** sends the revision this page has. When the zones changed elsewhere, the limiter stays on and the interface says so; no other edit of a zone sends the limiter at all (ADR-0049 D22).
- **Zone settings:** the flash limiter switch, with a short warning and a link to the full text beside it while it's off.
- **Settings:** the full warning and a switch that turns the limiter on or off for all zones.
- **Ingest tokens:** a short warning where a token is made, as a program can flash the lights as it likes, naming the chosen zones whose limiter is off ([ADR-0050](../decisions/ADR-0050-external-surface-ingest.md) D15).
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
- **Devices asking for access** ([approval requests](../specs/client-api.md#approval-requests)): name, address, request id and when it runs out. The user compares the id with the one the device shows, picks the scope and approves with a second click, which a double-click doesn't count as, or rejects. The pick belongs to that one request and is forgotten with it, and a decision names the request (`instance`), so that a later one with the same id isn't approved in its place. No live event announces a request, so the page reads the list every 5 s, only while the card is open and the page is visible.
- **Remote access:** the switch and the extra host names, applied together by a button. The host names count at once; the switch waits for a restart of FOLO, which the card says for as long as it does. A change that could shut out the browser that makes it (switching off, or taking away the name it uses, in any spelling) asks first; only a browser that needs no key isn't asked about switching off. That takes one of the names the Host check always accepts (`localhost`, `127.0.0.1`, `::1`) and the controller's word that the browser is on its computer, because a container's port or a tunnel has a loopback name too. Any other browser has a session, so **System** also shows it what its key may do, with **Sign out**. Another admin may change the setting while the card is open, so a save names the revision the form was filled from (`If-Match`). When the setting has moved, the node refuses and nothing is saved: the card says what changed, and puts the person's own change on top of the new setting for them to apply.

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
