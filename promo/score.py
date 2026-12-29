"""Original 120 BPM electronic score, UI foley, stereo mix and caption exports."""
import json
from pathlib import Path
import numpy as np
from scipy import signal
from scipy.io import wavfile

HERE = Path(__file__).resolve().parent
OUT = HERE.parent / 'dist/promo-v2'
OUT.mkdir(exist_ok=True, parents=True)
SR = 48000
rng = np.random.default_rng(306)
music = np.zeros((SR*72,2),np.float32)
fx = np.zeros_like(music)
pi = np.pi

def times(d):
    return np.arange(round(SR*d))/SR

def send(a, start, x, gain, pan=0):
    i = int(round(start*SR))
    n = min(len(a)-i,len(x))
    if n<=0: return
    theta = (1+pan)*pi/4
    a[i:i+n,0] += gain*np.cos(theta)*x[:n]
    a[i:i+n,1] += gain*np.sin(theta)*x[:n]

def noise(t, lo, hi):
    a = signal.sosfilt(signal.butter(2,[lo,hi],'bandpass',fs=SR,output='sos'),rng.normal(size=len(t)))
    return a/np.std(a)

def note(n):
    return 440*2**((n-69)/12)

def glass(at, n, level, pan, length=1.3):
    t = times(length)
    p = note(n)*2*pi*t
    x = np.sin(p)+.24*np.cos(2.003*p)*np.exp(-t*7)+.16*np.sin(4.01*p)*np.exp(-t*19)
    x *= (1-np.exp(-t*460))*np.exp(-6*t/length)
    for dt,g,pos in [(0,1,pan),(.375,.31,-pan),(.75,.165,pan)]:
        send(music,at+dt,x,level*g,pos)

def pad(at, chord, level):
    t=times(2.85)
    for k,n in enumerate(chord):
        p=note(n)*2*pi*t
        w=(np.sin(p+.12*np.sin(2*p))+np.sin(p*1.0025)+.2*np.cos(2.99*p))
        env=np.clip(t/.35,0,1)*np.clip((2.85-t)/1.05,0,1)*(.85-.15*np.cos(4*pi*t))
        send(music,at,w*env,level,(-1)**k*(.34+k*.085))

def drums(at, beat, amount):
    t=times(.36)
    if beat in (0,3,6):
        x=np.sin(2*pi*(49*t+1.58*(1-np.exp(-t*55))))*np.exp(-15*t)
        send(music,at,x,.185*amount)
    if beat==4:
        x=(.35*noise(t,1300,7600)+np.sin(2*pi*185*t)*np.exp(-20*t))*np.exp(-19*t)
        send(music,at,x,.102*amount)
    t=times(.105)
    x=noise(t,7250,15800)*np.exp(-t*(66 if beat%2 else 122))
    send(music,at,x,.023*amount,-.34 if beat%2 else .28)

# D minor with a recurring rising fourth, then a major sixth over the closing D.
chords=[(38,53,57,64),(34,53,57,62),(41,53,60,67),(36,52,55,62),
        (38,53,57,64),(34,50,53,60),(31,50,53,57),(36,52,55,62)]
for bar in range(36):
    at=2*bar
    root,*ch=chords[bar%8] if bar<33 else [(36,55,60,64),(38,54,57,64),(38,54,57,64)][bar-33]
    pad(at,ch,.022 if 0<bar<34 else .017)
    t=times(2.04)
    p=note(root)*2*pi*t
    bass=(np.sin(p)+.26*np.sin(2*p)+.09*np.sin(3*p))*np.minimum(t*38,1)*np.clip((2.04-t)*3,0,1)
    send(music,at,bass*(.78-.22*np.cos(4*pi*t)),.125 if 2<=bar<34 else .064)
    if 3<=bar<33 and bar not in (15,16,26,31):
        for i in range(8):
            if bar in (4,9,14,20,24,26) and i>=6: continue
            drums(at+i*.25,i,.52 if bar in (2,3,8,13,23,25) else .94)
            if i in (0,3,5,7) or (bar in (11,12,15,16,21,22) and i in (2,6)):
                glass(at+i*.25,ch[[0,1,2,1,0,2,1,0][i]]+12,.036 if i else .056,(-1)**i*.49,.68)
    if bar in (0,5,11,17,24,29,34):
        for i,(n,dt) in enumerate(zip([69,76,74,71 if bar==34 else 72],[.02,.26,.51,.895])):
            glass(at+dt,n,.11 if bar in (0,34) else .059,(i-1.5)*.28,2.42)

