import React, { useEffect, useState } from "react";
import {
  ArrowLeft,
  CloudDownload,
  Database,
  HardDrive,
  Loader2,
  LogOut,
  Pause,
  Play,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { api, formatBytes } from "../api";
import type {
  AppConfig,
  AuthStatus,
  CacheStats,
  DownloadProgress,
  SyncProgress,
  UpdateInfo,
} from "../types";

interface Props {
  config: AppConfig;
  auth: AuthStatus;
  sync: SyncProgress;
  onConfigChange: (cfg: AppConfig) => void;
  onChangeChannel: () => void;
  onLogout: () => void;
  onClose: () => void;
  onToast: (msg: string) => void;
}

const CACHE_PRESETS = [256, 512, 1024, 2048, 4096];

export const SettingsModal: React.FC<Props> = ({
  config,
  auth,
  sync,
  onConfigChange,
  onChangeChannel,
  onLogout,
  onClose,
  onToast,
}) => {
  const [cacheStats, setCacheStats] = useState<CacheStats | null>(null);
  const [repo, setRepo] = useState(config.update_repo);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [downloadingApk, setDownloadingApk] = useState(false);
  const [dlProgress, setDlProgress] = useState<DownloadProgress | null>(null);

  const loadStats = async () => {
    try {
      setCacheStats(await api.getCacheStats());
    } catch {
      // ignore
    }
  };

  useEffect(() => {
    loadStats();
    let unlisten: (() => void) | null = null;
    api.onUpdateProgress((p) => setDlProgress(p)).then((u) => {
      unlisten = u;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const savePartial = async (patch: Partial<AppConfig>) => {
    const next = { ...config, ...patch };
    const saved = await api.updateConfig(next);
    onConfigChange(saved);
    loadStats();
  };

  const handleCheckUpdates = async () => {
    setCheckingUpdate(true);
    try {
      if (repo.trim() !== config.update_repo) {
        await savePartial({ update_repo: repo.trim() });
      }
      const info = await api.checkForUpdates();
      setUpdateInfo(info);
      if (!info.update_available) {
        onToast(`У вас найновіша версія (v${info.current_version})`);
      }
    } catch (err) {
      onToast(`Помилка перевірки: ${err}`);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    if (!updateInfo?.apk_url) return;
    setDownloadingApk(true);
    setDlProgress({ downloaded: 0, total: updateInfo.apk_size, percent: 0 });
    try {
      const res = await api.downloadAndInstallUpdate(updateInfo.apk_url);
      if (res.installer_launched) {
        onToast("APK завантажено! Підтвердіть оновлення на екрані Android.");
      } else {
        onToast(`APK завантажено у ${res.apk_path}`);
      }
    } catch (err) {
      onToast(`Помилка оновлення: ${err}`);
    } finally {
      setDownloadingApk(false);
    }
  };

  const cachePct = cacheStats
    ? Math.min(100, (cacheStats.used_bytes / (cacheStats.limit_mb * 1024 * 1024)) * 100)
    : 0;

  return (
    <div className="modal-backdrop">
      <div className="detail-topbar">
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <button className="icon-btn" onClick={onClose} aria-label="Назад">
            <ArrowLeft size={18} />
          </button>
          <span style={{ fontWeight: 700, fontSize: 16 }}>Налаштування</span>
        </div>
      </div>

      <div style={{ padding: "14px 14px 48px", display: "flex", flexDirection: "column", gap: 14, maxWidth: 560, width: "100%", margin: "0 auto" }}>
        {/* Channel & Sync */}
        <div className="panel-card">
          <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 700 }}>
            <Database size={17} color="#a78bfa" />
            <span>Канал і синхронізація</span>
          </div>
          <div style={{ fontSize: 13, color: "var(--text-muted)" }}>
            Обраний чат: <b style={{ color: "var(--text)" }}>{config.selected_chat?.title ?? "Не обрано"}</b>
            <br />
            Проіндексовано постів: <b style={{ color: "var(--text)" }}>{sync.total_cached.toLocaleString()}</b>
            {sync.backfill_done ? " (повна історія ✓)" : " (історія завантажується поступово)"}
            {sync.detail ? (
              <>
                <br />
                Статус: {sync.detail}
              </>
            ) : null}
          </div>

          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
            {sync.running ? (
              <button className="secondary-btn" onClick={() => api.stopSync()}>
                <Pause size={16} /> Пауза
              </button>
            ) : (
              <button
                className="primary-btn"
                style={{ height: 42, fontSize: 13 }}
                onClick={() => api.startSync(true)}
              >
                <Play size={15} /> Синхронізувати
              </button>
            )}
            <button className="secondary-btn" onClick={onChangeChannel}>
              Змінити канал
            </button>
          </div>

          {config.selected_chat && (
            <button
              className="danger-btn"
              onClick={async () => {
                await api.clearChatIndex(config.selected_chat!.id);
                onToast("Індекс чату очищено");
              }}
            >
              <Trash2 size={15} /> Скинути індекс цього чату
            </button>
          )}
        </div>

        {/* Image Cache */}
        <div className="panel-card">
          <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 700 }}>
            <HardDrive size={17} color="#38bdf8" />
            <span>Кеш зображень (LRU)</span>
          </div>

          <div style={{ fontSize: 13, color: "var(--text-muted)" }}>
            Зайнято: <b style={{ color: "var(--text)" }}>{cacheStats ? formatBytes(cacheStats.used_bytes) : "..."}</b> із{" "}
            <b>{config.cache_limit_mb >= 1024 ? `${config.cache_limit_mb / 1024} ГБ` : `${config.cache_limit_mb} МБ`}</b>
          </div>

          <div className="progress-bar-bg">
            <div className="progress-bar-fill" style={{ width: `${cachePct}%` }} />
          </div>

          <div className="chips-strip" style={{ paddingTop: 2 }}>
            {CACHE_PRESETS.map((mb) => (
              <button
                key={mb}
                className={`chip ${config.cache_limit_mb === mb ? "active" : ""}`}
                onClick={() => savePartial({ cache_limit_mb: mb })}
              >
                {mb >= 1024 ? `${mb / 1024} ГБ` : `${mb} МБ`}
              </button>
            ))}
          </div>

          <button
            className="secondary-btn"
            onClick={async () => {
              await api.clearImageCache();
              await loadStats();
              onToast("Кеш картинок очищено (тексти й пошук збережено)");
            }}
          >
            <Trash2 size={15} /> Очистити кеш картинок
          </button>
        </div>

        {/* Auto-Updater */}
        <div className="panel-card">
          <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 700 }}>
            <CloudDownload size={17} color="#22c55e" />
            <span>Автооновлення APK (GitHub Releases)</span>
          </div>

          <div>
            <label className="field-label">GitHub репозиторій (owner/repo)</label>
            <input
              className="text-input"
              value={repo}
              onChange={(e) => setRepo(e.target.value)}
              placeholder="deku-dev/tg-vault"
            />
          </div>

          <button
            className="secondary-btn"
            onClick={handleCheckUpdates}
            disabled={checkingUpdate || downloadingApk}
          >
            {checkingUpdate ? (
              <Loader2 size={16} className="spin" />
            ) : (
              <RefreshCw size={16} />
            )}
            Перевірити оновлення
          </button>

          {updateInfo && (
            <div
              style={{
                background: "rgba(255,255,255,0.04)",
                borderRadius: 12,
                padding: 12,
                display: "flex",
                flexDirection: "column",
                gap: 8,
                fontSize: 13,
              }}
            >
              <div>
                Поточна: <b>v{updateInfo.current_version}</b> • Остання:{" "}
                <b>v{updateInfo.latest_version}</b>
              </div>
              {updateInfo.release_notes && (
                <div style={{ color: "var(--text-muted)", whiteSpace: "pre-wrap", fontSize: 12 }}>
                  {updateInfo.release_notes.slice(0, 300)}
                </div>
              )}
              {downloadingApk && dlProgress && (
                <div>
                  <div className="progress-bar-bg">
                    <div
                      className="progress-bar-fill"
                      style={{ width: `${dlProgress.percent}%` }}
                    />
                  </div>
                  <div style={{ fontSize: 11.5, color: "var(--text-muted)", marginTop: 4 }}>
                    Завантаження: {formatBytes(dlProgress.downloaded)}
                    {dlProgress.total ? ` / ${formatBytes(dlProgress.total)}` : ""} (
                    {dlProgress.percent.toFixed(0)}%)
                  </div>
                </div>
              )}
              {updateInfo.update_available && updateInfo.apk_url && (
                <button
                  className="primary-btn"
                  style={{ height: 42 }}
                  onClick={handleInstallUpdate}
                  disabled={downloadingApk}
                >
                  {downloadingApk ? (
                    <Loader2 size={16} className="spin" />
                  ) : (
                    <CloudDownload size={16} />
                  )}
                  Завантажити і оновити APK
                </button>
              )}
            </div>
          )}
        </div>

        {/* Account */}
        <div className="panel-card">
          <div style={{ fontSize: 13, color: "var(--text-muted)" }}>
            Telegram акаунт:{" "}
            <b style={{ color: "var(--text)" }}>
              {auth.user_name ?? "Підключено"}
              {auth.username ? ` (@${auth.username})` : ""}
            </b>
            {auth.phone ? <div style={{ marginTop: 2 }}>{auth.phone}</div> : null}
          </div>
          <button className="danger-btn" onClick={onLogout}>
            <LogOut size={16} /> Вийти з Telegram акаунту
          </button>
        </div>
      </div>
    </div>
  );
};
