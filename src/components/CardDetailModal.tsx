import React, { useEffect, useState } from "react";
import {
  Ban,
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  ExternalLink,
  Flame,
  Heart,
  MessageCircle,
  Palette,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { api, cardImageUrl, formatDate } from "../api";
import type { CardItem } from "../types";

interface Props {
  items: CardItem[];
  index: number;
  onClose: () => void;
  onNavigate: (newIndex: number) => void;
  onToggleFavorite: (item: CardItem) => void;
  onAddFilterToken: (token: string) => void;
  onBlockTag: (tag: string) => void;
  onFilterAuthor: (author: string) => void;
  onToast: (msg: string) => void;
}

export const CardDetailModal: React.FC<Props> = ({
  items,
  index,
  onClose,
  onNavigate,
  onToggleFavorite,
  onAddFilterToken,
  onBlockTag,
  onFilterAuthor,
  onToast,
}) => {
  const item = items[index];
  const [fullLoaded, setFullLoaded] = useState(false);
  const [zoomed, setZoomed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [touchStartX, setTouchStartX] = useState<number | null>(null);

  useEffect(() => {
    setFullLoaded(false);
    setZoomed(false);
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
    <div className="modal-backdrop">
      <div className="detail-topbar">
        <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
          <span style={{ fontWeight: 700, fontSize: 14 }}>#{item.msg_id}</span>
          <span style={{ fontSize: 12, color: "var(--text-muted)" }}>
            {formatDate(item.date)}
          </span>
          {item.aspect_ratio && <span className="ratio-badge">{item.aspect_ratio}</span>}
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            className="icon-btn"
            onClick={() => setZoomed((z) => !z)}
            aria-label="Масштаб"
          >
            {zoomed ? <ZoomOut size={17} /> : <ZoomIn size={17} />}
          </button>
          <button className="icon-btn" onClick={onClose} aria-label="Закрити">
            <X size={18} />
          </button>
        </div>
      </div>

      <div
        className={`detail-image-stage ${zoomed ? "zoomed" : ""}`}
        onClick={() => setZoomed((z) => !z)}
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
            style={{ position: "absolute", opacity: 0.85 }}
          />
        )}
        <img
          src={fullUrl}
          alt=""
          className="detail-image"
          style={{ opacity: fullLoaded ? 1 : 0, transition: "opacity 0.2s" }}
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
              fill={item.is_favorite ? "#ec4899" : "none"}
              color={item.is_favorite ? "#ec4899" : "currentColor"}
            />
            <span>{item.is_favorite ? "В обраному" : "Обране"}</span>
          </button>

          <button className="action-tile" onClick={copyPrompt}>
            <Copy size={18} />
            <span>Промпт</span>
          </button>

          <button className="action-tile" onClick={handleSave} disabled={saving}>
            <Download size={18} />
            <span>{saving ? "..." : "Зберегти"}</span>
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

        {/* Author & Stats */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            flexWrap: "wrap",
            gap: 8,
          }}
        >
          {item.author ? (
            <button
              className="chip active"
              onClick={() => {
                onFilterAuthor(item.author!);
                onClose();
              }}
            >
              <Palette size={14} />
              <span>От {item.author}</span>
              {item.author_tag && (
                <span style={{ opacity: 0.7 }}>#{item.author_tag}</span>
              )}
            </button>
          ) : (
            <span style={{ fontSize: 12, color: "var(--text-dim)" }}>Автор не вказаний</span>
          )}

          <div style={{ display: "flex", gap: 12, fontSize: 12.5, color: "var(--text-muted)" }}>
            <span style={{ display: "inline-flex", alignItems: "center", gap: 4, color: "#fbbf24" }}>
              <Flame size={14} /> {item.reactions_count}
            </span>
            <span style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
              <MessageCircle size={14} /> {item.replies_count}
            </span>
            {item.photo_width && item.photo_height && (
              <span>
                {item.photo_width}×{item.photo_height}
              </span>
            )}
          </div>
        </div>

        {/* Hashtags */}
        {item.hashtags.length > 0 && (
          <div>
            <div className="field-label">Хештеги (тап — пошук, 🚫 — заблокувати назавжди)</div>
            <div className="tags-cloud">
              {item.hashtags.map((h) => (
                <div key={h} className="prompt-chip" style={{ borderColor: "var(--border-active)", background: "var(--accent-soft)" }}>
                  <button
                    onClick={() => {
                      onAddFilterToken(`#${h}`);
                      onClose();
                    }}
                  >
                    #{h}
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Заблокувати тег назавжди"
                    style={{ color: "#fca5a5" }}
                    onClick={() => onBlockTag(h)}
                  >
                    <Ban size={12} />
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Raw Prompt */}
        {item.prompt_raw && (
          <div>
            <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 6 }}>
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
              Теги промпту ({item.prompt_tags.length}) — тап: пошук • «−»: прибрати • 🚫: заблокувати
            </div>
            <div className="tags-cloud">
              {item.prompt_tags.map((tag) => (
                <div key={tag} className="prompt-chip">
                  <button
                    onClick={() => {
                      const token = tag.includes(" ") ? `"${tag}"` : tag;
                      onAddFilterToken(token);
                      onClose();
                    }}
                  >
                    {tag}
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Виключити з пошуку"
                    onClick={() => {
                      const clean = tag.split(" ")[0];
                      onAddFilterToken(`-${clean}`);
                      onClose();
                    }}
                  >
                    −
                  </button>
                  <button
                    className="prompt-chip-neg"
                    title="Заблокувати тег назавжди"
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
