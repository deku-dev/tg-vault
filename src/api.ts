import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppConfig,
  AuthStatus,
  CacheStats,
  DialogInfo,
  DownloadProgress,
  SearchQuery,
  SearchResponse,
  SelectedChat,
  SyncProgress,
  TagStat,
  UpdateInfo,
} from "./types";

const useHttpScheme =
  typeof navigator !== "undefined" &&
  (/Android/i.test(navigator.userAgent) || /Windows/i.test(navigator.userAgent));

export function cardImageUrl(
  chatId: number,
  msgId: number,
  variant: "thumb" | "full" = "thumb"
): string {
  if (useHttpScheme) {
    return `http://tgimg.localhost/${chatId}/${msgId}/${variant}`;
  }
  return `tgimg://localhost/${chatId}/${msgId}/${variant}`;
}

export const api = {
  getConfig: () => invoke<AppConfig>("get_config"),
  updateConfig: (config: AppConfig) => invoke<AppConfig>("update_config", { config }),

  authStatus: (localOnly = false) =>
    invoke<AuthStatus>("auth_status", { localOnly }),
  requestLoginCode: (apiId: number, apiHash: string, phone: string) =>
    invoke<void>("request_login_code", { apiId, apiHash, phone }),
  submitLoginCode: (code: string) => invoke<AuthStatus>("submit_login_code", { code }),
  submit2faPassword: (password: string) =>
    invoke<AuthStatus>("submit_2fa_password", { password }),
  logout: () => invoke<void>("logout"),

  listDialogs: (limit = 100) => invoke<DialogInfo[]>("list_dialogs", { limit }),
  resolveChat: (input: string) => invoke<SelectedChat>("resolve_chat", { input }),
  selectChat: (chat: SelectedChat) => invoke<void>("select_chat", { chat }),

  startSync: (includeBackfill = true) =>
    invoke<void>("start_sync", { includeBackfill }),
  stopSync: () => invoke<void>("stop_sync"),
  getSyncStatus: () => invoke<SyncProgress>("get_sync_status"),

  searchCards: (query: SearchQuery) => invoke<SearchResponse>("search_cards", { query }),
  blockTag: (tag: string) => invoke<AppConfig>("block_tag", { tag }),
  unblockTag: (tag: string) => invoke<AppConfig>("unblock_tag", { tag }),
  getTopTags: (chatId: number, kind?: string, prefix?: string, limit = 40) =>
    invoke<TagStat[]>("get_top_tags", { chatId, kind, prefix, limit }),
  toggleFavorite: (chatId: number, msgId: number) =>
    invoke<boolean>("toggle_favorite", { chatId, msgId }),
  markMessagesViewed: (chatId: number, msgIds: number[]) =>
    invoke<number>("mark_messages_viewed", { chatId, msgIds }),
  setMessageViewed: (chatId: number, msgId: number, viewed: boolean) =>
    invoke<boolean>("set_message_viewed", { chatId, msgId, viewed }),
  resetViewedMessages: (chatId: number) =>
    invoke<number>("reset_viewed_messages", { chatId }),
  getViewedCount: (chatId: number) =>
    invoke<number>("get_viewed_count", { chatId }),

  getCacheStats: () => invoke<CacheStats>("get_cache_stats"),
  clearImageCache: () => invoke<void>("clear_image_cache"),
  clearChatIndex: (chatId: number) => invoke<void>("clear_chat_index", { chatId }),

  saveImageToGallery: (chatId: number, msgId: number) =>
    invoke<string>("save_image_to_gallery", { chatId, msgId }),
  setImmersiveMode: (enabled: boolean) =>
    invoke<void>("set_immersive_mode", { enabled }),
  setScreenOrientation: (mode: "landscape" | "portrait" | "unspecified") =>
    invoke<void>("set_screen_orientation", { mode }),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),

  checkForUpdates: () => invoke<UpdateInfo>("check_for_updates"),
  downloadAndInstallUpdate: (apkUrl: string) =>
    invoke<{ apk_path: string; sha256: string; installer_launched: boolean }>(
      "download_and_install_update",
      { apkUrl }
    ),

  onSyncProgress: (cb: (p: SyncProgress) => void): Promise<UnlistenFn> =>
    listen<SyncProgress>("sync-progress", (e) => cb(e.payload)),
  onUpdateProgress: (cb: (p: DownloadProgress) => void): Promise<UnlistenFn> =>
    listen<DownloadProgress>("update-download-progress", (e) => cb(e.payload)),
};

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatDate(unix: number): string {
  const d = new Date(unix * 1000);
  return d.toLocaleDateString("uk-UA", {
    day: "2-digit",
    month: "2-digit",
    year: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}
