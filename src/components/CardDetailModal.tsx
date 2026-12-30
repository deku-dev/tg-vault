import React, { useEffect, useState } from "react";
import {
  Ban,
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Flame,
  Heart,
  Maximize2,
  MessageCircle,
  Minus,
  Palette,
  X,
} from "lucide-react";
import { api, cardImageUrl, formatDate } from "../api";
import type { CardItem } from "../types";

interface Props {
  items: CardItem[];
  index: number;
  onClose: () => void;
  onNavigate: (newIndex: number) => void;
  onToggleFavorite: (item: CardItem) => void;
  onToggleViewed: (item: CardItem) => void;
  onIncludeTag: (tag: string, kind: string) => void;
  onExcludeTag: (tag: string, kind: string) => void;
  onBlockTag: (tag: string) => void;
  onFilterAuthor: (author: string) => void;
  onOpenFullscreen: () => void;
  onToast: (msg: string) => void;
}

export const CardDetailModal: React.FC<Props> = ({
  items,
  index,
  onClose,
  onNavigate,
  onToggleFavorite,
  onToggleViewed,
  onIncludeTag,
  onExcludeTag,
  onBlockTag,
  onFilterAuthor,
  onOpenFullscreen,
  onToast,
}) => {
  const item = items[index];
  const [fullLoaded, setFullLoaded] = useState(false);
  const [saving, setSaving] = useState(false);
  const [touchStartX, setTouchStartX] = useState<number | null>(null);

  useEffect(() => {
    setFullLoaded(false);
  }, [item?.msg_id]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      if (e.key === "ArrowLeft" && index > 0) onNavigate(index - 1);
      if (e.key === "ArrowRight" && index < items.length - 1) onNavigate(index + 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [index, items.length, onClose, onNavigate]);

  if (!item) return null;

  const thumbUrl = cardImageUrl(item.chat_id, item.msg_id, "thumb");
  const fullUrl = cardImageUrl(item.chat_id, item.msg_id, "full");

  const copyPrompt = async () => {
    const text = item.prompt_raw || item.caption_raw;
    try {
      await navigator.clipboard.writeText(text);
      onToast("Промпт скопійовано!");
    } catch {
      onToast("Не вдалося скопіювати");
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const msg = await api.saveImageToGallery(item.chat_id, item.msg_id);
      onToast(msg);
    } catch (err) {
      onToast(`Помилка збереження: ${err}`);
    } finally {
      setSaving(false);
    }
  };

  const handleOpenBot = async () => {
    if (!item.bot_url) return;
    try {
      await api.openExternalUrl(item.bot_url);
    } catch (err) {
      onToast(String(err));
    }
  };

  return (
    <div className="modal-backdrop sheet-enter">
      <div className="detail-topbar">
        <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
          <span style={{ fontWeight: 700, fontSize: 13.5 }}>
            {index + 1} / {items.length}
          </span>
          <span className={`ratio-badge ${fullLoaded ? "hd" : ""}`}>
            {fullLoaded ? "HD ✓" : "SD"}
          </span>
          {item.aspect_ratio && (
            <span className="ratio-badge">{item.aspect_ratio}</span>
          )}
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            className="icon-btn"
            onClick={onOpenFullscreen}
            aria-label="На весь екран"
            title="На весь екран"
          >
            <Maximize2 size={17} />
          </button>
          <button className="icon-btn" onClick={onClose} aria-label="Закрити">
            <X size={18} />
          </button>
        </div>
      </div>

      <div
        className="detail-image-stage"
        onClick={onOpenFullscreen}
        onTouchStart={(e) => setTouchStartX(e.touches[0].clientX)}
        onTouchEnd={(e) => {
          if (touchStartX === null) return;
          const dx = e.changedTouches[0].clientX - touchStartX;
          setTouchStartX(null);
          if (Math.abs(dx) > 65) {
            if (dx > 0 && index > 0) onNavigate(index - 1);
            if (dx < 0 && index < items.length - 1) onNavigate(index + 1);
          }
        }}
      >
        <button
          className="detail-fs-hint"
          onClick={(e) => {
            e.stopPropagation();
            onOpenFullscreen();
          }}
          aria-label="Відкрити на весь екран"
        >
          <Maximize2 size={13} />
          <span>На весь екран</span>
        </button>
        {!fullLoaded && (
          <img
            src={thumbUrl}
            onError={(e) => {
              if (item.stripped_preview_b64) {
                (e.currentTarget as HTMLImageElement).src = item.stripped_preview_b64;
              }
            }}
            alt=""
            className="detail-image"
            style={{ position: "absolute", opacity: 0.9 }}
          />
        )}
        <img
          src={fullUrl}
          alt=""
          className="detail-image"
          style={{ opacity: fullLoaded ? 1 : 0, transition: "opacity 0.22s ease" }}
          onLoad={() => setFullLoaded(true)}
        />

        {index > 0 && (
          <button
            className="detail-nav-btn left"
            onClick={(e) => {
              e.stopPropagation();
              onNavigate(index - 1);
            }}
            aria-label="Попередня"
          >
            <ChevronLeft size={22} />
          </button>
        )}
        {index < items.length - 1 && (
          <button
            className="detail-nav-btn right"
            onClick={(e) => {
              e.stopPropagation();
              onNavigate(index + 1);
            }}
            aria-label="Наступна"
          >
            <ChevronRight size={22} />
          </button>
        )}
      </div>

      <div className="detail-content">
        {/* Action Row */}
        <div className="action-bar">
          <button
            className={`action-tile ${item.is_favorite ? "primary" : ""}`}
            onClick={() => onToggleFavorite(item)}
          >
            <Heart
              size={18}
              fill={item.is_favorite ? "#f43f5e" : "none"}
              color={item.is_favorite ? "#f43f5e" : "currentColor"}
            />
            <span>{item.is_favorite ? "Збережено" : "Обране"}</span>
          </button>

          <button className="action-tile" onClick={copyPrompt}>
            <Copy size={18} />
            <span>Копіювати</span>
          </button>

          <button className="action-tile" onClick={handleSave} disabled={saving}>
            <Download size={18} />
            <span>{saving ? "..." : "У галерею"}</span>
          </button>

          <button
            className="action-tile"
            onClick={handleOpenBot}
            disabled={!item.bot_url}
            style={{ opacity: item.bot_url ? 1 : 0.4 }}
          >
            <ExternalLink size={18} />
            <span>У боті</span>
          </button>
        </div>

        {/* Author & Meta */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            flexWrap: "wrap",
            gap: 8,
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
            {item.author ? (
              <button
                className="filter-pill author-pill"
                onClick={() => {
                  onFilterAuthor(item.author!);
                  onClose();
                }}
              >
                <Palette size={13} />
                <span>{item.author}</span>
                {item.author_tag && (
                  <span style={{ opacity: 0.72 }}>#{item.author_tag}</span>
                )}
              </button>
            ) : (
              <span style={{ fontSize: 12, color: "var(--text-dim)" }}>
                Пост #{item.msg_id}
              </span>
            )}
            <button
              className={`chip seen-toggle ${item.is_viewed ? "active" : ""}`}
              style={{ height: 28, fontSize: 11.5 }}
              onClick={() => onToggleViewed(item)}
              title="Позначити як переглянуте / нове"
            >
              {item.is_viewed ? <Eye size={13} /> : <EyeOff size={13} />}
              <span>{item.is_viewed ? "Переглянуто" : "Нове"}</span>
            </button>
          </div>

          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 11,
              fontSize: 12,
              color: "var(--text-muted)",
            }}
          >
            <span
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: 4,
                color: "#fcd34d",
                fontWeight: 600,
              }}
            >
              <Flame size={14} /> {item.reactions_count}
            </span>
            <span style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
              <MessageCircle size={13} /> {item.replies_count}
            </span>
            <span>{formatDate(item.date)}</span>
            {item.photo_width && item.photo_height && (
              <span style={{ color: "var(--text-dim)" }}>
                {item.photo_width}×{item.photo_height}
              </span>
            )}
          </div>
        </div>

        {/* Hashtags */}
        {item.hashtags.length > 0 && (
          <div>
            <div className="field-label">Хештеги / Моделі</div>
            <div className="tags-cloud">
              {item.hashtags.map((h) => (
                <div key={h} className="prompt-chip hash">
                  <button
                    onClick={() => {
                      onIncludeTag(h, "hashtag");
                      onClose();
                    }}
                  >
                    #{h}
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Виключити з пошуку"
                    onClick={() => {
                      onExcludeTag(h, "hashtag");
                      onClose();
                    }}
                  >
                    <Minus size={12} />
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Заблокувати назавжди"
                    style={{ color: "#fca5a5" }}
                    onClick={() => onBlockTag(h)}
                  >
                    <Ban size={11} />
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Raw Prompt */}
        {item.prompt_raw && (
          <div>
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
                marginBottom: 6,
              }}
            >
              <span className="field-label" style={{ margin: 0 }}>
                Промпт
              </span>
              <button
                onClick={copyPrompt}
                style={{ fontSize: 12, color: "#c4b5fd", fontWeight: 600 }}
              >
                Копіювати
              </button>
            </div>
            <div className="prompt-box">{item.prompt_raw}</div>
          </div>
        )}

        {/* Parsed Prompt Tags */}
        {item.prompt_tags.length > 0 && (
          <div>
            <div className="field-label">
              Теги промпту ({item.prompt_tags.length}) • тап: +фільтр • −: виключити • 🚫: блок
            </div>
            <div className="tags-cloud">
              {item.prompt_tags.map((tag) => (
                <div key={tag} className="prompt-chip">
                  <button
                    onClick={() => {
                      onIncludeTag(tag, "prompt");
                      onClose();
                    }}
                  >
                    {tag}
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Виключити з пошуку"
                    onClick={() => {
                      onExcludeTag(tag, "prompt");
                      onClose();
                    }}
                  >
                    <Minus size={12} />
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Заблокувати назавжди"
                    style={{ color: "#fca5a5" }}
                    onClick={() => onBlockTag(tag)}
                  >
                    <Ban size={11} />
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
