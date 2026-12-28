//! Folders and files that nobody else can change (ADR-0053 D2 and D7).
//!
//! A node may run as a service with every right, in a data folder below
//! `%ProgramData%`, where every user may create files. What it runs or restores
//! must come from a folder that only it, the system and administrators can
//! write to. Such a folder is made with that access list at once. One that is
//! already there is never repaired, only accepted or refused: what is in it
//! may be someone else's already.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use crate::ApplyError;

/// Makes `folder` as a private one, or accepts it as one. The result keeps
/// it from being renamed or replaced on Windows while it lives.
///
/// A volume without access lists, such as a memory stick's, protects nothing
/// and nobody expects it to: `needed` refuses it all the same.
pub(crate) fn folder(folder: &Path, needed: bool) -> Result<File, ApplyError> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    match system::create(folder) {
        Ok(()) => {}
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
        Err(why) => return Err(why.into()),
    }
    check(folder, needed)
}

/// Accepts `folder` if nobody else can change what is in it.
pub(crate) fn check(folder: &Path, needed: bool) -> Result<File, ApplyError> {
    let unsafe_folder = |why: &str| {
        ApplyError::Unsafe(format!(
            "{} {why}. An administrator should look at it and delete it",
            folder.display()
        ))
    };
    let is_link = fs::symlink_metadata(folder)?.is_symlink();
    if is_link {
        return Err(unsafe_folder("is a link"));
    }
    let held = system::open(folder)?;
    system::judge(&held, folder, needed)?.map_err(unsafe_folder)?;
    Ok(held)
}

/// Copies a file of at most `limit` bytes to a new one, and who may read it.
/// A link in its place isn't followed.
pub(crate) fn copy(from: &Path, to: &Path, limit: u64) -> io::Result<()> {
    let source = system::open_file(from)?;
    let meta = source.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(io::Error::other(format!(
            "{} is a link, not a file or too long",
            from.display()
        )));
    }
    let mut target = File::create_new(to)?;
    if system::is_owner_only(from)? {
        folo_store::files::restrict(to)?;
    }
    io::copy(&mut (&source).take(limit), &mut target)?;
    // Last: a file that nobody may write to is copied too
    #[cfg(unix)]
    target.set_permissions(meta.permissions())?;
    target.sync_all()
}

/// Whether this process could write anywhere: an administrator or the system
/// on Windows, root elsewhere.
pub(crate) fn has_every_right() -> io::Result<bool> {
    system::has_every_right()
}

/// Whether a folder is this process's user's own. On Windows that isn't asked:
/// without an administrator's rights the node can do no more than its user.
pub(crate) fn is_own(folder: &Path) -> io::Result<bool> {
    system::is_own(folder)
}

#[cfg(unix)]
mod system {
    use std::fs::{DirBuilder, File};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
    use std::path::Path;

    pub(super) fn create(folder: &Path) -> io::Result<()> {
        DirBuilder::new().mode(0o700).create(folder)
    }

    pub(super) fn open(folder: &Path) -> io::Result<File> {
        // A link in its place is an error, not followed
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::DIRECTORY;
        let flags = i32::try_from(flags.bits()).map_err(io::Error::other)?;
        File::options().read(true).custom_flags(flags).open(folder)
    }

    #[allow(clippy::unnecessary_wraps)] // as on Windows
    pub(super) fn judge(
        held: &File,
        _folder: &Path,
        _needed: bool,
    ) -> io::Result<Result<(), &'static str>> {
        let meta = held.metadata()?;
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Ok(Err("belongs to another user"));
        }
        if meta.mode() & 0o022 != 0 {
            return Ok(Err("can be changed by other users"));
        }
        Ok(Ok(()))
    }

    pub(super) fn open_file(file: &Path) -> io::Result<File> {
        // Nor does it wait for the other end of a pipe
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let flags = i32::try_from(flags.bits()).map_err(io::Error::other)?;
        File::options().read(true).custom_flags(flags).open(file)
    }

    #[allow(clippy::unnecessary_wraps)] // as on Windows
    pub(super) fn has_every_right() -> io::Result<bool> {
        Ok(rustix::process::geteuid().is_root())
    }

    pub(super) fn is_own(folder: &Path) -> io::Result<bool> {
        let owner = std::fs::symlink_metadata(folder)?.uid();
        Ok(owner == rustix::process::geteuid().as_raw())
    }

    /// The mode is copied with the file.
    #[allow(clippy::unnecessary_wraps)] // as on Windows
    pub(super) fn is_owner_only(_file: &Path) -> io::Result<bool> {
        Ok(false)
    }
}

/// Where an open file really is: without links or junctions on the way, which
/// could lead somewhere else the next time.
#[cfg(windows)]
pub(crate) fn real_path(file: &File) -> io::Result<std::path::PathBuf> {
    system::real_path(file)
}

