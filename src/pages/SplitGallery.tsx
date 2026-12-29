import { Skeleton } from "../components/Skeleton";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { revealItemInDir } from "@tauri-apps/plugin-opener";


import "./split.css";

type Part = { start: number; name: string };
const pad = (n: number) => String(n).padStart(2, "0");
const valid = (starts: number[], total: number) => starts[0] === 1 &&
  starts.every((n, i) => Number.isInteger(n) && n <= total && n > (starts[i - 1] ?? 0));

type Source = { gid: number; total: number; folder: string; label: string; title: string };

export function SplitPicker({back, merge}: {back: () => void; merge: boolean}) {
  const [items, setItems] = useState<Source[]>([]);
  const [label, setLabel] = useState("已完成");
  const [query, setQuery] = useState("");
  const [current, setCurrent] = useState<Source>();
  const [status, setStatus] = useState("扫描中…");
  const [revision, refresh] = useState(0);
  useEffect(() => {
    let alive = true;
    setStatus("扫描中…");
    invoke<Source[]>(merge ? "merge_sources" : "split_sources").then(rows => {
      if (!alive) return;
      setItems(rows);
      setStatus("");
    }).catch(e => { if (alive) setStatus(String(e)); });
    return () => { alive = false; };
  }, [revision, merge]);
  if (current) return <SplitGallery item={current} back={() => {setCurrent(undefined); refresh(r=>r+1)}} />;
  const labels = Array.from(new Set(["已完成", "默认", ...items.map(i => i.label)]));
  const rows = items.filter(i => i.label === label && i.folder.toLowerCase().includes(query.trim().toLowerCase()));
  if (merge) return <MergeGallery key={revision} {...{back, rows, labels, label, query, status, setLabel, setQuery}}
    refresh={() => refresh(r => r + 1)} />;
  return <div className="split-ui">
    <header><button onClick={back}>← 设置</button><h1>画廊拆分</h1>
      <button className="push" onClick={()=>refresh(r=>r+1)}>刷新</button></header>
    <section>
      <div className="head">
        <select aria-label="下载目录" value={label} onChange={e=>{setLabel(e.target.value);setQuery("")}}>
          {labels.map(l=><option key={l}>{l}</option>)}
        </select>
        <input style={{flex:1}} autoComplete="off" spellCheck={false} placeholder="搜索文件夹" value={query} onChange={e=>setQuery(e.target.value)}/>
        <small>{rows.length} 项</small>
      </div>
      {status === "扫描中…" ? <Skeleton view="folders" /> : status || !rows.length ? <p className="group dim">{status || "未找到可拆分的画廊"}</p> :
        rows.map(item=><button key={item.folder} className="split-source" onClick={()=>setCurrent(item)}>
          <span>{item.folder}</span><small>{item.total} 页　›</small>
        </button>)}
    </section>
  </div>;
}

