// Win Sweep Buddy — Rust backend (Tauri 2).
// Safe whitelist-only cleaning. Browser cleaning is cache-only: never
// cookies, logins or passwords. Locked/in-use files are skipped and
// honestly reported, never counted as freed.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

static CANCEL: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------- settings
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub toggles: HashMap<String, bool>,
    pub browsers: HashMap<String, bool>,
    pub reminder: bool,
    pub autostart: bool,
    pub schedule: bool,
    pub repeat: String, // Daily | Weekly
    pub day: String,    // Sun..Sat
    pub time: String,   // "10:00 AM"
    pub runs: String,   // Quick Clean | Deep Scan
    pub lang: String,   // EN | BN
    pub sound: bool,
    pub last_clean: String,
    pub freed_total: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            toggles: HashMap::new(),
            browsers: HashMap::new(),
            reminder: true,
            autostart: true,
            schedule: false,
            repeat: "Weekly".into(),
            day: "Sun".into(),
            time: "10:00 AM".into(),
            runs: "Quick Clean".into(),
            lang: "EN".into(),
            sound: true,
            last_clean: "Never".into(),
            freed_total: 0,
        }
    }
}

fn app_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("WinSweepBuddy")
}
fn log_file() -> PathBuf {
    app_dir().join("logs").join("winsweep.log")
}
pub fn log(msg: &str) {
    let f = log_file();
    if let Some(p) = f.parent() {
        let _ = fs::create_dir_all(p);
    }
    let stamp = chrono_stamp();
    use std::io::Write;
    if let Ok(mut fh) = fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = writeln!(fh, "{} {}", stamp, msg);
    }
}
fn chrono_stamp() -> String {
    // Seconds since epoch -> civil date/time (UTC+6 Dhaka display is not
    // critical for the log; local offset applied from TZ-less arithmetic).
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 6 * 3600;
    let (days, tod) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        y,
        m,
        d,
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
fn load_settings() -> Settings {
    let f = app_dir().join("settings.json");
    fs::read_to_string(&f)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
/// Frontend saves must never roll back clean bookkeeping: a scheduled
/// clean (or another window) may have updated last_clean/freed_total
/// after the UI loaded its copy. Disk wins for those two fields.
fn merge_settings_for_save(mut incoming: Settings, disk: &Settings) -> Settings {
    incoming.last_clean = disk.last_clean.clone();
    incoming.freed_total = incoming.freed_total.max(disk.freed_total);
    incoming
}
fn save_settings(s: &Settings) {
    let _ = fs::create_dir_all(app_dir());
    if let Ok(j) = serde_json::to_string_pretty(s) {
        // Write-then-rename: a crash/power cut mid-write must not leave
        // a truncated settings.json that resets every toggle/schedule.
        let tmp = app_dir().join("settings.json.tmp");
        if fs::write(&tmp, j).is_ok() {
            let _ = fs::rename(&tmp, app_dir().join("settings.json"));
        }
    }
}

// ---------------------------------------------------------------- categories
#[derive(Serialize, Clone)]
pub struct Cat {
    pub id: String,
    pub en: String,
    pub bn: String,
    pub desc_en: String,
    pub desc_bn: String,
    pub default_on: bool,
    pub careful: bool,
}
fn cat(id: &str, en: &str, bn: &str, de: &str, db: &str, on: bool, careful: bool) -> Cat {
    Cat {
        id: id.into(),
        en: en.into(),
        bn: bn.into(),
        desc_en: de.into(),
        desc_bn: db.into(),
        default_on: on,
        careful,
    }
}
pub fn quick_cats() -> Vec<Cat> {
    vec![
        cat("recycle", "Recycle Bin", "রিসাইকেল বিন", "Empty the Recycle Bin", "রিসাইকেল বিন খালি করুন", false, false),
        cat("temp", "Temporary Files", "টেম্পোরারি ফাইল", "temp, %temp% and Prefetch (old .pf only)", "temp, %temp% ও Prefetch (শুধু পুরনো .pf)", true, false),
        cat("browser", "Browser Cache", "ব্রাউজার ক্যাশ", "Cache only — never cookies or logins", "শুধু ক্যাশ — কুকি বা লগইন নয়", true, false),
        cat("thumb", "Thumbnail Cache", "থাম্বনেইল ক্যাশ", "Explorer thumbnail and icon cache", "Explorer থাম্বনেইল ও আইকন ক্যাশ", true, false),
        cat("logs", "System Logs & Reports", "সিস্টেম লগ ও রিপোর্ট", "Crash reports and old logs", "ক্র্যাশ রিপোর্ট ও পুরনো লগ", true, false),
        cat("privacy", "Privacy Traces", "প্রাইভেসি ট্রেস", "Recent/search history, unpinned shortcuts only", "Recent/search history, শুধু unpinned shortcut", true, false),
    ]
}
pub fn deep_cats() -> Vec<Cat> {
    vec![
        cat("wu", "Windows Update Cache", "Windows Update ক্যাশ", "Downloaded update files", "ডাউনলোড করা update ফাইল", true, false),
        cat("winold", "Previous Windows (Windows.old)", "আগের Windows (Windows.old)", "Old Windows installation", "পুরনো Windows ইনস্টলেশন", false, true),
        cat("dumps", "Crash Dumps & Memory Files", "ক্র্যাশ ডাম্প ও মেমরি ফাইল", "Dump and error-report files", "ডাম্প ও error-report ফাইল", true, false),
        cat("dx", "DirectX Shader Cache", "DirectX Shader ক্যাশ", "Shader cache, rebuilt automatically", "Shader ক্যাশ, নিজে আবার তৈরি হয়", true, false),
        cat("delivery", "Delivery Optimization Files", "Delivery Optimization ফাইল", "Windows update delivery cache", "Windows update delivery ক্যাশ", true, false),
        cat("ram", "RAM / Standby Memory", "RAM / Standby মেমরি", "Release standby memory, apps stay open", "Standby মেমরি ছাড়ুন, অ্যাপ খোলা থাকে", true, false),
    ]
}

// ---------------------------------------------------------------- paths
fn env_path(key: &str) -> PathBuf {
    std::env::var_os(key).map(PathBuf::from).unwrap_or_default()
}
fn local() -> PathBuf { env_path("LOCALAPPDATA") }
fn roaming() -> PathBuf { env_path("APPDATA") }
fn windir() -> PathBuf {
    let w = env_path("WINDIR");
    if w.as_os_str().is_empty() { PathBuf::from(r"C:\Windows") } else { w }
}
fn home() -> PathBuf { env_path("USERPROFILE") }

#[cfg(windows)]
fn is_reparse(md: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_REPARSE_POINT: junctions/symlinks. DirEntry
    // file_type does not flag every junction, so check attributes —
    // cleaning must never walk through a junction into personal files.
    md.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn is_reparse(_md: &fs::Metadata) -> bool { false }

fn walk_files(root: &Path, out: &mut Vec<(PathBuf, u64)>, depth: u32) {
    if depth > 40 || CANCEL.load(Ordering::Relaxed) {
        return;
    }
    let md = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(_) => return,
    };
    if md.file_type().is_symlink() || is_reparse(&md) {
        return; // never follow links/junctions while cleaning
    }
    if md.is_file() {
        out.push((root.to_path_buf(), md.len()));
        return;
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            // DirEntry::metadata is symlink_metadata: links are seen, not
            // followed, and the size comes free with the same stat.
            let md = match e.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            if md.file_type().is_symlink() || is_reparse(&md) {
                continue;
            }
            if md.is_file() {
                out.push((e.path(), md.len()));
            } else if md.is_dir() {
                walk_files(&e.path(), out, depth + 1);
            }
        }
    }
}
fn all_files(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut v = Vec::new();
    walk_files(root, &mut v, 0);
    v
}
fn dir_size(p: &Path) -> u64 {
    all_files(p).iter().map(|(_, n)| *n).sum()
}
fn safe_dirs(root: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            let is_real_dir = e
                .metadata()
                .map(|m| m.is_dir() && !m.file_type().is_symlink() && !is_reparse(&m))
                .unwrap_or(false);
            if is_real_dir {
                out.push(p.clone());
                safe_dirs(&p, depth - 1, out);
            }
        }
    }
}

#[derive(Serialize, Clone)]
pub struct BrowserInfo {
    pub name: String,
    pub size: u64,
    #[serde(skip)]
    pub paths: Vec<PathBuf>,
}
pub fn browsers() -> Vec<BrowserInfo> {
    let defs: Vec<(&str, PathBuf)> = vec![
        ("Chrome", local().join(r"Google\Chrome\User Data")),
        ("Edge", local().join(r"Microsoft\Edge\User Data")),
        ("Firefox", roaming().join(r"Mozilla\Firefox\Profiles")),
        ("Brave", local().join(r"BraveSoftware\Brave-Browser\User Data")),
        ("Opera", roaming().join(r"Opera Software\Opera Stable")),
    ];
    let cache_names = [
        "Cache", "Code Cache", "GPUCache", "cache2", "ShaderCache", "GrShaderCache",
        // Service Worker cache storage + Dawn/Graphite shader caches +
        // Firefox startup cache: all rebuildable cache, never cookies,
        // logins, passwords or site settings.
        "CacheStorage", "DawnGraphiteCache", "DawnWebGPUCache", "GraphiteDawnCache",
        "Media Cache", "startupCache",
    ];
    let mut list = Vec::new();
    for (name, root) in defs {
        if !root.is_dir() {
            continue;
        }
        let mut dirs = Vec::new();
        safe_dirs(&root, 3, &mut dirs);
        let paths: Vec<PathBuf> = dirs
            .into_iter()
            .filter(|d| {
                d.file_name()
                    .map(|n| cache_names.iter().any(|c| n.eq_ignore_ascii_case(c)))
                    .unwrap_or(false)
            })
            .collect();
        if !paths.is_empty() {
            let size = paths.iter().map(|p| dir_size(p)).sum();
            list.push(BrowserInfo { name: name.into(), size, paths });
        }
    }
    list
}

