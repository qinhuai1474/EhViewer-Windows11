import { invoke } from "@tauri-apps/api/core";
import type { ListUrlParams, GalleryListResult } from "../types";
import type { GalleryDetail, PreviewItem } from "./types";
import {
  fixtureDetail,
  fixtureList,
  fixtureOnlinePage,
  fixturePreviews,
  isMock,
} from "./fixture";

export function getGalleryList(url: string): Promise<GalleryListResult> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixtureList());
  return invoke<GalleryListResult>("get_gallery_list", { url });
}

export type NetDiagStep = { label: string; status: string; detail: string };
export type NetDiag = { ok: boolean; proxy: string; steps: NetDiagStep[] };

export function networkDiag(): Promise<NetDiag> {
  if (import.meta.env.DEV && isMock())
    return Promise.resolve({
      ok: true,
      proxy: "",
      steps: [{ label: "网络诊断", status: "跳过", detail: "mock 环境不执行真实诊断" }],
    });
  return invoke<NetDiag>("network_diag");
}

export function buildListUrl(p: ListUrlParams): Promise<string> {
  return invoke<string>("build_list_url", {
    site: p.site,
    mode: p.mode,
    keyword: p.keyword,
    category: p.category,
    page: p.page,
    advance: p.advance,
    minRating: p.minRating,
    pageFrom: p.pageFrom,
    pageTo: p.pageTo,
  });
}

export function getGalleryDetail(
  site: number,
  gid: number,
  token: string,
  index = 0,
): Promise<GalleryDetail> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixtureDetail(gid));
  return invoke<GalleryDetail>("get_gallery_detail", { site, gid, token, index });
}

export function getPreviewSet(
  site: number,
  gid: number,
  token: string,
  index: number,
): Promise<PreviewItem[]> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixturePreviews(index));
  return invoke<PreviewItem[]>("get_preview_set", { site, gid, token, index });
}

export async function downloadedPage(gid: number, index: number): Promise<Blob | null> {
  if (import.meta.env.DEV && isMock()) return null;
  const bytes = await invoke<ArrayBuffer>("downloaded_page", { gid, index });
  return bytes.byteLength ? new Blob([bytes]) : null;
}

export function getOnlinePage(
  site: number,
  gid: number,
  token: string,
  index: number,
  pToken: string,
): Promise<{ gid: number; index: number; imageUrl: string; originImageUrl?: string | null; showKey?: string | null }> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixtureOnlinePage(gid, index));
  return invoke("get_online_page", { site, gid, token, index, pToken });
}

export function saveReadingProgress(gid: number, page: number): Promise<void> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve();
  return invoke("save_reading_progress", { gid, page });
}

export function getReadingProgress(gid: number): Promise<number> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(0);
  return invoke<number>("get_reading_progress", { gid });
}

// ----- downloads -----
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { DownloadItem, DownloadProgress } from "./types";
import { fixtureDownloads } from "./fixture";

export function downloadStart(
  gid: number,
  token: string,
  title: string,
  label: string,
  artist: string,
  language: string,
  group: string,
  total: number,
  url: string,
  thumb: string,
): Promise<void> {
  if (import.meta.env.DEV && isMock()) return mockToggle(gid, title, "downloading", thumb);
  return invoke("download_start", { gid, token, title, label, artist, language, group, total, url, thumb });
}

export type RenameStatus = "renamed" | "skipped" | "failed";

export interface RenameEntry {
  gid: number;
  oldName: string;
  newName: string;
  collision: number;
  status: RenameStatus;
  reason?: string | null;
}

export interface RenameReport {
  entries: RenameEntry[];
  renamed: number;
  skipped: number;
  failed: number;
}

import renameGroups from "./renameTerms.json";
export const DEFAULT_RENAME_TERMS = renameGroups.flatMap(group => group.terms);

/** Recursively scans the download root and returns the rename plan. `preview`
 *  only computes before/after names; `false` renames previewed gallery folders.
 *  Queue records are removed when present; off-queue folders are renamed in
 *  place. The scan root is `rename_scan_dir` (empty = download root). */
export function renameGalleryDirs(preview: boolean, selected?: number[]): Promise<RenameReport> {
  if (import.meta.env.DEV && isMock()) {
    return Promise.resolve({ entries: [], renamed: 0, skipped: 0, failed: 0 });
  }
  return invoke<RenameReport>("rename_download_dirs", { preview, selected });
}

export function downloadResume(gid: number): Promise<void> {
  if (import.meta.env.DEV && isMock()) return mockToggle(gid, "", "downloading");
  return invoke("download_resume", { gid });
}

export function downloadStop(gid: number): Promise<void> {
  if (import.meta.env.DEV && isMock()) return mockToggle(gid, "", "paused");
  return invoke<null>("download_stop", { gid }).then(() => undefined);
}

export function downloadDelete(gid: number, erase = true): Promise<void> {
  if (import.meta.env.DEV && isMock()) return mockDelete(gid);
  return invoke<null>("download_delete", { gid, erase }).then(() => undefined);
}

export function downloadRelabel(gid: number, label: string): Promise<void> {
  if (import.meta.env.DEV && isMock()) return mockRelabel(gid, label);
  return invoke<null>("download_relabel", { gid, label }).then(() => undefined);
}

