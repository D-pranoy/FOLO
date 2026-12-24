# ADR-0052: Checking for, approving and ordering updates

Status: Proposed
Date: 2026-12-24

## Context

[ADR-0020](ADR-0020-ota-updates.md) decides that nodes check GitHub Releases, that approvals live on the controller, and that the controller updates first when the source-link protocol changes. [ADR-0047](ADR-0047-update-manifest-and-verification.md) decides which release a node may go to and how it is verified. They leave open:

- What a node sends and to whom when it checks, and what the admin sees when it can't check or refuses an update.
- What exactly an approval covers, and what happens to it when a newer version appears, an install fails or the controller restarts in between.
- What "automatic for patch releases" and "a maintenance window" mean, and in whose time.
- How the controller knows that a release changes the protocol, and how a source hears of its channel.

## Decision

### Checking

- **D1. Requests.** The node asks `api.github.com` for the list of releases, then `github.com` for the manifest and its signature, over HTTPS only, redirects included. It makes the files' addresses itself from the version, and uses none that the list contains, since the list isn't signed. The requests carry the user agent `FOLO` and nothing about the node.
- **D2. Nothing to trust, nothing asked.** A node whose build has no update public key refuses every update, so it doesn't ask. Neither does one without an install-type marker, nor the demo. The node's `message` in the update table says why.
- **D3. On demand** means at once, but at most one check a minute, also after a change of channel: a request within a minute of the last check gets that check's result.
- **D4. A failed check** (no network, say) keeps the update found before. A release that fails its verification takes it away: the node doesn't fall back to an older release (ADR-0047 D9).

### Approvals

- **D5. An approval is for one node and one version.** A newer version needs its own. It ends when the node runs that version or a newer one, when it is skipped, and when installing fails.
- **D6. A failed version isn't tried again by itself,** automatic or not, until an admin approves it again. A source repeats its last failure on every link, so the controller remembers which failure an approval came after, and that one doesn't end it.
- **D7. Skipping** hides a version from the automatic mode and from notifications until a newer one appears. Approving it takes the skip back.
- **D8. Modes.** `approve` (the default): an admin approves each node or several at once. `automatic`: patch releases are approved by themselves, and everything else waits for an admin. `notify`: updates are only shown, and approving is refused.
- **D9. A patch release** for a node is a stable version with the same major and minor numbers as the version it runs, also stable.
- **D10. The maintenance window** is a start and an end in wall-clock time, every day. It may cross midnight. It has an IANA time zone, or else uses the controller's own. With a window, an update *starts installing* only inside it, whether approved by a person or by the mode. The controller's own download doesn't wait for it. A source that is still downloading when the window closes stops, and starts again in the next one.
- **D11. Kept on disk** in `updates.json` in the data folder: the policy, the approvals, the skipped and the failed versions, the source link each source speaks, and on a source its channel. It is node state like `hue-areas.json`: no schema, not in backups, untouched by a restore. A controller that becomes a source forgets its policy, approvals and skipped versions: from then on only its owner decides, and only the owner's window counts. When it can't be read, the node starts with the defaults, which install nothing by themselves.
- **D12. The audit log** names who approved or skipped which version for which node, since a request for several nodes doesn't say it in its path. The automatic mode's updates are in it too, as `policy`.

### Order

- **D13. Controller first.** The controller lets a source go to a version when that is no newer than its own, or when its own check has verified that version and it has the same source-link version (major and minor) as the controller speaks. Otherwise the source's approval waits until the controller has updated. A version the controller knows nothing about therefore waits. So does every source while the controller's own new version is on trial or doesn't run properly: it may still go back, and must not leave its sources ahead of it.
- **D14. An approval that must wait is accepted**, and the table says what it waits for: `controller`, `window` or `offline`. Admins can approve everything at once and leave the order to the controller. Approvals survive its restart.

### Over the source link

- **D15.** `update.check` gets an optional `channel`, which the source keeps. The controller sends it when an admin asks for a check, when the channel changes, and on a source's first link since the controller started. The notifications get the source's `install_type`. This is source link 1.7.
- **D16.** `update.available` is the outcome of a check: the version, or an empty one with the reason in `message` when there is none. A source sends it again on every new link.
- **D17.** An approval holds only as long as the source's link. The controller keeps it and gives it again on the next link, unless it was taken back or its window has closed meanwhile. A source installs only the version its own check has verified. `update.approve` for another one is refused. The controller's word can't make a source install anything FOLO didn't sign.

### In the API

- **D18.** `NodeUpdate` gets the release page's address, the install type, what an approved update waits for, the reason when something is wrong, the progress and the time of the last check. The address is made from the version, not taken from GitHub's answer.
- **D19.** `POST /updates/check` checks every node, and `POST /updates/approve` approves several. A client says which version it showed for each node, and another one is refused: what a person approves is what was on the screen.

- **D20. An install the node can't update,** because a package manager does, its files are read-only or its launcher didn't start it, is told so before anyone approves: `installs` is false, `message` has the instructions, and an approval is refused. The node finds out when it finds the update, without downloading anything.

### Nodes that skipped releases (provisional)

- **D21. No update cuts off a source.** A release speaks two source-link versions: its own and the minor version before. A controller with paired sources therefore refuses a release whose source link is more than one minor version ahead of what any of them speaks, or of another major version: with `cuts_off_sources`, in every mode. It says so in the table, and offers the newest release in between instead. A source goes one minor version at a time too, so it finds the version its controller stops at. So all of them reach the newest release in steps: the controller, its sources, the controller again.
  - What a source speaks is kept in `updates.json` with its pairing, so it counts while the source is off and after the controller's own restart. One that has never said so counts as speaking the oldest version the controller can link with.
  - A release with the source link the controller speaks already is never refused: it cuts off nobody new.
  - A controller without paired sources goes straight to the newest release.
  - The source link of a release comes from its verified manifest. Passing a verified release over is no falling back: one that fails its check still ends the search (ADR-0047 D9). A check reads at most 20 manifests.
  - **Provisional:** a new major version has no release in between, so a controller with sources never installs one by itself. The release that brings one needs a decision of its own.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| The controller checks for all its sources | One request to GitHub | A source's platform and channel are its own, and it must verify by itself anyway |
| Refusing a source's approval until the controller has updated | Nothing waits | The admin has to come back; "approve all" couldn't work |
| The window only for the automatic mode | An approval acts at once | An admin can't say "tonight"; lights restart in the middle of an evening |
| The window in UTC | No time-zone data | People think in local time, and it would move by an hour twice a year |
| Policy in `node.toml` | One settings file | It is changed from the UI, and belongs to the controller role only |
| Showing unverified versions while no key is built in | The admin sees that something new exists | An address and a version nobody vouches for, in the place people trust for updates |

## Consequences

- The window goes by the computer's clock. One without a battery-backed clock can be wrong until it has the time from the network, and might open the window at the wrong hour. A computer that can't tell its own time zone needs a named one.
- An urgent fix waits for the window too. An admin who can't wait turns the window off.
- A controller that doesn't update itself (deb, rpm, AUR, Docker) still checks, so its sources can update when the protocol stays the same. One without a marker (a build from source) doesn't check, so its sources wait until it runs their version.
- A paired source that is one source-link version behind and can't be updated holds its controller back until it is updated by hand or unpaired. The table names it. A source can only claim to be behind, not to be ahead.
- Releases in between have to stay on the releases page, with their manifests.
- The node needs time-zone data. It is built in (`jiff`), so a name means the same on Windows, Linux and in a container.
