import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";

// ------------------------------------------------------------------ types
type Page = "dashboard" | "quick" | "deep" | "large" | "duplicate" | "settings";
interface Cat {
  id: string; en: string; bn: string; desc_en: string; desc_bn: string;
  default_on: boolean; careful: boolean;
}
interface BrowserInfo { name: string; size: number }
interface Drive { name: string; total: number; free: number; used_pct: number; healthy: boolean }
interface ScanResult {
  sizes: Record<string, number>; browsers: BrowserInfo[];
  ram_used: number; ram_total: number; ram_pct: number; drives: Drive[];
}
interface CleanReport { freed: number; skipped: number; skipped_files: number; notes: string[]; cancelled: boolean }
interface FileItem { name: string; path: string; size: number; extra: string }
interface Settings {
  toggles: Record<string, boolean>; browsers: Record<string, boolean>;
  reminder: boolean; schedule: boolean; repeat: string; day: string;
  time: string; runs: string; lang: string; sound: boolean;
  last_clean: string; freed_total: number;
}
const DEFAULT_SETTINGS: Settings = {
  toggles: {}, browsers: {}, reminder: true, schedule: false, repeat: "Weekly",
  day: "Sun", time: "10:00 AM", runs: "Quick Clean", lang: "EN", sound: true,
  last_clean: "Never", freed_total: 0,
};