# Bowed harmonics and delayed, panning ticks track the process archive.
for at,notes in [(0,[50,57,64]),(4,[48,55,62]),(16,[46,53,60]),(20,[53,60,67]),(28,[43,50,57]),(48,[50,57,64]),(64,[50,57,64]),(68,[50,54,61])]:
    for i,n in enumerate(notes):
        t=times(4.7); p=note(n)*2*pi*t+.11*np.sin(31*t+i)
        x=sum(np.sin((j+1)*p)*np.exp(-j*.41) for j in range(7))
        send(music,at,x*np.sin(pi*t/4.7)**2,.031,(i-1)*.7)
for k in range(36):
    t=times(.16)
    send(fx,2.85+k*.095,noise(t,900,6500)*np.exp(-65*t),.018+.006*np.sin(k),np.sin(k*.33)*.8)
for at in (2.8,4,6.5,10,14,18,22,26,30,34,38,40.5,44,48,50,52,55,58,64,65):
    t=times(.68)
    for k in (0,1):
        x=noise(t,320 if k else 95,5400 if k else 800)
        send(fx,at-.49,x*np.exp(-abs(t-.46)*11),.023 if k else .047,(-1)**k*.46)
    t=times(.57)
    send(fx,at,np.sin(2*pi*(42*t+1.1*(1-np.exp(-35*t))))*np.exp(-9*t),.185)
for at in (0.25,0.5,0.75,1,3.25,3.5,3.75,5,5.5,6.5,9.75,12.25,14.53,16.25,17.25,21.61,26.5,34.1,35,42.26,45.34,46.74,50,53.6,55,55.25,55.5,59.25,61.75,62,65):
    t=times(.087)
    for dt,f in [(0,1390),(.047,830)]:
        click=(noise(t,450,7800)*.41+np.sin(2*pi*t*f))*np.exp(-104*t)
        send(fx,at+dt,click,.107,.1)
    if at in (6.5,14.53,34.1,42.26,46.74,53.6,55.5,62):
        glass(at+.04,84,.079,-.2,.46)

cues=json.loads((HERE/'cues.json').read_text(encoding='utf8'))
def timecode(t):
    ms=round(t*1000)
    return f'00:{ms//60000:02}:{ms//1000%60:02},{ms%1000:03}'
for idx,locale in [(2,'zh-CN')]:
    s='\n'.join(f'{i+1}\n{timecode(c[0])} --> {timecode(c[1])}\n{c[idx]}\n' for i,c in enumerate(cues))
    (OUT/f'Velt.{locale}.srt').write_text(s,encoding='utf-8-sig')
sr,dry=wavfile.read(HERE/'assets/voice.wav')
voice=signal.resample_poly(dry.astype(np.float32)/32768,SR,sr)
env=signal.sosfilt(signal.butter(1,3,fs=SR,output='sos'),np.abs(voice))
duck=1-.52*np.clip(env*16,0,1)
mix=music*duck[:,None]+fx
mix+=voice[:,None]*1.04
for delay,lvl,pan in [(.041,.047,-.65),(.059,.039,.61),(.089,.021,-.43)]:
    send(mix,delay,voice,lvl,pan)
mix=np.tanh(mix)*.94
mix[-SR:] *= np.linspace(1,0,SR)[:,None]
wavfile.write(OUT/'Velt-mix.wav',SR,np.round(mix*32767).astype('<i2'))
print('Mix: %.2f s / peak %.2f dBFS / RMS %.2f dBFS' % (len(mix)/SR,20*np.log10(np.max(abs(mix))),10*np.log10(np.mean(mix**2))))
