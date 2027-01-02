//! A third-party add-on for Antigravity behind a switch: the limits panel
//! (yuhuan-dev/antigravity-usage-monitor).
//!
//! Nothing of it is inside this program: it has a licence of its own and is
//! fetched from its author when the switch goes on. The pinned version is
//! compared with the digest recorded here, so a changed or taken over
//! repository cannot put other code on the machine.
//!
//! It also follows its author's releases, unpinned, by the user's decision
//! (2026-12-14): they come out every few days, right after Antigravity. Those
//! versions nobody here has read; each archive is at least compared with the
//! digest GitHub gives for it.
//!
//! Off undoes what on did and keeps the files: the next on needs no network.
//!
//! It draws inside Antigravity's window through Chromium's debugging port,
//! which Antigravity opens only when started with `DEBUG_PORT_FLAG`. So the
//! switch also starts a running Antigravity again, and on Windows it writes the
//! flag into its shortcuts. Without that the plugin was on and nothing appeared
//! (2026-12-12); closing the window by hand does not help either, the program
//! stays in the tray.
//!
//! The Russian interface (CHANPAJN/antigravity-langpack) was a second add-on
//! until Antigravity learned Russian itself (2026-12-26): `retire_langpack`
//! takes it off the machines that still have it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addon {
    Limits,
}

/// What the window shows of one add-on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub on: bool,
    /// Installed and older than what `source` offers.
    pub outdated: bool,
    pub installed: Option<String>,
    pub available: Option<String>,
}

/// By number: an account that takes over an author's name does not get it.
const LIMITS_REPO: &str = "https://api.github.com/repositories/1417850082";
const LIMITS_ASSET: &str = "usage-monitor.zip";
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

/// An author's release.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Release {
    version: String,
    url: String,
    /// SHA-256 of the archive.
    sha256: String,
}

/// How a downloaded version is told to be the right one.
#[derive(Debug)]
enum Proof {
    Tree(&'static str),
    Archive(String),
}

/// The latest releases, once asked for, in the order of `Addon::ALL`.
static LATEST: Mutex<[Option<Release>; 1]> = Mutex::new([None]);

const LIMITS_VERSION: &str = "1.6.7";
const LIMITS_URL: &str = "https://github.com/yuhuan-dev/antigravity-usage-monitor/releases/download/v1.6.7/usage-monitor.zip";
const LIMITS_TREE: &str = "3838b0fdb4aa58e02a80597b5839630d494bdd2fddf85bfc143e735970f0806a";
const LIMITS_NAME: &str = "usage-monitor";

pub const DEBUG_PORT_FLAG: &str = "--remote-debugging-port=0";

/// Whether Antigravity has to be started with `DEBUG_PORT_FLAG`.
pub fn need_debug_port() -> bool {
    Addon::ALL.into_iter().any(Addon::is_on)
}

const ARCHIVE_LIMIT: usize = 64 * 1024 * 1024;
/// For the language pack's uninstaller.
const INSTALL_LIMIT: Duration = Duration::from_secs(360);

impl Addon {
    pub const ALL: [Addon; 1] = [Addon::Limits];

    pub fn title(self) -> &'static str {
        match self {
            Addon::Limits => "Показ лимитов",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Addon::Limits => {
                "Остаток лимитов и расход токенов в окне Antigravity. Сторонний плагин \
                 usage-monitor. Antigravity перезапустится."
            }
        }
    }

    fn dir(self) -> PathBuf {
        match self {
            Addon::Limits => gemini_config().join("plugins").join(LIMITS_NAME),
        }
    }

