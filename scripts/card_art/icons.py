"""The arena's pictures: icons, plates and the background."""
from art import shot
import os
O=os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../crates/app/src/strikescreens/art'); os.makedirs(O,exist_ok=True)
def save(n,w,h,b):
    im=shot(f'/tmp/{n}.png',w,h,b); im.save(f'{O}/{n}@2x.webp',lossless=True,quality=100,method=6); return im
C=dict(quick='#3f86ff',room='#2fd07f',rooms='#2fc6d8',cup='#ffc531',watch='#ff5448',code='#ff6cb8')
def ic(col,b,sw=9):
    return f'<defs><filter id="g" x="-40%" y="-40%" width="180%" height="180%"><feGaussianBlur stdDeviation="7"/></filter><linearGradient id="l" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".45"/><stop offset=".5" stop-color="#fff" stop-opacity="0"/></linearGradient></defs><g fill="none" stroke="{col}" stroke-width="{sw+5}" stroke-linejoin="round" stroke-linecap="round" filter="url(#g)" opacity=".65">{b}</g><g fill="none" stroke="{col}" stroke-width="{sw}" stroke-linejoin="round" stroke-linecap="round">{b}</g><g fill="none" stroke="url(#l)" stroke-width="{sw}" stroke-linejoin="round" stroke-linecap="round">{b}</g>'
I=dict(
 quick='<path d="M62 62h76c26 0 38 22 44 56 5 28-22 38-40 14l-8-11H66l-8 11c-18 24-45 14-40-14 6-34 18-56 44-56z"/><path d="M66 80v24M54 92h24"/><circle cx="126" cy="82" r="4"/><circle cx="142" cy="98" r="4"/>',
 room='<path d="M176 100v52a14 14 0 0 1-14 14H38a14 14 0 0 1-14-14V54a14 14 0 0 1 14-14h70"/><path d="M24 74h84"/><path d="M156 22v52M130 48h52"/><path d="M42 57h.1M58 57h.1"/>',
 rooms='<rect x="30" y="30" width="58" height="58" rx="11"/><rect x="112" y="30" width="58" height="58" rx="11" fill="{c}"/><rect x="30" y="112" width="58" height="58" rx="11" fill="{c}"/><rect x="112" y="112" width="58" height="58" rx="11"/>',
 cup='<path d="M58 28h84v46c0 30-18 50-42 50s-42-20-42-50z"/><path d="M58 42H28c0 32 12 46 34 50M142 42h30c0 32-12 46-34 50"/><path d="M100 124v24M70 172h60M78 172c0-14 8-24 22-24s22 10 22 24"/><path d="M100 48l7 15 16 2-12 11 3 16-14-8-14 8 3-16-12-11 16-2z" stroke-width="5"/>',
 watch='<path d="M14 100c22-34 52-52 86-52s64 18 86 52c-22 34-52 52-86 52s-64-18-86-52z"/><circle cx="100" cy="100" r="28"/><circle cx="100" cy="100" r="8"/>',
 code='<path d="M65.6 106.4L18 154v28h28l10-10v-14h14l8-8v-14h12l8-8A48 48 0 1 0 65.6 106.4z" transform="translate(6 -4)"/><circle cx="126" cy="66" r="12"/>',
)
for k,b in I.items(): save('ic_'+k,200,200,ic(C[k],b.replace('{c}',C[k])))
save('ic_shield',96,96,'<defs><linearGradient id="q" x1="0" y1="0" x2="1" y2="0"><stop offset=".5" stop-color="#5b9fe8"/><stop offset=".5" stop-color="#2f6cc0"/></linearGradient></defs><path d="M48 12l30 10v24c0 21-13 33-30 40-17-7-30-19-30-40V22z" fill="url(#q)" stroke="#a8d0ff" stroke-width="5" stroke-linejoin="round"/>')
save('ic_clock',72,72,ic('#ffc531','<circle cx="36" cy="36" r="24"/><path d="M36 21v16l10 7"/>',5))
def medal(c1,c2,c3): return f'<defs><linearGradient id="q" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{c1}"/><stop offset=".5" stop-color="{c2}"/><stop offset="1" stop-color="{c3}"/></linearGradient></defs><path d="M32 3l24 9v22c0 14-10 22-24 27C18 56 8 48 8 34V12z" fill="url(#q)"/><path d="M32 9l18 7v18c0 10-7 16-18 20-11-4-18-10-18-20V16z" fill="#000" opacity=".28"/><path d="M32 3l24 9v22c0 14-10 22-24 27C18 56 8 48 8 34V12z" fill="none" stroke="#fff" stroke-opacity=".55" stroke-width="1.6"/>'
save('medal1',64,64,medal('#fff0b0','#e0a020','#7a4c08')); save('medal2',64,64,medal('#ffffff','#a8b2c4','#4c566a')); save('medal3',64,64,medal('#ffd0a0','#b06a34','#5a2c10')); save('medal4',64,64,medal('#5a5668','#34303e','#1c1a24'))
# the lights and ornaments over the ranked tile
import math
def hexes(n,m):
    o=''
    for r in range(m):
        for q in range(n):
            if (r*7+q*5)%4==0: continue
            x=q*66+(33 if r%2 else 0); y=r*57
            o+='<polygon points="'+' '.join(f'{x+35*math.sin(a*math.pi/3):.1f},{y+35*math.cos(a*math.pi/3):.1f}' for a in range(6))+'" fill="none" stroke="#c49aff" stroke-width="1.6"/>'
    return o
