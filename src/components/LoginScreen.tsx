import React, { useState } from "react";
import { KeyRound, Loader2, Phone, ShieldCheck, Sparkles, HelpCircle } from "lucide-react";
import { api } from "../api";
import type { AuthStatus } from "../types";

interface Props {
  initialApiId: number | null;
  initialApiHash: string | null;
  initialNeedsPassword: boolean;
  initialPasswordHint: string | null;
  onAuthenticated: (status: AuthStatus) => void;
}

export const LoginScreen: React.FC<Props> = ({
  initialApiId,
  initialApiHash,
  initialNeedsPassword,
  initialPasswordHint,
  onAuthenticated,
}) => {
  const [step, setStep] = useState<"phone" | "code" | "password">(
    initialNeedsPassword ? "password" : "phone"
  );
  const [apiId, setApiId] = useState(initialApiId ? String(initialApiId) : "");
  const [apiHash, setApiHash] = useState(initialApiHash ?? "");
  const [phone, setPhone] = useState("+380");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [passwordHint, setPasswordHint] = useState(initialPasswordHint ?? "");
  const [showHelp, setShowHelp] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleRequestCode = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    const parsedId = parseInt(apiId.trim(), 10);
    if (!Number.isFinite(parsedId) || parsedId <= 0) {
      setError("Введіть числовий API ID (з my.telegram.org)");
      return;
    }
    if (!apiHash.trim()) {
      setError("Введіть API Hash (з my.telegram.org)");
      return;
    }
    setLoading(true);
    try {
      await api.requestLoginCode(parsedId, apiHash.trim(), phone.trim());
      setStep("code");
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleSubmitCode = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      const status = await api.submitLoginCode(code.trim());
      if (status.authorized) {
        onAuthenticated(status);
      } else if (status.needs_password) {
        setPasswordHint(status.password_hint ?? "");
        setStep("password");
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleSubmitPassword = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      const status = await api.submit2faPassword(password);
      if (status.authorized) {
        onAuthenticated(status);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="center-screen">
      <div style={{ textAlign: "center", marginBottom: 20 }}>
        <div
          style={{
            width: 56,
            height: 56,
            borderRadius: 16,
            margin: "0 auto 12px",
            background: "linear-gradient(135deg, #6d28d9, #ec4899)",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          <Sparkles size={28} color="#fff" />
        </div>
        <h1 style={{ margin: 0, fontSize: 24, fontWeight: 800 }}>TgVault</h1>
        <p style={{ margin: "6px 0 0", color: "var(--text-muted)", fontSize: 13 }}>
          Швидка галерея, кеш і пошук по тегах для Telegram-каналів
        </p>
      </div>

      <div className="panel-card">
        {error && (
          <div className="status-banner error" style={{ margin: 0 }}>
            <span style={{ color: "#fca5a5" }}>{error}</span>
          </div>
        )}

        {step === "phone" && (
          <form onSubmit={handleRequestCode} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div>
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                <label className="field-label">Telegram API ID</label>
                <button
                  type="button"
                  onClick={() => setShowHelp((v) => !v)}
                  style={{ fontSize: 12, color: "#c4b5fd", display: "inline-flex", alignItems: "center", gap: 4 }}
                >
                  <HelpCircle size={13} /> Де взяти?
                </button>
              </div>
              <input
                className="text-input"
                type="number"
                inputMode="numeric"
                placeholder="Напр. 12345678"
                value={apiId}
                onChange={(e) => setApiId(e.target.value)}
                required
              />
            </div>

            <div>
              <label className="field-label">Telegram API Hash</label>
              <input
                className="text-input"
                type="text"
                placeholder="32-символьний ключ"
                value={apiHash}
                onChange={(e) => setApiHash(e.target.value)}
                required
              />
            </div>

            {showHelp && (
              <div
                style={{
                  background: "rgba(139,92,246,0.1)",
                  border: "1px solid rgba(139,92,246,0.28)",
                  borderRadius: 10,
                  padding: "10px 12px",
                  fontSize: 12,
                  color: "var(--text-muted)",
                }}
              >
                1. Відкрийте <b>my.telegram.org</b> у браузері та увійдіть.<br />
                2. Натисніть <b>API development tools</b> → створіть додаток (будь-яка назва).<br />
                3. Скопіюйте <b>App api_id</b> і <b>App api_hash</b> сюди. Вони зберігаються лише на вашому телефоні.
              </div>
            )}

            <div>
              <label className="field-label">Номер телефону Telegram</label>
              <input
                className="text-input"
                type="tel"
                inputMode="tel"
                placeholder="+380991234567"
                value={phone}
                onChange={(e) => setPhone(e.target.value)}
                required
              />
            </div>

            <button className="primary-btn" type="submit" disabled={loading}>
              {loading ? <Loader2 size={18} className="spin" /> : <Phone size={18} />}
              Отримати код в Telegram
            </button>
          </form>
        )}

        {step === "code" && (
          <form onSubmit={handleSubmitCode} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <p style={{ margin: 0, fontSize: 13, color: "var(--text-muted)" }}>
              Код підтвердження надіслано у ваш Telegram для номера <b>{phone}</b>.
            </p>
            <div>
              <label className="field-label">Код підтвердження</label>
              <input
                className="text-input"
                type="text"
                inputMode="numeric"
                autoFocus
                placeholder="12345"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                required
              />
            </div>

            <button className="primary-btn" type="submit" disabled={loading}>
              {loading ? <Loader2 size={18} className="spin" /> : <KeyRound size={18} />}
              Увійти
            </button>
            <button
              type="button"
              className="secondary-btn"
              onClick={() => {
                setError(null);
                setStep("phone");
              }}
            >
              Назад
            </button>
          </form>
        )}

        {step === "password" && (
          <form onSubmit={handleSubmitPassword} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <p style={{ margin: 0, fontSize: 13, color: "var(--text-muted)" }}>
              Увімкнено двоетапну перевірку (2FA). Введіть ваш хмарний пароль.
              {passwordHint ? (
                <>
                  <br />
                  Підказка: <b>{passwordHint}</b>
                </>
              ) : null}
            </p>
            <div>
              <label className="field-label">Хмарний пароль (2FA)</label>
              <input
                className="text-input"
                type="password"
                autoFocus
                placeholder="Ваш пароль"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
              />
            </div>

            <button className="primary-btn" type="submit" disabled={loading}>
              {loading ? <Loader2 size={18} className="spin" /> : <ShieldCheck size={18} />}
              Підтвердити пароль
            </button>
          </form>
        )}
      </div>
    </div>
  );
};
