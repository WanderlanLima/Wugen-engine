"""Card frames for WUGEN: 750x1248 (3x of 250x416). Grey = the metal of the
player's division; steel blue (r=g=0.4*b) = its second metal; else stays."""
import subprocess,os,sys
S=3; W,H=750,1248
def poly(p): return ' '.join(f'{x:.1f},{y:.1f}' for x,y in p)
DEFS='''<defs>
<linearGradient id="m" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f4f4f4"/><stop offset=".12" stop-color="#8c8c8c"/><stop offset=".25" stop-color="#d8d8d8"/><stop offset=".42" stop-color="#5a5a5a"/><stop offset=".55" stop-color="#c4c4c4"/><stop offset=".7" stop-color="#6c6c6c"/><stop offset=".84" stop-color="#ececec"/><stop offset="1" stop-color="#505050"/></linearGradient>
<linearGradient id="mv" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fafafa"/><stop offset=".45" stop-color="#a4a4a4"/><stop offset=".5" stop-color="#646464"/><stop offset="1" stop-color="#bcbcbc"/></linearGradient>
<linearGradient id="dk" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#4a4a4a"/><stop offset="1" stop-color="#1c1c1c"/></linearGradient>
<linearGradient id="a" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#6666ff"/><stop offset=".3" stop-color="#343484"/><stop offset=".5" stop-color="#5c5ce6"/><stop offset=".75" stop-color="#2c2c70"/><stop offset="1" stop-color="#6262f4"/></linearGradient>
<linearGradient id="av" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#6666ff"/><stop offset=".5" stop-color="#3a3a94"/><stop offset="1" stop-color="#5a5ae0"/></linearGradient>
<linearGradient id="glass" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1a1a1a" stop-opacity=".96"/><stop offset="1" stop-color="#070707" stop-opacity=".97"/></linearGradient>
<filter id="sh" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="3" stdDeviation="4" flood-color="#000" flood-opacity=".75"/></filter>
</defs>'''
def P(p,fill,extra=''): return f'<polygon points="{poly(p)}" fill="{fill}" {extra}/>'
def edge(p,w=2.5,hi='#ffffff',lo='#1a1a1a',o=.8):
    return f'<polygon points="{poly(p)}" fill="none" stroke="{lo}" stroke-width="{w*2}" stroke-linejoin="round" opacity=".55"/><polygon points="{poly(p)}" fill="none" stroke="{hi}" stroke-width="{w*.7}" stroke-linejoin="round" opacity="{o}"/>'
def mir(p): return [(W-x,y) for x,y in p]
def flip(p): return [(x,H-y) for x,y in p]
def cham(x,y,w,h,c): return [(x+c,y),(x+w-c,y),(x+w,y+c),(x+w,y+h-c),(x+w-c,y+h),(x+c,y+h),(x,y+h-c),(x,y+c)]
def ring(o,i,fill): 
    d='M'+' L'.join(f'{x:.1f} {y:.1f}' for x,y in o)+' Z M'+' L'.join(f'{x:.1f} {y:.1f}' for x,y in i)+' Z'
    return f'<path d="{d}" fill="{fill}" fill-rule="evenodd"/>'
def both(f,p,*a,**k): return f(p,*a,**k)+f(mir(p),*a,**k)
def four(f,p,*a,**k): return both(f,p,*a,**k)+both(f,flip(p),*a,**k)
R=22  # the card's round corner
def rounded(x,y,w,h,r,fill,extra=''): return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" {extra}/>'
def rring(t,fill): 
    return f'<path fill-rule="evenodd" fill="{fill}" d="M{R} 0H{W-R}A{R} {R} 0 0 1 {W} {R}V{H-R}A{R} {R} 0 0 1 {W-R} {H}H{R}A{R} {R} 0 0 1 0 {H-R}V{R}A{R} {R} 0 0 1 {R} 0Z M{t} {t+10}L{t+10} {t}H{W-t-10}L{W-t} {t+10}V{H-t-10}L{W-t-10} {H-t}H{t+10}L{t} {H-t-10}Z"/>'
