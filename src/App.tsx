import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  Ban,
  CloudDownload,
  Flame,
  Hash,
  Heart,
  Loader2,
  Pause,
  RefreshCw,
  Search,
  Settings,
  SlidersHorizontal,
  X,
} from "lucide-react";
import { api, cardImageUrl } from "./api";
import { CardDetailModal } from "./components/CardDetailModal";
import { ChannelPicker } from "./components/ChannelPicker";
import { LoginScreen } from "./components/LoginScreen";
import { SettingsModal } from "./components/SettingsModal";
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

const ArtCard: React.FC<{
  item: CardItem;
  onOpen: () => void;
  onToggleFavorite: (e: React.MouseEvent) => void;
}> = React.memo(({ item, onOpen, onToggleFavorite }) => {
  const [loaded, setLoaded] = useState(false);
  const isLandscape =
    item.aspect_ratio === "16x9" ||
    item.aspect_ratio === "3x2" ||
    item.aspect_ratio === "4x3" ||
    (item.photo_width !== null &&
      item.photo_height !== null &&
      item.photo_width > item.photo_height * 1.15);

  const visibleTags = item.hashtags.filter((h) => h !== item.aspect_ratio).slice(0, 3);

  return (
    <div className="art-card" onClick={onOpen} role="button" tabIndex={0}>
      <div className={`art-media-box ${isLandscape ? "landscape" : ""}`}>
        {item.stripped_preview_b64 && (
          <img
            src={item.stripped_preview_b64}
            alt=""
            className="art-blur-bg"
            aria-hidden="true"
          />
        )}
        <img
          src={cardImageUrl(item.chat_id, item.msg_id, "thumb")}
          alt=""
          loading="lazy"
          decoding="async"
          className={`art-thumb ${loaded ? "loaded" : ""}`}
          onLoad={() => setLoaded(true)}
        />
        <div className="card-badges-top">
          {item.aspect_ratio ? <span className="ratio-badge">{item.aspect_ratio}</span> : <span />}
          <button
            className={`card-fav-btn ${item.is_favorite ? "is-fav" : ""}`}
            onClick={onToggleFavorite}
            aria-label="Обране"
          >
            <Heart size={14} fill={item.is_favorite ? "#ec4899" : "none"} />
          </button>
        </div>
      </div>

      <div className="card-body">
        {visibleTags.length > 0 && (
          <div className="card-tags-row">
            {visibleTags.map((t) => (
              <span key={t} className="mini-tag">
                #{t}
              </span>
            ))}
          </div>
        )}

        {item.prompt_raw && (
          <div className="card-prompt-preview">{item.prompt_raw}</div>
        )}

        <div className="card-footer-row">
          <span className="card-author">
            {item.author ? `🎨 ${item.author}` : `#${item.msg_id}`}
          </span>
          {item.reactions_count > 0 && (
            <span className="card-reactions">
              <Flame size={12} />
              {item.reactions_count}
            </span>
          )}
        </div>
      </div>
    </div>
  );
});

