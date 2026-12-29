# Update manifest

Status: Accepted · Implementation: Partial (`crates/folo-update` reads and verifies it, and the node fetches it once a public key is built in; nothing writes it yet)

`folo-update.json` tells nodes what a release contains. Decided in [ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md); how nodes use it is in [updates](../architecture/updates.md).

## Files

Every release carries both, under exactly these names:

| File | Content |
|---|---|
| `folo-update.json` | The manifest: UTF-8 JSON, at most 1 MiB |
| `folo-update.json.sig` | Its signature by the update signing key, at most 32 KiB |

A signature is the base64 (standard alphabet, padded) of a [minisign](https://jedisct1.github.io/minisign/) signature file, as Tauri's signer writes it. It must be of the pre-hashed kind.

## Format 1

```json
{
  "format": 1,
  "version": "1.2.0",
  "source_link": "1.4",
  "artifacts": [
    {
      "install_type": "linux-headless",
      "arch": "x86_64",
      "file": "folo_1.2.0_linux_x64.tar.gz",
      "size": 48210944,
      "sha256": "…64 lower-case hex digits…",
      "signature": "…the content of the file's .sig…"
    }
  ]
}
```

| Member | Rule |
|---|---|
| `format` | `1` |
| `version` | The release's version, equal to its tag without the `v` |
| `source_link` | The [source link](source-link.md)'s contract version in this release, `major.minor` with an optional patch. When it changes, the controller updates first |
| `install_type` | An id of the [marker](#install-type-marker) |
| `arch` | `x86_64` or `aarch64` |
| `file` | The artifact's name in the same release: 1 to 128 letters, digits, `.`, `_` and `-`, starting with a letter or digit and not ending in a dot |
| `size` | In bytes, 1 to 2 GiB |
| `sha256` | Of the file |
| `signature` | Of the file |

- Every member is required. An install type and architecture appear together at most once.
- Two install types may name the same file.
- `deb`, `rpm`, `aur` and `docker` need no entry: those installs are only told about the version.
- Readers ignore members they don't know, and entries whose install type or architecture they don't know. Those entries still follow the rules for `file`, `size` and `sha256`.
- One broken rule refuses the whole manifest.

## Install-type marker

A file named `install-type` beside the node's executable, written by the packaging. It holds one id, with an optional line end:

`windows-installer` · `windows-portable` · `windows-headless` · `linux-headless` · `appimage` · `deb` · `rpm` · `aur` · `docker`