function SplitGallery({item, back}: {item: Source; back: () => void}) {
  const {gid, title, total, label, folder} = item;
  const [parts, setParts] = useState<Part[]>([{start: 1, name: title}]);
  const [index, select] = useState(0);
  const [error, fail] = useState("");
  const [showThumbs, setShowThumbs] = useState(false);
  const [bulk, setBulk] = useState("");
  const [busy, setBusy] = useState(false);
  const [output, setOutput] = useState("");
  const [keepOriginal, setKeepOriginal] = useState(() => {
    try { return localStorage.getItem("split.keepOriginal") !== "false"; }
    catch { return true; }
  });
  const deleteOriginal = !keepOriginal;
  const [message, setMessage] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const confirm = useRef<HTMLDialogElement>(null);
  const starts = parts.map(p => p.start);
  const good = valid(starts, total);
  const end = (i: number) => starts[i+1] === undefined ? total : starts[i+1]-1;
  const names = new Set<string>();
  let warning = good ? "" : "起始页须递增且不超过总页数";
  for (const {name} of parts) {
    const key = name.toUpperCase();
    if (!name || name !== name.trim() || name.length > 255 || /[<>:"/\\|?*]|\.$/.test(name) ||
      /^(CON|PRN|AUX|NUL|COM\d|LPT\d)(\.|$)/i.test(name)) warning ||= "请修改无效的文件夹名称";
    if (key === folder.toUpperCase()) warning ||= "分卷不能与原合集同名";
    if (names.has(key)) warning ||= "请为每卷填写不同的名称";
    names.add(key);
  }
  const parsed = bulk.trim().split(/[，,、\s]+/).map(Number);
  const update = (i: number, change: Partial<Part>) => {
    setParts(parts.map((p,j) => i === j ? {...p, ...change} : p));
    setOutput("");
  };
  const submit = async () => {
    confirm.current?.close();
    setBusy(true); fail(""); setOutput("");
    try {
      const result = await invoke<{output:string; message:string}>("split_gallery", {gid, label, folder, parts, total, deleteOriginal});
      setMessage(result.message);
      setOutput(result.output);
    } catch (e) { fail(String(e)); }
    finally { setBusy(false); }
  };
  const last = starts[starts.length-1];
  return <div className="split-ui split-editor">
    <header><button disabled={busy} onClick={back}>← 选择画廊</button><h1>画廊拆分</h1>
      <button className="push" disabled={busy || (!!output && deleteOriginal)} onClick={() => {
        setParts([{start: 1, name: title}]); select(0); setOutput("");
      }}>重置</button></header>
    <div className="hero flex">
      <div style={{minWidth:0}}><h3>{folder}</h3></div>
      <div className="stat push"><b>{total.toLocaleString()}</b><small>原始页数</small></div>
      <span>→</span><div className="stat"><b style={{color:"var(--accent-fg)"}}>{parts.length}</b><small>拆分卷数</small></div>
    </div>
    <fieldset disabled={busy || (!!output && deleteOriginal)} className="cols">
      <section><div className="head"><h2>自定义分卷</h2>
        <button className="plain push" onClick={() => {
          setBulk(starts.join(", ")); setShowThumbs(true); dialog.current?.showModal();
        }}>批量输入</button></div>
        <div className="group"><label>各卷起始页</label>
          <div id="cuts">{parts.map((p,i) => <div key={i} className="cut">
            <span>{pad(i+1)}</span>
            <input aria-label={`第${i+1}卷起始页`} disabled={!i} type="number" min={1} max={total}
              value={p.start || ""} onFocus={() => select(i)} onChange={e => update(i,{start:Number(e.target.value)})}/>
            {i>0 && <button className="plain" title="移除此分卷" onClick={() => {
              setParts(parts.filter((_,j)=>i!==j));select(i-1);setOutput("");
            }}>×</button>}
          </div>)}</div>
          <button id="add" className="wide" disabled={!good || last>=total} onClick={()=>{
            select(parts.length);setParts([...parts,{start:last+1,name:title}]);setOutput("");
            requestAnimationFrame(()=>document.querySelector<HTMLInputElement>("#cuts .cut:last-child input")?.select());
          }}>＋ 添加分卷</button>
        </div>
      </section>
      <section><div className="head"><h2>拆分预览</h2><small className="push">{total} 页</small></div>
        <div className="map"><div className="bar">{good && parts.map((p,i)=>
          <button key={i} className={index===i?"sel":""} title={p.start+" – "+end(i)} style={{flex:end(i)-p.start+1}}
            onClick={()=>{select(i);document.querySelectorAll(".split-ui tbody tr")[i]?.scrollIntoView({block:"nearest"});}}>
            {(end(i)-p.start+1)/total>0.08 && pad(i+1)}</button>)}</div></div>
        <div className="table"><table><thead><tr><th>卷</th><th>原始页码</th><th>页数</th><th>文件夹名称</th></tr></thead>
          <tbody>{parts.map((p,i)=><tr key={i} className={i===index?"chosen":""} onClick={()=>select(i)}>
            <td>{pad(i+1)}</td>
            <td>{good?p.start+" – "+end(i):"—"}</td><td>{good?end(i)-p.start+1:"—"}</td>
            <td><input aria-label={`第${i+1}卷名称`} value={p.name} onFocus={()=>select(i)} onChange={e=>update(i,{name:e.target.value})}/></td>
          </tr>)}</tbody></table></div>
      </section>
    </fieldset>
    <footer>
      {!output && <>
        <span className="dim">保存至原合集同级目录</span>
        <label className="flex" style={{gap:6,cursor:"pointer"}}>
          <input type="checkbox" checked={keepOriginal} disabled={busy} onChange={e=>{
            const keep = e.currentTarget.checked;
            setKeepOriginal(keep);
            try { localStorage.setItem("split.keepOriginal", String(keep)); }
            catch { fail("无法保存偏好，仅本次有效"); }
          }} />保留原合集
        </label>
      </>}
      <span className={error||warning?"warn":output?"ok":"dim"}>{error||warning||(output?message:busy?"正在拆分…":"")}</span>
      {output ? <button className="primary push" onClick={()=>revealItemInDir(output).catch(()=>fail("请在原合集同级目录查看"))}>查看分卷</button> :
        <button className="primary push" disabled={busy||!!warning||parts.length<2} onClick={()=>deleteOriginal ? confirm.current?.showModal() : submit()}>拆分为 {parts.length} 卷</button>}
    </footer>
    <dialog ref={dialog} className="pick-dialog" onClose={()=>setShowThumbs(false)}>
      <h2>批量输入起始页</h2>
      {showThumbs && <ThumbPicker item={item} pages={parsed} change={values=>setBulk(values.join(", "))}/>}
      <textarea className="wide" rows={2} value={bulk} placeholder="1, 186, 413" onChange={e=>setBulk(e.target.value)}/>
      <small className="warn pick-error" role="status">{!valid(parsed,total) && "从 1 开始，按升序填写"}</small>
      <footer><button className="push" onClick={()=>dialog.current?.close()}>取消</button>
        <button className="primary" disabled={!valid(parsed,total)} onClick={()=>{
          const old=new Map(parts.map(p=>[p.start,p.name]));
          setParts(parsed.map(start=>({start,name:old.get(start)??title})));select(0);setOutput("");dialog.current?.close();
        }}>应用</button></footer>
    </dialog>
    <dialog ref={confirm}><h2>确认拆分</h2><p>{total} 张图片 · 保存至「{label}」，与原合集同级</p>
      <div id="tree">{parts.map((p,i)=>p.name+"　·　"+(end(i)-p.start+1)+" 页").join("\n")}</div>
      {deleteOriginal && <p className="warn">拆分成功后删除原合集（不可恢复）</p>}
      <footer><button className="push" onClick={()=>confirm.current?.close()}>返回</button><button className="primary" style={deleteOriginal?{background:"var(--danger-emphasis)",color:"var(--on-emphasis)"}:undefined} onClick={submit}>{deleteOriginal?"拆分并删除原合集":"确认拆分"}</button></footer>
    </dialog>
  </div>;
}

const batchSize = 12;

function ThumbPicker({item, pages, change}: {
  item: Source; pages: number[]; change: (values: number[]) => void;
}) {
  const [offset, setOffset] = useState(0);
  const [jump, setJump] = useState("");
  const [images, setImages] = useState<Record<number, string>>({});
  const {label, folder, gid, total} = item;
  const end = Math.min(offset + batchSize, total);
  const ok = valid(pages, total);
  const selected = new Set(pages);
  const grid = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const panel = grid.current?.closest("dialog");
    if (!panel) return;
    // A selected thumbnail is unmounted on paging, so key events may target the document.
    panel.focus({ preventScroll: true });
    const turn = (step: number) => {
      const last = Math.floor((total - 1) / batchSize) * batchSize;
      setOffset(current => Math.min(last, Math.max(0, current + step * batchSize)));
    };
    const editing = (target: EventTarget | null) =>
      target instanceof Element && !!target.closest("input, textarea, select, [contenteditable]");
    const keydown = (e: KeyboardEvent) => {
      if (!panel.open || e.altKey || e.ctrlKey || e.metaKey || e.isComposing || editing(e.target)) return;
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      if (!e.repeat) turn(e.key === "ArrowRight" ? 1 : -1);
    };
    let lastWheel = -Infinity;
    const wheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey || !e.deltaY || editing(e.target)) return;
      e.preventDefault();
      if (e.timeStamp - lastWheel < 180) return;
      lastWheel = e.timeStamp;
      turn(Math.sign(e.deltaY));
    };
    document.addEventListener("keydown", keydown);
    panel.addEventListener("wheel", wheel, { passive: false });
    return () => {
      document.removeEventListener("keydown", keydown);
      panel.removeEventListener("wheel", wheel);
    };
  }, [total]);

  useEffect(() => {
    let next = offset + 1, active = true;
    setImages({});
    if (grid.current) grid.current.scrollTop = 0;
    async function worker() {
      while (active && next <= end) {
        const page = next++;
        let thumb = "";
        try {
          const bytes = await invoke<ArrayBuffer>("split_thumbnail", {label, folder, gid, total, page});
          if (!active) return;
          thumb = await thumbnail(bytes, 260, 320);
        } catch { /* Show an unavailable tile without interrupting the other pages. */ }
        if (active) setImages(old => ({...old, [page]: thumb}));
      }
    }
    void worker(); void worker();
    return () => { active = false; };
  }, [offset, end, folder, label, gid, total]);

  function go() {
    const n = Number(jump);
    if (Number.isInteger(n) && n >= 1 && n <= total) {
      setOffset(Math.floor((n - 1) / batchSize) * batchSize);
      setJump("");
    }
  }

  return <>
    <div className="pick-nav">
      <small aria-live="polite">{offset+1}–{end} / {total}</small>
      <button disabled={!offset} onClick={()=>setOffset(offset-batchSize)}>上一组</button>
      <button disabled={end===total} onClick={()=>setOffset(end)}>下一组</button>
      <input type="number" aria-label="跳至页码" placeholder="页码" min={1} max={total}
        value={jump} onChange={e=>setJump(e.target.value)} onKeyDown={e=>{if(e.key==="Enter")go()}}/>
      <button onClick={go}>跳转</button>
      <small className="push">{ok ? "已选 "+pages.length+" 页" : ""}</small>
      <button onClick={()=>change([1])}>重置</button>
    </div>
    <div className="pick-grid" ref={grid}>
      {Array.from({length:batchSize},(_,i)=>offset+i+1).map(n=>
        n > end ? <div key={n} className="pick-empty" aria-hidden="true"/> :
        <button key={n} aria-label={`第${n}页`} aria-pressed={selected.has(n)} disabled={n===1 || !ok}
          onClick={()=>change(selected.has(n) ? pages.filter(x=>x!==n) : [...pages,n].sort((a,b)=>a-b))}>
          {images[n] ? <img src={images[n]} alt=""/> : <small>{images[n] === "" ? "不可用":"…"}</small>}
          <span>{n}</span>{selected.has(n) && <b>✓</b>}
        </button>)}
    </div>
  </>;
}


