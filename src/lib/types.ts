// API-facing DTOs returned by the Rust commands.

export interface GalleryDetail {
  gid: number;
  token: string;
  title: string;
  titleJpn?: string;
  thumb?: string;
  category: string;
  uploader: string;
  artist?: string;
  circle?: string;
  posted: string;
  language: string;
  size: string;
  pages: number;
  favoriteCount: number;
  rating: number;
  ratingCount: number;
  torrentCount: number;
  torrentUrl: string;
  archiveUrl: string;
  isFavorited: boolean;
  favoriteName?: string;
  tags: { name: string; tags: string[] }[];
  comments: {
    id?: number;
    user: string;
    avatar?: string;
    score: number;
    time: string;
    comment: string;
  }[];
  previewPages: number;
}

export interface PreviewItem {
  index: number;
  imageUrl: string;
  pageUrl: string;
  width?: number;
  height?: number;
  /** Sprite cut-out (shared montage): pixel offsets + clip size. */
  xOffset?: number;
  yOffset?: number;
  clipWidth?: number;
  clipHeight?: number;
}

export type DownloadState = "none" | "paused" | "wait" | "downloading" | "finished" | "failed";

export interface DownloadItem {
  failures?: { page: number; reason: string; retries: number }[];
  gid: number;
  token: string;
  title: string;
  label: string;
  state: string;
  total: number;
  complete: number;
  dir: string;
  url: string;
  thumb: string;
}

export interface DownloadProgress {
  gid: number;
  complete: number;
  total: number;
}

// ----- settings -----
export interface CookiePair {
  name: string;
  value: string;
}

export interface AppSettings {
  settings_version: number;
  site: number;
  config: Record<string, unknown>;
  session_cookies: CookiePair[];
  tag_translation_enabled: boolean;
  tag_translation_file: string | null;
  thumb_resolution: number;
  reading_direction: string;
  zoom_mode: string;
  reading_start_position: string;
  reading_vertical_preload: number;
  download_dir: string | null;
  download_index_enabled: boolean;
  download_threads: number;
  download_lookahead: boolean;
  download_always_original: boolean;
  download_list_page_size: number;
  download_show_thumb: boolean;
  download_archive_completed: boolean;
  download_interval_secs: number;
  rename_filter_terms: string[];
  favorite_authors: string[];
  rename_scan_dir: string;
  rename_scan_all: boolean;
  proxy_type: number;
  proxy_url: string | null;
  hosts_override: string;
  timeout_secs: number;
  max_retries: number;
  queue_retries: number;
  image_cache_size_mb: number;
  custom_host: string | null;
  doh_url: string;
  use_builtin_hosts: boolean;
  close_to_tray: boolean;
}
