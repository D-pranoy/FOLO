# ADR-0053: Applying updates, health and rollback

Status: Proposed
Date: 2026-12-24

## Context

[ADR-0020](ADR-0020-ota-updates.md) decides which installs update themselves and that archives roll back when the new version isn't healthy within 120 seconds. [ADR-0047](ADR-0047-update-manifest-and-verification.md) decides what a trustworthy update is. They leave open:

- **How the A/B folders and the launcher pointer look**, and what switches them. The switch must survive a power loss at any moment.
- **Who rolls back.** A new version that crashes at once can't do it itself.
- **What is remembered across the restart**, so that a bad update is tried once and not for ever.
- **What the download may leave behind**, and what an archive may contain.

## Decision

- **D1. `crates/folo-update-apply`** downloads and applies. `folo-update` still does no network I/O (ADR-0047 D10). The node calls both.
- **D2. Downloads** go over HTTPS only, redirects included, into a folder of the node's own, in a file only its user can read.
  - **The updates folder is private.** The node makes it so that only the system, administrators and itself can write there; a node with administrator rights leaves its own user out. It refuses one that is already there with another owner, wider rights or as a link, and doesn't repair it: what is inside may be someone else's. In `%ProgramData%` every user may create folders.
  - One that breaks off resumes where it stopped, also after a restart of the node. A server that can't resume sends the whole file again.
  - It stops as soon as there are more bytes than the manifest says, when nothing arrives for a minute, after five failures in a row, and after six hours. The next try goes on from there.
  - It uses the proxy that the environment names (`HTTPS_PROXY` and the like). TLS still ends at the real server.
  - The finished file is read back from the disk and must pass all three checks of ADR-0047 D6. A file that doesn't is deleted. If part of it came from an earlier attempt, the download starts over once.
  - Applying takes a type that only these checks can make. There is no other way in and no option to skip one.
- **D3. Archive installs** have the layout of the [archive install specification](../specs/archive-install.md): a **launcher** and its state file, `launcher.json`, at the top, and each version in `versions/<version>/`.
  - An update takes the version out of the archive's one folder, and leaves out what only a first install needs.
  - The new version is unpacked beside the running one, flushed to the disk, checked, and only then renamed into place.
  - `launcher.json` is both the pointer and the record of the trial. It is replaced by a rename, so one atomic step switches the version and notes that it is on trial. At any moment before it, the old version is whole and current.
  - An update writes nothing outside `versions/` and `launcher.json`. The launcher itself isn't updated, so format 1 of `launcher.json` stays readable.
- **D4. Unpacking refuses the whole archive** for any entry that is outside its one folder, is a hard link or a device, has an unsafe name (absolute, with `..`, a drive, a stream, a Windows device name), appears twice, or takes it over 4 GiB or 50,000 entries, counted as it unpacks.
  - **Symbolic links** are allowed in the Linux archive only, because PyInstaller makes them. Each must be relative and lead to something that is in the archive and in the same version's folder, followed through every other link of the archive. They are checked and made after all files are written, so nothing is written through one.
- **D5. A trial.** After a switch the new version is on trial until it reports healthy, at most 120 seconds after its start.
  - **There is one trial.** Whatever ends it without a healthy report ends the update: a crash, an exit, the limit, a power loss, or someone stopping the node in those two minutes. The next start is the previous version.
  - A version that failed is recorded, and isn't applied again until an admin approves it again.
- **D6. The launcher rolls back archive installs.** It starts the current version, watches it while it is on trial, stops it 10 seconds after the limit if it is still there, and switches back. The node only reports that it is healthy, or gives up and exits.
  - Only the node that the launcher watches is on trial. A second node of the same install, with a home of its own, has no part in it.
  - A rollback that can't be written down, on a full disk for example, is logged and done all the same: the previous version runs. A trial whose start can't be noted doesn't begin.
  - After an update the node exits with status 75, and the launcher starts the new version. It starts a node again only when `launcher.json` changed, so it can't loop.
- **D7. The Windows installer** is started detached with `/S /UPDATE`, and `/R` when the node isn't a service, so the app comes back. The node never asks for administrator rights: without them it reports that the installer needs them.
  - The file is held open from its check until the installer has started, so that nobody can write to it or replace it, and it is started by its real path, not through links. If its folder isn't private at that moment, nothing starts.
- **D8. The AppImage** is copied beside the running file, checked again as it is copied, and renamed over it. A lock beside the file allows one update of it at a time, also for nodes with other homes, and each writes under a name of its own. The old file is kept in the node's updates folder until the new one is healthy.
  - `$APPIMAGE` is used only when that file is mounted at `$APPDIR` and the node runs from in there. Another AppImage's variables are inherited by every program started from it. An AppImage that was unpacked isn't updated.
