import { invoke } from "@tauri-apps/api/core";
import { byName } from "../lib/nameOrder";
import { SplitPicker } from "./SplitGallery";
import { categories, previewRow } from "../lib/renamePreview";
import { useEffect, useMemo, useState } from "react";
import {
  cookieSave,
  cookieVerify,
  exportData,
  importData, previewImport, type ImportPreview,
  importTagTranslation,
  networkDiag,
  settingsGet,
  settingsSet,
  type NetDiag,
  renameGalleryDirs,
  DEFAULT_RENAME_TERMS,
  type RenameReport,
} from "../lib/api";
import type { AppSettings, CookiePair } from "../lib/types";
import "./settings.css";
import renameGroups from "../lib/renameTerms.json";

import renameRules from "../lib/renameRules.json";

const ruleMap = new Map(Object.entries(renameRules));
const termKey = (t: string) => t.startsWith("regex:") ? t : t.trim().toLowerCase();
const renameCategory = new Map(renameGroups.flatMap((g, index) =>
  [...g.terms, ...(g.optional ?? [])].map(term => [term, index] as const)));
const ruleHints = [
  "含汉化组与翻译署名", "含平台与商品编号", "含展会编号", "含制作署名",
  "含页数、分辨率、容量与 DPI", "默认保留版本信息，点击 ＋ 启用过滤", "保留独立日期和时间范围", "用引号输入多词短语",
];

const SITES = [
  { value: 0, label: "E-Hentai（公共）" },
  { value: 1, label: "ExHentai（需登录）" },
];
const DIRECTIONS = [
  { value: "ltr", label: "从左到右" },
  { value: "rtl", label: "从右到左" },
  { value: "vertical", label: "竖向滚动" },
];
const ZOOMS = [
  { value: "original", label: "原尺寸" },
  { value: "fit_width", label: "适配宽度" },
  { value: "fit_height", label: "适配高度" },
  { value: "fit_screen", label: "适配屏幕" },
  { value: "custom", label: "固定缩放" },
];
const THUMBS = [
  { value: 0, label: "默认" },
  { value: 1, label: "250" },
  { value: 2, label: "300" },
];
const STARTS = [
  { value: "first", label: "首页开始" },
  { value: "resume", label: "上次阅读位置" },
];
const PROXY_TYPES = [
  { value: 0, label: "直连" },
  { value: 1, label: "系统代理" },
  { value: 2, label: "HTTP 代理" },
  { value: 3, label: "SOCKS5 代理" },
];

