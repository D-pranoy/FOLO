//! Downloading an artifact, and the proof that it is the right one
//! (ADR-0053 D2, ADR-0047 D6).

use std::fs::{self, File, OpenOptions};
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use folo_store::files::{restrict, sync_dir};
use folo_update::{Artifact, InstallType, ReleaseVersion, Update, UpdateError};
use futures_util::StreamExt as _;

use crate::private;
use crate::state::retry;
use crate::{ApplyError, Fetch, FetchError, HttpsUrl, Installed, Plan};

/// The folder of the downloads, in the updates folder. Everything in it is ours.
const FOLDER: &str = "download";
/// Getting this much further starts the count of failures over.
const PROGRESS: u64 = 1024 * 1024;

/// How long a download keeps trying.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// Failures in a row before it gives up.
    pub failures: u32,
    /// The wait after a failure, doubled with each one.
    pub pause: Duration,
    /// How long nothing may arrive.
    pub stall: Duration,
    /// How long all of it may take. The next call goes on from there.
    pub whole: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            failures: 5,
            pause: Duration::from_secs(2),
            stall: Duration::from_secs(60),
            whole: Duration::from_hours(6),
        }
    }
}

/// A downloaded artifact whose size, SHA-256 and signature were right when it
/// was read back from the disk. Only that check makes one, and applying an
/// update takes nothing else.
#[derive(Debug)]
pub struct Verified {
    version: ReleaseVersion,
    artifact: Artifact,
    #[cfg(any(test, not(windows)))]
    path: PathBuf,
    /// The very file that was checked, held open. On Windows nobody can
    /// write to it, replace it or delete it until this is dropped.
    file: File,
}

impl Verified {
    fn open(update: &Update, path: &Path) -> Result<Self, ApplyError> {
        let artifact = update
            .artifact
            .clone()
            .ok_or(ApplyError::NothingToDownload)?;
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(ApplyError::Refused(UpdateError::Io(std::io::Error::other(
                "the download isn't a file",
            ))));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_SHARE_READ: u32 = 1;
            options.share_mode(FILE_SHARE_READ);
        }
        let file = retry(|| options.open(path))?;
        artifact.verify(&file)?;
        Ok(Self {
            version: update.version.clone(),
            artifact,
            #[cfg(any(test, not(windows)))]
            path: path.to_owned(),
            file,
        })
    }

    /// The version it brings.
    #[must_use]
    pub fn version(&self) -> &ReleaseVersion {
        &self.version
    }

    pub(crate) fn artifact(&self) -> &Artifact {
        &self.artifact
    }

    #[cfg(test)]
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The path to start it by, and its folder, held. The file has been open
    /// without write or delete sharing since before its check, so its real
    /// path still leads to it, and nobody can put a file beside it.
    #[cfg(windows)]
    pub(crate) fn to_run(&self) -> Result<(PathBuf, File), ApplyError> {
        let path = private::real_path(&self.file)?;
        let folder = path.parent().unwrap_or(&path);
        let held = private::check(folder, true)?;
        Ok((path, held))
    }

    /// Only Windows can keep a file as it is until it has been started.
    #[cfg(not(windows))]
    pub(crate) fn to_run(&self) -> Result<(PathBuf, File), ApplyError> {
        let folder = self.path.parent().unwrap_or(&self.path);
        Ok((self.path.clone(), private::check(folder, true)?))
    }

    pub(crate) fn file(&self) -> &File {
        &self.file
    }
}

/// Downloads artifacts into the node's updates folder, one at a time.
pub struct Downloader {
    fetch: Arc<dyn Fetch>,
    installed: Installed,
    folder: PathBuf,
    patience: Patience,
    one: tokio::sync::Mutex<()>,
}

impl Downloader {
    #[must_use]
    pub fn new(fetch: Arc<dyn Fetch>, installed: Installed) -> Self {
        Self {
            fetch,
            folder: installed.updates().join(FOLDER),
            installed,
            patience: Patience::default(),
            one: tokio::sync::Mutex::new(()),
        }
    }

    #[must_use]
    pub fn with_patience(mut self, patience: Patience) -> Self {
        self.patience = patience;
        self
    }