# ------------------------------------------------ the parts all share
WIN=cham(66,240,618,576,34)      # the picture shows through here
def common(st):
    o=''
    # the corners the picture's chamfers leave
    c=[(52,226),(112,226),(52,286)]
    for f in (lambda p:p,mir):
        p=f(c); q=[(x,1056-y) for x,y in p]
        o+=P(p,'url(#a)')+P(q,'url(#a)')
    # the picture's own frame
    out=cham(52,226,646,604,44); 
    o+=f'<g filter="url(#sh)">'+ring(out,WIN,'url(#m)' if st.get('win','m')=='m' else 'url(#a)')+'</g>'+edge(out)+edge(WIN,2)
    mid=cham(59,233,632,590,39); o+=f'<polygon points="{poly(mid)}" fill="none" stroke="url(#a)" stroke-width="5"/>'
    # the name's banner
    b=[(150,62),(600,62),(632,96),(600,192),(150,192),(118,96)]
    o+=f'<g filter="url(#sh)">{P(b,"url(#m)")}</g>'+edge(b)
    i=[(158,72),(592,72),(618,98),(592,182),(158,182),(132,98)]; o+=P(i,'url(#glass)')+edge(i,1.6,o=.5)
    # what the card says
    t=[(84,866),(250,866),(266,846),(484,846),(500,866),(666,866),(690,892),(690,1086),(666,1112),(84,1112),(60,1086),(60,892)]
    o+=f'<g filter="url(#sh)">{P(t,"url(#m)")}</g>'+edge(t)
    i=cham(70,876,610,226,20); o+=P(i,'url(#glass)')+edge(i,1.6,o=.45)
    # the fighter's strip
    r=[(178,812),(572,812),(604,843),(572,874),(178,874),(146,843)]
    o+=f'<g filter="url(#sh)">{P(r,"url(#mv)")}</g>'+edge(r); i=[(184,820),(566,820),(590,843),(566,866),(184,866),(160,843)]; o+=P(i,'url(#dk)')
    # points, then wins and streak
    r=[(330,1080),(690,1080),(690,1150),(330,1150)]; o+=P(r,'url(#glass)')+edge(r,1.6,o=.5)
    r=[(54,1068),(318,1068),(350,1112),(318,1158),(54,1158)]; o+=f'<g filter="url(#sh)">{P(r,"url(#a)")}</g>'+edge(r)
    i=[(62,1077),(313,1077),(339,1112),(313,1149),(62,1149)]; o+=P(i,'url(#glass)')
    # the level's medal
    o+=f'<g filter="url(#sh)"><circle cx="104" cy="126" r="84" fill="url(#m)"/></g><circle cx="104" cy="126" r="84" fill="none" stroke="#fff" stroke-width="2.5" opacity=".8"/>'
    o+='<circle cx="104" cy="126" r="70" fill="url(#a)"/><circle cx="104" cy="126" r="62" fill="url(#glass)"/><circle cx="104" cy="126" r="62" fill="none" stroke="#fff" stroke-width="1.5" opacity=".5"/>'
    # the division's shield
    wing=[(566,66),(612,96),(604,140),(622,176),(590,160),(578,128),(588,104)]
    for k,dy in ((1,0),(.86,18),(.72,36)):
        w=[(646+(x-646)*k*1.06,126+(y-126)*k+dy*.6) for x,y in wing]; w2=[(2*646-x,y) for x,y in w]
        o+=P(w,'url(#mv)')+edge(w,1.6)+P(w2,'url(#mv)')+edge(w2,1.6)
    s=[(646,40),(708,72),(708,148),(646,212),(584,148),(584,72)]; o+=f'<g filter="url(#sh)">{P(s,"url(#m)")}</g>'+edge(s)
    s=[(646,54),(696,80),(696,143),(646,195),(596,143),(596,80)]; o+=P(s,'url(#mv)')+P([(604,96),(688,96),(688,150),(604,150)],'#141414','opacity=".88"')+edge(s,1.6)
    return o
# ------------------------------------------------ one rim for each frame
def simple():
    o=rring(30,'url(#m)')+rring(9,'url(#mv)')
    top=[(210,0),(540,0),(512,40),(238,40)]; o+=P(top,'url(#mv)')+edge(top)+P([(256,8),(494,8),(478,28),(272,28)],'url(#a)'); bot=flip(top); o+=P(bot,'url(#mv)')+edge(bot)+P(flip([(256,8),(494,8),(478,28),(272,28)]),'url(#a)')
    c=[(0,0),(120,0),(96,30),(44,30),(30,44),(30,96),(0,120)]; o+=four(P,c,'url(#a)')+four(edge,c)
    s=[(0,520),(40,560),(40,690),(0,730)]; o+=both(P,s,'url(#m)')+both(edge,s); g=[(6,590),(30,625),(6,660)]; o+=both(P,g,'url(#a)')+both(edge,g,1.5)
    for y in (300,960): 
        l=[(30,y),(44,y+14),(44,y+110),(30,y+124)]; o+=both(P,l,'url(#a)')
    return o
def gold():
    o=rring(38,'url(#a)')+rring(16,'url(#m)')
    for q in range(6): 
        y=250+q*136; d=[(19,y),(34,y+22),(19,y+44),(4,y+22)]; o+=both(P,d,'url(#mv)')+both(edge,d,1.6)
    c=[(0,0),(170,0),(130,38),(38,38),(38,130),(0,170)]; o+=four(P,c,'url(#m)')+four(edge,c)
    for x in range(5): d=[(275+x*50,4),(290+x*50,19),(275+x*50,34),(260+x*50,19)]; o+=P(d,'url(#mv)')+edge(d,1.5)+P(flip(d),'url(#mv)')+edge(flip(d),1.5)
    return o
def corners():
    o=rring(12,'url(#mv)')
    c=[(0,0),(290,0),(262,22),(70,22),(52,40),(40,58),(40,330),(0,372)]; o+=four(P,c,'url(#m)')+four(edge,c)
    c=[(8,8),(150,8),(136,18),(48,18),(22,44),(22,150),(8,168)]; o+=four(P,c,'url(#a)')
    return o
