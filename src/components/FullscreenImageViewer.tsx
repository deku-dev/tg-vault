import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Download,
  Heart,
  Info,
  Loader2,
  Minimize2,
  RotateCw,
  X,
} from "lucide-react";
import { api, cardImageUrl } from "../api";
import type { CardItem } from "../types";

interface Props {
  items: CardItem[];
  index: number;
  onClose: () => void;
  onNavigate: (newIndex: number) => void;
  onToggleFavorite: (item: CardItem) => void;
  onToast: (msg: string) => void;
}

const MIN_SCALE = 1;
const MAX_SCALE = 6;
const DOUBLE_TAP_SCALE = 2.5;
const DOUBLE_TAP_DELAY = 270;
const SINGLE_TAP_MOVE_LIMIT = 10;

function clamp(v: number, lo: number, hi: number): number {
  return v < lo ? lo : v > hi ? hi : v;
}

function getTouchDistance(a: React.Touch, b: React.Touch): number {
  const dx = a.clientX - b.clientX;
  const dy = a.clientY - b.clientY;
  return Math.hypot(dx, dy);
}

function getTouchMidpoint(a: React.Touch, b: React.Touch): { x: number; y: number } {
  return {
    x: (a.clientX + b.clientX) / 2,
    y: (a.clientY + b.clientY) / 2,
  };
}