export function SettingsPage() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [flash, setFlash] = useState<string | null>(null);
  const [memberId, setMemberId] = useState("");
  const [passHash, setPassHash] = useState("");
  const [igneous, setIgneous] = useState("");
  const [verifyMsg, setVerifyMsg] = useState<string | null>(null);
  const [pendingImport, setPendingImport] = useState<{ text: string; info: ImportPreview } | null>(null);
  const [importBusy, setImportBusy] = useState(false);
  const [importResult, setImportResult] = useState<string | null>(null);
  const [tagPath, setTagPath] = useState("");
  const [tagMsg, setTagMsg] = useState<string | null>(null);
  const [exportSensitive, setExportSensitive] = useState(false);
  const [diag, setDiag] = useState<NetDiag | null>(null);
  const [diagBusy, setDiagBusy] = useState(false);
  const [renameTerms, setRenameTerms] = useState<string[]>([]);
  const [pattern, setPattern] = useState("");
  const [ruleError, setRuleError] = useState("");
  const [authorInput, setAuthorInput] = useState("");
  const [authorError, setAuthorError] = useState("");
  const [savingTerms, setSavingTerms] = useState(false);
  const [termInput, setTermInput] = useState("");
  const [renamePreview, setRenamePreview] = useState<RenameReport | null>(null);
  const [organize, setOrganize] = useState<"split" | "merge">();
  const [renameBusy, setRenameBusy] = useState(false);

  useEffect(() => {
    settingsGet().then(setSettings).catch((e) => setErr(String(e)));
  }, []);
  useEffect(() => {
    if (settings?.tag_translation_file) setTagPath(settings.tag_translation_file);
  }, [settings]);
  useEffect(() => {
    if (!settings) return;
    setRenameTerms(
      settings.rename_filter_terms?.length ? settings.rename_filter_terms.filter(t => t !== "regex-off:") : DEFAULT_RENAME_TERMS,
    );
  }, [settings]);

  const apply = (key: keyof AppSettings | string, value: unknown) => {
    setSettings((prev) => (prev ? { ...prev, [key]: value } : prev));
    setFlash(null);
    settingsSet(key, value)
      .then((s) => {
        setSettings(s);
        setFlash("已保存");
      })
      .catch((e) => setErr(String(e)));
  };

  const saveCookies = () => {
    const pairs: CookiePair[] = [];
    if (memberId.trim()) pairs.push({ name: "ipb_member_id", value: memberId.trim() });
    if (passHash.trim()) pairs.push({ name: "ipb_pass_hash", value: passHash.trim() });
    if (igneous.trim()) pairs.push({ name: "igneous", value: igneous.trim() });
    if (!settings) return;
    cookieSave(settings.site, pairs)
      .then((s) => {
        setSettings(s);
        setErr(null);
        setFlash("Cookie 已保存（写入时以 DPAPI 加密）");
      })
      .catch((e) => setErr(String(e)));
  };

  const verifySite = () => {
    if (!settings) return;
    setVerifyMsg("验证中…");
    cookieVerify(settings.site)
      .then((r) => setVerifyMsg(r.message))
      .catch((e) => setVerifyMsg(String(e)));
  };

  const importTags = async () => {
    if (!tagPath.trim()) {
      setTagMsg("请先填写翻译库文件路径");
      return;
    }
    try {
      const r = await importTagTranslation(tagPath.trim());
      setTagMsg(`已导入 tag 翻译库（${r.count} 条）`);
      settingsGet().then(setSettings).catch((e) => setErr(String(e)));
    } catch (e) {
      setErr(String(e));
    }
  };

  const doExport = async () => {
    try {
      const json = await exportData(exportSensitive);
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `ehviewer-backup-${new Date().toISOString().slice(0, 10)}.json`;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      setFlash(
        exportSensitive
          ? "已导出（包含 Cookie、H@H 凭据和本机路径，请勿分享）"
          : "已导出安全备份（不含 Cookie、凭据和本机路径）",
      );
      setErr(null);
    } catch (e) {
      setErr(String(e));
    }
  };

  const runNetworkDiag = async () => {
    if (diagBusy) return;
    setDiagBusy(true);
    setDiag(null);
    try {
      const r = await networkDiag();
      setDiag(r);
    } catch (e) {
      setErr(String(e));
    } finally {
      setDiagBusy(false);
    }
  };

  const saveAuthors = async (names: string[], added = false) => {
    if (savingTerms) return;
    setSavingTerms(true);
    setAuthorError("");
    try {
      setSettings(await settingsSet("favorite_authors", names));
      setRenamePreview(null);
      if (added) setAuthorInput("");
      setFlash("已保存");
    } catch (e) {
      setAuthorError(String(e));
    } finally {
      setSavingTerms(false);
    }
  };

  const applyRenameTerms = async (terms: string[]) => {
    if (savingTerms) return false;
    setSavingTerms(true);
    setRuleError("");
    try {
      setSettings(await settingsSet("rename_filter_terms", terms));
      setRenamePreview(null);
      setFlash("已保存");
      return true;
    } catch (e) {
      setRuleError(String(e));
      return false;
    } finally {
      setSavingTerms(false);
    }
  };

  const mergeTerms = async (added: string[]) => {
    const seen = new Set(renameTerms.map(termKey));
    const next = [...renameTerms];
    for (const term of added) {
      const key = termKey(term);
      if (!key || seen.has(key)) continue;
      seen.add(key);
      next.push(term);
    }
    if (next.length === renameTerms.length) {
      setRuleError("标签或正则已存在");
      return false;
    }
    return applyRenameTerms(next);
  };

  const addPattern = async () => {
    if (pattern.trim() && await mergeTerms(["regex:" + pattern.trim()])) setPattern("");
  };

  const addTerm = async () => {
    const parts = (termInput.match(/"[^"]+"|“[^”]+”|[^\s,，;；]+/g) ?? [])
      .map(t => t.replace(/^["“]|["”]$/g, "").trim().toLowerCase())
      .filter(Boolean);
    if (parts.some(t => t.startsWith("regex:") || t === "regex-off:")) {
      setRuleError("请使用下方的自定义正则输入框");
      return;
    }
    if (parts.length && await mergeTerms(parts)) setTermInput("");
  };

  const removeTerm = (t: string) => {
    const next = renameTerms.filter(x => x !== t);
    // An empty settings array restores defaults.
    return applyRenameTerms(next.length ? next : ["regex-off:"]);
  };

  const resetTerms = async () => {
    if (await applyRenameTerms([])) {
      setTermInput("");
      setPattern("");
    }
  };

  const scanPreview = async () => {
    setRenameBusy(true);
    setErr(null);
    try {
      setRenamePreview(await renameGalleryDirs(true));
    } catch (e) {
      setErr(String(e));
    } finally {
      setRenameBusy(false);
    }
  };

  const confirmRename = async (rows: number[]) => {
    if (!renamePreview) return;
    setRenameBusy(true);
    setErr(null);
    try {
      const r = await renameGalleryDirs(false,rows);
      setRenamePreview(null);
      setFlash(`已重命名 ${r.renamed} 项（跳过 ${r.skipped}，失败 ${r.failed}）`);
    } catch (e) {
      setErr(String(e));
    } finally {
      setRenameBusy(false);
    }
  };

  const onImportFile = async (file: File | null) => {
    if (!file) return;
    setImportBusy(true);
    setPendingImport(null);
    setImportResult(null);
    setErr(null);
    try {
      const text = await file.text();
      const info = await previewImport(text);
      setPendingImport({ text, info });
    } catch (e) {
      setImportResult(e instanceof SyntaxError ? "无法解析备份文件" : String(e));
    } finally { setImportBusy(false); }
  };

  const confirmImport = async () => {
    if (!pendingImport || importBusy) return;
    setImportBusy(true);
    const { text, info } = pendingImport;
    setPendingImport(null);
    try {
      const r = await importData(text, info.full ? info.existing : undefined);
      setImportResult(`导入完成：下载 ${r.importedDownloads} 项，阅读记录 ${r.importedProgress} 项`);
      setErr(null);
      settingsGet().then((s) => setSettings(s)).catch((e) => setErr(String(e)));
    } catch (e) {
      setImportResult(String(e));
    } finally { setImportBusy(false); }
  };

  if (organize) return <SplitPicker merge={organize === "merge"} back={() => setOrganize(undefined)} />;
  if (!settings) {
    return (
      <section className="page">
        <h1 className="page-title">设置</h1>
        {err ? <p className="st-err">{err}</p> : <p className="page-hint">加载设置…</p>}
      </section>
    );
  }

  const s = settings;
  const authors = s.favorite_authors ?? [];
  const pendingAuthors = authorInput.split(/[,，\r\n]+/).map(name => name.trim()).filter(Boolean);
  const addAuthors = () => {
    if (pendingAuthors.length) void saveAuthors([...authors, ...pendingAuthors], true);
  };

  return (
    <section className="page settings">
      <div className="st-head">
        <h1 className="page-title">设置</h1>
        {flash && <span className="st-flash">{flash}</span>}
      </div>
      {err && <p className="st-err">{err}</p>}

      <Section title="画廊重命名、拆分与合并">
        <p className="st-hint">
          {s.rename_scan_all ? "递归处理含图片或画廊标记的子目录，包括已改名的画廊。" : "仅处理带画廊标记的 gid-标题 文件夹。"}
          成功改名后移出对应下载记录，保留图片。
        </p>
        <ScanPath value={s.rename_scan_dir ?? ""} save={v=>apply("rename_scan_dir",v)} error={setErr} />
        <CollapseSection title="收藏作者标签">
          <fieldset className="rn-library" disabled={savingTerms || renameBusy}>
            {authors.length > 0 && <div className="rn-terms">
              {byName(authors).map(name => <span className="rn-chip" key={name}>
                <span style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{name}</span>
                <button aria-label={`移除收藏作者 ${name}`} onClick={() => saveAuthors(authors.filter(a => a !== name))}>×</button>
              </span>)}
            </div>}
            <div className="rn-add">
              <textarea aria-label="收藏作者标签" className="rn-input" autoComplete="off" spellCheck={false}
                rows={3} style={{ resize: "vertical" }} placeholder="用逗号或换行分隔，自动去重，保留名字中的空格"
                value={authorInput} onChange={e => { setAuthorInput(e.target.value); setAuthorError(""); }}
                onKeyDown={e => {
                  if (e.key === "Enter" && e.ctrlKey && !e.nativeEvent.isComposing) {
                    e.preventDefault();
                    addAuthors();
                  }
                }} />
              <button disabled={!pendingAuthors.length} onClick={addAuthors} title="Ctrl + Enter">添加作者</button>
            </div>
            {authorError && <p role="alert">{authorError}</p>}
          </fieldset>
        </CollapseSection>
        <CollapseSection title="标签库（过滤无用标签）">
          <fieldset className="rn-library" disabled={savingTerms}>
          <div className="rn-groups">
            {renameGroups.map(({ title, optional }, index) => {
              const terms = renameTerms.filter(t =>
                (renameCategory.get(t.toLowerCase()) ?? renameGroups.length - 1) === index);
              return (
                <details className="rn-group" key={title}>
                  <summary>{title} <span>{terms.length}</span></summary>
                  {ruleHints[index] && <p className="st-hint">{ruleHints[index]}</p>}
                  <div className="rn-terms">
                    {terms.filter(t => !t.startsWith("regex:") && !ruleMap.has(t.toLowerCase())).map(t => (
                      <span key={t} className="rn-chip">
                        {t}
                        <button onClick={() => removeTerm(t)} aria-label={`移除 ${t}`}>×</button>
                      </span>
                    ))}
                  </div>
                  {optional && <div className="rn-terms">
                    {optional.filter(t => !terms.includes(t)).map(t => (
                      <button key={t} className="rn-chip" aria-label={`启用过滤 ${t}`}
                        onClick={() => mergeTerms([t])}>＋ {t}</button>
                    ))}
                  </div>}
                  {terms.map(t => {
                    const custom = t.startsWith("regex:");
                    const rules = custom ? [t.slice(6)] : ruleMap.get(t.toLowerCase());
                    if (!rules) return null;
                    return (
                      <div key={t} className="rn-rule">
                        <strong>{custom ? "自定义正则" : t}</strong>
                        <div>{rules.map(r => <code key={r}>{r}</code>)}</div>
                        <button onClick={() => removeTerm(t)} aria-label={custom ? "移除 " + t.slice(6) : "移除 " + t}>×</button>
                      </div>
                    );
                  })}
                </details>
              );
            })}
          </div>
          <div className="rn-add">
            <input
              className="rn-input"
              placeholder="空格或逗号分隔，短语用引号，如 “full color”"
              value={termInput}
              onChange={(e) => setTermInput(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && addTerm()}
            />
            <button onClick={addTerm} disabled={!termInput.trim()}>添加</button>
            <button title="保留自定义标签，并补回缺少的默认标签" onClick={() => mergeTerms(DEFAULT_RENAME_TERMS)}>补全默认</button>
            <button onClick={resetTerms}>重置为默认</button>
          </div>
          <div className="rn-add">
            <input className="rn-input" aria-label="自定义正则" spellCheck={false}
              placeholder="自定义正则（Rust，匹配完整括号内容）如 (?i)sample\s+\d+"
              value={pattern} onChange={e => setPattern(e.target.value)}
              onKeyDown={e => e.key === "Enter" && !e.nativeEvent.isComposing && addPattern()} />
            <button disabled={!pattern.trim()} onClick={addPattern}>添加正则</button>
          </div>
          {ruleError && <p role="alert">{ruleError}</p>}
          </fieldset>
        </CollapseSection>
        <div className="st-actions">
          <button className="primary" onClick={scanPreview} disabled={renameBusy || savingTerms}>
            {renameBusy ? "处理中…" : "扫描并预览"}
          </button>
          <button disabled={renameBusy} onClick={() => setOrganize("split")}>拆分</button>
          <button disabled={renameBusy} onClick={() => setOrganize("merge")}>合并</button>
          <label className="st-field st-switch" style={{ marginLeft: "auto" }}>
            <span>整体扫描重命名</span>
            <input type="checkbox" checked={!!s.rename_scan_all} disabled={renameBusy}
              onChange={e => apply("rename_scan_all", e.target.checked)} />
          </label>
        </div>
        <p className="st-hint">先扫描预览再执行；取消不会有任何改动。</p>
      </Section>

      <Section title="站点与登录">
        <div className="st-grid">
          <SelectSetting label="站点" value={s.site} options={SITES} onChange={(v) => apply("site", Number(v))} />
        </div>
        <div className="st-cookie">
          <div className="st-title-sub">身份 Cookie（EX 站点访问受限画廊）</div>
          <div className="st-grid">
            <CookieInput label="ipb_member_id" value={memberId} onChange={setMemberId} />
            <CookieInput label="ipb_pass_hash" value={passHash} onChange={setPassHash} />
            <CookieInput label="igneous" value={igneous} onChange={setIgneous} />
          </div>
          <div className="st-actions">
            <button onClick={saveCookies}>保存 Cookie</button>
            <button onClick={verifySite}>验证站点</button>
            {verifyMsg && <span className="st-hint">{verifyMsg}</span>}
          </div>
        </div>
      </Section>

      <Section title="网络与代理">
        <div className="st-grid">
          <SelectSetting label="代理类型" value={s.proxy_type} options={PROXY_TYPES} onChange={(v) => apply("proxy_type", Number(v))} />
          <TextSetting label="代理地址（host:port，HTTP/SOCKS5 时使用）" placeholder={s.proxy_type === 3 ? "127.0.0.1:1080" : "127.0.0.1:7890"} value={s.proxy_url ?? ""} onChange={(v) => apply("proxy_url", v)} />
          <NumberSetting label="请求超时（秒）" value={s.timeout_secs} onChange={(v) => apply("timeout_secs", Math.max(1, v))} />
          <SwitchSetting label="使用内置站点 IP 表" checked={s.use_builtin_hosts} onChange={(v) => apply("use_builtin_hosts", v)} />
          <TextSetting label="DoH 解析器" value={s.doh_url} onChange={(v) => apply("doh_url", v)} />
          <TextSetting label="自定义 Host（自建镜像，留空禁用）" value={s.custom_host ?? ""} onChange={(v) => apply("custom_host", v)} />
          <TextAreaSetting label="自定义 Hosts（每行：域名 IP[,IP…]，优先级最高）" value={s.hosts_override} onChange={(v) => apply("hosts_override", v)} />
        </div>
        <p className="st-hint">内置站点 IP 表 + DoH 可缓解 DNS 污染导致的连接失败；若直连提示 SNI-DPI 阻断，请选择 HTTP/SOCKS5 代理或开启系统代理。自定义 Hosts 会最优先采用。</p>
        <div className="st-actions">
          <button onClick={runNetworkDiag} disabled={diagBusy}>{diagBusy ? "诊断中…" : "网络诊断"}</button>
        </div>
        {diag && (
          <div className="st-diag">
            <p className="st-hint">表站首页（{diag.proxy ? "代理" : "固定 IPv4"}） · {diag.ok ? "列表正常" : "未通过检查，见下方"} · 未检查详情页和登录状态</p>
            <div className="st-diag-list">
              {diag.steps.map((st, i) => (
                <div key={i} className="st-diag-row">
                  <span className="st-diag-label">{st.label}</span>
                  <span className={"st-diag-status " + (st.status === "失败" || st.status.includes("污染") || st.status.includes("超时") || st.status.includes("无候选") || st.status.includes("被拒") || st.status === "端口拒绝" ? "bad" : "")}>
                    {st.status}
                  </span>
                  <span className="st-diag-detail">{st.detail}</span>
                </div>
              ))}
            </div>
          </div>
        )}
      </Section>

      <Section title="浏览与标签">
        <div className="st-grid">
          <SelectSetting label="缩略图分辨率" value={s.thumb_resolution} options={THUMBS} onChange={(v) => apply("thumb_resolution", Number(v))} />
          <NumberSetting label="图片缓存（MB）" value={s.image_cache_size_mb} onChange={(v) => apply("image_cache_size_mb", Math.max(1, v))} />
          <SwitchSetting label="启用标签翻译" checked={s.tag_translation_enabled} onChange={(v) => apply("tag_translation_enabled", v)} />
        </div>
        <div className="st-cookie">
          <div className="st-title-sub">Tag 翻译库（EhTagDatabase 二进制，可选）</div>
          <div className="st-actions">
            <input
              className="st-tagpath"
              placeholder="例：C:/…/data.bin"
              value={tagPath}
              onChange={(e) => setTagPath(e.target.value)}
            />
            <button onClick={importTags}>导入</button>
            {tagMsg && <span className="st-hint">{tagMsg}</span>}
          </div>
        </div>
      </Section>

      <Section title="阅读">
        <div className="st-grid">
          <SelectSetting label="翻页方向" value={s.reading_direction} options={DIRECTIONS} onChange={(v) => apply("reading_direction", v)} />
          <SelectSetting label="缩放模式" value={s.zoom_mode} options={ZOOMS} onChange={(v) => apply("zoom_mode", v)} />
          <SelectSetting label="起始位置" value={s.reading_start_position} options={STARTS} onChange={(v) => apply("reading_start_position", v)} />
          <NumberSetting label="纵向预载页数（0–20）" value={s.reading_vertical_preload} onChange={(v) => apply("reading_vertical_preload", Math.max(0, Math.min(20, Math.round(v))))} />
        </div>
      </Section>

      <Section title="下载与重试">
        <div className="st-grid">
          <TextSetting label="下载目录" value={s.download_dir ?? ""} placeholder="留空使用 图片/EhViewer" onChange={(v) => apply("download_dir", v)} />
          <SwitchSetting label="始终下载原图" checked={s.download_always_original} onChange={(v) => apply("download_always_original", v)} />
          <NumberSetting label="并发线程数（1–10）" value={s.download_threads} onChange={(v) => apply("download_threads", Math.max(1, Math.min(10, v)))} />
          <NumberSetting label="下载间隔（秒）" value={s.download_interval_secs} onChange={(v) => apply("download_interval_secs", Math.max(0, v))} />
          <NumberSetting label="单页下载重试次数（默认 5）" value={s.max_retries} onChange={(v) => apply("max_retries", Math.min(4294967295, Math.max(0, Math.trunc(v))))} />
          <NumberSetting label="队列循环重试次数（默认 5）" value={s.queue_retries} onChange={(v) => apply("queue_retries", Math.min(4294967295, Math.max(0, Math.trunc(v))))} />
          <SwitchSetting label="图片地址预解析（下次启动下载生效）" checked={s.download_lookahead} onChange={(v) => apply("download_lookahead", v)} />
          <SwitchSetting label="关闭主界面时最小化到托盘（后台下载）" checked={s.close_to_tray} onChange={(v) => apply("close_to_tray", v)} />
        </div>
        <p className="st-hint">单页重试用尽后，画廊排到队尾再补缺页。队列重试用尽后停止该画廊。设为 0 可关闭对应重试，站点受限时仍暂停整个队列。</p>
      </Section>

      <Section title="下载列表与归档">
        <div className="st-grid">
          <NumberSetting label="下载页每页条数（默认 9）" value={s.download_list_page_size} onChange={(v) => apply("download_list_page_size", Math.max(1, Math.round(v)))} />
          <SwitchSetting label="下载页显示缩略图" checked={s.download_show_thumb} onChange={(v) => apply("download_show_thumb", v)} />
          <SwitchSetting label="建立已下载画廊索引" checked={s.download_index_enabled} onChange={(v) => apply("download_index_enabled", v)} />
          <IndexTools enabled={s.download_index_enabled} />
          <SwitchSetting label="已完成归档" checked={s.download_archive_completed} onChange={(v) => apply("download_archive_completed", v)} />
        </div>
        <p className="st-hint">
          “已完成归档”会把“默认”标签中的已完成项目移动到“已完成”标签；关闭后不会移回。
        </p>
      </Section>

      <Section title="备份与隐私">
        <label className="st-field st-switch">
          <span>导出时包含 Cookie、H@H 凭据、本机路径和浏览历史</span>
          <input
            type="checkbox"
            checked={exportSensitive}
            onChange={(e) => setExportSensitive(e.target.checked)}
          />
        </label>
        <p className="st-hint">
          默认关闭。开启后备份可能包含可直接登录的会话凭据和完整画廊历史，只应保存在受信任的本地位置。
        </p>
        <div className="st-actions">
          <button onClick={doExport}>导出数据</button>
          <label className="st-file">
            导入数据
            <input type="file" accept=".json,application/json" disabled={importBusy} onChange={(e) => { void onImportFile(e.target.files?.[0] ?? null); e.target.value = ""; }} />
          </label>
        </div>
        {pendingImport && (
          <div role="alert">
            <p>{pendingImport.info.full
              ? `将用备份中的 ${pendingImport.info.downloads} 条下载记录替换现有 ${pendingImport.info.existing} 条记录，并恢复登录信息、设置及 ${pendingImport.info.progress} 条阅读进度。图片文件不会随备份恢复。请仅导入可信备份。`
              : "将更新偏好设置，保留登录信息、本地路径、下载队列和阅读记录。"}</p>
            <div className="st-actions">
              <button onClick={confirmImport}>{pendingImport.info.full ? "确认替换并导入" : "确认导入"}</button>
              <button onClick={() => setPendingImport(null)}>取消</button>
            </div>
          </div>
        )}
        {importResult && <p className="st-hint">{importResult}</p>}
      </Section>


      {renamePreview && (
        <RenamePreviewModal
          report={renamePreview}
          busy={renameBusy}
          onConfirm={confirmRename}
          onClose={() => setRenamePreview(null)}
        />
      )}
    </section>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="st-section">
      <h2 className="st-title">{title}</h2>
      {children}
    </section>
  );
}

function CollapseSection({
  title,
  defaultOpen = false,
  children,
}: {
  title: string;
  defaultOpen?: boolean;
  children: React.ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <section className="st-section">
      <button
        className="st-collapse-head"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
      >
        <span className="st-collapse-title">{title}</span>
        <span className="st-collapse-arrow">{open ? "▾" : "▸"}</span>
      </button>
      {open && children}
    </section>
  );
}

function RenamePreviewModal({
  report,
  busy,
  onConfirm,
  onClose,
}: {
  report: RenameReport;
  busy: boolean;
  onConfirm: (rows:number[]) => void;
  onClose: () => void;
}) {
  const [filter, setFilter] = useState("全部");
  const rows = useMemo(() => report.entries.map(previewRow), [report.entries]);
  const [selected, setSelected] = useState(() => new Set(rows.filter(r => r.selectable).map(r => r.i)));
  const visible = filter === "全部" ? rows : rows.filter(r => r.category === filter);
  const available = visible.filter(r => r.selectable).map(r => r.i);
  const allSelected = available.length > 0 && available.every(i => selected.has(i));
  const toggle = (ids: number[], remove: boolean) => {
    if (busy) return;
    setSelected(prev => {
      const next = new Set(prev);
      for (const id of ids) {
        if (remove) next.delete(id);
        else next.add(id);
      }
      return next;
    });
  };
  return (
    <div className="rn-modal-backdrop" onMouseDown={busy ? undefined : onClose}>
      <div className="rn-modal" role="dialog" aria-modal="true" aria-label="重命名预览" onMouseDown={e => e.stopPropagation()}>
        <div className="rn-modal-title">
          <span>重命名预览</span>
          <select aria-label="筛选重命名预览" value={filter} onChange={e=>setFilter(e.target.value)}>
            {categories.map(label => <option key={label}>{label}</option>)}
          </select>
          <button disabled={busy || !available.length} onClick={() => toggle(available, allSelected)}>
            {allSelected ? "取消全选" : "全选"}
          </button>
        </div>
        <div className="rn-modal-scroll">
          <table className="rn-preview">
            <thead>
              <tr>
                <th>重命名前</th>
                <th>重命名后</th>
                <th>状态</th>
              </tr>
            </thead>
            <tbody>
              {visible.map(({ e, i, selectable, text }) => (
                <tr key={`${e.gid}-${i}`}
                  className={selectable ? "rn-choice" : undefined}
                  aria-selected={selectable ? selected.has(i) : undefined}
                  tabIndex={selectable && !busy ? 0 : undefined}
                  onClick={selectable ? () => toggle([i], selected.has(i)) : undefined}
                  onKeyDown={event => {
                    if (event.key === " " || event.key === "Enter") {
                      event.preventDefault();
                      if (selectable && !event.repeat) toggle([i], selected.has(i));
                    }
                  }}>
                  <td className={`rn-old${e.status === "skipped" ? " skip" : ""}`}>{e.oldName}</td>
                  <td className="rn-new">{e.newName || "—"}</td>
                  <td className={`rn-status ${selectable && e.collision ? "collision" : e.status}`}>
                    {text}
                  </td>
                </tr>
              ))}
              {visible.length === 0 && (
                <tr>
                  <td colSpan={3} className="rn-empty">没有符合条件的画廊。</td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
        <div className="rn-modal-actions">
          <span aria-live="polite">将重命名 {selected.size} 项</span>
          <button onClick={onClose} disabled={busy}>取消</button>
          <button className="danger" onClick={()=>onConfirm([...selected])} disabled={busy || !selected.size}>
            {busy ? "处理中…" : "确认重命名"}
          </button>
        </div>
      </div>
    </div>
  );
}

function SelectSetting(props: {
  label: string;
  value: string | number;
  options: { value: string | number; label: string }[];
  onChange: (v: any) => void;
}) {
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <select value={props.value} onChange={(e) => props.onChange(e.target.value)}>
        {props.options.map((o) => (
          <option key={o.value} value={o.value}>{o.label}</option>
        ))}
      </select>
    </label>
  );
}

function SwitchSetting(props: { label: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="st-field st-switch">
      <span>{props.label}</span>
      <input type="checkbox" checked={props.checked} onChange={(e) => props.onChange(e.target.checked)} />
    </label>
  );
}

function CookieInput(props: { label: string; value: string; onChange: (v: string) => void }) {
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <input type="text" value={props.value} onChange={(e) => props.onChange(e.target.value)} />
    </label>
  );
}

function TextSetting(props: { label: string; value: string; placeholder?: string; onChange: (v: string) => void }) {
  const [draft, setDraft] = useState(props.value);
  useEffect(() => setDraft(props.value), [props.value]);
  const commit = () => props.onChange(draft);
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <input
        type="text"
        value={draft}
        placeholder={props.placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

function NumberSetting(props: { label: string; value: number; onChange: (v: number) => void }) {
  const [draft, setDraft] = useState(String(props.value));
  useEffect(() => setDraft(String(props.value)), [props.value]);
  const commit = () => props.onChange(Number(draft) || 0);
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <input
        type="number"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

function TextAreaSetting(props: { label: string; value: string; placeholder?: string; onChange: (v: string) => void }) {
  const [draft, setDraft] = useState(props.value);
  useEffect(() => setDraft(props.value), [props.value]);
  const commit = () => props.onChange(draft);
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <textarea
        value={draft}
        rows={4}
        placeholder={props.placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
      />
    </label>
  );
}

function ScanPath({value,save,error}:{value:string;save:(v:string)=>void;error:(v:string)=>void}) {
  const [path,setPath]=useState(value);
  useEffect(()=>setPath(value),[value]);
  return <div className="scan-path">
    <label htmlFor="scan-dir">扫描目录（固定路径）</label>
    <div>
      <input id="scan-dir" value={path} placeholder="留空使用下载根目录" onChange={e=>setPath(e.target.value)}
        onBlur={()=>{if(path!==value)save(path)}} onKeyDown={e=>{if(e.key==="Enter")e.currentTarget.blur()}} />
      <button title="打开所在文件夹" aria-label="打开所在文件夹" onClick={()=>invoke("open_scan_folder",{path}).catch(e=>error(String(e)))}>
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round"><path d="M3 19V5h7l2 3h9v3M3 19l3-8h17l-3 8Z"/></svg>
      </button>
    </div>
  </div>;
}

function IndexTools({enabled}:{enabled:boolean}){
  const [stats,setStats]=useState<[number,number]>();
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState("");
  async function run(action:string){
    if(action!=="stats"&&!window.confirm(action==="clear"?"清空已下载索引？保留图片和下载队列。":"用已完成任务和本地画廊标记替换索引？无法找到的旧记录将移除。"))return;
    setBusy(true);setError("");
    try{setStats(await invoke<[number,number]>("manage_index",{action}))}
    catch(e){setError(String(e))}finally{setBusy(false)}
  }
  useEffect(()=>{void run("stats")},[enabled]);
  return <div className="st-actions index-tools">
    <span>{busy?"处理中…":stats?stats[0]+" 条 · 约 "+(stats[1]/1024).toFixed(1)+" KiB":""}</span>
    <button disabled={busy} onClick={()=>run("stats")}>刷新</button>
    <button disabled={busy||!enabled} onClick={()=>run("rebuild")}>重建索引</button>
    <button disabled={busy} onClick={()=>run("clear")}>清空索引</button>
    {error&&<span role="alert">{error}</span>}
  </div>
}