/// A TEMP/TMP environment variable is user-editable: if it ever pointed
/// at Documents or a drive root, recursive temp cleaning would delete
/// personal files. Only accept a path that actually looks like a temp
/// folder (named Temp/Tmp, or inside LocalAppData / Windows).
fn is_safe_temp_path(p: &Path) -> bool {
    let lower = p.to_string_lossy().to_lowercase().replace('/', "\\");
    if lower.len() <= 3 {
        return false; // drive root, never
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name == "temp"
        || name == "tmp"
        || lower.contains("\\appdata\\local\\temp")
        || lower.ends_with("\\windows\\temp")
}

fn temp_paths() -> Vec<PathBuf> {
    let mut v = vec![
        local().join("Temp"),
        windir().join("Temp"),
        windir().join("Prefetch"),
    ];
    // %temp% / %tmp% honoured only when they point at a real temp folder.
    for cand in [std::env::temp_dir(), env_path("TEMP"), env_path("TMP")] {
        if !cand.as_os_str().is_empty() && is_safe_temp_path(&cand) {
            v.push(cand);
        }
    }
    // %prefetch% is not a standard Windows variable; it means
    // C:\Windows\Prefetch, included explicitly above.
    let mut seen = HashSet::new();
    v.retain(|p| seen.insert(p.to_string_lossy().to_lowercase()));
    v
}
fn is_old_prefetch(f: &Path) -> bool {
    let s = f.to_string_lossy().to_lowercase();
    if !s.contains("\\prefetch\\") {
        return true; // not a prefetch file: normal temp rules
    }
    let is_pf = f
        .extension()
        .map(|e| e.eq_ignore_ascii_case("pf"))
        .unwrap_or(false);
    if !is_pf {
        return false;
    }
    fs::metadata(f)
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().map(|d| d > Duration::from_secs(7 * 86400)).unwrap_or(false))
        .unwrap_or(false)
}
fn thumb_files() -> Vec<PathBuf> {
    let d = local().join(r"Microsoft\Windows\Explorer");
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(&d) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if (n.starts_with("thumbcache_") || n.starts_with("iconcache_")) && n.ends_with(".db") {
                v.push(e.path());
            }
        }
    }
    v
}
fn paths_for(id: &str, s: &Settings) -> Vec<PathBuf> {
    match id {
        "temp" => temp_paths(),
        "thumb" => vec![local().join(r"Microsoft\Windows\Explorer")],
        // Minidump belongs to Deep "dumps" only: listing it here too
        // double-counted the same bytes in Quick + Deep scan totals.
        "logs" => vec![
            local().join(r"Microsoft\Windows\WER"),
            windir().join("Logs"),
        ],
        "privacy" => vec![roaming().join(r"Microsoft\Windows\Recent")], // see privacy_files()
        "wu" => vec![windir().join(r"SoftwareDistribution\Download")],
        "winold" => {
            let root = windir()
                .ancestors()
                .last()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(r"C:\"));
            vec![root.join("Windows.old")]
        }
        "dumps" => vec![
            windir().join("Minidump"),
            windir().join("MEMORY.DMP"), // full memory dump, often GBs
            local().join("CrashDumps"),
            windir().join("LiveKernelReports"),
        ],
        "dx" => vec![
            local().join("D3DSCache"),
            local().join(r"Microsoft\DirectX Shader Cache"),
        ],
        "delivery" => vec![
            windir().join(r"SoftwareDistribution\DeliveryOptimization"),
            windir().join(r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization"),
            env_path("ProgramData").join(r"Microsoft\Windows\DeliveryOptimization"),
        ],
        "browser" => browsers()
            .into_iter()
            .filter(|b| s.browsers.get(&b.name).copied().unwrap_or(true))
            .flat_map(|b| b.paths)
            .collect(),
        _ => vec![],
    }
}
/// Overlapping whitelist roots (nested browser cache dirs, temp aliases)
/// must never double-count or double-delete the same file: scan size
/// and clean set are the same deduplicated list.
fn dedupe_files(files: Vec<(PathBuf, u64)>) -> Vec<(PathBuf, u64)> {
    let mut seen = HashSet::new();
    files
        .into_iter()
        .filter(|(f, _)| seen.insert(f.to_string_lossy().to_lowercase()))
        .collect()
}
fn files_for(id: &str, s: &Settings) -> Vec<(PathBuf, u64)> {
    if id == "thumb" {
        return thumb_files()
            .into_iter()
            .map(|f| {
                let n = fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
                (f, n)
            })
            .collect();
    }
    if id == "privacy" {
        return privacy_files(&roaming().join(r"Microsoft\Windows\Recent"))
            .into_iter()
            .map(|f| {
                let n = fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
                (f, n)
            })
            .collect();
    }
    let mut files: Vec<(PathBuf, u64)> =
        paths_for(id, s).iter().flat_map(|p| all_files(p)).collect();
    if id == "temp" {
        files.retain(|(f, _)| is_old_prefetch(f));
    }
    dedupe_files(files)
}
/// Privacy Traces file set: Recent shortcuts + jump-list history.
/// The Quick Access database (f01b4d95cf55d32a) holds BOTH pinned and
/// frequent folders, so it is never deleted — frequent/unpinned entries
/// are cleared through the shell API in clear_explorer_history(), which
/// keeps pinned folders. Original files are never touched.
fn privacy_files(recent: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(recent) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                v.push(p);
            }
        }
    }
    // CustomDestinations is NOT touched: it stores PINNED jump-list
    // items, and pinned items must stay. AutomaticDestinations is the
    // recent/frequent history (Quick Access pins file kept below).
    for sub in ["AutomaticDestinations"] {
        if let Ok(rd) = fs::read_dir(recent.join(sub)) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("f01b4d95cf55d32a") {
                    continue; // Quick Access pins live here — keep
                }
                if e.path().is_file() {
                    v.push(e.path());
                }
            }
        }
    }
    v
}

/// Explorer Home / sidebar "Recent", frequent (unpinned Quick Access)
/// and account-based Activity rows are NOT removed by deleting Recent
/// .lnk files alone: Explorer caches them in memory, rebuilds them from
/// RecentDocs/UserAssist/jump-list data, and (for OneDrive/Clipchamp
/// "edited this" rows) fetches them from the Microsoft account. That is
/// why they survived earlier Privacy cleans on the user's PC. The fix
/// layers every mechanism Explorer itself uses:
///  1. Folder Options privacy DWORDs off — ShowRecent, ShowFrequent and
///     ShowCloudFilesInQuickAccess = 0 — so Explorer neither shows nor
///     requests Recent / frequent / cloud rows (pinned folders stay).
///  2. SHAddToRecentDocs(SHARD_PIDL, NULL) — Explorer's own clear-history.
///  3. History registry trees deleted (RecentDocs, UserAssist,
///     FeatureUsage, TypedPaths, WordWheelQuery, RunMRU, ComDlg32 MRUs).
///  4. Recent .lnk + jump-list files deleted by the caller (pinned Quick
///     Access database f01b4d95cf55d32a always kept, originals untouched).
///  5. Shell change notifications + WM_SETTINGCHANGE so open Explorer
///     windows refresh at once instead of showing cached rows.
/// All values are HKCU and reversible in Folder Options -> Privacy.
const PRIVACY_HIDE_VALUES: &[(&str, &str, u32)] = &[
    (
        r"Software\Microsoft\Windows\CurrentVersion\Explorer",
        "ShowRecent",
        0,
    ),
    (
        r"Software\Microsoft\Windows\CurrentVersion\Explorer",
        "ShowFrequent",
        0,
    ),
    (
        r"Software\Microsoft\Windows\CurrentVersion\Explorer",
        "ShowCloudFilesInQuickAccess",
        0,
    ),
];
/// Back-compat name for the cloud-activity value (tests / docs).
#[allow(dead_code)]
const PRIVACY_CLOUD_ACTIVITY_OFF: (&str, &str, u32) = (
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer",
    "ShowCloudFilesInQuickAccess",
    0,
);
const PRIVACY_DELETE_KEYS: &[&str] = &[
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\RecentDocs",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\TypedPaths",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\WordWheelQuery",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\OpenSavePidlMRU",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\LastVisitedPidlMRU",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\FirstFolder",
];

#[cfg(windows)]
fn clear_explorer_history() {
    unsafe {
        // Registry first, via the Win32 API directly (no reg.exe process
        // spawns: faster, no console flash, real error codes to log).
        let mut hidden = 0;
        for (key, name, value) in PRIVACY_HIDE_VALUES {
            if win::reg_set_dword(key, name, *value) {
                hidden += 1;
            }
        }
        let mut deleted = 0;
        for key in PRIVACY_DELETE_KEYS {
            if win::reg_delete_tree(key) {
                deleted += 1;
            }
        }
        // SHARD_PIDL = 1, pv = NULL clears all usage data (Recent +
        // frequent Quick Access), keeping pinned folders.
        win::SHAddToRecentDocs(1, std::ptr::null());
        // Refresh open Explorer windows: Recent folder contents changed,
        // associations changed, and shell settings changed.
        let recent = roaming().join(r"Microsoft\Windows\Recent");
        let w = win::wide(&recent.to_string_lossy());
        // SHCNE_UPDATEDIR=0x1000, SHCNF_PATHW=0x0005
        win::SHChangeNotify(0x1000, 0x0005, w.as_ptr() as *const u8, std::ptr::null());
        // SHCNE_ASSOCCHANGED=0x08000000, SHCNF_IDLIST=0
        win::SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
        // WM_SETTINGCHANGE broadcast so Explorer re-reads Show* values.
        let shell = win::wide("ShellState");
        let mut result: usize = 0;
        win::SendMessageTimeoutW(
            0xffff, // HWND_BROADCAST
            0x001A, // WM_SETTINGCHANGE
            0,
            shell.as_ptr() as isize,
            0x0002, // SMTO_ABORTIFHUNG
            1000,
            &mut result,
        );
        log(&format!(
            "Privacy: Recent/Frequent/Cloud hidden ({}/{} values), {} history keys cleared",
            hidden,
            PRIVACY_HIDE_VALUES.len(),
            deleted
        ));
    }
}
#[cfg(not(windows))]
fn clear_explorer_history() {}

fn size_for(id: &str, s: &Settings) -> u64 {
    match id {
        "recycle" => recycle_size(),
        "ram" => standby_bytes(),
        _ => files_for(id, s).iter().map(|(_, n)| *n).sum(),
    }
}
pub fn fmt(b: u64) -> String {
    const GB: u64 = 1 << 30;
    const MB: u64 = 1 << 20;
    const KB: u64 = 1 << 10;
    if b >= GB {
        format!("{:.2} GB", b as f64 / GB as f64)
    } else if b >= MB {
        format!("{:.0} MB", b as f64 / MB as f64)
    } else if b >= KB {
        format!("{:.0} KB", b as f64 / KB as f64)
    } else {
        format!("{} B", b)
    }
}