    fn manifest(self) -> &'static str {
        match self {
            Addon::Limits => "plugin.json",
        }
    }

    /// The pinned version, its address and digest.
    fn pinned(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Addon::Limits => (LIMITS_VERSION, LIMITS_URL, LIMITS_TREE),
        }
    }

    /// What to install: the author's latest release, or the pinned version
    /// when that is not older.
    fn source(self) -> (String, String, Proof) {
        let (version, url, tree) = self.pinned();
        let latest = LATEST.lock().ok().and_then(|l| l[self as usize].clone());
        match latest.filter(|l| crate::update::newer(version, &l.version)) {
            Some(l) => (l.version, l.url, Proof::Archive(l.sha256)),
            None => (version.into(), url.into(), Proof::Tree(tree)),
        }
    }

    fn ask_latest(self) -> Option<Release> {
        let url = format!("{LIMITS_REPO}/releases/latest");
        let body = crate::update::get(&url, "application/vnd.github+json", 2 * 1024 * 1024).ok()?;
        self.release(&String::from_utf8_lossy(&body))
    }

    /// The release in GitHub's answer. Its version is digits and dots only, as
    /// it goes into an address.
    fn release(self, json: &str) -> Option<Release> {
        let json: serde_json::Value = serde_json::from_str(json).ok()?;
        let version = json.get("tag_name")?.as_str()?.strip_prefix('v')?.to_string();
        if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        let text = |asset: &serde_json::Value, key: &str| Some(asset.get(key)?.as_str()?.to_string());
        let assets = json.get("assets")?.as_array()?;
        let asset = assets.iter().find(|a| text(a, "name").as_deref() == Some(LIMITS_ASSET))?;
        let url = text(asset, "browser_download_url")?;
        let sha256 = text(asset, "digest")?.strip_prefix("sha256:")?.to_ascii_lowercase();
        url.starts_with("https://github.com/")
            .then_some(Release { version, url, sha256 })
    }

    fn installed_version(self) -> Option<String> {
        version_in(&self.dir().join(self.manifest()))
    }

    fn is_on(self) -> bool {
        self.installed_version().is_some()
            && std::fs::read_to_string(gemini_config().join("config.json"))
                .map_or(true, |text| plugin_enabled(&text))
    }

    pub fn row(self) -> Row {
        let installed = self.installed_version();
        let source = self.source().0;
        let outdated = installed
            .as_deref()
            .is_some_and(|v| crate::update::newer(v, &source));
        Row {
            on: self.is_on(),
            outdated,
            installed,
            available: outdated.then_some(source),
        }
    }

    /// Puts the add-on the way the switch says. On also brings an older copy to
    /// the pinned version and drops any leftover `.git` directory from an earlier
    /// manual clone.
    pub fn set(self, on: bool) -> Result<(), String> {
        match (self, on) {
            (Addon::Limits, true) => {
                if self.installed_version().is_none()
                    || self.row().outdated
                    || has_git(&self.dir())
                {
                    self.fetch()?;
                }
                self.switch_plugin(true)
            }
            (Addon::Limits, false) => self.switch_plugin(false),
        }
    }

    /// Brings a switched-on add-on to the latest version and says which.
    /// Antigravity stays open: a changed `plugin.json` makes it load the plugin
    /// again.
    pub fn update(self) -> Result<Option<String>, String> {
        if !self.is_on() {
            return Ok(None);
        }
        if self.row().outdated || has_broken_git(&self.dir()) {
            self.fetch()?;
            return Ok(self.installed_version());
        }
        Ok(None)
    }

    /// Antigravity is closed first: it keeps `config.json` in memory and would
    /// write its own copy over ours.
    fn switch_plugin(self, on: bool) -> Result<(), String> {
        restart_around(|| {
            write_plugin_enabled(on)?;
            #[cfg(windows)]
            flag_shortcuts(&self.dir(), need_debug_port())?;
            Ok(())
        })
    }

    /// Downloads the pinned version, checks it and lays it over what is there,
    /// leaving the user's own settings beside it alone.
    fn fetch(self) -> Result<(), String> {
        let (version, url, proof) = self.source();
        let work = std::env::temp_dir().join(format!("agp-addon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        let result = (|| {
            let unpacked = work.join("files");
            std::fs::create_dir_all(&unpacked).map_err(|e| format!("временная папка: {e}"))?;
            let bytes = crate::update::get(&url, "*/*", ARCHIVE_LIMIT)?;
            let archive = work.join("archive");
            let sum = crate::update::sha256_hex(&bytes);
            std::fs::write(&archive, bytes).map_err(|e| format!("запись архива: {e}"))?;
            unpack(&archive, &unpacked)?;
            let root = find_plugin_root(&unpacked, self.manifest()).ok_or("архив пуст")?;
            let got = tree_digest(&root).map_err(|e| format!("проверка файлов: {e}"))?;
            let names_itself =
                version_in(&root.join(self.manifest())).as_deref() == Some(version.as_str());
            let same = names_itself
                && match proof {
                    Proof::Tree(want) => got == want,
                    Proof::Archive(want) => sum == want,
                };
            if !same {
                return Err("файлы не совпали с проверенной версией, установка отменена".into());
            }
            sync_tree(&root, &self.dir(), self.manifest()).map_err(|e| format!("копирование: {e}"))
        })();
        let _ = std::fs::remove_dir_all(&work);
        result
    }
}

fn has_git(dir: &Path) -> bool {
    dir.join(".git").exists()
}

fn has_broken_git(dir: &Path) -> bool {
    dir.join(".git").join("index.lock").exists()
}

/// Removes a stale `.git` directory containing `index.lock` from an enabled
/// add-on so its own ZIP updater stops failing. `None` when nothing was broken.
pub fn repair_broken_git() -> Option<Result<(), String>> {
    repair_broken_git_in(Addon::ALL.into_iter().filter(|a| a.is_on()).map(|a| (a.title(), a.dir())))
}

fn repair_broken_git_in<'a>(
    addons: impl IntoIterator<Item = (&'a str, PathBuf)>,
) -> Option<Result<(), String>> {
    let mut fixed = false;
    for (title, dir) in addons {
        if has_broken_git(&dir) {
            if let Err(e) = remove_dir_with_retry(&dir.join(".git")) {
                return Some(Err(format!("{title}: {e}")));
            }
            fixed = true;
        }
    }
    fixed.then_some(Ok(()))
}

fn find_plugin_root(unpacked: &Path, manifest: &str) -> Option<PathBuf> {
    if unpacked.join(manifest).is_file() {
        return Some(unpacked.to_path_buf());
    }
    for entry in std::fs::read_dir(unpacked).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join(manifest).is_file() {
            return Some(path);
        }
    }
    None
}

