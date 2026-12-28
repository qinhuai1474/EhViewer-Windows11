import { useBackground, useIdle } from "./lib/background";
import { releaseThumbnails } from "./lib/ehimg";
import { SiteProvider } from "./lib/Site";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ComponentType } from "react";
import type { PageRoute, GalleryItem } from "./types";
import { Sidebar } from "./components/Sidebar";
import { HomePage } from "./pages/HomePage";
import { PopularPage } from "./pages/PopularPage";
import { DownloadsPage } from "./pages/DownloadsPage";
import { SettingsPage } from "./pages/SettingsPage";
import { GalleryView } from "./pages/viewer/GalleryView";
import "./App.css";

type PageProps = { onOpen?: (item: GalleryItem) => void };

const pages: Record<PageRoute, ComponentType<PageProps>> = {
  home: HomePage,
  popular: PopularPage,
  downloads: DownloadsPage,
  settings: SettingsPage,
};

type Cooldown = { until: number; estimated: boolean; save_failed: boolean };

function useCooldown() {
  const background = useBackground();
  const [state, setState] = useState<Cooldown>();
  const [checking, setChecking] = useState(false);
  const revision = useRef(0);
  const [notice, setNotice] = useState("");
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let alive = true;
    const update = (value: Cooldown | null) => {
      if (!alive) return;
      setNow(Date.now());
      revision.current++;
      setState(value ?? undefined);
      setNotice("");
    };
    let received = false;
    const off = listen<Cooldown>("site-cooldown", e => {
      received = true;
      update(e.payload);
    }).catch(() => undefined);
    void off.then(() => invoke<Cooldown | null>("site_cooldown")).then(value => { if (!received) update(value); }).catch(() => undefined);
    return () => { alive = false; void off.then(stop => stop?.()); };
  }, []);
  const remaining = state ? Math.ceil(state.until - now / 1000) : 0;
  const active = remaining > 0;
  useEffect(() => {
    if (!active || background) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [active, background]);
  if (!state || !active) return null;
  const time = [Math.floor(remaining / 3600), Math.floor(remaining / 60) % 60, remaining % 60]
    .map(n => String(n).padStart(2, "0")).join(":");
  const recheck = async () => {
    const start = revision.current;
    setChecking(true);
    setNotice("");
    try {
      await invoke("recheck_site");
      if (revision.current === start) setState(undefined);
    } catch (error) {
      if (revision.current === start) setNotice(typeof error === "string" ? error : "检查失败，请稍后再试");
    } finally {
      setChecking(false);
    }
  };
  return { ...state, time, checking, notice, recheck };
}

function App() {
  const idle = useIdle();
  useEffect(() => { if (idle) releaseThumbnails(); }, [idle]);
  const [route, setRoute] = useState<PageRoute>("home");
  const [openItem, setOpenItem] = useState<GalleryItem | null>(null);
  const Page = pages[route];
  const cooldown = useCooldown();
  const [downloadError, setDownloadError] = useState("");
  const [restriction, setRestriction] = useState("");
  useEffect(() => {
    const off = listen<string>("download-restricted", e => setRestriction(e.payload)).catch(() => undefined);
    const offError = listen<string>("download-error", e => setDownloadError(e.payload)).catch(() => undefined);
    return () => { void off.then(stop => stop?.()); void offError.then(stop => stop?.()); };
  }, []);

  useEffect(() => { if (cooldown) setRestriction(""); }, [cooldown?.until, restriction]);

  const openDetail = (item: GalleryItem) => setOpenItem(item);
  // Sidebar stays usable while a gallery is open: picking any section closes
  // the gallery and jumps straight there (no round-trip through the source page).
  const navigate = (r: PageRoute) => {
    setRoute(r);
    setOpenItem(null);
  };

  return (
    <div className="app">
      {cooldown && <div role="timer" style={{position:"fixed",bottom:12,left:"50%",transform:"translateX(-50%)",zIndex:9999,background:"#382b20",color:"#fff",padding:"8px 14px",borderRadius:8,pointerEvents:"none"}}>
        站点暂时封禁 · {cooldown.estimated ? "时长未知，本地暂停" : "剩余"} {cooldown.time} · 下载需手动恢复
        <button style={{pointerEvents:"auto",marginLeft:10}} disabled={cooldown.checking} onClick={cooldown.recheck}>
          {cooldown.checking ? "检查中…" : "重新检查连接"}
        </button>
        {cooldown.notice && <div role="status">{cooldown.notice}</div>}
        {cooldown.save_failed && " · 保存失败，请勿提前重启"}
      </div>}
      {(downloadError || (!cooldown && restriction)) && <div role="alert" style={{position:"fixed",top:16,left:"50%",transform:"translateX(-50%)",zIndex:9999,background:"#382b20",color:"#fff",padding:12,borderRadius:8}}>
        {downloadError || (restriction + "，下载队列已暂停。解除限制后请手动继续。")}
        <button onClick={()=>downloadError ? setDownloadError("") : setRestriction("")}>知道了</button>
      </div>}
      <Sidebar route={route} onNavigate={navigate} />
      <main className="content">
        {route === "settings" ? <SettingsPage /> : (
          <SiteProvider>
            {openItem
              ? <GalleryView item={openItem} onExit={() => setOpenItem(null)} />
              : <Page onOpen={openDetail} />}
          </SiteProvider>
        )}
      </main>
    </div>
  );
}

export default App;
