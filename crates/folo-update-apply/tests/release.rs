//! From a release on a server to an updated install, over real HTTPS on
//! loopback (RB-17 step 7), and the dry run for every install type. Nothing
//! here starts an installer.

#[path = "../src/testing.rs"]
mod testing;

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use folo_update::{
    Channel, InstallType, MANIFEST_FILE, MANIFEST_SIGNATURE_FILE, MAX_MANIFEST_BYTES, Update,
    newest, parse_releases,
};
use folo_update_apply::{
    ApplyError, Downloader, FetchError, Https, HttpsUrl, Installed, Next, Plan, fetch_small,
};
use minisign::KeyPair;
use openssl::asn1::Asn1Time;
use openssl::bn::BigNum;
use openssl::ec::{EcGroup, EcKey};
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::{PKey, Private};
use openssl::x509::extension::{BasicConstraints, SubjectAlternativeName};
use openssl::x509::{X509, X509Name, X509NameBuilder};
use testing::{Claims, Folder, archive_install, file_name, noise, package, read_state, v};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

// ---- a release server ----

fn new_key() -> PKey<Private> {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap()
}

fn named(text: &str) -> X509Name {
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_nid(Nid::COMMONNAME, text).unwrap();
    name.build()
}

/// A certificate for `subject`, signed by `signer`; an authority without one.
fn certificate(
    subject: &str,
    key: &PKey<Private>,
    signer: Option<(&X509, &PKey<Private>)>,
) -> X509 {
    let mut builder = X509::builder().unwrap();
    builder.set_version(2).unwrap();
    let serial = BigNum::from_u32(if signer.is_some() { 2 } else { 1 }).unwrap();
    let serial = serial.to_asn1_integer().unwrap();
    builder.set_serial_number(&serial).unwrap();
    builder.set_subject_name(&named(subject)).unwrap();
    match signer {
        Some((authority, _)) => builder.set_issuer_name(authority.subject_name()),
        None => builder.set_issuer_name(&named(subject)),
    }
    .unwrap();
    builder.set_pubkey(key).unwrap();
    let (from, to) = (
        Asn1Time::days_from_now(0).unwrap(),
        Asn1Time::days_from_now(7).unwrap(),
    );
    builder.set_not_before(&from).unwrap();
    builder.set_not_after(&to).unwrap();
    if signer.is_none() {
        let authority = BasicConstraints::new().critical().ca().build().unwrap();
        builder.append_extension(authority).unwrap();
    } else {
        let address = SubjectAlternativeName::new()
            .ip("127.0.0.1")
            .build(&builder.x509v3_context(None, None))
            .unwrap();
        builder.append_extension(address).unwrap();
    }
    let signer = signer.map_or(key, |(_, key)| key);
    builder.sign(signer, MessageDigest::sha256()).unwrap();
    builder.build()
}

#[derive(Clone)]
enum File {
    Bytes(Vec<u8>),
    /// The first request breaks off in the middle.
    CutOnce(Vec<u8>),
    Redirect(String),
}

struct Server {
    port: u16,
    /// The authority of its certificate.
    root: Vec<u8>,
    files: Arc<Mutex<HashMap<String, File>>>,
    /// Every request: its path, and where it started.
    asked: Arc<Mutex<Vec<(String, usize)>>>,
}

