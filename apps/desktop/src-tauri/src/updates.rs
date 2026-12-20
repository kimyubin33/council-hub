//! Installed Windows x64 builds only. Download while the app is in use, then
//! revalidate the complete package on the next launch, before editing starts.
use semver::Version;
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{App, Manager};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

#[cfg(test)]
mod tests;

const RELEASES: &str = "https://github.com/kimyubin33/council-hub/releases/download";
const PERIOD: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_SETUP: usize = 128 * 1024 * 1024;
const MAX_JSON: usize = 64 * 1024;

#[derive(Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Portable,
    InUse,
    Checking,
    Current,
    NoRelease,
    Downloading,
    Ready { version: String },
    Failed,
}

fn installed() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\학생회 업무실")
    else {
        return false;
    };
    let Ok(path): Result<String, _> = key.get_value("InstallLocation") else {
        return false;
    };
    installed_at(&exe, Path::new(path.trim_matches('"')))
}

fn installed_at(exe: &Path, location: &Path) -> bool {
    let Ok(root) = location.canonicalize() else {
        return false;
    };
    root.join("uninstall.exe").is_file()
        && exe
            .canonicalize()
            .is_ok_and(|file| file == root.join("council-desktop.exe"))
}

fn newer(current: &Version, next: &Version) -> bool {
    next.pre.is_empty() && next.build.is_empty() && next.cmp_precedence(current).is_gt()
}

fn allowed(update: &Update) -> bool {
    let v = &update.version;
    update.download_url.as_str() == format!("{RELEASES}/v{v}/Council-Hub-{v}-windows-x64-setup.exe")
}

// A single atomic rename commits the metadata and installer together. Treat
// all local bytes as untrusted again on restart.
fn cache(path: &Path, update: &Update, bytes: &[u8]) -> io::Result<()> {
    let manifest = serde_json::to_vec(&update.raw_json)?;
    if !allowed(update)
        || manifest.len() > MAX_JSON
        || bytes.len() > MAX_SETUP
        || !bytes.starts_with(b"MZ")
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    file.write_all(&(manifest.len() as u32).to_le_bytes())?;
    file.write_all(&manifest)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn restore(updater: &Updater, mut file: File) -> Option<(Update, Vec<u8>)> {
    let mut size = [0; 4];
    file.read_exact(&mut size).ok()?;
    let len = u32::from_le_bytes(size) as usize;
    if len > MAX_JSON {
        return None;
    }
    let mut manifest = vec![0; len];
    file.read_exact(&mut manifest).ok()?;
    let update = updater
        .restore_update(serde_json::from_slice(&manifest).ok()?)
        .ok()??;
    if !allowed(&update) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take((MAX_SETUP + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_SETUP || !bytes.starts_with(b"MZ") {
        return None;
    }
    update.verify(&bytes).ok()?;
    Some((update, bytes))
}

struct Session {
    updater: Updater,
    path: PathBuf,
    // Only one instance may check and write the pending package.
    _lock: File,
}

fn lock_file(path: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

// If the first instance closes, a later launch must still respect the
// work in every other window that was opened while it was running.
struct OtherWindow {
    _lock: File,
}

impl OtherWindow {
    fn register(root: &Path) -> io::Result<Self> {
        let lock = lock_file(&root.join("windows.lock"))?;
        lock.lock_shared()?;
        Ok(Self { _lock: lock })
    }
}

impl Session {
    fn open(app: &App) -> Result<Self, Status> {
        if !installed() {
            return Err(Status::Portable);
        }
        let root = app
            .path()
            .app_local_data_dir()
            .map_err(|_| Status::Failed)?
            .join("updates");
        fs::create_dir_all(&root).map_err(|_| Status::Failed)?;
        let lock = lock_file(&root.join("session.lock")).map_err(|_| Status::Failed)?;
        if lock.try_lock().is_err() {
            app.manage(OtherWindow::register(&root).map_err(|_| Status::Failed)?);
            return Err(Status::InUse);
        }
        let updater = app
            .updater_builder()
            .version_comparator(|current, remote| newer(&current, &remote.version))
            .timeout(Duration::from_secs(15))
            .restart_after_install(true)
            .build()
            .map_err(|_| Status::Failed)?;
        let session = Self {
            updater,
            path: root.join("pending.bin"),
            _lock: lock,
        };
        if let Ok(windows) = lock_file(&root.join("windows.lock"))
            && windows.try_lock().is_ok()
        {
            session.apply_pending();
        }
        Ok(session)
    }

    fn apply_pending(&self) {
        let Ok(file) = File::open(&self.path) else {
            return;
        };
        let ready = restore(&self.updater, file);
        // Consume once before handing off. A cancelled NSIS run cannot keep
        // this installation stuck in a restart loop.
        if fs::remove_file(&self.path).is_ok()
            && let Some((update, bytes)) = ready
        {
            // On success Tauri launches NSIS in passive mode and exits.
            // On failure the old app opens normally and can retry later.
            let _ = update.install(bytes);
        }
    }

    async fn check(&self, service: &Service) -> Status {
        let mut update = match self.updater.check().await {
            Ok(Some(update)) if allowed(&update) => update,
            Ok(None) => return Status::Current,
            Err(tauri_plugin_updater::Error::ReleaseNotFound) => return Status::NoRelease,
            _ => return Status::Failed,
        };
        service.set(Status::Downloading);
        update.timeout = Some(Duration::from_secs(180));
        // Tauri verifies the installer signature AND the signed version.
        let Ok(bytes) = update.download(|_, _| {}, || {}).await else {
            return Status::Failed;
        };
        if cache(&self.path, &update, &bytes).is_err() {
            return Status::Failed;
        }
        Status::Ready {
            version: update.version,
        }
    }
}

pub struct Service {
    session: Option<Session>,
    status: Mutex<Status>,
}

impl Service {
    fn set(&self, value: Status) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = value;
    }
    fn start_check(self: &Arc<Self>) {
        if self.session.is_none() {
            return;
        }
        {
            let mut state = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(
                *state,
                Status::Checking | Status::Downloading | Status::Ready { .. }
            ) {
                return;
            }
            *state = Status::Checking;
        }
        let service = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            if let Some(session) = &service.session {
                service.set(session.check(&service).await);
            }
        });
    }
}

pub fn start(app: &App) {
    let (session, status) = match Session::open(app) {
        Ok(session) => (Some(session), Status::Current),
        Err(status) => (None, status),
    };
    let service = Arc::new(Service {
        session,
        status: Mutex::new(status),
    });
    app.manage(Arc::clone(&service));
    if service.session.is_some() {
        service.start_check();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(PERIOD).await;
                service.start_check();
            }
        });
    }
}

#[tauri::command]
pub fn update_status(
    window: tauri::Window,
    service: tauri::State<'_, Arc<Service>>,
    check: bool,
) -> Result<Status, &'static str> {
    if window.label() != "main" {
        return Err("기본 창에서 확인하세요.");
    }
    if check {
        service.inner().start_check();
    }
    let status = service.status.lock().unwrap_or_else(|e| e.into_inner());
    Ok(status.clone())
}
