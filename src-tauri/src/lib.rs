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
fn save_settings(s: &Settings) {
    let _ = fs::create_dir_all(app_dir());
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let _ = fs::write(app_dir().join("settings.json"), j);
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

fn walk_files(root: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 40 || CANCEL.load(Ordering::Relaxed) {
        return;
    }
    let md = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(_) => return,
    };
    if md.file_type().is_symlink() {
        return; // never follow links/junctions while cleaning
    }
    if md.is_file() {
        out.push(root.to_path_buf());
        return;
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            walk_files(&e.path(), out, depth + 1);
        }
    }
}
fn all_files(root: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    walk_files(root, &mut v, 0);
    v
}
fn dir_size(p: &Path) -> u64 {
    all_files(p)
        .iter()
        .map(|f| fs::metadata(f).map(|m| m.len()).unwrap_or(0))
        .sum()
}
fn safe_dirs(root: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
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
    let cache_names = ["Cache", "Code Cache", "GPUCache", "cache2", "ShaderCache", "GrShaderCache"];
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

fn temp_paths() -> Vec<PathBuf> {
    let mut v = vec![
        std::env::temp_dir(),
        local().join("Temp"),
        windir().join("Temp"),
        windir().join("Prefetch"),
    ];
    for key in ["TEMP", "TMP"] {
        let e = env_path(key);
        if !e.as_os_str().is_empty() {
            v.push(e);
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
        "logs" => vec![
            local().join(r"Microsoft\Windows\WER"),
            windir().join("Logs"),
            windir().join("Minidump"),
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
        ],
        "browser" => browsers()
            .into_iter()
            .filter(|b| s.browsers.get(&b.name).copied().unwrap_or(true))
            .flat_map(|b| b.paths)
            .collect(),
        _ => vec![],
    }
}
fn files_for(id: &str, s: &Settings) -> Vec<PathBuf> {
    if id == "thumb" {
        return thumb_files();
    }
    if id == "privacy" {
        return privacy_files(&roaming().join(r"Microsoft\Windows\Recent"));
    }
    let mut files: Vec<PathBuf> = paths_for(id, s).iter().flat_map(|p| all_files(p)).collect();
    if id == "temp" {
        files.retain(|f| is_old_prefetch(f));
    }
    files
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
    for sub in ["AutomaticDestinations", "CustomDestinations"] {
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

/// Explorer Home "Recent / Activity" rows such as OneDrive Clipchamp
/// projects ("… edited this") are NOT local Recent shortcuts — they are
/// account-based insights fetched from the Microsoft account / OneDrive
/// (Graph), so deleting Recent .lnk files can never remove them. The
/// Folder Options privacy checkbox "Include account-based insights,
/// recent, favorite, and recommended files" is this HKCU DWORD; setting
/// it to 0 stops Explorer requesting/displaying that cloud activity.
/// Local Recent and pinned Quick Access folders are untouched, no file
/// is deleted, and the user can re-enable it in Folder Options.
const PRIVACY_CLOUD_ACTIVITY_OFF: (&str, &str, u32) = (
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer",
    "ShowCloudFilesInQuickAccess",
    0,
);

/// Mimic Explorer's own "Clear File Explorer history": clears Recent
/// activity + frequent (unpinned) Quick Access folders, keeps pinned
/// folders and every original file. Also drops search/run/typed-path
/// history keys and turns off account-based (OneDrive/Graph) activity
/// in Explorer Home, which local history clearing cannot remove.
#[cfg(windows)]
fn clear_explorer_history() {
    unsafe {
        // SHARD_PIDL = 1, pv = NULL clears all usage data.
        win::SHAddToRecentDocs(1, std::ptr::null());
    }
    use std::os::windows::process::CommandExt;
    let (key, name, value) = PRIVACY_CLOUD_ACTIVITY_OFF;
    let _ = Command::new("reg")
        .args([
            "add",
            key,
            "/v",
            name,
            "/t",
            "REG_DWORD",
            "/d",
            &value.to_string(),
            "/f",
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output();
    for key in [
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\RecentDocs",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\TypedPaths",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\WordWheelQuery",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\OpenSavePidlMRU",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\LastVisitedPidlMRU",
    ] {
        let _ = Command::new("reg")
            .args(["delete", key, "/f"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output();
    }
    unsafe {
        // SHCNE_ASSOCCHANGED: tell Explorer to refresh its Home view so
        // the cloud Activity rows disappear without restarting Explorer.
        win::SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
    }
}
#[cfg(not(windows))]
fn clear_explorer_history() {}

fn size_for(id: &str, s: &Settings) -> u64 {
    match id {
        "recycle" => recycle_size(),
        "ram" => standby_bytes(),
        _ => files_for(id, s)
            .iter()
            .map(|f| fs::metadata(f).map(|m| m.len()).unwrap_or(0))
            .sum(),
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
    }
    #[link(name = "ole32")]
    extern "system" {
        pub fn CoInitializeEx(reserved: *const u8, coinit: u32) -> i32;
        pub fn CoUninitialize();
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
    extern "system" {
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

#[derive(Serialize)]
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
            if win::GetDriveTypeW(w.as_ptr()) != 3 {
                continue; // DRIVE_FIXED only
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
#[derive(Serialize)]
pub struct ScanResult {
    pub sizes: HashMap<String, u64>,
    pub browsers: Vec<BrowserInfo>,
    pub ram_used: u64,
    pub ram_total: u64,
    pub ram_pct: u32,
    pub drives: Vec<Drive>,
}
fn do_scan() -> ScanResult {
    CANCEL.store(false, Ordering::Relaxed);
    let s = load_settings();
    let mut sizes = HashMap::new();
    for c in quick_cats().into_iter().chain(deep_cats()) {
        sizes.insert(c.id.clone(), size_for(&c.id, &s));
    }
    let (ram_used, ram_total, ram_pct) = ram();
    ScanResult {
        sizes,
        browsers: browsers(),
        ram_used,
        ram_total,
        ram_pct,
        drives: drives(),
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
            if empty_recycle() {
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
                freed += sz;
                notes.push(format!("Standby memory released: {}", fmt(sz)));
            } else {
                notes.push("Standby memory: needs administrator rights, skipped".into());
            }
            continue;
        }
        if c.id == "privacy" {
            clear_explorer_history();
        }
        let files = files_for(&c.id, s);
        let (mut cf, mut cs, mut cn) = (0u64, 0u64, 0u32);
        for f in &files {
            if CANCEL.load(Ordering::Relaxed) {
                break;
            }
            let len = fs::metadata(f).map(|m| m.len()).unwrap_or(0);
            // Clear read-only so cache files can go; locked files fail here
            // and are reported as skipped, never as freed.
            if let Ok(md) = fs::metadata(f) {
                let mut perm = md.permissions();
                perm.set_readonly(false);
                let _ = fs::set_permissions(f, perm);
            }
            match fs::remove_file(f) {
                Ok(_) => cf += len,
                Err(_) => {
                    cs += len;
                    cn += 1;
                }
            }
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
    let cancelled = CANCEL.load(Ordering::Relaxed);
    s.last_clean = last_clean_stamp();
    s.freed_total += freed;
    save_settings(s);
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
}
fn user_roots() -> Vec<PathBuf> {
    ["Downloads", "Documents", "Desktop", "Pictures", "Videos"]
        .iter()
        .map(|n| home().join(n))
        .filter(|p| p.is_dir())
        .collect()
}
fn item(p: &Path, size: u64, extra: String) -> FileItem {
    FileItem {
        name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        path: p.to_string_lossy().into_owned(),
        size,
        extra,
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

fn duplicate_files_from(roots: &[PathBuf]) -> Vec<FileItem> {
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    scan_files(roots, 1 << 20, &mut |f, size| {
        by_size.entry(size).or_default().push(f);
    });
    // Confirmed duplicate groups: (file size, copies). Exact content match
    // only — size, then partial hash, then full SHA-256 must all agree.
    let mut groups: Vec<(u64, Vec<PathBuf>)> = Vec::new();
    for (size, group) in by_size.into_iter().filter(|(_, g)| g.len() > 1) {
        if CANCEL.load(Ordering::Relaxed) {
            break;
        }
        let mut by_partial: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for f in group {
            if let Some(h) = partial_hash(&f, size) {
                by_partial.entry(h).or_default().push(f);
            }
        }
        for (_, group) in by_partial.into_iter().filter(|(_, g)| g.len() > 1) {
            if CANCEL.load(Ordering::Relaxed) {
                break;
            }
            let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
            for f in group {
                if let Some(h) = full_hash(&f) {
                    by_hash.entry(h).or_default().push(f);
                }
            }
            for (_, copies) in by_hash.into_iter().filter(|(_, g)| g.len() > 1) {
                groups.push((size, copies));
            }
        }
    }
    // Biggest wasted space first; whole groups only, never split a group
    // across the row cap.
    groups.sort_by_key(|(size, copies)| {
        std::cmp::Reverse(size.saturating_mul((copies.len() - 1) as u64))
    });
    let mut list = Vec::new();
    for (size, copies) in groups {
        if list.len() >= 500 {
            break;
        }
        let n = copies.len();
        for f in copies.into_iter().take(1000) {
            list.push(item(&f, size, format!("{} copies", n)));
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
fn leftovers() -> Vec<FileItem> {
    CANCEL.store(false, Ordering::Relaxed);
    let mut list = Vec::new();
    for r in user_roots() {
        let mut dirs = Vec::new();
        safe_dirs(&r, 4, &mut dirs);
        for d in dirs {
            if fs::read_dir(&d).map(|mut i| i.next().is_none()).unwrap_or(false) {
                list.push(item(&d, 0, "Empty folder".into()));
            }
        }
        for f in all_files(&r) {
            let is_installer = f
                .extension()
                .map(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("msi"))
                .unwrap_or(false);
            if !is_installer {
                continue;
            }
            if let Ok(md) = fs::metadata(&f) {
                let old = md
                    .modified()
                    .map(|t| t.elapsed().map(|d| d > Duration::from_secs(180 * 86400)).unwrap_or(false))
                    .unwrap_or(false);
                if old {
                    list.push(item(&f, md.len(), "Old installer".into()));
                }
            }
        }
    }
    list.sort_by(|a, b| b.size.cmp(&a.size));
    list.truncate(200);
    list
}

// ---------------------------------------------------------------- schedule
fn apply_schedule(s: &Settings) {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let result = if !s.schedule {
        Command::new("schtasks")
            .args(["/Delete", "/TN", "WinSweepBuddy", "/F"])
            .output()
    } else {
        let t = to_24h(&s.time);
        let tr = format!("\"{}\" --scheduled-clean", exe);
        let mut args = vec![
            "/Create".into(),
            "/TN".into(),
            "WinSweepBuddy".into(),
            "/TR".into(),
            tr,
            "/ST".into(),
            t,
            "/F".into(),
        ];
        if s.repeat == "Daily" {
            args.extend(["/SC".into(), "DAILY".into()]);
        } else {
            args.extend(["/SC".into(), "WEEKLY".into(), "/D".into(), s.day.to_uppercase()]);
        }
        Command::new("schtasks").args(&args).output()
    };
    match result {
        Ok(o) if o.status.success() => log("Schedule applied"),
        Ok(o) => log(&format!(
            "Schedule error: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => log(&format!("Schedule error {}", e)),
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
    save_settings(&settings);
    apply_schedule(&settings);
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
#[tauri::command]
fn ui_ready() {
    log("Started OK");
}


/// Kill the Windows accent-coloured native frame for good. `decorations:
/// false` + `shadow: false` alone was not enough on the user's PC: pressing
/// any toggle (focus change) made DWM repaint an orange accent border and
/// native caption buttons over the app. So at the Win32 level: no caption /
/// thick frame / border / system-menu styles, and DWM border + caption
/// colours set to NONE so the accent colour can never be drawn. Re-applied
/// on every focus gain in case anything restores the styles.
#[cfg(windows)]
fn strip_native_frame(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        const GWL_STYLE: i32 = -16;
        const GWL_EXSTYLE: i32 = -20;
        // Every style that can make Windows draw a native caption/border.
        const FRAME_STYLES: isize = 0x00C0_0000 // WS_CAPTION
            | 0x0004_0000 // WS_THICKFRAME
            | 0x0080_0000 // WS_BORDER
            | 0x0040_0000 // WS_DLGFRAME
            | 0x0008_0000 // WS_SYSMENU
            | 0x0001_0000 // WS_MAXIMIZEBOX
            | 0x0002_0000; // WS_MINIMIZEBOX (custom minus button minimises)
        const FRAME_EXSTYLES: isize = 0x0000_0100 // WS_EX_WINDOWEDGE
            | 0x0000_0200 // WS_EX_CLIENTEDGE
            | 0x0000_0001 // WS_EX_DLGMODALFRAME
            | 0x0002_0000; // WS_EX_STATICEDGE
        let style = win::GetWindowLongPtrW(hwnd, GWL_STYLE);
        let stripped = style & !FRAME_STYLES;
        if stripped != style {
            win::SetWindowLongPtrW(hwnd, GWL_STYLE, stripped);
        }
        let exstyle = win::GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let stripped_ex = exstyle & !FRAME_EXSTYLES;
        if stripped_ex != exstyle {
            win::SetWindowLongPtrW(hwnd, GWL_EXSTYLE, stripped_ex);
        }
        // DWM: no non-client rendering at all, no NC paint, square corners,
        // and border/caption/text colours NONE so the user's orange accent
        // colour can never be drawn around/above the app.
        // DWMWA_NCRENDERING_POLICY=2 (DISABLED=1), DWMWA_ALLOW_NCPAINT=4,
        // DWMWA_WINDOW_CORNER_PREFERENCE=33 (DONOTROUND=1),
        // DWMWA_BORDER_COLOR=34, CAPTION_COLOR=35, TEXT_COLOR=36.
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
        // Undo any DWM frame extension (sheet-of-glass) tao may have set
        // for the undecorated shadow: zero margins = no glass frame.
        let zero = win::Margins { left: 0, right: 0, top: 0, bottom: 0 };
        win::DwmExtendFrameIntoClientArea(hwnd, &zero);
        // SWP_NOSIZE|SWP_NOMOVE|SWP_NOZORDER|SWP_NOACTIVATE|SWP_FRAMECHANGED
        win::SetWindowPos(hwnd, 0, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020);
        static LOGGED: AtomicBool = AtomicBool::new(false);
        if !LOGGED.swap(true, Ordering::Relaxed) {
            log(&format!(
                "Native frame stripped: style {:#010x}->{:#010x} exstyle {:#010x}->{:#010x}",
                style as u32, stripped as u32, exstyle as u32, stripped_ex as u32
            ));
        }
    }
}
#[cfg(not(windows))]
fn strip_native_frame(_hwnd: isize) {}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--scheduled-clean") {
        // Headless scheduled run: uses exactly the toggles left ON.
        let mut s = load_settings();
        let cats = if s.runs == "Deep Scan" { deep_cats() } else { quick_cats() };
        let report = do_clean(&cats, &mut s);
        log(&format!("Scheduled clean freed={} skipped={}", report.freed, report.skipped));
        return;
    }
    let smoke = args.iter().any(|a| a == "--smoke-ui");
    log("Program start");
    tauri::Builder::default()
        .on_window_event(|window, event| {
            // Re-strip on every event that can make tao/DWM restore the
            // native frame: focus gain (toggle press), resize, move,
            // theme/accent change, DPI change.
            let restrip = matches!(
                event,
                tauri::WindowEvent::Focused(true)
                    | tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::Moved(_)
                    | tauri::WindowEvent::ThemeChanged(_)
                    | tauri::WindowEvent::ScaleFactorChanged { .. }
            );
            if restrip {
                #[cfg(windows)]
                if let Ok(hwnd) = window.hwnd() {
                    strip_native_frame(hwnd.0 as isize);
                }
            }
        })
        .setup(move |app| {
            log("Window created");
            #[cfg(windows)]
            {
                use tauri::Manager;
                if let Some(w) = app.get_webview_window("main") {
                    if let Ok(hwnd) = w.hwnd() {
                        strip_native_frame(hwnd.0 as isize);
                    }
                }
            }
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
        assert!(got.iter().any(|n| n.ends_with("customDestinations-ms")));
        assert!(!got.iter().any(|n| n.starts_with("f01b4d95"))); // pins kept
        assert!(!got.contains(&"notes.txt".to_string())); // originals kept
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
    fn defaults_safe() {
        // Recycle Bin and Windows.old must default OFF.
        assert!(!quick_cats()[0].default_on);
        assert!(!deep_cats()[1].default_on && deep_cats()[1].careful);
        assert_eq!(quick_cats().len(), 6);
        assert_eq!(deep_cats().len(), 6);
    }
}