- **D9. The installer and the AppImage don't roll back**, as ADR-0020 D6 says. The same record of the trial, in the updates folder, tells the new version that it is on trial and the admin that it failed, or that the installer never replaced the old version.
- **D10. deb, rpm, AUR and Docker** get a text, the commands and the release's page. Nothing is downloaded or run.
- **D11. An install the node can't replace is treated like D10**, before anything is downloaded: an archive install that its launcher didn't start, and an archive or AppImage in a folder the node can't write to. The node tries to write there, because a service's sandbox doesn't show in the file's rights.
  - This is so for `folo-controller.service`, which runs as a user that may only read `/usr/lib/folo`. The versions aren't moved to its data folder: the service could then replace the program it runs.
- **D12. The documents are copied before an update, and never put back by FOLO.** A node refuses documents of a newer FOLO ([ADR-0034](ADR-0034-the-node-process.md) D11), so after a rollback the old version may refuse what the new one saved.
  - Before the first start of the new version, when no node runs, the launcher copies `node.toml`, the documents, `secrets.json`, `led-counts.json`, `hue-areas.json` and `hue-sync.json` into `updates/before-update/`. The library isn't copied. If the copy fails, the new version isn't started and the update has failed. A document that is a link makes the node refuse the update.
  - A rollback leaves the documents as they are. The copy stays until a later update is healthy, also when someone has read the notice, and the notice of the failed update says where it is and how to put it back.
  - **A launcher with administrator rights, as root, or on another user's data folder makes no copy, removes none** and says so: it keeps away from folders that others may write to.
  - While a node still runs with the same home, the launcher decides nothing about an open trial. It ends with status 3 if the node is still there after three seconds.
  - The Windows installer and the AppImage make no copy. Their notice says that settings saved by the new version may not work in the old one, and to use a backup.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| A symbolic link as the pointer | Well known on Linux | Needs rights on Windows, and the trial would need a second file that can disagree with it |
| Two fixed folders, `a` and `b` | Nothing to clean up | The folder says nothing about its version; a half-written one looks like a good one |
| The new version rolls itself back | No launcher | A version that can't start can't roll back |
| The service manager rolls back | No launcher of our own | Doesn't exist for portable installs, and differs per system |
| Several trials before giving up | A power loss in the first two minutes doesn't cost the update | A version that damages something does it several times |
| The launcher puts the documents back by itself | Nothing for a person to do | They can't be switched in one step: they share the data folder with the library, the logs and the updates, and `node.toml` may be on another drive. A restore that breaks off mixes two versions, and with administrator rights it could be led to write elsewhere |

## Provisional, for the maintainers

- After a rollback a person may have to put the documents back by hand (D12). The safe choice: no released version changes a schema yet, and the first that does can make this easier.
- Stopping the node on purpose during the two minutes gives up the update (D5). The safe choice: a version is trusted only once it has reported healthy.
- The node doesn't raise a Windows administrator prompt (D7). In user mode the desktop app can start the installer instead (RB-19).

## Consequences

- **Known limits:**
  - On Windows the launcher hears Ctrl+C only. When the console is closed or Windows shuts down during a trial, the update is given up. It can't be a Windows service either, because it doesn't talk to the service manager. RB-20 decides what starts a headless service.
  - An update deletes every version but the running one. A second node of the same install that still runs an older one loses its files.
  - Only the last failed version is remembered. After a newer one was tried, the older one counts as new again.
  - The next update replaces the copy, also when it wasn't put back. Where no copy is made, an older one stays, and a notice may name that one.
  - A start with administrator rights and a normal one refuse each other's `updates/` folder, so updates stop until someone deletes it.
  - A headless install that runs with administrator rights is only as safe as its folder: unpack it where only administrators can write.
- **Packaging** (RB-19 to RB-23) builds the archives to the [specification](../specs/archive-install.md): the launcher, `launcher.json` and the version's folder. Until then an archive holds only the version's files: nodes can update from it, but an install made from it has no launcher and is updated by hand (D11).
- **Portable mode: still to do in the node.** `portable.ini` and `data` are beside the launcher, not in the version's folder, which an update replaces. Today the node looks for them beside its own executable, as [folders](../architecture/control-plane.md#folders) says, and so an install behind the launcher would come up empty. The node must ask `launcher_folder` first, and that document changes with it. **No archive with a launcher may be published before that.**
- **The data folder** may not be in `versions/`, and may not contain the program: an install like that is refused.
- **`%ProgramData%\FOLO` must be protected** ([RB-20](../runbooks/m8-release.md#rb-20-windows-service-and-installer)): made by the installer so that only the system, administrators and the service's account can write there. Otherwise another user can own the folder above `updates/`. They can't get a program run that way, but they can stop updates.
- On Windows, stopping an unhealthy node by force doesn't stop its own child processes. They end when their link to it closes ([ADR-0032](ADR-0032-local-source-link.md)).
- New dependencies: `tar` (MIT or Apache-2.0) and, through it, `filetime` (MIT or Apache-2.0).
- To verify with real packages: the NSIS flags with the real installer, how the AppImage's mount is named, and a power cut during a switch on NTFS, ext4 and Btrfs.
