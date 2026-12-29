const jpeg=require('./preview.cjs');
// Frame-accurate motion graphics. All transforms use a 1920 x 1080 design surface.
const {createCanvas}=require('@napi-rs/canvas');
const fs=require('node:fs');
const path=require('node:path');
const {spawn}=require('node:child_process');
const {once}=require('node:events');
const {footage,out}=require('./footage.cjs');
const cues=require('./cues.json');
const projectUrl=fs.readFileSync(path.resolve(__dirname,'../README.md'),'utf8').match(/github[.]com\/[^/]+\/Velt\/releases/)[0].split('/releases')[0]; const W=1920,H=1080,FPS=30;
const canvas=createCanvas(W,H),g=canvas.getContext('2d');
const ink='#141820',slate='#242b37',paper='#f6f8fc',ice='#91bdff',blue='#225ee4',sky='#659ffd',dim='#586981';
const en='Arial',cn='Microsoft YaHei',mono='Consolas';
const {sin,cos,PI}=Math, tau=PI*2;
const sat=x=>Math.min(1,Math.max(0,x));
const mix=(a,b,k)=>a+(b-a)*k;
const ramp=(t,a,b)=>sat((t-a)/(b-a));
const smooth=(t,a,b)=>{const k=ramp(t,a,b);return k*k*(3-2*k)};
const ease=(t,a,b)=>1-(1-ramp(t,a,b))**4;
const two=i=>String(i).padStart(2,'0');
let ui,icons,clock;
function local(fn){g.save();fn();g.restore()}
function opacity(k,fn){if(k>0)local(()=>{g.globalAlpha*=sat(k);fn()})}
function rect(x,y,w,h,c,r=0){
    g.fillStyle=c;
    if(r){g.beginPath();g.roundRect(x,y,w,h,r);g.fill()}
    else g.fillRect(x,y,w,h);
}
function clip(x,y,w,h,fn,r=0){local(()=>{
    g.beginPath();g.roundRect(x,y,Math.max(0,w),Math.max(0,h),r);g.clip();fn();
})}
function line(x,y,u,v,c,l=1){
    g.beginPath();g.moveTo(x,y);g.lineTo(u,v);g.strokeStyle=c;g.lineWidth=l;g.stroke();
}
function polygon(pts,c){
    g.beginPath();for(const [x,y] of pts)g.lineTo(x,y);g.closePath();g.fillStyle=c;g.fill();
}
function circle(x,y,r,c,width=0,a=0,b=tau){
    g.beginPath();g.arc(x,y,r,a,b);
    if(width){g.strokeStyle=c;g.lineWidth=width;g.stroke()}else{g.fillStyle=c;g.fill()}
}
function type(s,x,y,size,c=ink,weight=700,font=en,align='left',max=2048){
    g.font=`${weight} ${size}px "${font}"`;g.fillStyle=c;
    g.textAlign=align;g.textBaseline='middle';g.fillText(String(s),x,y,max);
}
function code(s,x,y,c=ink,size=21,align='left'){type(s,x,y,size,c,400,mono,align)}
function rise(s,x,y,size,c,t,font=cn,weight=700,align='left',max=2048){
    const e=ease(t,0,.68);
    clip(0,y-size*.73,W,size*1.46,()=>type(s,x,y+(1-e)*size*1.5,size,c,weight,font,align,max));
}
function cross(x,y,c,r=9){line(x-r,y,x+r,y,c,1.5);line(x,y-r,x,y+r,c,1.5)}
function mark(x,y,h,col,peak=col,phase=1){
    [96,280,176,76].forEach((v,i)=>{
        const n=phase<1?mix(44,v,ease(phase,i*.11,.65+i*.11)):v;
        rect(x+(70*i-127)*h/280,y-n*h/560,44*h/280,n*h/280,i===1?peak:col,22*h/280);
    });
}
function shade(x,y,u,v,...colors){
    const a=g.createLinearGradient(x,y,u,v);colors.forEach((c,i)=>a.addColorStop(i/(colors.length-1),c));return a;
}
function grid(dark=false){
    rect(0,0,W,H,dark?shade(80,1080,1540,0,'#0b0e14','#171c25','#202939'):shade(0,100,1730,980,'#e2e8f1','#fafbfd','#f0f4fa','#dce5f2'));
    for(let i=0;i<22;i++)for(let j=1;j<13;j++)rect((96*i+clock*5)%2016-48,j*90,2,2,dark?'#a9caff26':'#32466b27');
}
function hatch(x,y,w,h,c){clip(x,y,w,h,()=>{
    for(let i=-h;i<w;i+=9)line(x+i,y+h,x+i+h,y,c,2);
})}
function dial(x,y,r,dark=false,active=.2){
    const c=dark?'#bad1f974':'#32436678', accent=dark?ice:blue;
    circle(x,y,r-28,c,1);circle(x,y,r-64,c,1,clock*.18,clock*.18+3.6);
    circle(x,y,r-28,accent,5,-PI/2,-PI/2+active*tau);
    for(let i=0;i<120;i++){
        const a=i*tau/120-PI/2,d=i%10?i%2?5:10:19;
        line(x+cos(a)*r,y+sin(a)*r,x+cos(a)*(r-d),y+sin(a)*(r-d),i<120*active?accent:c,i%10?1.5:3);
    }
}
function head(section,num,dark=false){
    const f=dark?paper:ink,a=dark?ice:blue;
    mark(99,66,42,f,a);type('Velt',136,66,33,f);
    code(section,1840,68,f,21,'right');
    for(let j=0;j<7;j++)rect(237+j*15,59,8,14,j===num-1?a:dark?'#ffffff30':'#121c3424');
}
function footer(dark=false){
    const f=dark?paper:ink,a=dark?ice:blue;
    line(80,1034,1840,1034,dark?'#c0d9ff3e':'#21365832');
    rect(80,1033,1760*clock/72,2,a);
}
function pointer(x,y,hit=10,scale=1){local(()=>{
    g.translate(x,y);g.scale(scale,scale);
    if(hit>=0&&hit<.52)opacity(1-hit/.52,()=>circle(0,0,9+hit*136,blue,6));
    const z=1-.17*Math.exp(-180*hit*hit);g.scale(z,z);
    g.beginPath();for(const [a,b] of [[0,0],[2,44],[13,32],[23,51],[32,46],[22,28],[38,28]])g.lineTo(a,b);
    g.closePath();g.strokeStyle='#fff';g.lineWidth=5;g.lineJoin='round';g.stroke();g.fillStyle=ink;g.fill();
})}
function plate(id,x,y,w,shadow=true){
    const h=w*1140/1920;
    if(shadow)drop(x,y,w,h);
    clip(x,y,w,h,()=>g.drawImage(ui[id],x,y,w,h),11);
    g.strokeStyle='#26385753';g.lineWidth=1.5;g.beginPath();g.roundRect(x,y,w,h,11);g.stroke();
}
function tab(n,s,x,y,t,dark=false){
    const c=dark?ice:ink;
    const w=Math.max(0,ease(t,0,.55)*56);
    if(w>0)rect(x,y-21,w,42,c);
    opacity(ease(t,.12,.55),()=>{
        code(n,x+28,y+2,dark?ink:ice,24,'center');
        code(s,x+78,y+2,dark?paper:ink,24);
    });
}