async function thumbnail(bytes: ArrayBuffer, width: number, height: number) {
  const bitmap = await createImageBitmap(new Blob([bytes]));
  try {
    const ratio = Math.min(1, width / bitmap.width, height / bitmap.height);
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(bitmap.width * ratio));
    canvas.height = Math.max(1, Math.round(bitmap.height * ratio));
    canvas.getContext("2d")!.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL("image/png");
  } finally { bitmap.close(); }
}

// One bounded cache per merge screen, shared by both lists.
function createCovers() {
  const cache = new Map<string, Promise<string>>();
  const waiting: (() => void)[] = [];
  let running = 0;
  return (item: Source) => {
    const {label, folder} = item;
    const key = label + "/" + folder;
    const cached = cache.get(key);
    if (cached) return cached;
    const request = (async () => {
      if (running >= 2) await new Promise<void>(resolve => waiting.push(resolve));
      else running++;
      try {
        const bytes = await invoke<ArrayBuffer>("merge_cover", {label, folder});
        return await thumbnail(bytes, 120, 160);
      } catch { return ""; }
      finally {
        const next = waiting.shift();
        if (next) next(); else running--;
      }
    })();
    cache.set(key, request);
    if (cache.size > 64) cache.delete(cache.keys().next().value!);
    return request;
  };
}