def dots(pts): return ''.join(f'<circle cx="{x}" cy="{y}" r="{r*3}" fill="#a05aff" opacity=".22"/><circle cx="{x}" cy="{y}" r="{r}" fill="#d8b8ff"/>' for x,y,r in pts)
G='<defs><linearGradient id="u" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#000"/><stop offset=".5" stop-color="#fff"/></linearGradient><linearGradient id="v" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/></linearGradient><mask id="k"><rect width="1000" height="392" fill="url(#u)"/></mask><mask id="kk"><rect width="640" height="392" fill="url(#v)"/></mask><linearGradient id="w" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#b07aff" stop-opacity=".62"/><stop offset="1" stop-color="#7a34ff" stop-opacity=".16"/></linearGradient><linearGradient id="p" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#a264ff" stop-opacity=".75"/><stop offset="1" stop-color="#5a1ec8" stop-opacity=".35"/></linearGradient><filter id="b" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="10"/></filter></defs>'
save('ranked_r',1000,392,G+f'<g mask="url(#k)" opacity=".3">{hexes(16,8)}</g><polygon points="330,0 500,0 270,392 100,392" fill="url(#w)" opacity=".75"/><polygon points="560,0 690,0 460,392 330,392" fill="url(#w)"/><polygon points="700,0 760,0 530,392 470,392" fill="url(#w)" opacity=".55"/><path d="M500 0L270 392" stroke="#c49aff" stroke-width="2.5" opacity=".6"/><path d="M690 0L460 392" stroke="#e2ccff" stroke-width="3" opacity=".8"/><ellipse cx="480" cy="170" rx="70" ry="5" fill="#eadcff" filter="url(#b)"/><ellipse cx="480" cy="170" rx="5" ry="46" fill="#eadcff" filter="url(#b)"/><circle cx="480" cy="170" r="9" fill="#fff" opacity=".85" filter="url(#b)"/>'
 f'<polygon points="770,392 830,322 1000,322 1000,392" fill="url(#p)" opacity=".55"/><polygon points="715,392 790,304 1000,304 1000,318 798,318 736,392" fill="#a264ff" opacity=".8"/><path d="M852 348H980" stroke="#d0aaff" stroke-width="3" opacity=".7"/>'+dots([(890,240,4),(820,60,2),(600,300,2.5)]))
save('ranked_l',640,392,G+f'<g mask="url(#kk)" opacity=".2">{hexes(10,8)}</g><polygon points="0,0 250,0 190,66 0,66" fill="url(#p)" opacity=".5"/><polygon points="0,72 200,72 262,0 290,0 210,88 0,88" fill="#a264ff" opacity=".75"/><path d="M30 36H160" stroke="#d0aaff" stroke-width="3" opacity=".7"/>'+dots([(190,150,3),(54,130,4),(350,60,2)]))
def corner(o): return f'<g fill="none" stroke="#ffb4a8" stroke-width="5" stroke-linejoin="round" stroke-linecap="round">{o}</g>'
save('chev_l',72,96,'<g fill="none" stroke="#ff4a5c" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"><path d="M62 14L34 48l28 34"/><path d="M38 14L10 48l28 34" opacity=".5"/></g>')
save('chev_r',72,96,'<g fill="none" stroke="#ff4a5c" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"><path d="M10 14l28 34-28 34"/><path d="M34 14l28 34-28 34" opacity=".5"/></g>')
def m(t): return '<defs><linearGradient id="z" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff4b8"/><stop offset=".5" stop-color="#e0a020"/><stop offset="1" stop-color="#8a5608"/></linearGradient></defs>'+t
save('rhomb',176,160,'<defs><linearGradient id="r" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ff3a48" stop-opacity=".42"/><stop offset=".5" stop-color="#ff3a48" stop-opacity=".10"/><stop offset="1" stop-color="#ff3a48" stop-opacity=".42"/></linearGradient></defs><polygon points="44,4 132,4 172,80 132,156 44,156 4,80" fill="url(#r)" stroke="#ff4a58" stroke-opacity=".5" stroke-width="2"/>')
save('marker',56,64,m('<path d="M28 4l20 8v18c0 14-8 22-20 28C16 52 8 44 8 30V12z" fill="url(#z)" stroke="#3a2404" stroke-width="3"/><path d="M28 16l10 12-10 14-10-14z" fill="#fff6cc"/>'))
# the metal plate of a division, grey: the game gives it its colours
from art import P,edge
def plate(w,h,k,pk=0):
    y0,y1=pk+3,h-pk-3; c=w/2
    top=[(k,y0),(c-46,y0),(c-26,3),(c+26,3),(c+46,y0),(w-k,y0)] if pk else [(k,y0),(w-k,y0)]
    o=top+[(w-3,h/2)]+[(x,h-y) for x,y in reversed(top)]+[(3,h/2)]
    i=[(k+4,y0+9),(w-k-4,y0+9),(w-15,h/2),(w-k-4,y1-9),(k+4,y1-9),(15,h/2)]
    j=[(k+8,y0+15),(w-k-8,y0+15),(w-24,h/2),(w-k-8,y1-15),(k+8,y1-15),(24,h/2)]
    return P(o,'url(#m)')+edge(o)+P(i,'url(#dk)')+edge(i,1.4,o=.5)+P(j,'url(#mv)')+edge(j,1.2)