export default function App() {
  const [booting, setBooting] = useState(true);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [auth, setAuth] = useState<AuthStatus | null>(null);
  const [pickingChannel, setPickingChannel] = useState(false);
  const [showSettings, setShowSettings] = useState(false);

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

  // Search & filters
  const [searchText, setSearchText] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [selectedHashtags, setSelectedHashtags] = useState<string[]>([]);
  const [aspectRatio, setAspectRatio] = useState<string>("");
  const [authorFilter, setAuthorFilter] = useState<string>("");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [sort, setSort] = useState<"newest" | "oldest" | "popular" | "random">("newest");
  const [showExtraFilters, setShowExtraFilters] = useState(false);

  // Autocomplete & Top Tags
  const [topHashtags, setTopHashtags] = useState<TagStat[]>([]);
  const [suggestions, setSuggestions] = useState<TagStat[]>([]);
  const [showSuggestions, setShowSuggestions] = useState(false);

  // Results & pagination
  const [items, setItems] = useState<CardItem[]>([]);
  const [total, setTotal] = useState(0);
  const [hasMore, setHasMore] = useState(false);
  const [loadingCards, setLoadingCards] = useState(false);
  const [detailIndex, setDetailIndex] = useState<number | null>(null);

  // Android system Back button / swipe-back support via History API + hash fragments
  const overlayRef = useRef({
    detail: false,
    settings: false,
    channel: false,
    hasChat: false,
  });
  overlayRef.current = {
    detail: detailIndex !== null,
    settings: showSettings,
    channel: pickingChannel,
    hasChat: Boolean(config?.selected_chat),
  };

  const openSettings = useCallback(() => {
    setShowSettings(true);
    if (window.location.hash !== "#settings") {
      window.history.pushState({ overlay: "settings" }, "", "#settings");
    }
  }, []);

  const openDetail = useCallback((idx: number) => {
    setDetailIndex(idx);
    if (window.location.hash !== "#detail") {
      window.history.pushState({ overlay: "detail" }, "", "#detail");
    }
  }, []);

  const openChannelPicker = useCallback(() => {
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
      if (cur.detail && hash !== "#detail") {
        setDetailIndex(null);
      }
      if (cur.settings && hash !== "#settings") {
        setShowSettings(false);
      }
      if (cur.channel && cur.hasChat && hash !== "#channels") {
        setPickingChannel(false);
      }
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  // Updates & Toast
  const [availableUpdate, setAvailableUpdate] = useState<UpdateInfo | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const loadMoreRef = useRef<HTMLDivElement | null>(null);
  const offsetRef = useRef(0);
  const lastSyncRefreshRef = useRef(0);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 2600);
    return () => clearTimeout(t);
  }, [toast]);

  // Instant local-first boot (opens cached gallery in <200ms without waiting for Telegram network)
  useEffect(() => {
    (async () => {
      try {
        const [cfg, localAuth, syncSt] = await Promise.all([
          api.getConfig(),
          api.authStatus(true),
          api.getSyncStatus(),
        ]);
        setConfig(cfg);
        setAuth(localAuth);
        setSync(syncSt);
        setBooting(false);

        // Verify live Telegram session & profile in background
        api
          .authStatus(false)
          .then((liveAuth) => {
            setAuth(liveAuth);
            if (liveAuth.authorized && cfg.selected_chat && cfg.auto_sync_on_start) {
              api.startSync(true).catch(() => {});
            }
          })
          .catch(() => {});

        if (cfg.auto_check_updates) {
          api
            .checkForUpdates()
            .then((u) => {
              if (u.update_available) setAvailableUpdate(u);
            })
            .catch(() => {});
        }
      } finally {
        setBooting(false);
      }
    })();
  }, []);

  // Debounce full-gallery search slightly so typing to pick an autocomplete tag stays silky smooth
  useEffect(() => {
    const t = setTimeout(() => setDebouncedQuery(searchText), 380);
    return () => clearTimeout(t);
  }, [searchText]);

  const chatId = config?.selected_chat?.id ?? null;
  const blockedKey =
    config?.blocklist_enabled && config?.blocked_tags?.length
      ? config.blocked_tags.join("|")
      : "";

  const fetchCards = useCallback(
    async (reset: boolean) => {
      if (!chatId) return;
      const nextOffset = reset ? 0 : offsetRef.current;
      setLoadingCards(true);
      try {
        const res = await api.searchCards({
          chat_id: chatId,
          query: debouncedQuery.trim() || undefined,
          hashtags: selectedHashtags.length > 0 ? selectedHashtags : undefined,
          aspect_ratio: aspectRatio || undefined,
          author: authorFilter || undefined,
          favorites_only: favoritesOnly || undefined,
          sort,
          limit: 24,
          offset: nextOffset,
        });
        if (reset) {
          setItems(res.items);
          setTotal(res.total);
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
        setLoadingCards(false);
      }
    },
    [chatId, blockedKey, debouncedQuery, selectedHashtags, aspectRatio, authorFilter, favoritesOnly, sort]
  );

  // Trigger fresh search whenever filters change
  useEffect(() => {
    if (chatId) {
      fetchCards(true);
      api
        .getTopTags(chatId, "hashtag", undefined, 25)
        .then(setTopHashtags)
        .catch(() => {});
    }
  }, [chatId, fetchCards]);

  const itemsCountRef = useRef(0);
  itemsCountRef.current = items.length;

  // Listen to live Rust sync events without wiping user's scroll position mid-browse
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    api
      .onSyncProgress((progress) => {
        setSync(progress);
        const now = Date.now();
        if (progress.chat_id !== chatId) return;

        // Immediately populate empty gallery as soon as first posts arrive, or refresh when sync finishes
        if (
          !progress.running ||
          (itemsCountRef.current === 0 && progress.total_cached > 0 && now - lastSyncRefreshRef.current > 800)
        ) {
          lastSyncRefreshRef.current = now;
          fetchCards(true);
          api
            .getTopTags(chatId, "hashtag", undefined, 25)
            .then(setTopHashtags)
            .catch(() => {});
        } else if (now - lastSyncRefreshRef.current > 8000) {
          // Quietly refresh tag counts every 8s without disturbing scroll position
          lastSyncRefreshRef.current = now;
          api
            .getTopTags(chatId, "hashtag", undefined, 25)
            .then(setTopHashtags)
            .catch(() => {});
        }
      })
      .then((u) => {
        unlisten = u;
      });
    return () => {
      if (unlisten) unlisten();
    };
  }, [chatId, fetchCards]);

  const acReqRef = useRef(0);

  // Instant in-memory tag autocomplete based on last word in search bar
  useEffect(() => {
    if (!chatId || !showSuggestions) {
      setSuggestions([]);
      return;
    }
    const parts = searchText.split(/\s+/);
    const last = (parts[parts.length - 1] ?? "").replace(/^-/, "");
    const isHash = last.startsWith("#");
    const prefix = last.replace(/^#/, "");
    if ((!isHash && prefix.length < 2) || (isHash && prefix.length < 1)) {
      setSuggestions([]);
      return;
    }
    const kind = isHash ? "hashtag" : "all";
    const reqId = ++acReqRef.current;
    const timer = setTimeout(() => {
      api
        .getTopTags(chatId, kind, prefix, 12)
        .then((res) => {
          if (acReqRef.current === reqId) {
            setSuggestions(res);
          }
        })
        .catch(() => {});
    }, 30);
    return () => clearTimeout(timer);
  }, [chatId, searchText, showSuggestions]);

  // Infinite scroll sentinel
  useEffect(() => {
    const el = loadMoreRef.current;
    if (!el || !hasMore || loadingCards) return;
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries[0].isIntersecting) {
          fetchCards(false);
        }
      },
      { rootMargin: "500px" }
    );
    obs.observe(el);
    return () => obs.disconnect();
  }, [hasMore, loadingCards, fetchCards]);

  const applySuggestion = (s: TagStat) => {
    const parts = searchText.split(/\s+/);
    const last = parts[parts.length - 1] ?? "";
    const neg = last.startsWith("-") ? "-" : "";
    let replacement: string;
    if (s.kind === "hashtag") {
      replacement = `${neg}#${s.tag}`;
    } else if (s.kind === "author") {
      replacement = `author:${s.tag}`;
    } else {
      replacement = s.tag.includes(" ") ? `${neg}"${s.tag}"` : `${neg}${s.tag}`;
    }
    parts[parts.length - 1] = replacement;
    const nextText = parts.join(" ") + " ";
    setSearchText(nextText);
    setDebouncedQuery(nextText);
    setShowSuggestions(false);
  };

  const handleSelectChannel = async (chat: SelectedChat) => {
    await api.selectChat(chat);
    const updatedCfg = await api.getConfig();
    setConfig(updatedCfg);
    setPickingChannel(false);
    if (window.location.hash === "#channels") {
      window.history.replaceState(null, "", window.location.pathname);
    }
    setSelectedHashtags([]);
    setAspectRatio("");
    setAuthorFilter("");
    setSearchText("");
    api.startSync(true).catch(() => {});
    showToast(`Підключено: ${chat.title}`);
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

  const addSearchToken = (token: string) => {
    setSearchText((prev) => {
      const trimmed = prev.trim();
      if (trimmed.includes(token)) return trimmed;
      return trimmed ? `${trimmed} ${token}` : token;
    });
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

  const toggleHashtag = (tag: string) => {
    setSelectedHashtags((prev) =>
      prev.includes(tag) ? prev.filter((t) => t !== tag) : [...prev, tag]
    );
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

  return (
    <div className="app-shell">
      {/* Sticky Header */}
      <header className="topbar">
        <div className="topbar-row">
          <button
            className="brand-btn"
            onClick={openChannelPicker}
            title="Змінити канал"
          >
            <Hash size={15} color="#a78bfa" style={{ flexShrink: 0 }} />
            <span className="brand-title">{config.selected_chat.title}</span>
          </button>

          <div className="topbar-actions">
            <button
              className={`icon-btn ${sync.running ? "active" : ""}`}
              onClick={() => (sync.running ? api.stopSync() : api.startSync(true))}
              title={sync.running ? "Пауза синхронізації" : "Синхронізувати"}
            >
              {sync.running ? (
                <Pause size={16} />
              ) : (
                <RefreshCw size={16} />
              )}
            </button>
            <button
              className={`icon-btn ${showExtraFilters ? "active" : ""}`}
              onClick={() => setShowExtraFilters((v) => !v)}
              title="Фільтри"
            >
              <SlidersHorizontal size={16} />
            </button>
            <button
              className="icon-btn"
              onClick={openSettings}
              title="Налаштування"
            >
              <Settings size={17} />
            </button>
          </div>
        </div>

        {/* Search Input with Autocomplete */}
        <div className="search-wrap">
          <div className="search-box">
            <Search size={16} color="var(--text-dim)" />
            <input
              className="search-input"
              placeholder="Пошук тегів: 1girl #nekoxl -nsfw author:Leaf..."
              value={searchText}
              onFocus={() => setShowSuggestions(true)}
              onBlur={() => setTimeout(() => setShowSuggestions(false), 180)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  setDebouncedQuery(searchText);
                  setShowSuggestions(false);
                }
              }}
              onChange={(e) => setSearchText(e.target.value)}
            />
            {searchText && (
              <button
                onClick={() => setSearchText("")}
                style={{ padding: 4, color: "var(--text-muted)" }}
                aria-label="Очистити"
              >
                <X size={16} />
              </button>
            )}
          </div>

          {showSuggestions && suggestions.length > 0 && (
            <div className="autocomplete-menu">
              {suggestions.map((s) => (
                <button
                  key={`${s.kind}-${s.tag}`}
                  className="autocomplete-item"
                  onMouseDown={(e) => {
                    e.preventDefault();
                    applySuggestion(s);
                  }}
                >
                  <span style={{ display: "inline-flex", alignItems: "center" }}>
                    <span className="autocomplete-kind">{s.kind}</span>
                    <span>
                      {s.kind === "hashtag" ? `#${s.tag}` : s.tag}
                    </span>
                  </span>
                  <span className="autocomplete-count">{s.count.toLocaleString()}</span>
                </button>
              ))}
            </div>
          )}
        </div>

        {/* Quick Filter Chips Strip */}
        <div className="chips-strip">
          <select
            className="chip-select"
            value={sort}
            onChange={(e) => setSort(e.target.value as typeof sort)}
          >
            <option value="newest">Нові</option>
            <option value="popular">Популярні 🔥</option>
            <option value="oldest">Старі</option>
            <option value="random">Рандом 🎲</option>
          </select>

          <button
            className={`chip fav ${favoritesOnly ? "active" : ""}`}
            onClick={() => setFavoritesOnly((v) => !v)}
          >
            <Heart size={13} fill={favoritesOnly ? "#ec4899" : "none"} />
            Обране
          </button>

          {config.blocklist_enabled && config.blocked_tags?.length > 0 && (
            <button
              className="chip"
              style={{
                background: "rgba(239,68,68,0.14)",
                borderColor: "rgba(239,68,68,0.38)",
                color: "#fca5a5",
              }}
              onClick={openSettings}
              title="Заблоковані теги"
            >
              <Ban size={12} />
              {config.blocked_tags.length}
            </button>
          )}

          {authorFilter && (
            <button className="chip active" onClick={() => setAuthorFilter("")}>
              🎨 {authorFilter} <X size={12} />
            </button>
          )}

          {topHashtags.slice(0, 14).map((t) => (
            <button
              key={t.tag}
              className={`chip ${selectedHashtags.includes(t.tag) ? "active" : ""}`}
              onClick={() => toggleHashtag(t.tag)}
            >
              #{t.tag}
              <span style={{ opacity: 0.55, fontSize: 11 }}>{t.count}</span>
            </button>
          ))}
        </div>

        {showExtraFilters && (
          <div className="chips-strip" style={{ paddingTop: 4 }}>
            <span style={{ fontSize: 11.5, color: "var(--text-dim)", flexShrink: 0 }}>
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
      </header>

      {/* Auto-Update Available Banner */}
      {availableUpdate && (
        <div className="status-banner update">
          <CloudDownload size={16} color="#22c55e" style={{ flexShrink: 0 }} />
          <span className="status-text">
            Доступна версія <b>v{availableUpdate.latest_version}</b>
          </span>
          <button
            className="pill-btn"
            style={{ background: "#16a34a" }}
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

      {/* Results Count */}
      <div className="results-meta">
        <span>
          Знайдено: <b style={{ color: "var(--text)" }}>{total.toLocaleString()}</b>
          {sync.total_cached > 0 && total !== sync.total_cached
            ? ` із ${sync.total_cached.toLocaleString()}`
            : ""}
        </span>
        {(selectedHashtags.length > 0 || aspectRatio || authorFilter || favoritesOnly || searchText) && (
          <button
            style={{ color: "#c4b5fd", fontWeight: 600 }}
            onClick={() => {
              setSearchText("");
              setSelectedHashtags([]);
              setAspectRatio("");
              setAuthorFilter("");
              setFavoritesOnly(false);
            }}
          >
            Скинути фільтри
          </button>
        )}
      </div>

      {/* Card Grid */}
      {items.length === 0 && !loadingCards ? (
        <div className="empty-state">
          <Search size={34} color="var(--text-dim)" />
          <div>
            {sync.total_cached === 0
              ? "Повідомлень ще немає в кеші. Натисніть синхронізацію!"
              : "Нічого не знайдено за цим запитом."}
          </div>
          {sync.total_cached === 0 && !sync.running && (
            <button
              className="primary-btn"
              style={{ width: "auto", padding: "0 22px" }}
              onClick={() => api.startSync(true)}
            >
              Почати синхронізацію
            </button>
          )}
        </div>
      ) : (
        <main className="card-grid">
          {items.map((item, idx) => (
            <ArtCard
              key={`${item.chat_id}-${item.msg_id}`}
              item={item}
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
      <div ref={loadMoreRef} style={{ height: 40, display: "flex", justifyContent: "center", alignItems: "center" }}>
        {loadingCards && <Loader2 size={22} className="spin" color="var(--accent)" />}
      </div>

      {/* Fullscreen Card Detail */}
      {detailIndex !== null && (
        <CardDetailModal
          items={items}
          index={detailIndex}
          onClose={() => closeOverlayViaBack(() => setDetailIndex(null))}
          onNavigate={(idx) => {
            setDetailIndex(idx);
            if (idx >= items.length - 5 && hasMore && !loadingCards) {
              fetchCards(false);
            }
          }}
          onToggleFavorite={handleToggleFavorite}
          onAddFilterToken={addSearchToken}
          onBlockTag={handleBlockTag}
          onFilterAuthor={(a) => setAuthorFilter(a)}
          onToast={showToast}
        />
      )}

      {/* Settings Sheet */}
      {showSettings && (
        <SettingsModal
          config={config}
          auth={auth}
          sync={sync}
          onConfigChange={setConfig}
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