fn version_in(manifest: &Path) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(json.get("version")?.as_str()?.to_string())
}

/// Asks for the latest releases every hour and calls `found` once for each new
/// one, or again while an enabled add-on still needs an update or repair.
pub fn watch(found: impl Fn(Addon) + Send + 'static) {
    let _ = std::thread::Builder::new().name("addon-check".into()).spawn(move || loop {
        let mut wait = CHECK_EVERY;
        for addon in Addon::ALL {
            let Some(latest) = addon.ask_latest() else {
                wait = RETRY_AFTER;
                continue;
            };
            let is_new = LATEST.lock().is_ok_and(|mut known| {
                known[addon as usize].replace(latest.clone()) != Some(latest)
            });
            let needs_action =
                addon.is_on() && (addon.row().outdated || has_broken_git(&addon.dir()));
            if is_new || needs_action {
                found(addon);
            }
        }
        std::thread::sleep(wait);
    });
}

/// What the report says of the add-ons: enough to tell an old copy, a missing
/// flag and a plugin that does not start from one another.
pub fn diagnosis() -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for addon in Addon::ALL {
        let version = addon.installed_version().unwrap_or_else(|| "не установлено".into());
        let state = if addon.is_on() { "включено" } else { "выключено" };
        let dir = addon.dir();
        let git_note = if has_broken_git(&dir) {
            " (.git/index.lock)"
        } else if has_git(&dir) {
            " (.git)"
        } else {
            ""
        };
        let _ = writeln!(out, "{}: {state}, {version}{git_note}", addon.title());
    }
    #[cfg(windows)]
    let data = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    #[cfg(not(windows))]
    let data = home().join("Library/Application Support");
    let port = std::fs::read_to_string(data.join("Antigravity").join("DevToolsActivePort"))
        .ok()
        .and_then(|t| t.lines().next()?.trim().parse::<u16>().ok());
    match port.and_then(|p| Some((debug_port(p, "/json/version")?, debug_port(p, "/json/list")?))) {
        None => out.push_str("Порт отладки Antigravity закрыт: он не запущен или запущен без параметра\n"),
        Some((version, list)) => {
            let text = |v: &serde_json::Value, key: &str| {
                v.get(key).and_then(|x| x.as_str()).unwrap_or_default().to_string()
            };
            let agent = text(&version, "User-Agent");
            let app = agent.split(' ').find(|w| w.to_lowercase().starts_with("antigravity/"));
            let _ = writeln!(out, "Порт отладки открыт, {}", app.unwrap_or("версия неизвестна"));
            for page in list.as_array().into_iter().flatten() {
                // Up to the query: that is where the access tokens are.
                let url = text(page, "url");
                let url: String = url.split('?').next().unwrap_or_default().chars().take(60).collect();
                let _ = writeln!(out, "  {} {url}", text(page, "type"));
            }
        }
    }
    let log = home().join(".gemini/antigravity/sidecar_data/usage-monitor/panel/logs/sidecar.log");
    match std::fs::read(&log) {
        Err(_) => out.push_str("Плагин лимитов ещё не запускался\n"),
        Ok(bytes) => {
            out.push_str("Журнал плагина лимитов:\n");
            let text = String::from_utf8_lossy(&bytes);
            let lines: Vec<&str> = text.lines().collect();
            for line in &lines[lines.len().saturating_sub(15)..] {
                let _ = writeln!(out, "  {}", line.chars().take(200).collect::<String>());
            }
        }
    }
    out
}

/// One answer of Antigravity's debugging port.
fn debug_port(port: u16, path: &str) -> Option<serde_json::Value> {
    use std::io::{Read, Write};
    let wait = Duration::from_millis(700);
    let mut sock =
        std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), wait).ok()?;
    sock.set_read_timeout(Some(wait)).ok()?;
    write!(sock, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").ok()?;
    let mut got = Vec::new();
    // The server may keep the line open; what came before the pause is enough.
    let _ = sock.take(1024 * 1024).read_to_end(&mut got);
    let text = String::from_utf8_lossy(&got);
    let body = text.split_once("\r\n\r\n")?.1;
    serde_json::Deserializer::from_str(body).into_iter().next()?.ok()
}

/// Does `step` with Antigravity closed, if it was running, and opens it again
/// whatever came of the step.
pub fn restart_around(step: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let app = close_antigravity()?;
    let done = step();
    if let Some(app) = app {
        crate::patch_binary::launch_app(&app)
            .map_err(|e| format!("Antigravity закрыт и не открылся снова: {e}"))?;
    }
    done
}

/// Closes a running Antigravity and says where it was; `None` when it was not
/// running.
#[cfg(windows)]
fn close_antigravity() -> Result<Option<PathBuf>, String> {
    let find = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
                (Get-Process -Name 'Antigravity' -ErrorAction SilentlyContinue | \
                 Where-Object Path | Select-Object -First 1).Path";
    let out = crate::utils::powershell(find).ok_or("PowerShell не ответил")?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        return Ok(None);
    }
    let app = PathBuf::from(path);
    crate::patch_binary::quit_app(&app);
    // `taskkill` returns before the processes are gone, and a new copy started
    // meanwhile hands itself over to the old one.
    std::thread::sleep(Duration::from_secs(2));
    Ok(Some(app))
}