#[cfg(windows)]
#[allow(unsafe_code)] // Win32's security calls; see the SAFETY notes
mod system {
    use std::ffi::{OsStr, OsString, c_void};
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
        SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        CheckTokenMembership, CreateWellKnownSid, DACL_SECURITY_INFORMATION, GetTokenInformation,
        OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, TOKEN_QUERY,
        TOKEN_USER, TokenUser, WinBuiltinAdministratorsSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, READ_CONTROL,
    };
    use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// Memory that Windows allocated for us.
    struct Local(*mut c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            // SAFETY: allocated by the call that filled it, and freed once.
            unsafe { LocalFree(self.0) };
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    fn checked(result: i32) -> io::Result<()> {
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Reads and frees a text that Windows allocated.
    ///
    /// # Safety
    ///
    /// `text` must be a text ending in a NUL that `LocalFree` may free.
    unsafe fn take_text(text: *mut u16) -> String {
        let _freed = Local(text.cast());
        let mut length = 0;
        // SAFETY: the text ends in a NUL, so every read is inside it.
        while unsafe { *text.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: as counted above.
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) })
    }

    /// Whether this process has an administrator's rights now. The system
    /// account has them; an administrator's normal programs don't.
    fn is_admin() -> io::Result<bool> {
        let mut sid = [0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut length = SECURITY_MAX_SID_SIZE;
        let mut member = 0;
        // SAFETY: `sid` has room for `length` bytes, and the results are ours.
        unsafe {
            checked(CreateWellKnownSid(
                WinBuiltinAdministratorsSid,
                null_mut(),
                sid.as_mut_ptr().cast(),
                &raw mut length,
            ))?;
            checked(CheckTokenMembership(
                null_mut(),
                sid.as_mut_ptr().cast(),
                &raw mut member,
            ))?;
        }
        Ok(member != 0)
    }

    /// This process's user, as `S-1-5-...`.
    fn user() -> io::Result<String> {
        let mut token = null_mut();
        // SAFETY: the pseudo handle needs no closing; `token` is closed below.
        let token = unsafe {
            checked(OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY,
                &raw mut token,
            ))?;
            OwnedHandle::from_raw_handle(token)
        };
        // Words, so that the structure at its start is aligned
        let mut buffer = [0u64; 32];
        let mut length = 0;
        let mut text = null_mut();
        // SAFETY: `buffer` is large enough for the structure and any SID, and
        // aligned for it; the SID in it lives as long as `buffer`.
        unsafe {
            checked(GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                u32::try_from(size_of_val(&buffer)).map_err(io::Error::other)?,
                &raw mut length,
            ))?;
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            checked(ConvertSidToStringSidW(user.User.Sid, &raw mut text))?;
            Ok(take_text(text))
        }
    }

    /// Who owns our folders and who may do what in them: the system and
    /// administrators, and a node without their rights itself. A node that has
    /// them doesn't add its user, whose other programs don't.
    fn wanted() -> io::Result<String> {
        const ADMINS: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
        if is_admin()? {
            return Ok(format!("O:BA{ADMINS}"));
        }
        let user = user()?;
        Ok(format!("O:{user}{ADMINS}(A;OICI;FA;;;{user})"))
    }

    fn descriptor(text: &str) -> io::Result<Local> {
        let text = wide(OsStr::new(text));
        let mut descriptor = null_mut();
        // SAFETY: `text` ends in a NUL; the result is freed by `Local`.
        checked(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &raw mut descriptor,
                null_mut(),
            )
        })?;
        Ok(Local(descriptor))
    }

    /// The owner and access list as Windows writes them, so that two of them
    /// can be compared.
    fn text_of(descriptor: &Local) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: `descriptor` is valid; the result is freed by `take_text`.
        let text = unsafe {
            checked(ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                SDDL_REVISION_1,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &raw mut text,
                null_mut(),
            ))?;
            take_text(text)
        };
        // "AI" only says that a tool wrote the list
        Ok(text.replacen("D:PAI(", "D:P(", 1))
    }

    fn actual(file: &File) -> io::Result<String> {
        let mut descriptor = null_mut();
        // SAFETY: the handle is open for READ_CONTROL; the result is freed by
        // `Local`.
        let failed = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &raw mut descriptor,
            )
        };
        if failed != 0 {
            return Err(io::Error::from_raw_os_error(failed.cast_signed()));
        }
        text_of(&Local(descriptor))
    }

    pub(super) fn create(folder: &Path) -> io::Result<()> {
        let descriptor = descriptor(&wanted()?)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let path = wide(std::path::absolute(folder)?.as_os_str());
        // SAFETY: `path` ends in a NUL, and `attributes` and what it points to
        // live until after the call.
        checked(unsafe { CreateDirectoryW(path.as_ptr(), &raw const attributes) })
    }

    /// Opens the folder itself, not what a junction leads to. Without delete
    /// sharing nobody can rename or remove it meanwhile. That holds only for
    /// a handle that may read the folder: Windows doesn't look at the sharing
    /// of one that is only open for its attributes and rights.
    pub(super) fn open(folder: &Path) -> io::Result<File> {
        File::options()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(folder)
    }

    pub(super) fn open_file(file: &Path) -> io::Result<File> {
        File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(file)
    }

    pub(super) fn has_every_right() -> io::Result<bool> {
        is_admin()
    }

    #[allow(clippy::unnecessary_wraps)] // as on Unix
    pub(super) fn is_own(_folder: &Path) -> io::Result<bool> {
        Ok(true)
    }

    fn has_access_lists(file: &File) -> io::Result<bool> {
        let mut flags = 0;
        // SAFETY: the handle is open, and only `flags` is asked for.
        checked(unsafe {
            GetVolumeInformationByHandleW(
                file.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &raw mut flags,
                null_mut(),
                0,
            )
        })?;
        Ok(flags & FILE_PERSISTENT_ACLS != 0)
    }

    pub(super) fn judge(
        held: &File,
        _folder: &Path,
        needed: bool,
    ) -> io::Result<Result<(), &'static str>> {
        let meta = held.metadata()?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !meta.is_dir() {
            return Ok(Err("is a link or not a folder"));
        }
        if !has_access_lists(held)? {
            return Ok(if needed {
                Err("is on a drive that can't protect it")
            } else {
                Ok(())
            });
        }
        if actual(held)? != text_of(&descriptor(&wanted()?)?)? {
            return Ok(Err("belongs to another user or can be changed by one"));
        }
        Ok(Ok(()))
    }

    /// Whether `folo_store::files::restrict` was used on it.
    pub(super) fn is_owner_only(file: &Path) -> io::Result<bool> {
        let file = File::options()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .open(file)?;
        let text = actual(&file)?;
        Ok(text.ends_with("D:P(A;;FA;;;OW)"))
    }

    pub(super) fn real_path(file: &File) -> io::Result<PathBuf> {
        let mut buffer = vec![0u16; 1024];
        loop {
            let room = u32::try_from(buffer.len()).map_err(io::Error::other)?;
            // SAFETY: the handle is open, and `buffer` has `room` characters.
            let length = unsafe {
                GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), room, 0)
            };
            let length = usize::try_from(length).map_err(io::Error::other)?;
            if length == 0 {
                return Err(io::Error::last_os_error());
            }
            if length > buffer.len() {
                buffer.resize(length, 0);
                continue;
            }
            let path = OsString::from_wide(&buffer[..length]);
            // Not every program takes the long form
            let text = path.to_string_lossy();
            return Ok(match text.strip_prefix(r"\\?\") {
                Some(plain) if plain.as_bytes().get(1) == Some(&b':') => plain.into(),
                _ => path.into(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn refused(path: &Path) -> bool {
        match folder(path, true) {
            Err(ApplyError::Unsafe(_)) => true,
            Err(why) => panic!("{why}"),
            Ok(_) => false,
        }
    }

    #[test]
    fn our_own_folder_is_accepted_again() {
        let base = Folder::new();
        let path = base.join("a/b/private");
        for _ in 0..2 {
            folder(&path, true).unwrap();
        }
        fs::write(path.join("x"), "x").unwrap();
        check(&path, true).unwrap();
    }

    /// One that someone made before us, with whatever rights it got.
    #[test]
    fn a_folder_others_may_change_is_refused() {
        let base = Folder::new();
        let path = base.join("planted");
        fs::create_dir(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
        }
        assert!(refused(&path));
    }

    #[test]
    fn a_link_in_its_place_is_refused() {
        let base = Folder::new();
        let (real, link) = (base.join("real"), base.join("link"));
        folder(&real, true).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&link, &real])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        assert!(refused(&link));
    }

    #[cfg(windows)]
    #[test]
    fn one_more_right_for_someone_else_is_noticed() {
        let base = Folder::new();
        let path = base.join("private");
        folder(&path, true).unwrap();
        let granted = std::process::Command::new("icacls")
            .arg(&path)
            .args(["/grant", "*S-1-5-32-545:(OI)(CI)(M)", "/Q"]) // BUILTIN\Users
            .output()
            .unwrap();
        assert!(granted.status.success(), "{granted:?}");
        assert!(refused(&path));
    }

    #[cfg(windows)]
    #[test]
    fn a_held_folder_stays_where_it_is() {
        let base = Folder::new();
        let above = base.join("above");
        let path = above.join("private");
        let held = folder(&path, true).unwrap();
        assert!(fs::rename(&path, base.join("moved")).is_err());
        assert!(fs::remove_dir(&path).is_err());
        // Nor can a folder above it, whoever that belongs to
        assert!(fs::rename(&above, base.join("moved")).is_err());
        assert_eq!(
            fs::canonicalize(real_path(&held).unwrap()).unwrap(),
            fs::canonicalize(&path).unwrap()
        );
        drop(held);
        fs::rename(&path, base.join("moved")).unwrap();
    }

    #[test]
    fn a_copy_is_as_private_as_the_file() {
        let base = Folder::new();
        let (from, to) = (base.join("from"), base.join("to"));
        folo_store::files::write_atomic(&from, b"secret", true).unwrap();
        copy(&from, &to, 100).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"secret");
        assert!(copy(&from, &to, 100).is_err(), "never over a file");
        #[cfg(windows)]
        assert!(system::is_owner_only(&to).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&to).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
