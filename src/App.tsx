import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Ban,
  CloudDownload,
  Compass,
  Eye,
  EyeOff,
  Flame,
  Grid2x2,
  Grid3x3,
  Hash,
  Heart,
  LayoutGrid,
  Loader2,
  Minus,
  Pause,
  RefreshCw,
  RotateCcw,
  Rows2,
  Search,
  Settings,
  SlidersHorizontal,
  X,
} from "lucide-react";
import { api, cardImageUrl } from "./api";
import { CardDetailModal } from "./components/CardDetailModal";
import { ChannelPicker } from "./components/ChannelPicker";
import { FullscreenImageViewer } from "./components/FullscreenImageViewer";
import { LoginScreen } from "./components/LoginScreen";
import { SettingsModal } from "./components/SettingsModal";
import {
  formatTagName,
  kindBadgeLabel,
  matchTagsLocal,
  TagsExplorerSheet,
} from "./components/TagsExplorerSheet";
import type {
  AppConfig,
  AuthStatus,
  CardItem,
  SelectedChat,
  SyncProgress,
  TagStat,
  UpdateInfo,
} from "./types";

const RATIOS = ["2x3", "16x9", "1x1", "3x4", "9x16", "3x2"];
const GRID_STORAGE_KEY = "tgvault_grid_cols";

type GridCols = 2 | 3 | 1;

function loadGridCols(): GridCols {
  try {
    const raw = localStorage.getItem(GRID_STORAGE_KEY);
    if (raw === "3") return 3;
    if (raw === "1") return 1;
  } catch {
    // ignore
  }
  return 2;
}

function computeAspectRatio(item: CardItem, gridCols: GridCols): string {
  if (gridCols === 3) return "3 / 4";
  if (item.photo_width && item.photo_height && item.photo_height > 0) {
    const raw = item.photo_width / item.photo_height;
    const clamped = gridCols === 1 ? Math.max(0.56, Math.min(1.9, raw)) : Math.max(0.62, Math.min(1.55, raw));
    return `${clamped.toFixed(3)} / 1`;
  }
  if (
    item.aspect_ratio === "16x9" ||
    item.aspect_ratio === "3x2" ||
    item.aspect_ratio === "4x3"
  ) {
    return "16 / 10";
  }
  if (item.aspect_ratio === "1x1") return "1 / 1";
  return "2 / 3";
}