function drop(x,y,w,h,r=12){
    for(let i=10;i>0;i--)rect(x-i*3,y-i*.9,w+i*6,h+i*4.5,'#172f5105',r+i*2);
}
const names=['Google Chrome','Visual Studio Code','Rust Language Server','Docker Desktop','Discord','Steam Client','Windows Terminal','Velt','Node.js','PostgreSQL','Windows Explorer','Redis'];
const mem=['1.64 GB','1.21 GB','980 MB','640 MB','412 MB','328 MB','148 MB','28.0 MB','215 MB','186 MB','164 MB','62 MB'];
function archive(t){
    grid();
    const open=smooth(t,2.14,3.26),focus=smooth(t,5.34,6.92),select=smooth(t,6.55,7.55),join=smooth(t,8.5,10);
    const x=mix(960,445,select),y=mix(510,482,select);
    if(open<1)opacity(1-open,()=>{
        for(let i=0;i<144;i++){
            const a=i*tau/144+.22*t,r=301+240*(1-ease(t,0,1.35))+500*open;
            let h=i%12?6:21;
            opacity(ease(t,i*.006,i*.006+.5),()=>line(960+r*cos(a),501+r*sin(a),960+(r+h)*cos(a),501+(r+h)*sin(a),i%12?'#677a964c':blue,1.6));
        }
        for(let i of [-1,1]){line(960+350*i,501,960+804*i,501,'#30446440');cross(960+i*804,501,blue)}
        local(()=>{g.translate(960,495);g.scale(1+open*3,1+open*3);mark(0,-44*ease(t,.85,1.42),207,ink,blue,ease(t,.12,1.3));});
        opacity(ease(t,.88,1.5)*(1-smooth(t,2.12,2.48)),()=>type('Velt',960,636,91,ink,700,en,'center'));
    });
    if(open>0 && focus<1)opacity(open*(1-smooth(t,3.72,4.53)),()=>{
        // Edges of the four bars multiply into a rolled, receding stack of process files.
        const travel=smooth(t,2.25,4.75),roll=(-.12-.24*travel);
        local(()=>{g.translate(960,510);g.rotate(roll);
            for(let j=38;j>=-10;j--){
                const z=j-travel*14+10,scale=1/(1+.115*Math.max(z,0));if(z<0)continue;
                for(let dir of [-1,1]){
                    const xx=dir*(1480*scale-57),h=1540*scale,w=(112+180*travel)*scale;
                    local(()=>{g.translate(xx,0);g.transform(1,-dir*.43,0,1,0,0);
                        rect(-w/2,-h/2,w,h,shade(-w/2,0,w/2,0,'#9aaec9','#e8eff8','#fff'),w*.05);
                        rect(dir*w*.4,-h/2,w*.045,h,j%7?'#9eb0c6':blue);
                        if(scale>.21){let id=(j+12+(dir+1)*3)%12;g.drawImage(icons[id],-w*.27,-w*.27,w*.54,w*.54);code(two(id+1),0,h*.36,ink,w*.25,'center')}
                    });
                }
            }
        });
    });
    let wall=smooth(t,3.52,4.68);
    if(wall>0&&join<1)opacity(smooth(t,3.55,4.25)*(1-smooth(t,8.53,9.3)),()=>{
        local(()=>{g.translate(x,y);let k=.18+.51*wall+.75*focus;g.scale(k,k);g.transform(1,-.09*(1-focus),.04*(1-focus),1,0,0);
            for(let r=-1;r<=1;r++)for(let c=-1;c<=2;c++){
                const mid=!r&&!c,id=((c+4*r)%12+12)%12;
                
                const u=c*416-208*(1-focus)+(1-focus)*(1-wall)*1480,v=r*307;
                if(Math.abs(u)*k>1320||Math.abs(v)*k>760)continue;
                opacity(mid?1:(1-select)*.94,()=>{
                    drop(u-192,v-137,384,274);rect(u-192,v-137,384,274,shade(u,v-137,u,v+137,'#ffffff','#f2f6fc'),10);
                    code('APP   /   '+two(id+1),u-164,v-105,mid?blue:dim,16);code(mem[id],u+164,v-105,ink,18,'right');
                    line(u-164,v-81,u+164,v-81,'#d1dbea');
                    if(!mid||!join)g.drawImage(icons[id],u-53,v-53,106,106);type(names[id],u,v+93,26,ink,700,en,'center');
                    if(mid){rect(u-192,v-137,384,5,blue);for(let d of [-1,1])cross(u+208*d,v,blue)}
                });
            }
        });
        opacity(select,()=>{
            code('01    /    MEMORY',884,312,blue,25);type('1.64',857,485,249,ink);type('GB',1370,530,113,blue);
            for(let i=0;i<64;i++)rect(884+i*13,687,8,38,i<64*ease(t,6.85,8.31)?blue:'#d2dbea');
        });
    });
    if(t>3.5&&t<7.55)opacity(smooth(t,3.5,4.4)*(1-select),()=>{
        rect(0,880,W,200,shade(0,880,0,980,'#f6f8fc00','#f6f8fc'));
        rect(0,0,W,125,shade(0,0,0,125,'#f6f8fc','#f6f8fc00'));
    });
    opacity(smooth(t,6.95,7.55),()=>head('PROCESSES    /    12',1));
    if(join>0){
        opacity(smooth(t,8.92,9.82),()=>processView(t-10));
        const k=smooth(t,8.5,9.86),cx=mix(445,760.5,k),cy=mix(482,394,k)-120*sin(PI*k),size=mix(152.64,17.3,k);
        g.drawImage(icons[0],cx-size/2,cy-size/2,size,size);
    }
    footer();
}
function processView(t){
    const a=smooth(t,-1.5,0),z=smooth(t,1.2,2.65);
    let w=1330+70*z,x=508-60*z+440*(1-a)**2,y=135-15*z;
    plate(1,x,y,w);
    let s=w/1920;
    rect(x+321*s,y+348*s,1562*s,52*s,'#2563eb1f');rect(x+321*s,y+348*s,5,52*s,blue);
    code('01  /  APPLICATIONS',83,212,blue,21);
    type('按应用',80,332,86,ink,700,cn);type('汇总',80,433,86,blue,700,cn);
    for(let i=0;i<3;i++){
        let q=ease(t,.22*i,.22*i+1.12),cy=597+i*104;
        line(106,cy,354,cy,'#7f94b6',2);
        opacity(q,()=>{rect(84,cy-27,204,52,paper);code(mem[i],91,cy,blue,35)});
        if(q<1)for(let j=0;j<4;j++)g.drawImage(icons[i],91+48*j+(234-48*j)*q,cy-18,36,36);
        g.drawImage(icons[i],313,cy-31,62,62);
    }
}
function processScene(t){grid();head('PROCESSES    /    12',1);processView(t);footer()}

