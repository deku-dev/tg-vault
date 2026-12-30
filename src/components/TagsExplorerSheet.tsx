import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  Ban,
  Compass,
  Minus,
  Plus,
  Search,
  X,
} from "lucide-react";
import { api } from "../api";
import type { TagStat } from "../types";

type CategoryTab = "all" | "hashtag" | "prompt" | "author" | "ratio";

const TABS: { id: CategoryTab; label: string }[] = [
  { id: "all", label: "Усі" },
  { id: "hashtag", label: "Моделі / #" },
  { id: "prompt", label: "Промпт-теги" },
  { id: "author", label: "Автори" },
  { id: "ratio", label: "Формати" },
];

interface Props {
  chatId: number;
  catalogTags: TagStat[];
  includeTags: string[];
  excludeTags: string[];
  blockedTags: string[];
  activeAuthor: string;
  activeRatio: string;
  onIncludeTag: (tag: string, kind: string) => void;
  onExcludeTag: (tag: string, kind: string) => void;
  onRemoveIncludeTag: (tag: string) => void;
  onRemoveExcludeTag: (tag: string) => void;
  onBlockTag: (tag: string) => void;
  onClose: () => void;
}

export function matchTagsLocal(
  catalog: TagStat[],
  rawPrefix: string,
  kind: string,
  limit: number,
  excludedSet?: Set<string>
): TagStat[] {
  const p = rawPrefix.trim().replace(/^[@#]+/, "").toLowerCase();
  const kindFilter = kind && kind !== "all" ? kind : null;

  if (!p) {
    const out: TagStat[] = [];
    for (let i = 0; i < catalog.length && out.length < limit; i++) {
      const t = catalog[i];
      if (kindFilter && t.kind !== kindFilter) continue;
      if (excludedSet && excludedSet.has(t.tag)) continue;
      out.push(t);
    }
    return out;
  }

  const prefixHits: TagStat[] = [];
  const wordHits: TagStat[] = [];
  const subHits: TagStat[] = [];

  for (let i = 0; i < catalog.length; i++) {
    const t = catalog[i];
    if (kindFilter && t.kind !== kindFilter) continue;
    if (excludedSet && excludedSet.has(t.tag)) continue;

    const clean = t.tag.startsWith("@") ? t.tag.slice(1) : t.tag;
    if (t.tag.startsWith(p) || clean.startsWith(p)) {
      prefixHits.push(t);
      if (prefixHits.length >= limit) break;
    } else if (wordHits.length < limit) {
      const parts = t.tag.split(/[^a-z0-9а-яёіїєґ]+/i);
      let matchedWord = false;
      for (let j = 0; j < parts.length; j++) {
        if (parts[j] && parts[j].startsWith(p)) {
          matchedWord = true;
          break;
        }
      }
      if (matchedWord) {
        wordHits.push(t);
      } else if (wordHits.length + subHits.length < limit && t.tag.includes(p)) {
        subHits.push(t);
      }
    }
  }

  const merged = [...prefixHits];
  for (let i = 0; i < wordHits.length && merged.length < limit; i++) {
    merged.push(wordHits[i]);
  }
  for (let i = 0; i < subHits.length && merged.length < limit; i++) {
    merged.push(subHits[i]);
  }
  return merged;
}

export function kindBadgeLabel(kind: string): string {
  switch (kind) {
    case "hashtag":
      return "#";
    case "author":
      return "🎨";
    case "ratio":
      return "📐";
    default:
      return "ТЕГ";
  }
}

export function formatTagName(tag: string, kind: string): string {
  if (kind === "hashtag") return `#${tag}`;
  return tag;
}

export const TagsExplorerSheet: React.FC<Props> = ({
  chatId,
  catalogTags,
  includeTags,
  excludeTags,
  blockedTags,
  activeAuthor,
  activeRatio,
  onIncludeTag,
  onExcludeTag,
  onRemoveIncludeTag,
  onRemoveExcludeTag,
  onBlockTag,
  onClose,
}) => {
  const [tab, setTab] = useState<CategoryTab>("all");
  const [filterText, setFilterText] = useState("");
  const [remoteHits, setRemoteHits] = useState<TagStat[]>([]);
  const reqIdRef = useRef(0);

  const blockedSet = useMemo(() => new Set(blockedTags), [blockedTags]);
  const includeSet = useMemo(() => new Set(includeTags), [includeTags]);
  const excludeSet = useMemo(() => new Set(excludeTags), [excludeTags]);

  const localHits = useMemo(
    () => matchTagsLocal(catalogTags, filterText, tab, 120),
    [catalogTags, filterText, tab]
  );

  // Fetch long-tail matches from Rust 60k-tag RAM cache when local hits are sparse
  useEffect(() => {
    const p = filterText.trim().replace(/^[@#]+/, "");
    if (p.length < 2 || localHits.length >= 20) {
      setRemoteHits([]);
      return;
    }
    const id = ++reqIdRef.current;
    const t = setTimeout(() => {
      api
        .getTopTags(chatId, tab, p, 60)
        .then((res) => {
          if (reqIdRef.current === id) setRemoteHits(res);
        })
        .catch(() => {});
    }, 30);
    return () => clearTimeout(t);
  }, [chatId, tab, filterText, localHits.length]);

  const displayList = useMemo(() => {
    if (remoteHits.length === 0) return localHits;
    const seen = new Set(localHits.map((x) => `${x.kind}:${x.tag}`));
    const merged = [...localHits];
    for (const r of remoteHits) {
      const key = `${r.kind}:${r.tag}`;
      if (!seen.has(key)) {
        seen.add(key);
        merged.push(r);
      }
    }
    return merged.slice(0, 150);
  }, [localHits, remoteHits]);

  const maxCount = useMemo(
    () => displayList.reduce((acc, t) => Math.max(acc, t.count), 1),
    [displayList]
  );

  const activeCount =
    includeTags.length +
    excludeTags.length +
    (activeAuthor ? 1 : 0) +
    (activeRatio ? 1 : 0);

  return (
    <div className="modal-backdrop sheet-enter">
      <div className="detail-topbar glass-header">
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <button className="icon-btn" onClick={onClose} aria-label="Назад">
            <ArrowLeft size={18} />
          </button>
          <div style={{ display: "flex", flexDirection: "column" }}>
            <span style={{ fontWeight: 700, fontSize: 16, lineHeight: 1.15 }}>
              Каталог тегів
            </span>
            <span style={{ fontSize: 11.5, color: "var(--text-dim)" }}>
              {catalogTags.length.toLocaleString()} популярних у пам&apos;яті
            </span>
          </div>
        </div>
        {activeCount > 0 && (
          <button className="pill-btn" onClick={onClose}>
            Показати ({activeCount})
          </button>
        )}
      </div>

      <div className="explorer-body">
        <div className="search-box explorer-search">
          <Search size={16} color="var(--text-dim)" />
          <input
            className="search-input"
            placeholder="Миттєвий фільтр тегів, авторів, моделей..."
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            autoFocus={false}
          />
          {filterText && (
            <button
              className="clear-inline-btn"
              onClick={() => setFilterText("")}
              aria-label="Очистити"
            >
              <X size={16} />
            </button>
          )}
        </div>

        <div className="segmented-tabs">
          {TABS.map((t) => (
            <button
              key={t.id}
              className={`seg-tab ${tab === t.id ? "active" : ""}`}
              onClick={() => setTab(t.id)}
            >
              {t.label}
            </button>
          ))}
        </div>

        {displayList.length === 0 ? (
          <div className="empty-state" style={{ paddingTop: 64 }}>
            <Compass size={34} color="var(--text-dim)" />
            <span>Тегів за запитом «{filterText}» не знайдено.</span>
          </div>
        ) : (
          <div className="explorer-list">
            {displayList.map((t) => {
              const isAuthorActive =
                t.kind === "author" &&
                activeAuthor.toLowerCase() === t.tag.toLowerCase();
              const isRatioActive =
                t.kind === "ratio" &&
                activeRatio.toLowerCase() === t.tag.toLowerCase();
              const isIncluded =
                includeSet.has(t.tag) || isAuthorActive || isRatioActive;
              const isExcluded = excludeSet.has(t.tag);
              const isBlocked = blockedSet.has(t.tag);
              const pct = Math.max(4, Math.round((t.count / maxCount) * 100));

              return (
                <div
                  key={`${t.kind}-${t.tag}`}
                  className={`explorer-row ${isIncluded ? "included" : ""} ${
                    isExcluded ? "excluded" : ""
                  } ${isBlocked ? "blocked" : ""}`}
                >
                  <button
                    className="explorer-row-main"
                    onClick={() => {
                      if (isIncluded && t.kind !== "author" && t.kind !== "ratio") {
                        onRemoveIncludeTag(t.tag);
                      } else {
                        onIncludeTag(t.tag, t.kind);
                      }
                    }}
                  >
                    <span className={`kind-badge kind-${t.kind}`}>
                      {kindBadgeLabel(t.kind)}
                    </span>
                    <div className="explorer-row-info">
                      <span className="explorer-row-name">
                        {formatTagName(t.tag, t.kind)}
                      </span>
                      <div className="explorer-bar-track">
                        <div
                          className="explorer-bar-fill"
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    </div>
                    <span className="explorer-row-count">
                      {t.count.toLocaleString()}
                    </span>
                  </button>

                  <div className="explorer-row-actions">
                    <button
                      className={`mini-action-btn plus ${isIncluded ? "on" : ""}`}
                      onClick={() =>
                        isIncluded && t.kind !== "author" && t.kind !== "ratio"
                          ? onRemoveIncludeTag(t.tag)
                          : onIncludeTag(t.tag, t.kind)
                      }
                      title="Додати у фільтр"
                    >
                      <Plus size={14} />
                    </button>
                    {t.kind !== "author" && t.kind !== "ratio" && (
                      <>
                        <button
                          className={`mini-action-btn minus ${isExcluded ? "on" : ""}`}
                          onClick={() =>
                            isExcluded
                              ? onRemoveExcludeTag(t.tag)
                              : onExcludeTag(t.tag, t.kind)
                          }
                          title="Виключити з пошуку"
                        >
                          <Minus size={14} />
                        </button>
                        <button
                          className={`mini-action-btn ban ${isBlocked ? "on" : ""}`}
                          onClick={() => onBlockTag(t.tag)}
                          title="Заблокувати назавжди"
                        >
                          <Ban size={13} />
                        </button>
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