// ------------------------------------------------------------------ i18n
const T = {
  EN: {
    dashboard: "Dashboard", quick: "Quick Clean", deep: "Deep Scan",
    large: "Large Files", duplicate: "Duplicate Files", settings: "Settings",
    lastClean: "Last clean", freedSoFar: "Freed so far", never: "Never",
    pcHealth: "PC Health", junk: "Junk", deepJunk: "Deep junk", privacy: "Privacy",
    ram: "RAM", junkFound: "Junk Found", scanNow: "SCAN NOW", scanning: "SCANNING",
    done: "DONE", scanAgain: "SCAN AGAIN", reviewClean: "Review & Clean",
    reviewSub: "Check items before cleaning", healthy: "Healthy", warning: "Warning",
    used: "used", freeOf: "free of", selected: "Selected", cleanNow: "Clean Now",
    cleaning: "Cleaning…", cancel: "Cancel", careful: "Careful", safe: "Safe",
    largeTitle: "Large Files", largeSub: "Manual review only — nothing is auto-deleted. Click a row to open its location.",
    dupTitle: "Duplicate Files", dupSub: "Manual review only — you decide what to remove. Click a row to open its location.",
    scanFiles: "Scan", scanningFiles: "Scanning…", noFiles: "Nothing found. Run a scan.",
    leftovers: "Empty Folders & Old Installers",
    leftoversSub: "Manual review only — click to open location.",
    reminder: "Auto sweep reminder", reminderSub: "Notify when junk passes 2 GB",
    schedule: "Clean on schedule", scheduleSub: "Runs the toggles you left ON",
    daily: "Daily", weekly: "Weekly", runs: "Runs", time: "Time",
    log: "Activity log", openLog: "Open Log File", about: "About",
    crafted: "Crafted by Muhammad Nabin",
    licence: "Free to use · © 2026 Muhammad Nabin · All rights reserved",
    freed: "Freed", skipped: "Skipped", locked: "locked",
    junkOver: "Junk over 2 GB found", cleanDone: "Clean complete",
    cancelled: "Cancelled", confirmWinOld: "Delete the previous Windows installation (Windows.old)? You will no longer be able to go back to it.",
    confirm: "Delete", keep: "Keep", good: "GOOD", fair: "FAIR", low: "LOW",
    copies: "copies", emptyFolder: "Empty folder", oldInstaller: "Old installer",
  },
  BN: {
    dashboard: "ড্যাশবোর্ড", quick: "কুইক ক্লিন", deep: "ডিপ স্ক্যান",
    large: "বড় ফাইল", duplicate: "ডুপ্লিকেট ফাইল", settings: "সেটিংস",
    lastClean: "শেষ ক্লিন", freedSoFar: "মোট ফ্রি হয়েছে", never: "কখনো না",
    pcHealth: "PC হেলথ", junk: "জাঙ্ক", deepJunk: "ডিপ জাঙ্ক", privacy: "প্রাইভেসি",
    ram: "RAM", junkFound: "জাঙ্ক পাওয়া গেছে", scanNow: "স্ক্যান করুন", scanning: "স্ক্যান হচ্ছে",
    done: "হয়ে গেছে", scanAgain: "আবার স্ক্যান", reviewClean: "দেখে ক্লিন করুন",
    reviewSub: "ক্লিনের আগে আইটেম দেখুন", healthy: "Healthy", warning: "Warning",
    used: "ব্যবহৃত", freeOf: "ফ্রি / মোট", selected: "নির্বাচিত", cleanNow: "এখন ক্লিন করুন",
    cleaning: "ক্লিন হচ্ছে…", cancel: "বাতিল", careful: "সাবধান", safe: "নিরাপদ",
    largeTitle: "বড় ফাইল", largeSub: "শুধু নিজে দেখুন — কিছুই অটো ডিলিট হবে না। লোকেশন খুলতে রোতে ক্লিক করুন।",
    dupTitle: "ডুপ্লিকেট ফাইল", dupSub: "শুধু নিজে দেখুন — কী সরাবেন আপনিই ঠিক করুন। লোকেশন খুলতে রোতে ক্লিক করুন।",
    scanFiles: "স্ক্যান", scanningFiles: "স্ক্যান হচ্ছে…", noFiles: "কিছু পাওয়া যায়নি। স্ক্যান করুন।",
    leftovers: "খালি ফোল্ডার ও পুরনো ইনস্টলার",
    leftoversSub: "শুধু নিজে দেখুন — লোকেশন খুলতে ক্লিক করুন।",
    reminder: "অটো সুইপ রিমাইন্ডার", reminderSub: "জাঙ্ক 2 GB ছাড়ালে জানান",
    schedule: "শিডিউলে ক্লিন", scheduleSub: "যে টগল ON রেখেছেন সেগুলোই চলবে",
    daily: "প্রতিদিন", weekly: "সাপ্তাহিক", runs: "চলবে", time: "সময়",
    log: "অ্যাক্টিভিটি লগ", openLog: "লগ ফাইল খুলুন", about: "সম্পর্কে",
    crafted: "Crafted by Muhammad Nabin",
    licence: "Free to use · © 2026 Muhammad Nabin · All rights reserved",
    freed: "ফ্রি হয়েছে", skipped: "বাদ গেছে", locked: "লকড",
    junkOver: "2 GB-এর বেশি জাঙ্ক পাওয়া গেছে", cleanDone: "ক্লিন শেষ",
    cancelled: "বাতিল হয়েছে", confirmWinOld: "আগের Windows ইনস্টলেশন (Windows.old) ডিলিট করবেন? আর ফিরে যাওয়া যাবে না।",
    confirm: "ডিলিট", keep: "রাখুন", good: "ভালো", fair: "মোটামুটি", low: "কম",
    copies: "কপি", emptyFolder: "খালি ফোল্ডার", oldInstaller: "পুরনো ইনস্টলার",
  },
} as const;
type Lang = keyof typeof T;

export function fmt(b: number): string {
  const GB = 1 << 30, MB = 1 << 20, KB = 1 << 10;
  if (b >= GB) return `${(b / GB).toFixed(2)} GB`;
  if (b >= MB) return `${Math.round(b / MB)} MB`;
  if (b >= KB) return `${Math.round(b / KB)} KB`;
  return `${b} B`;
}

// ------------------------------------------------------------------ sound
let audioCtx: AudioContext | null = null;
function beep(freq: number, dur = 0.07, type: OscillatorType = "sine", gain = 0.5) {
  try {
    audioCtx = audioCtx ?? new AudioContext();
    const o = audioCtx.createOscillator();
    const g = audioCtx.createGain();
    o.type = type; o.frequency.value = freq;
    g.gain.setValueAtTime(gain, audioCtx.currentTime);
    g.gain.exponentialRampToValueAtTime(0.001, audioCtx.currentTime + dur);
    o.connect(g).connect(audioCtx.destination);
    o.start(); o.stop(audioCtx.currentTime + dur);
  } catch { /* sound is best-effort */ }
}