function portable(t){
    grid(true);head('PORTABLE EDITION',7,true);
    const e=ease(t,0,1.13),f=smooth(t,1.2,3.62);
    const x=1350,y=497+sin(t*2)*10;
    dial(x,y,382,true,.18+.60*e);
    cross(x-428,y,ice);cross(x+428,y,ice);
    local(()=>{
        g.translate(x,y);g.transform(1-.22*(1-f),.31*(1-f),-.34*(1-f),1-.20*(1-f),0,0);
        for(let i=4;i>=0;i--){
            const w=490-45*(1-e)+i*3,yt=-w/2+(i-2)*(102-96*f)-385*(1-e);
            if(!i){g.drawImage(icons[7],-w/2,yt,w,w);continue}
            rect(-w*.45,yt+w*.05,w*.90,w*.90,i===4?ice:slate,w*.22);
            g.beginPath();g.roundRect(-w*.45,yt+w*.05,w*.90,w*.90,w*.22);
            g.strokeStyle=i===4?ink:sky;g.lineWidth=2;g.stroke();
            hatch(-122,yt+w*.72,244,48,'#9dc3ff61');
        }
    });
    opacity(smooth(t,3.5,4),()=>pointer(1550-142*smooth(t,3.5,3.98),590,t<3.9?t-3.75:t-4));
    opacity(e,()=>code('velt.exe',x,901,ice,28,'center'));
    tab('EXE','PORTABLE   /   WINDOWS 10 & 11',94,242,t,true);
    rise('单文件便携版',88,356,73,paper,t-.035);
    rise('≈',86,571,136,ice,t-.2,en);
    rise('1',178,565,355,ice,t-.29,en);
    rise('MB',402,614,188,ice,t-.35,en);
    line(96,760,796,760,'#b1c6ee56');
    rise('无需安装，无需额外运行库',96,830,43,paper,t-.4,cn,400);
    footer(true);
}

