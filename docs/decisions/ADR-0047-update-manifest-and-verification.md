# ADR-0047: The update manifest and its verification

Status: Accepted
Date: 2026-12-23

## Context

[ADR-0020](ADR-0020-ota-updates.md) decides that artifacts are signed with the update signing key, verified with `minisign-verify` against a public key built into FOLO, and listed in `folo-update.json`. It leaves open:

- **What the manifest says**, and whether anything vouches for it. A signature over an artifact proves who made the file, not which version, install type or architecture it is. With an unsigned manifest, someone who can change a release could offer an old, correctly signed artifact as a new version.
- **Which versions a channel offers**, and what happens to a node that leaves the beta channel.
- **What the packaging's marker looks like.**
- **What a node does before the update signing key exists.** It doesn't yet ([governance](../process/governance.md#key-custody)).

## Decision

- **D1. Versions.** A release version is `X.Y.Z` or `X.Y.Z-beta.N`, at most 32 characters, tagged `v<version>`. Other pre-releases, build metadata and other tags are ignored. The order is SemVer's.
  - **Stable** offers stable versions. **Beta** offers betas and stable versions.
  - Only a strictly newer version is offered. **There is no downgrade:** a node that leaves the beta channel waits for a stable version newer than its beta.
- **D2. The marker** is a file named `install-type` in the folder of the node's executable. It holds one id: `windows-installer`, `windows-portable`, `windows-headless`, `linux-headless`, `appimage`, `deb`, `rpm`, `aur` or `docker`. Without a marker the node came from no package, and it isn't updated. An unknown id is an error.
- **D3. Signatures** are in Tauri's form: the base64 of a minisign signature file; public keys likewise. Only minisign's pre-hashed signatures count, not its old form over the whole file.
- **D4. The manifest is signed too**, with the same key, in `folo-update.json.sig`. The node verifies the signature over the exact bytes before it reads any of them. The [specification](../specs/update-manifest.md) defines the format.
- **D5. The manifest must fit its release and the node:** its version equals the release's tag, the channel offers it over the running version, and it lists an artifact for the node's install type and architecture (for installs that update themselves).
- **D6. An artifact passes three checks, always all of them:** its size, its SHA-256 and its own signature. A download longer than the manifest says stops at once.
- **D7. Keys.** FOLO holds a list of public keys, so both are trusted during a rotation. **Until the update signing key exists the list is empty, and a node refuses every update.** There is no setting, flag or variable that adds a key or skips a check.
- **D8. Checks** happen 1 to 10 minutes after the node starts and then every 24 to 25 hours, at random within those ranges, and on demand.
- **D9. The list of releases is only a pointer.** GitHub's answer isn't signed. The node takes the newest release its channel offers that has both manifest files. When that release fails a check, the node reports it and does **not** fall back to an older one.
- **D10. `crates/folo-update`** decides all of this and does no network I/O. The node fetches.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Only the artifacts are signed | One signature per file, as in Tauri | Version, install type and architecture are unprotected: old or wrong files can be passed off as updates |
| The version in each signature's trusted comment | No second kind of signature | Every signing step must write it exactly; install type, architecture and protocol version still need a home |
| Only the manifest is signed | The SHA-256 in it already covers each artifact | ADR-0020 D2 wants artifacts signed, and a downloaded file couldn't be checked by itself |
| The Update Framework (TUF) | Also covers expiry and key roles | Far more machinery and keys than one project with one signer can look after |

## Consequences

- [RB-23](../runbooks/m8-release.md#rb-23-release-pipeline) signs the manifest as its last signing step and uploads `folo-update.json.sig`. The packaging writes the marker (RB-19 to RB-22).
- Someone who controls the release page can **hide** releases. Nodes then stay on their version, or go only as far as a signed release that is still shown, even one that was superseded or withdrawn. Manifests don't expire, and nothing tells the node. It can't be made to install anything FOLO didn't sign, or anything older than what it runs.
- Someone who holds the signing key can ship anything. Key custody and approvals are the defence.
- The format has room to grow: readers ignore members, install types and architectures they don't know. A change they can't ignore gets a new file name beside the old one, or installed nodes could never read their next update.
- A node that missed the release that added the new key refuses every release signed only with the new key, and by D9 it doesn't go back to the earlier one. It needs a manual update, so the old key keeps signing for as long as such nodes should update by themselves.
- Nothing in FOLO takes updates from `latest.json`, the manifest in Tauri's format that releases also carry: it has none of the protection of D4 and D5.
- Lost keys: if the signing key is lost before a rotation, installed nodes need a manual update.
