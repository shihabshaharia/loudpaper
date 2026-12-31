# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""The voice becomes the face, as liquid: two bars stay standing and are the eyes, the others sink and run together.

    python3 voice-to-face.py sheet    a sheet of frames, sheet.png
    python3 voice-to-face.py all      every frame, 50 a second for 7 s, f000.png on, for ffmpeg to join

Needs numpy and Pillow. Writes into the current folder."""
import os, sys, numpy as np
from multiprocessing import Pool
from PIL import Image
# the smile, as points along it on the icon's 1024 grid
R=np.array([[268.0,658.0],[272.0,650.2],[276.2,643.1],[280.6,636.7],[285.2,630.9],[290.0,625.8],[294.9,621.4],[299.9,617.7],[305.0,614.7],[310.3,612.3],[315.5,610.6],[320.9,609.6],[326.2,609.2],[331.6,609.6],[337.0,610.6],[342.3,612.3],[347.6,614.7],[352.9,617.7],[358.0,621.4],[363.0,625.8],[368.0,630.9],[372.7,636.7],[377.3,643.1],[381.8,650.2],[386.0,658.0],[393.8,671.7],[403.3,684.2],[414.2,695.6],[426.5,705.8],[439.9,714.8],[454.5,722.5],[470.0,728.9],[486.4,734.0],[503.4,737.7],[521.0,740.1],[539.1,741.0],[557.5,740.5],[576.1,738.5],[594.7,735.0],[613.3,730.0],[631.6,723.3],[649.7,715.1],[667.2,705.2],[684.2,693.7],[700.5,680.5],[716.0,665.5],[730.5,648.8],[743.8,630.3],[756.0,610.0]],float)
R[:,0]+=188; L=np.r_[0,np.cumsum(np.hypot(*np.diff(R,axis=0).T))]; L/=L[-1]
rest=lambda u: np.array([np.interp(u,L,R[:,0]),np.interp(u,L,R[:,1])])
CX,CY,GAP,LOOP,OUT=700,512,74,7.0,5.2
mix=lambda a,b,t:a+(b-a)*t
clamp=lambda v:min(1,max(0,v))
def soft(v): v=clamp(v); return v*v*v*(v*(v*6-15)+10)
def spring(t,w,z):
    if t<=0: return 0.
    d=w*np.sqrt(1-z*z); return 1-np.exp(-z*w*t)*(np.cos(d*t)+z*w/d*np.sin(d*t))
# speech: syllables that start quickly and die slowly, each with its own shape across the bars
SAID=[(.02,.55),(.24,.95),(.47,.6),(.78,1.),(1.0,.7),(1.24,.85),(1.52,.42),(5.72,.5),(5.93,.9),(6.18,.65),(6.5,1.),(6.74,.6)]
rng=np.random.default_rng(11); SHAPE=[np.clip((1-.105*abs(np.arange(11)-5))*(.62+.55*rng.random(11)),.1,1) for _ in SAID]
def voice(t,i):
    v=0
    for (at,loud),shape in zip(SAID,SHAPE):
        s=(t-at-.018*abs(i-5)+1)%LOOP-1
        if s>-.0: v=max(v,loud*shape[i]*(1-np.exp(-s/.035))*np.exp(-max(0,s-.06)/.15))
    return v+.05*(1+np.sin(2*np.pi*t*9/LOOP+i))/2
EYES=(3,7); MOUTH=[i for i in range(11) if i not in EYES]
def scene(t):
    back=t>=OUT; b=t-OUT; caps=[]                                    # ax ay bx by radius group(0 mouth,1 left,2 right)
    awake=0 if back else soft((t-2.9)/.5); breath=awake*4*np.sin((t-2.9)*2.3)
    grin=0 if back else .5*(spring(t-3.15,6,.72)-soft((t-4.6)/.55))    # it smiles a little more once it sees you
    blink=0 if back else max((soft((t-c+.09)/.09) if t<c+.02 else 1-soft((t-c-.02)/.19)) for c in (3.85,))
    M=lambda far:1-soft((b-.05-.1*(1-far))/.62) if back else spring(t-1.78-.09*far,5.5,.68)
    join=soft((M(0)-.12)/.42)                                        # the smile itself, under the drops
    for j,i in enumerate(MOUTH):
        u=j/8; far=(2*u-1)**2; m=M(far)
        r=mix(18,37.5,clamp(m) if back else mix(clamp(m),m,.4)); x0=CX+(i-5)*GAP*(1-join)+(u-.5)*10*GAP*join
        q=rest(u); q=q+np.array([(u-.5)*22*grin,(-16*(4*(u-.5)**2)+7)*grin-blink*8*far+breath])
        hush=1-soft((b-.42)/.3) if back else soft((t-1.62)/.4)
        h=200*voice(t,i)*(1-hush)
        # the tail of each drop lags behind: it's pulled long as it falls
        x,y=mix(x0,q[0],m),mix(CY,q[1],m); caps.append((x,y-h/2,x,y+h/2+.01,r,0,u,m))
    for n,i in enumerate(EYES):
        e=1-soft((b-.02-.05*n)/.5) if back else spring(t-1.86-.06*n,6,.62)
        full=184*(1-.9*blink)*(1+.0*n); wide=80+16*blink
        stand=1-soft((b-.45)/.5) if back else soft((t-1.36-.05*n)/.42)
        hv=36+mix(200*voice(t,i),max(108,200*voice(t,i)),stand); H=mix(hv,full,clamp(e) if back else e); W=mix(36,wide,clamp(e))
        x=mix(CX+(i-5)*GAP,CX+(136 if n else -136),e); y=mix(CY,396+16*blink,e)+breath
        if H>=W: caps.append((x,y-(H-W)/2,x,y+(H-W)/2+.01,W/2,n+1,0,e))
        else: caps.append((x-(W-H)/2,y,x+(W-H)/2+.01,y,H/2,n+1,0,e))
    g=1-soft((b-.02)/.66) if back else spring(t-1.8,5.3,.76); g2=g if back else spring(t-1.84,5.3,.72)
    w,h=mix(1000,824,g2),mix(300,824,g); m=caps[4][7]
    wet=(58*np.sin(np.pi*clamp(m))**.7 if 0<m<1 else 0)               # how readily drops run together, while they move
    wet*=1-.94*join
    return caps,(w,h,mix(150,185,clamp(g))),wet,join,m,(grin,blink,breath,M,back)
def smin(a,b,k):
    if k<1: return np.minimum(a,b)
    h=np.maximum(k-np.abs(a-b),0)/k; return np.minimum(a,b)-h*h*k*.25
INK=np.array([250,249,245.]);CLAY=np.array([217,119,87.]);DARK=np.array([20,20,19.]);PAPER=np.array([240,238,230.])
def seg(X,Y,ax,ay,bx,by):
    px,py=X-ax,Y-ay; dx,dy=bx-ax,by-ay; q=np.clip((px*dx+py*dy)/(dx*dx+dy*dy+1e-9),0,1); return np.sqrt((px-q*dx)**2+(py-q*dy)**2)
def frame(t,W,H,ground=PAPER):
    s=1400/W; X,Y=np.meshgrid((np.arange(W,dtype=np.float32)+.5)*s,(np.arange(H,dtype=np.float32)+.5)*s)
    caps,(w,h,r),wet,join,m,(grin,blink,breath,M,back)=scene(t%LOOP)
    qx,qy=np.abs(X-CX)-w/2+r,np.abs(Y-CY)-h/2+r; box=np.hypot(np.maximum(qx,0),np.maximum(qy,0))+np.minimum(np.maximum(qx,qy),0)-r
    d=None; near=[]
    for ax,ay,bx,by,rr,g,u,_ in caps[:9]:
        c=seg(X,Y,ax,ay,bx,by)-rr*(1-.4*join); d=c if d is None else smin(d,c,wet)
    if join>0:                                                       # strands between neighbours, swelling to full width
        P=[]
        for u in np.linspace(0,1,49):
            f=u*8; j=min(7,int(f)); f-=j; a,b=caps[j],caps[j+1]; q=rest(u); far=(2*u-1)**2
            q=q+np.array([(u-.5)*22*grin,(-16*far+7)*grin-blink*8*far+breath]); mm=M(far)
            x0=CX+(np.interp(u*8,range(9),MOUTH)-5)*GAP*(1-join)+(u-.5)*10*GAP*join; rr=mix(18,37.5,clamp(mm) if back else mix(clamp(mm),mm,.4)); P.append((mix(x0,q[0],mm),mix(CY,q[1],mm),rr))
        line=np.min([seg(X,Y,*P[k][:2],*P[k+1][:2])-mix(.3,1,join)*(P[k][2]+P[k+1][2])/2 for k in range(48)],axis=0); d=smin(d,line,wet)
    eyes=[seg(X,Y,*c[:4])-c[4] for c in caps[9:]]
    part=58*np.sin(np.pi*clamp(m))**.7*(1-soft((m-.1)/.4)) if 0<m<1 else 0                                    # a thread to the eyes, that lets go
    alld=smin(smin(d,eyes[0],part),eyes[1],part)
    turn=lambda e:soft((clamp(e)-.12)/.75)
    cols=[mix(CLAY,INK,turn(m)),mix(CLAY,INK,turn(caps[9][7])),CLAY]
    ws=[np.exp(-np.clip(v-alld,0,400)/14)[...,None] for v in (d,*eyes)]
    ink=sum(a*c for a,c in zip(ws,cols))/sum(ws)
    cov=lambda v:np.clip(.5-v/s,0,1)[...,None]
    return mix(mix(ground,DARK,cov(box)),ink,cov(alld))
def shot(a):
    t,W,H,blur=a
    lin=[frame(t+k/blur*.012,W,H)**2.2 for k in range(blur)]         # half a frame's worth of light, as a camera
    return (np.mean(lin,0)**(1/2.2)).round().clip(0,255).astype(np.uint8)
if __name__=='__main__':
    os.environ['OMP_NUM_THREADS']='1'
    with Pool(6) as p:
        if sys.argv[1]=='sheet':
            ts=[float(x) for x in np.r_[.3,1.3,1.5,np.arange(1.6,2.5,.04),np.arange(5.24,6.1,.05)]][:49]
            f=p.map(shot,[(t,392,287,2) for t in ts]); f+=[f[0]*0+240]*(-len(f)%5)
            Image.fromarray(np.vstack([np.hstack(f[i:i+5]) for i in range(0,len(f),5)])).save('sheet.png')
        else:
            for i,f in enumerate(p.imap(shot,[(i/50,700,512,3) for i in range(350)],8)): Image.fromarray(f).save(f'f{i:03d}.png')
