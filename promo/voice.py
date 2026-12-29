"""Optional local re-voicing. The finished dry take is included in assets/."""
from pathlib import Path
import json
import numpy as np
import onnxruntime as ort
from scipy.io import wavfile
from scipy import signal

here = Path(__file__).resolve().parent
models = here.parent / 'target/film'
rate = 24000
vocab = json.loads((models/'tokenizer.json').read_text(encoding='utf8'))['model']['vocab']
voice = np.fromfile(models/'package/voices/zf_xiaoxiao.bin', dtype='<f4').reshape(-1,256)
options = ort.SessionOptions()
options.intra_op_num_threads = 6
session = ort.InferenceSession(str(models/'model.onnx'), options, providers=['CPUExecutionProvider'])
track = np.zeros(rate*72, np.float32)
from misaki.zh import ZHG2P
g2p=ZHG2P()
for start,end,text,*spoken in json.loads((here/'cues.json').read_text(encoding='utf8')):
    phrase=(spoken or [text])[0]
    phones=g2p(phrase)[0].replace('Velt','vˈɛlt').replace('Windows','wˈɪndoʊz').replace('Control','kəntɹˈoʊl')
    phones=phones.replace('i→ɕja↘','i↗ɕja↘').replace('pu↘jʊ↘ŋ','pu↗jʊ↘ŋ').replace('pu↘ʦai↘','pu↗ʦai↘').replace('ꭧʰu↓li↓','ꭧʰu↗li↓').replace('kwa↓nli↓','kwa↗nli↓')
    print(phones,flush=True)
    tokens = [vocab[c] for c in phones]
    speed = .91
    for attempt in range(4):
        x = session.run(None,dict(input_ids=np.array([[0,*tokens,0]],np.int64),
            style=voice[[len(tokens)]], speed=np.array([speed],np.float32)))[0].ravel()
        nz = np.flatnonzero(abs(x)>.005)
        x = x[max(0,nz[0]-1200):nz[-1]+1950]
        if len(x) / rate < end-start-.01: break
        speed *= len(x)/rate/(end-start-.09)
    print(f'{start:5.2f}  {len(x)/rate:.2f}s   x{speed:.2f}  {text}',flush=True)
    assert start+len(x)/rate <= end+.03
    x = signal.sosfilt(signal.butter(2,85,'high',fs=rate,output='sos'), x)
    x = np.tanh(x * .152/np.sqrt(np.mean(x*x))*1.35)
    x *= .158/np.sqrt(np.mean(x*x))
    x[:160] *= np.linspace(0,1,160)
    x[-420:] *= np.linspace(1,0,420)
    offset = round(start*rate)
    track[offset:offset+len(x)] = x
wavfile.write(here/'assets/voice.wav',rate,(np.clip(track,-.99,.99)*32767).astype('int16'))