impl Server {
    async fn start() -> Self {
        let (authority_key, key) = (new_key(), new_key());
        let authority = certificate("FOLO test authority", &authority_key, None);
        let leaf = certificate("127.0.0.1", &key, Some((&authority, &authority_key)));
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![leaf.to_der().unwrap().into()],
                PrivateKeyDer::from(PrivatePkcs8KeyDer::from(
                    key.private_key_to_pkcs8().unwrap(),
                )),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Self {
            port: listener.local_addr().unwrap().port(),
            root: authority.to_der().unwrap(),
            files: Arc::default(),
            asked: Arc::default(),
        };
        let (files, asked) = (server.files.clone(), server.asked.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (acceptor, files, asked) = (acceptor.clone(), files.clone(), asked.clone());
                tokio::spawn(async move {
                    if let Ok(mut stream) = acceptor.accept(stream).await {
                        let _ = answer(&mut stream, &files, &asked).await;
                        let _ = stream.shutdown().await;
                    }
                });
            }
        });
        server
    }

    fn put(&self, path: &str, file: File) {
        self.files.lock().unwrap().insert(path.to_owned(), file);
    }

    fn url(&self, path: &str) -> String {
        format!("https://127.0.0.1:{}{path}", self.port)
    }

    fn fetch(&self) -> Arc<Https> {
        let roots = std::slice::from_ref(&self.root);
        Arc::new(Https::with_roots("folo-test", roots).unwrap())
    }

    /// Puts up release `version` with one artifact and the list of releases.
    fn release(&self, key: &KeyPair, version: &str, install_type: InstallType, bytes: &[u8]) {
        let (manifest, signature) =
            testing::manifest(key, version, install_type, &Claims::of(bytes));
        let file = file_name(install_type);
        self.put(&format!("/{MANIFEST_FILE}"), File::Bytes(manifest));
        self.put(
            &format!("/{MANIFEST_SIGNATURE_FILE}"),
            File::Bytes(signature.into_bytes()),
        );
        // As on GitHub: the download is somewhere else
        let elsewhere = format!("/storage/{file}");
        self.put(&format!("/{file}"), File::Redirect(self.url(&elsewhere)));
        self.put(&elsewhere, File::CutOnce(bytes.to_vec()));
        let assets: Vec<_> = [MANIFEST_FILE, MANIFEST_SIGNATURE_FILE, file]
            .iter()
            .map(|name| {
                serde_json::json!({
                    "name": name,
                    "browser_download_url": self.url(&format!("/{name}")),
                })
            })
            .collect();
        let releases = serde_json::json!([
            {"tag_name": "v1.0.0", "assets": []},
            {"tag_name": format!("v{version}"), "assets": assets},
        ]);
        self.put("/releases", File::Bytes(releases.to_string().into_bytes()));
    }
}

async fn answer(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    files: &Mutex<HashMap<String, File>>,
    asked: &Mutex<Vec<(String, usize)>>,
) -> std::io::Result<()> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        request.push(stream.read_u8().await?);
    }
    let request = String::from_utf8_lossy(&request).to_lowercase();
    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
    let from = request
        .split("range: bytes=")
        .nth(1)
        .and_then(|rest| rest.split('-').next()?.parse().ok());
    asked
        .lock()
        .unwrap()
        .push((path.clone(), from.unwrap_or_default()));
    // Paths compare in lower case, as the request was put into it
    let found = {
        let mut files = files.lock().unwrap();
        let name = files
            .keys()
            .find(|name| name.to_lowercase() == path)
            .cloned();
        name.map(|name| {
            let file = files[&name].clone();
            if let File::CutOnce(bytes) = &file {
                files.insert(name, File::Bytes(bytes.clone()));
            }
            file
        })
    };
    let (bytes, cut) = match found {
        None => {
            let none = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            return stream.write_all(none.as_bytes()).await;
        }
        Some(File::Redirect(to)) => {
            let head = format!(
                "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return stream.write_all(head.as_bytes()).await;
        }
        Some(File::Bytes(bytes)) => (bytes, false),
        Some(File::CutOnce(bytes)) => (bytes, true),
    };
    let start = from.unwrap_or_default().min(bytes.len());
    let rest = &bytes[start..];
    let status = if from.is_some() {
        let (last, total) = (bytes.len().saturating_sub(1), bytes.len());
        format!("206 Partial Content\r\nContent-Range: bytes {start}-{last}/{total}")
    } else {
        "200 OK".to_owned()
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        rest.len()
    );
    stream.write_all(head.as_bytes()).await?;
    let sent = if cut { rest.len() / 2 } else { rest.len() };
    stream.write_all(&rest[..sent]).await?;
    stream.flush().await
}

// ---- the node's part ----