export function downloadList(): Promise<DownloadItem[]> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(mockLoad().map(item => ({ ...item })));
  return invoke<DownloadItem[]>("download_list");
}

export function queuedGalleryIds(): Promise<number[]> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(mockLoad().filter(i => i.state !== "finished").map(i => i.gid));
  return invoke<number[]>("queued_gallery_ids");
}

export function hasLocalDownload(gid: number): Promise<boolean> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(mockLoad().some(i => i.gid === gid && i.complete > 0));
  return invoke<boolean>("has_local_download", { gid });
}

export function onDownloadChanged(cb: () => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && isMock()) {
    mockListeners.add(cb);
    return Promise.resolve(() => { mockListeners.delete(cb); });
  }
  return listen("download-changed", cb);
}

/** Subscribes to per-page download progress. */
export function onDownloadProgress(cb: (p: DownloadProgress) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(() => undefined);
  return listen<DownloadProgress>("download-progress", (e) => cb(e.payload));
}

/** Imports an EhTagDatabase binary so gallery tags get translated. */
export function importTagTranslation(path: string): Promise<{ count: number; path: string }> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve({ count: 0, path });
  return invoke("import_tag_translation", { path });
}

// Mock-mode helpers (mutate an in-memory mirror so the Downloads page stays usable).
const mockListeners = new Set<() => void>();
let mockStore: DownloadItem[] | null = null;

function mockLoad(): DownloadItem[] {
  if (!mockStore) mockStore = fixtureDownloads();
  return mockStore;
}

async function mockToggle(gid: number, title: string, state: DownloadItem["state"], thumb = ""): Promise<void> {
  const items = mockLoad();
  const existing = items.find((i) => i.gid === gid);
  if (existing) {
    existing.state = state;
  } else {
    items.unshift({
      gid,
      token: `token${gid}`,
      title: title || `示例画廊 ${gid - 999}`,
      label: "",
      state,
      total: 24,
      complete: 0,
      url: "",
      thumb,
    });
  }
  mockListeners.forEach(refresh => refresh());
}

async function mockDelete(gid: number): Promise<void> {
  mockStore = mockLoad().filter((i) => i.gid !== gid);
  mockListeners.forEach(refresh => refresh());
}

async function mockRelabel(gid: number, label: string): Promise<void> {
  const it = mockLoad().find((i) => i.gid === gid);
  if (it) it.label = label;
  mockListeners.forEach(refresh => refresh());
}

// ----- settings -----
import type { AppSettings, CookiePair } from "./types";

export function settingsGet(): Promise<AppSettings> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixtureSettings());
  return invoke<AppSettings>("settings_get");
}

export function settingsSet(key: string, value: unknown): Promise<AppSettings> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixtureSettings());
  return invoke<AppSettings>("settings_set", { key, value });
}

export function cookieSave(site: number, pairs: CookiePair[]): Promise<AppSettings> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(fixtureSettings());
  return invoke<AppSettings>("cookie_save", { site, pairs });
}

export function cookieVerify(site: number): Promise<{ ok: boolean; message: string }> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve({ ok: true, message: "（mock 环境，跳过真实验证）" });
  return invoke<{ ok: boolean; message: string }>("cookie_verify", { site });
}

export function exportData(includeSensitive = false): Promise<string> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve(JSON.stringify({ version: 1, mock: true }, null, 2));
  return invoke<object>("export_data", { includeSensitive }).then((v) =>
    JSON.stringify(v, null, 2),
  );
}

export interface ImportPreview {
  full: boolean;
  existing: number;
  downloads: number;
  progress: number;
}

export async function previewImport(json: string): Promise<ImportPreview> {
  if (import.meta.env.DEV && isMock()) throw new Error("请在桌面客户端中恢复备份");
  return invoke("preview_import", { payload: JSON.parse(json) });
}

export function importData(json: string, confirmedCount?: number): Promise<{ importedDownloads: number; importedProgress: number }> {
  if (import.meta.env.DEV && isMock()) return Promise.resolve({ importedDownloads: 0, importedProgress: 0 });
  const payload = JSON.parse(json);
  return invoke<{ imported_downloads: number; imported_progress: number }>("import_data", { payload, confirmedCount }).then(
    (r) => ({ importedDownloads: r.imported_downloads, importedProgress: r.imported_progress }),
  );
}

function fixtureSettings(): AppSettings {
  return {
    settings_version: 3,
    site: 0,
    config: {},
    session_cookies: [],
    tag_translation_enabled: false,
  tag_translation_file: null,
  thumb_resolution: 0,
    reading_direction: "ltr",
    zoom_mode: "fit_width",
    reading_start_position: "resume",
    reading_vertical_preload: 20,
    download_dir: null,
    download_index_enabled: true,
    download_threads: 3,
    download_lookahead: false,
    download_always_original: false,
    download_list_page_size: 9,
    download_show_thumb: false,
    download_archive_completed: false,
    download_interval_secs: 5,
    rename_filter_terms: [],
    favorite_authors: [],
    rename_scan_dir: "",
    rename_scan_all: false,
    proxy_type: 0,
    proxy_url: null,
    hosts_override: "",
    timeout_secs: 30,
    max_retries: 5,
    queue_retries: 5,
    image_cache_size_mb: 100,
    custom_host: null,
    doh_url: "",
    use_builtin_hosts: true,
    close_to_tray: true,
  };
}