    /// The update's artifact if it was downloaded before, checked again.
    /// One that is no longer right is deleted.
    pub async fn ready(&self, update: &Update) -> Option<Verified> {
        let _one = self.one.lock().await;
        self.already(update).await.unwrap_or_else(|why| {
            log::warn!("updates: an earlier download can't be used: {why}");
            None
        })
    }

    /// An earlier download, checked again. An error means that it couldn't be
    /// read now; what is wrong is `None`.
    async fn already(&self, update: &Update) -> Result<Option<Verified>, ApplyError> {
        let Some(artifact) = &update.artifact else {
            return Ok(None);
        };
        let _held = self.private()?;
        let path = self.folder.join(&artifact.file);
        if !path.exists() {
            return Ok(None);
        }
        match check(update, path).await {
            Ok(verified) => Ok(Some(verified)),
            Err(ApplyError::Refused(why)) if !matches!(why, UpdateError::Io(_)) => {
                log::warn!("updates: an earlier download is no use: {why}");
                Ok(None)
            }
            Err(why) => Err(why),
        }
    }

    /// Downloads the update's artifact from `url`, and checks it. An install
    /// that couldn't take the update is refused before anything is fetched:
    /// with [`ApplyError::ByHand`] and what to tell the admin, or with the
    /// error of [`Strategy::plan`](crate::Strategy::plan). What an
    /// earlier call left is used: a finished file, or the start of one.
    /// `progress` hears how many bytes there are so far; the artifact's
    /// `size` is the whole.
    ///
    /// # Errors
    ///
    /// When the server refuses, the connection keeps failing, the disk is
    /// full, or the file isn't the one the manifest describes.
    pub async fn download(
        &self,
        update: &Update,
        url: &HttpsUrl,
        mut progress: impl FnMut(u64) + Send,
    ) -> Result<Verified, ApplyError> {
        let artifact = update
            .artifact
            .as_ref()
            .ok_or(ApplyError::NothingToDownload)?;
        let _one = self.one.lock().await;
        self.applicable(&update.version).await?;
        if let Some(verified) = self.already(update).await? {
            progress(artifact.size);
            return Ok(verified);
        }
        let _held = self.private()?;
        let path = self.folder.join(&artifact.file);
        let mut part = Part::open(&self.folder, artifact)?;
        loop {
            let filled = self.fill(&mut part, artifact, url, &mut progress);
            tokio::time::timeout(self.patience.whole, filled)
                .await
                .map_err(|_| FetchError::Network("it took too long".to_owned()))??;
            let from_before = part.resumed;
            part.finish(&path)?;
            match check(update, path.clone()).await {
                Ok(verified) => return Ok(verified),
                // An old start may belong to another file: once from the beginning
                Err(why) if from_before => {
                    log::warn!("updates: a resumed download is wrong, starting over: {why}");
                    part = Part::open(&self.folder, artifact)?;
                }
                Err(why) => return Err(why),
            }
        }
    }

    /// Makes sure that only the node can write to its folders. The result
    /// keeps them where they are while they are used.
    fn private(&self) -> Result<[File; 2], ApplyError> {
        let needed = self.installed.install_type == InstallType::WindowsInstaller;
        Ok([
            private::folder(&self.installed.updates(), needed)?,
            private::folder(&self.folder, needed)?,
        ])
    }

    /// Whether this install could take `version`.
    async fn applicable(&self, version: &ReleaseVersion) -> Result<(), ApplyError> {
        let (installed, version) = (self.installed.clone(), version.clone());
        let plan = tokio::task::spawn_blocking(move || installed.strategy()?.plan(&version))
            .await
            .map_err(|why| ApplyError::Io(std::io::Error::other(why)))??;
        match plan {
            Plan::Tell(how) => Err(ApplyError::ByHand(how)),
            _ => Ok(()),
        }
    }