// ---------------------------------------------------------------- Windows FFI
#[cfg(windows)]
mod win {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    pub struct MemoryStatusEx {
        pub dw_length: u32,
        pub dw_memory_load: u32,
        pub ull_total_phys: u64,
        pub ull_avail_phys: u64,
        pub ull_total_page_file: u64,
        pub ull_avail_page_file: u64,
        pub ull_total_virtual: u64,
        pub ull_avail_virtual: u64,
        pub ull_avail_extended_virtual: u64,
    }
    #[repr(C)]
    pub struct QueryRbInfo {
        pub cb_size: u32,
        pub i64_size: i64,
        pub i64_num_items: i64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Luid {
        pub low: u32,
        pub high: i32,
    }
    #[repr(C)]
    pub struct TokenPrivileges {
        pub count: u32,
        pub luid: Luid,
        pub attr: u32,
    }
    pub fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }
    extern "system" {
        pub fn GlobalMemoryStatusEx(m: *mut MemoryStatusEx) -> i32;
        pub fn SHQueryRecycleBinW(root: *const u16, info: *mut QueryRbInfo) -> i32;
        pub fn SHEmptyRecycleBinW(hwnd: isize, root: *const u16, flags: u32) -> i32;
        pub fn SHAddToRecentDocs(flags: u32, pv: *const u8);
        pub fn NtSetSystemInformation(cls: i32, info: *mut i32, len: u32) -> i32;
        pub fn GetCurrentProcess() -> isize;
        pub fn OpenProcessToken(proc: isize, access: u32, token: *mut isize) -> i32;
        pub fn LookupPrivilegeValueW(sys: *const u16, name: *const u16, luid: *mut Luid) -> i32;
        pub fn AdjustTokenPrivileges(
            token: isize,
            disable: i32,
            state: *mut TokenPrivileges,
            len: u32,
            prev: *mut u8,
            ret: *mut u32,
        ) -> i32;
        pub fn GetLogicalDrives() -> u32;
        pub fn GetDriveTypeW(root: *const u16) -> u32;
        pub fn GetDiskFreeSpaceExW(
            root: *const u16,
            free_avail: *mut u64,
            total: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }
    // Shell API used to open Explorer with the file actually selected /
    // highlighted (SHOpenFolderAndSelectItems). shell32/ole32 are not
    // guaranteed in Rust's default link set, so name them explicitly.
    #[link(name = "shell32")]
    extern "system" {
        pub fn ILCreateFromPathW(path: *const u16) -> *mut u8;
        pub fn ILClone(pidl: *const u8) -> *mut u8;
        pub fn ILRemoveLastID(pidl: *mut u8) -> i32;
        pub fn ILFindLastID(pidl: *const u8) -> *mut u8;
        pub fn ILFree(pidl: *mut u8);
        pub fn SHOpenFolderAndSelectItems(
            folder: *const u8,
            count: u32,
            items: *const *const u8,
            flags: u32,
        ) -> i32;
        pub fn SHChangeNotify(event: i32, flags: u32, item1: *const u8, item2: *const u8);
        pub fn SHGetKnownFolderPath(
            id: *const Guid,
            flags: u32,
            token: isize,
            path: *mut *mut u16,
        ) -> i32;
    }
    #[repr(C)]
    pub struct Guid {
        pub d1: u32,
        pub d2: u16,
        pub d3: u16,
        pub d4: [u8; 8],
    }
    #[link(name = "ole32")]
    extern "system" {
        pub fn CoInitializeEx(reserved: *const u8, coinit: u32) -> i32;
        pub fn CoUninitialize();
        pub fn CoTaskMemFree(ptr: *mut u8);
    }
    #[repr(C)]
    pub struct Margins {
        pub left: i32,
        pub right: i32,
        pub top: i32,
        pub bottom: i32,
    }
    #[link(name = "dwmapi")]
    extern "system" {
        pub fn DwmSetWindowAttribute(
            hwnd: isize,
            attr: u32,
            value: *const core::ffi::c_void,
            size: u32,
        ) -> i32;
        pub fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const Margins) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        pub fn RegCreateKeyExW(
            key: isize,
            sub: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            access: u32,
            security: *const u8,
            result: *mut isize,
            disposition: *mut u32,
        ) -> i32;
        pub fn RegSetValueExW(
            key: isize,
            name: *const u16,
            reserved: u32,
            ty: u32,
            data: *const u8,
            len: u32,
        ) -> i32;
        pub fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
        pub fn RegCloseKey(key: isize) -> i32;
    }
    pub fn reg_set_dword(subkey: &str, name: &str, value: u32) -> bool {
        unsafe {
            let hkcu: isize = 0x8000_0001u32 as i32 as isize;
            let mut key: isize = 0;
            // KEY_SET_VALUE = 0x0002
            if RegCreateKeyExW(
                hkcu,
                wide(subkey).as_ptr(),
                0,
                std::ptr::null(),
                0,
                0x0002,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            ) != 0
            {
                return false;
            }
            // REG_DWORD = 4
            let ok = RegSetValueExW(
                key,
                wide(name).as_ptr(),
                0,
                4,
                &value as *const u32 as *const u8,
                4,
            ) == 0;
            RegCloseKey(key);
            ok
        }
    }
    pub fn reg_delete_tree(subkey: &str) -> bool {
        unsafe {
            let hkcu: isize = 0x8000_0001u32 as i32 as isize;
            // ERROR_SUCCESS, or ERROR_FILE_NOT_FOUND (already gone = clear).
            matches!(RegDeleteTreeW(hkcu, wide(subkey).as_ptr()), 0 | 2)
        }
    }
    extern "system" {
        pub fn SendMessageTimeoutW(
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
            flags: u32,
            timeout: u32,
            result: *mut usize,
        ) -> isize;
        pub fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        pub fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        pub fn SetWindowPos(
            hwnd: isize,
            after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        pub fn CallWindowProcW(
            prev: isize,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        pub fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        pub fn EnumChildWindows(hwnd: isize, cb: isize, lparam: isize) -> i32;
    }
    // Performance Data Helper lives in pdh.lib, which Rust does not link by
    // default on Windows — without this the MSVC link fails with LNK2019
    // unresolved externals for every Pdh* symbol.
    #[link(name = "pdh")]
    extern "system" {
        pub fn PdhOpenQueryW(source: *const u16, user: usize, query: *mut isize) -> i32;
        pub fn PdhAddEnglishCounterW(query: isize, path: *const u16, user: usize, counter: *mut isize) -> i32;
        pub fn PdhCollectQueryData(query: isize) -> i32;
        pub fn PdhGetFormattedCounterValue(counter: isize, format: u32, ty: *mut u32, value: *mut PdhValue) -> i32;
        pub fn PdhCloseQuery(query: isize) -> i32;
    }
    #[repr(C)]
    pub struct PdhValue {
        pub c_status: u32,
        pub _pad: u32,
        pub large: i64,
    }
}
#[cfg(windows)]
fn recycle_size() -> u64 {
    unsafe {
        let mut info = win::QueryRbInfo {
            cb_size: std::mem::size_of::<win::QueryRbInfo>() as u32,
            i64_size: 0,
            i64_num_items: 0,
        };
        if win::SHQueryRecycleBinW(std::ptr::null(), &mut info) == 0 {
            info.i64_size.max(0) as u64
        } else {
            0
        }
    }
}
#[cfg(not(windows))]
fn recycle_size() -> u64 { 0 }
#[cfg(windows)]
fn empty_recycle() -> bool {
    unsafe { win::SHEmptyRecycleBinW(0, std::ptr::null(), 0x1 | 0x2 | 0x4) == 0 }
}
#[cfg(not(windows))]
fn empty_recycle() -> bool { false }

#[cfg(windows)]
fn ram() -> (u64, u64, u32) {
    unsafe {
        let mut m = win::MemoryStatusEx {
            dw_length: std::mem::size_of::<win::MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        win::GlobalMemoryStatusEx(&mut m);
        let total = m.ull_total_phys;
        let used = total.saturating_sub(m.ull_avail_phys);
        let pct = if total > 0 { (used * 100 / total) as u32 } else { 0 };
        (used, total, pct)
    }
}
#[cfg(not(windows))]
fn ram() -> (u64, u64, u32) { (0, 0, 0) }

#[cfg(windows)]
fn perf_counter(path: &str) -> u64 {
    unsafe {
        let mut query: isize = 0;
        if win::PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
            return 0;
        }
        let mut counter: isize = 0;
        let w = win::wide(path);
        let mut val = 0u64;
        if win::PdhAddEnglishCounterW(query, w.as_ptr(), 0, &mut counter) == 0
            && win::PdhCollectQueryData(query) == 0
        {
            let mut v = win::PdhValue { c_status: 0, _pad: 0, large: 0 };
            // PDH_FMT_LARGE = 0x00000400
            if win::PdhGetFormattedCounterValue(counter, 0x400, std::ptr::null_mut(), &mut v) == 0 {
                val = v.large.max(0) as u64;
            }
        }
        win::PdhCloseQuery(query);
        val
    }
}
#[cfg(windows)]
fn standby_bytes() -> u64 {
    perf_counter(r"\Memory\Standby Cache Normal Priority Bytes")
        + perf_counter(r"\Memory\Standby Cache Reserve Bytes")
}
#[cfg(not(windows))]
fn standby_bytes() -> u64 { 0 }

#[cfg(windows)]
fn purge_standby() -> bool {
    unsafe {
        let mut token: isize = 0;
        if win::OpenProcessToken(win::GetCurrentProcess(), 0x28, &mut token) != 0 {
            let name = win::wide("SeProfileSingleProcessPrivilege");
            let mut luid = win::Luid { low: 0, high: 0 };
            if win::LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) != 0 {
                let mut tp = win::TokenPrivileges { count: 1, luid, attr: 2 };
                win::AdjustTokenPrivileges(
                    token,
                    0,
                    &mut tp,
                    std::mem::size_of::<win::TokenPrivileges>() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
            }
        }
        // SystemMemoryListInformation = 80, MemoryPurgeStandbyList = 4.
        // Releases standby cache only; apps and files stay open.
        let mut cmd: i32 = 4;
        win::NtSetSystemInformation(80, &mut cmd, 4) == 0
    }
}
#[cfg(not(windows))]
fn purge_standby() -> bool { false }

#[derive(Serialize, Clone)]
pub struct Drive {
    pub name: String,
    pub total: u64,
    pub free: u64,
    pub used_pct: u32,
    pub healthy: bool,
}
#[cfg(windows)]
fn drives() -> Vec<Drive> {
    let mut out = Vec::new();
    unsafe {
        let mask = win::GetLogicalDrives();
        for i in 0..26 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root = format!("{}:\\", letter);
            let w = win::wide(&root);
            if !matches!(win::GetDriveTypeW(w.as_ptr()), 2 | 3) {
                continue; // fixed + removable, like the file scans
            }
            let (mut free_avail, mut total, mut total_free) = (0u64, 0u64, 0u64);
            if win::GetDiskFreeSpaceExW(w.as_ptr(), &mut free_avail, &mut total, &mut total_free) == 0
                || total == 0
            {
                continue;
            }
            let pct = ((total - free_avail) * 100 / total) as u32;
            out.push(Drive {
                name: format!("{}:", letter),
                total,
                free: free_avail,
                used_pct: pct,
                healthy: pct < 90,
            });
        }
    }
    out
}
#[cfg(not(windows))]
fn drives() -> Vec<Drive> { vec![] }

// ---------------------------------------------------------------- scan/clean
#[derive(Serialize, Clone)]
pub struct ScanResult {
    pub sizes: HashMap<String, u64>,
    pub browsers: Vec<BrowserInfo>,
    pub ram_used: u64,
    pub ram_total: u64,
    pub ram_pct: u32,
    pub drives: Vec<Drive>,
}
static SCAN_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// A scan may only populate the cache if nothing invalidated it while
/// it ran (a clean finishing mid-scan) and it was not cancelled —
/// otherwise stale pre-clean sizes come back as "fresh" status.
fn scan_cacheable(epoch_at_start: u64, epoch_now: u64, cancelled: bool) -> bool {
    epoch_at_start == epoch_now && !cancelled
}
fn do_scan() -> ScanResult {
    // Short cache: startup + a manual SCAN tap (or clean-rescan) can ask
    // twice in quick succession; a 2s-old result is identical work saved.
    // Invalidated by every clean, so post-clean status is always fresh.
    if let Ok(cache) = SCAN_CACHE.lock() {
        if let Some((at, result)) = &*cache {
            if at.elapsed() < Duration::from_secs(2) {
                return result.clone();
            }
        }
    }
    CANCEL.store(false, Ordering::Relaxed);
    let epoch = SCAN_EPOCH.load(Ordering::Relaxed);
    let s = load_settings();
    // Browsers walked once (was twice: category size + pill list).
    let browser_list = browsers();
    let browser_size: u64 = browser_list
        .iter()
        .filter(|b| s.browsers.get(&b.name).copied().unwrap_or(true))
        .map(|b| b.size)
        .sum();
    // All 12 categories in parallel: each walks different folders, so the
    // scan takes as long as the slowest category, not the sum of all.
    let cats: Vec<Cat> = quick_cats().into_iter().chain(deep_cats()).collect();
    let sizes: HashMap<String, u64> = std::thread::scope(|scope| {
        let handles: Vec<_> = cats
            .iter()
            .map(|c| {
                let s = &s;
                scope.spawn(move || {
                    let n = if c.id == "browser" {
                        browser_size
                    } else {
                        size_for(&c.id, s)
                    };
                    (c.id.clone(), n)
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    });
    let (ram_used, ram_total, ram_pct) = ram();
    let result = ScanResult {
        sizes,
        browsers: browser_list,
        ram_used,
        ram_total,
        ram_pct,
        drives: drives(),
    };
    if scan_cacheable(epoch, SCAN_EPOCH.load(Ordering::Relaxed), CANCEL.load(Ordering::Relaxed)) {
        if let Ok(mut cache) = SCAN_CACHE.lock() {
            *cache = Some((std::time::Instant::now(), result.clone()));
        }
    }
    result
}
static SCAN_CACHE: std::sync::Mutex<Option<(std::time::Instant, ScanResult)>> =
    std::sync::Mutex::new(None);
fn invalidate_scan_cache() {
    SCAN_EPOCH.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut cache) = SCAN_CACHE.lock() {
        *cache = None;
    }
}

#[derive(Serialize)]
pub struct CleanReport {
    pub freed: u64,
    pub skipped: u64,
    pub skipped_files: u32,
    pub notes: Vec<String>,
    pub cancelled: bool,
}
/// Remove now-empty subfolders under a cleaned whitelist root (the root
/// itself always stays, links/junctions are never followed or removed).
/// Without this, thousands of empty temp/update folders accumulate even
/// though every file inside them was cleaned.
fn prune_empty_dirs(root: &Path, depth: u32) {
    if depth > 40 || CANCEL.load(Ordering::Relaxed) {
        return;
    }
    let md = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(_) => return,
    };
    if !md.is_dir() || md.file_type().is_symlink() || is_reparse(&md) {
        return;
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            if CANCEL.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(m) = e.metadata() {
                if m.is_dir() && !m.file_type().is_symlink() && !is_reparse(&m) {
                    let p = e.path();
                    prune_empty_dirs(&p, depth + 1);
                    if CANCEL.load(Ordering::Relaxed) {
                        return;
                    }
                    // remove_dir only succeeds when truly empty.
                    let _ = fs::remove_dir(&p);
                }
            }
        }
    }
}

fn do_clean(cats: &[Cat], s: &mut Settings) -> CleanReport {
    CANCEL.store(false, Ordering::Relaxed);
    let (mut freed, mut skipped, mut skip_files) = (0u64, 0u64, 0u32);
    let mut notes = Vec::new();
    for c in cats {
        if CANCEL.load(Ordering::Relaxed) {
            break;
        }
        let on = s.toggles.get(&c.id).copied().unwrap_or(c.default_on);
        if !on {
            continue;
        }
        if c.id == "recycle" {
            let sz = recycle_size();
            if sz == 0 {
                notes.push("Recycle Bin: already empty".into());
            } else if empty_recycle() {
                freed += sz;
                notes.push(format!("Recycle Bin: {}", fmt(sz)));
            } else {
                skipped += sz;
                skip_files += 1;
                notes.push("Recycle Bin skipped".into());
            }
            continue;
        }
        if c.id == "ram" {
            let sz = standby_bytes();
            if purge_standby() {
                // RAM released is not disk space freed: never add it to
                // Freed / freed-so-far, or the report inflates by GBs.
                notes.push(format!("Standby memory released: {} (RAM, not disk)", fmt(sz)));
            } else {
                notes.push("Standby memory: needs administrator rights, skipped".into());
            }
            continue;
        }
        let files = files_for(&c.id, s);
        let (mut cf, mut cs, mut cn) = (0u64, 0u64, 0u32);
        for (f, len) in &files {
            if CANCEL.load(Ordering::Relaxed) {
                break;
            }
            // Try first (fast path, no extra stat/chmod per file); only a
            // failure pays for clearing read-only and one retry. Locked
            // files still fail and are reported skipped, never freed.
            let removed = fs::remove_file(f).is_ok() || {
                if let Ok(md) = fs::metadata(f) {
                    let mut perm = md.permissions();
                    perm.set_readonly(false);
                    let _ = fs::set_permissions(f, perm);
                }
                fs::remove_file(f).is_ok()
            };
            if removed {
                cf += len;
            } else {
                cs += len;
                cn += 1;
            }
        }
        // Tidy empty subfolders left behind in this category's roots.
        if !CANCEL.load(Ordering::Relaxed)
            && matches!(c.id.as_str(), "temp" | "logs" | "wu" | "winold" | "dumps" | "dx" | "delivery" | "browser")
        {
            for root in paths_for(&c.id, s) {
                prune_empty_dirs(&root, 0);
                // Windows.old itself must go once empty, or the folder
                // (and the "previous Windows" entry) lingers forever.
                // remove_dir only succeeds when truly empty.
                if c.id == "winold" && !CANCEL.load(Ordering::Relaxed) {
                    let _ = fs::remove_dir(&root);
                }
            }
        }
        if c.id == "privacy" && !CANCEL.load(Ordering::Relaxed) {
            // AFTER the .lnk/jump-list files are gone: clearing history
            // first let Explorer rebuild Recent from its cache/registry
            // and under-counted freed bytes.
            clear_explorer_history();
        }
        freed += cf;
        skipped += cs;
        skip_files += cn;
        notes.push(format!(
            "{}: freed {}{}",
            c.en,
            fmt(cf),
            if cn > 0 { format!(" · skipped {} locked ({})", cn, fmt(cs)) } else { String::new() }
        ));
    }
    // Recent / sidebar clearing must work from Deep Clean too: if the
    // Privacy Traces toggle is on but this run had no privacy category
    // (Deep), still clear Explorer history once at the end.
    let privacy_on = s.toggles.get("privacy").copied().unwrap_or(true);
    if privacy_on && !cats.iter().any(|c| c.id == "privacy") && !CANCEL.load(Ordering::Relaxed) {
        clear_explorer_history();
        notes.push("Privacy Traces: Recent & unpinned Quick Access cleared".into());
    }
    invalidate_scan_cache();
    let cancelled = CANCEL.load(Ordering::Relaxed);
    // Merge into freshly loaded settings so toggle/schedule changes
    // made while the clean ran are not overwritten by stale state.
    let mut fresh = load_settings();
    // A cancel before anything was freed is not a clean: do not stamp it.
    if !cancelled || freed > 0 {
        fresh.last_clean = last_clean_stamp();
    }
    fresh.freed_total += freed;
    save_settings(&fresh);
    s.last_clean = fresh.last_clean;
    s.freed_total = fresh.freed_total;
    log(&format!(
        "Clean freed={} skipped={} files={} cancelled={} | {}",
        freed,
        skipped,
        skip_files,
        cancelled,
        notes.join("; ")
    ));
    CleanReport { freed, skipped, skipped_files: skip_files, notes, cancelled }
}
fn last_clean_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 6 * 3600;
    let (days, tod) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (h24, min) = (tod / 3600, (tod % 3600) / 60);
    let (h12, ap) = if h24 == 0 {
        (12, "AM")
    } else if h24 < 12 {
        (h24, "AM")
    } else if h24 == 12 {
        (12, "PM")
    } else {
        (h24 - 12, "PM")
    };
    format!("{:02} {} {}, {}:{:02} {}", d, MONTHS[(m - 1) as usize], y, h12, min, ap)
}

// ---------------------------------------------------------------- file review
#[derive(Serialize)]
pub struct FileItem {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub extra: String,
    /// Duplicate group identity (content hash); empty for other scans.
    /// Grouping by name+size alone merged different files that happened
    /// to share a name and size into one fake duplicate group.
    pub group: String,
}
fn item(p: &Path, size: u64, extra: String) -> FileItem {
    FileItem {
        name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        path: p.to_string_lossy().into_owned(),
        size,
        extra,
        group: String::new(),
    }
}
/// Every fixed and removable drive root (C:\, D:\, E:\, ...). Network and
/// optical drives are left out: they can be slow, metered or read-only media,
/// and this scan is for the PC's own storage.
#[cfg(windows)]
fn scan_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    unsafe {
        let mask = win::GetLogicalDrives();
        for i in 0..26 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let root = PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char));
            let w = win::wide(&root.to_string_lossy());
            // DRIVE_REMOVABLE = 2, DRIVE_FIXED = 3.
            if matches!(win::GetDriveTypeW(w.as_ptr()), 2 | 3) && root.is_dir() {
                roots.push(root);
            }
        }
    }
    roots
}
#[cfg(not(windows))]
fn scan_roots() -> Vec<PathBuf> {
    let h = home();
    if h.is_dir() { vec![h] } else { vec![] }
}