export const FullscreenImageViewer: React.FC<Props> = ({
  items,
  index,
  onClose,
  onNavigate,
  onToggleFavorite,
  onToast,
}) => {
  const item = items[index];

  const [fullLoaded, setFullLoaded] = useState(false);
  const [naturalSize, setNaturalSize] = useState<{ w: number; h: number } | null>(null);
  const [hudVisible, setHudVisible] = useState(true);
  const [landscapeLocked, setLandscapeLocked] = useState(false);
  const [saving, setSaving] = useState(false);
  const [viewport, setViewport] = useState(() => ({
    w: typeof window !== "undefined" ? window.innerWidth : 400,
    h: typeof window !== "undefined" ? window.innerHeight : 800,
  }));

  // Transform state
  const [scale, setScale] = useState(1);
  const [tx, setTx] = useState(0);
  const [ty, setTy] = useState(0);
  const [dragX, setDragX] = useState(0);
  const [dragY, setDragY] = useState(0);
  const [isInteracting, setIsInteracting] = useState(false);

  // Refs synced for smooth 60/120fps touch gesture math without stale closures
  const transformRef = useRef({ scale: 1, tx: 0, ty: 0 });
  transformRef.current = { scale, tx, ty };

  const tapTimerRef = useRef<number | null>(null);
  const lastTapRef = useRef<{ time: number; x: number; y: number }>({
    time: 0,
    x: 0,
    y: 0,
  });

  const gestureRef = useRef<{
    mode: "none" | "tap_or_drag" | "pan" | "swipe_x" | "swipe_y" | "pinch";
    startX: number;
    startY: number;
    startTx: number;
    startTy: number;
    startScale: number;
    startDist: number;
    startMidX: number;
    startMidY: number;
    moved: boolean;
    maxTouches: number;
  }>({
    mode: "none",
    startX: 0,
    startY: 0,
    startTx: 0,
    startTy: 0,
    startScale: 1,
    startDist: 0,
    startMidX: 0,
    startMidY: 0,
    moved: false,
    maxTouches: 0,
  });

  // Compute exact fitted dimensions of the image inside the viewport
  const getPanBounds = useCallback(
    (s: number) => {
      if (s <= 1.01) return { maxX: 0, maxY: 0 };
      const imgW = naturalSize?.w || item?.photo_width || viewport.w;
      const imgH = naturalSize?.h || item?.photo_height || viewport.h;
      const fitScale = Math.min(viewport.w / imgW, viewport.h / imgH);
      const fittedW = imgW * fitScale;
      const fittedH = imgH * fitScale;
      return {
        maxX: Math.max(0, (fittedW * s - viewport.w) / 2),
        maxY: Math.max(0, (fittedH * s - viewport.h) / 2),
      };
    },
    [naturalSize, item?.photo_width, item?.photo_height, viewport]
  );

  // Enter native Android immersive fullscreen on mount; always restore bars & orientation on exit
  useEffect(() => {
    api.setImmersiveMode(true).catch(() => {});
    return () => {
      api.setImmersiveMode(false).catch(() => {});
      api.setScreenOrientation("unspecified").catch(() => {});
    };
  }, []);

  // Track viewport size on rotation / resize
  useEffect(() => {
    const updateViewport = () => {
      setViewport({ w: window.innerWidth, h: window.innerHeight });
    };
    window.addEventListener("resize", updateViewport);
    window.addEventListener("orientationchange", updateViewport);
    return () => {
      window.removeEventListener("resize", updateViewport);
      window.removeEventListener("orientationchange", updateViewport);
    };
  }, []);

  // Re-clamp pan bounds after viewport change (e.g. rotating phone)
  useEffect(() => {
    const { scale: s, tx: curX, ty: curY } = transformRef.current;
    const { maxX, maxY } = getPanBounds(s);
    const nx = clamp(curX, -maxX, maxX);
    const ny = clamp(curY, -maxY, maxY);
    if (nx !== curX || ny !== curY) {
      setTx(nx);
      setTy(ny);
    }
  }, [viewport, getPanBounds]);

  // Reset image state when switching artworks
  useEffect(() => {
    setFullLoaded(false);
    setNaturalSize(null);
    setScale(1);
    setTx(0);
    setTy(0);
    setDragX(0);
    setDragY(0);
    setIsInteracting(false);
  }, [item?.msg_id]);

  // Preload adjacent full-resolution images for instant swiping
  useEffect(() => {
    const toPreload = [items[index - 1], items[index + 1]].filter(Boolean);
    for (const next of toPreload) {
      const img = new Image();
      img.src = cardImageUrl(next.chat_id, next.msg_id, "full");
    }
  }, [index, items]);

  // Keyboard shortcuts
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      if (e.key === "ArrowLeft" && index > 0) onNavigate(index - 1);
      if (e.key === "ArrowRight" && index < items.length - 1) onNavigate(index + 1);
      if (e.key === " " || e.key === "h") setHudVisible((v) => !v);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [index, items.length, onClose, onNavigate]);

  // Cleanup pending single-tap timer
  useEffect(() => {
    return () => {
      if (tapTimerRef.current !== null) {
        window.clearTimeout(tapTimerRef.current);
      }
    };
  }, []);

  if (!item) return null;

  const thumbUrl = cardImageUrl(item.chat_id, item.msg_id, "thumb");
  const fullUrl = cardImageUrl(item.chat_id, item.msg_id, "full");

  const zoomAtPoint = (targetScale: number, clientX: number, clientY: number) => {
    const nextScale = clamp(targetScale, MIN_SCALE, MAX_SCALE);
    if (nextScale <= 1.02) {
      setScale(1);
      setTx(0);
      setTy(0);
      return;
    }
    const { scale: curScale, tx: curTx, ty: curTy } = transformRef.current;
    const cx = viewport.w / 2;
    const cy = viewport.h / 2;
    const px = clientX - cx;
    const py = clientY - cy;
    const ratio = nextScale / curScale;
    const rawTx = px - (px - curTx) * ratio;
    const rawTy = py - (py - curTy) * ratio;
    const { maxX, maxY } = getPanBounds(nextScale);
    setScale(nextScale);
    setTx(clamp(rawTx, -maxX, maxX));
    setTy(clamp(rawTy, -maxY, maxY));
  };

  const toggleZoomButton = (e: React.MouseEvent) => {
    e.stopPropagation();
    setIsInteracting(false);
    if (scale > 1.05) {
      setScale(1);
      setTx(0);
      setTy(0);
    } else {
      zoomAtPoint(DOUBLE_TAP_SCALE, viewport.w / 2, viewport.h / 2);
    }
  };

  const toggleOrientation = async (e: React.MouseEvent) => {
    e.stopPropagation();
    const next = !landscapeLocked;
    setLandscapeLocked(next);
    try {
      await api.setScreenOrientation(next ? "landscape" : "unspecified");
    } catch {
      // ignore on desktop
    }
  };

  const handleSave = async (e: React.MouseEvent) => {
    e.stopPropagation();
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

  const onTouchStart = (e: React.TouchEvent) => {
    if (e.touches.length === 2) {
      if (tapTimerRef.current !== null) {
        window.clearTimeout(tapTimerRef.current);
        tapTimerRef.current = null;
      }
      const dist = getTouchDistance(e.touches[0], e.touches[1]);
      const mid = getTouchMidpoint(e.touches[0], e.touches[1]);
      gestureRef.current = {
        mode: "pinch",
        startX: mid.x,
        startY: mid.y,
        startTx: transformRef.current.tx,
        startTy: transformRef.current.ty,
        startScale: transformRef.current.scale,
        startDist: Math.max(dist, 1),
        startMidX: mid.x,
        startMidY: mid.y,
        moved: true,
        maxTouches: 2,
      };
      setIsInteracting(true);
      setDragX(0);
      setDragY(0);
      return;
    }

    if (e.touches.length === 1) {
      const t = e.touches[0];
      gestureRef.current = {
        mode: transformRef.current.scale > 1.05 ? "pan" : "tap_or_drag",
        startX: t.clientX,
        startY: t.clientY,
        startTx: transformRef.current.tx,
        startTy: transformRef.current.ty,
        startScale: transformRef.current.scale,
        startDist: 0,
        startMidX: t.clientX,
        startMidY: t.clientY,
        moved: false,
        maxTouches: 1,
      };
      setIsInteracting(true);
    }
  };

  const onTouchMove = (e: React.TouchEvent) => {
    const g = gestureRef.current;

    // 2-finger pinch-to-zoom anchored around midpoint
    if (e.touches.length === 2) {
      if (g.mode !== "pinch") {
        const dist = getTouchDistance(e.touches[0], e.touches[1]);
        const mid = getTouchMidpoint(e.touches[0], e.touches[1]);
        g.mode = "pinch";
        g.startDist = Math.max(dist, 1);
        g.startMidX = mid.x;
        g.startMidY = mid.y;
        g.startScale = transformRef.current.scale;
        g.startTx = transformRef.current.tx;
        g.startTy = transformRef.current.ty;
        g.moved = true;
        g.maxTouches = 2;
      }
      const dist = getTouchDistance(e.touches[0], e.touches[1]);
      const mid = getTouchMidpoint(e.touches[0], e.touches[1]);
      const rawScale = g.startScale * (dist / g.startDist);
      const nextScale = clamp(rawScale, 0.85, MAX_SCALE);

      const cx = viewport.w / 2;
      const cy = viewport.h / 2;
      const anchorX = g.startMidX - cx;
      const anchorY = g.startMidY - cy;
      const ratio = nextScale / g.startScale;
      const panDx = mid.x - g.startMidX;
      const panDy = mid.y - g.startMidY;

      const rawTx = anchorX - (anchorX - g.startTx) * ratio + panDx;
      const rawTy = anchorY - (anchorY - g.startTy) * ratio + panDy;

      const clampedScale = Math.max(MIN_SCALE, nextScale);
      const { maxX, maxY } = getPanBounds(clampedScale);
      const slack = nextScale < 1 ? 0 : 36;
      setScale(nextScale);
      setTx(clamp(rawTx, -maxX - slack, maxX + slack));
      setTy(clamp(rawTy, -maxY - slack, maxY + slack));
      return;
    }

    if (e.touches.length !== 1 || g.mode === "pinch" || g.mode === "none") return;

    const t = e.touches[0];
    const dx = t.clientX - g.startX;
    const dy = t.clientY - g.startY;

    if (!g.moved && Math.hypot(dx, dy) > SINGLE_TAP_MOVE_LIMIT) {
      g.moved = true;
    }

    if (g.mode === "pan") {
      const { maxX, maxY } = getPanBounds(transformRef.current.scale);
      setTx(clamp(g.startTx + dx, -maxX, maxX));
      setTy(clamp(g.startTy + dy, -maxY, maxY));
      return;
    }

    if (g.mode === "tap_or_drag" && g.moved) {
      if (Math.abs(dy) > Math.abs(dx) && dy > 0) {
        g.mode = "swipe_y";
      } else {
        g.mode = "swipe_x";
      }
    }

    if (g.mode === "swipe_x") {
      const atStart = index === 0 && dx > 0;
      const atEnd = index === items.length - 1 && dx < 0;
      setDragX(atStart || atEnd ? dx * 0.28 : dx);
    } else if (g.mode === "swipe_y") {
      setDragY(Math.max(0, dy));
    }
  };

  const onTouchEnd = (e: React.TouchEvent) => {
    const g = gestureRef.current;

    // If lifting one finger after a pinch while the other stays down, switch to pan seamlessly
    if (e.touches.length === 1 && g.mode === "pinch") {
      const remaining = e.touches[0];
      const { scale: curS, tx: curX, ty: curY } = transformRef.current;
      if (curS < 1.04) {
        setScale(1);
        setTx(0);
        setTy(0);
        g.mode = "none";
      } else {
        const { maxX, maxY } = getPanBounds(curS);
        const cx = clamp(curX, -maxX, maxX);
        const cy = clamp(curY, -maxY, maxY);
        setTx(cx);
        setTy(cy);
        g.mode = "pan";
        g.startX = remaining.clientX;
        g.startY = remaining.clientY;
        g.startTx = cx;
        g.startTy = cy;
      }
      return;
    }

    if (e.touches.length > 0) return;

    setIsInteracting(false);

    if (g.mode === "pinch") {
      const curS = transformRef.current.scale;
      if (curS < 1.04) {
        setScale(1);
        setTx(0);
        setTy(0);
      } else {
        const { maxX, maxY } = getPanBounds(curS);
        setTx((x) => clamp(x, -maxX, maxX));
        setTy((y) => clamp(y, -maxY, maxY));
      }
      g.mode = "none";
      return;
    }

    if (g.mode === "swipe_x") {
      if (dragX < -60 && index < items.length - 1) {
        onNavigate(index + 1);
      } else if (dragX > 60 && index > 0) {
        onNavigate(index - 1);
      }
      setDragX(0);
      g.mode = "none";
      return;
    }

    if (g.mode === "swipe_y") {
      if (dragY > 90) {
        onClose();
      } else {
        setDragY(0);
      }
      g.mode = "none";
      return;
    }

    // Handle single tap vs double tap
    if (!g.moved && g.maxTouches === 1) {
      const now = Date.now();
      const prev = lastTapRef.current;
      const dist = Math.hypot(g.startX - prev.x, g.startY - prev.y);
      if (now - prev.time < DOUBLE_TAP_DELAY && dist < 32) {
        if (tapTimerRef.current !== null) {
          window.clearTimeout(tapTimerRef.current);
          tapTimerRef.current = null;
        }
        lastTapRef.current = { time: 0, x: 0, y: 0 };
        if (transformRef.current.scale > 1.05) {
          setScale(1);
          setTx(0);
          setTy(0);
        } else {
          zoomAtPoint(DOUBLE_TAP_SCALE, g.startX, g.startY);
        }
      } else {
        lastTapRef.current = { time: now, x: g.startX, y: g.startY };
        if (tapTimerRef.current !== null) window.clearTimeout(tapTimerRef.current);
        tapTimerRef.current = window.setTimeout(() => {
          setHudVisible((v) => !v);
          tapTimerRef.current = null;
        }, DOUBLE_TAP_DELAY);
      }
    }

    g.mode = "none";
  };

  const onWheel = (e: React.WheelEvent) => {
    const delta = e.deltaY < 0 ? 1.18 : 0.85;
    setIsInteracting(false);
    zoomAtPoint(transformRef.current.scale * delta, e.clientX, e.clientY);
  };

  const dismissProgress = Math.min(1, dragY / 260);
  const bgOpacity = Math.max(0.2, 1 - dismissProgress * 0.78);
  const dismissScale = dragY > 0 ? 1 - dismissProgress * 0.14 : 1;
  const effectiveScale = scale * dismissScale;
  const effectiveTx = tx + dragX;
  const effectiveTy = ty + dragY;
  const showChrome = hudVisible && dragY <= 20;

  const displayW = naturalSize?.w ?? item.photo_width;
  const displayH = naturalSize?.h ?? item.photo_height;

  return (
    <div
      className="fullscreen-viewer"
      style={{ backgroundColor: `rgba(0, 0, 0, ${bgOpacity.toFixed(3)})` }}
      onTouchStart={onTouchStart}
      onTouchMove={onTouchMove}
      onTouchEnd={onTouchEnd}
      onTouchCancel={onTouchEnd}
      onWheel={onWheel}
    >
      {/* Top Floating Glass HUD */}
      <div
        className={`fs-hud-top ${showChrome ? "visible" : ""}`}
        onTouchStart={(e) => e.stopPropagation()}
        onTouchEnd={(e) => e.stopPropagation()}
      >
        <div className="fs-hud-group">
          <button
            className="fs-icon-btn"
            onClick={(e) => {
              e.stopPropagation();
              onClose();
            }}
            aria-label="Згорнути"
          >
            <Minimize2 size={18} />
          </button>
          <span className="fs-counter">
            {index + 1} / {items.length}
          </span>
          <span className={`ratio-badge ${fullLoaded ? "hd" : ""}`}>
            {fullLoaded ? (
              "HD ✓"
            ) : (
              <span style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                <Loader2 size={10} className="spin" /> SD
              </span>
            )}
          </span>
          {displayW && displayH ? (
            <span className="fs-res">
              {displayW}×{displayH}
            </span>
          ) : null}
        </div>

        <div className="fs-hud-group">
          <button className="fs-zoom-btn" onClick={toggleZoomButton}>
            {scale > 1.05 ? `${scale.toFixed(1)}×` : "1×"}
          </button>
          <button
            className={`fs-icon-btn ${landscapeLocked ? "active" : ""}`}
            onClick={toggleOrientation}
            title="Повернути екран"
            aria-label="Повернути екран"
          >
            <RotateCw size={17} />
          </button>
          <button
            className="fs-icon-btn"
            onClick={(e) => {
              e.stopPropagation();
              onClose();
            }}
            aria-label="Закрити"
          >
            <X size={19} />
          </button>
        </div>
      </div>

      {/* Pure Fullscreen Image Canvas */}
      <div className="fs-stage">
        <div
          className={`fs-transform-layer ${isInteracting ? "interacting" : ""}`}
          style={{
            transform: `translate3d(${effectiveTx}px, ${effectiveTy}px, 0) scale(${effectiveScale})`,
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
              className="fs-image fs-placeholder"
              draggable={false}
            />
          )}
          <img
            src={fullUrl}
            alt=""
            className="fs-image"
            style={{ opacity: fullLoaded ? 1 : 0 }}
            draggable={false}
            onLoad={(e) => {
              setNaturalSize({
                w: e.currentTarget.naturalWidth,
                h: e.currentTarget.naturalHeight,
              });
              setFullLoaded(true);
            }}
          />
        </div>

        {showChrome && scale <= 1.05 && index > 0 && (
          <button
            className="fs-side-btn left"
            onTouchStart={(e) => e.stopPropagation()}
            onTouchEnd={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onNavigate(index - 1);
            }}
            aria-label="Попереднє фото"
          >
            <ChevronLeft size={24} />
          </button>
        )}
        {showChrome && scale <= 1.05 && index < items.length - 1 && (
          <button
            className="fs-side-btn right"
            onTouchStart={(e) => e.stopPropagation()}
            onTouchEnd={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onNavigate(index + 1);
            }}
            aria-label="Наступне фото"
          >
            <ChevronRight size={24} />
          </button>
        )}
      </div>

      {/* Bottom Floating Pill Bar */}
      <div
        className={`fs-hud-bottom ${showChrome ? "visible" : ""}`}
        onTouchStart={(e) => e.stopPropagation()}
        onTouchEnd={(e) => e.stopPropagation()}
      >
        <div className="fs-bottom-pill">
          <button
            className={`fs-pill-action ${item.is_favorite ? "fav" : ""}`}
            onClick={(e) => {
              e.stopPropagation();
              onToggleFavorite(item);
            }}
            aria-label="Обране"
          >
            <Heart
              size={18}
              fill={item.is_favorite ? "#f43f5e" : "none"}
              color={item.is_favorite ? "#f43f5e" : "currentColor"}
            />
            <span>{item.is_favorite ? "Збережено" : "Обране"}</span>
          </button>

          <button
            className="fs-pill-action"
            onClick={handleSave}
            disabled={saving}
            aria-label="У галерею"
          >
            {saving ? <Loader2 size={18} className="spin" /> : <Download size={18} />}
            <span>{saving ? "..." : "Зберегти"}</span>
          </button>

          <button
            className="fs-pill-action"
            onClick={(e) => {
              e.stopPropagation();
              onClose();
            }}
            aria-label="Інфо та теги"
          >
            <Info size={18} />
            <span>Теги</span>
          </button>
        </div>
      </div>
    </div>
  );
};