function MergeCover({item, load}: {item: Source; load: ReturnType<typeof createCovers>}) {
  const ref = useRef<HTMLSpanElement>(null);
  const [src, setSrc] = useState<string>();
  useEffect(() => {
    let generation = 0;
    const observer = new IntersectionObserver(([entry]) => {
      const current = ++generation;
      if (!entry.isIntersecting) { setSrc(undefined); return; }
      void load(item).then(url => { if (current === generation) setSrc(url); });
    }, {root: ref.current!.closest(".merge-list"), rootMargin: "100px"});
    observer.observe(ref.current!);
    return () => { generation++; observer.disconnect(); };
  }, [item, load]);
  return <span className="merge-cover" ref={ref} aria-hidden="true">
    {src ? <img src={src} alt="" /> : src === "" ? "无封面" : "…"}
  </span>;
}

function MergeGallery({back, rows, labels, label, query, status, setLabel, setQuery, refresh}: {
  back: () => void; rows: Source[]; labels: string[]; label: string; query: string; status: string;
  setLabel: (s: string) => void; setQuery: (s: string) => void; refresh: () => void;
}) {
  const [loadCover] = useState(createCovers);
  useEffect(() => {
    const mode = (active: boolean) => invoke("merge_input_mode", {active}).catch(() => {});
    void mode(true);
    return () => { void mode(false); };
  }, []);
  const [selected, setSelected] = useState<Source[]>([]);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const order = new Map(selected.map((s, i) => [s.folder, i + 1]));
  let total = 0;
  const ranges = selected.map(item => {
    const start = total + 1;
    total += item.total;
    return start === total ? String(start) : start + "–" + total;
  });
  const update = (next: Source[]) => {
    setSelected(next);
    setError("");
    setOutput("");
  };
  const toggle = (item: Source) => {
    if (order.has(item.folder)) update(selected.filter(s => s.folder !== item.folder));
    else {
      if (!name && !selected.length) setName(item.title.slice(0, 250) + " 合集");
      update([...selected, item]);
    }
  };
  const move = (i: number, step: number) => {
    const next = [...selected];
    [next[i], next[i + step]] = [next[i + step], next[i]];
    update(next);
  };
  const submit = async () => {
    setBusy(true);
    setError("");
    try {
      setOutput(await invoke<string>("merge_gallery", {
        label, name, inputs: selected.map(({folder, total, gid}) => ({folder, total, gid})),
      }));
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };
  return <div className="split-ui">
    <header>
      <button disabled={busy} onClick={back}>← 设置</button><h1>画廊合并</h1>
      <button disabled={busy} className="push" onClick={refresh}>刷新</button>
    </header>
    <div className="merge-cols">
      <section>
        <div className="head">
          <select aria-label="下载目录" disabled={busy} value={label} onChange={e => {
            setLabel(e.target.value); setQuery(""); update([]); setName("");
          }}>{labels.map(l => <option key={l}>{l}</option>)}</select>
          <input style={{flex:1}} autoComplete="off" spellCheck={false} placeholder="搜索文件夹" value={query} onChange={e=>setQuery(e.target.value)} />
        </div>
        <div className="merge-list">
          {status === "扫描中…" ? <Skeleton view="folders" /> : status || !rows.length ? <p className="group dim">{status || "未找到可合并的文件夹"}</p> :
            rows.map(item => <button key={item.folder} disabled={busy} className="split-source"
              aria-pressed={order.has(item.folder)} onClick={() => toggle(item)}>
              <b className="tag">{order.get(item.folder) ?? "＋"}</b>
              <MergeCover item={item} load={loadCover} />
              <span>{item.folder}</span><small>{item.total} 页</small>
            </button>)}
        </div>
      </section>
      <section>
        <div className="head"><h2>合并顺序</h2><small>{selected.length} 项 · {total} 页</small>
          <button className="plain push" disabled={busy || !selected.length} onClick={()=>{update([]); setName("");}}>清空</button>
        </div>
        <div className="merge-list">
          {!selected.length && <p className="group dim">按顺序选择至少两个文件夹</p>}
          {selected.map((item, i) => <div key={item.folder} className="merge-entry">
            <b className="tag">{i + 1}</b>
            <MergeCover item={item} load={loadCover} />
            <div><p>{item.folder}</p><small>第 {ranges[i]} 页</small></div>
            <button disabled={busy || !i} aria-label={"上移 " + item.folder} onClick={()=>move(i,-1)}>↑</button>
            <button disabled={busy || i === selected.length - 1} aria-label={"下移 " + item.folder} onClick={()=>move(i,1)}>↓</button>
            <button disabled={busy} aria-label={"移除 " + item.folder} onClick={()=>toggle(item)}>×</button>
          </div>)}
        </div>
      </section>
    </div>
    <footer className="merge-foot">
      <label htmlFor="merge-name">合集名称</label>
      <input id="merge-name" autoComplete="off" spellCheck={false} disabled={busy} maxLength={255} value={name}
        onChange={e=>{setName(e.target.value);setError("");setOutput("");}} />
      <small>保存至「{label}」 · 保留原文件夹</small>
      {output ? <button className="primary" onClick={()=>revealItemInDir(output).catch(()=>setError("请在同级目录查看合集"))}>查看合集</button> :
        <button className="primary" disabled={busy || selected.length < 2 || !name.trim()} onClick={submit}>
          {busy ? "合并中…" : "合并"}
        </button>}
      {(error || output) && <p role="status">{error || "已合并，共 " + total + " 页"}</p>}
    </footer>

  </div>;
}