#[cfg(target_os = "macos")]
fn close_antigravity() -> Result<Option<PathBuf>, String> {
    const BINARY: &str = "/Contents/MacOS/Antigravity";
    let running = || -> Option<(String, PathBuf)> {
        let out = Command::new("/bin/ps").args(["-axo", "pid=,comm="]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).lines().find_map(|line| {
            let (pid, path) = line.trim().split_once(' ')?;
            let app = path.trim().strip_suffix(BINARY)?;
            app.ends_with("/Antigravity.app").then(|| (pid.to_string(), app.into()))
        })
    };
    let Some((pid, app)) = running() else {
        return Ok(None);
    };
    let _ = Command::new("/bin/kill").arg(&pid).status();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(250));
        if running().is_none() {
            return Ok(Some(app));
        }
    }
    Err("Antigravity не закрылся. Закройте его и переключите ещё раз".into())
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn close_antigravity() -> Result<Option<PathBuf>, String> {
    Ok(None)
}

/// Adds `DEBUG_PORT_FLAG` to Antigravity's shortcuts and sign-in entry, or
/// takes it out, with the plugin's own script for that.
#[cfg(windows)]
fn flag_shortcuts(plugin: &Path, on: bool) -> Result<(), String> {
    let script = plugin.join(r"sidecars\panel\backend\launcher\windows-shortcut-provision.ps1");
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .env("AGY_LAUNCH_ENABLED", if on { "1" } else { "0" })
        .env("AGY_LAUNCH_PRODUCT", "desktop");
    let out = crate::utils::bounded_output(
        crate::utils::no_window(&mut cmd),
        Duration::from_secs(60),
    );
    if out.is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("\"ok\":true")) {
        Ok(())
    } else {
        Err("не удалось изменить ярлыки Antigravity".into())
    }
}

#[cfg(windows)]
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
}

#[cfg(not(windows))]
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn gemini_config() -> PathBuf {
    home().join(".gemini").join("config")
}

/// What started the language pack at sign-in; its uninstaller takes it away.
fn autostart_file() -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join(r"Microsoft\Windows\Start Menu\Programs\Startup\Antigravity-langpack.lnk");
    #[cfg(target_os = "macos")]
    return home().join("Library/LaunchAgents/io.github.antigravity-langpack.daemon.plist");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    return home().join(".config/systemd/user/antigravity-langpack.service");
}

/// Absent means on: Antigravity runs a plugin it finds in the folder.
fn plugin_enabled(config: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(config)
        .ok()
        .and_then(|j| j.get("plugins")?.get(LIMITS_NAME)?.get("enabled")?.as_bool())
        .unwrap_or(true)
}

/// Antigravity's own config with one flag changed and the rest as it was.
fn with_plugin_enabled(config: &str, on: bool) -> Result<String, String> {
    use serde_json::{json, Value};
    let mut root: Value = if config.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(config).map_err(|e| format!("config.json не читается: {e}"))?
    };
    let bad = || "config.json незнакомого вида".to_string();
    root.as_object_mut()
        .ok_or_else(bad)?
        .entry("plugins")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(bad)?
        .entry(LIMITS_NAME)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(bad)?
        .insert("enabled".into(), Value::Bool(on));
    serde_json::to_string_pretty(&root).map_err(|e| e.to_string())
}

fn write_plugin_enabled(on: bool) -> Result<(), String> {
    let path = gemini_config().join("config.json");
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("config.json: {e}")),
    };
    let new = with_plugin_enabled(&old, on)?;
    let part = path.with_extension("json.agp");
    std::fs::write(&part, new)
        .and_then(|()| match std::fs::metadata(&path) {
            Ok(meta) => std::fs::set_permissions(&part, meta.permissions()),
            Err(_) => Ok(()),
        })
        .and_then(|()| std::fs::rename(&part, &path))
        .map_err(|e| format!("config.json: {e}"))
}

/// `tar` reads both `.tar.gz` and, being bsdtar on Windows and macOS, `.zip`.
fn unpack(archive: &Path, to: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join(r"System32\tar.exe");
    #[cfg(not(windows))]
    let tar = PathBuf::from("/usr/bin/tar");
    let mut cmd = Command::new(tar);
    cmd.arg("-xf").arg(archive).arg("-C").arg(to);
    let out = crate::utils::bounded_output(
        crate::utils::no_window(&mut cmd),
        Duration::from_secs(60),
    )
    .ok_or("архив не распаковался")?;
    if out.status.success() {
        Ok(())
    } else {
        Err("архив не распаковался".into())
    }
}

/// Every file under `dir`, as paths relative to it.
fn files_under(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        for entry in std::fs::read_dir(dir.join(&rel))? {
            let entry = entry?;
            let rel = rel.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                todo.push(rel);
            } else if kind.is_file() {
                found.push(rel);
            } else {
                // A link could lead the copy out of the folder; neither
                // archive has one.
                return Err(std::io::Error::other("ссылка в архиве"));
            }
        }
    }
    Ok(found)
}

