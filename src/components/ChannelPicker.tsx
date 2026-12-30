import React, { useEffect, useMemo, useState } from "react";
import { ArrowLeft, Hash, Loader2, RefreshCw, Search, Users } from "lucide-react";
import { api } from "../api";
import type { DialogInfo, SelectedChat } from "../types";

interface Props {
  onSelect: (chat: SelectedChat) => void;
  onBack?: () => void;
}

export const ChannelPicker: React.FC<Props> = ({ onSelect, onBack }) => {
  const [dialogs, setDialogs] = useState<DialogInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [filter, setFilter] = useState("");
  const [directInput, setDirectInput] = useState("");
  const [resolving, setResolving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadDialogs = async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.listDialogs(120);
      setDialogs(list);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadDialogs();
  }, []);

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return dialogs;
    return dialogs.filter(
      (d) =>
        d.title.toLowerCase().includes(q) ||
        (d.username && d.username.toLowerCase().includes(q))
    );
  }, [dialogs, filter]);

  const handleResolve = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!directInput.trim()) return;
    setResolving(true);
    setError(null);
    try {
      const chat = await api.resolveChat(directInput.trim());
      onSelect(chat);
    } catch (err) {
      setError(String(err));
    } finally {
      setResolving(false);
    }
  };

  return (
    <div className="app-shell">
      <div className="topbar">
        <div className="topbar-row">
          {onBack && (
            <button className="icon-btn" onClick={onBack} aria-label="Назад">
              <ArrowLeft size={18} />
            </button>
          )}
          <div style={{ fontWeight: 700, fontSize: 16 }}>Оберіть канал або групу</div>
          <div className="topbar-actions">
            <button className="icon-btn" onClick={loadDialogs} disabled={loading} aria-label="Оновити">
              <RefreshCw size={17} className={loading ? "spin" : ""} />
            </button>
          </div>
        </div>
      </div>

      <div style={{ padding: "12px", display: "flex", flexDirection: "column", gap: 12 }}>
        {error && (
          <div className="status-banner error" style={{ margin: 0 }}>
            <span style={{ color: "#fca5a5" }}>{error}</span>
          </div>
        )}

        <form onSubmit={handleResolve} className="panel-card" style={{ padding: 14, gap: 10 }}>
          <label className="field-label" style={{ marginBottom: 0 }}>
            Відкрити за @username або посиланням t.me/...
          </label>
          <div style={{ display: "flex", gap: 8 }}>
            <input
              className="text-input"
              placeholder="@channel_name або t.me/..."
              value={directInput}
              onChange={(e) => setDirectInput(e.target.value)}
            />
            <button
              className="pill-btn"
              type="submit"
              disabled={resolving}
              style={{ height: 44, padding: "0 16px" }}
            >
              {resolving ? <Loader2 size={16} className="spin" /> : "Знайти"}
            </button>
          </div>
        </form>

        <div className="search-box">
          <Search size={16} color="var(--text-dim)" />
          <input
            className="search-input"
            placeholder="Фільтр ваших каналів та груп..."
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
        </div>

        {loading ? (
          <div className="empty-state">
            <Loader2 size={28} className="spin" color="var(--accent)" />
            <span>Завантаження списку діалогів з Telegram...</span>
          </div>
        ) : filtered.length === 0 ? (
          <div className="empty-state">
            <span>Каналів або груп не знайдено. Спробуйте ввести @username вище.</span>
          </div>
        ) : (
          <div className="dialog-list">
            {filtered.map((d) => (
              <button
                key={d.id}
                className="dialog-row"
                onClick={() =>
                  onSelect({
                    id: d.id,
                    access_hash: d.access_hash,
                    kind: d.kind,
                    title: d.title,
                    username: d.username,
                  })
                }
              >
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    {d.kind === "channel" ? (
                      <Hash size={15} color="#a78bfa" />
                    ) : (
                      <Users size={15} color="#38bdf8" />
                    )}
                    <span
                      style={{
                        fontWeight: 700,
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {d.title}
                    </span>
                  </div>
                  <div
                    style={{
                      fontSize: 12,
                      color: "var(--text-muted)",
                      marginTop: 3,
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                  >
                    {d.username ? `@${d.username}` : d.kind === "channel" ? "Канал" : "Група"}
                    {d.last_message ? ` • ${d.last_message}` : ""}
                  </div>
                </div>
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
