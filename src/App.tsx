// Win Sweep Buddy — Rust bridge for the literal Space-design UI.
// The visible UI is NOT reimplemented here: index.html carries the approved
// Space design ("Win Sweep Buddy UI Design") verbatim — CSS, app-window
// markup and script. This module only wires that exact UI to Rust: real
// scan/drives/RAM/health, category sizes/toggles/browser pills, Quick/Deep
// cleaning with honest Freed/Skipped/Selected report, Large/Duplicate/
// Leftover scans opening Explorer, persisted Settings (reminder,
// Daily/Weekly schedule + analog-clock time, Runs, EN/বাংলা, sound), native
// minimize/close/titlebar-drag. One fixed window size on every page:
// 1240x720 (the Dashboard size) — Settings/Large/Duplicate no longer
// shrink the window; their content stretches to fit the same size.
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

// UI languages: English (EN, default) and Bangla (BN — বাংলা), switchable
// in Settings. Full EN/BN tables live in the Space script in index.html;
// these labels cover bridge-only popup text.
const T = {
  EN: {
    scanning: "Scanning your PC…", scanDone: "Scan complete",
    junkReady: "junk ready", categories: "categories",
    sweeping: "Sweeping junk…", deepSweeping: "Deep sweeping…",
    sweepDone: "Sweep complete!", freed: "Freed",
    lockedSkipped: "locked files skipped", nothingLocked: "nothing was locked",
    nothingSelected: "Nothing selected", toggleFirst: "Toggle something on first.",
    careful: "Careful", winOldWarn: "Windows.old is selected. Click the red Confirm Delete button to delete the previous Windows installation — you will no longer be able to go back to it.",
    largeFound: "Large files found", dupFound: "Duplicates found",
    leftoversFound: "Leftovers found", manualOnly: "Manual review only.",
    files: "files", total: "total", groups: "groups", copies: "copies",
    extraCopies: "in extra copies", emptyFolders: "empty folders",
    oldInstallers: "old installers", scanningLarge: "Scanning for large files…",
    scanningDup: "Scanning for duplicate / clone files…",
    scanningLeft: "Scanning for empty folders & old installers…",
    reminder: "Junk over 2 GB found", reminderSub: "Open Quick Clean to sweep it.",
    cancelled: "Cancelled", opening: "Opening location…",
  },
  BN: {
    scanning: "আপনার PC স্ক্যান হচ্ছে…", scanDone: "স্ক্যান শেষ",
    junkReady: "জাঙ্ক তৈরি", categories: "ক্যাটাগরি",
    sweeping: "জাঙ্ক ঝাড়ু দেওয়া হচ্ছে…", deepSweeping: "গভীর ঝাড়ু দেওয়া হচ্ছে…",
    sweepDone: "ঝাড়ু শেষ!", freed: "খালি হয়েছে",
    lockedSkipped: "লকড ফাইল বাদ গেছে", nothingLocked: "কিছুই লকড ছিল না",
    nothingSelected: "কিছু বাছাই করা হয়নি", toggleFirst: "আগে কিছু চালু করুন।",
    careful: "সাবধান", winOldWarn: "Windows.old বাছাই করা আছে। আগের Windows ডিলিট করতে আবার Deep Clean চাপুন — আর ফিরে যাওয়া যাবে না।",
    largeFound: "বড় ফাইল পাওয়া গেছে", dupFound: "ডুপ্লিকেট পাওয়া গেছে",
    leftoversFound: "বাকি জিনিস পাওয়া গেছে", manualOnly: "শুধু নিজে দেখুন।",
    files: "ফাইল", total: "মোট", groups: "গ্রুপ", copies: "কপি",
    extraCopies: "অতিরিক্ত কপিতে", emptyFolders: "খালি ফোল্ডার",
    oldInstallers: "পুরনো ইনস্টলার", scanningLarge: "বড় ফাইল খোঁজা হচ্ছে…",
    scanningDup: "ডুপ্লিকেট / ক্লোন ফাইল খোঁজা হচ্ছে…",
    scanningLeft: "খালি ফোল্ডার ও পুরনো ইনস্টলার খোঁজা হচ্ছে…",
    reminder: "2 GB-এর বেশি জাঙ্ক পাওয়া গেছে", reminderSub: "ঝাড়ু দিতে Quick Clean খুলুন।",
    cancelled: "বাতিল হয়েছে", opening: "লোকেশন খোলা হচ্ছে…",
  },
} as const;
type Lang = keyof typeof T;

interface BrowserInfo { name: string; size: number }
interface Drive { name: string; total: number; free: number; used_pct: number; healthy: boolean }
interface ScanResult {
  sizes: Record<string, number>; browsers: BrowserInfo[];
  ram_used: number; ram_total: number; ram_pct: number; drives: Drive[];
}
interface CleanReport { freed: number; skipped: number; skipped_files: number; notes: string[]; cancelled: boolean }
interface FileItem { name: string; path: string; size: number; extra: string; group: string }
interface Settings {
  toggles: Record<string, boolean>; browsers: Record<string, boolean>;
  reminder: boolean; autostart: boolean; schedule: boolean; repeat: string; day: string;
  time: string; runs: string; lang: string; sound: boolean;
  last_clean: string; freed_total: number;
}
const DEFAULT_SETTINGS: Settings = {
  toggles: {}, browsers: {}, reminder: true, autostart: true, schedule: false, repeat: "Weekly",
  day: "Sun", time: "10:00 AM", runs: "Quick Clean", lang: "EN", sound: true,
  last_clean: "Never", freed_total: 0,
};
const QUICK_IDS = ["recycle", "temp", "browser", "thumb", "logs", "privacy"];
const DEEP_IDS = ["wu", "winold", "dumps", "dx", "delivery", "ram"];
// Same window size on every page (Dashboard size); never resized per page.
const WINDOW_WIDTH = 1240;
const WINDOW_HEIGHT = 720;
const GB = 1 << 30;
const DEFAULT_ON: Record<string, boolean> = {
  recycle: false, temp: true, browser: true, thumb: true, logs: true, privacy: true,
  wu: true, winold: false, dumps: true, dx: true, delivery: true, ram: true,
};