// The close-up joins the real name and usage columns, omitting their empty gap.
function processTable(x,y,sc,t,hold=false){local(()=>{
    g.translate(x,y);g.scale(sc,sc);
    const w=848;
    const values=[1.64,1.21,.98,.64,.412,.328,.148,.028];
    rect(9,12,w,502,'#11191321',10);rect(0,0,w,502,'white',10);
    const strip=(sy,dy,h,dx)=>{
        g.drawImage(ui[1],323,sy,485,h,dx,dy,485,h);
        g.drawImage(ui[1],1345,sy,339,h,dx+490,dy,339,h);
    };
    clip(0,0,w,502,()=>{
        strip(248,7,49,9);
        for(let i=0;i<8;i++){
            const a=ease(t,.03*i,.58+i*.03);
            const moving=hold?(1-smooth(clock,14.18,14.53)+smooth(clock,17.22,17.58)):0;
            const dy=67+i*53+(i===4?53:i===5?-53:0)*moving;
            opacity(a,()=>strip(348+i*52.5,dy,51,9+120*(1-a)));
            const k=ease(t,.3+i*.045,.97+i*.045);
            rect(834,dy+3,5,k*45*values[i]/1.64,blue);
            if(i===(hold?1:0)){
                const b=ease(t,hold?.3:.62,hold?.61:1.38);
                rect(0,dy,830*b,50,'#307cff20');rect(0,dy,4*b,50,'#245cdc');
            }
        }
    });
})}

function key(x,y,w,h,label,k){
    rect(x,y+14,w,h,'#485064',18);
    rect(x,y+11*k,w,h,k>.5?ice:paper,18);
    type(label,x+w/2,y+h*.51+11*k,h*.55,ink,700,en,'center');
}
function freeze(t){
    grid(true);head('PROCESS MANAGEMENT',1,true);
    const q=smooth(t,.43,.58)*(1-smooth(t,3.05,3.23));
    const x=606+105*(1-ease(t,0,.8)),y=179;
    processTable(x,y,1.4,3,true);
    rise('固定排序',86,315,90,paper,t);
    key(91,447,339,175,'Ctrl',q);
    for(let j=0;j<32;j++){
        const a=j*.29+(t-Math.min(2.56,Math.max(0,t-.5)))*8;
        const h=8+(1-q)*(43+35*sin(a));
        rect(95+j*12,759-h*.5,5,h,ice);
    }
    code(q>.5?'HOLD    /    PAUSED':'RELEASE    /    LIVE',95,833,paper,23);
    const z=smooth(t,.68,2.25);
    pointer(x+mix(986,391,z),y+mix(457,215,z),t-2.25,1.3);
    footer(true);
}