save('plate',300,136,plate(300,136,38,14))
W2,H2=500,96; o=[(26,3),(W2-26,3),(W2-3,26),(W2-3,H2-26),(W2-26,H2-3),(26,H2-3),(3,H2-26),(3,26)]
b='<defs><linearGradient id="n" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#3c3c3c"/><stop offset="1" stop-color="#161616"/></linearGradient></defs>'+P(o,'url(#n)')+f'<polygon points="{" ".join(f"{x},{y}" for x,y in o)}" fill="none" stroke="#a8a8a8" stroke-width="4" stroke-linejoin="round"/>'
for fx in (0,1):
    for fy in (0,1):
        c=[(3,46),(3,26),(26,3),(92,3),(84,11),(30,11),(11,30),(11,40)]; b+=P([(W2-x if fx else x,H2-y if fy else y) for x,y in c],'#f0f0f0')
b+=P([(210,3),(290,3),(282,9),(218,9)],'#d0d0d0')+P([(210,H2-3),(290,H2-3),(282,H2-9),(218,H2-9)],'#d0d0d0')
save('metal',W2,H2,b)
def star(cx,cy,r): return ' '.join(f'{cx+(r if i%2==0 else r*.45)*math.sin(i*math.pi/5):.1f},{cy-(r if i%2==0 else r*.45)*math.cos(i*math.pi/5):.1f}' for i in range(10))
for n in range(1,6): save(f'stars{n}',160,36,''.join(f'<polygon points="{star(80+(i-(n-1)/2)*30,19,14)}" fill="#ffd24a" stroke="#5a3400" stroke-width="2"/>' for i in range(n)))
import random; random.seed(7)
sp=''
for _ in range(46):
    x,y=(.55+.45*random.random()**.6)*1280,(.45+.55*random.random()**.7)*576; r=random.choice([.8,1.1,1.6,2.2]); sp+=f'<circle cx="{x:.0f}" cy="{y:.0f}" r="{r}" fill="#ff{random.choice(["5a50","7a40","3a48"])}" opacity="{random.uniform(.25,.95):.2f}"/>'
for _ in range(5):
    x,y=(.8+.2*random.random())*1280,(.6+.4*random.random())*576; l=random.uniform(8,26); sp+=f'<path d="M{x:.0f} {y:.0f}l{l:.0f} {-l*.7:.0f}" stroke="#ff6a50" stroke-width="1.6" opacity="{random.uniform(.2,.7):.2f}"/>'
save('sparks',1280,576,sp)

import numpy as np
from PIL import Image
w,h=640,288; y,x=np.mgrid[0:h,0:w]; y=y/h*.45; x=x/w
g=lambda cx,cy,r: np.exp(-(((x-cx)**2+(y-cy)**2)/r**2))[...,None]
b=np.array([11,14,24])+(np.array([12,34,44])-11)*g(.12,-.02,.30)*.75+(np.array([104,10,30])-10)*g(1.02,.47,.26)*.85+(np.array([40,12,34])-8)*g(.75,.5,.4)*.45
b=(b+np.random.default_rng(3).random(b.shape)).clip(0,255).astype('uint8')
Image.fromarray(b).save(f'{O}/ground@2x.webp',lossless=True,quality=100,method=6)
