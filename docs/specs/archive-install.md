# Archive install

Status: Proposed · Implementation: Partial (`crates/folo-update-apply` updates, launches and rolls back; no packaging makes the archives yet)

The layout of the installs that come as an archive (`windows-portable`, `windows-headless`, `linux-headless`), and of the archives themselves. Decided in [ADR-0053](../decisions/ADR-0053-applying-updates.md); how updates use it is in [updates](../architecture/updates.md).

## Layout

```
folo                      the launcher (folo.exe on Windows)
launcher.json             which version it starts
launcher.lock             held while a launcher runs
update.lock               held while an update is applied
portable.ini, data/       portable installs only
versions/
  1.2.0/
    <program>             what the launcher starts
    install-type          the marker
    …                     everything else of that version
  1.1.0/                  the version before, until the next update
```

- The node's executable is directly in its version's folder, beside the [marker](update-manifest.md#install-type-marker).
- The node looks for `portable.ini` and `data` beside the launcher. **Not implemented yet:** it still looks beside its own executable.
- Nothing of the user's is in `versions/`: updates delete folders there.
- A service or a shortcut starts the launcher, never a program in `versions/`.

## `launcher.json`

```json
{
  "format": 1,
  "program": "folo",
  "current": "1.2.0",
  "trial": {
    "previous": "1.1.0",
    "started": false,
    "documents": { "home": "/home/ada/.config/folo", "data": "/home/ada/.local/share/folo" }
  },
  "failed": "1.1.5"
}
```

| Member | Rule |
|---|---|
| `format` | `1` |
| `program` | The plain name of the file in the version's folder that the launcher starts |
| `current` | The version it starts: a release version, and so the folder's name |
| `trial` | Only while `current` hasn't reported healthy. `previous` is the version to go back to; `started` says whether the one trial has begun. `documents` names the home and the data folder of the node that applied the update, whose documents are copied before the trial |
| `failed` | Only after an update failed: the version that isn't applied again by itself |

- The file is only ever replaced as a whole: written beside it, flushed, renamed.
- Members a program doesn't know are kept.
- The archive of a release holds the file with `format`, `program` and `current` only.

## The launcher

1. If the command isn't one that runs the node (`folo status`, `folo --version`), it starts the current version with the same arguments and does nothing else. Otherwise it takes `launcher.lock`. If another launcher keeps that for two seconds, or the launcher may not write to its folder (another user's install, or a read-only system), it also starts the current version and does nothing else, with a warning: that node isn't watched and doesn't update itself.
2. If a trial is open and a node holds the `folo.lock` of the home in `documents`, it changes nothing and ends with status 3. If the trial has already started, it ended without a healthy report: the launcher goes back to `previous` and records `failed`. The documents stay as they are.
3. If a trial hasn't started, it copies the documents, notes that the trial has started, and starts the new version.
4. It starts `versions/<current>/<program>` with its own arguments and `FOLO_LAUNCHER=1`, and waits for it.
5. During a trial it goes back to `previous` when the program ends, or is still not healthy 130 seconds after its start. It then starts the previous version, unless the program was stopped on purpose (status 0, or a stop signal).
6. When the program exits with status 75 and `launcher.json` names another version than before, it starts again at step 2. Otherwise it exits with the program's status.

## The archive

- `windows-*`: a zip with stored or deflated entries. `linux-headless`: a gzip-compressed tar.
- **One folder holds everything.** It has the archive's name without `.zip` or `.tar.gz`, such as `folo_1.2.0_linux_x64/`.
- In that folder is one of these:
  - **the version's files**, as they are in `versions/<version>/`. Only an update can use such an archive.
  - **the whole layout above**, with one version. This one also serves a first install. An update takes `versions/<version>/` and leaves the rest.
- `portable.ini` belongs beside the launcher. An update leaves out one that is among the version's files.
- Entry names are relative and use `/`, without `.` or `..` parts. Every part must also be a valid name on Windows. In a zip, two names may not differ only in case.
- Only files, folders and, in the Linux archive, **symbolic links**: relative, leading to a file or folder that is in the archive and in the same version's folder. No hard links, no devices.
- At most 50,000 entries and 4 GiB unpacked.
- Of the file modes only "executable" is kept.