/// SHA-256 over the sorted names, lengths and contents of all files.
fn tree_digest(dir: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut files: Vec<(String, PathBuf)> = files_under(dir)?
        .into_iter()
        .map(|rel| (rel.to_string_lossy().replace('\\', "/"), rel))
        .collect();
    files.sort();
    let mut hash = Sha256::new();
    for (name, rel) in files {
        let body = std::fs::read(dir.join(rel))?;
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update((body.len() as u64).to_le_bytes());
        hash.update(&body);
    }
    Ok(hex::encode(hash.finalize()))
}

/// Runtime directories inside a plugin root that belong to local installs
/// rather than the archive itself (`usage-monitor`'s `isSafeCopyPath`).
fn preserve_runtime_dir(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    name.eq_ignore_ascii_case(".data")
        || name.eq_ignore_ascii_case("node_modules")
        || name.eq_ignore_ascii_case("plan")
}

fn is_transient_fs_err(e: &std::io::Error) -> bool {
    cfg!(windows)
        && (e.kind() == std::io::ErrorKind::PermissionDenied
            || matches!(e.raw_os_error(), Some(5 | 32)))
}

fn clear_readonly(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return;
        }
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

fn clear_readonly_recursive(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            clear_readonly_recursive(&path);
        } else {
            clear_readonly(&path);
        }
    }
    clear_readonly(dir);
}