    /// Fetches until the part is as long as the artifact.
    async fn fill(
        &self,
        part: &mut Part,
        artifact: &Artifact,
        url: &HttpsUrl,
        progress: &mut (impl FnMut(u64) + Send),
    ) -> Result<(), ApplyError> {
        let mut failures = 0;
        let mut best = part.length;
        while part.length < artifact.size {
            let Err(why) = self.attempt(part, artifact, url, progress).await else {
                continue;
            };
            let ApplyError::Fetch(fetch) = &why else {
                return Err(why);
            };
            if !fetch.is_passing() {
                return Err(why);
            }
            if *fetch == FetchError::Status(416) {
                part.restart()?;
            }
            if part.length >= best.saturating_add(PROGRESS) {
                best = part.length;
                failures = 0;
            }
            failures += 1;
            if failures >= self.patience.failures {
                return Err(why);
            }
            log::info!(
                "updates: the download stopped at {} of {} bytes: {fetch}",
                part.length,
                artifact.size
            );
            let pause = self.patience.pause * 2u32.saturating_pow(failures - 1);
            tokio::time::sleep(pause).await;
        }
        Ok(())
    }

    /// One request, for what is missing. An `Ok` means that the file is whole.
    async fn attempt(
        &self,
        part: &mut Part,
        artifact: &Artifact,
        url: &HttpsUrl,
        progress: &mut (impl FnMut(u64) + Send),
    ) -> Result<(), ApplyError> {
        let stalled = |_| FetchError::Network("nothing arrived for too long".to_owned());
        let mut answer =
            tokio::time::timeout(self.patience.stall, self.fetch.get(url, part.length))
                .await
                .map_err(stalled)??;
        if let Some(total) = answer.total
            && total != artifact.size
        {
            return Err(wrong_size(artifact, total));
        }
        if answer.start != part.length {
            if answer.start != 0 {
                let why = format!("it starts at byte {}", answer.start);
                return Err(FetchError::BadAnswer(why).into());
            }
            part.restart()?; // the server doesn't resume
        }
        while let Some(chunk) = tokio::time::timeout(self.patience.stall, answer.body.next())
            .await
            .map_err(stalled)?
        {
            let chunk = chunk?;
            let length = part.length.saturating_add(chunk.len() as u64);
            if length > artifact.size {
                part.restart()?; // nothing of it can be right
                return Err(wrong_size(artifact, length));
            }
            part.append(&chunk)?;
            progress(part.length);
        }
        if part.length < artifact.size {
            return Err(FetchError::Network("the connection broke off".to_owned()).into());
        }
        Ok(())
    }
}

fn wrong_size(artifact: &Artifact, got: u64) -> ApplyError {
    ApplyError::Refused(UpdateError::WrongSize {
        expected: artifact.size,
        got,
    })
}

/// Opens and verifies `path`, off the async runtime: it reads the whole file.
/// A file with the wrong content is deleted; one that can't be read now isn't.
async fn check(update: &Update, path: PathBuf) -> Result<Verified, ApplyError> {
    let update = update.clone();
    tokio::task::spawn_blocking(move || {
        Verified::open(&update, &path).inspect_err(|why| {
            let unread = matches!(
                why,
                ApplyError::Io(_) | ApplyError::Refused(UpdateError::Io(_))
            );
            if !unread {
                let _ = fs::remove_file(&path);
            }
        })
    })
    .await
    .map_err(|why| ApplyError::Io(std::io::Error::other(why)))?
}

/// The unfinished file, `<name>.part`.
struct Part {
    path: PathBuf,
    /// `None` once it is finished.
    file: Option<File>,
    length: u64,
    /// Whether it began with bytes of an earlier call.
    resumed: bool,
}

impl Part {
    /// Opens the part of `artifact`, and clears the folder of everything else.
    fn open(folder: &Path, artifact: &Artifact) -> Result<Self, ApplyError> {
        let name = format!("{}.part", artifact.file);
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let usable = entry.file_name().to_string_lossy() == name.as_str()
                && fs::symlink_metadata(entry.path())
                    .is_ok_and(|meta| meta.is_file() && meta.len() <= artifact.size);
            if usable {
                continue;
            }
            // A link is removed, not followed
            let removed = if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())
            } else {
                fs::remove_file(entry.path())
            };
            removed?;
        }
        let path = folder.join(name);
        let file = if path.exists() {
            restrict(&path)?;
            let mut file = OpenOptions::new().write(true).open(&path)?;
            file.seek(SeekFrom::End(0))?;
            file
        } else {
            create_private(&path)?
        };
        let length = file.metadata()?.len();
        Ok(Self {
            path,
            file: Some(file),
            length,
            resumed: length > 0,
        })
    }

    fn file(&mut self) -> std::io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("the download is already finished"))
    }

    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.file()?.write_all(bytes)?;
        self.length += bytes.len() as u64;
        Ok(())
    }

    fn restart(&mut self) -> std::io::Result<()> {
        let file = self.file()?;
        file.set_len(0)?;
        file.rewind()?;
        self.length = 0;
        self.resumed = false;
        Ok(())
    }

    /// Flushes the file and gives it its name.
    fn finish(&mut self, path: &Path) -> std::io::Result<()> {
        self.file()?.sync_all()?;
        self.file = None;
        retry(|| fs::rename(&self.path, path))?;
        if let Some(folder) = path.parent() {
            sync_dir(folder);
        }
        Ok(())
    }
}

