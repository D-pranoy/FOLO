# Rotate the update key

Status: Accepted · Implementation: Partial (nodes can trust several keys; no key exists, and nothing downloads updates yet)

For the lead maintainer and the repository owner. The update signing key signs every release file and the update manifest. Nodes trust only the public keys built into them ([ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md)). Nothing else can add one.

| Part | Where |
|---|---|
| Public keys that nodes trust | The list `BUILT_IN` in `crates/folo-update/src/verify.rs`. Today it is empty, so nodes refuse every update |
| Private key and its password | The GitHub secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` |
| Backup of both | Offline, with the repository owner |

The key is a minisign key in the form that [Tauri's updater](https://v2.tauri.app/plugin/updater/#signing-updates) uses. The entries of `BUILT_IN` have the same form: the base64 text of the public key file.

## Make the first key

1. On a trusted computer, make a key pair with a password, using the Tauri command line's `signer generate`.
2. Give the repository owner the private key and the password for the offline backup. Check that the backup can be read.
3. Store both as the GitHub secrets above. Delete the file from the computer.
4. Add the public key to `BUILT_IN`, through a pull request.

**The backup matters.** If the private key is lost, no node can ever be updated by itself again. Each one must then be installed by hand.

Never put the private key or its password in the repository, an issue, a chat or a log.

## Rotate it

The idea: nodes learn the new key from a release that the old key signed.

1. Make the new key pair as above. Keep the old key.
2. Add the new public key to `BUILT_IN`, **beside** the old one.
3. Publish a release with this change, **signed with the old key**. Call it the bridge.
4. Wait until the nodes have the bridge. Each node takes only the newest release, so a node that misses the bridge can't check later releases, and must be updated by hand. Say so in the release notes, and leave plenty of time.
5. Put the new private key and password in the GitHub secrets. The next releases are signed with it.
6. When no node older than the bridge is supported any more, remove the old public key from `BUILT_IN`, and destroy the old private key and its backup.

## If the key leaked

Someone who has the key can sign files that nodes accept. They also need to get them into FOLO's GitHub releases, so secure those first.

1. Check who can publish releases. Remove access that shouldn't be there, and check the published releases for changes.
2. Make a new key.
3. Publish a release signed with the **old** key whose `BUILT_IN` holds **only the new** public key. Nodes that take it stop trusting the leaked key at once.
4. Switch the secrets to the new key.
5. Publish a security advisory. It must say which version people need, and that older nodes should be installed by hand.