let settings: Settings = { ...DEFAULT_SETTINGS };
let scan: ScanResult | null = null;
let lastScanAt: Date | null = null;
let displayedHealth: number | null = null;
let healthAnim = 0;
const bridgeStartedAt = Date.now();
let busy = false;
let scanCancelRequested = false;
let reminded = false;
let winOldArmedUntil = 0;
let winOldArmTimer = 0;

const $ = <E extends Element = HTMLElement>(sel: string, root: ParentNode = document) =>
  root.querySelector<E>(sel);
const $$ = <E extends Element = HTMLElement>(sel: string, root: ParentNode = document) =>
  Array.from(root.querySelectorAll<E>(sel));
const lang = (): Lang => "EN"; // English only (language toggle removed)
const t = () => T[lang()];

export function fmt(b: number): string {
  if (b >= GB) return `${(b / GB).toFixed(2)} GB`;
  if (b >= 1 << 20) return `${Math.round(b / (1 << 20))} MB`;
  if (b >= 1 << 10) return `${Math.round(b / (1 << 10))} KB`;
  return `${b} B`;
}
const fmtHTML = (b: number) => fmt(b).replace(/\b(GB|MB|KB|B)\b/, '<span class="unit">$1</span>');
const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
  .replace(/"/g, "&quot;").replace(/'/g, "&#39;");

let popupTimer = 0;
function popup(title: string, msg: string, opts: { busy?: boolean; warn?: boolean; progress?: number } = {}) {
  const el = $("#statusPopup"); if (!el) return;
  window.clearTimeout(popupTimer);
  const titleEl = $("#popupTitle"), msgEl = $("#popupMsg"), fill = $("#popupFill");
  if (titleEl) titleEl.textContent = title;
  if (msgEl) msgEl.innerHTML = esc(msg).replace(/\b(GB|MB)\b/g, '<span class="unit">$1</span>');
  el.classList.toggle("warn", !!opts.warn);
  el.classList.toggle("busy", !!opts.busy);
  if (opts.busy && fill) fill.style.width = `${opts.progress ?? 0}%`;
  el.classList.add("show");
  if (!opts.busy) popupTimer = window.setTimeout(() => el.classList.remove("show"), 3500);
}
function popupProgress(msg: string, pct: number) {
  const msgEl = $("#popupMsg"), fill = $("#popupFill");
  if (msgEl) msgEl.textContent = msg;
  if (fill) fill.style.width = `${pct}%`;
}

// Coalesce rapid toggle presses into one save (each save used to hit
// disk + schtasks per click). flushPersist() runs before a clean so
// Rust always reads the toggles the user just set.
let persistTimer = 0;
let persistPending = false;
function persist() {
  persistPending = true;
  window.clearTimeout(persistTimer);
  persistTimer = window.setTimeout(() => { void flushPersist(); }, 250);
}
async function flushPersist() {
  window.clearTimeout(persistTimer);
  if (!persistPending) return;
  persistPending = false;
  try { await invoke("set_settings", { settings }); } catch { /* keep UI state */ }
}
const isOn = (id: string) => settings.toggles[id] ?? DEFAULT_ON[id];
const browserOn = (name: string) => settings.browsers[name] ?? true;
function catSize(id: string): number {
  if (!scan) return 0;
  if (id === "browser")
    return scan.browsers.filter((b) => browserOn(b.name)).reduce((a, b) => a + b.size, 0);
  return scan.sizes[id] ?? 0;
}
const selectedTotal = (ids: string[]) =>
  ids.filter(isOn).reduce((a, id) => a + catSize(id), 0);

function paintCats(listId: string, totalId: string, ids: string[]) {
  $$<HTMLElement>(`#${listId} .cat`).forEach((row, i) => {
    const id = ids[i]; if (!id) return;
    const on = isOn(id);
    row.classList.toggle("off", !on);
    const tgl = $<HTMLElement>(".tgl", row);
    tgl?.classList.toggle("on", on);
    tgl?.setAttribute("aria-pressed", on ? "true" : "false");
    const sizeEl = $<HTMLElement>(".size", row);
    if (sizeEl) sizeEl.innerHTML = fmtHTML(catSize(id));
    if (id === "browser" && scan) paintBrowsers(row);
  });
  const totalEl = document.getElementById(totalId);
  if (totalEl) totalEl.innerHTML = fmtHTML(selectedTotal(ids));
}
let lastPillsSig = "";
function paintBrowsers(row: HTMLElement) {
  if (!scan) return;
  const mount = $<HTMLElement>(".browser-pills", row);
  if (!mount) return;
  // Skip rebuilding pills (and their listeners) on unrelated repaints.
  const sig = scan.browsers.map((b) => `${b.name}:${b.size}:${browserOn(b.name)}`).join("|");
  if (sig === lastPillsSig && mount.childElementCount) return;
  lastPillsSig = sig;
  mount.innerHTML = scan.browsers.map((b) => {
    const on = browserOn(b.name);
    const mb = Math.round(b.size / (1 << 20));
    return `<button type="button" class="browser-pill${on ? " on" : ""}" data-browser="${esc(b.name)}" aria-pressed="${on}" aria-label="Clean ${esc(b.name)} cache, ${mb} MB"><span>${esc(b.name)}</span><span class="bp-size">${mb} <span class="unit">MB</span></span></button>`;
  }).join("");
  $$<HTMLElement>(".browser-pill", mount).forEach((pill) => {
    pill.addEventListener("click", () => {
      const name = pill.dataset.browser ?? "";
      settings.browsers[name] = !browserOn(name);
      settings.toggles.browser = !!scan?.browsers.some((b) => browserOn(b.name));
      persist();
      window.setTimeout(paintAll, 0);
    });
  });
}
function paintDashboard() {
  if (!scan) return;
  const quickJunk = QUICK_IDS.reduce((a, id) => a + catSize(id), 0);
  const deepJunk = DEEP_IDS.reduce((a, id) => a + (scan?.sizes[id] ?? 0), 0);
  // Standby RAM is not junk and must not drag the health score down.
  const healthDeep = Math.max(0, deepJunk - (scan.sizes.ram ?? 0));
  const health = Math.max(5, Math.min(100, Math.round(
    100 - Math.min(45, (quickJunk / GB) * 6) - Math.min(25, (healthDeep / GB) * 3)
    - Math.max(0, (scan.ram_pct - 70) * 0.4))));
  // Animate number, arc and glow together from the currently displayed
  // value. Before, the number snapped instantly while the arc transitioned
  // for 1.2s and --hg never moved, so after a clean the score looked
  // glitched/out of sync. A new paint cancels the previous animation.
  const num = $("#healthNum");
  const arc = $("#ringArc") as unknown as SVGCircleElement | null;
  const ring = $<HTMLElement>(".ring");
  const ringLabel = $<HTMLElement>(".ring .num > span");
  if (ringLabel) ringLabel.textContent = health >= 75 ? "Good" : health >= 50 ? "Fair" : "Low";
  const healthB = $<HTMLElement>(".ring .num b");
  if (healthB) healthB.setAttribute("aria-label", `PC Health Score ${health} percent`);
  const from = displayedHealth ?? Number(num?.textContent) ?? health;
  cancelAnimationFrame(healthAnim);
  if (arc) arc.style.transition = "none";
  const t0 = performance.now();
  const step = (ts: number) => {
    const p = Math.min(1, (ts - t0) / 650);
    const e = 1 - Math.pow(1 - p, 3);
    const v = from + (health - from) * e;
    displayedHealth = v;
    if (num) num.textContent = String(Math.round(v));
    if (arc) arc.style.strokeDashoffset = String(402 * (1 - v / 100));
    ring?.style.setProperty("--hg", (v / 100).toFixed(3));
    if (p < 1) healthAnim = requestAnimationFrame(step);
    else displayedHealth = health;
  };
  healthAnim = requestAnimationFrame(step);
  // The design script's mock count-up (0 -> 82 over 1.7s) keeps writing
  // #healthNum/#ringArc after load; if a clean/scan repainted during that
  // window the mock value would win. Repaint once after it finishes.
  if (Date.now() - bridgeStartedAt < 2000) {
    window.setTimeout(paintDashboard, 2050 - (Date.now() - bridgeStartedAt));
  }
  // Status dots follow the real values instead of staying mock-yellow.
  const dots = $$<HTMLElement>(".health li i");
  const dot = (i: number, warn: boolean) => {
    if (!dots[i]) return;
    const c = warn ? "var(--yellow)" : "var(--green)";
    dots[i].style.background = c; dots[i].style.color = c;
  };
  dot(0, scan.ram_pct >= 75);
  dot(1, quickJunk > 2 * GB);
  dot(2, healthDeep > 5 * GB);
  dot(3, (scan.sizes.privacy ?? 0) > 0);
  const items = $$<HTMLElement>(".health li small");
  if (items[0]) items[0].innerHTML =
    `${(scan.ram_used / GB).toFixed(1)}/${Math.round(scan.ram_total / GB)} <span class="unit">GB</span>·${scan.ram_pct}%`;
  if (items[1]) items[1].innerHTML = `${fmtHTML(quickJunk)} ${lang() === "BN" ? "পাওয়া গেছে" : "found"}`;
  if (items[2]) items[2].innerHTML = `${fmtHTML(healthDeep)} ${lang() === "BN" ? "পাওয়া গেছে" : "found"}`;
  if (items[3]) items[3].innerHTML = `${fmtHTML(scan.sizes.privacy ?? 0)} ${lang() === "BN" ? "পাওয়া গেছে" : "found"}`;
  const junk = $("#junkNum");
  if (junk) junk.innerHTML = fmtHTML(quickJunk);
  const junkSub = $("#junkSub");
  if (junkSub && lastScanAt) {
    const time = lastScanAt.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
    junkSub.textContent = `6 categories · scanned ${time}`;
  }
  const stats = $$<HTMLElement>(".stats-card .stat b");
  if (stats[0]) stats[0].innerHTML = fmtHTML(scan.sizes.temp ?? 0);
  const browserStat = $("#browserStat");
  if (browserStat) browserStat.innerHTML = fmtHTML(catSize("browser"));
  if (stats[2]) stats[2].innerHTML = fmtHTML(scan.sizes.recycle ?? 0);
  paintDrives();
  const foot = $<HTMLElement>(".side .foot");
  if (foot) {
    const credit = $<HTMLElement>(".credit", foot)?.outerHTML
      ?? '<span class="credit">Crafted by <b>Muhammad Nabin</b></span>';
    foot.innerHTML = `${lang() === "BN" ? "শেষ ক্লিন" : "Last clean"}: ${esc(settings.last_clean)}<br>${lang() === "BN" ? "এখন পর্যন্ত খালি হয়েছে" : "Freed so far"}: <b>${fmtHTML(settings.freed_total)}</b>${credit}`;
  }
}
function paintDrives() {
  if (!scan) return;
  const drives = scan.drives;
  const head = $<HTMLElement>(".storage-head .hint");
  if (head) head.textContent = `${drives.length} drives · health & used % per drive.`;
  const ok = drives.filter((d) => d.healthy).length;
  const summary = $<HTMLElement>(".storage-summary");
  if (summary) summary.innerHTML =
    `<b class="ok">${ok} Healthy</b> · <b class="warn">${drives.length - ok} Warning</b>`;
  const mount = $<HTMLElement>(".drives");
  if (!mount) return;
  const sig = drives.map((d) => `${d.name}:${d.free}:${d.used_pct}`).join("|");
  if (sig === mount.dataset.sig) return; // unchanged: no DOM rebuild
  mount.dataset.sig = sig;
  const cols = Math.max(1, Math.min(6, drives.length));
  mount.dataset.cols = String(cols);
  mount.style.setProperty("--drive-cols", String(cols));
  mount.innerHTML = drives.map((d) => {
    const free = Math.round(d.free / GB), total = Math.round(d.total / GB);
    return `<div class="drive${d.healthy ? "" : " warn"}">
      <div class="drive-top"><b><span class="dlabel">Local Disk </span>(${esc(d.name)})</b><span class="dstatus ${d.healthy ? "ok" : "warn"}"><i></i>${d.healthy ? "Healthy" : "Warning"}</span></div>
      <div class="drive-bar"><div class="bar${d.healthy ? "" : " warn"}"><i style="width:${d.used_pct}%"></i></div><span class="used">${d.used_pct}%<small> used</small></span></div>
      <div class="drive-free"><span class="free-full">${free} <span class="unit">GB</span> free of ${total} <span class="unit">GB</span></span><span class="free-short">${free}/${total} <span class="unit">GB</span> free</span><span class="free-mini">${free}/${total} <span class="unit">GB</span></span></div>
    </div>`;
  }).join("");
}
function paintSettings() {
  const toggles = $$<HTMLElement>("#view-settings .tgl");
  if (toggles[0]) {
    toggles[0].classList.toggle("on", settings.reminder);
    toggles[0].setAttribute("aria-pressed", String(settings.reminder));
  }
  const auto = $("#autostartToggle");
  auto?.classList.toggle("on", settings.autostart);
  auto?.setAttribute("aria-pressed", String(settings.autostart));
  const sched = $("#scheduleToggle");
  sched?.classList.toggle("on", settings.schedule);
  sched?.setAttribute("aria-pressed", String(settings.schedule));
  $$<HTMLElement>("#scheduleMode button").forEach((b) => {
    const on = (b.dataset.mode === "daily") === (settings.repeat === "Daily");
    b.classList.toggle("on", on); b.setAttribute("aria-pressed", String(on));
  });
  const daily = $("#schedDaily"), weekly = $("#schedWeekly");
  if (daily) daily.hidden = settings.repeat !== "Daily";
  if (weekly) weekly.hidden = settings.repeat === "Daily";
  $$<HTMLElement>("#schedWeekly .daybtn").forEach((b) => {
    const on = (b.dataset.day ?? "").startsWith(settings.day);
    b.classList.toggle("on", on); b.setAttribute("aria-pressed", String(on));
  });
  $$<HTMLElement>("#scheduleRun button").forEach((b) => {
    const on = (b.dataset.run === "deep") === (settings.runs === "Deep Scan");
    b.classList.toggle("on", on); b.setAttribute("aria-pressed", String(on));
  });
  const timeText = $("#scheduleTimeText");
  if (timeText) timeText.textContent = settings.time;
  const summary = $("#scheduleSummary");
  if (summary) {
    const when = settings.repeat === "Daily" ? "Daily · Every day" : `Weekly · ${settings.day}s`;
    summary.textContent = `${settings.schedule ? "" : "Off · "}${when}, ${settings.time} · ${settings.runs}.`;
  }
  const soundBtn = $("#soundBtn");
  // Click the design's own speaker button so its internal sound state syncs.
  if (soundBtn && soundBtn.classList.contains("off") === settings.sound) soundBtn.click();
  soundBtn?.setAttribute("aria-pressed", String(settings.sound));
}
function paintAll() {
  paintCats("quickList", "quickTotal", QUICK_IDS);
  paintCats("deepList", "deepTotal", DEEP_IDS);
  paintDashboard();
}

async function runScan(announce: boolean, silent = false) {
  if (busy && !silent) return;
  const btn = $("#scanBtn") as HTMLButtonElement | null;
  const label = btn ? $<HTMLElement>(".scan-label", btn) : null;
  const pct = btn ? $<HTMLElement>(".scan-pct", btn) : null;
  const sub = btn ? $<HTMLElement>(".scan-sub", btn) : null;
  const ic = btn ? $<HTMLElement>(".scan-ic", btn) : null;
  const scanIcon = ic?.innerHTML ?? "";
  if (silent) {
    try { scan = await invoke<ScanResult>("scan"); lastScanAt = new Date(); } catch { /* keep mock */ }
    paintAll();
    const junk0 = QUICK_IDS.reduce((a, id) => a + catSize(id), 0);
    if (announce && settings.reminder && !reminded && junk0 > 2 * GB) {
      reminded = true;
      popup(t().reminder, t().reminderSub, { warn: true });
    }
    return;
  }
  busy = true;
  scanCancelRequested = false;
  const idleSub = sub?.textContent || "NOW";
  if (btn) {
    btn.disabled = true; btn.classList.add("is-scanning");
    btn.style.setProperty("--p", "0%"); btn.style.setProperty("--pnum", "0");
  }
  if (label) label.textContent = "SCANNING";
  if (sub) sub.textContent = "";
  if (pct) pct.textContent = "0%";
  $("#scanline")?.classList.add("on");
  popup(t().scanning, t().scanning, { busy: true, progress: 0 });
  // The real scan runs immediately, in parallel — it is not slowed.
  // Only the orb animation has a satisfying minimum duration: a fast
  // (cached/parallel) scan used to flash past before the radar/ring
  // could be seen. Results are revealed when the animation lands.
  const SCAN_ANIM_MIN_MS = 2800;
  let fresh: ScanResult | null = null;
  let scanDone = false;
  const scanPromise = invoke<ScanResult>("scan")
    .then((r) => { fresh = r; })
    .catch(() => { /* keep previous */ })
    .finally(() => { scanDone = true; });
  const setProgress = (p: number) => {
    if (pct) pct.textContent = `${Math.round(p)}%`;
    btn?.style.setProperty("--p", `${p}%`);
    btn?.style.setProperty("--pnum", p.toFixed(2)); // decimal = smooth arc
    popupProgress(t().scanning, p);
  };
  const startedAt = performance.now();
  let shown = 0;
  await new Promise<void>((resolve) => {
    const frame = () => {
      if (scanCancelRequested) { resolve(); return; }
      const elapsed = performance.now() - startedAt;
      if (elapsed < SCAN_ANIM_MIN_MS) {
        // easeInOutSine to 96%: gentle start, full sweep, soft landing.
        const f = elapsed / SCAN_ANIM_MIN_MS;
        shown = (0.5 - Math.cos(Math.PI * f) / 2) * 96;
        setProgress(shown);
        requestAnimationFrame(frame);
      } else if (!scanDone) {
        // Scan still working: creep 96 -> 99, never fake 100.
        shown = Math.min(99, 96 + ((elapsed - SCAN_ANIM_MIN_MS) / 4000) * 3);
        setProgress(shown);
        requestAnimationFrame(frame);
      } else {
        resolve();
      }
    };
    requestAnimationFrame(frame);
  });
  const restoreIdle = async () => {
    // Wait for the backend scan to actually stop before releasing
    // busy: releasing early let a clean start while the old scan was
    // still walking, and its stale result could land after the clean.
    await scanPromise;
    $("#scanline")?.classList.remove("on");
    busy = false;
    btn?.classList.remove("is-scanning", "is-done");
    btn?.style.setProperty("--p", "0%"); btn?.style.setProperty("--pnum", "0");
    if (ic) ic.innerHTML = scanIcon;
    if (label) label.textContent = "SCAN";
    if (sub) sub.textContent = idleSub;
    if (pct) pct.textContent = "";
    if (btn) btn.disabled = false;
  };
  if (scanCancelRequested) { await restoreIdle(); return; }
  // Final ease from wherever the ring is to a clean 100%.
  const from = shown;
  const finalStart = performance.now();
  await new Promise<void>((resolve) => {
    const frame = () => {
      if (scanCancelRequested) { resolve(); return; }
      const f = Math.min(1, (performance.now() - finalStart) / 300);
      setProgress(from + (100 - from) * (1 - Math.pow(1 - f, 3)));
      if (f < 1) requestAnimationFrame(frame); else resolve();
    };
    requestAnimationFrame(frame);
  });
  if (scanCancelRequested) { await restoreIdle(); return; }
  if (fresh) { scan = fresh; lastScanAt = new Date(); }
  $("#scanline")?.classList.remove("on");
  busy = false;
  paintAll();
  const junk = QUICK_IDS.reduce((a, id) => a + catSize(id), 0);
  popup(t().scanDone, `${fmt(junk)} ${t().junkReady} · 6 ${t().categories}.`);
  if (announce && settings.reminder && !reminded && junk > 2 * GB) {
    reminded = true;
    window.setTimeout(() => popup(t().reminder, t().reminderSub, { warn: true }), 3600);
  }
  if (btn) {
    btn.classList.remove("is-scanning"); btn.classList.add("is-done");
    btn.style.setProperty("--p", "100%"); btn.style.setProperty("--pnum", "100");
  }
  if (ic) ic.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>';
  if (label) label.textContent = "DONE";
  if (sub) sub.textContent = "COMPLETE";
  if (pct) pct.textContent = "100%";
  window.setTimeout(() => {
    btn?.classList.remove("is-done");
    btn?.style.setProperty("--p", "0%"); btn?.style.setProperty("--pnum", "0");
    if (ic) ic.innerHTML = scanIcon;
    if (label) label.textContent = "SCAN";
    if (sub) sub.textContent = "AGAIN";
    if (pct) pct.textContent = "";
    if (btn) btn.disabled = false;
  }, 1600);
}

// Deep Clean confirm state: first click (Windows.old selected) turns the
// Deep Clean button itself into a red/yellow Confirm Delete button so it
// is unmistakable what to press next; auto-reverts after 6 seconds.
function disarmDeepConfirm() {
  winOldArmedUntil = 0;
  window.clearTimeout(winOldArmTimer);
  const btn = $("#deepBtn") as HTMLButtonElement | null;
  if (btn && btn.classList.contains("confirm-armed")) {
    btn.classList.remove("confirm-armed");
    btn.textContent = "Deep Clean";
    btn.removeAttribute("aria-label");
  }
}
function armDeepConfirm() {
  winOldArmedUntil = Date.now() + 6000;
  const btn = $("#deepBtn") as HTMLButtonElement | null;
  if (btn) {
    btn.classList.add("confirm-armed");
    btn.textContent = "Confirm Delete";
    btn.setAttribute("aria-label", "Confirm: delete Windows.old and run Deep Clean");
  }
  window.clearTimeout(winOldArmTimer);
  winOldArmTimer = window.setTimeout(disarmDeepConfirm, 6000);
}

async function runClean(which: "quick" | "deep") {
  if (busy) return;
  const ids = which === "quick" ? QUICK_IDS : DEEP_IDS;
  const selected = selectedTotal(ids);
  // Zero measured bytes can still be real work (Privacy registry/Recent
  // clearing, standby release): only block when nothing is toggled on.
  if (!ids.some(isOn)) { popup(t().nothingSelected, t().toggleFirst, { warn: true }); return; }
  await flushPersist();
  if (which === "deep" && isOn("winold") && Date.now() > winOldArmedUntil) {
    armDeepConfirm();
    popup(t().careful, t().winOldWarn, { warn: true });
    return;
  }
  disarmDeepConfirm();
  busy = true;
  const btn = $(which === "quick" ? "#cleanBtn" : "#deepBtn") as HTMLButtonElement | null;
  const btnHTML = btn?.innerHTML ?? "";
  if (btn) { btn.disabled = true; btn.textContent = "Sweeping…"; }
  $("#scanline")?.classList.add("on");
  popup(which === "quick" ? t().sweeping : t().deepSweeping, t().sweeping, { busy: true, progress: 0 });
  let p = 0;
  const iv = window.setInterval(() => { p = Math.min(92, p + 4); popupProgress(t().sweeping, p); }, 120);
  let report: CleanReport | null = null;
  try {
    report = await invoke<CleanReport>("clean", { which });
  } catch { /* report stays null */ }
  // Refresh settings (last clean / freed total) and rescan separately: a
  // failure in one must not leave health, junk, stats or footer stale
  // after a successful clean.
  try {
    settings = { ...DEFAULT_SETTINGS, ...(await invoke<Settings>("get_settings")) };
    settings.lang = "EN"; // English only, whatever older builds saved
  } catch { /* keep current settings */ }
  try {
    scan = await invoke<ScanResult>("scan");
    lastScanAt = new Date();
  } catch { /* keep previous scan */ }
  window.clearInterval(iv);
  $("#scanline")?.classList.remove("on");
  if (btn) { btn.disabled = false; btn.innerHTML = btnHTML; }
  busy = false;
  paintAll(); paintSettings();
  if (!report) { popup(t().cancelled, t().cancelled, { warn: true }); return; }
  popup(report.cancelled ? t().cancelled : t().sweepDone,
    `${t().freed} ${fmt(report.freed)}${report.skipped_files
      ? ` · ${report.skipped_files} ${t().lockedSkipped} (${fmt(report.skipped)}).`
      : ` · ${t().nothingLocked}.`}`);
  if (which === "quick") paintReport(report, selected);
}
function paintReport(report: CleanReport, selected: number) {
  const list = $("#quickList"), summary = $("#quickSummary"), done = $("#cleanDone");
  if (list) list.style.display = "none";
  if (summary) summary.style.display = "none";
  const doneText = $("#doneText");
  if (doneText) doneText.innerHTML =
    `${t().freed} ${fmtHTML(report.freed)}${report.skipped_files
      ? ` · ${report.skipped_files} ${t().lockedSkipped}.` : ` · ${t().nothingLocked}.`}`;
  const freed = $("#reportFreed"); if (freed) freed.innerHTML = fmtHTML(report.freed);
  const skipped = $("#reportSkipped"); if (skipped) skipped.innerHTML = fmtHTML(report.skipped);
  const skippedSub = $("#reportSkippedSub");
  if (skippedSub) skippedSub.textContent = report.skipped_files
    ? `${report.skipped_files} files still in use` : "nothing was locked";
  const sel = $("#reportSelected"); if (sel) sel.innerHTML = fmtHTML(selected);
  const rows = $("#reportList");
  if (rows) rows.innerHTML = report.notes.map((n) =>
    `<div class="report-row"><span class="tx">${esc(n)}</span></div>`).join("");
  const note = $("#reportNote");
  if (note) note.innerHTML = report.skipped_files
    ? "<b>Skipped files were not counted as freed.</b> Close the apps using them, then sweep again."
    : "<b>Everything selected was removed</b> — no locked files this time.";
  if (done) done.style.display = "block";
  $("#view-quick")?.classList.add("cleaned");
}

const OPEN_ICON = '<span class="open-ic" aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg></span>';
function clickable(row: HTMLElement, path: string, label: string) {
  row.setAttribute("role", "button");
  row.setAttribute("tabindex", "0");
  row.setAttribute("aria-label", `Open location of ${label} in Explorer`);
  const open = () => { popup(t().opening, path); invoke("open_path", { path }).catch(() => {}); };
  row.addEventListener("click", open);
  row.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); open(); }
  });
}
const extOf = (name: string) => (name.split(".").pop() ?? "").toUpperCase().slice(0, 4) || "FILE";
const dirOf = (path: string) => path.replace(/\\[^\\]*$/, "");

