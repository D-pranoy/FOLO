# Rotate the update key

Status: Accepted · Implementation: Partial (nodes can trust several keys, and can download and apply updates; no key exists, so they refuse every update)

For the lead maintainer and the repository owner. The update signing key signs every release file and the update manifest. Nodes trust only the public keys built into them ([ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md)). Nothing else can add one.

| Part | Where |
|---|---|
| Public keys that nodes trust | The list `BUILT_IN` in `crates/folo-update/src/verify.rs`. Today it is empty, so nodes refuse every update |
| Private key and its password: what releases are signed with | The GitHub secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` |
| Backup of both | Offline, with the repository owner |

The key is a minisign key in the form that [Tauri's updater](https://v2.tauri.app/plugin/updater/#signing-updates) uses. The entries of `BUILT_IN` have the same form: the base64 text of the public key file.

**The rule for everything below: the GitHub secrets decide which key signs.** GitHub doesn't show a secret again, so writing a new one destroys the old one there. Never write them before the step that says so.

Never put the private key or its password in the repository, an issue, a chat or a log.

**To check which key signed a file,** use [minisign](https://jedisct1.github.io/minisign/). Tauri's `.sig` and public key files are minisign's own files in base64, so decode them first:

```
base64 -d <file>.sig > file.minisig
base64 -d <public key file> > key.pub
minisign -V -p key.pub -x file.minisig -m <file>
```

## Make the first key

1. On a trusted computer, make a key pair with a password, using the Tauri command line's `signer generate`. You get a private key file and a public key file.
2. Give the repository owner the private key file and the password for the offline backup.
3. Check the backup: from the backup alone, sign a small test file with `signer sign`. If that fails, make the backup again.
4. Write the private key and the password to the two GitHub secrets.
5. Add the text of the **public** key file to `BUILT_IN`, through a pull request.
6. When steps 3 to 5 are done, delete the **private** key file from the trusted computer.

**The backup matters.** If the private key is lost, no node can ever be updated by itself again. Each one must then be installed by hand.

## Rotate it

Nodes learn the new key from one release, the **bridge**. They still trust only the old key when they receive it, so **the bridge is signed with the OLD key**. A bridge signed with the new key is refused by every node.

| Step | GitHub secrets hold | `BUILT_IN` lists | Releases are signed with |
|---|---|---|---|
| Before | old | old | old |
| 1 to 3: prepare | **old** | old and new | old |
| 4: the bridge | **old** | old and new | **old** |
| 6: switch | new | old and new | new |
| 8: tidy up | new | new | new |

1. On a trusted computer, make the new key pair with a password, using `signer generate`. **Don't touch the GitHub secrets.**
2. Give the repository owner the new private key file and its password for the offline backup, **beside** the old key's backup. Check both backups: from each, sign a small test file with `signer sign`. Go on only when both work.
3. Add the text of the new public key file to `BUILT_IN`, **beside** the old one, through a pull request.
4. Publish the bridge: a release with that change. The secrets still hold the old key, so it is signed with the old key. **Before you approve it,** check the draft: `folo-update.json.sig` and the files' signatures must verify with the **old** public key.
5. Wait until the nodes have the bridge. Each node takes only the newest release, so a node that misses the bridge can't check later ones, and must be updated by hand. Say so in the release notes, and leave plenty of time.
6. Check once more that the old key's offline backup works. Then write the new private key and its password to the two GitHub secrets. This overwrites the old key there.
7. Publish the next release. Check the draft: its signatures must verify with the **new** public key.
8. When no node older than the bridge is supported any more, remove the old public key from `BUILT_IN` and publish that. Only then destroy the old private key and its backup, and check first that the new key's backup works.

If the draft of step 4 turns out to be signed with the new key, don't approve it. Write the old key back to the secrets from the offline backup, and build the bridge again.

## If the key leaked

Someone who has the key can sign files that nodes accept. They also need to get them into FOLO's GitHub releases, so secure those first.

1. Check who can publish releases. Remove access that shouldn't be there, and check the published releases for changes.
2. On a trusted computer, make a new key pair with a password, using `signer generate`. **Don't touch the GitHub secrets.**
3. Give the repository owner the new private key file and its password for the offline backup, and check it: from the backup alone, sign a small test file with `signer sign`.
4. Put the new public key in `BUILT_IN` **in place of** the old one.
5. Publish a release with that change, **signed with the OLD, leaked key**, which the secrets still hold. Nodes trust no other key yet. Before you approve it, check that the draft's signatures verify with the old public key. A node that takes this release stops trusting the leaked key at once.
6. Write the new private key and its password to the two GitHub secrets. Every later release is signed with it.
7. Publish a security advisory. It must say which version people need, and that nodes that missed the release of step 5 must be installed by hand.