function performance(t){
    grid();head('PERFORMANCE',2);
    const e=ease(t,0,.93),q=smooth(t,1.74,3);
    rect(0,150,764,732,shade(0,150,700,850,'#dfeafa','#9ec5ff'));
    rise('实时性能',89,282,90,ink,t);
    rise('60',77,518,214,ink,t-.1,en);rise('秒',346,559,80,ink,t-.21);
    line(90,690,468,690,ink,2);
    code('CPU  /  GPU  /  RAM',90,749,ink,28);
    code('DISK /  NETWORK',90,801,ink,28);
    const x=521+309*(1-e)-14*q,y=141+44*(1-e),w=1301+18*q;
    plate(2,x,y,w);
    const s=w/1920;
    local(()=>{
        g.translate(x,y);g.scale(s,s);
        const k=smooth(t,.26,2.47);
        const values=[604,596,591,576,583,591,586,570,578,589,594,585,573,582,587,592,587,580,587,589];
        const m=k*(values.length-1),i=Math.floor(m),yy=mix(values[i],values[Math.min(i+1,19)],m-i);
        const xx=657+1203*k;
        rect(657,287,1203*k,382,'#307cff1e');line(xx,287,xx,669,'#2562de',3);
        circle(xx,yy,10,ink);circle(xx,yy,6,ice);
        const click=smooth(t,2.44,3.57);
        pointer(mix(1292,865,click),mix(738,199,click),t-3.61,1.55);
    });
    footer();
}
function cores(t){
    grid(true);head('PERFORMANCE',2,true);
    rise('逻辑处理器',86,216,71,paper,t);
    code('32   /   LOGICAL PROCESSORS',565,223,ice,26);
    type('示例数据',1832,228,24,paper,400,cn,'right');
    for(let i=0;i<32;i++){
        const col=i%8,row=Math.floor(i/8),k=ease(t,.04*col+.09*row,.65+.04*col+.09*row);
        const x=88+col*220,y=318+row*147+(1-k)*57;
        const fade=smooth(t,3.48+col*.03,4.03+col*.03);
        opacity(k*(1-fade),()=>{
            rect(x,y,205,132,slate);
            code(two(i),x+10,y+20,paper,18);
            const pts=[];
            for(let j=0;j<=52;j++){
                const n=j+12*t;
                const f=.5+.31*sin(.26*n-2*i)+.11*cos(n*.72+i)+.08*sin(n*1.89+i);
                const v=f*(.4+.43*(.5+.5*sin(1.78*i)));
                pts.push([x+4+j*3.8,y+122-v*97*k]);
            }
            polygon([[x+4,y+126],...pts,[x+201,y+126]],i%6?'#64a3ff27':'#9dc3ff34');
            g.beginPath();for(const [a,b] of pts)g.lineTo(a,b);
            g.lineWidth=2;g.strokeStyle=i%6?sky:ice;g.stroke();
            circle(...pts.at(-1),3,paper);
        });
    }
    footer(true);
}
function heat(t){
    grid(true);head('PERFORMANCE',2,true);
    rise('负载热力图',78,287,85,paper,t);
    rise('30',63,510,268,ice,t-.1,en);rise('天',394,574,80,ice,t-.21);
    code('30 DAYS  ×  24 HOURS',91,720,paper,26);
    type('示例数据',91,797,26,paper,400,cn);
    const k=smooth(t,.64,3.23);
    local(()=>{
        g.translate(690-42*k,162+34*k);g.transform(1,.039*(1-k),-.1*(1-k),1,0,0);
        for(let j=0;j<24;j++){
            if(j%6===0)code(two(j)+':00',-20,j*27.5+14,sky,19,'right');
            for(let i=0;i<30;i++){
                const f=ease(t,.032*i+.008*j,.76+.032*i+.008*j);
                const a=sin(i*72.77+j*9.64)*.14+cos(i*1.93)*.12;
                const v=sat(.38+.29*sin((j-6)*.27)+a+.08*sin(i*3.97+j*.6));
                const col=['#222b3a','#283f61','#2758ab','#397aea','#73acff','#c6e3ff'][Math.floor(v*5.99)];
                const x=i*38.5,y=j*27.5;
                rect(x,y+25*(1-f),35,24*f,col);
            }
        }
        const cx=1151*ramp(t,.14,3.54);
        line(cx,0,cx,659,paper,2);polygon([[cx-9,-12],[cx+9,-12],[cx,-1]],paper);
        code('30 DAYS AGO',0,694,paper);code('TODAY',1146,694,paper,21,'right');
    });
    footer(true);
}
function ports(t){
    grid();head('FILES & PORTS',3);
    const hit=smooth(t,4.09,4.15),found=smooth(t,4.45,5.16),e=ease(t,0,.9);
    const x=86,y=161;
    rise('占用与端口',x,y+64,74,ink,t);
    code('LOCAL   /   TCP',1824,222,dim,25,'right');
    drop(x,321,1749,478);rect(x,321,1749,478,'white',15);
    local(()=>{
        const sc=1.82-.26*found;
        g.translate(x+14+148*(1-e),335+346*found);g.scale(sc,sc);
        const w=1722/sc,h=mix(245,63,found);
        clip(0,0,w,h,()=>{
            rect(0,0,w,h,'white');
            g.drawImage(ui[4],320,220,999,416,0,0,999,416);
            if(hit){
                rect(291,70,82,38,ink,19);code(':3000',332,90,paper,18,'center');
                rect(32,19,603,32,'#f4f4f6');code(':3000',35,36,ink,20);
                rect(0,290,w,130,'#fff');
            }
            if(found>.01){
                rect(0,0,w,h,'white');
                g.drawImage(ui[4],320,458,817,53,0,h-59,817,53);
                g.drawImage(ui[4],1549,458,115,53,w-130,h-59,115,53);
            }
            const p=smooth(t,1.95,4.1);
            opacity(1-smooth(t,4.25,4.45),()=>pointer(mix(684,342,p),mix(188,92,p),t-4.1,.88));
        });
    });
    opacity(found,()=>{
        rect(100,335,1721,330,shade(100,335,1821,665,'#eaf2ff','#bfd7ff')); 
        rise(':3000',165,501,166,ink,t-4.56,mono);
        const x=705+210*ease(t,4.8,5.65);
        line(689,501,x,501,ink,5);line(x-30,476,x,501,ink,5);line(x-30,526,x,501,ink,5);
        g.drawImage(icons[8],984,414,145,163);
        rise('node.exe',1161,502,128,ink,t-4.99,en);
    });
    opacity(ease(t,4.92,5.8),()=>{code('PID   7120',1829,864,ink,26,'right');code('127.0.0.1:3000',92,864,ink,26)});
    footer();
}
function memory(t){
    grid(true);head('MEMORY CLEANER',4,true);
    const zoom=smooth(t,2.24,3.12),press=smooth(t,4.2,4.36),a=ease(t,0,.75);
    rise('内存清理',86,223,78,paper,t);
    code('PHYSICAL MEMORY    /    14.19 GB  +  17.81 GB',1833,227,sky,23,'right');
    const sc=1.37,x=87,y=317+145*(1-a)+38*(1-zoom);
    local(()=>{
        g.translate(x,y);g.scale(sc,sc);
        clip(0,0,1273,334+49*zoom,()=>{
            rect(0,0,1273,411,'white');
            const sy=mix(155,705,zoom);
            g.drawImage(ui[3],469,sy,1273,411,0,0,1273,411);
            if(press){
                rect(828,202,79,55,'#fbfbfd');
                rect(832,208,72,43,'#dfe0e4',9);rect(833,209,70,41,'#fff',8);
                type('关闭',868,230,17,ink,400,cn,'center');
                rect(991,207,72,44,ink,9);code('80%',1027,230,paper,19,'center');
            }
            const k=ease(t,0,1.36);
            const move=smooth(t,2.26,4.26);
            pointer(mix(651-529*k,1025,move)+31*smooth(t,4.41,4.93),228+49*smooth(t,4.41,4.93),zoom?t-4.26:t-1.36,1.03);
        },7);
        opacity(smooth(zoom,.72,1),()=>{
            rect(0,0,1273,128,shade(0,0,1273,128,'#edf4ff','#bad5ff'));
            type('超过',52,65,43,ink,700,cn);type('80%',175,66,85,ink);
            type('自动清理',403,66,44,ink,700,cn);
            for(let i=0;i<50;i++)rect(723+i*10,39,6,51,i<40*ease(t,2.9,4.27)?ink:'#709fdc');
        });
    });
    footer(true);
}