/// OS / installer-owned folders at a drive root. Large & Duplicate scans
/// cover every other folder on every drive, but never offer these up for
/// manual deletion. A same-named folder nested inside the user's own folders
/// (e.g. E:\Projects\Windows) is NOT protected and is scanned normally.
fn protected_scan_dir(root: &Path, path: &Path) -> bool {
    if path.parent() != Some(root) {
        return false;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(
        name.as_str(),
        "windows"
            | "windows.old"
            | "program files"
            | "program files (x86)"
            | "$recycle.bin"
            | "system volume information"
            | "recovery"
            | "config.msi"
            | "msocache"
            | "$winreagent"
            | "$windows.~bt"
            | "$windows.~ws"
            | "perflogs"
            | "documents and settings"
    )
}
#[cfg(windows)]
fn is_system_or_reparse(md: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT (junctions/links).
    md.file_attributes() & (0x4 | 0x400) != 0
}
#[cfg(not(windows))]
fn is_system_or_reparse(_md: &fs::Metadata) -> bool { false }

/// Stream every file of at least `min_size` under every folder of `roots`.
/// Iterative (no recursion limit on deep trees), never follows links or
/// junctions, skips protected/system entries and unreadable folders, and
/// stops promptly when the user cancels. Read-only: nothing is deleted.
fn scan_files(roots: &[PathBuf], min_size: u64, visit: &mut dyn FnMut(PathBuf, u64)) {
    for root in roots {
        let mut stack: Vec<(PathBuf, u32)> = vec![(root.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if CANCEL.load(Ordering::Relaxed) {
                return;
            }
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                Err(_) => continue, // no permission / vanished: skip quietly
            };
            for entry in entries.flatten() {
                if CANCEL.load(Ordering::Relaxed) {
                    return;
                }
                let ft = match entry.file_type() {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                if ft.is_symlink() {
                    continue;
                }
                let path = entry.path();
                let md = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if is_system_or_reparse(&md) {
                    continue;
                }
                if ft.is_dir() {
                    if depth < 64 && !protected_scan_dir(root, &path) {
                        stack.push((path, depth + 1));
                    }
                } else if ft.is_file() && md.len() >= min_size {
                    visit(path, md.len());
                }
            }
        }
    }
}

fn large_files_from(roots: &[PathBuf]) -> Vec<FileItem> {
    // One thread per drive root: drives scan at the same time.
    if roots.len() > 1 {
        let mut all: Vec<FileItem> = std::thread::scope(|scope| {
            let handles: Vec<_> = roots
                .iter()
                .map(|r| scope.spawn(move || large_files_from(std::slice::from_ref(r))))
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .flatten()
                .collect()
        });
        all.sort_by(|a, b| b.size.cmp(&a.size));
        all.truncate(100);
        return all;
    }
    let mut list: Vec<FileItem> = Vec::new();
    scan_files(roots, 1 << 30, &mut |f, size| {
        let ext = f
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default();
        list.push(item(&f, size, ext));
        // Keep memory bounded on a whole-PC scan: only the top 100 survive.
        if list.len() >= 1000 {
            list.sort_by(|a, b| b.size.cmp(&a.size));
            list.truncate(100);
        }
    });
    list.sort_by(|a, b| b.size.cmp(&a.size));
    list.truncate(100);
    list
}
fn large_files() -> Vec<FileItem> {
    CANCEL.store(false, Ordering::Relaxed);
    let roots = scan_roots();
    log(&format!("Large Files scan: {} drive(s), all folders", roots.len()));
    large_files_from(&roots)
}

/// Cheap fingerprint: size + first and last 64 KiB. Only files that collide
/// here (and on size) get a full SHA-256, so a whole-PC duplicate scan does
/// not read every large file end to end.
fn partial_hash(f: &Path, size: u64) -> Option<String> {
    if CANCEL.load(Ordering::Relaxed) {
        return None;
    }
    let mut fh = fs::File::open(f).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    let mut buf = vec![0u8; 65536];
    let n = fh.read(&mut buf).ok()?;
    hasher.update(&buf[..n]);
    if size > 65536 {
        fh.seek(SeekFrom::End(-65536)).ok()?;
        let n = fh.read(&mut buf).ok()?;
        hasher.update(&buf[..n]);
    }
    Some(format!("{:x}", hasher.finalize()))
}
fn full_hash(f: &Path) -> Option<String> {
    let mut fh = fs::File::open(f).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 262144];
    loop {
        if CANCEL.load(Ordering::Relaxed) {
            return None;
        }
        match fh.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return None, // locked/unreadable: never guess a match
        }
    }
    Some(format!("{:x}", hasher.finalize()))
}

/// Hash many files across CPU threads (chunked scoped threads), keeping
/// cancel responsive inside full_hash. Order of results is not kept.
fn parallel_hash(
    files: Vec<PathBuf>,
    f: &(dyn Fn(&Path) -> Option<String> + Sync),
) -> Vec<(PathBuf, String)> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    if files.len() < 8 || threads < 2 {
        return files
            .into_iter()
            .filter_map(|p| f(&p).map(|h| (p, h)))
            .collect();
    }
    let chunk = files.len().div_ceil(threads);
    let chunks: Vec<Vec<PathBuf>> = files.chunks(chunk).map(|c| c.to_vec()).collect();
    std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .into_iter()
                        .filter_map(|p| f(&p).map(|h| (p, h)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .flatten()
            .collect()
    })
}