function renderHighlightedTag(tag: string, kind: string, query: string): React.ReactNode {
  const full = formatTagName(tag, kind);
  const q = query.trim().replace(/^[@#]+/, "").toLowerCase();
  if (!q) return full;
  const idx = full.toLowerCase().indexOf(q);
  if (idx < 0) return full;
  return (
    <>
      {full.slice(0, idx)}
      <span className="ac-match">{full.slice(idx, idx + q.length)}</span>
      {full.slice(idx + q.length)}
    </>
  );
}

const ArtCard: React.FC<{
  item: CardItem;
  gridCols: GridCols;
  priority?: boolean;
  showViewedBadge: boolean;
  autoMarkViewed: boolean;
  onSeen: (msgId: number) => void;
  onOpen: () => void;
  onToggleFavorite: (e: React.MouseEvent) => void;
}> = React.memo(
  ({
    item,
    gridCols,
    priority = false,
    showViewedBadge,
    autoMarkViewed,
    onSeen,
    onOpen,
    onToggleFavorite,
  }) => {
    const [loaded, setLoaded] = useState(false);
    const [retryCount, setRetryCount] = useState(0);
    const retryTimerRef = useRef<number | null>(null);
    const cardRef = useRef<HTMLDivElement | null>(null);

    useEffect(() => {
      return () => {
        if (retryTimerRef.current !== null) {
          window.clearTimeout(retryTimerRef.current);
        }
      };
    }, []);

    // Automatically mark as viewed after remaining >= 65% visible for 900ms
    useEffect(() => {
      if (!autoMarkViewed || item.is_viewed) return;
      const el = cardRef.current;
      if (!el || typeof IntersectionObserver === "undefined") return;
      let timer: number | null = null;
      const obs = new IntersectionObserver(
        (entries) => {
          const entry = entries[0];
          if (entry && entry.isIntersecting && entry.intersectionRatio >= 0.65) {
            if (timer === null) {
              timer = window.setTimeout(() => {
                onSeen(item.msg_id);
                timer = null;
              }, 900);
            }
          } else if (timer !== null) {
            window.clearTimeout(timer);
            timer = null;
          }
        },
        { threshold: [0.65] }
      );
      obs.observe(el);
      return () => {
        obs.disconnect();
        if (timer !== null) window.clearTimeout(timer);
      };
    }, [autoMarkViewed, item.is_viewed, item.msg_id, onSeen]);

    const visibleTags = item.hashtags
      .filter((h) => h !== item.aspect_ratio)
      .slice(0, gridCols === 1 ? 4 : 2);
    const aspectStyle = computeAspectRatio(item, gridCols);
    const baseThumbUrl = cardImageUrl(item.chat_id, item.msg_id, "thumb");
    const thumbSrc = retryCount > 0 ? `${baseThumbUrl}?r=${retryCount}` : baseThumbUrl;

    return (
      <div
        ref={cardRef}
        className="art-card"
        onClick={onOpen}
        role="button"
        tabIndex={0}
      >
      <div
        className={`art-media-box ${loaded || item.stripped_preview_b64 ? "is-loaded" : ""}`}
        style={{ aspectRatio: aspectStyle }}
      >
        {item.stripped_preview_b64 && (
          <img
            src={item.stripped_preview_b64}
            alt=""
            className="art-blur-bg"
            aria-hidden="true"
          />
        )}
        <img
          src={thumbSrc}
          alt=""
          loading={priority ? "eager" : "lazy"}
          fetchPriority={priority ? "high" : "auto"}
          decoding="async"
          className={`art-thumb ${loaded ? "loaded" : ""}`}
          onLoad={() => setLoaded(true)}
          onError={() => {
            if (retryCount < 2) {
              const delay = retryCount === 0 ? 900 : 2000;
              if (retryTimerRef.current !== null) {
                window.clearTimeout(retryTimerRef.current);
              }
              retryTimerRef.current = window.setTimeout(() => {
                setRetryCount((c) => c + 1);
              }, delay);
            }
          }}
        />

        <div className="card-badges-top">
          <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
            {gridCols !== 3 && item.aspect_ratio ? (
              <span className="ratio-badge">{item.aspect_ratio}</span>
            ) : null}
            {showViewedBadge && item.is_viewed && (
              <span className="card-viewed-dot" title="Переглянуто">
                <Eye size={11} />
              </span>
            )}
          </div>
          <button
            className={`card-fav-btn ${item.is_favorite ? "is-fav" : ""}`}
            onClick={onToggleFavorite}
            aria-label="Обране"
            style={gridCols === 3 ? { width: 26, height: 26 } : undefined}
          >
            <Heart
              size={gridCols === 3 ? 12 : 14}
              fill={item.is_favorite ? "#f43f5e" : "none"}
            />
          </button>
        </div>

        {(item.author || item.reactions_count > 0) && (
          <div className="card-scrim-bottom">
            <span className="card-author">
              {gridCols === 3 ? "" : item.author ? `🎨 ${item.author}` : ""}
            </span>
            {item.reactions_count > 0 && (
              <span className="card-reactions">
                <Flame size={11} />
                {item.reactions_count}
              </span>
            )}
          </div>
        )}
      </div>

      {gridCols === 2 && visibleTags.length > 0 && (
        <div className="card-compact-footer">
          {visibleTags.map((t) => (
            <span key={t} className="mini-tag">
              #{t}
            </span>
          ))}
        </div>
      )}

      {gridCols === 1 && (visibleTags.length > 0 || item.prompt_raw) && (
        <div className="card-feed-body">
          {visibleTags.length > 0 && (
            <div className="tags-cloud" style={{ gap: 5 }}>
              {visibleTags.map((t) => (
                <span key={t} className="mini-tag" style={{ fontSize: 11 }}>
                  #{t}
                </span>
              ))}
            </div>
          )}
          {item.prompt_raw && (
            <div className="card-prompt-preview">{item.prompt_raw}</div>
          )}
        </div>
      )}
    </div>
  );
});

export default function App() {
  const [booting, setBooting] = useState(true);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [auth, setAuth] = useState<AuthStatus | null>(null);
  const [pickingChannel, setPickingChannel] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showTagsExplorer, setShowTagsExplorer] = useState(false);
  const [gridCols, setGridCols] = useState<GridCols>(loadGridCols);

  // Sync state
  const [sync, setSync] = useState<SyncProgress>({
    running: false,
    phase: "idle",
    chat_id: 0,
    total_cached: 0,
    new_in_session: 0,
    backfill_done: false,
    detail: "",
  });

  // Search & structured tag pills
  const [searchText, setSearchText] = useState("");
  const [committedQuery, setCommittedQuery] = useState("");
  const [includeTags, setIncludeTags] = useState<string[]>([]);
  const [excludeTags, setExcludeTags] = useState<string[]>([]);
  const [aspectRatio, setAspectRatio] = useState<string>("");
  const [authorFilter, setAuthorFilter] = useState<string>("");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [seenMode, setSeenMode] = useState<"all" | "unseen" | "seen">("all");
  const [viewedCount, setViewedCount] = useState(0);
  const [sessionNewlyViewed, setSessionNewlyViewed] = useState(0);
  const [sort, setSort] = useState<"newest" | "oldest" | "popular" | "random">("newest");
  const [showExtraFilters, setShowExtraFilters] = useState(false);

  // Preloaded 3,500-tag catalog in JS RAM for 0ms autocomplete!
  const [catalogTags, setCatalogTags] = useState<TagStat[]>([]);
  const [remoteSuggestions, setRemoteSuggestions] = useState<TagStat[]>([]);
  const [showSuggestions, setShowSuggestions] = useState(false);

  // Results & pagination
  const [items, setItems] = useState<CardItem[]>([]);
  const [total, setTotal] = useState(0);
  const [totalCapped, setTotalCapped] = useState(false);
  const [hasMore, setHasMore] = useState(false);
  const [loadingCards, setLoadingCards] = useState(false);
  const [detailIndex, setDetailIndex] = useState<number | null>(null);
  const [fullscreenOpen, setFullscreenOpen] = useState(false);

  // Android system Back button / swipe-back support via History API + hash fragments
  const overlayRef = useRef({
    fullscreen: false,
    detail: false,
    settings: false,
    tags: false,
    channel: false,
    hasChat: false,
  });
  overlayRef.current = {
    fullscreen: fullscreenOpen,
    detail: detailIndex !== null,
    settings: showSettings,
    tags: showTagsExplorer,
    channel: pickingChannel,
    hasChat: Boolean(config?.selected_chat),
  };

  const openFullscreen = useCallback(() => {
    setFullscreenOpen(true);
    if (window.location.hash !== "#fullscreen") {
      window.history.pushState({ overlay: "fullscreen" }, "", "#fullscreen");
    }
  }, []);

  const openSettings = useCallback(() => {
    setShowTagsExplorer(false);
    setShowSettings(true);
    if (window.location.hash !== "#settings") {
      window.history.pushState({ overlay: "settings" }, "", "#settings");
    }
  }, []);

  const openTagsExplorer = useCallback(() => {
    setShowSettings(false);
    setShowTagsExplorer(true);
    if (window.location.hash !== "#tags") {
      window.history.pushState({ overlay: "tags" }, "", "#tags");
    }
  }, []);

  const flushPendingSeen = useCallback(async (cid?: number | null) => {
    if (flushTimerRef.current !== null) {
      window.clearTimeout(flushTimerRef.current);
      flushTimerRef.current = null;
    }
    const targetChat = cid ?? activeChatIdRef.current;
    if (!targetChat || pendingSeenRef.current.size === 0) return;
    const ids = Array.from(pendingSeenRef.current);
    pendingSeenRef.current.clear();
    try {
      const added = await api.markMessagesViewed(targetChat, ids);
      if (added > 0) {
        setViewedCount((c) => c + added);
        setSessionNewlyViewed((n) => n + added);
      }
      const idSet = new Set(ids);
      setItems((prev) =>
        prev.map((it) => (idSet.has(it.msg_id) ? { ...it, is_viewed: true } : it))
      );
    } catch {
      // ignore transient DB errors
    }
  }, []);

  const queueViewed = useCallback(
    (msgId: number) => {
      if (!config?.auto_mark_viewed || !activeChatIdRef.current) return;
      if (markedInSessionRef.current.has(msgId)) return;
      markedInSessionRef.current.add(msgId);
      pendingSeenRef.current.add(msgId);
      if (flushTimerRef.current === null) {
        flushTimerRef.current = window.setTimeout(() => {
          flushPendingSeen();
        }, 1400);
      }
    },
    [config?.auto_mark_viewed, flushPendingSeen]
  );

  // Flush viewed IDs whenever app goes to background
  useEffect(() => {
    const onVis = () => {
      if (document.visibilityState === "hidden") {
        flushPendingSeen();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => {
      document.removeEventListener("visibilitychange", onVis);
      flushPendingSeen();
    };
  }, [flushPendingSeen]);

  const openDetail = useCallback(
    (idx: number) => {
      setDetailIndex(idx);
      const target = items[idx];
      if (target && !target.is_viewed) {
        queueViewed(target.msg_id);
      }
      if (window.location.hash !== "#detail") {
        window.history.pushState({ overlay: "detail" }, "", "#detail");
      }
    },
    [items, queueViewed]
  );

  const openChannelPicker = useCallback(() => {
    setShowSettings(false);
    setShowTagsExplorer(false);
    setPickingChannel(true);
    if (window.location.hash !== "#channels") {
      window.history.pushState({ overlay: "channels" }, "", "#channels");
    }
  }, []);

  const closeOverlayViaBack = useCallback((fallbackClose: () => void) => {
    if (window.location.hash) {
      window.history.back();
    } else {
      fallbackClose();
    }
  }, []);

  useEffect(() => {
    const onPopState = () => {
      const hash = window.location.hash;
      const cur = overlayRef.current;
      if (cur.fullscreen && hash !== "#fullscreen") {
        setFullscreenOpen(false);
        return;
      }
      if (cur.detail && hash !== "#detail" && hash !== "#fullscreen") {
        setFullscreenOpen(false);
        setDetailIndex(null);
      }
      if (cur.settings && hash !== "#settings") setShowSettings(false);
      if (cur.tags && hash !== "#tags") setShowTagsExplorer(false);
      if (cur.channel && cur.hasChat && hash !== "#channels") setPickingChannel(false);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  useEffect(() => {
    if (detailIndex === null && fullscreenOpen) {
      setFullscreenOpen(false);
    }
  }, [detailIndex, fullscreenOpen]);

  // Updates & Toast
  const [availableUpdate, setAvailableUpdate] = useState<UpdateInfo | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const loadMoreRef = useRef<HTMLDivElement | null>(null);
  const offsetRef = useRef(0);
  const lastSyncRefreshRef = useRef(0);
  const lastCatalogRefreshRef = useRef(0);
  const searchReqRef = useRef(0);
  const acReqRef = useRef(0);
  const paintedChatRef = useRef<number | null>(null);
  const sessionQueryTsRef = useRef<number | undefined>(undefined);
  const pendingSeenRef = useRef<Set<number>>(new Set());
  const markedInSessionRef = useRef<Set<number>>(new Set());
  const flushTimerRef = useRef<number | null>(null);
  const activeChatIdRef = useRef<number | null>(null);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 2600);
    return () => clearTimeout(t);
  }, [toast]);

  const cycleGridCols = () => {
    setGridCols((prev) => {
      const next: GridCols = prev === 2 ? 3 : prev === 3 ? 1 : 2;
      try {
        localStorage.setItem(GRID_STORAGE_KEY, String(next));
      } catch {
        // ignore
      }
      return next;
    });
  };

  // Zero-wait local-first boot: NEVER block first paint on SQLite COUNT(*) or Telegram network!
  useEffect(() => {
    let syncStartTimer: number | null = null;
    (async () => {
      try {
        const [cfg, localAuth] = await Promise.all([
          api.getConfig(),
          api.authStatus(true),
        ]);
        setConfig(cfg);
        setSeenMode(cfg.hide_viewed ? "unseen" : "all");
        setAuth(localAuth);
        setBooting(false);

        // Fetch cached post counts in background after UI & first cards are already painting
        api
          .getSyncStatus()
          .then(setSync)
          .catch(() => {});

        // Verify live session & stagger auto-sync by 1.8s so first screen thumbnails get 100% bandwidth
        api
          .authStatus(false)
          .then((liveAuth) => {
            setAuth(liveAuth);
            if (liveAuth.authorized && cfg.selected_chat && cfg.auto_sync_on_start) {
              syncStartTimer = window.setTimeout(() => {
                api.startSync(true).catch(() => {});
              }, 1800);
            }
          })
          .catch(() => {});

        if (cfg.auto_check_updates) {
          window.setTimeout(() => {
            api
              .checkForUpdates()
              .then((u) => {
                if (u.update_available) setAvailableUpdate(u);
              })
              .catch(() => {});
          }, 2500);
        }
      } finally {
        setBooting(false);
      }
    })();
    return () => {
      if (syncStartTimer !== null) window.clearTimeout(syncStartTimer);
    };
  }, []);

  const chatId = config?.selected_chat?.id ?? null;
  activeChatIdRef.current = chatId;

  const refreshCatalog = useCallback((cid: number) => {
    lastCatalogRefreshRef.current = Date.now();
    api
      .getTopTags(cid, "all", undefined, 3500)
      .then((list) => setCatalogTags(list))
      .catch(() => {});
  }, []);

  // Defer 3,500-tag catalog preload by 850ms so cold startup dedicates 100% flash I/O to first cards!
  useEffect(() => {
    if (!chatId) return;
    const tViewed = window.setTimeout(() => {
      api.getViewedCount(chatId).then(setViewedCount).catch(() => {});
    }, 400);
    const t = window.setTimeout(() => {
      refreshCatalog(chatId);
    }, 850);
    return () => {
      window.clearTimeout(tViewed);
      window.clearTimeout(t);
    };
  }, [chatId, refreshCatalog]);

  const tagKindsMap = useMemo(() => {
    const map = new Map<string, string>();
    for (let i = 0; i < catalogTags.length; i++) {
      const t = catalogTags[i];
      if (!map.has(t.tag)) map.set(t.tag, t.kind);
    }
    return map;
  }, [catalogTags]);

  const topHashtags = useMemo(() => {
    const out: TagStat[] = [];
    for (let i = 0; i < catalogTags.length && out.length < 18; i++) {
      if (catalogTags[i].kind === "hashtag") out.push(catalogTags[i]);
    }
    return out;
  }, [catalogTags]);

  // Parse active typing token for 0ms autocomplete
  const activeToken = useMemo(() => {
    const parts = searchText.split(/\s+/);
    const rawLast = parts[parts.length - 1] ?? "";
    const isNeg = rawLast.startsWith("-");
    const withoutNeg = isNeg ? rawLast.slice(1) : rawLast;
    const isHash = withoutNeg.startsWith("#");
    const clean = withoutNeg.replace(/^[@#]+/, "");
    return { rawLast, isNeg, isHash, clean, kind: isHash ? "hashtag" : "all" };
  }, [searchText]);

  const blockedSet = useMemo(
    () =>
      new Set(
        config?.blocklist_enabled && config?.blocked_tags ? config.blocked_tags : []
      ),
    [config?.blocklist_enabled, config?.blocked_tags]
  );

  // Instant 0ms local tag matching directly inside the keystroke frame!
  const localSuggestions = useMemo(() => {
    if (!showSuggestions) return [];
    const { isHash, clean, kind } = activeToken;
    if ((!isHash && clean.length < 1) || (isHash && clean.length < 1)) {
      // Show top popular hashtags when input is focused & empty with '#' or show empty
      if (isHash) {
        return topHashtags.slice(0, 12);
      }
      return [];
    }
    if (!isHash && clean.length < 2) return [];
    const skip = new Set<string>([...includeTags, ...excludeTags, ...blockedSet]);
    return matchTagsLocal(catalogTags, clean, kind, 14, skip);
  }, [showSuggestions, activeToken, catalogTags, includeTags, excludeTags, blockedSet, topHashtags]);

  // Async supplement from Rust 60k-tag RAM cache ONLY when local top 3.5k has < 10 hits
  useEffect(() => {
    if (!chatId || !showSuggestions) {
      setRemoteSuggestions([]);
      return;
    }
    const { clean, isHash, kind } = activeToken;
    if ((!isHash && clean.length < 2) || (isHash && clean.length < 1) || localSuggestions.length >= 10) {
      setRemoteSuggestions([]);
      return;
    }
    const reqId = ++acReqRef.current;
    const timer = setTimeout(() => {
      api
        .getTopTags(chatId, kind, clean, 16)
        .then((res) => {
          if (acReqRef.current === reqId) setRemoteSuggestions(res);
        })
        .catch(() => {});
    }, 25);
    return () => clearTimeout(timer);
  }, [chatId, showSuggestions, activeToken, localSuggestions.length]);

  const suggestions = useMemo(() => {
    if (remoteSuggestions.length === 0) return localSuggestions;
    const skip = new Set<string>([...includeTags, ...excludeTags, ...blockedSet]);
    const seen = new Set(localSuggestions.map((x) => `${x.kind}:${x.tag}`));
    const merged = [...localSuggestions];
    for (const r of remoteSuggestions) {
      if (skip.has(r.tag)) continue;
      const key = `${r.kind}:${r.tag}`;
      if (!seen.has(key)) {
        seen.add(key);
        merged.push(r);
      }
    }
    return merged.slice(0, 16);
  }, [localSuggestions, remoteSuggestions, includeTags, excludeTags, blockedSet]);

  // Clear committedQuery immediately when input is emptied.
  // Never fire gallery FTS5 search while the user is browsing live autocomplete suggestions!
  useEffect(() => {
    const trimmed = searchText.trim();
    if (trimmed === "" && committedQuery !== "") {
      setCommittedQuery("");
      return;
    }
    if (showSuggestions && suggestions.length > 0) return;
    if (trimmed.length < 3) return;
    const t = setTimeout(() => {
      setCommittedQuery(trimmed);
    }, 700);
    return () => clearTimeout(t);
  }, [searchText, committedQuery, showSuggestions, suggestions.length]);

  const blockedKey =
    config?.blocklist_enabled && config?.blocked_tags?.length
      ? config.blocked_tags.join("|")
      : "";
  const includeKey = includeTags.join("|");
  const excludeKey = excludeTags.join("|");

  const fetchCards = useCallback(
    async (reset: boolean) => {
      if (!chatId) return;
      const reqId = ++searchReqRef.current;
      const nextOffset = reset ? 0 : offsetRef.current;
      const effectiveSeenMode: "all" | "unseen" | "seen" = favoritesOnly
        ? "all"
        : seenMode;

      const isFirstBootPaint =
        reset &&
        paintedChatRef.current !== chatId &&
        !committedQuery.trim() &&
        includeTags.length === 0 &&
        excludeTags.length === 0 &&
        !aspectRatio &&
        !authorFilter &&
        !favoritesOnly &&
        effectiveSeenMode === "all";

      if (reset) {
        await flushPendingSeen(chatId);
        setSessionNewlyViewed(0);
      }

      setLoadingCards(true);
      try {
        const res = await api.searchCards({
          chat_id: chatId,
          query: committedQuery.trim() || undefined,
          include_tags: includeTags.length > 0 ? includeTags : undefined,
          exclude_tags: excludeTags.length > 0 ? excludeTags : undefined,
          aspect_ratio: aspectRatio || undefined,
          author: authorFilter || undefined,
          favorites_only: favoritesOnly || undefined,
          seen_mode: effectiveSeenMode,
          seen_before:
            !reset && effectiveSeenMode === "unseen"
              ? sessionQueryTsRef.current
              : undefined,
          sort,
          limit: gridCols === 3 ? 36 : 24,
          offset: nextOffset,
          skip_count: isFirstBootPaint ? true : undefined,
        });
        if (reqId !== searchReqRef.current) return;
        if (reset) {
          paintedChatRef.current = chatId;
          sessionQueryTsRef.current = res.query_ts;
          setItems(res.items);
          if (!isFirstBootPaint) {
            setTotal(res.total);
            setTotalCapped(Boolean(res.total_capped));
          } else {
            setTotal(0);
            setTotalCapped(false);
          }
          offsetRef.current = res.items.length;
        } else {
          setItems((prev) => {
            const seen = new Set(prev.map((p) => p.msg_id));
            const merged = [...prev];
            for (const it of res.items) {
              if (!seen.has(it.msg_id)) merged.push(it);
            }
            return merged;
          });
          offsetRef.current = nextOffset + res.items.length;
        }
        setHasMore(res.has_more);
      } catch (err) {
        console.error(err);
      } finally {
        if (reqId === searchReqRef.current) {
          setLoadingCards(false);
        }
      }
    },
    [
      chatId,
      blockedKey,
      committedQuery,
      includeKey,
      excludeKey,
      aspectRatio,
      authorFilter,
      favoritesOnly,
      seenMode,
      sort,
      gridCols,
      flushPendingSeen,
    ]
  );

  useEffect(() => {
    if (chatId) {
      fetchCards(true);
    }
  }, [chatId, fetchCards]);

  const itemsCountRef = useRef(0);
  itemsCountRef.current = items.length;

  // Live Rust sync progress listener
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    api
      .onSyncProgress((progress) => {
        setSync(progress);
        const now = Date.now();
        if (progress.chat_id !== chatId) return;

        const finishedWithNew = !progress.running && progress.new_in_session > 0;
        if (
          finishedWithNew ||
          (itemsCountRef.current === 0 &&
            progress.total_cached > 0 &&
            now - lastSyncRefreshRef.current > 900)
        ) {
          lastSyncRefreshRef.current = now;
          fetchCards(true);
          refreshCatalog(chatId);
        } else if (now - lastCatalogRefreshRef.current > 12000 && progress.new_in_session > 0) {
          refreshCatalog(chatId);
        }
      })
      .then((u) => {
        unlisten = u;
      });
    return () => {
      if (unlisten) unlisten();
    };
  }, [chatId, fetchCards, refreshCatalog]);

  // Infinite scroll sentinel
  useEffect(() => {
    const el = loadMoreRef.current;
    if (!el || !hasMore || loadingCards) return;
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries[0].isIntersecting) fetchCards(false);
      },
      { rootMargin: "550px" }
    );
    obs.observe(el);
    return () => obs.disconnect();
  }, [hasMore, loadingCards, fetchCards]);

  const stripLastTypingToken = (text: string): string => {
    const parts = text.split(/\s+/);
    parts.pop();
    return parts.join(" ").trim();
  };

  const addIncludeTag = useCallback((tag: string, kind: string) => {
    if (kind === "author") {
      setAuthorFilter(tag);
      return;
    }
    if (kind === "ratio") {
      setAspectRatio((cur) => (cur === tag ? "" : tag));
      return;
    }
    const clean = tag.trim().replace(/^#/, "").toLowerCase();
    if (!clean) return;
    setExcludeTags((prev) => prev.filter((t) => t !== clean));
    setIncludeTags((prev) => (prev.includes(clean) ? prev : [...prev, clean]));
  }, []);

  const addExcludeTag = useCallback((tag: string, kind: string) => {
    if (kind === "author" || kind === "ratio") return;
    const clean = tag.trim().replace(/^#/, "").toLowerCase();
    if (!clean) return;
    setIncludeTags((prev) => prev.filter((t) => t !== clean));
    setExcludeTags((prev) => (prev.includes(clean) ? prev : [...prev, clean]));
  }, []);

  const applySuggestion = (s: TagStat, forceExclude: boolean) => {
    const exclude = forceExclude || activeToken.isNeg;
    if (exclude) {
      addExcludeTag(s.tag, s.kind);
    } else {
      addIncludeTag(s.tag, s.kind);
    }
    const remaining = stripLastTypingToken(searchText);
    setSearchText(remaining);
    setCommittedQuery(remaining);
    setRemoteSuggestions([]);
    setShowSuggestions(false);
  };

  const commitFreeText = () => {
    setCommittedQuery(searchText.trim());
    setShowSuggestions(false);
  };

  const resetAllFilters = () => {
    setSearchText("");
    setCommittedQuery("");
    setIncludeTags([]);
    setExcludeTags([]);
    setAspectRatio("");
    setAuthorFilter("");
    setFavoritesOnly(false);
  };

  const handleSelectChannel = async (chat: SelectedChat) => {
    await api.selectChat(chat);
    const updatedCfg = await api.getConfig();
    setConfig(updatedCfg);
    setPickingChannel(false);
    if (window.location.hash === "#channels") {
      window.history.replaceState(null, "", window.location.pathname);
    }
    resetAllFilters();
    markedInSessionRef.current.clear();
    pendingSeenRef.current.clear();
    setSessionNewlyViewed(0);
    setViewedCount(0);
    setCatalogTags([]);
    api.startSync(true).catch(() => {});
    showToast(`Підключено: ${chat.title}`);
  };

  const handleToggleHideViewed = async () => {
    const nextUnseen = seenMode !== "unseen";
    setFavoritesOnly(false);
    setSeenMode(nextUnseen ? "unseen" : "all");
    if (config) {
      try {
        const saved = await api.updateConfig({
          ...config,
          hide_viewed: nextUnseen,
        });
        setConfig(saved);
      } catch {
        // ignore
      }
    }
  };

  const handleResetViewed = async () => {
    if (!chatId) return;
    pendingSeenRef.current.clear();
    markedInSessionRef.current.clear();
    if (flushTimerRef.current !== null) {
      window.clearTimeout(flushTimerRef.current);
      flushTimerRef.current = null;
    }
    try {
      const removed = await api.resetViewedMessages(chatId);
      setViewedCount(0);
      setSessionNewlyViewed(0);
      setItems((prev) => prev.map((it) => ({ ...it, is_viewed: false })));
      if (seenMode === "seen") {
        setSeenMode("all");
      } else {
        fetchCards(true);
      }
      showToast(`Скинуто переглянутих: ${removed.toLocaleString()}`);
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleToggleViewed = async (item: CardItem) => {
    try {
      const next = await api.setMessageViewed(
        item.chat_id,
        item.msg_id,
        !item.is_viewed
      );
      if (next) {
        markedInSessionRef.current.add(item.msg_id);
        setViewedCount((c) => c + 1);
      } else {
        markedInSessionRef.current.delete(item.msg_id);
        pendingSeenRef.current.delete(item.msg_id);
        setViewedCount((c) => Math.max(0, c - 1));
      }
      setItems((prev) =>
        prev.map((it) =>
          it.msg_id === item.msg_id ? { ...it, is_viewed: next } : it
        )
      );
      showToast(next ? "Позначено як переглянуте" : "Повернуто в нові");
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleToggleFavorite = async (item: CardItem) => {
    try {
      const nextFav = await api.toggleFavorite(item.chat_id, item.msg_id);
      setItems((prev) =>
        prev.map((it) =>
          it.msg_id === item.msg_id ? { ...it, is_favorite: nextFav } : it
        )
      );
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleBlockTag = async (tag: string) => {
    try {
      const updated = await api.blockTag(tag);
      setConfig(updated);
      showToast(`Тег «${tag}» заблоковано`);
    } catch (err) {
      showToast(String(err));
    }
  };

  if (booting || !config || !auth) {
    return (
      <div className="center-screen" style={{ alignItems: "center" }}>
        <Loader2 size={32} className="spin" color="var(--accent)" />
        <p style={{ color: "var(--text-muted)" }}>Запуск TgVault...</p>
      </div>
    );
  }

  if (!auth.authorized) {
    return (
      <LoginScreen
        initialApiId={config.api_id}
        initialApiHash={config.api_hash}
        initialNeedsPassword={auth.needs_password}
        initialPasswordHint={auth.password_hint}
        onAuthenticated={async (st) => {
          setAuth(st);
          setConfig(await api.getConfig());
        }}
      />
    );
  }

  if (!config.selected_chat || pickingChannel) {
    return (
      <ChannelPicker
        onSelect={handleSelectChannel}
        onBack={
          config.selected_chat
            ? () => closeOverlayViaBack(() => setPickingChannel(false))
            : undefined
        }
      />
    );
  }

  const hasActiveFilters =
    includeTags.length > 0 ||
    excludeTags.length > 0 ||
    Boolean(aspectRatio) ||
    Boolean(authorFilter) ||
    Boolean(committedQuery) ||
    favoritesOnly;

  const extraFilterCount = (aspectRatio ? 1 : 0) + (authorFilter ? 1 : 0);

  return (
    <div className="app-shell">
      {/* Sleek Glass Header */}
      <header className="topbar">
        <div className="topbar-row">
          <button
            className="brand-btn"
            onClick={openChannelPicker}
            title="Змінити канал"
          >
            <span className="brand-avatar">
              <Hash size={14} color="#ede9fe" />
              <span className={`sync-dot ${sync.running ? "active" : ""}`} />
            </span>
            <span className="brand-meta">
              <span className="brand-title">{config.selected_chat.title}</span>
              <span className="brand-sub">
                {sync.running
                  ? "Синхронізація..."
                  : `${sync.total_cached.toLocaleString()} артів`}
              </span>
            </span>
          </button>

          <div className="topbar-actions">
            <select
              className="chip-select"
              value={sort}
              onChange={(e) => setSort(e.target.value as typeof sort)}
              aria-label="Сортування"
            >
              <option value="newest">Нові</option>
              <option value="popular">Топ 🔥</option>
              <option value="oldest">Старі</option>
              <option value="random">Рандом</option>
            </select>

            <button
              className="icon-btn"
              onClick={cycleGridCols}
              title={`Сітка: ${gridCols} кол.`}
              aria-label="Змінити сітку"
            >
              {gridCols === 2 ? (
                <Grid2x2 size={16} />
              ) : gridCols === 3 ? (
                <Grid3x3 size={16} />
              ) : (
                <Rows2 size={16} />
              )}
            </button>

            <button
              className={`icon-btn ${sync.running ? "active" : ""}`}
              onClick={() => (sync.running ? api.stopSync() : api.startSync(true))}
              title={sync.running ? "Пауза синхронізації" : "Синхронізувати"}
              aria-label="Синхронізація"
            >
              {sync.running ? <Pause size={15} /> : <RefreshCw size={15} />}
            </button>
          </div>
        </div>

        {/* Search Bar + Rich Autocomplete */}
        <div className="search-wrap">
          <div className="search-row">
            <div className="search-box">
              <Search size={16} color="var(--text-dim)" />
              <input
                className="search-input"
                placeholder="Тег, #модель, -виключити, автор..."
                value={searchText}
                onFocus={() => {
                  setShowSuggestions(true);
                  if (chatId && catalogTags.length === 0) {
                    refreshCatalog(chatId);
                  }
                }}
                onBlur={() => setTimeout(() => setShowSuggestions(false), 180)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    commitFreeText();
                  }
                }}
                onChange={(e) => {
                  setSearchText(e.target.value);
                  setShowSuggestions(true);
                }}
              />
              {searchText && (
                <button
                  className="clear-inline-btn"
                  onClick={() => {
                    setSearchText("");
                    setCommittedQuery("");
                  }}
                  aria-label="Очистити"
                >
                  <X size={14} />
                </button>
              )}
            </div>

            <button
              className={`icon-btn ${showExtraFilters || extraFilterCount > 0 ? "active" : ""}`}
              style={{ height: 43, width: 43, borderRadius: 13 }}
              onClick={() => setShowExtraFilters((v) => !v)}
              title="Фільтри форматів"
              aria-label="Фільтри"
            >
              <SlidersHorizontal size={16} />
              {extraFilterCount > 0 && (
                <span className="icon-badge-dot">{extraFilterCount}</span>
              )}
            </button>
          </div>

          {showSuggestions &&
            (suggestions.length > 0 || searchText.trim().length > 0) && (
              <div className="autocomplete-menu">
                {suggestions.map((s) => (
                  <div key={`${s.kind}-${s.tag}`} className="autocomplete-row">
                    <button
                      className="autocomplete-main"
                      onMouseDown={(e) => {
                        e.preventDefault();
                        applySuggestion(s, false);
                      }}
                    >
                      <span className={`kind-badge kind-${s.kind}`}>
                        {kindBadgeLabel(s.kind)}
                      </span>
                      <span className="autocomplete-label">
                        {renderHighlightedTag(s.tag, s.kind, activeToken.clean)}
                      </span>
                      <span className="autocomplete-count">
                        {s.count.toLocaleString()}
                      </span>
                    </button>
                    {s.kind !== "author" && s.kind !== "ratio" && (
                      <button
                        className="ac-exclude-btn"
                        title="Виключити цей тег"
                        onMouseDown={(e) => {
                          e.preventDefault();
                          applySuggestion(s, true);
                        }}
                      >
                        <Minus size={15} />
                      </button>
                    )}
                  </div>
                ))}

                {searchText.trim().length > 0 && (
                  <button
                    className="ac-free-search"
                    onMouseDown={(e) => {
                      e.preventDefault();
                      commitFreeText();
                    }}
                  >
                    <Search size={14} />
                    <span>Шукати текст: «{searchText.trim()}»</span>
                  </button>
                )}
              </div>
            )}
        </div>

        {/* Active Filter Pills Bar */}
        {hasActiveFilters && (
          <div className="active-pills-bar">
            {committedQuery && (
              <button
                className="filter-pill text-pill"
                onClick={() => {
                  setCommittedQuery("");
                  setSearchText("");
                }}
              >
                «{committedQuery}» <X size={12} />
              </button>
            )}
            {authorFilter && (
              <button
                className="filter-pill author-pill"
                onClick={() => setAuthorFilter("")}
              >
                🎨 {authorFilter} <X size={12} />
              </button>
            )}
            {aspectRatio && (
              <button
                className="filter-pill ratio-pill"
                onClick={() => setAspectRatio("")}
              >
                📐 {aspectRatio} <X size={12} />
              </button>
            )}
            {includeTags.map((tag) => {
              const isHash = tagKindsMap.get(tag) === "hashtag";
              return (
                <button
                  key={`inc-${tag}`}
                  className={`filter-pill ${
                    isHash ? "include-hashtag" : "include-tag"
                  }`}
                  onClick={() =>
                    setIncludeTags((prev) => prev.filter((t) => t !== tag))
                  }
                >
                  {isHash ? `#${tag}` : `+ ${tag}`} <X size={12} />
                </button>
              );
            })}
            {excludeTags.map((tag) => (
              <button
                key={`exc-${tag}`}
                className="filter-pill exclude-tag"
                onClick={() =>
                  setExcludeTags((prev) => prev.filter((t) => t !== tag))
                }
              >
                − {tag} <X size={12} />
              </button>
            ))}
            <button className="filter-pill reset-pill" onClick={resetAllFilters}>
              Скинути
            </button>
          </div>
        )}

        {/* Quick Model Hashtags + Collapsible Ratios */}
        {showExtraFilters && (
          <div className="chips-strip">
            <span
              style={{
                fontSize: 11,
                color: "var(--text-dim)",
                flexShrink: 0,
                paddingRight: 2,
              }}
            >
              Формат:
            </span>
            {RATIOS.map((r) => (
              <button
                key={r}
                className={`chip ${aspectRatio === r ? "active" : ""}`}
                onClick={() => setAspectRatio((cur) => (cur === r ? "" : r))}
              >
                {r}
              </button>
            ))}
          </div>
        )}

        <div className="chips-strip">
          <button
            className={`chip seen-toggle ${seenMode === "unseen" && !favoritesOnly ? "active" : ""}`}
            onClick={handleToggleHideViewed}
            title="Показувати лише непереглянуті картинки"
          >
            <EyeOff size={12} />
            Без переглянутих
          </button>
          {(viewedCount > 0 || seenMode === "seen") && (
            <button
              className={`chip seen-toggle ${seenMode === "seen" && !favoritesOnly ? "active" : ""}`}
              onClick={() => {
                setFavoritesOnly(false);
                setSeenMode((m) => (m === "seen" ? "all" : "seen"));
              }}
              title="Показати лише переглянуті"
            >
              <Eye size={12} />
              Переглянуті ({viewedCount.toLocaleString()})
            </button>
          )}
          {config.blocklist_enabled && config.blocked_tags?.length > 0 && (
            <button
              className="chip blocked-chip"
              onClick={openSettings}
              title="Заблоковані теги"
            >
              <Ban size={12} />
              {config.blocked_tags.length}
            </button>
          )}
          {topHashtags.slice(0, 12).map((t) => {
            const active = includeTags.includes(t.tag);
            return (
              <button
                key={t.tag}
                className={`chip ${active ? "active" : ""}`}
                onClick={() =>
                  active
                    ? setIncludeTags((prev) => prev.filter((x) => x !== t.tag))
                    : addIncludeTag(t.tag, "hashtag")
                }
              >
                #{t.tag}
              </button>
            );
          })}
        </div>
      </header>

      {/* Auto-Update Banner */}
      {availableUpdate && (
        <div className="status-banner update">
          <CloudDownload size={16} color="#10b981" style={{ flexShrink: 0 }} />
          <span className="status-text">
            Доступна версія <b>v{availableUpdate.latest_version}</b>
          </span>
          <button
            className="pill-btn"
            style={{ background: "#059669" }}
            onClick={openSettings}
          >
            Оновити
          </button>
          <button onClick={() => setAvailableUpdate(null)} aria-label="Сховати">
            <X size={15} />
          </button>
        </div>
      )}

      {/* Live Sync Progress Banner */}
      {sync.running && (
        <div className="status-banner">
          <Loader2 size={15} className="spin" color="#a78bfa" style={{ flexShrink: 0 }} />
          <span className="status-text">{sync.detail || "Синхронізація..."}</span>
          <button className="pill-btn secondary" onClick={() => api.stopSync()}>
            Пауза
          </button>
        </div>
      )}

      {/* Results Meta */}
      <div className="results-meta">
        <span style={{ display: "inline-flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
          <span>
            {favoritesOnly
              ? "Обране: "
              : seenMode === "seen"
              ? "Переглянуті: "
              : seenMode === "unseen"
              ? "Нові: "
              : "Знайдено: "}
            <b style={{ color: "var(--text)" }}>
              {(total > 0 ? total : seenMode === "all" ? sync.total_cached : 0).toLocaleString()}
              {totalCapped ? "+" : ""}
            </b>
            {sync.total_cached > 0 && total > 0 && !totalCapped && seenMode === "all" && total !== sync.total_cached
              ? ` із ${sync.total_cached.toLocaleString()}`
              : ""}
          </span>
          {!favoritesOnly && seenMode === "unseen" && sessionNewlyViewed > 0 && (
            <button
              className="meta-action-pill"
              onClick={() => fetchCards(true)}
            >
              Прибрати переглянуті (+{sessionNewlyViewed})
            </button>
          )}
          {!favoritesOnly && seenMode === "seen" && viewedCount > 0 && (
            <button
              className="meta-action-pill"
              style={{
                background: "rgba(239,68,68,0.14)",
                borderColor: "rgba(239,68,68,0.42)",
                color: "#fca5a5",
              }}
              onClick={handleResetViewed}
            >
              <RotateCcw size={11} />
              Скинути переглянуті
            </button>
          )}
        </span>
        {catalogTags.length > 0 && (
          <button
            style={{ color: "#c4b5fd", fontWeight: 600 }}
            onClick={openTagsExplorer}
          >
            Усі теги ({catalogTags.length.toLocaleString()}) →
          </button>
        )}
      </div>

      {/* Card Grid */}
      {items.length === 0 && !loadingCards ? (
        <div className="empty-state">
          <Search size={36} color="var(--text-dim)" />
          <div style={{ maxWidth: 280 }}>
            {sync.total_cached === 0
              ? "Повідомлень ще немає в кеші. Натисніть синхронізацію!"
              : favoritesOnly
              ? "В обраному поки немає артів. Тисніть ❤️ на картках!"
              : seenMode === "unseen" && viewedCount > 0
              ? "Усі картинки за цим запитом уже переглянуто!"
              : seenMode === "seen"
              ? "Переглянутих картинок ще немає."
              : "Нічого не знайдено за цими фільтрами."}
          </div>
          {seenMode === "unseen" && viewedCount > 0 && !favoritesOnly && (
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap", justifyContent: "center" }}>
              <button
                className="primary-btn"
                style={{ width: "auto", padding: "0 18px", height: 42 }}
                onClick={handleResetViewed}
              >
                <RotateCcw size={15} /> Скинути переглянуті
              </button>
              <button
                className="secondary-btn"
                style={{ width: "auto", padding: "0 18px" }}
                onClick={handleToggleHideViewed}
              >
                Показати всі
              </button>
            </div>
          )}
          {sync.total_cached === 0 && !sync.running && (
            <button
              className="primary-btn"
              style={{ width: "auto", padding: "0 22px" }}
              onClick={() => api.startSync(true)}
            >
              Почати синхронізацію
            </button>
          )}
          {hasActiveFilters && sync.total_cached > 0 && (
            <button
              className="secondary-btn"
              style={{ width: "auto", padding: "0 20px" }}
              onClick={resetAllFilters}
            >
              Скинути фільтри
            </button>
          )}
        </div>
      ) : (
        <main className={`card-grid cols-${gridCols}`}>
          {items.map((item, idx) => (
            <ArtCard
              key={`${item.chat_id}-${item.msg_id}`}
              item={item}
              gridCols={gridCols}
              priority={idx < 8}
              showViewedBadge={seenMode === "all" && !favoritesOnly}
              autoMarkViewed={Boolean(config.auto_mark_viewed) && !favoritesOnly}
              onSeen={queueViewed}
              onOpen={() => openDetail(idx)}
              onToggleFavorite={(e) => {
                e.stopPropagation();
                handleToggleFavorite(item);
              }}
            />
          ))}
        </main>
      )}

      {/* Infinite scroll sentinel */}
      <div
        ref={loadMoreRef}
        style={{ height: 42, display: "flex", justifyContent: "center", alignItems: "center" }}
      >
        {loadingCards && <Loader2 size={22} className="spin" color="var(--accent)" />}
      </div>

      {/* Ergonomic Bottom Navigation Bar */}
      <nav className="bottom-nav" aria-label="Навігація">
        <button
          className={`nav-item ${!favoritesOnly && !showTagsExplorer && !showSettings ? "active" : ""}`}
          onClick={() => {
            setFavoritesOnly(false);
            if (showTagsExplorer || showSettings) {
              closeOverlayViaBack(() => {
                setShowTagsExplorer(false);
                setShowSettings(false);
              });
            }
          }}
        >
          <span className="nav-icon-wrap">
            <LayoutGrid size={19} />
          </span>
          <span>Галерея</span>
        </button>

        <button
          className={`nav-item ${showTagsExplorer ? "active" : ""}`}
          onClick={openTagsExplorer}
        >
          <span className="nav-icon-wrap">
            <Compass size={19} />
            {includeTags.length + excludeTags.length > 0 && (
              <span className="nav-count-badge">
                {includeTags.length + excludeTags.length}
              </span>
            )}
          </span>
          <span>Теги</span>
        </button>

        <button
          className={`nav-item fav ${favoritesOnly && !showTagsExplorer && !showSettings ? "active" : ""}`}
          onClick={() => {
            setFavoritesOnly((v) => !v);
            if (showTagsExplorer || showSettings) {
              closeOverlayViaBack(() => {
                setShowTagsExplorer(false);
                setShowSettings(false);
              });
            }
          }}
        >
          <span className="nav-icon-wrap">
            <Heart
              size={19}
              fill={favoritesOnly ? "#f43f5e" : "none"}
            />
          </span>
          <span>Обране</span>
        </button>

        <button
          className={`nav-item ${showSettings ? "active" : ""}`}
          onClick={openSettings}
        >
          <span className="nav-icon-wrap">
            <Settings size={19} />
            {(availableUpdate || sync.running) && (
              <span className={`nav-dot ${sync.running && !availableUpdate ? "syncing" : ""}`} />
            )}
          </span>
          <span>Меню</span>
        </button>
      </nav>

      {/* Tags & Authors Explorer Sheet */}
      {showTagsExplorer && (
        <TagsExplorerSheet
          chatId={chatId!}
          catalogTags={catalogTags}
          includeTags={includeTags}
          excludeTags={excludeTags}
          blockedTags={config.blocked_tags ?? []}
          activeAuthor={authorFilter}
          activeRatio={aspectRatio}
          onIncludeTag={addIncludeTag}
          onExcludeTag={addExcludeTag}
          onRemoveIncludeTag={(tag) =>
            setIncludeTags((prev) => prev.filter((t) => t !== tag))
          }
          onRemoveExcludeTag={(tag) =>
            setExcludeTags((prev) => prev.filter((t) => t !== tag))
          }
          onBlockTag={handleBlockTag}
          onClose={() => closeOverlayViaBack(() => setShowTagsExplorer(false))}
        />
      )}

      {/* Fullscreen Card Detail */}
      {detailIndex !== null && (
        <CardDetailModal
          items={items}
          index={detailIndex}
          onClose={() => closeOverlayViaBack(() => setDetailIndex(null))}
          onNavigate={(idx) => {
            setDetailIndex(idx);
            const target = items[idx];
            if (target && !target.is_viewed) queueViewed(target.msg_id);
            if (idx >= items.length - 5 && hasMore && !loadingCards) {
              fetchCards(false);
            }
          }}
          onToggleFavorite={handleToggleFavorite}
          onToggleViewed={handleToggleViewed}
          onIncludeTag={addIncludeTag}
          onExcludeTag={addExcludeTag}
          onBlockTag={handleBlockTag}
          onFilterAuthor={(a) => setAuthorFilter(a)}
          onOpenFullscreen={openFullscreen}
          onToast={showToast}
        />
      )}

      {/* Native-Grade Immersive Fullscreen Image Viewer */}
      {fullscreenOpen && detailIndex !== null && (
        <FullscreenImageViewer
          items={items}
          index={detailIndex}
          onClose={() => closeOverlayViaBack(() => setFullscreenOpen(false))}
          onNavigate={(idx) => {
            setDetailIndex(idx);
            const target = items[idx];
            if (target && !target.is_viewed) queueViewed(target.msg_id);
            if (idx >= items.length - 5 && hasMore && !loadingCards) {
              fetchCards(false);
            }
          }}
          onToggleFavorite={handleToggleFavorite}
          onToast={showToast}
        />
      )}

      {/* Settings Sheet */}
      {showSettings && (
        <SettingsModal
          config={config}
          auth={auth}
          sync={sync}
          catalogTags={catalogTags}
          viewedCount={viewedCount}
          onConfigChange={(nextCfg) => {
            setConfig(nextCfg);
            if (nextCfg.hide_viewed !== config.hide_viewed) {
              setSeenMode(nextCfg.hide_viewed ? "unseen" : "all");
            }
          }}
          onOpenViewed={() => {
            setFavoritesOnly(false);
            setSeenMode("seen");
            closeOverlayViaBack(() => setShowSettings(false));
          }}
          onResetViewed={handleResetViewed}
          onChangeChannel={() => {
            setShowSettings(false);
            openChannelPicker();
          }}
          onLogout={async () => {
            await api.logout();
            setShowSettings(false);
            if (window.location.hash) {
              window.history.replaceState(null, "", window.location.pathname);
            }
            setAuth(await api.authStatus());
          }}
          onClose={() => closeOverlayViaBack(() => setShowSettings(false))}
          onToast={showToast}
        />
      )}

      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}