function reorder(t){
    grid();head('DESKTOP WIDGET',5);
    const p=ease(t,0,.83),lift=smooth(t,1.27,1.52)*(1-smooth(t,2.74,2.94));
    const a=smooth(t,1.56,2.74),dy=190*(1-a);
    rect(0,165,729,687,shade(0,165,730,851,'#e4edfb','#a5caff'));
    rise('自定义',85,345,102,ink,t);
    rise('桌面浮窗',85,469,102,ink,t-.09);
    line(92,632,485,632,ink,2);
    code('DRAG TO REORDER',92,687,ink,26);
    local(()=>{
        g.translate(578+360*(1-p),223);g.scale(1.18,1.18);
        rect(10,13,1064,485,'#16234032',13);rect(0,0,1064,485,'#fff',13);
        type('显示指标与排序',27,41,25,ink,700,cn);
        const row=(i,y,x=0)=>{
            rect(x+13,y,1038,62,'#fbfbfd',7);
            g.drawImage(ui[5],641,751+i*63.15,291,60,x+18,y,291,60);
            g.drawImage(ui[5],1764,751+i*63.15,97,60,x+933,y,97,60);
        };
        for(let i=1;i<6;i++)row(i,79+i*65-(i>3?0:65*smooth(dy,i*65-50,i*65-9)));
        const y=79+dy,x=22*lift;
        opacity(lift,()=>rect(x+10,y+3,1047,68,'#13254752',7));
        row(0,y,x);opacity(lift,()=>rect(13+x,y,1038,62,'#4c91ef50',7));
        const h=smooth(t,.35,1.34);
        pointer(43+x+258*(1-h),y+29+104*(1-h),t-1.34,1.08);
    });
    footer();
}
function widget(t){
    const dark=t>=2;
    grid(dark);head('DESKTOP WIDGET',5,dark);
    const f=dark?paper:ink;
    const e=ease(t,0,.8);
    rise('桌面浮窗',87,225,79,f,t);
    code(dark?'02    DARK':'01    LIGHT',1833,235,f,26,'right');
    const s=2.13-.08*t/4,w=704*s,y=512+130*(1-e);
    const x=960-w/2;
    for(let i=0;i<4;i++){
        const xx=x+[145,296,451,590][i]*s,hh=(i%2?690:352);
        opacity(ease(t,.13+i*.10,.69+i*.10),()=>{
            line(xx,y,xx,hh,dark?sky:dim,2);
            const cy=hh+(i%2?45:-45);
            type(['处理器','内存','上下行网速','显卡'][i],xx,cy,36,f,700,cn,'center');
            circle(xx,hh,6,dark?ice:blue);
        });
    }
    const pill=(onDark)=>{
        rect(x-2,y-43*s+18,w+4,86*s,'#17253a23',90);
        clip(x,y-42*s,w,84*s,()=>g.drawImage(ui[7],37,onDark?149:37,704,84,x,y-42*s,w,84*s),42*s);
    };
    pill(false);
    const dx=mix(-32,1952,smooth(t,1.63,2.34));
    if(dx>0)clip(0,300,dx,380,()=>pill(true));
    if(dx>0&&dx<W)rect(dx,311,5,418,dark?ice:ink);
    hatch(81,839,1752,19,dark?'#8193ac69':'#46556c47');footer(dark);
}
function integration(t){
    grid(true);head('WINDOWS INTEGRATION',6,true);
    const z=smooth(t,2.02,2.69),on=smooth(t,1.58,1.75);
    rise('默认任务管理器',90,229,76,paper,t);
    local(()=>{
        g.translate(82,334-10*z+97*(1-ease(t,0,.67)));
        const s=1756/1230;
        g.scale(s,s);
        clip(0,0,1230,360-252*z,()=>{
            const by=mix(69,236,z);
            g.drawImage(ui[6],636,by,1230,363,0,0,1230,363);
            const yy=292-by;
            rect(1158,yy-17,52,34,'#1a1b1f');
            rect(1159,yy-14,49,28,on>.5?ice:'#777e89',14);
            circle(1173+21*on,yy,10,ink);
            if(!on)rect(0,yy-45,5,91,ice);
            opacity(1-z,()=>pointer(822+366*smooth(t,.33,1.60),yy+114*(1-smooth(t,.33,1.60)),t-1.6,.92));
        },12);
    });
    opacity(z,()=>{
        for(let i=0;i<3;i++){
            const x=275+468*i,k=smooth(t,2.92+i*.26,3.03+i*.26)*(1-smooth(t,4.19,4.46));
            key(x,615+110*(1-z),353,162,['Ctrl','Shift','Esc'][i],k);
            if(i<2)cross(x+410,702,paper,19);
        }
        opacity(smooth(t,4.04,4.47),()=>{
            rect(0,109,W,832,ink);
            const w=1307*ease(t,3.96,4.65)+65*smooth(t,4.65,5.98);
            if(w>5)plate(1,960-w/2,516-w*.297,w);
        });
    });
    footer(true);
}
function end(t,cover=false){
    grid();const q=ease(t,.35,1.45),z=smooth(t,0,6);
    local(()=>{
        g.translate(1400-40*z,526);g.rotate(-.22+.09*z);
        for(let j=16;j<78;j++){
            let h=(.45+.55*sin(j*.15+t*.46)**2)*1000, x=(j-39)*25;
            rect(x,-h/2,14,h,shade(x,-h/2,x,h/2,'#91b5eb00','#87aff486','#91b5eb00'),7);
        }
    });
    local(()=>{g.translate(1298+540*(1-q),538);g.transform(1,.025-.04*z,-.037+.03*z,1,0,0);plate(1,-539,-320,1078)});
    opacity(q,()=>{
        g.drawImage(icons[7],90,252,202,202);type('Velt',312,360,177,ink);
        type('轻量级 Windows',110,553,65,ink,700,cn);type('原生任务管理器',110,640,65,ink,700,cn);
        line(111,755,680,755,blue,3);code(projectUrl,110,805,blue,40);
    });
    code('WINDOWS 10 / 11     +     x64 / ARM64',110,87,dim,22);code('OPEN SOURCE    /    MIT',1812,87,dim,22,'right');
    if(!cover)footer();
}
const timeline=[[0,archive],[10,processScene],[14,freeze],[18,performance],[22,cores],[26,heat],[30,ports],[38,memory],[44,reorder],[48,widget],[52,integration],[58,portable],[64,end]];
function frame(t){
    clock=t;g.resetTransform();g.globalAlpha=1;g.imageSmoothingQuality='medium';
    const i=timeline.findLastIndex(([at])=>at<=t),[at,scene]=timeline[i];
    const next=timeline[i+1],left=next?next[0]-t:10;
    scene(t-at);
    // Carry the previous shot up to the cut. The new image opens along the
    // geometry of its subject, with the actual UI visible behind the reveal.
    if(next&&next[0]!==10&&left<.5){
        const n=next[0],k=smooth(left,.5,0),paint=()=>next[1](0);
        if(n===22||n===26){
            local(()=>{
                g.beginPath();
                for(let j=0;j<8;j++){
                    const q=smooth(k,.035*j,.75+.035*j);
                    g.rect(j*240,540*(1-q),241,1080*q);
                }
                g.clip();paint();
            });
        }else if(n===48||n===58){
            const cx=n===48?960:1350,cy=512;
            local(()=>{g.beginPath();g.roundRect(cx-1510*k,cy-680*k,3020*k,1360*k,Math.min(200,680*k));g.clip();paint()});
        }else if(n===14||n===38||n===52){
            clip(0,0,W*k,H,paint);line(W*k,0,W*k,H,blue,4);
        }else if(n===18||n===30||n===44){
            clip(0,H*(1-k),W,H*k,paint);line(0,H*(1-k),W,H*(1-k),sky,3);
        }
    }
    if(Math.abs(t-64)<.34)local(()=>{
        const x=-2650+4770*smooth(t,63.66,64.34);
        g.transform(1,0,-.22,1,119,0);
        rect(x,0,2520,H,shade(x,0,x+2520,0,'#bfd5fa','#f8fafc','#e6ebf3'));
        for(let j=0;j<9;j++)rect(x+2230+j*33,0,6+j*2,H,blue);
        g.transform(1,0,.22,1,0,0);mark(x+1141,526,150,ink,blue);
    });
    const f=(t>=13.75&&t<17.55)||(t>=21.75&&t<29.55)||(t>=37.75&&t<43.55)||(t>=50&&t<64)?paper:ink;
    g.shadowColor=f===paper?'#141820':'#f6f8fc';g.shadowBlur=6;
    const cue=cues.find(c=>c[0]<=clock&&clock<c[1]);
    if(cue&&left<.5&&[14,22,38,52].includes(next[0])){
        const dark=f===paper;
        rect(0,942,W,138,shade(0,942,0,982,dark?'#14182000':'#f6f8fc00',dark?ink:paper));
    }
    if(cue)opacity(Math.min(1,(clock-cue[0])*10,(cue[1]-clock)*10),()=>type(cue[2],960,995,37,f,400,cn,'center'));
    g.shadowBlur=0;g.shadowColor="transparent";
    opacity(1-smooth(t,0,.46),()=>rect(0,0,W,H,ink));opacity(smooth(t,71,72),()=>rect(0,0,W,H,ink));return canvas;
}
function preview(){
    clock=68;end(4,true);fs.writeFileSync(path.join(out,'Velt-cover.jpg'),jpeg(canvas));
    const times=[1.8,3.4,4.85,6.49,8,11.8,16,20,24,28,33,36,39.8,43,46,49,51,54,56,57.5,59.4,62.4,65.5,70];
    const c=createCanvas(1600,1350),cx=c.getContext('2d');
    times.forEach((t,j)=>cx.drawImage(frame(t),j%4*400,Math.floor(j/4)*225,400,225));
    fs.writeFileSync(path.join(out,'Velt-shots.jpg'),jpeg(c));
}