fn duplicate_files_from(roots: &[PathBuf]) -> Vec<FileItem> {
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    if roots.len() > 1 {
        // One thread per drive root, merged by size afterwards.
        let per_root: Vec<Vec<(PathBuf, u64)>> = std::thread::scope(|scope| {
            let handles: Vec<_> = roots
                .iter()
                .map(|r| {
                    scope.spawn(move || {
                        let mut v = Vec::new();
                        scan_files(std::slice::from_ref(r), 1 << 20, &mut |f, size| {
                            v.push((f, size))
                        });
                        v
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });
        for v in per_root {
            for (f, size) in v {
                by_size.entry(size).or_default().push(f);
            }
        }
    } else {
        scan_files(roots, 1 << 20, &mut |f, size| {
            by_size.entry(size).or_default().push(f);
        });
    }
    // Confirmed duplicate groups: (file size, copies). Exact content match
    // only — size, then partial hash, then full SHA-256 must all agree.
    let mut groups: Vec<(u64, String, Vec<PathBuf>)> = Vec::new();
    for (size, group) in by_size.into_iter().filter(|(_, g)| g.len() > 1) {
        if CANCEL.load(Ordering::Relaxed) {
            break;
        }
        let mut by_partial: HashMap<String, Vec<PathBuf>> = HashMap::new();
        // Parallel like the full hash: a huge same-size group used to
        // fingerprint serially and ignore Cancel for minutes.
        for (f, h) in parallel_hash(group, &|p| partial_hash(p, size)) {
            by_partial.entry(h).or_default().push(f);
        }
        for (_, group) in by_partial.into_iter().filter(|(_, g)| g.len() > 1) {
            if CANCEL.load(Ordering::Relaxed) {
                break;
            }
            let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
            for (f, h) in parallel_hash(group, &full_hash) {
                by_hash.entry(h).or_default().push(f);
            }
            for (hash, copies) in by_hash.into_iter().filter(|(_, g)| g.len() > 1) {
                groups.push((size, hash, copies));
            }
        }
    }
    // Biggest wasted space first; whole groups only, never split a group
    // across the row cap.
    groups.sort_by_key(|(size, _, copies)| {
        std::cmp::Reverse(size.saturating_mul((copies.len() - 1) as u64))
    });
    let mut list = Vec::new();
    for (size, hash, copies) in groups {
        if list.len() >= 500 {
            break;
        }
        let n = copies.len();
        for f in copies.into_iter().take(100) { // display cap; count stays in extra
            let mut it = item(&f, size, format!("{} copies", n));
            it.group = hash.clone();
            list.push(it);
        }
    }
    list
}
fn duplicate_files() -> Vec<FileItem> {
    CANCEL.store(false, Ordering::Relaxed);
    let roots = scan_roots();
    log(&format!("Duplicate Files scan: {} drive(s), all folders", roots.len()));
    duplicate_files_from(&roots)
}
fn is_installer_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe" | "msi" | "msix" | "appx" | "msixbundle" | "appxbundle"
    )
}
fn is_old_installer(path: &Path, modified: std::time::SystemTime) -> bool {
    let is_installer = path
        .extension()
        .map(|e| is_installer_ext(&e.to_string_lossy()))
        .unwrap_or(false);
    is_installer
        && modified
            .elapsed()
            .map(|d| d > Duration::from_secs(180 * 86400))
            .unwrap_or(false)
}
/// Cap each group separately. The old code merged both groups, sorted by
/// size and truncated to 200 — empty folders are 0 bytes, so >200 old
/// installers silently pushed EVERY empty folder out of the results.
fn cap_leftovers(mut empty: Vec<FileItem>, mut installers: Vec<FileItem>) -> Vec<FileItem> {
    empty.sort_by(|a, b| a.path.cmp(&b.path));
    empty.truncate(200);
    installers.sort_by(|a, b| b.size.cmp(&a.size));
    installers.truncate(200);
    empty.extend(installers);
    empty
}
/// One drive root, one walk: empty folders and old installers collected
/// together. Same rules as Large/Duplicate — protected OS folders at the
/// drive root are never entered or offered, links/junctions and system
/// entries are never followed, unreadable folders are skipped (never
/// guessed empty), cancel stops promptly. Read-only, manual review only.
fn leftovers_one_root(root: &Path) -> (Vec<FileItem>, Vec<FileItem>) {
    let mut empty: Vec<FileItem> = Vec::new();
    let mut installers: Vec<FileItem> = Vec::new();
    let mut stack: Vec<(PathBuf, u32)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if CANCEL.load(Ordering::Relaxed) {
            break;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue, // no permission / vanished: not "empty"
        };
        let mut saw_entry = false;
        for entry in entries {
            if CANCEL.load(Ordering::Relaxed) {
                break;
            }
            // Any entry at all — hidden, system, link — means the folder
            // is not empty (desktop.ini alone still counts).
            saw_entry = true;
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            let ft = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_symlink() {
                continue; // never follow links/junctions
            }
            let path = entry.path();
            let md = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            if is_system_or_reparse(&md) {
                continue;
            }
            if ft.is_dir() {
                if depth < 64 && !protected_scan_dir(root, &path) {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file()
                && md.modified().map(|t| is_old_installer(&path, t)).unwrap_or(false)
            {
                installers.push(item(&path, md.len(), "Old installer".into()));
                // Keep memory bounded on a whole-PC scan; the per-group
                // cap keeps only the biggest 200 installers anyway.
                if installers.len() >= 1000 {
                    installers.sort_by(|a, b| b.size.cmp(&a.size));
                    installers.truncate(200);
                }
            }
        }
        // Truly empty: readable, zero entries, and never the drive root
        // itself. Protected root folders are never pushed, so they can
        // never be reported here either.
        if !saw_entry && depth > 0 && !CANCEL.load(Ordering::Relaxed) {
            empty.push(item(&dir, 0, "Empty folder".into()));
            if empty.len() >= 1000 {
                empty.sort_by(|a, b| a.path.cmp(&b.path));
                empty.truncate(200);
            }
        }
    }
    (empty, installers)
}
fn leftovers_from(roots: &[PathBuf]) -> Vec<FileItem> {
    // One thread per drive root: drives scan at the same time, exactly
    // like Large/Duplicate. Per-group caps stay separate after merging.
    let (empty, installers) = if roots.len() > 1 {
        let per_root: Vec<(Vec<FileItem>, Vec<FileItem>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = roots
                .iter()
                .map(|r| scope.spawn(move || leftovers_one_root(r)))
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });
        let mut empty = Vec::new();
        let mut installers = Vec::new();
        for (e, i) in per_root {
            empty.extend(e);
            installers.extend(i);
        }
        (empty, installers)
    } else if let Some(root) = roots.first() {
        leftovers_one_root(root)
    } else {
        (Vec::new(), Vec::new())
    };
    cap_leftovers(empty, installers)
}
fn leftovers() -> Vec<FileItem> {
    CANCEL.store(false, Ordering::Relaxed);
    // All available drives, all folders — same scope as Large/Duplicate
    // (Nabin, 2026-12-17). Protected OS root folders stay excluded.
    let roots = scan_roots();
    log(&format!("Leftovers scan: {} drive(s), all folders", roots.len()));
    leftovers_from(&roots)
}


// ---------------------------------------------------------------- tray reminder
const REMINDER_THRESHOLD: u64 = 2 * (1 << 30);
/// Notify only while hidden in the tray (the visible window already
/// shows the in-app popup), and at most once a day while junk stays
/// over the threshold. Dropping back under resets the clock, so the
/// next crossing notifies again.
fn should_notify(above: bool, hidden: bool, secs_since_last: Option<u64>) -> bool {
    above && hidden && secs_since_last.map_or(true, |s| s >= 24 * 3600)
}
fn quick_junk_total(s: &Settings) -> u64 {
    // Same total the Dashboard/JS reminder uses (Quick categories),
    // walked in parallel. Deliberately not do_scan(): that resets the
    // shared CANCEL flag, which must never un-cancel a user scan.
    let browser_size: u64 = browsers()
        .iter()
        .filter(|b| s.browsers.get(&b.name).copied().unwrap_or(true))
        .map(|b| b.size)
        .sum();
    let cats = quick_cats();
    std::thread::scope(|scope| {
        let handles: Vec<_> = cats
            .iter()
            .map(|c| {
                scope.spawn(move || {
                    if c.id == "browser" { browser_size } else { size_for(&c.id, s) }
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).sum()
    })
}
fn spawn_reminder_thread(app: tauri::AppHandle) {
    // The old reminder was JS-only: a popup after the startup/manual
    // scan, once per session. Hidden in the tray it never re-checked
    // and the popup was invisible anyway. This Rust thread is the
    // real background reminder: first check 5 min after launch (so a
    // --tray autostart reminds promptly), then every 15 min.
    std::thread::spawn(move || {
        use tauri::Manager;
        use tauri_plugin_notification::NotificationExt;
        std::thread::sleep(Duration::from_secs(5 * 60));
        let mut last_notified: Option<std::time::Instant> = None;
        loop {
            let s = load_settings();
            if s.reminder && !CANCEL.load(Ordering::Relaxed) {
                let junk = quick_junk_total(&s);
                let above = junk > REMINDER_THRESHOLD;
                if !above {
                    last_notified = None;
                } else {
                    let hidden = app
                        .get_webview_window("main")
                        .map(|w| !w.is_visible().unwrap_or(true))
                        .unwrap_or(false);
                    if !hidden {
                        // Visible: the in-app popup covers it; don't
                        // toast again the moment it is hidden.
                        last_notified = Some(std::time::Instant::now());
                    } else if should_notify(
                        above,
                        hidden,
                        last_notified.map(|i| i.elapsed().as_secs()),
                    ) {
                        let body = format!(
                            "{} of junk found. Open Quick Clean to sweep it.",
                            fmt(junk)
                        );
                        match app
                            .notification()
                            .builder()
                            .title("Win Sweep Buddy — junk over 2 GB")
                            .body(body)
                            .show()
                        {
                            Ok(()) => {
                                last_notified = Some(std::time::Instant::now());
                                log(&format!("Tray reminder sent: {} junk", fmt(junk)));
                            }
                            Err(e) => log(&format!("Tray reminder failed: {e}")),
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(15 * 60));
        }
    });
}

// ---------------------------------------------------------------- autostart
/// HKCU Run key -> "<exe>" --tray. Works for installer and portable
/// alike; re-applied at startup/set_settings so a moved portable exe
/// self-heals. Toggle off (or uninstall) removes the value.
fn apply_autostart(s: &Settings) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("reg");
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let result = if s.autostart {
            let exe = std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            cmd.args([
                "add", key, "/v", "WinSweepBuddy", "/t", "REG_SZ",
                "/d", &format!("\"{}\" --tray", exe), "/f",
            ])
            .output()
        } else {
            cmd.args(["delete", key, "/v", "WinSweepBuddy", "/f"]).output()
        };
        match result {
            Ok(o) if o.status.success() => {
                log(if s.autostart { "Autostart on (--tray)" } else { "Autostart off" })
            }
            // Deleting a missing value is success (already off).
            Ok(_) if !s.autostart => {}
            Ok(o) => log(&format!(
                "Autostart error: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => log(&format!("Autostart error {e}")),
        }
    }
    #[cfg(not(windows))]
    let _ = s;
}

// ---------------------------------------------------------------- schedule

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&apos;")
}
fn schedule_task_xml(s: &Settings, exe: &str) -> String {
    let time = to_24h(&s.time);
    let trigger = if s.repeat == "Daily" {
        "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_string()
    } else {
        let day = match s.day.as_str() {
            "Mon" => "Monday", "Tue" => "Tuesday", "Wed" => "Wednesday",
            "Thu" => "Thursday", "Fri" => "Friday", "Sat" => "Saturday",
            _ => "Sunday",
        };
        format!(
            "<ScheduleByWeek><DaysOfWeek><{day}/></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>"
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>Muhammad Nabin</Author>
    <Description>Win Sweep Buddy scheduled clean</Description>
  </RegistrationInfo>
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>2026-01-01T{time}:00</StartBoundary>
      <Enabled>true</Enabled>
      {trigger}
    </CalendarTrigger>
  </Triggers>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT2H</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{}</Command>
      <Arguments>--scheduled-clean</Arguments>
    </Exec>
  </Actions>
</Task>"#,
        xml_escape(exe)
    )
}
fn create_schedule_task(s: &Settings, exe: &str) -> Result<(), String> {
    // schtasks /XML wants a UTF-16 file.
    let xml = schedule_task_xml(s, exe);
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let dir = app_dir();
    let _ = fs::create_dir_all(&dir);
    let file = dir.join("schedule-task.xml");
    fs::write(&file, bytes).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("schtasks");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = cmd
        .args(["/Create", "/TN", "WinSweepBuddy", "/XML"])
        .arg(&file)
        .args(["/F"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
fn apply_schedule(s: &Settings) {
    // Every toggle press used to respawn schtasks (console flash + lag),
    // even when the schedule itself had not changed. Only re-apply when
    // a schedule field actually differs from the last applied set.
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let sig = format!(
        "{}|{}|{}|{}|{}",
        s.schedule, s.repeat, s.day, s.time, s.runs
    );
    if let Ok(last) = LAST.lock() {
        if last.as_deref() == Some(sig.as_str()) {
            return;
        }
    }
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("schtasks");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
    // Normalised to Result<(), String>: XML success has no Output.
    let result: Result<(), String> = if !s.schedule {
        match cmd.args(["/Delete", "/TN", "WinSweepBuddy", "/F"]).output() {
            Ok(o) if o.status.success()
                || String::from_utf8_lossy(&o.stderr).to_lowercase().contains("cannot find") =>
            {
                Ok(())
            }
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        // Task XML (not plain schtasks flags) so a missed run catches
        // up: StartWhenAvailable runs it as soon as possible after the
        // PC was off/asleep at the scheduled time. Runs whether the
        // app is in the tray or fully closed — Windows launches the
        // headless --scheduled-clean process itself.
        match create_schedule_task(s, &exe) {
            Ok(()) => Ok(()),
            Err(e) => {
                log(&format!("Schedule XML failed ({e}), falling back to schtasks flags"));
                let t = to_24h(&s.time);
                let tr = format!("\"{}\" --scheduled-clean", exe);
                let mut args = vec![
                    "/Create".into(), "/TN".into(), "WinSweepBuddy".into(),
                    "/TR".into(), tr, "/ST".into(), t, "/F".into(),
                ];
                if s.repeat == "Daily" {
                    args.extend(["/SC".into(), "DAILY".into()]);
                } else {
                    let day = match s.day.as_str() {
                        "Mon" | "Tue" | "Wed" | "Thu" | "Fri" | "Sat" => s.day.to_uppercase(),
                        _ => "SUN".into(),
                    };
                    args.extend(["/SC".into(), "WEEKLY".into(), "/D".into(), day]);
                }
                match cmd.args(&args).output() {
                    Ok(o) if o.status.success() => Ok(()),
                    Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                    Err(e) => Err(e.to_string()),
                }
            }
        }
    };
    match result {
        Ok(()) => {
            // Cache only on success, so a failed apply retries next save.
            if let Ok(mut last) = LAST.lock() {
                *last = Some(sig);
            }
            log("Schedule applied")
        }
        Err(e) => log(&format!("Schedule error: {e}")),
    }
}
fn to_24h(t: &str) -> String {
    // "10:00 AM" -> "10:00", "7:30 PM" -> "19:30"
    let parts: Vec<&str> = t.split_whitespace().collect();
    if parts.len() != 2 {
        return "10:00".into();
    }
    let hm: Vec<&str> = parts[0].split(':').collect();
    if hm.len() != 2 {
        return "10:00".into();
    }
    let mut h: i32 = hm[0].parse().unwrap_or(10);
    let m: i32 = hm[1].parse().unwrap_or(0);
    if parts[1].eq_ignore_ascii_case("PM") && h < 12 {
        h += 12;
    }
    if parts[1].eq_ignore_ascii_case("AM") && h == 12 {
        h = 0;
    }
    format!("{:02}:{:02}", h, m)
}
/// Normalise a path for Explorer: backslashes, and no `\\?\` verbatim
/// prefix (the shell APIs and explorer.exe both mishandle it for select).
fn explorer_path(path: &str) -> String {
    let p = path.trim().replace('/', "\\");
    let p = p.strip_prefix("\\\\?\\UNC\\").map(|r| format!("\\\\{}", r)).unwrap_or(p);
    p.strip_prefix("\\\\?\\").map(|r| r.to_string()).unwrap_or(p)
}

/// Open Explorer at the item's folder with the item itself selected /
/// highlighted. The old `explorer.exe /select,<path>` single-argument form
/// lost the selection whenever the path contained spaces (Rust quoted the
/// whole `/select,...` argument, so Explorer just opened the folder with
/// nothing selected — reported on Large Files clicks). The shell API
/// SHOpenFolderAndSelectItems(parent, [child]) selects reliably for files
/// and folders alike; the correctly-quoted `/select,"<path>"` raw argument
/// is only a fallback if the shell call fails.
fn open_location(path: &str) {
    let path = explorer_path(path);
    #[cfg(windows)]
    {
        if shell_select(&path) {
            return;
        }
        log(&format!("Explorer select fell back for {}", path));
        use std::os::windows::process::CommandExt;
        let _ = Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

#[cfg(windows)]
fn shell_select(path: &str) -> bool {
    unsafe {
        // COINIT_APARTMENTTHREADED = 2. S_OK (0) / S_FALSE (1) both mean we
        // must balance with CoUninitialize; RPC_E_CHANGED_MODE means COM is
        // already up in another mode, which the shell call still tolerates.
        let hr_init = win::CoInitializeEx(std::ptr::null(), 2);
        let ok = (|| {
            let full = win::ILCreateFromPathW(win::wide(path).as_ptr());
            if full.is_null() {
                return false;
            }
            let parent = win::ILClone(full);
            let child = win::ILFindLastID(full);
            let mut selected = false;
            if !parent.is_null() && !child.is_null() && win::ILRemoveLastID(parent) != 0 {
                let items: [*const u8; 1] = [child];
                selected =
                    win::SHOpenFolderAndSelectItems(parent, 1, items.as_ptr(), 0) >= 0;
            }
            if !parent.is_null() {
                win::ILFree(parent);
            }
            win::ILFree(full);
            selected
        })();
        if hr_init >= 0 {
            win::CoUninitialize();
        }
        ok
    }
}

// ---------------------------------------------------------------- commands
#[tauri::command]
async fn get_settings() -> Settings {
    load_settings()
}
#[tauri::command]
async fn set_settings(settings: Settings) -> Settings {
    let settings = merge_settings_for_save(settings, &load_settings());
    save_settings(&settings);
    apply_schedule(&settings);
    apply_autostart(&settings);
    settings
}
#[tauri::command]
async fn categories() -> serde_json::Value {
    serde_json::json!({ "quick": quick_cats(), "deep": deep_cats() })
}
#[tauri::command]
async fn scan() -> ScanResult {
    tauri::async_runtime::spawn_blocking(do_scan)
        .await
        .unwrap_or(ScanResult {
            sizes: HashMap::new(),
            browsers: vec![],
            ram_used: 0,
            ram_total: 0,
            ram_pct: 0,
            drives: vec![],
        })
}
#[tauri::command]
async fn clean(which: String) -> CleanReport {
    tauri::async_runtime::spawn_blocking(move || {
        let mut s = load_settings();
        let cats = if which == "deep" { deep_cats() } else { quick_cats() };
        do_clean(&cats, &mut s)
    })
    .await
    .unwrap_or(CleanReport {
        freed: 0,
        skipped: 0,
        skipped_files: 0,
        notes: vec!["Clean failed to start".into()],
        cancelled: false,
    })
}
#[tauri::command]
fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}
#[tauri::command]
async fn large() -> Vec<FileItem> {
    tauri::async_runtime::spawn_blocking(large_files).await.unwrap_or_default()
}
#[tauri::command]
async fn duplicates() -> Vec<FileItem> {
    tauri::async_runtime::spawn_blocking(duplicate_files).await.unwrap_or_default()
}
#[tauri::command]
async fn leftovers_cmd() -> Vec<FileItem> {
    tauri::async_runtime::spawn_blocking(leftovers).await.unwrap_or_default()
}
#[tauri::command]
fn open_path(path: String) {
    open_location(&path);
}
#[tauri::command]
fn open_log() {
    let f = log_file();
    if let Some(p) = f.parent() {
        let _ = fs::create_dir_all(p);
    }
    if !f.exists() {
        let _ = fs::write(&f, "");
    }
    open_location(&f.to_string_lossy());
}
#[tauri::command]
fn log_path() -> String {
    log_file().to_string_lossy().into_owned()
}
/// The licence file itself, embedded from the repo LICENSE so the
/// download can never drift from the published licence text.
const LICENCE_TEXT: &str = include_str!("../../LICENSE");

fn save_licence_to(dir: &Path) -> Result<PathBuf, String> {
    let _ = fs::create_dir_all(dir);
    for n in 0..100 {
        let name = if n == 0 {
            "WinSweepBuddy-LICENSE.txt".to_string()
        } else {
            format!("WinSweepBuddy-LICENSE ({}).txt", n)
        };
        let path = dir.join(name);
        if path.exists() {
            // Same licence already there: hand back that file, no dupes.
            if fs::read_to_string(&path).map(|t| t == LICENCE_TEXT).unwrap_or(false) {
                return Ok(path);
            }
            continue;
        }
        fs::write(&path, LICENCE_TEXT).map_err(|e| e.to_string())?;
        return Ok(path);
    }
    Err("Could not save the licence file".into())
}

/// Real Downloads folder, honouring OneDrive / user redirection
/// (home\\Downloads is wrong when the folder was moved).
#[cfg(windows)]
fn downloads_dir() -> PathBuf {
    unsafe {
        // FOLDERID_Downloads {374DE290-123F-4565-9164-39C4925E467B}
        let id = win::Guid {
            d1: 0x374de290,
            d2: 0x123f,
            d3: 0x4565,
            d4: [0x91, 0x64, 0x39, 0xc4, 0x92, 0x5e, 0x46, 0x7b],
        };
        let mut ptr: *mut u16 = std::ptr::null_mut();
        if win::SHGetKnownFolderPath(&id, 0, 0, &mut ptr) >= 0 && !ptr.is_null() {
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            win::CoTaskMemFree(ptr as *mut u8);
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
    }
    home().join("Downloads")
}
#[cfg(not(windows))]
fn downloads_dir() -> PathBuf {
    home().join("Downloads")
}

#[tauri::command]
fn save_licence() -> Result<String, String> {
    // Try real Downloads first, then home, then Desktop — a redirected
    // or unwritable Downloads must not silently lose the download.
    let mut last_err = String::new();
    for dir in [downloads_dir(), home(), home().join("Desktop")] {
        match save_licence_to(&dir) {
            Ok(path) => {
                log(&format!("Licence saved to {}", path.display()));
                return Ok(path.to_string_lossy().into_owned());
            }
            Err(e) => {
                log(&format!("Licence save failed in {}: {}", dir.display(), e));
                last_err = e;
            }
        }
    }
    Err(format!("Could not save the licence file: {}", last_err))
}

#[tauri::command]
fn hide_to_tray(window: tauri::WebviewWindow) {
    // Minus button. Done in Rust because the JS window.hide() call was
    // silently rejected: capabilities had allow-close/allow-minimize but
    // NOT allow-hide, and the .catch(()=>{}) swallowed the denial — so
    // minus did nothing while cross worked. Custom commands need no
    // window capability, so this cannot regress that way.
    match window.hide() {
        Ok(()) => log("Hidden to tray (minus)"),
        Err(e) => log(&format!("Hide to tray failed: {e}")),
    }
}

#[tauri::command]
fn ui_ready() {
    // Re-apply the schedule once at startup: if the task was deleted
    // externally or the exe moved (portable), it self-heals instead of
    // silently never running until a schedule field changes.
    apply_schedule(&load_settings());
    apply_autostart(&load_settings());
    log("Started OK");
}


/// Kill the Windows accent-coloured native frame for good.
///
/// Root cause, round 2: the first fix stripped frame styles but then
/// RE-applied strip + DwmExtendFrameIntoClientArea + SetWindowPos(
/// SWP_FRAMECHANGED) on every Focused(true) — i.e. on every toggle
/// click. Each re-apply forced DWM to recalculate/repaint the
/// non-client area, which is exactly the orange native caption/ghost
/// frame flashing in and out over the app on his PC. Tao also restores
/// WS_MINIMIZEBOX-style bits around focus/minimise state changes.
///
/// Strongest correct fix, layered:
///  1. Window starts hidden (tauri.conf visible:false); frame is
///     stripped and the WndProc subclassed BEFORE first show, so a
///     native frame is never painted at all.
///  2. Style forced to WS_POPUP-only (no WS_CAPTION/THICKFRAME/BORDER/
///     DLGFRAME/SYSMENU/min/max boxes), ex-style gains WS_EX_APPWINDOW
///     (taskbar button kept) and loses every edge style.
///  3. Subclassed WndProc: WM_NCCALCSIZE returns 0 (client = whole
///     window, no non-client area exists to paint), WM_NCPAINT /
///     WM_NCUAHDRAWCAPTION / WM_NCUAHDRAWFRAME swallowed,
///     WM_NCACTIVATE returns TRUE without repaint, WM_NCHITTEST
///     always HTCLIENT (fixed size, custom drag), WM_STYLECHANGING
///     strips frame bits tao tries to restore.
///  4. DWM: NC rendering disabled, NC paint off, border/caption/text
///     colours NONE (orange accent can never draw), square corners,
///     zero glass margins — applied ONCE.
///  5. No re-strip on focus/resize/move any more (that was the flash);
///     SetWindowPos(FRAMECHANGED) only if a style actually changed.
///  6. WebView2 child windows get border styles stripped once too.
#[allow(dead_code)]
const FRAME_STYLES: isize = 0x00C0_0000 // WS_CAPTION
    | 0x0004_0000 // WS_THICKFRAME
    | 0x0080_0000 // WS_BORDER
    | 0x0040_0000 // WS_DLGFRAME
    | 0x0008_0000 // WS_SYSMENU
    | 0x0001_0000 // WS_MAXIMIZEBOX
    | 0x0002_0000; // WS_MINIMIZEBOX (custom minus button minimises)
#[allow(dead_code)]
const FRAME_EXSTYLES: isize = 0x0000_0100 // WS_EX_WINDOWEDGE
    | 0x0000_0200 // WS_EX_CLIENTEDGE
    | 0x0000_0001 // WS_EX_DLGMODALFRAME
    | 0x0002_0000; // WS_EX_STATICEDGE

#[allow(dead_code)]
fn frameless_style(style: isize) -> isize {
    // WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, keeping WS_VISIBLE /
    // WS_MINIMIZE state bits tao manages; every frame bit removed.
    (style & !FRAME_STYLES) | 0x8000_0000u32 as i32 as isize | 0x0400_0000 | 0x0200_0000
}
#[allow(dead_code)]
fn frameless_exstyle(exstyle: isize) -> isize {
    // WS_EX_APPWINDOW keeps the taskbar button for a WS_POPUP window.
    (exstyle & !FRAME_EXSTYLES) | 0x0004_0000
}

#[cfg(windows)]
static ORIGINAL_WNDPROC: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);

#[cfg(windows)]
extern "system" fn frameless_wndproc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCPAINT: u32 = 0x0085;
    const WM_NCACTIVATE: u32 = 0x0086;
    const WM_STYLECHANGING: u32 = 0x007C;
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
    match msg {
        // Client area = whole window: no caption/border exists.
        WM_NCCALCSIZE => return 0,
        // Never paint non-client area / themed caption / frame.
        WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => return 0,
        // Activation must not repaint a caption.
        WM_NCACTIVATE => return 1,
        // Fixed-size window, custom titlebar drag: everything is client.
        WM_NCHITTEST => return 1, // HTCLIENT
        WM_STYLECHANGING => {
            // STYLESTRUCT { styleOld, styleNew } — strip frame bits from
            // any style tao/DWM tries to restore, before it applies.
            if lparam != 0 {
                unsafe {
                    let style_new = (lparam as *mut isize).add(1);
                    *style_new = if wparam as i32 == -16 {
                        frameless_style(*style_new)
                    } else {
                        frameless_exstyle(*style_new)
                    };
                }
            }
        }
        _ => {}
    }
    let original = ORIGINAL_WNDPROC.load(Ordering::Relaxed);
    unsafe {
        if original != 0 {
            win::CallWindowProcW(original, hwnd, msg, wparam, lparam)
        } else {
            win::DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[cfg(windows)]
extern "system" fn strip_child_frame(hwnd: isize, _lparam: isize) -> i32 {
    unsafe {
        let style = win::GetWindowLongPtrW(hwnd, -16);
        let stripped = style & !FRAME_STYLES;
        if stripped != style {
            win::SetWindowLongPtrW(hwnd, -16, stripped);
        }
        let exstyle = win::GetWindowLongPtrW(hwnd, -20);
        let stripped_ex = exstyle & !FRAME_EXSTYLES;
        if stripped_ex != exstyle {
            win::SetWindowLongPtrW(hwnd, -20, stripped_ex);
        }
    }
    1 // continue enumerating
}

#[cfg(windows)]
fn strip_native_frame(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let style = win::GetWindowLongPtrW(hwnd, -16);
        let stripped = frameless_style(style);
        let exstyle = win::GetWindowLongPtrW(hwnd, -20);
        let stripped_ex = frameless_exstyle(exstyle);
        let changed = stripped != style || stripped_ex != exstyle;
        if stripped != style {
            win::SetWindowLongPtrW(hwnd, -16, stripped);
        }
        if stripped_ex != exstyle {
            win::SetWindowLongPtrW(hwnd, -20, stripped_ex);
        }
        // Subclass once: from here the WndProc itself refuses every
        // non-client paint/calc and any frame-style restoration.
        if ORIGINAL_WNDPROC.load(Ordering::Relaxed) == 0 {
            let prev = win::SetWindowLongPtrW(hwnd, -4, frameless_wndproc as *const () as isize);
            if prev != 0 {
                ORIGINAL_WNDPROC.store(prev, Ordering::Relaxed);
            }
        }
        // DWM attributes once only — re-applying them on focus was part
        // of the orange flash.
        static DWM_DONE: AtomicBool = AtomicBool::new(false);
        if !DWM_DONE.swap(true, Ordering::Relaxed) {
            // DWMWA_NCRENDERING_POLICY=2 (DISABLED=1), ALLOW_NCPAINT=4,
            // WINDOW_CORNER_PREFERENCE=33 (DONOTROUND=1),
            // BORDER_COLOR=34, CAPTION_COLOR=35, TEXT_COLOR=36 (NONE).
            for (attr, value) in [
                (2u32, 1u32),
                (4, 0),
                (33, 1),
                (34, 0xFFFF_FFFE),
                (35, 0xFFFF_FFFE),
                (36, 0xFFFF_FFFE),
            ] {
                win::DwmSetWindowAttribute(
                    hwnd,
                    attr,
                    &value as *const u32 as *const core::ffi::c_void,
                    4,
                );
            }
            let zero = win::Margins { left: 0, right: 0, top: 0, bottom: 0 };
            win::DwmExtendFrameIntoClientArea(hwnd, &zero);
            // WebView2 child windows: no border styles there either.
            win::EnumChildWindows(hwnd, strip_child_frame as *const () as isize, 0);
            log(&format!(
                "Frameless window: style {:#010x}->{:#010x} exstyle {:#010x}->{:#010x} subclassed={}",
                style as u32,
                stripped as u32,
                exstyle as u32,
                stripped_ex as u32,
                ORIGINAL_WNDPROC.load(Ordering::Relaxed) != 0
            ));
        }
        if changed {
            // SWP_NOSIZE|NOMOVE|NOZORDER|NOACTIVATE|FRAMECHANGED — only
            // when a style really changed, never on plain focus clicks.
            win::SetWindowPos(hwnd, 0, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020);
        }
    }
}
#[cfg(not(windows))]
#[allow(dead_code)]
fn strip_native_frame(_hwnd: isize) {}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--scheduled-clean") {
        // Headless scheduled run: toggles left ON, except Windows.old —
        // deleting the previous Windows always needs the in-app Careful
        // double-press confirm, never a silent scheduled run.
        let mut s = load_settings();
        let cats: Vec<Cat> = if s.runs == "Deep Scan" { deep_cats() } else { quick_cats() }
            .into_iter()
            .filter(|c| c.id != "winold")
            .collect();
        let report = do_clean(&cats, &mut s);
        log(&format!("Scheduled clean freed={} skipped={}", report.freed, report.skipped));
        return;
    }
    let smoke = args.iter().any(|a| a == "--smoke-ui");
    let start_in_tray = args.iter().any(|a| a == "--tray");
    log("Program start");
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Second launch restores the tray-hidden window.
            use tauri::Manager;
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .on_window_event(|window, event| {
            // Native minimize (Win+Down etc.) also goes to tray.
            if let tauri::WindowEvent::Resized(_) = event {
                if window.is_minimized().unwrap_or(false) {
                    let _ = window.hide();
                }
            }
            // Deliberately NO re-strip on focus/resize/move: re-applying
            // frame changes on every toggle click was itself flashing
            // the orange native frame. The subclassed WndProc refuses
            // non-client paint and frame-style restoration permanently.
        })
        .setup(move |app| {
            log("Window created");
            {
                use tauri::Manager;
                if let Some(w) = app.get_webview_window("main") {
                    // Window starts hidden (visible:false): strip +
                    // subclass BEFORE first show so a native frame is
                    // never painted, then reveal.
                    #[cfg(windows)]
                    if let Ok(hwnd) = w.hwnd() {
                        strip_native_frame(hwnd.0 as isize);
                    }
                    if start_in_tray {
                        // Autostart: stay hidden in the tray, no flash.
                        log("Started hidden in tray (--tray)");
                    } else {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                }
            }
            // System tray: minus hides here (off taskbar, app stays
            // running); tray click / Open restores; Quit and the
            // window cross fully exit.
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
                let open = MenuItem::with_id(app, "open", "Open Win Sweep Buddy", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&open, &quit])?;
                let mut tray = TrayIconBuilder::with_id("main-tray")
                    .tooltip("Win Sweep Buddy")
                    .menu(&menu)
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, event| {
                        use tauri::Manager;
                        match event.id.as_ref() {
                            "open" => {
                                if let Some(w) = app.get_webview_window("main") {
                                    let _ = w.unminimize();
                                    let _ = w.show();
                                    let _ = w.set_focus();
                                }
                            }
                            "quit" => app.exit(0),
                            _ => {}
                        }
                    })
                    .on_tray_icon_event(|tray, event| {
                        let restore = matches!(event, TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } | TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        });
                        if restore {
                            use tauri::Manager;
                            if let Some(w) = tray.app_handle().get_webview_window("main") {
                                let _ = w.unminimize();
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                        }
                    });
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                let _ = tray.build(app)?;
            }
            // Notification click restores the window (Windows reports
            // the click while the toast is on screen).
            {
                use tauri::Manager;
                use tauri_plugin_notification::NotificationExt;
                let handle = app.handle().clone();
                let _ = app.notification().on_action(move |_| {
                    if let Some(w) = handle.get_webview_window("main") {
                        let _ = w.unminimize();
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                });
            }
            spawn_reminder_thread(app.handle().clone());
            if smoke {
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(10));
                    log("SMOKE UI OK");
                    std::process::exit(0);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            set_settings,
            categories,
            scan,
            clean,
            cancel,
            large,
            duplicates,
            leftovers_cmd,
            open_path,
            open_log,
            log_path,
            save_licence,
            hide_to_tray,
            ui_ready
        ])
        .run(tauri::generate_context!())
        .expect("error while running Win Sweep Buddy");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fmt_units() {
        assert_eq!(fmt(0), "0 B");
        assert_eq!(fmt(2048), "2 KB");
        assert_eq!(fmt(5 << 20), "5 MB");
        assert_eq!(fmt(3 << 30), "3.00 GB");
    }
    #[test]
    fn explorer_path_normalises() {
        // Spaces must survive (they broke the old /select, argument);
        // slashes and the verbatim prefix must not reach the shell.
        assert_eq!(
            explorer_path(r"C:\Users\Nabin\My Files\big file.iso"),
            r"C:\Users\Nabin\My Files\big file.iso"
        );
        assert_eq!(explorer_path("E:/Data Output/a b.zip"), r"E:\Data Output\a b.zip");
        assert_eq!(explorer_path(r"\\?\E:\My Info's\dup file.png"), r"E:\My Info's\dup file.png");
        assert_eq!(explorer_path(r"\\?\UNC\server\share\f.txt"), r"\\server\share\f.txt");
    }
    #[test]
    fn tray_reminder_rules() {
        assert!(should_notify(true, true, None));
        assert!(!should_notify(true, false, None)); // visible: in-app popup
        assert!(!should_notify(false, true, None)); // under 2 GB
        assert!(!should_notify(true, true, Some(3600))); // not spammy
        assert!(should_notify(true, true, Some(24 * 3600)));
    }
    #[test]
    fn schedule_xml_catches_up_missed_runs() {
        let mut s = Settings::default();
        s.repeat = "Weekly".into(); s.day = "Fri".into(); s.time = "7:30 PM".into();
        let xml = schedule_task_xml(&s, r"C:\Apps\Win Sweep Buddy.exe");
        assert!(xml.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(xml.contains("<Friday/>"));
        assert!(xml.contains("2026-01-01T19:30:00"));
        assert!(xml.contains("--scheduled-clean"));
        s.repeat = "Daily".into();
        assert!(schedule_task_xml(&s, "x.exe").contains("<ScheduleByDay>"));
    }
    #[test]
    fn time_convert() {
        assert_eq!(to_24h("10:00 AM"), "10:00");
        assert_eq!(to_24h("7:30 PM"), "19:30");
        assert_eq!(to_24h("12:15 AM"), "00:15");
        assert_eq!(to_24h("12:15 PM"), "12:15");
    }
    #[test]
    fn privacy_keeps_quick_access_pins() {
        let base = std::env::temp_dir().join(format!("wsb-privacy-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("AutomaticDestinations")).unwrap();
        fs::create_dir_all(base.join("CustomDestinations")).unwrap();
        for f in [
            "Screenshot.lnk",
            "notes.txt",
            "AutomaticDestinations/f01b4d95cf55d32a.automaticDestinations-ms",
            "AutomaticDestinations/5f7b5f1e01b83767.automaticDestinations-ms",
            "CustomDestinations/aa.customDestinations-ms",
        ] {
            fs::write(base.join(f), b"x").unwrap();
        }
        let got: Vec<String> = privacy_files(&base)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(got.contains(&"Screenshot.lnk".to_string()));
        assert!(got.iter().any(|n| n.starts_with("5f7b5f1e")));
        // Pinned jump-list items live in CustomDestinations: kept.
        assert!(!got.iter().any(|n| n.ends_with("customDestinations-ms")));
        assert!(!got.iter().any(|n| n.starts_with("f01b4d95"))); // pins kept
        assert!(!got.contains(&"notes.txt".to_string())); // originals kept
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn privacy_hides_recent_frequent_and_cloud() {
        // Recent + frequent (unpinned Quick Access) + cloud Activity
        // must ALL be hidden, or Explorer keeps showing cached rows.
        let names: Vec<&str> = PRIVACY_HIDE_VALUES.iter().map(|(_, n, _)| *n).collect();
        assert_eq!(
            names,
            vec!["ShowRecent", "ShowFrequent", "ShowCloudFilesInQuickAccess"]
        );
        assert!(PRIVACY_HIDE_VALUES.iter().all(|(_, _, v)| *v == 0));
        // History trees that rebuild Recent/sidebar rows are cleared.
        for k in ["RecentDocs", "UserAssist", "FeatureUsage", "OpenSavePidlMRU"] {
            assert!(
                PRIVACY_DELETE_KEYS.iter().any(|x| x.ends_with(k)),
                "missing {}",
                k
            );
        }
    }
    #[test]
    fn frameless_style_has_no_native_frame() {
        // WS_OVERLAPPEDWINDOW | WS_VISIBLE in, WS_POPUP-only out: no
        // caption/border/sysmenu/min/max bits for DWM to paint orange.
        let overlapped = 0x00CF_0000isize | 0x1000_0000;
        let out = frameless_style(overlapped) as u32;
        assert_eq!(out & 0x00C0_0000, 0); // WS_CAPTION
        assert_eq!(out & 0x0004_0000, 0); // WS_THICKFRAME
        assert_eq!(out & 0x0008_0000, 0); // WS_SYSMENU
        assert_eq!(out & 0x0003_0000, 0); // min/max boxes
        assert_ne!(out & 0x8000_0000, 0); // WS_POPUP
        assert_ne!(out & 0x1000_0000, 0); // WS_VISIBLE kept
        let ex = frameless_exstyle(0x0000_0301) as u32;
        assert_eq!(ex & 0x0000_0301, 0); // edge styles gone
        assert_ne!(ex & 0x0004_0000, 0); // WS_EX_APPWINDOW (taskbar)
    }
    #[test]
    fn licence_download_saves_exact_text_once() {
        let base = std::env::temp_dir().join(format!("wsb-licence-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let first = save_licence_to(&base).unwrap();
        assert_eq!(first.file_name().unwrap(), "WinSweepBuddy-LICENSE.txt");
        let text = fs::read_to_string(&first).unwrap();
        assert!(text.contains("Copyright (c) 2026 Muhammad Nabin"));
        assert!(text.contains("may not claim credit"));
        assert!(text.contains("reverse engineer"));
        // Second click returns the same file, no duplicate pile-up.
        assert_eq!(save_licence_to(&base).unwrap(), first);
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn privacy_turns_off_cloud_activity() {
        // OneDrive/Clipchamp "edited this" Activity rows are account-
        // based insights, not local Recent files: Privacy clean must
        // set exactly this Folder Options DWORD to 0 (HKCU, reversible).
        assert_eq!(
            PRIVACY_CLOUD_ACTIVITY_OFF,
            (
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer",
                "ShowCloudFilesInQuickAccess",
                0
            )
        );
    }
    #[test]
    fn prefetch_only_old_pf() {
        assert!(is_old_prefetch(Path::new(r"C:\Windows\Temp\a.tmp")));
        assert!(!is_old_prefetch(Path::new(r"C:\Windows\Prefetch\layout.ini")));
        assert!(!is_old_prefetch(Path::new(r"C:\Windows\Prefetch\APP.EXE-123.pf"))); // fresh/missing
    }
    #[test]
    fn protected_only_at_drive_root() {
        // Root-relative paths so the test runs on any OS; on Windows the
        // roots passed in are drive roots like C:\ and E:\.
        let root = Path::new("/");
        assert!(protected_scan_dir(root, Path::new("/Windows")));
        assert!(protected_scan_dir(root, Path::new("/Program Files")));
        assert!(protected_scan_dir(root, Path::new("/$Recycle.Bin")));
        // Same name inside the user's own folders is scanned normally.
        assert!(!protected_scan_dir(root, Path::new("/Projects/Windows")));
        assert!(!protected_scan_dir(root, Path::new("/Users")));
        assert!(!protected_scan_dir(root, Path::new("/My Info's")));
    }
    #[test]
    fn duplicate_scan_covers_all_folders_and_drives() {
        let base = std::env::temp_dir().join(format!("wsb-dup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        // Two "drives", deeply nested folders outside Downloads/Documents/etc.
        let a = base.join("drive-e").join("My Info's").join("deep").join("deeper");
        let b = base.join("drive-g").join("OSINT Vault").join("Data Output");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let blob = vec![7u8; (1 << 20) + 123];
        fs::write(a.join("copy-a.bin"), &blob).unwrap();
        fs::write(b.join("copy-b.bin"), &blob).unwrap();
        // Same size, different content: must NOT be reported.
        fs::write(b.join("same-size.bin"), vec![9u8; (1 << 20) + 123]).unwrap();
        let roots = vec![base.join("drive-e"), base.join("drive-g")];
        let got = duplicate_files_from(&roots);
        let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names.len(), 2, "got {:?}", names);
        assert!(names.contains(&"copy-a.bin") && names.contains(&"copy-b.bin"));
        assert!(got.iter().all(|i| i.extra == "2 copies"));
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn large_scan_covers_all_folders_and_drives() {
        let base = std::env::temp_dir().join(format!("wsb-large-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let a = base.join("drive-e").join("Games").join("install");
        let b = base.join("drive-g").join("backups");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        // Sparse files: instant, no real disk use.
        let big = fs::File::create(a.join("game.pak")).unwrap();
        big.set_len(2 << 30).unwrap();
        let bigger = fs::File::create(b.join("backup.iso")).unwrap();
        bigger.set_len(3 << 30).unwrap();
        fs::write(b.join("small.txt"), b"hi").unwrap();
        let roots = vec![base.join("drive-e"), base.join("drive-g")];
        let got = large_files_from(&roots);
        let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["backup.iso", "game.pak"]); // biggest first
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn temp_path_must_look_like_temp() {
        // A redirected TEMP must never turn Documents/drive-root into a
        // recursive delete target.
        assert!(is_safe_temp_path(Path::new(r"C:\Users\Nabin\AppData\Local\Temp")));
        assert!(is_safe_temp_path(Path::new(r"C:\Windows\Temp")));
        assert!(is_safe_temp_path(Path::new(r"D:\Scratch\tmp")));
        assert!(!is_safe_temp_path(Path::new(r"C:\Users\Nabin\Documents")));
        assert!(!is_safe_temp_path(Path::new(r"C:\")));
        assert!(!is_safe_temp_path(Path::new(r"E:\OSINT Vault")));
    }
    #[test]
    fn prune_removes_only_empty_subfolders() {
        let base = std::env::temp_dir().join(format!("wsb-prune-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("a").join("b")).unwrap();
        fs::create_dir_all(base.join("keep")).unwrap();
        fs::write(base.join("keep").join("f.txt"), b"x").unwrap();
        prune_empty_dirs(&base, 0);
        assert!(base.is_dir()); // root stays
        assert!(!base.join("a").exists()); // empty chain gone
        assert!(base.join("keep").join("f.txt").exists()); // files untouched
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn leftovers_empty_folders_survive_installer_cap() {
        // Regression: merged sort+truncate(200) dropped all 0-byte empty
        // folders whenever >200 old installers existed.
        let empty: Vec<FileItem> = (0..5)
            .map(|i| item(Path::new(&format!("/x/empty{}", i)), 0, "Empty folder".into()))
            .collect();
        let inst: Vec<FileItem> = (0..300)
            .map(|i| item(Path::new(&format!("/x/setup{}.exe", i)), 1000 + i, "Old installer".into()))
            .collect();
        let got = cap_leftovers(empty, inst);
        assert_eq!(got.iter().filter(|i| i.extra == "Empty folder").count(), 5);
        assert_eq!(got.iter().filter(|i| i.extra == "Old installer").count(), 200);
        // Old-installer rule: installer extension + modified >180 days.
        let old = std::time::SystemTime::now() - Duration::from_secs(181 * 86400);
        let fresh = std::time::SystemTime::now() - Duration::from_secs(86400);
        assert!(is_old_installer(Path::new("/x/Setup.EXE"), old));
        assert!(is_old_installer(Path::new("/x/app.msix"), old));
        assert!(!is_old_installer(Path::new("/x/Setup.exe"), fresh));
        assert!(!is_old_installer(Path::new("/x/notes.txt"), old));
    }
    #[test]
    fn leftovers_finds_deep_empty_only() {
        let base = std::env::temp_dir().join(format!("wsb-left-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        // Empty folder deeper than the old depth-4 limit.
        fs::create_dir_all(base.join("a/b/c/d/e/empty-deep")).unwrap();
        fs::create_dir_all(base.join("has-hidden")).unwrap();
        fs::write(base.join("has-hidden/desktop.ini"), b"x").unwrap();
        fs::write(base.join("fresh-setup.exe"), b"x").unwrap();
        CANCEL.store(false, Ordering::Relaxed);
        let got = leftovers_from(std::slice::from_ref(&base));
        let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
        assert!(names.contains(&"empty-deep"), "got {:?}", names);
        assert!(!names.contains(&"has-hidden"));
        assert!(!names.contains(&"fresh-setup.exe")); // fresh, not old
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn leftovers_scan_covers_all_drives_but_not_protected_root() {
        let base = std::env::temp_dir().join(format!("wsb-left-drives-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        // Two "drives": protected OS folder at a root, same name nested in
        // the user's own folders, and an empty folder on the other drive.
        fs::create_dir_all(base.join("drive-e/Windows/empty-protected")).unwrap();
        fs::create_dir_all(base.join("drive-e/Projects/Windows/empty-nested")).unwrap();
        fs::create_dir_all(base.join("drive-g/deep/empty-g")).unwrap();
        CANCEL.store(false, Ordering::Relaxed);
        let roots = vec![base.join("drive-e"), base.join("drive-g")];
        let got = leftovers_from(&roots);
        let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
        assert!(names.contains(&"empty-nested"), "got {:?}", names);
        assert!(names.contains(&"empty-g"), "got {:?}", names);
        assert!(!names.contains(&"empty-protected"), "got {:?}", names);
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn final_batch_regressions() {
        // Settings save never rolls back clean bookkeeping.
        let mut incoming = Settings::default();
        incoming.freed_total = 10;
        incoming.last_clean = "Never".into();
        let mut disk = Settings::default();
        disk.freed_total = 999;
        disk.last_clean = "17 Dec 2026".into();
        let merged = merge_settings_for_save(incoming, &disk);
        assert_eq!(merged.freed_total, 999);
        assert_eq!(merged.last_clean, "17 Dec 2026");
        // Overlapping roots never double-count a file.
        let dup = vec![
            (PathBuf::from(r"C:\Cache\a.bin"), 5),
            (PathBuf::from(r"c:\cache\A.BIN"), 5),
            (PathBuf::from(r"C:\Cache\b.bin"), 7),
        ];
        assert_eq!(dedupe_files(dup).len(), 2);
        // Stale/cancelled scans never repopulate the cache.
        assert!(scan_cacheable(3, 3, false));
        assert!(!scan_cacheable(3, 4, false)); // clean invalidated mid-scan
        assert!(!scan_cacheable(3, 3, true)); // cancelled
    }
    #[test]
    fn defaults_safe() {
        // Recycle Bin and Windows.old must default OFF.
        assert!(!quick_cats()[0].default_on);
        assert!(!deep_cats()[1].default_on && deep_cats()[1].careful);
        assert_eq!(quick_cats().len(), 6);
        assert_eq!(deep_cats().len(), 6);
    }
}
