# Updates (OTA)

Status: Accepted · Implementation: Partial (`crates/folo-update`: versions, channels, the marker, the manifest and its checks; `crates/folo-update-apply`: downloads, applying, health and rollback; the node: checking, approvals, the policy, the order, and applying. No update public key is built in, so nodes refuse every update, and no release exists to update to)

Decided in [ADR-0020](../decisions/ADR-0020-ota-updates.md), the manifest and its checks in [ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md), approvals, the policy and the order in [ADR-0052](../decisions/ADR-0052-approving-and-ordering-updates.md) (proposed), and downloading, applying and rolling back in [ADR-0053](../decisions/ADR-0053-applying-updates.md) (proposed).

## Release channels

- **Stable:** tags `vX.Y.Z`.
- **Beta:** tags `vX.Y.Z-beta.N`. Betas are checkpoints towards the same stable version. The beta channel also offers stable versions.
- Nodes only move to a newer version. One that leaves the beta channel waits for a stable version newer than its beta.

## Artifacts and signatures

- Every release artifact is signed with the **update signing key**, in the minisign-compatible format used by Tauri's updater, and listed with its SHA-256.
- Two manifests:
  - `latest.json` (Tauri format); nothing in FOLO takes updates from it
  - `folo-update.json`: every artifact by install type and architecture ([specification](../specs/update-manifest.md)), itself signed in `folo-update.json.sig`
- The public key is built into the node and the desktop app. Verification can't be turned off. Until the update signing key exists, no key is built in: nodes refuse every update, don't ask for any, and say so in the update table.
- Releases also carry `SHA256SUMS` and build-provenance attestations ([ADR-0019](../decisions/ADR-0019-ci-cd-versioning-and-releases.md)).

## Flow

1. **Check.** Each node checks GitHub Releases every 24 hours (with jitter) and on demand. Sources report what they find to their owner controller.
2. **Approve.** The controller's update policy decides what needs approval:
   - manual per node (the default)
   - automatic for patch releases
   - a maintenance window, for either: a daily time in which installing may start

   Admins approve per node or in bulk, in the UI or through an admin-scoped client. An approval is for one version. A version that failed isn't tried again until it is approved again.
3. **Order.** When the source-link protocol version changes, the controller updates first: an approved source waits until then, and the update table says so. Nodes that skipped releases go in steps, so that no source is cut off. Controllers support sources of the same major version and up to one minor version older.
4. **Apply.** The node downloads, verifies the signature and checksum, and applies the update for its install type (table below).
5. **Health.** After restarting, the node must report healthy within 120 seconds. Otherwise:
   - archive-based installs roll back automatically. Their documents stay as the new version left them; a copy from before the update is kept
   - the Windows installer and the AppImage notify the admin

   The notice of a failed update says that settings saved by the new version may not work in the old one, and where the copy is, if there is one ([ADR-0053](../decisions/ADR-0053-applying-updates.md) D12).

   A version that failed and still runs, where nothing rolls back, holds the updates of the sources back until an admin approves it as it is or a newer one runs. So does a record of the last update that can't be read, since this version may be on trial then. Without a launcher, that is `updates/update-state.json` in the data folder: remove it and start FOLO again. With one it is `launcher.json`: unpack the version's archive over the install again.

   There is one attempt: a version that failed isn't applied again until an admin approves it again.
6. **Report.** Results appear in the update table on the controller.

## Apply step by install type

The install type is recorded by the packaging as a [marker file](../specs/update-manifest.md#install-type-marker). A node without one came from no package and isn't updated.

| Install type | Applied by | Method |
|---|---|---|
| Windows installer (desktop or service) | Node | Runs the signed installer detached and silently with `/UPDATE`. Hooks keep the service and start-at-sign-in choices. |
| Windows portable / headless archives | Node | A/B version folders behind a launcher pointer ([layout](../specs/archive-install.md)) |
| AppImage | Node | Atomic replacement of the AppImage file, then re-launch |
| Archives and AppImages that the node can't write to, and archives without their launcher | Admin | Notify only, with instructions, before any download. `folo-controller.service` is one: its user may only read `/usr/lib/folo`, so the service can't replace the program it runs |
| deb, rpm, AUR | Package manager | Notify only, with instructions |
| Docker | Container manager | Notify only (`docker compose pull && docker compose up -d`) |

- The node updates itself and its source workers as one versioned unit.
- The desktop app shows progress for its local node and is updated by the same flow.
