# Release FOLO

Status: Accepted · Implementation: Not started (the release workflows, installers and signing keys don't exist yet)

For maintainers. The checklist itself is in the [workflow](../process/workflow.md#release-checklist). This page is the order of work, and what to do when something goes wrong. What each workflow must do is in [RB-23](../runbooks/m8-release.md#rb-23-release-pipeline).

## Where this stands

- `.github/workflows/` has only `ci.yml`. There is no `build.yml`, `release.yml`, `docker.yml` or `release-please.yml`.
- Every crate has the version `0.0.0`.
- There is no update signing key, so nodes refuse every update ([rotate the update key](rotate-update-key.md)).
- The clean-room gate is open: nothing may be published until it is closed.

**Nothing can be released today.** These parts can be checked by hand:

| Part | Command |
|---|---|
| The clean-room gate. It must pass before anything is published, Docker images included | `FOLO_RELEASE_GATE=1 uv run pytest tests/test_clean_room_gate.py` (in PowerShell: `$env:FOLO_RELEASE_GATE = "1"`, then the command) |
| The node with the UI in it | `npm ci` and `npm run build` in `ui`, then `cargo build --release -p folo-node` |
| The capture agent for Linux | `cargo build --release -p folo-capture --features portal` |
| The effect engine as one folder | `uv sync --locked --group packaging`, then `uv run pyinstaller --noconfirm packaging/folo-source.spec` |

## Once, before the first release

1. Close the [clean-room gate](../specs/effects/README.md#the-clean-room-rewrite-gate).
2. Finish [RB-19 to RB-23](../runbooks/m8-release.md).
3. Make the update key, store it and build its public half in ([how](rotate-update-key.md#make-the-first-key)).
4. The repository owner makes the release App and stores its secrets ([governance](../process/governance.md#key-custody)).
5. Run a beta all the way through, and update a test node with it.

## Each release (planned)

1. Check that CI is green on the default branch, and that live checks on real devices are done ([testing policy](../process/testing-policy.md)).
2. Read the release pull request. The changelog and the version must be right.
3. Merge it. The tag starts `release.yml`, which runs the gate, builds, signs, and makes a **draft** release.
4. Check the draft:
   - every file is there, with `SHA256SUMS`, `folo-update.json` and `folo-update.json.sig`
   - the checksums match
   - `gh attestation verify <file> --repo D-pranoy/FOLO` accepts the files
   - one installation per platform starts, and an update from the last release works
   - during a key rotation: the signatures are made with [the key that this step needs](rotate-update-key.md#rotate-it)
5. Approve the `release` environment. This publishes the release.
6. Do the steps after a release: the AUR package, the Python client library if it changed, document statuses, the announcement.

## If something is wrong

| When | What to do |
|---|---|
| The draft is bad | Don't approve it. Fix the cause, and make a new version. Keep the draft until the new one is out |
| A published release is bad | Publish a newer version with the fix. **Nodes never go back to an older version**, and never fall back to one ([ADR-0047](../decisions/ADR-0047-update-manifest-and-verification.md)) |
| It must not reach more nodes | Take the release back to a draft. Don't delete it: its files show what nodes got. Nodes that have it keep it until there is a newer one |
| The signing key may have leaked | Stop releasing, and follow [rotate the update key](rotate-update-key.md#if-the-key-leaked) |

Never replace a file in a published release. Its checksum and signature are in the manifest, so nodes would refuse it.