// ------------------------------------------------------------------ widgets
function Toggle({ on, onChange }: { on: boolean; onChange: (v: boolean) => void }) {
  return (
    <button className={`toggle ${on ? "on" : ""}`} onClick={() => onChange(!on)} aria-pressed={on}>
      <span className="knob" />
    </button>
  );
}
function DottedMinus() {
  return (
    <svg width="26" height="26" viewBox="0 0 26 26">
      {[3, 7, 11, 15, 19].map((x) => (
        <circle key={x} cx={x + 1} cy="13" r="1.9" fill="#2dffA8" />
      ))}
    </svg>
  );
}
function DottedCross() {
  const pts: [number, number][] = [];
  for (let i = 0; i < 5; i++) { pts.push([4 + i * 4.5, 4 + i * 4.5]); pts.push([22 - i * 4.5, 4 + i * 4.5]); }
  return (
    <svg width="26" height="26" viewBox="0 0 26 26">
      {pts.map(([x, y], i) => <circle key={i} cx={x} cy={y} r="1.9" fill="#22d3ee" />)}
    </svg>
  );
}

// ------------------------------------------------------------------ app
export default function App() {
  const [page, setPage] = useState<Page>("dashboard");
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [quick, setQuick] = useState<Cat[]>([]);
  const [deep, setDeep] = useState<Cat[]>([]);
  const [scan, setScan] = useState<ScanResult | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanPct, setScanPct] = useState(0);
  const [scanned, setScanned] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [report, setReport] = useState<CleanReport | null>(null);
  const [large, setLarge] = useState<FileItem[]>([]);
  const [dup, setDup] = useState<FileItem[]>([]);
  const [leftovers, setLeftovers] = useState<FileItem[]>([]);
  const [fileScanning, setFileScanning] = useState("");
  const [confirmWinOld, setConfirmWinOld] = useState(false);
  const [clockOpen, setClockOpen] = useState(false);
  const [logPath, setLogPath] = useState("");
  const toastQueue = useRef<string[]>([]);
  const toastBusy = useRef(false);
  const reminded = useRef(false);

  const lang: Lang = settings.lang === "BN" ? "BN" : "EN";
  const t = T[lang];
  const sound = useCallback((kind: string) => {
    if (!settings.sound) return;
    if (kind === "click") beep(880, 0.05);
    else if (kind === "toggle") beep(660, 0.06, "triangle");
    else if (kind === "scan") { beep(520, 0.12, "sine", 0.4); setTimeout(() => beep(780, 0.12, "sine", 0.4), 110); }
    else if (kind === "success") { beep(784, 0.1); setTimeout(() => beep(1046, 0.14), 100); }
    else if (kind === "warn") beep(220, 0.16, "square", 0.25);
  }, [settings.sound]);

  const showToast = useCallback((msg: string) => {
    toastQueue.current.push(msg);
    if (toastBusy.current) return;
    toastBusy.current = true;
    const next = () => {
      const m = toastQueue.current.shift();
      if (!m) { toastBusy.current = false; setToast(null); return; }
      setToast(m);
      setTimeout(next, 3500);
    };
    next();
  }, []);

  const persist = useCallback((s: Settings) => {
    setSettings(s);
    invoke("set_settings", { settings: s }).catch(() => {});
  }, []);

  const runScan = useCallback(async (announce = false) => {
    setScanning(true); setScanPct(0);
    const timer = setInterval(() => setScanPct((p) => Math.min(92, p + 4)), 90);
    try {
      const r = await invoke<ScanResult>("scan");
      setScan(r); setScanned(true); setScanPct(100);
      const junk = quick.reduce((a, c) => a + (r.sizes[c.id] ?? 0), 0);
      if (announce && settings.reminder && !reminded.current && junk > 2 * (1 << 30)) {
        reminded.current = true;
        showToast(t.junkOver);
      }
    } catch { /* keep previous numbers */ }
    clearInterval(timer);
    setTimeout(() => { setScanning(false); setScanPct(0); }, 450);
  }, [quick, settings.reminder, showToast, t.junkOver]);

  useEffect(() => {
    (async () => {
      try {
        const [s, cats, lp] = await Promise.all([
          invoke<Settings>("get_settings"),
          invoke<{ quick: Cat[]; deep: Cat[] }>("categories"),
          invoke<string>("log_path"),
        ]);
        setSettings({ ...DEFAULT_SETTINGS, ...s });
        setQuick(cats.quick); setDeep(cats.deep); setLogPath(lp);
        await invoke("ui_ready");
      } catch { /* browser preview */ }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => { if (quick.length && !scanned) runScan(true); }, [quick, scanned, runScan]);

  // Window width adapts to page/drive count; height fixed, never scrolls
  // on fit pages. Tauri handles drag natively via data-tauri-drag-region.
  useEffect(() => {
    const drives = scan?.drives.length ?? 3;
    let w = 1180;
    if (page === "dashboard") w = Math.max(1080, Math.min(1500, 760 + drives * 190));
    if (page === "quick" || page === "deep") w = 1240;
    if (page === "large" || page === "duplicate") w = 1180;
    if (page === "settings") w = 1120;
    getCurrentWindow().setSize(new LogicalSize(w, 780)).catch(() => {});
  }, [page, scan?.drives.length]);

  const isOn = (c: Cat) => settings.toggles[c.id] ?? c.default_on;
  const setToggle = (c: Cat, v: boolean) => {
    sound("toggle");
    persist({ ...settings, toggles: { ...settings.toggles, [c.id]: v } });
  };
  const browserOn = (name: string) => settings.browsers[name] ?? true;
  const catSize = (c: Cat) => {
    if (!scan) return 0;
    if (c.id === "browser")
      return scan.browsers.filter((b) => browserOn(b.name)).reduce((a, b) => a + b.size, 0);
    return scan.sizes[c.id] ?? 0;
  };
  const quickJunk = useMemo(() => quick.reduce((a, c) => a + catSize(c), 0), [quick, scan, settings.browsers]); // eslint-disable-line
  const deepJunk = useMemo(() => deep.reduce((a, c) => a + (scan?.sizes[c.id] ?? 0), 0), [deep, scan]);
  const privacySize = scan?.sizes["privacy"] ?? 0;
  const health = useMemo(() => {
    if (!scan) return 100;
    const junkPenalty = Math.min(45, (quickJunk / (1 << 30)) * 6);
    const deepPenalty = Math.min(25, (deepJunk / (1 << 30)) * 3);
    const ramPenalty = Math.max(0, (scan.ram_pct - 70) * 0.4);
    return Math.max(5, Math.round(100 - junkPenalty - deepPenalty - ramPenalty));
  }, [scan, quickJunk, deepJunk]);

  const doClean = async (which: "quick" | "deep") => {
    const cats = which === "quick" ? quick : deep;
    if (which === "deep" && cats.some((c) => c.id === "winold" && isOn(c)) && !confirmWinOld) {
      setConfirmWinOld(true); sound("warn"); return;
    }
    setConfirmWinOld(false);
    setCleaning(true); sound("scan");
    try {
      const r = await invoke<CleanReport>("clean", { which });
      setReport(r);
      const s = await invoke<Settings>("get_settings");
      setSettings({ ...DEFAULT_SETTINGS, ...s });
      showToast(r.cancelled ? t.cancelled : `${t.cleanDone} · ${t.freed} ${fmt(r.freed)}`);
      sound("success");
      await runScan();
    } catch { showToast(t.cancelled); }
    setCleaning(false);
  };

  const fileScan = async (kind: "large" | "duplicate" | "leftovers") => {
    setFileScanning(kind); sound("scan");
    try {
      if (kind === "large") setLarge(await invoke<FileItem[]>("large"));
      else if (kind === "duplicate") setDup(await invoke<FileItem[]>("duplicates"));
      else setLeftovers(await invoke<FileItem[]>("leftovers_cmd"));
    } catch { /* empty */ }
    setFileScanning("");
  };

  const nav: [Page, string][] = [
    ["dashboard", t.dashboard], ["quick", t.quick], ["deep", t.deep],
    ["large", t.large], ["duplicate", t.duplicate], ["settings", t.settings],
  ];

  const catCard = (c: Cat) => (
    <div className="card" key={c.id}>
      <div className="card-head">
        <span className="card-title">{lang === "BN" ? c.bn : c.en}</span>
        {c.careful
          ? <span className="pill careful">{t.careful}</span>
          : <span className="pill safe">{t.safe}</span>}
        <Toggle on={isOn(c)} onChange={(v) => setToggle(c, v)} />
      </div>
      <div className="card-desc">{lang === "BN" ? c.desc_bn : c.desc_en}</div>
      {c.id === "browser" && scan && (
        <div className="browser-pills">
          {scan.browsers.map((b) => (
            <button key={b.name} className={`bpill ${browserOn(b.name) ? "on" : ""}`}
              onClick={() => {
                sound("toggle");
                persist({ ...settings, browsers: { ...settings.browsers, [b.name]: !browserOn(b.name) } });
              }}>
              {b.name} {fmt(b.size)}
            </button>
          ))}
        </div>
      )}
      <div className="card-size">{fmt(catSize(c))}</div>
    </div>
  );

  const cleanPage = (which: "quick" | "deep", cats: Cat[]) => {
    const selected = cats.filter(isOn).reduce((a, c) => a + catSize(c), 0);
    return (
      <div className="page fit">
        <h1>{which === "quick" ? t.quick : t.deep}</h1>
        <div className="card-grid">{cats.map(catCard)}</div>
        <div className="summary-bar">
          <span className="selected">{t.selected}: {fmt(selected)}</span>
          {cleaning ? (
            <button className="btn danger" onClick={() => invoke("cancel")}>{t.cancel}</button>
          ) : (
            <button className="btn primary" onClick={() => doClean(which)}>{t.cleanNow}</button>
          )}
        </div>
        {report && (
          <div className="report">
            {t.freed} {fmt(report.freed)}
            {report.skipped_files > 0 && ` · ${t.skipped} ${fmt(report.skipped)} (${report.skipped_files} ${t.locked})`}
          </div>
        )}
      </div>
    );
  };

  const fileRows = (items: FileItem[]) => (
    <div className="file-list">
      {items.length === 0 && <div className="empty">{t.noFiles}</div>}
      {items.map((f, i) => (
        <button className="file-row" key={i} onClick={() => { sound("click"); invoke("open_path", { path: f.path }); }}>
          <span className="ext-badge">{f.extra === "Empty folder" ? "DIR" : f.extra === "Old installer" ? "SETUP" : (f.name.split(".").pop() ?? "").toUpperCase().slice(0, 5)}</span>
          <span className="file-main">
            <span className="file-name">{f.name}</span>
            <span className="file-path">{f.path}</span>
          </span>
          <span className="file-extra">
            {f.extra === "Empty folder" ? t.emptyFolder : f.extra === "Old installer" ? t.oldInstaller : f.extra.replace("copies", t.copies)}
          </span>
          <span className="file-size">{f.size ? fmt(f.size) : "—"}</span>
        </button>
      ))}
    </div>
  );

  return (
    <div className="app">
      <header className="topbar" data-tauri-drag-region>
        <div className="brand" data-tauri-drag-region>
          <span className="brand-name">Win Sweep Buddy</span>
          <span className="version-chip">Mark 1.0.0</span>
        </div>
        <div className="window-btns">
          <button className="win-btn" aria-label="Minimize"
            onClick={() => getCurrentWindow().minimize()}><DottedMinus /></button>
          <button className="win-btn" aria-label="Close"
            onClick={() => getCurrentWindow().close()}><DottedCross /></button>
        </div>
      </header>

      <div className="body">
        <aside className="sidebar">
          <img className="logo" src="/assets/logo.png" alt="" draggable={false} />
          <nav>
            {nav.map(([p, label]) => (
              <button key={p} className={`nav-btn ${page === p ? "active" : ""}`}
                onClick={() => { sound("click"); setPage(p); setReport(null); }}>
                {label}
              </button>
            ))}
          </nav>
          <div className="sidebar-foot">
            <div>{t.lastClean}: {settings.last_clean === "Never" ? t.never : settings.last_clean}</div>
            <div>{t.freedSoFar}: {fmt(settings.freed_total)}</div>
            <div className="crafted">◆ {t.crafted}</div>
          </div>
        </aside>

        <main className="main">
          {page === "dashboard" && (
            <div className="page fit dashboard">
              <div className="dash-top">
                <section className="health-card">
                  <div className="health-head">
                    <h2>{t.pcHealth}</h2>
                    <span className={`pill ${health >= 75 ? "safe" : health >= 50 ? "careful" : "bad"}`}>
                      {health >= 75 ? t.good : health >= 50 ? t.fair : t.low}
                    </span>
                  </div>
                  <div className="health-score">{health}<span>%</span></div>
                  <div className="health-grid">
                    <div className="tile"><span>{t.junk}</span><strong>{fmt(quickJunk)}</strong></div>
                    <div className="tile"><span>{t.deepJunk}</span><strong>{fmt(deepJunk)}</strong></div>
                    <div className="tile"><span>{t.privacy}</span><strong>{fmt(privacySize)}</strong></div>
                    <div className="tile">
                      <span>{t.ram}</span>
                      <strong>{scan ? `${(scan.ram_used / (1 << 30)).toFixed(1)}/${(scan.ram_total / (1 << 30)).toFixed(0)} GB · ${scan.ram_pct}%` : "—"}</strong>
                    </div>
                  </div>
                </section>

                <section className="junk-card">
                  <div className="junk-text">
                    <h2>{t.junkFound}</h2>
                    <div className="junk-size">{fmt(quickJunk)}</div>
                    <button className="review-btn" onClick={() => { sound("click"); setPage("quick"); }}>
                      <span className="review-icon">✦</span>
                      <span className="review-main">
                        <strong>{t.reviewClean}</strong>
                        <small>{t.reviewSub}</small>
                      </span>
                      <span className="chev">›</span>
                    </button>
                  </div>
                  <button className={`orb ${scanning ? "scanning" : ""}`}
                    onClick={() => { sound("scan"); runScan(); }}>
                    <span className="orb-ring outer" />
                    <span className="orb-ring inner" />
                    <span className="orb-sweep" />
                    <span className="orb-dot" />
                    <span className="orb-label">
                      {scanning ? `${t.scanning} ${scanPct}%` : scanned ? t.scanAgain : t.scanNow}
                    </span>
                  </button>
                </section>
              </div>

              <div className="drives">
                {(scan?.drives ?? []).map((d) => (
                  <div className="drive" key={d.name}>
                    <div className="drive-head">
                      <span>{d.name}</span>
                      <span className={`pill ${d.healthy ? "safe" : "bad"}`}>
                        {d.healthy ? t.healthy : t.warning}
                      </span>
                      <strong>{d.used_pct}% {t.used}</strong>
                    </div>
                    <div className="bar"><span style={{ width: `${d.used_pct}%` }} className={d.healthy ? "" : "warn"} /></div>
                    <div className="drive-sub">{fmt(d.free)} {t.freeOf} {fmt(d.total)}</div>
                  </div>
                ))}
              </div>
              {scan && (
                <div className="drive-summary">
                  {scan.drives.filter((d) => d.healthy).length} {t.healthy} · {scan.drives.filter((d) => !d.healthy).length} {t.warning}
                </div>
              )}
            </div>
          )}

          {page === "quick" && cleanPage("quick", quick)}
          {page === "deep" && cleanPage("deep", deep)}

          {page === "large" && (
            <div className="page scroll">
              <div className="page-head">
                <div><h1>{t.largeTitle}</h1><p>{t.largeSub}</p></div>
                <button className="btn primary" disabled={fileScanning === "large"}
                  onClick={() => fileScan("large")}>
                  {fileScanning === "large" ? t.scanningFiles : t.scanFiles}
                </button>
              </div>
              {fileRows(large)}
              <div className="page-head sub">
                <div><h2>{t.leftovers}</h2><p>{t.leftoversSub}</p></div>
                <button className="btn" disabled={fileScanning === "leftovers"}
                  onClick={() => fileScan("leftovers")}>
                  {fileScanning === "leftovers" ? t.scanningFiles : t.scanFiles}
                </button>
              </div>
              {fileRows(leftovers)}
            </div>
          )}

          {page === "duplicate" && (
            <div className="page scroll">
              <div className="page-head">
                <div><h1>{t.dupTitle}</h1><p>{t.dupSub}</p></div>
                <button className="btn primary" disabled={fileScanning === "duplicate"}
                  onClick={() => fileScan("duplicate")}>
                  {fileScanning === "duplicate" ? t.scanningFiles : t.scanFiles}
                </button>
              </div>
              {fileRows(dup)}
            </div>
          )}

          {page === "settings" && (
            <div className="page fit settings">
              <div className="settings-head">
                <h1>{t.settings}</h1>
                <div className="settings-tools">
                  <button className={`speaker ${settings.sound ? "" : "off"}`}
                    aria-label="Sound"
                    onClick={() => persist({ ...settings, sound: !settings.sound })}>
                    {settings.sound ? "🔊" : "🔇"}
                  </button>
                  <div className="lang-toggle">
                    <button className={lang === "EN" ? "active" : ""}
                      onClick={() => persist({ ...settings, lang: "EN" })}>EN</button>
                    <button className={lang === "BN" ? "active" : ""}
                      onClick={() => persist({ ...settings, lang: "BN" })}>বাংলা</button>
                  </div>
                </div>
              </div>

              <div className="settings-grid">
                <div className="card row">
                  <div>
                    <div className="card-title">{t.reminder}</div>
                    <div className="card-desc">{t.reminderSub}</div>
                  </div>
                  <Toggle on={settings.reminder}
                    onChange={(v) => { sound("toggle"); persist({ ...settings, reminder: v }); }} />
                </div>

                <div className="card schedule-card">
                  <div className="card-head">
                    <div>
                      <div className="card-title">{t.schedule}</div>
                      <div className="card-desc">{t.scheduleSub}</div>
                    </div>
                    <Toggle on={settings.schedule}
                      onChange={(v) => { sound("toggle"); persist({ ...settings, schedule: v }); }} />
                  </div>
                  <div className="schedule-line">
                    <div className="seg">
                      <button className={settings.repeat === "Daily" ? "active" : ""}
                        onClick={() => persist({ ...settings, repeat: "Daily" })}>{t.daily}</button>
                      <button className={settings.repeat === "Weekly" ? "active" : ""}
                        onClick={() => persist({ ...settings, repeat: "Weekly" })}>{t.weekly}</button>
                    </div>
                    <div className="days">
                      {["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map((d) => (
                        <button key={d} disabled={settings.repeat === "Daily"}
                          className={settings.day === d ? "active" : ""}
                          onClick={() => persist({ ...settings, day: d })}>{d}</button>
                      ))}
                    </div>
                  </div>
                  <div className="schedule-line">
                    <span className="field-label">{t.runs}:</span>
                    <div className="seg">
                      <button className={settings.runs === "Quick Clean" ? "active" : ""}
                        onClick={() => persist({ ...settings, runs: "Quick Clean" })}>{t.quick}</button>
                      <button className={settings.runs === "Deep Scan" ? "active" : ""}
                        onClick={() => persist({ ...settings, runs: "Deep Scan" })}>{t.deep}</button>
                    </div>
                    <span className="field-label">{t.time}:</span>
                    <button className="time-btn" onClick={() => { sound("click"); setClockOpen(true); }}>
                      {settings.time}
                    </button>
                  </div>
                </div>

                <div className="card row">
                  <div>
                    <div className="card-title">{t.log}</div>
                    <div className="card-desc mono">{logPath}</div>
                  </div>
                  <button className="btn" onClick={() => { sound("click"); invoke("open_log"); }}>
                    {t.openLog}
                  </button>
                </div>

                <div className="card about">
                  <div className="about-line">
                    <span className="brand-name small">Win Sweep Buddy</span>
                    <span className="version-chip">Mark 1.0.0</span>
                    <span className="crafted big">{t.crafted}</span>
                  </div>
                  <div className="licence">{t.licence}</div>
                </div>
              </div>
            </div>
          )}
        </main>
      </div>

      {toast && (
        <div className="toast">
          <img src="/assets/logo.png" alt="" />
          <span>{toast}</span>
        </div>
      )}

      {confirmWinOld && (
        <div className="modal-backdrop">
          <div className="modal">
            <img src="/assets/logo.png" alt="" />
            <p>{t.confirmWinOld}</p>
            <div className="modal-btns">
              <button className="btn" onClick={() => setConfirmWinOld(false)}>{t.keep}</button>
              <button className="btn danger" onClick={() => doClean("deep")}>{t.confirm}</button>
            </div>
          </div>
        </div>
      )}

      {clockOpen && (
        <ClockPicker
          value={settings.time}
          onCancel={() => setClockOpen(false)}
          onOk={(v) => { setClockOpen(false); persist({ ...settings, time: v }); }}
        />
      )}
    </div>
  );
}

// Google-Clock-style analog dial: pick hour, then minute, AM/PM.
function ClockPicker({ value, onCancel, onOk }: {
  value: string; onCancel: () => void; onOk: (v: string) => void;
}) {
  const parse = () => {
    const m = value.match(/(\d+):(\d+)\s*(AM|PM)/i);
    return m ? { h: parseInt(m[1]), min: parseInt(m[2]), ap: m[3].toUpperCase() } : { h: 10, min: 0, ap: "AM" };
  };
  const init = parse();
  const [hour, setHour] = useState(init.h);
  const [minute, setMinute] = useState(init.min);
  const [ap, setAp] = useState(init.ap);
  const [mode, setMode] = useState<"hour" | "minute">("hour");
  const R = 96, C = 110;
  const handAngle = mode === "hour" ? (hour % 12) * 30 : minute * 6;
  const nums = mode === "hour"
    ? Array.from({ length: 12 }, (_, i) => i + 1)
    : Array.from({ length: 12 }, (_, i) => i * 5);
  const pick = (n: number) => {
    if (mode === "hour") { setHour(n); setMode("minute"); }
    else setMinute(n);
  };
  return (
    <div className="modal-backdrop">
      <div className="modal clock">
        <div className="clock-display">
          <button className={mode === "hour" ? "active" : ""} onClick={() => setMode("hour")}>
            {hour}
          </button>
          <span>:</span>
          <button className={mode === "minute" ? "active" : ""} onClick={() => setMode("minute")}>
            {String(minute).padStart(2, "0")}
          </button>
          <div className="ampm">
            <button className={ap === "AM" ? "active" : ""} onClick={() => setAp("AM")}>AM</button>
            <button className={ap === "PM" ? "active" : ""} onClick={() => setAp("PM")}>PM</button>
          </div>
        </div>
        <svg width="220" height="220" viewBox="0 0 220 220" className="dial">
          <circle cx={C} cy={C} r={R + 8} className="dial-bg" />
          <line x1={C} y1={C}
            x2={C + (R - 18) * Math.sin((handAngle * Math.PI) / 180)}
            y2={C - (R - 18) * Math.cos((handAngle * Math.PI) / 180)}
            className="dial-hand" />
          <circle cx={C} cy={C} r="4" className="dial-centre" />
          {nums.map((n, i) => {
            const a = (i * 30 * Math.PI) / 180;
            const x = C + R * Math.sin(a), y = C - R * Math.cos(a);
            const sel = mode === "hour" ? n === hour : n === minute;
            return (
              <g key={n} onClick={() => pick(n)} className="dial-num">
                <circle cx={x} cy={y} r="17" className={sel ? "sel" : ""} />
                <text x={x} y={y + 5} textAnchor="middle">
                  {mode === "minute" ? String(n).padStart(2, "0") : n}
                </text>
              </g>
            );
          })}
        </svg>
        <div className="modal-btns">
          <button className="btn" onClick={onCancel}>Cancel</button>
          <button className="btn primary"
            onClick={() => onOk(`${hour}:${String(minute).padStart(2, "0")} ${ap}`)}>OK</button>
        </div>
      </div>
    </div>
  );
}