def accent():
    o=rring(26,'url(#a)')+rring(6,'url(#mv)')
    for y in range(230,1030,72):
        l=[(4,y),(26,y+20),(26,y+52),(4,y+32)]; o+=both(P,l,'url(#mv)')+both(edge,l,1.4)
    t=[(170,0),(580,0),(548,30),(202,30)]; o+=P(t,'url(#m)')+edge(t)+P(flip(t),'url(#m)')+edge(flip(t))
    return o
def bars():
    o=rring(10,'url(#a)'); t=[(0,0),(750,0),(750,34),(700,56),(50,56),(0,34)]
    for p in (t,flip(t)): o+=P(p,'url(#m)')+edge(p)
    l=[(60,16),(690,16),(690,24),(60,24)]; o+=P(l,'url(#a)')+P(flip(l),'url(#a)')
    return o
def steel():
    o=rring(40,'url(#m)')+rring(6,'url(#dk)')
    q=cham(0,0,104,104,24); o+=four(P,q,'url(#mv)')+four(edge,q,3)
    for cx,cy in ((52,30),(698,30),(52,1218),(698,1218),(20,220),(730,220),(20,1000),(730,1000),(20,420),(730,420),(20,820),(730,820)):
        o+=f'<circle cx="{cx}" cy="{cy}" r="13" fill="url(#dk)"/><circle cx="{cx-2}" cy="{cy-2}" r="9" fill="url(#mv)"/>'
    s=[(0,560),(46,590),(46,660),(0,690)]; o+=both(P,s,'url(#a)')+both(edge,s)
    return o
def blades():
    o=rring(18,'url(#dk)')
    for i in range(7):
        y=140+i*150; b=[(0,y),(46,y-58),(34,y+30),(46,y+48),(0,y+116)]; o+=both(P,b,'url(#m)' if i%2 else 'url(#a)')+both(edge,b)
    c=[(0,0),(200,0),(90,26),(40,60),(22,190),(0,230)]; o+=four(P,c,'url(#mv)')+four(edge,c)
    return o
def storm():
    o=rring(24,'url(#mv)')+rring(8,'url(#a)')
    z=[(0,240),(44,330),(20,340),(48,470),(14,452),(36,560),(0,500)]
    o+=both(P,z,'url(#a)')+both(edge,z)+both(P,flip(z),'url(#a)')+both(edge,flip(z))
    t=[(180,0),(420,0),(380,22),(470,22),(300,52),(340,30),(240,30)]; o+=P(t,'url(#m)')+edge(t); t=mir(flip(t)); o+=P(t,'url(#m)')+edge(t)
    c=[(0,0),(130,0),(60,60),(0,130)]; o+=four(P,c,'url(#m)')+four(edge,c)
    return o
def crown():
    o=rring(36,'url(#a)')+rring(10,'url(#mv)')
    c=[(225,56),(225,18),(262,36),(300,0),(338,30),(375,-2),(412,30),(450,0),(488,36),(525,18),(525,56)]
    o+=f'<g filter="url(#sh)">{P(c,"url(#mv)")}</g>'+edge(c)
    for x in (300,375,450): o+=f'<circle cx="{x}" cy="38" r="10" fill="#d0203a"/><circle cx="{x-3}" cy="35" r="3" fill="#ffd0d8"/>'
    k=[(0,0),(150,0),(110,36),(36,36),(36,110),(0,150)]; o+=four(P,k,'url(#m)')+four(edge,k)
    s=[(0,500),(42,560),(28,625),(42,690),(0,750)]; o+=both(P,s,'url(#m)')+both(edge,s)
    b=[(290,1248),(330,1204),(420,1204),(460,1248)]; o+=P(b,'url(#m)')+edge(b)
    return o
def svg(w,h,body): return f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{DEFS}{body}</svg>'
def shot(name,w,h,body):
    html=f'<body style="margin:0;background:transparent">{svg(w,h,body)}</body>'; open('/tmp/fr.html','w').write(html)
    subprocess.run(['google-chrome','--headless=new','--no-sandbox','--disable-gpu','--hide-scrollbars','--default-background-color=00000000',f'--window-size={w},{h+200}','--force-device-scale-factor=1',f'--screenshot={name}','file:///tmp/fr.html'],capture_output=True,timeout=60)
    from PIL import Image; im=Image.open(name).convert('RGBA').crop((0,0,w,h)); im.save(name); return im
ALL=dict(simple=simple,gold=gold,corners=corners,accent=accent,bars=bars,steel=steel,blades=blades,storm=storm,crown=crown)
def clip(b): return f'<clipPath id="c"><rect width="{W}" height="{H}" rx="{R}"/></clipPath><g clip-path="url(#c)">{b}</g>'
if __name__=='__main__':
    for n in (sys.argv[1:] or ALL): shot(f'{n}.png',W,H,clip(ALL[n]()+common({})))
