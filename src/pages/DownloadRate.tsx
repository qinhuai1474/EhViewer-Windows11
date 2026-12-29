import { useBackground } from "../lib/background";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { DownloadItem } from "../lib/types";

export function DownloadRate({ task }: { task?: DownloadItem }) {
  const page = useRef(0);
  page.current = task?.complete ?? 0;
  const [rates, setRates] = useState({ bytes: 0, pages: 0 });
  const background = useBackground();
  const gid = task?.gid;
  useEffect(() => {
    if (gid == null || background) return;
    let alive = true;
    let timer: number;
    const samples: { time: number; bytes: number; page: number }[] = [];
    async function sample() {
      try {
        const bytes = await invoke<number>("download_bytes");
        if (!alive) return;
        const time = performance.now();
        samples.push({ time, bytes, page: page.current });
        if (samples.length > 31) samples.shift();
        const recent = samples[Math.max(0, samples.length - 9)];
        const first = samples[0];
        setRates({
          bytes: (bytes - recent.bytes) * 1000 / Math.max(1, time - recent.time),
          pages: (page.current - first.page) * 1000 / Math.max(1, time - first.time),
        });
      } catch {
        samples.length = 0;
      } finally {
        if (alive) timer = window.setTimeout(sample, 1000);
      }
    }
    void sample();
    return () => { alive = false; window.clearTimeout(timer); };
  }, [gid, background]);
  const remaining = task ? Math.max(0, task.total - task.complete) : 0;
  const seconds = rates.pages > 0 && rates.bytes > 0 ? Math.ceil(remaining / rates.pages) : 0;
  const eta = seconds ? [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map(v => String(v).padStart(2, "0")).join(":") : "—";
  const speed = rates.bytes >= 1048576 ? (rates.bytes / 1048576).toFixed(2) + " MiB/s" : Math.round(rates.bytes / 1024) + " KiB/s";
  return <span className="dl-rate">{task && <>{speed} · 剩余 {remaining} 页{seconds > 0 && ` · 约 ${eta}`}</>}</span>;
}