/// A new file that only its owner can read or write. It is private before it
/// has any content.
fn create_private(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    restrict(path)?;
    Ok(file)
}

/// Lets the other modules' tests make a checked download.
#[cfg(test)]
pub(crate) fn verified(update: &Update, updates: &Path, bytes: &[u8]) -> Verified {
    let folder = updates.join(FOLDER);
    private::folder(updates, true).unwrap();
    private::folder(&folder, true).unwrap();
    let path = folder.join(&update.artifact.as_ref().unwrap().file);
    fs::write(&path, bytes).unwrap();
    Verified::open(update, &path).unwrap()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use bytes::Bytes;
    use folo_update::InstallType;
    use futures_util::future::BoxFuture;

    use super::*;
    use crate::Answer;
    use crate::documents::UPDATES;
    use crate::testing::{Claims, Folder, archive_install, claimed, noise, update, v, write_state};

    /// The one that needs nothing on the disk to be ready for an update.
    const KIND: InstallType = InstallType::WindowsInstaller;
    const NAME: &str = "FOLO_x64-setup.exe";

    /// How the server treats one request.
    #[derive(Clone, Copy)]
    enum Turn {
        /// Sends what was asked for.
        Serve,
        /// Breaks off after so many bytes.
        Cut(usize),
        /// Ends early, as if that were all.
        End(usize),
        /// Sends the whole file, whatever was asked for.
        Whole,
        /// Sends nothing, for ever.
        Stall,
        Status(u16),
    }

    struct Server {
        bytes: Vec<u8>,
        /// Whether answers carry the file's length.
        says_total: bool,
        turns: Mutex<VecDeque<Turn>>,
        /// Where each request started.
        asked: Mutex<Vec<u64>>,
    }

    impl Fetch for Server {
        fn get<'a>(
            &'a self,
            _url: &'a HttpsUrl,
            from: u64,
        ) -> BoxFuture<'a, Result<Answer, FetchError>> {
            self.asked.lock().unwrap().push(from);
            let turn = self.turns.lock().unwrap().pop_front();
            let turn = turn.unwrap_or(Turn::Serve);
            Box::pin(async move {
                let start = match turn {
                    Turn::Status(code) => return Err(FetchError::Status(code)),
                    Turn::Whole => 0,
                    _ => usize::try_from(from).unwrap(),
                };
                let rest = &self.bytes[start.min(self.bytes.len())..];
                let (rest, end) = match turn {
                    Turn::Cut(n) => (
                        &rest[..n.min(rest.len())],
                        Some(Err(FetchError::Network("cut".to_owned()))),
                    ),
                    Turn::End(n) => (&rest[..n.min(rest.len())], None),
                    _ => (rest, None),
                };
                let chunks: Vec<_> = rest
                    .chunks(1000)
                    .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
                    .chain(end)
                    .collect();
                let body = futures_util::stream::iter(chunks);
                let body = if matches!(turn, Turn::Stall) {
                    futures_util::stream::pending().boxed()
                } else {
                    body.boxed()
                };
                Ok(Answer {
                    start: start as u64,
                    total: self.says_total.then_some(self.bytes.len() as u64),
                    body,
                })
            })
        }
    }

    fn server(bytes: &[u8], turns: &[Turn]) -> Arc<Server> {
        Arc::new(Server {
            bytes: bytes.to_vec(),
            says_total: true,
            turns: Mutex::new(turns.iter().copied().collect()),
            asked: Mutex::default(),
        })
    }

    fn downloader(server: &Arc<Server>, folder: &Path) -> Downloader {
        let installed = Installed {
            install_type: KIND,
            executable: folder.join("folo"),
            appimage: None,
            home: folder.join("home"),
            data: folder.join("data"),
            running: v("1.1.0"),
            launched: false,
            service: false,
        };
        downloader_of(server, installed)
    }

    fn downloader_of(server: &Arc<Server>, installed: Installed) -> Downloader {
        let server: Arc<dyn Fetch> = server.clone();
        Downloader::new(server, installed).with_patience(Patience {
            failures: 3,
            pause: Duration::from_millis(1),
            stall: Duration::from_secs(20),
            whole: Duration::from_secs(60),
        })
    }

    fn url() -> HttpsUrl {
        HttpsUrl::parse("https://127.0.0.1/file").unwrap()
    }

    fn downloads(folder: &Path) -> PathBuf {
        folder.join("data").join(UPDATES).join(FOLDER)
    }

    /// The names in the download folder.
    fn left(folder: &Path) -> Vec<String> {
        fs::read_dir(downloads(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_download_is_checked_and_kept() {
        let (folder, bytes) = (Folder::new(), noise(10_000));
        let update = update(KIND, "1.2.0", &bytes);
        let server = server(&bytes, &[]);
        let downloader = downloader(&server, &folder);
        assert!(downloader.ready(&update).await.is_none());

        let mut heard = Vec::new();
        let done = downloader
            .download(&update, &url(), |n| heard.push(n))
            .await
            .unwrap();
        assert_eq!(done.version().to_string(), "1.2.0");
        assert_eq!(fs::read(done.path()).unwrap(), bytes);
        assert_eq!(heard.last(), Some(&10_000));
        assert!(heard.is_sorted());
        assert_eq!(left(&folder), [NAME]);
        drop(done);

        // Neither call asks the server again
        assert!(downloader.ready(&update).await.is_some());
        downloader.download(&update, &url(), |_| ()).await.unwrap();
        assert_eq!(*server.asked.lock().unwrap(), [0]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_the_owner_can_read_a_download() {
        use std::os::unix::fs::PermissionsExt as _;
        let (folder, bytes) = (Folder::new(), noise(100));
        let update = update(KIND, "1.2.0", &bytes);
        let done = downloader(&server(&bytes, &[]), &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(done.path()), 0o600);
        assert_eq!(mode(&downloads(&folder)), 0o700);
    }

    #[tokio::test]
    async fn a_broken_connection_resumes() {
        let (folder, bytes) = (Folder::new(), noise(10_000));
        let update = update(KIND, "1.2.0", &bytes);
        let server = server(
            &bytes,
            &[Turn::Cut(4000), Turn::Status(503), Turn::End(1000)],
        );
        // Three failures in a row would be too many, but these get further
        let downloader = downloader(&server, &folder).with_patience(Patience {
            failures: 4,
            pause: Duration::ZERO,
            stall: Duration::from_secs(20),
            whole: Duration::from_secs(60),
        });
        downloader.download(&update, &url(), |_| ()).await.unwrap();
        assert_eq!(*server.asked.lock().unwrap(), [0, 4000, 4000, 5000]);
    }

    #[tokio::test]
    async fn a_server_that_cannot_resume_sends_it_all_again() {
        let (folder, bytes) = (Folder::new(), noise(10_000));
        let update = update(KIND, "1.2.0", &bytes);
        let server = server(&bytes, &[Turn::Cut(4000), Turn::Whole]);
        let done = downloader(&server, &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap();
        assert_eq!(fs::read(done.path()).unwrap(), bytes);
    }

    #[tokio::test]
    async fn it_gives_up_and_the_next_call_goes_on_from_there() {
        let (folder, bytes) = (Folder::new(), noise(10_000));
        let update = update(KIND, "1.2.0", &bytes);
        let first = server(&bytes, &[Turn::Cut(3000), Turn::Cut(0), Turn::Cut(0)]);
        let error = downloader(&first, &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap_err();
        assert!(matches!(error, ApplyError::Fetch(FetchError::Network(_))));
        assert_eq!(left(&folder), [format!("{NAME}.part")]);

        let second = server(&bytes, &[]);
        downloader(&second, &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap();
        assert_eq!(*second.asked.lock().unwrap(), [3000]);
    }

    #[tokio::test]
    async fn a_wrong_start_from_before_is_thrown_away_once() {
        let (folder, bytes) = (Folder::new(), noise(10_000));
        let update = update(KIND, "1.2.0", &bytes);
        let downloads = downloads(&folder);
        private::folder(&folder.join("data").join(UPDATES), true).unwrap();
        private::folder(&downloads, true).unwrap();
        fs::write(downloads.join(format!("{NAME}.part")), [0; 5000]).unwrap();
        fs::write(downloads.join("something-older"), "x").unwrap();
        let server = server(&bytes, &[]);
        downloader(&server, &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap();
        assert_eq!(*server.asked.lock().unwrap(), [5000, 0]);
        assert_eq!(left(&folder), [NAME]);
    }

    #[tokio::test]
    async fn a_refusal_ends_it_at_once() {
        let (folder, bytes) = (Folder::new(), noise(100));
        let update = update(KIND, "1.2.0", &bytes);
        let server = server(&bytes, &[Turn::Status(404)]);
        let error = downloader(&server, &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap_err();
        assert!(matches!(error, ApplyError::Fetch(FetchError::Status(404))));
        assert_eq!(server.asked.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_connection_that_stands_still_fails() {
        let (folder, bytes) = (Folder::new(), noise(100));
        let update = update(KIND, "1.2.0", &bytes);
        let server = server(&bytes, &[Turn::Stall, Turn::Stall]);
        let error = downloader(&server, &folder)
            .with_patience(Patience {
                failures: 2,
                pause: Duration::ZERO,
                stall: Duration::from_millis(50),
                whole: Duration::from_secs(60),
            })
            .download(&update, &url(), |_| ())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("too long"), "{error}");
    }

    /// Slow, but never slow enough to count as standing still.
    #[tokio::test]
    async fn a_download_that_takes_for_ever_ends() {
        let (folder, bytes) = (Folder::new(), noise(100));
        let update = update(KIND, "1.2.0", &bytes);
        let error = downloader(&server(&bytes, &[Turn::Stall]), &folder)
            .with_patience(Patience {
                failures: 2,
                pause: Duration::ZERO,
                stall: Duration::from_secs(60),
                whole: Duration::from_millis(50),
            })
            .download(&update, &url(), |_| ())
            .await
            .unwrap_err();
        assert!(matches!(error, ApplyError::Fetch(FetchError::Network(_))));
    }

    /// Longer than the manifest says, whether or not the server admits it.
    #[tokio::test]
    async fn a_longer_file_is_stopped() {
        let bytes = noise(50_000);
        let update = update(KIND, "1.2.0", &bytes[..10_000]);
        for says_total in [true, false] {
            let folder = Folder::new();
            let server = Arc::new(Server {
                says_total,
                ..Arc::into_inner(server(&bytes, &[])).unwrap()
            });
            let mut most = 0;
            let error = downloader(&server, &folder)
                .download(&update, &url(), |n| most = n)
                .await
                .unwrap_err();
            assert!(
                matches!(error, ApplyError::Refused(UpdateError::WrongSize { .. })),
                "{error}"
            );
            assert!(most <= 10_000);
            assert_eq!(server.asked.lock().unwrap().len(), 1);
        }
    }

    /// Tampered and truncated files, and a manifest whose two checks disagree:
    /// a right SHA-256 doesn't make up for a wrong signature, or the reverse.
    #[tokio::test]
    async fn only_the_signed_bytes_become_an_update() {
        let bytes = noise(10_000);
        let mut tampered = bytes.clone();
        tampered[7000] ^= 1;
        let truncated = &bytes[..9000];
        let whole = Claims::of(&bytes);
        let cases = [
            ("tampered", &tampered[..], whole),
            ("truncated", truncated, Claims::of(&bytes)),
            (
                "another signature",
                &bytes,
                Claims {
                    signature_of: &tampered,
                    ..Claims::of(&bytes)
                },
            ),
            (
                "another SHA-256",
                &bytes,
                Claims {
                    sha256_of: &tampered,
                    ..Claims::of(&bytes)
                },
            ),
        ];
        for (name, served, claims) in cases {
            let folder = Folder::new();
            let update = claimed(KIND, "1.2.0", &claims);
            let downloader = downloader(&server(served, &[]), &folder);
            let error = downloader.download(&update, &url(), |_| ()).await;
            assert!(
                matches!(error, Err(ApplyError::Refused(_))),
                "{name}: {error:?}"
            );
            assert!(downloader.ready(&update).await.is_none(), "{name}");
            assert!(!downloads(&folder).join(NAME).exists(), "{name}");
        }
    }

    #[tokio::test]
    async fn a_download_changed_on_the_disk_is_refused_and_deleted() {
        let (folder, bytes) = (Folder::new(), noise(10_000));
        let update = update(KIND, "1.2.0", &bytes);
        let downloader = downloader(&server(&bytes, &[]), &folder);
        let done = downloader.download(&update, &url(), |_| ()).await.unwrap();
        let path = done.path().to_owned();
        // While it is held, Windows lets nobody write to it
        #[cfg(windows)]
        assert!(fs::write(&path, "x").is_err());
        drop(done);
        let mut changed = bytes.clone();
        changed[0] ^= 1;
        fs::write(&path, changed).unwrap();
        assert!(downloader.ready(&update).await.is_none());
        assert!(!path.exists());
    }

    /// Nothing is fetched for an install that can't be updated.
    #[tokio::test]
    async fn an_install_that_cannot_take_it_asks_no_server() {
        let kind = InstallType::LinuxHeadless;
        let (folder, bytes) = (Folder::new(), noise(100));
        let update = update(kind, "1.2.0", &bytes);
        let unlaunched = Installed {
            install_type: kind,
            executable: archive_install(&folder, kind),
            appimage: None,
            home: folder.join("home"),
            data: folder.join("data"),
            running: v("1.1.0"),
            launched: false,
            service: true,
        };
        let launched = Installed {
            launched: true,
            ..unlaunched.clone()
        };
        let server = server(&bytes, &[]);
        let download = async |installed: &Installed| {
            downloader_of(&server, installed.clone())
                .download(&update, &url(), |_| ())
                .await
        };
        let result = download(&unlaunched).await;
        let Err(ApplyError::ByHand(how)) = result else {
            panic!("{result:?}");
        };
        assert!(how.text.contains("launcher") && how.release_url.ends_with("/v1.2.0"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |mode| fs::set_permissions(&*folder, fs::Permissions::from_mode(mode));
            mode(0o555).unwrap();
            let root = fs::write(folder.join("x"), "x").is_ok();
            let result = if root {
                None // the superuser may write everywhere
            } else {
                Some(download(&launched).await)
            };
            mode(0o755).unwrap();
            assert!(matches!(result, None | Some(Err(ApplyError::ByHand(_)))));
        }

        write_state(
            &folder,
            &serde_json::json!({"current": "1.1.0", "failed": "1.2.0"}),
        );
        let result = download(&launched).await;
        assert!(
            matches!(result, Err(ApplyError::FailedBefore(_))),
            "{result:?}"
        );
        assert!(server.asked.lock().unwrap().is_empty());
    }

    /// Another user made the folder first, or it leads somewhere else.
    #[tokio::test]
    async fn a_folder_of_someone_else_s_gets_no_download() {
        let (folder, bytes) = (Folder::new(), noise(100));
        let update = update(KIND, "1.2.0", &bytes);
        let updates = folder.join("data").join(UPDATES);
        fs::create_dir_all(&updates).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&updates, fs::Permissions::from_mode(0o777)).unwrap();
        }
        let server = server(&bytes, &[]);
        let result = downloader(&server, &folder)
            .download(&update, &url(), |_| ())
            .await;
        assert!(matches!(result, Err(ApplyError::Unsafe(_))), "{result:?}");
        assert!(server.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_announced_update_has_nothing_to_download() {
        let folder = Folder::new();
        let mut update = update(KIND, "1.2.0", b"x");
        update.artifact = None;
        let error = downloader(&server(b"x", &[]), &folder)
            .download(&update, &url(), |_| ())
            .await
            .unwrap_err();
        assert!(matches!(error, ApplyError::NothingToDownload));
    }
}