async function render(){
    const proc=spawn(process.env.FFMPEG||'ffmpeg',[
        '-hide_banner','-loglevel','warning','-y','-f','rawvideo','-pixel_format','rgba',
        '-video_size',`${W}x${H}`,'-framerate',String(FPS),'-i','pipe:0','-i',path.join(out,'Velt-mix.wav'),
        '-vf','scale=out_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=yuv420p',
        '-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709',
        '-c:v','libx264','-threads','9','-preset','fast','-crf','15','-g','60',
        '-c:a','aac','-b:a','256k','-af','volume=1.2dB','-movflags','+faststart',
        '-metadata','title=Velt | 轻量级 Windows 原生任务管理器',path.join(out,'Velt.mp4')
    ],{stdio:['pipe','inherit','inherit'],windowsHide:true});
    const closed=once(proc,'close');
    for(let j=0;j<72*FPS;j++){
        if(!proc.stdin.write(frame(j/FPS).data()))await once(proc.stdin,'drain');
        if(j%(FPS*5)===0)console.log(`Rendered ${j/FPS}s`);
    }
    proc.stdin.end();const [rc]=await closed;if(rc)throw Error('ffmpeg exit '+rc);
}
footage().then(async plates=>{
    ({ui,icons}=plates);
    const mode=process.argv[2];
    if(mode==='render')await render();
    else if(mode==='frame')for(const at of process.argv.slice(3)){
        fs.writeFileSync(path.join(out,`frame-${at}.jpg`),jpeg(frame(+at)));
    }else preview();
});

