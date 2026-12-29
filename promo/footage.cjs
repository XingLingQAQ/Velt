// Compose the UI plates at source coordinates; the repository PNGs are read only.
const fs = require('node:fs');
const path = require('node:path');
const {createCanvas, loadImage} = require('@napi-rs/canvas');
const root = path.resolve(__dirname, '..');
const out = path.join(root, 'dist/promo-v2');
const src = path.join(root, 'docs/showcase/zh-CN');
const processes = ['chrome','visual-studio-code','rust','docker-icon','discord-icon','steam',
    'terminal','velt','nodejs-icon','postgresql','explorer','redis'];
const ports = [8,8,3,9,11,3];
const rows = [373.5,426,478.5,531,583.5,636,688.5,741,846,898.5,951,1003.5];

async function footage() {
    fs.mkdirSync(out,{recursive:true});
    const icons = await Promise.all(processes.map(n => loadImage(n==='velt' ?
        path.join(root,'assets/velt-icon.svg') : path.join(__dirname,'assets',n+(n==='explorer'?'.png':'.svg')))));
    const ui = [null];
    for(const file of fs.readdirSync(src).filter(s=>/^0[1-7]-.*png$/.test(s)).sort()) {
        const img = await loadImage(path.join(src,file));
        if(ui.length!==7 && (img.width!==1920 || img.height!==1140)) throw Error('Check UI scaling: '+file);
        const c = createCanvas(img.width,img.height);
        const g = c.getContext('2d');
        g.drawImage(img,0,0);
        const place = (id,x,y) => {
            g.fillStyle='#fff'; g.fillRect(Math.floor(x)-15,Math.floor(y)-15,31,31);
            const icon = icons[id], scale=(id===7?29:25)/Math.max(icon.width,icon.height);
            const w=icon.width*scale, h=icon.height*scale;
            g.imageSmoothingQuality='high';
            g.drawImage(icon,Math.round(x-w/2),Math.round(y-h/2),Math.round(w),Math.round(h));
            const px = g.getImageData(x-11,y-11,22,22).data;
            let ink=0;
            for(let k=0;k<px.length;k+=4) if(Math.min(px[k],px[k+1],px[k+2])<170) ink++;
            if(ink<30) throw Error('Empty icon: '+processes[id]);
        };
        if(ui.length===1) rows.forEach((y,i)=>place(i,364.5,y));
        if(ui.length===4) ports.forEach((id,i)=>place(id,832.5,484.5+i*52.5));
        ui.push(c);
    }
    return {icons, ui};
}
if(require.main === module) footage().then(({ui})=>{
    const c=createCanvas(1620,1020),g=c.getContext('2d');
    g.fillStyle='#eef2f2';g.fillRect(0,0,1620,1020);
    g.drawImage(ui[1],318,245,560,805,32,24,672,966);
    g.drawImage(ui[4],320,403,759,370,744,24,849,414);
    g.drawImage(ui[4],320,157,759,241,744,471,849,270);
    g.drawImage(ui[7],0,0,776,268,774,746,776,268);
    fs.writeFileSync(path.join(out,'Velt-icons.jpg'),require('./preview.cjs')(c));
});
module.exports={footage,out,root};