fn remove_file_with_retry(path: &Path) -> std::io::Result<()> {
    for attempt in 0..8 {
        clear_readonly(path);
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if is_transient_fs_err(&e) && attempt < 7 => {
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn remove_dir_with_retry(path: &Path) -> std::io::Result<()> {
    for attempt in 0..8 {
        clear_readonly_recursive(path);
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if is_transient_fs_err(&e) && attempt < 7 => {
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn copy_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    for attempt in 0..8 {
        if to.exists() {
            clear_readonly(to);
        }
        match std::fs::copy(from, to) {
            Ok(_) => return Ok(()),
            Err(e) if is_transient_fs_err(&e) && attempt < 7 => {
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn ensure_parent_dirs(to: &Path, rel: &Path) -> std::io::Result<()> {
    let Some(parent_rel) = rel.parent() else {
        return Ok(());
    };
    let mut cur = to.to_path_buf();
    for comp in parent_rel.components() {
        cur.push(comp);
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if !meta.file_type().is_dir() {
                remove_file_with_retry(&cur)?;
            }
        }
    }
    std::fs::create_dir_all(to.join(parent_rel))
}

fn prune_extraneous(from: &Path, to: &Path, rel: &Path) -> std::io::Result<()> {
    let cur_to = if rel.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rel)
    };
    let Ok(entries) = std::fs::read_dir(&cur_to) else {
        return Ok(());
    };
    let at_root = rel.as_os_str().is_empty();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if at_root && preserve_runtime_dir(&name) {
            continue;
        }
        let child_rel = rel.join(&name);
        let child_to = entry.path();
        let kind = entry.file_type()?;
        let child_from = from.join(&child_rel);
        let from_meta = std::fs::symlink_metadata(&child_from).ok();
        match (kind.is_dir(), from_meta) {
            (true, Some(m)) if m.file_type().is_dir() => {
                prune_extraneous(from, to, &child_rel)?;
            }
            (true, _) => {
                remove_dir_with_retry(&child_to)?;
            }
            (false, Some(m)) if m.file_type().is_file() => {}
            (false, _) => {
                remove_file_with_retry(&child_to)?;
            }
        }
    }
    Ok(())
}

/// Synchronises `from` into `to`, deleting leftover `.git` and stale files from
/// older versions before writing `last` (`plugin.json`) so Antigravity only
/// reloads once the full tree is clean.
fn sync_tree(from: &Path, to: &Path, last: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let files = files_under(from)?;
    let last_rel = Path::new(last);
    let mut deferred = None;
    for rel in files {
        if rel == last_rel {
            deferred = Some(rel);
            continue;
        }
        ensure_parent_dirs(to, &rel)?;
        let target = to.join(&rel);
        if std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_dir()) {
            remove_dir_with_retry(&target)?;
        }
        copy_with_retry(&from.join(&rel), &target)?;
    }
    prune_extraneous(from, to, Path::new(""))?;
    if let Some(rel) = deferred {
        ensure_parent_dirs(to, &rel)?;
        copy_with_retry(&from.join(&rel), &to.join(&rel))?;
    }
    Ok(())
}

// --- the language pack, now taken away ----------------------------------------

fn langpack_dir() -> PathBuf {
    home().join(".antigravity-langpack")
}

/// Takes the language pack off this machine, if it is there: its uninstaller
/// stops the service and its start at sign-in, then its folder goes. `None`
/// when there was nothing to take away.
pub fn retire_langpack() -> Option<Result<(), String>> {
    let dir = langpack_dir();
    if !dir.exists() && !autostart_file().exists() {
        return None;
    }
    Some((|| {
        if dir.join("cli.mjs").exists() {
            let said = run_as_user(&dir, &russian_off(&dir))?;
            if autostart_file().exists() {
                let last = said.lines().map(str::trim).rfind(|l| l.len() > 2);
                return Err(last.unwrap_or("удаление ничего не ответило").to_string());
            }
        } else if autostart_file().exists() {
            std::fs::remove_file(autostart_file()).map_err(|e| format!("автозапуск: {e}"))?;
        }
        // Its uninstaller takes the flag out of the shortcuts, and the limits
        // panel may still need it.
        #[cfg(windows)]
        if Addon::Limits.is_on() {
            flag_shortcuts(&Addon::Limits.dir(), true)?;
        }
        // On Windows a service that is still stopping holds its node.exe.
        let mut tries = 0;
        loop {
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(_) if tries < 20 => tries += 1,
                Err(e) => return Err(format!("папка {}: {e}", dir.display())),
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    })())
}

/// Through `cli.mjs` and not `install.sh --uninstall`: versions before 1.9 do
/// not know that flag and would install instead.
#[cfg(not(windows))]
fn russian_off(_dir: &Path) -> String {
    "PATH=\"$PWD/.runtime/node/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\" \
     node --disable-warning=ExperimentalWarning cli.mjs uninstall"
        .into()
}

#[cfg(not(windows))]
fn run_as_user(dir: &Path, script: &str) -> Result<String, String> {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(script).current_dir(dir);
    let out = crate::utils::bounded_output(&mut cmd, INSTALL_LIMIT)
        .ok_or("установщик не ответил вовремя")?;
    Ok(format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

#[cfg(windows)]
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

#[cfg(windows)]
fn russian_off(dir: &Path) -> String {
    format!(
        "$env:Path = {node} + ';' + $env:ProgramFiles + '\\nodejs;' + $env:LOCALAPPDATA + \
         '\\Programs\\nodejs;' + $env:Path; \
         & node --disable-warning=ExperimentalWarning {cli} uninstall",
        node = quoted(&dir.join(r".runtime\node")),
        cli = quoted(&dir.join("cli.mjs")),
    )
}

/// Runs `script` in PowerShell with the user's ordinary rights.
///
/// The window is usually elevated, and the uninstaller would then miss what the
/// user's own installer registered. So an elevated window goes through a
/// one-shot scheduled task.
#[cfg(windows)]
fn run_as_user(dir: &Path, script: &str) -> Result<String, String> {
    let work = std::env::temp_dir().join(format!("agp-addon-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("временная папка: {e}"))?;
    let file = |name: &str| work.join(name);
    // The mark makes PowerShell 5 read the file as UTF-8: the profile folder
    // may well have a Cyrillic name.
    let write = |name: &str, text: String| {
        std::fs::write(file(name), format!("\u{feff}{text}")).map_err(|e| format!("сценарий: {e}"))
    };
    let result = (|| {
        write(
            "step.ps1",
            format!(
                "[Console]::OutputEncoding=[Text.Encoding]::UTF8\r\nSet-Location -LiteralPath {}\r\n{script}\r\n",
                quoted(dir)
            ),
        )?;
        if !crate::utils::is_admin() {
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(file("step.ps1"));
            let out = crate::utils::bounded_output(crate::utils::no_window(&mut cmd), INSTALL_LIMIT)
                .ok_or("установщик не ответил вовремя")?;
            return Ok(format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        // Not `-Wait`: that also waits for every process the step leaves behind.
        write(
            "run.ps1",
            format!(
                "$p=Start-Process powershell -NoNewWindow -PassThru \
                 -RedirectStandardOutput {out} -RedirectStandardError {err} \
                 -ArgumentList ('-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"' + {step} + '\"')\r\n\
                 $null=$p.Handle; $p.WaitForExit()\r\nSet-Content -LiteralPath {done} -Value 1\r\n",
                out = quoted(&file("out")),
                err = quoted(&file("err")),
                step = quoted(&file("step.ps1")),
                done = quoted(&file("done")),
            ),
        )?;
        let register = format!(
            "$ErrorActionPreference='Stop'; \
             $a=New-ScheduledTaskAction -Execute \"$env:SystemRoot\\System32\\conhost.exe\" \
                 -Argument ('--headless powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"' + {run} + '\"'); \
             $p=New-ScheduledTaskPrincipal -UserId \"$env:USERDOMAIN\\$env:USERNAME\" \
                 -LogonType Interactive -RunLevel Limited; \
             $s=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries; \
             Register-ScheduledTask -TaskName '{ADDON_TASK}' -Action $a -Principal $p -Settings $s -Force | Out-Null; \
             Start-ScheduledTask -TaskName '{ADDON_TASK}'",
            run = quoted(&file("run.ps1")),
        );
        let started = crate::utils::powershell(&register).ok_or("PowerShell не ответил")?;
        if !started.status.success() {
            return Err(String::from_utf8_lossy(&started.stderr).trim().to_string());
        }
        let until = std::time::Instant::now() + INSTALL_LIMIT;
        while !file("done").exists() {
            if std::time::Instant::now() > until {
                return Err("установщик не ответил вовремя".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        let read = |name| {
            std::fs::read(file(name))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        };
        Ok(format!("{}\n{}", read("out"), read("err")))
    })();
    if crate::utils::is_admin() {
        let _ = crate::utils::powershell(&format!(
            "Unregister-ScheduledTask -TaskName '{ADDON_TASK}' -Confirm:$false -ErrorAction SilentlyContinue"
        ));
    }
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[cfg(windows)]
const ADDON_TASK: &str = "AG Personal Addon";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_flag_changes_and_nothing_else_does() {
        let config = r#"{"userSettings":{"b":1,"a":"x"},"plugins":{"swarm":{"enabled":true}}}"#;
        assert!(plugin_enabled(config));
        let off = with_plugin_enabled(config, false).unwrap();
        assert!(!plugin_enabled(&off));
        let j: serde_json::Value = serde_json::from_str(&off).unwrap();
        assert_eq!(j["plugins"]["swarm"]["enabled"], true);
        assert_eq!(j["userSettings"]["a"], "x");
        assert!(off.find("userSettings") < off.find("plugins"), "order kept");
        assert!(plugin_enabled(&with_plugin_enabled(&off, true).unwrap()));
        assert!(plugin_enabled(&with_plugin_enabled("", true).unwrap()));
    }

    #[test]
    fn a_config_that_does_not_parse_is_never_rewritten() {
        assert!(with_plugin_enabled("{ broken", true).is_err());
        assert!(with_plugin_enabled("[]", true).is_err());
        assert!(with_plugin_enabled(r#"{"plugins":[]}"#, true).is_err());
    }

    #[test]
    fn the_digest_sees_names_and_contents() {
        let dir = std::env::temp_dir().join(format!("agp-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/one"), "1").unwrap();
        let first = tree_digest(&dir).unwrap();
        std::fs::write(dir.join("a/one"), "2").unwrap();
        let changed = tree_digest(&dir).unwrap();
        std::fs::rename(dir.join("a/one"), dir.join("a/two")).unwrap();
        let renamed = tree_digest(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(first != changed && changed != renamed);
    }

    #[test]
    fn a_release_name_is_taken_only_as_a_plain_version() {
        let of = |tag: &str| {
            let url = format!("https://github.com/a/b/releases/download/{tag}/usage-monitor.zip");
            Addon::Limits.release(&format!(
                r#"{{"tag_name":"{tag}","assets":[{{"name":"usage-monitor.zip","digest":"sha256:ab","browser_download_url":"{url}"}}]}}"#
            ))
        };
        assert_eq!(of("v1.12.0").unwrap().version, "1.12.0");
        for bad in ["1.12.0", "v", "v1/../x", "v1.2-beta"] {
            assert_eq!(of(bad), None, "{bad}");
        }
        assert_eq!(Addon::Limits.release("not json"), None);
    }

    #[test]
    fn the_limits_release_needs_its_archive_and_digest() {
        let of = |asset: &str| {
            Addon::Limits.release(&format!(r#"{{"tag_name":"v1.7.0","assets":[{asset}]}}"#))
        };
        let url = "https://github.com/a/b/releases/download/v1.7.0/usage-monitor.zip";
        let found = of(&format!(
            r#"{{"name":"usage-monitor.zip","digest":"sha256:AB","browser_download_url":"{url}"}}"#
        ));
        let want = Release { version: "1.7.0".into(), url: url.into(), sha256: "ab".into() };
        assert_eq!(found, Some(want));
        assert_eq!(of(""), None);
        assert_eq!(of(&format!(r#"{{"name":"usage-monitor.zip","browser_download_url":"{url}"}}"#)), None);
    }

    /// Live: updates this machine's add-ons as the window does.
    #[test]
    #[ignore]
    fn update_the_addons_here() {
        for addon in Addon::ALL {
            let latest = addon.ask_latest().expect("a release");
            LATEST.lock().unwrap()[addon as usize] = Some(latest.clone());
            println!("{}: {:?}, {:?}", addon.title(), addon.source(), addon.update());
            assert_eq!(addon.installed_version(), Some(latest.version));
        }
        std::thread::sleep(Duration::from_secs(15));
        println!("{}", diagnosis());
    }

    /// Live: flips a switch on this machine. `AG_SWITCH=limits:on`.
    #[test]
    #[ignore]
    fn flip_a_switch_here() {
        let Ok(wanted) = std::env::var("AG_SWITCH") else { return };
        let (name, state) = wanted.split_once(':').unwrap();
        assert_eq!(name, "limits");
        let addon = Addon::Limits;
        addon.set(state == "on").unwrap();
        assert_eq!(addon.is_on(), state == "on");
        std::thread::sleep(Duration::from_secs(20));
        println!("{}", diagnosis());
    }

    /// Live: takes the language pack off this machine.
    #[test]
    #[ignore]
    fn retire_the_language_pack_here() {
        println!("{:?}", retire_langpack());
        assert!(!langpack_dir().exists() && !autostart_file().exists());
    }

    /// Network: what the pinned addresses serve is what was checked.
    #[test]
    #[ignore]
    fn the_pinned_archives_match() {
        for addon in Addon::ALL {
            let (version, url, want) = addon.pinned();
            let work = std::env::temp_dir().join(format!("agp-pin-{version}"));
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(work.join("f")).unwrap();
            let bytes = crate::update::get(url, "application/octet-stream", ARCHIVE_LIMIT).unwrap();
            std::fs::write(work.join("archive"), bytes).unwrap();
            unpack(&work.join("archive"), &work.join("f")).unwrap();
            let root = std::fs::read_dir(work.join("f")).unwrap().next().unwrap().unwrap().path();
            let got = tree_digest(&root).unwrap();
            println!("{} {version} {got}", addon.title());
            assert!(std::fs::read_to_string(root.join(addon.manifest()))
                .unwrap()
                .contains(version));
            std::fs::remove_dir_all(&work).unwrap();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn sync_tree_clears_git_and_stale_files_and_writes_manifest_last() {
        let root = std::env::temp_dir().join(format!("agp-sync-{}", std::process::id()));
        let _ = remove_dir_with_retry(&root);
        let src = root.join("src");
        let dst = root.join("dst");

        std::fs::create_dir_all(src.join("sidecars/panel")).unwrap();
        std::fs::write(src.join("plugin.json"), r#"{"version":"1.6.7"}"#).unwrap();
        std::fs::write(src.join("sidecars/panel/main.mjs"), "new").unwrap();
        std::fs::write(src.join("new_dir_as_file"), "file").unwrap();

        // Simulate an old git checkout overlaid with stale files, read-only packfiles,
        // and runtime directories that must survive.
        std::fs::create_dir_all(dst.join(".git/objects/pack")).unwrap();
        std::fs::write(dst.join(".git/index.lock"), "").unwrap();
        let pack = dst.join(".git/objects/pack/pack-1.pack");
        std::fs::write(&pack, "pack").unwrap();
        let mut perms = std::fs::metadata(&pack).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&pack, perms).unwrap();

        std::fs::create_dir_all(dst.join("sidecars/panel")).unwrap();
        std::fs::write(dst.join("sidecars/panel/old.mjs"), "stale").unwrap();
        std::fs::create_dir_all(dst.join("new_dir_as_file")).unwrap();
        std::fs::write(dst.join("new_dir_as_file/sub"), "old").unwrap();
        std::fs::create_dir_all(dst.join(".data")).unwrap();
        std::fs::write(dst.join(".data/keep.json"), "{}").unwrap();
        std::fs::create_dir_all(dst.join("node_modules/pkg")).unwrap();
        std::fs::write(dst.join("node_modules/pkg/index.js"), "").unwrap();
        std::fs::write(dst.join("plugin.json"), r#"{"version":"1.6.6"}"#).unwrap();

        sync_tree(&src, &dst, "plugin.json").unwrap();

        assert!(!dst.join(".git").exists(), ".git must be removed");
        assert!(!dst.join("sidecars/panel/old.mjs").exists(), "stale file must be pruned");
        assert!(dst.join("new_dir_as_file").is_file(), "dir-to-file conflict resolved");
        assert!(dst.join("sidecars/panel/main.mjs").is_file());
        assert_eq!(version_in(&dst.join("plugin.json")).as_deref(), Some("1.6.7"));
        assert!(dst.join(".data/keep.json").is_file(), ".data must survive");
        assert!(dst.join("node_modules/pkg/index.js").is_file(), "node_modules must survive");

        let _ = remove_dir_with_retry(&root);
    }

    #[test]
    fn find_plugin_root_accepts_wrapped_and_flat_unpacks() {
        let root = std::env::temp_dir().join(format!("agp-root-{}", std::process::id()));
        let _ = remove_dir_with_retry(&root);

        let wrapped = root.join("wrapped");
        std::fs::create_dir_all(wrapped.join("usage-monitor")).unwrap();
        std::fs::write(wrapped.join("extra-file"), "").unwrap();
        std::fs::write(wrapped.join("usage-monitor/plugin.json"), "{}").unwrap();
        assert_eq!(
            find_plugin_root(&wrapped, "plugin.json"),
            Some(wrapped.join("usage-monitor"))
        );

        let flat = root.join("flat");
        std::fs::create_dir_all(&flat).unwrap();
        std::fs::write(flat.join("plugin.json"), "{}").unwrap();
        assert_eq!(find_plugin_root(&flat, "plugin.json"), Some(flat.clone()));

        let _ = remove_dir_with_retry(&root);
    }

    #[test]
    fn repair_broken_git_removes_only_locked_git_dirs() {
        let root = std::env::temp_dir().join(format!("agp-repair-git-{}", std::process::id()));
        let _ = remove_dir_with_retry(&root);

        let broken = root.join("broken");
        std::fs::create_dir_all(broken.join(".git/objects")).unwrap();
        std::fs::write(broken.join(".git/index.lock"), "").unwrap();
        let ro = broken.join(".git/objects/obj");
        std::fs::write(&ro, "x").unwrap();
        let mut perms = std::fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro, perms).unwrap();

        let healthy = root.join("healthy");
        std::fs::create_dir_all(healthy.join(".git")).unwrap();

        assert!(repair_broken_git_in([("broken", broken.clone()), ("healthy", healthy.clone())])
            .unwrap()
            .is_ok());
        assert!(!broken.join(".git").exists());
        assert!(healthy.join(".git").exists());
        assert!(repair_broken_git_in([("healthy", healthy.clone())]).is_none());

        let _ = remove_dir_with_retry(&root);
    }
}
