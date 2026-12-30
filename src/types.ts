export interface SelectedChat {
  id: number;
  access_hash: string | null;
  kind: string;
  title: string;
  username: string | null;
}

export interface AppConfig {
  api_id: number | null;
  api_hash: string | null;
  selected_chat: SelectedChat | null;
  cache_limit_mb: number;
  auto_sync_on_start: boolean;
  auto_check_updates: boolean;
  prefetch_thumbs: boolean;
  update_repo: string;
  blocked_tags: string[];
  blocklist_enabled: boolean;
  auto_mark_viewed: boolean;
  hide_viewed: boolean;
}

export interface AuthStatus {
  connected: boolean;
  authorized: boolean;
  has_api_credentials: boolean;
  api_id: number | null;
  user_name: string | null;
  username: string | null;
  phone: string | null;
  needs_password: boolean;
  password_hint: string | null;
}

export interface DialogInfo {
  id: number;
  access_hash: string | null;
  kind: string;
  title: string;
  username: string | null;
  last_message: string | null;
}

export interface SyncProgress {
  running: boolean;
  phase: "idle" | "catching_up" | "backfilling" | "rate_limited" | "done" | "error" | string;
  chat_id: number;
  total_cached: number;
  new_in_session: number;
  backfill_done: boolean;
  detail: string;
}

export interface CardItem {
  chat_id: number;
  msg_id: number;
  date: number;
  grouped_id: number | null;
  caption_raw: string;
  prompt_raw: string;
  author: string | null;
  author_tag: string | null;
  aspect_ratio: string | null;
  bot_url: string | null;
  reactions_count: number;
  replies_count: number;
  is_favorite: boolean;
  is_viewed: boolean;
  has_photo: boolean;
  photo_width: number | null;
  photo_height: number | null;
  stripped_preview_b64: string | null;
  hashtags: string[];
  prompt_tags: string[];
}

export interface SearchQuery {
  chat_id: number;
  query?: string;
  hashtags?: string[];
  include_tags?: string[];
  exclude_tags?: string[];
  blocked_tags?: string[];
  aspect_ratio?: string;
  author?: string;
  favorites_only?: boolean;
  seen_mode?: "all" | "unseen" | "seen";
  seen_before?: number;
  sort?: "newest" | "oldest" | "popular" | "random";
  limit?: number;
  offset?: number;
  skip_count?: boolean;
}

export interface SearchResponse {
  items: CardItem[];
  total: number;
  total_capped: boolean;
  has_more: boolean;
  query_ts: number;
}

export interface TagStat {
  tag: string;
  kind: string;
  count: number;
}

export interface CacheStats {
  used_bytes: number;
  limit_mb: number;
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_notes: string;
  apk_url: string | null;
  apk_name: string | null;
  apk_size: number | null;
  html_url: string;
}

export interface DownloadProgress {
  downloaded: number;
  total: number | null;
  percent: number;
}
