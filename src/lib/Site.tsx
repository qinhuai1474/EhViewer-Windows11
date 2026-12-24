import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { settingsGet } from "./api";

const Site = createContext<number | null>(null);
export function useSite() {
  const site = useContext(Site);
  if (site === null) throw new Error("站点设置尚未加载");
  return site;
}

// Leaving Settings mounts a fresh provider before any gallery requests are made.
export function SiteProvider({ children }: { children: ReactNode }) {
  const [site, setSite] = useState<number | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    let active = true;
    settingsGet().then(s => { if (active) setSite(s.site); })
      .catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, []);
  if (error) return <p role="alert">无法读取站点设置，请返回设置页重试。</p>;
  if (site === null) return <p>正在读取站点设置…</p>;
  return <Site.Provider value={site}>{children}</Site.Provider>;
}