async function runFileScan(kind: "large" | "duplicate" | "leftovers", btn: HTMLButtonElement) {
  if (busy) return;
  busy = true;
  scanCancelRequested = false;
  const btnHTML = btn.innerHTML;
  btn.disabled = true;
  btn.textContent = kind === "large" ? "Scanning Large Files…"
    : kind === "duplicate" ? "Scanning Duplicates…" : "Scanning for Leftovers…";
  $("#scanline")?.classList.add("on");
  popup(kind === "large" ? t().scanningLarge : kind === "duplicate" ? t().scanningDup : t().scanningLeft,
    t().scanning, { busy: true, progress: 0 });
  let p = 0;
  const iv = window.setInterval(() => { p = Math.min(92, p + 4); popupProgress(t().scanning, p); }, 120);
  let items: FileItem[] = [];
  let failed = false;
  try {
    items = await invoke<FileItem[]>(
      kind === "large" ? "large" : kind === "duplicate" ? "duplicates" : "leftovers_cmd");
  } catch { failed = true; }
  if (failed || scanCancelRequested) {
    // Never present a failed/cancelled scan as "0 found".
    window.clearInterval(iv);
    $("#scanline")?.classList.remove("on");
    btn.disabled = false;
    btn.innerHTML = btnHTML;
    busy = false;
    popup(scanCancelRequested ? t().cancelled : "Scan failed",
      scanCancelRequested ? t().cancelled : "Could not complete the scan. Try again.",
      { warn: true });
    return;
  }
  window.clearInterval(iv);
  $("#scanline")?.classList.remove("on");
  btn.disabled = false;
  btn.innerHTML = btnHTML.replace(/Scan[^<]*/, kind === "large" ? "Scan Large Files Again"
    : kind === "duplicate" ? "Scan Duplicates Again" : "Scan for Leftovers Again");
  busy = false;
  if (kind === "large") {
    const mount = $("#fileList");
    if (mount) {
      mount.innerHTML = "";
      items.forEach((f) => {
        const row = document.createElement("div");
        row.className = "file";
        row.innerHTML = `<span class="ext">${esc(f.extra || extOf(f.name))}</span>`
          + `<div class="tx"><b>${esc(f.name)}</b><span>${esc(dirOf(f.path))}</span></div>`
          + `<div class="size">${fmtHTML(f.size)}</div>${OPEN_ICON}`;
        clickable(row, f.path, f.name);
        mount.appendChild(row);
      });
    }
    const total = items.reduce((a, f) => a + f.size, 0);
    const meta = $("#largeMeta");
    if (meta) meta.innerHTML = `${items.length} ${t().files} · ${fmtHTML(total)} ${t().total} · just scanned`;
    popup(t().largeFound, `${items.length} ${t().files} · ${fmt(total)} ${t().total}. ${t().manualOnly}`);
  } else if (kind === "duplicate") {
    const groups = new Map<string, FileItem[]>();
    items.forEach((f) => {
      const key = f.group || `${f.name}|${f.size}`;
      groups.set(key, [...(groups.get(key) ?? []), f]);
    });
    const mount = $("#dupList");
    let wasted = 0, copies = 0;
    if (mount) {
      mount.innerHTML = "";
      groups.forEach((group) => {
        const f = group[0];
        // Backend caps displayed copies at 100; extra carries the true
        // total so wasted/copies never under-report a huge group.
        const totalCopies = parseInt(f.extra, 10) || group.length;
        const extra = f.size * (totalCopies - 1);
        wasted += extra; copies += totalCopies;
        const el = document.createElement("div");
        el.className = "dup-group";
        el.innerHTML = `<div class="dup-head"><span class="ext">${esc(extOf(f.name))}</span><b>${esc(f.name)}</b>`
          + `<span class="tag care">${totalCopies} ${t().copies}</span>`
          + `<span class="wasted">${fmtHTML(extra)} ${t().extraCopies}</span></div>`
          + group.map((c, i) => `<div class="dup-copy"><span class="n">${i + 1}</span>`
            + `<div class="tx"><span>${esc(c.path)}</span><small>identical content</small></div>`
            + `<div class="size">${fmtHTML(c.size)}</div>${OPEN_ICON}</div>`).join("")
          + `<div class="dup-foot"><p>Click a copy to open its location; Buddy deletes nothing.</p>`
          + `<button class="btn btn-ghost btn-small review-btn">Review Copies</button></div>`;
        $$<HTMLElement>(".dup-copy", el).forEach((row, i) =>
          clickable(row, group[i].path, `${f.name} copy ${i + 1}`));
        $<HTMLElement>(".review-btn", el)?.addEventListener("click", () => {
          popup(t().opening, f.path);
          invoke("open_path", { path: f.path }).catch(() => {});
        });
        mount.appendChild(el);
      });
    }
    const meta = $("#dupMeta");
    if (meta) meta.innerHTML =
      `${groups.size} ${t().groups} · ${copies} ${t().copies} · ${fmtHTML(wasted)} ${t().extraCopies} · just scanned`;
    popup(t().dupFound, `${groups.size} ${t().groups} · ${fmt(wasted)} ${t().extraCopies}. ${t().manualOnly}`);
  } else {
    const empty = items.filter((f) => f.extra === "Empty folder");
    const installers = items.filter((f) => f.extra !== "Empty folder");
    const mount = $("#leftoverList");
    if (mount) {
      mount.innerHTML = `<p class="leftover-subhead">Empty folders · ${empty.length}</p>`
        + empty.map((f) => `<div class="file" data-path="${esc(f.path)}" data-name="${esc(f.name)}">`
          + `<span class="ext">DIR</span><div class="tx"><b>${esc(f.name)}</b><span>${esc(dirOf(f.path))}</span></div>`
          + `<div class="size zero">0 <span class="unit">B</span></div>${OPEN_ICON}</div>`).join("")
        + `<p class="leftover-subhead">Old installers · untouched 6+ months · ${fmtHTML(installers.reduce((a, f) => a + f.size, 0))}</p>`
        + installers.map((f) => `<div class="file" data-path="${esc(f.path)}" data-name="${esc(f.name)}">`
          + `<span class="ext">${esc(extOf(f.name))}</span><div class="tx"><b>${esc(f.name)}</b><span>${esc(dirOf(f.path))}</span></div>`
          + `<div class="size">${fmtHTML(f.size)}</div>${OPEN_ICON}</div>`).join("");
      $$<HTMLElement>(".file", mount).forEach((row) =>
        clickable(row, row.dataset.path ?? "", row.dataset.name ?? ""));
    }
    const instTotal = installers.reduce((a, f) => a + f.size, 0);
    const meta = $("#leftoverMeta");
    if (meta) meta.innerHTML =
      `${empty.length} ${t().emptyFolders} · ${installers.length} ${t().oldInstallers} · ${fmtHTML(instTotal)} · just scanned`;
    popup(t().leftoversFound,
      `${empty.length} ${t().emptyFolders} · ${installers.length} ${t().oldInstallers} (${fmt(instTotal)}). ${t().manualOnly}`);
    $("#leftoverSection")?.scrollIntoView({ behavior: "smooth", block: "start" });
  }
}

