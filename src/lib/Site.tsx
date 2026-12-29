import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { settingsGet, settingsSet } from "./api";

type Preferences = { site: number; showJpn: boolean };
const Site = createContext<(Preferences & { setShowJpn: (enabled: boolean) => Promise<void> }) | null>(null);
export function useSite() {
  return useSitePreferences().site;
}

export function useSitePreferences() {
  const site = useContext(Site);
  if (site === null) throw new Error("站点设置尚未加载");
  return site;
}

// Leaving Settings mounts a fresh provider before any gallery requests are made.
export function SiteProvider({ children }: { children: ReactNode }) {
  const [prefs, setPrefs] = useState<Preferences | null>(null);
  const setShowJpn = async (enabled: boolean) => {
    await settingsSet("show_japanese_title", enabled);
    setPrefs(prev => prev && { ...prev, showJpn: enabled });
  };
  const [error, setError] = useState(false);
  useEffect(() => {
    let active = true;
    settingsGet().then(s => { if (active) setPrefs({ site: s.site, showJpn: s.config?.gallery_title === "j" }); })
      .catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, []);
  if (error) return <p role="alert">无法读取站点设置，请返回设置页重试。</p>;
  if (prefs === null) return <p>正在读取站点设置…</p>;
  return <Site.Provider value={{ ...prefs, setShowJpn }}>{children}</Site.Provider>;
}
