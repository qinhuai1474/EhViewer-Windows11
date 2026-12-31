"""Generate original offline landscape samples from SVG. Only needed to regenerate assets."""
from playwright.sync_api import sync_playwright
from pathlib import Path
import math,random
colors=[
'12213e 7097ab ffdda6 2f6267 102938','43264e f27863 ffc787 b7474e 321f39',
'112f54 1c819e c2e5e3 145576 092e4d','56405d c67a8e ffdfbd 80536e 372839',
'1c3e42 8eb582 e5dfab 457863 102d32','1d234a 485784 ffb488 303963 141931',
'803c30 e38d47 ffe09b a64e30 4d2726','15253c 617ba3 d6dcef 416184 10243c',
'253e4a 81bdba f0eadd 216065 10313c','412934 c65c49 f4b58a 83323f 36192e',
'1d223d 775d96 f3bdab 493861 211d39','172737 5f7c75 d4ce99 405a56 17272e']
def cover(i):
 r=random.Random(i+456)
 a,b,c,d,e=colors[i].split()
 sun=110+i*109%260
 s=f'''<svg xmlns="http://www.w3.org/2000/svg" width="480" height="640">
 <defs><linearGradient id="sky" x2="0" y2="1"><stop stop-color="#{a}"/><stop offset=".48" stop-color="#{b}"/><stop offset=".72" stop-color="#{c}"/><stop offset="1" stop-color="#{d}"/></linearGradient></defs>
 <rect width="480" height="640" fill="url(#sky)"/>
 <circle cx="{sun}" cy="{175+i%3*35}" r="{62+i%4*10}" fill="#{c}"/>'''
 for j in range(90):
  s+=f'<circle cx="{r.randrange(480)}" cy="{r.randrange(244)}" r="{r.random()*1.5}" fill="white" opacity=".55"/>'
 for j in range(12):
  x,y=r.randrange(-60,460),r.randrange(130,320)
  s+=f'<path d="M{x} {y} q60 -{r.randrange(6,23)} 170 0Z" fill="#{c}" opacity=".28"/>'
 for j in range(4):
  offset=r.random()*6
  pts=[(x,310+j*36+math.sin(x/89+offset)*45+math.sin(x/41+offset)*20+r.randrange(-6,6)) for x in range(-5,492,9)]
  s+='<polygon points="0,640 '+' '.join(f'{x},{y:.1f}' for x,y in pts)+f' 480,640" fill="#{d if j<3 else e}" opacity="{.35+j*.21}"/>'
  if j==3:
   for x,y in pts:
    h=r.randrange(8,63)
    s+=f'<path d="M{x-9} {y+10} l9 -{h} 9 {h}Z" fill="#{e}"/>'
 s+=f'<rect y="468" width="480" height="172" fill="#{d}"/>'
 for j in range(200):
  x,y=r.randrange(480),r.randrange(469,640)
  s+=f'<path d="M{x} {y}h{r.randrange(6,63)}" stroke="#{c if abs(x-sun)<45 else b}" stroke-width="2" opacity="{r.random()*.55}"/>'
 for j in range(5):
  x,y=r.randrange(130,360),r.randrange(165,253)
  s+=f'<path d="M{x} {y}q8 -1 13 6q6 -8 16 -7" fill="none" stroke="#{e}" stroke-width="2.5"/>'
 if i%2:
  s+=f'<path d="M135 540h107l-14 11h-74Z M182 529v-107l-36 107Z" fill="#{e}"/><path d="M188 529v-85l38 85Z" fill="#{c}"/>'
 else:
  s+=f'<path d="M0 640V510Q80 590 480 606V640Z" fill="#{e}"/>'
  for x,h in [(25,240),(68,172),(105,123)]:
   for k in range(6):
    y=570-h+k*h*.135
    w=h*(.05+k*.024)
    s+=f'<path d="M{x} {y}l-{w} {h*.4}h{2*w}Z" fill="#{e}"/>'
 return s+'</svg>'
with sync_playwright() as pw:
 b=pw.chromium.launch()
 p=b.new_page(viewport={'width':480,'height':640})
 for i in range(12):
  p.set_content('<style>body{margin:0}</style>'+cover(i))
  p.screenshot(type='jpeg',quality=90,path=str(Path('assets')/f'{i}.jpg'))
 b.close()
