import { useBackground } from "../lib/background";
import { useCallback, useEffect, useState } from "react";
import type { CSSProperties, SyntheticEvent } from "react";
import { acquireImage } from "../lib/blobCache";
import { remoteImage } from "../lib/ehimg";

export interface ImageState {
  src?: string;
  error?: string;
}

/** Async source for a remote image URL, plus a retry handle. On failure `error`
 * is set to a user-facing backend message instead of silently blanking. */
export function useRemoteImage(
  url: string | undefined | null,
  lazy = false,
) {
  const background = useBackground();
  const [state, setState] = useState<ImageState>({});
  const [node, observe] = useState<HTMLElement | null>(null);
  const [visible, setVisible] = useState(!lazy);
  useEffect(() => {
    if (!lazy || !node) return;
    const io = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting),
      { rootMargin: "480px 0px" });
    io.observe(node);
    return () => io.disconnect();
  }, [node, lazy]);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let alive = true;
    setState({});
    if (!url || (lazy && !visible) || background) return;
    let lease: ReturnType<typeof acquireImage> | undefined;
    remoteImage(url)
      .then((d) => {
        if (alive) {
          lease = acquireImage(d);
          setState({ src: lease.src });
        }
      })
      .catch((e: Error) => {
        if (alive) setState({ error: e.message || "图片加载失败" });
      });
    return () => {
      alive = false;
      lease?.release();
    };
  }, [url, tick, lazy, visible, background]);
  const retry = useCallback(() => setTick((t) => t + 1), []);
  return { ...state, retry, observe: lazy ? observe : undefined };
}

interface RemoteImgProps {
  url: string | undefined | null;
  alt?: string;
  className?: string;
  style?: CSSProperties;
  loading?: "lazy" | "eager";
  onLoad?: (e: SyntheticEvent<HTMLImageElement>) => void;
}

function fallbackStyle(style?: CSSProperties): CSSProperties {
  return {
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    minHeight: 48,
    margin: "auto",
    padding: 8,
    boxSizing: "border-box",
    background: "transparent",
    border: "1px dashed var(--border-default)",
    borderRadius: 6,
    color: "var(--fg-muted)",
    fontSize: 12,
    cursor: "pointer",
    ...style,
  };
}

/** `<img>` that resolves its source via the backend `fetch_image` command. When
 * the backend reports an error (e.g. blocked image host / fetch failure) shows a
 * clickable "加载失败 · 重试" fallback with the real reason in the tooltip. */
export function RemoteImg({ url, alt, className, style, loading, onLoad }: RemoteImgProps) {
  const { src, error, retry, observe } = useRemoteImage(url, loading === "lazy");
  if (error) {
    return (
      <div ref={observe}
        className={className}
        style={fallbackStyle(style)}
        title={error}
        onClick={e => { e.stopPropagation(); retry(); }}
        role="button"
      >
        加载失败 · 重试
      </div>
    );
  }
  if (!src) {
    return <div ref={observe} className={`remote-pending ${className ?? ""}`} style={style} aria-label={alt || "加载中"} />;
  }
  return <img ref={observe} src={src} alt={alt ?? ""} className={className} style={style} loading={loading} onLoad={onLoad} />;
}