function intercept(id: string, handler: (btn: HTMLButtonElement) => void) {
  document.addEventListener("click", (e) => {
    const btn = (e.target as HTMLElement).closest?.(`#${id}`) as HTMLButtonElement | null;
    if (!btn) return;
    e.preventDefault(); e.stopPropagation();
    handler(btn);
  }, true);
}

export async function initBridge() {
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && busy) {
      scanCancelRequested = true;
      invoke("cancel").catch(() => {});
      popup(t().cancelled, t().cancelled, { warn: true });
    }
  });
  intercept("minBtn", () => { invoke("hide_to_tray").catch(() => getCurrentWindow().hide().catch(() => {})); }); // minus = hide to tray (Rust cmd: JS hide was silently denied, no allow-hide capability)
  intercept("closeBtn", () => { getCurrentWindow().close().catch(() => {}); });
  const titlebar = $("#titlebar");
  titlebar?.addEventListener("pointerdown", (e) => {
    if ((e.target as HTMLElement).closest("button")) return;
    e.preventDefault(); e.stopPropagation();
    getCurrentWindow().startDragging().catch(() => {});
  }, true);
  titlebar?.addEventListener("dblclick", (e) => {
    if ((e.target as HTMLElement).closest("button")) return;
    e.stopPropagation();
    getCurrentWindow().center().catch(() => {});
  }, true);
  // Window size is fixed 1240x720 in tauri.conf.json on every page.
  // No startup setSize: the extra resize repainted the native frame.
  void WINDOW_WIDTH; void WINDOW_HEIGHT;
  intercept("scanBtn", () => { if (!busy) void runScan(false); });
  intercept("againBtn", () => {
    // "Scan Again" must really rescan, not just reveal the stale list.
    const done = $("#cleanDone"); if (done) done.style.display = "none";
    $("#view-quick")?.classList.remove("cleaned");
    const list = $("#quickList"); if (list) list.style.display = "";
    const summary = $("#quickSummary"); if (summary) summary.style.display = "";
    if (!busy) void runScan(false, true);
  });
  intercept("cleanBtn", () => { if (!busy) void runClean("quick"); });
  intercept("deepBtn", () => { if (!busy) void runClean("deep"); });
  intercept("scanLargeBtn", (btn) => void runFileScan("large", btn));
  intercept("scanDupBtn", (btn) => void runFileScan("duplicate", btn));
  intercept("scanLeftoverBtn", (btn) => void runFileScan("leftovers", btn));
  // Licence download: direct listener on the button itself (not only
  // the delegated capture intercept), immediate visible feedback, and
  // on success Explorer opens with the saved file selected so the
  // download is unmistakable. Errors show the real reason.
  let licenceBusy = false;
  const downloadLicence = () => {
    if (licenceBusy) return;
    licenceBusy = true;
    popup("Downloading licence…", "Saving WinSweepBuddy-LICENSE.txt to Downloads.");
    invoke<string>("save_licence")
      .then((path) => {
        popup("Licence downloaded", path);
        invoke("open_path", { path }).catch(() => {});
      })
      .catch((err) => popup("Licence download failed", String(err), { warn: true }))
      .finally(() => { licenceBusy = false; });
  };
  $("#licenceBtn")?.addEventListener("click", (e) => {
    e.preventDefault(); e.stopPropagation();
    downloadLicence();
  });
  intercept("licenceBtn", downloadLicence);
  intercept("openLogBtn", () => {
    popup(t().opening, "%LOCALAPPDATA%\\WinSweepBuddy\\logs\\winsweep.log");
    invoke("open_log").catch(() => {});
  });
  (["quickList", "deepList"] as const).forEach((listId, li) => {
    const ids = li === 0 ? QUICK_IDS : DEEP_IDS;
    $$<HTMLElement>(`#${listId} .cat`).forEach((row, i) => {
      $<HTMLElement>(".tgl", row)?.addEventListener("click", (e) => {
        (e.currentTarget as HTMLElement).blur();
        settings.toggles[ids[i]] = !isOn(ids[i]);
        if (li === 1) disarmDeepConfirm();
        persist();
        window.setTimeout(paintAll, 0);
      });
    });
  });
  const after = (sel: string, fn: () => void) =>
    $$(sel).forEach((el) => el.addEventListener("click", () => window.setTimeout(fn, 0)));
  after("#view-settings .tgl", () => {
    const toggles = $$<HTMLElement>("#view-settings .tgl");
    settings.reminder = toggles[0]?.classList.contains("on") ?? settings.reminder;
    settings.autostart = $("#autostartToggle")?.classList.contains("on") ?? settings.autostart;
    settings.schedule = $("#scheduleToggle")?.classList.contains("on") ?? settings.schedule;
    persist(); paintSettings();
  });
  after("#scheduleMode button", () => {
    const on = $<HTMLElement>("#scheduleMode button.on");
    settings.repeat = on?.dataset.mode === "daily" ? "Daily" : "Weekly";
    persist(); paintSettings();
  });
  after("#schedWeekly .daybtn", () => {
    const on = $<HTMLElement>("#schedWeekly .daybtn.on");
    if (on?.dataset.day) settings.day = on.dataset.day.slice(0, 3);
    persist(); paintSettings();
  });
  after("#scheduleRun button", () => {
    const on = $<HTMLElement>("#scheduleRun button.on");
    settings.runs = on?.dataset.run === "deep" ? "Deep Scan" : "Quick Clean";
    persist(); paintSettings();
  });
  after("#clockOk", () => {
    const text = $("#scheduleTimeText")?.textContent?.trim();
    if (text) settings.time = text;
    persist(); paintSettings();
  });
  after("#soundBtn", () => {
    settings.sound = !$("#soundBtn")?.classList.contains("off");
    persist();
  });
  try {
    settings = { ...DEFAULT_SETTINGS, ...(await invoke<Settings>("get_settings")) };
    paintSettings();
    await invoke("ui_ready");
    await runScan(true, true);
    // paintDashboard itself repaints after the design's mock count-up.
  } catch {
    // Browser preview: design mock data stays visible.
  }
}
