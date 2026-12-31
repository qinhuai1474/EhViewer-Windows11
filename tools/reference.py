"""Render the existing local frontend against synthetic offline fixtures only."""
from pathlib import Path
from playwright.sync_api import sync_playwright
from urllib.parse import urlparse
import sys
sys.stdout.reconfigure(encoding="utf-8")
root=Path(__file__).resolve().parents[1]
dist=(root.parent/'EhViewer-Windows11-legacy/dist').resolve()
if not (dist / 'index.html').is_file():
    raise SystemExit('Build the local reference frontend first.')
(root / 'bench').mkdir(exist_ok=True)
with sync_playwright() as pw:
    b=pw.chromium.launch(channel='msedge',args=['--disable-features=OverlayScrollbar','--disable-background-networking'])
    p=b.new_page(viewport={'width':1000,'height':720})
    def route(r):
        name=urlparse(r.request.url)
        f=(dist/(name.path.strip('/') or 'index.html')).resolve()
        if name.netloc=='offline.invalid' and f.is_relative_to(dist) and f.is_file():r.fulfill(path=f,content_type={".js":"application/javascript",".css":"text/css",".html":"text/html"}.get(f.suffix,"image/png"))
        else:r.abort()
    p.route('**/*',route)
    p.add_init_script("""window.__TAURI_INTERNALS__={transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd)=>{
    if(cmd==='get_gallery_list')return {nav:{pages:10},items:Array.from({length:24},(_,i)=>({title:'Sample Gallery '+i,gid:i+1,token:'a',category:'MANGA',uploader:'Demo',rating:4.9,pages:60,posted:'2026-01-02 12:00'}))};
    if(cmd==='download_list')return Array.from({length:9},(_,i)=>({gid:i+1,title:'Sample Gallery '+(i+1),label:'',total:100,complete:i?34:100,state:['finished','downloading','wait','paused','failed'][i%5],failures:[]}));
    if(cmd==='get_settings')return {site:0,favoriteAuthors:[],sessionCookies:[],renameFilterTerms:[]};
    if(cmd==='site_cooldown')return null;
    return []}};window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}}""")
    p.on("pageerror",lambda e: print(str(e)[:160]))
    p.on("console",lambda msg:print(msg.text[:170]) if msg.type=="error" else None)
    p.goto("https://offline.invalid/")
    p.wait_for_timeout(650)
    for name,tab in [('home',0),('hot',1),('queue',2),('settings',3)]:
        if tab:p.locator('.sidebar-item').nth(tab).click(timeout=1500);p.wait_for_timeout(500)
        print(name,p.evaluate("""()=>[...document.querySelectorAll('.page-title,.search-input,.search-go,.filter-panel,.gcard,.dl-head,.st-section')].slice(0,7).map(e=>{let r=e.getBoundingClientRect();return [e.className,r.x,r.y,r.width,r.height]})"""))
        if name=='settings':print(p.evaluate("""()=>[...document.querySelectorAll('.st-section')].map(e=>[e.textContent.slice(0,8),e.getBoundingClientRect().y,e.getBoundingClientRect().height])"""))
        p.screenshot(path=root/f'bench/ref-{name}.png')
    b.close()