/// What a node does: the list, the manifest and its signature, the choice.
async fn find(server: &Server, key: &KeyPair, install_type: InstallType) -> (Update, String) {
    let fetch = server.fetch();
    let small = async |url: &str, limit: usize| {
        let url = HttpsUrl::parse(url).unwrap();
        fetch_small(&*fetch, &url, limit).await.unwrap()
    };
    let list = small(&server.url("/releases"), 1 << 20).await;
    let releases = parse_releases(&list).unwrap();
    let release = newest(&releases, Channel::Stable, &v("1.1.0")).unwrap();
    let url = |name: &str| release.asset(name).unwrap().browser_download_url.clone();
    let manifest = small(&url(MANIFEST_FILE), MAX_MANIFEST_BYTES).await;
    let signature = small(&url(MANIFEST_SIGNATURE_FILE), 32 * 1024).await;
    let update = Update::from_manifest(
        &manifest,
        &String::from_utf8(signature).unwrap(),
        &testing::trust(key),
        &release.version,
        &v("1.1.0"),
        Channel::Stable,
        install_type,
        "x86_64",
    )
    .unwrap();
    let artifact = url(file_name(install_type));
    (update, artifact)
}

/// An install of each type at 1.1.0 below `folder`.
fn installed(folder: &Path, install_type: InstallType) -> Installed {
    let root = folder.join("install");
    fs::create_dir_all(&root).unwrap();
    let appimage = root.join("FOLO.AppImage");
    let executable = match install_type {
        InstallType::WindowsPortable
        | InstallType::WindowsHeadless
        | InstallType::LinuxHeadless => archive_install(&root, install_type),
        InstallType::AppImage => {
            fs::write(&appimage, "the old app").unwrap();
            root.join("mounted/folo")
        }
        _ => root.join("folo"),
    };
    Installed {
        install_type,
        executable,
        appimage: (install_type == InstallType::AppImage).then_some(appimage),
        home: folder.join("home"),
        data: folder.join("data"),
        running: v("1.1.0"),
        launched: true,
        service: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_is_found_downloaded_and_applied() {
    for install_type in [
        InstallType::LinuxHeadless,
        InstallType::WindowsPortable,
        InstallType::AppImage,
    ] {
        let (server, key, folder) = (Server::start().await, testing::key(), Folder::new());
        let bytes = if install_type == InstallType::AppImage {
            noise(300_000)
        } else {
            package(install_type, &noise(300_000))
        };
        server.release(&key, "1.2.0", install_type, &bytes);
        let (update, url) = find(&server, &key, install_type).await;

        let installed = installed(&folder, install_type);
        let downloader = Downloader::new(server.fetch(), installed.clone());
        let url = HttpsUrl::parse(&url).unwrap();
        let done = downloader.download(&update, &url, |_| ()).await.unwrap();
        // The break in the middle: the second request went on from there
        let storage = format!("/storage/{}", file_name(install_type)).to_lowercase();
        let from: Vec<_> = {
            let asked = server.asked.lock().unwrap();
            asked
                .iter()
                .filter(|(path, _)| *path == storage)
                .map(|(_, from)| *from)
                .collect()
        };
        assert_eq!(from, [0, bytes.len() / 2], "{install_type:?}");

        let next = installed.strategy().unwrap().apply(&done).unwrap();
        if let Some(file) = &installed.appimage {
            assert_eq!(next, Next::Relaunch(fs::canonicalize(file).unwrap()));
            assert_eq!(fs::read(file).unwrap(), bytes);
        } else {
            assert_eq!(next, Next::Restart);
            assert_eq!(read_state(&folder.join("install"))["current"], "1.2.0");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tampered_artifact_never_reaches_the_install() {
    let (server, key, folder) = (Server::start().await, testing::key(), Folder::new());
    let kind = InstallType::LinuxHeadless;
    let bytes = package(kind, &noise(100_000));
    server.release(&key, "1.2.0", kind, &bytes);
    let mut tampered = bytes.clone();
    tampered[bytes.len() / 3] ^= 1;
    let storage = format!("/storage/{}", file_name(kind));
    server.put(&storage, File::Bytes(tampered));

    let (update, url) = find(&server, &key, kind).await;
    let installed = installed(&folder, kind);
    let downloader = Downloader::new(server.fetch(), installed.clone());
    let url = HttpsUrl::parse(&url).unwrap();
    let result = downloader.download(&update, &url, |_| ()).await;
    assert!(matches!(result, Err(ApplyError::Refused(_))), "{result:?}");
    assert_eq!(
        fs::read_dir(installed.updates().join("download"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(read_state(&folder.join("install"))["current"], "1.1.0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn https_refuses_what_it_should() {
    let server = Server::start().await;
    server.put("/file", File::Bytes(noise(1000)));
    server.put(
        "/away",
        File::Redirect(format!("http://127.0.0.1:{}/file", server.port)),
    );
    let (fetch, stranger) = (server.fetch(), Https::new("folo-test").unwrap());
    let url = |path: &str| HttpsUrl::parse(&server.url(path)).unwrap();
    assert_eq!(
        fetch_small(&*fetch, &url("/file"), 1000).await.unwrap(),
        noise(1000)
    );
    assert!(matches!(
        fetch_small(&*fetch, &url("/file"), 999).await,
        Err(FetchError::BadAnswer(_))
    ));
    assert_eq!(
        fetch_small(&*fetch, &url("/none"), 999).await,
        Err(FetchError::Status(404))
    );
    // To plain HTTP, and to a server nobody vouches for
    assert!(matches!(
        fetch_small(&*fetch, &url("/away"), 1000).await,
        Err(FetchError::Network(_))
    ));
    assert!(matches!(
        fetch_small(&stranger, &url("/file"), 1000).await,
        Err(FetchError::Network(_))
    ));
}

/// The dry run of RB-17 step 7: what 1.1.0 of every install type would do
/// with 1.2.0. Nothing is written.
#[test]
fn every_install_type_has_a_plan() {
    for install_type in InstallType::ALL {
        let folder = Folder::new();
        let installed = installed(&folder, install_type);
        let strategy = installed.strategy().unwrap();
        let plan = strategy.plan(&v("1.2.0")).unwrap();
        let versions = folder.join("install/versions");
        match (install_type, plan) {
            (
                InstallType::WindowsPortable
                | InstallType::WindowsHeadless
                | InstallType::LinuxHeadless,
                Plan::Folders { from, to },
            ) => {
                assert_eq!(from, versions.join("1.1.0"));
                assert_eq!(to, versions.join("1.2.0"));
                assert!(!to.exists());
            }
            (InstallType::AppImage, Plan::ReplaceFile { file }) => {
                assert_eq!(fs::read(file).unwrap(), b"the old app");
            }
            (InstallType::WindowsInstaller, Plan::RunInstaller { args }) => {
                assert_eq!(args, ["/S", "/UPDATE", "/R"]);
            }
            (
                InstallType::Deb | InstallType::Rpm | InstallType::Aur | InstallType::Docker,
                Plan::Tell(tell),
            ) => {
                assert!(tell.release_url.ends_with("/releases/tag/v1.2.0"));
                let command = tell.commands[0].as_str();
                let expected = match install_type {
                    InstallType::Deb => "sudo apt install",
                    InstallType::Rpm => "sudo dnf install",
                    InstallType::Aur => "paru -S folo-bin",
                    _ => "docker compose pull",
                };
                assert!(command.starts_with(expected), "{command}");
            }
            (install_type, plan) => panic!("{install_type:?} plans {plan:?}"),
        }
        assert!(!installed.updates().exists(), "{install_type:?}");
        let left = fs::read_dir(folder.join("install")).unwrap();
        for entry in left {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(!name.contains("probe"), "{name}");
        }
        // Installs that update themselves refuse an older version
        let older = strategy.plan(&v("1.0.0"));
        assert_eq!(older.is_err(), install_type.updates_itself());
    }
}
