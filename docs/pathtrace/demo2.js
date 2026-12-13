// 第 11–20 阶段。时间只控制演示进度，所有数值都能由当前参数重算。
(() => {
 const green='#80dfc2', gold='#ffbf76', faint='#a9c5c3', grid='#36545a', white='#ecf6f3', red='#ff9986';
 const mid=(c,x,y,s,color=white,size=21)=>ink(c,x,y,s,color,size,'center');
 const clamp=(x,a=0,b=1)=>Math.max(a,Math.min(b,x));
 const smooth=(a,b,x)=>{const u=clamp((x-a)/(b-a));return u*u*(3-2*u)};
 const fixed=(x,n=2)=>x.toFixed(n);
 const signed=x=>(x>0?'+':'')+x;
 const gray=y=>'hsl(0,0%,'+100*y+'%)';
 const MiB=1048576;
 function curve(c,x,y,w,h,fn,color=green){
  c.beginPath();
  for(let i=0;i<=160;i++) c.lineTo(x+w*i/160,y-h*fn(i/160));
  c.lineWidth=3;c.strokeStyle=color;c.stroke()
 }
 function meter(c,x,y,w,value,color){
  box(c,x,y,w,13,grid);box(c,x,y,w*value,13,color)
 }

 demos[11]={
  title:'反差越大，锐化越强吗？',
  hint:'把左邻从 0.40 降到 0.30。橙点是当前权重，白点沿曲线扫过不同跨度。五格都完全不透明。',
  controls:[['左邻亮度',0.26,0.5,0.01,0.4,''],['锐化强度',0,1,0.05,0.4,'']],
  draw(c,[left,k],t){
   const span=0.56-Math.min(left,0.46),avg=(left+0.46+0.50+0.56)/4;
   const weight=s=>k*smooth(0.025,0.10,s)*(1-smooth(0.10,0.22,s));
   const delta=clamp((0.5-avg)*weight(span),Math.max(-0.055,0.06-span),0.055);
   mid(c,168,35,'中心与四邻',faint);
   [[0,0,0.5],[-1,0,left],[1,0,0.46],[0,-1,0.5],[0,1,0.56]].forEach(([i,j,v])=>{
    const x=168+83*i,y=184+83*j;
    if(!i&&!j)box(c,x-43,y-43,86,86,gold);
    box(c,x-39,y-39,78,78,gray(v));mid(c,x,y,fixed(v))
   });
   mid(c,554,35,'锐化权重  '+fixed(weight(span),3),green);
   const X=s=>370+1290*s,Y=s=>275-195*weight(s);
   for(const s of [0,0.1,0.22,0.3]){
    line(c,X(s),73,X(s),275,grid,1);mid(c,X(s),303,fixed(s),faint,18)
   }
   for(const v of [0,0.5,1]){
    line(c,370,275-v*195,757,275-v*195,grid,1);
    ink(c,355,275-v*195,String(v),faint,18,'right')
   }
   curve(c,370,275,387,195,u=>weight(u*0.3));
   const scan=(t%5)*0.06;
   dot(c,X(scan),Y(scan),5,white);
   line(c,X(span),275,X(span),Y(span),gold,2);
   dot(c,X(span),Y(span),8,gold);
   mid(c,554,335,'亮度跨度  '+fixed(span),gold,19)
   return `四邻均值 ${fixed(avg,4)}，中心增量 ${fixed(delta,4)}，锐化后亮度 ${fixed(0.5+delta,4)}。${span>=0.22?'跨度达到 0.22，保留原来的过渡色。':''}`
  }
 };

 demos[12]={
  title:'邻居还能一起平均吗？',
  hint:'保持色差 0.02，把 N 从 16 调到 64。假定覆盖、法线和叠层标记都合格。绿色区域内的邻格可以参与平均。',
  controls:[['样本数 N',1,64,1,16,' SPP'],['叠层编码',1,255,1,128,''],['邻格色差',0,0.1,0.005,0.02,'']],
  draw(c,[n,code,diff],t){
   const D=(code-1)/254,limit=m=>Math.min(0.08,1.25*D/m);
   const X=m=>92+(m-1)*10.4,Y=v=>280-2060*v;
   const ok=m=>diff<=limit(m)+1e-12;
   ink(c,32,32,'最大通道差',faint);
   mid(c,404,32,'允许上限  '+fixed(limit(n),4),green);
   mid(c,640,32,'邻格色差  '+fixed(diff,3),gold);
   for(let i=0;i<=5;i++){
    line(c,92,Y(i/50),X(64),Y(i/50),grid,1);
    ink(c,78,Y(i/50),fixed(i/50),faint,18,'right')
   }
   for(let m=1;m<=64;m++){
    const y=Y(limit(m));
    box(c,X(m)-4,y,8,280-y,'#266357');
    dot(c,X(m),y,2.6,green)
   }
   for(const m of [1,8,16,24,32,40,48,56,64])mid(c,X(m),305,String(m),faint,18);
   line(c,92,Y(diff),X(64),Y(diff),gold,2);
   line(c,X(n),65,X(n),280,white,2);
   dot(c,X(n),Y(diff),9,ok(n)?green:red);
   const probe=1+Math.floor((t%6)*64/6);
   dot(c,X(probe),Y(limit(probe)),6,white);
   mid(c,415,337,'样本数 N  ·  白点逐个检查上限',faint,18)
   return `D = (${code} − 1) / 254 ≈ ${fixed(D,4)}。多命中一次相差 ${fixed(D/n,4)}。N = ${n} 时，色差${ok(n)?'未超过上限，纳入':'超过上限，跳过'}此邻格。`
  }
 };

 demos[13]={
  title:'均值一样，峰值占了多少？',
  hint:'两行平均亮度都为 1。第一行把更多亮度集中到一个样本，第二行始终均分。调整样本数，看看同一个峰值的影响。',
  controls:[['样本数 N',16,64,1,16,''],['单次峰值 P',1,16,0.25,16,'']],
  draw(c,[n,p],t){
   const q=p/n,a=smooth(2.5,5,p),b=smooth(0.07,0.18,q),w=0.1+0.9*a*b;
   const dx=440/n,peak=Math.floor(n*0.32),i=Math.floor(t%5/5*n);
   for(let row=0;row<2;row++){
    const y=155+row*148;
    ink(c,34,y-123,row?'持续高光  ·  每次都是 1':'单次峰值  ·  其余样本均分剩余亮度',faint,20);
    line(c,34,y,474,y,grid,2);
    for(let j=0;j<n;j++){
     const v=row?1:j===peak?p:(n-p)/(n-1);
     box(c,34+j*dx,y-6*v,dx-2,6*v,!row&&j===peak?gold:green)
    }
    line(c,34+(i+0.5)*dx,y-102,34+(i+0.5)*dx,y+7,white,2)
   }
   mid(c,254,335,`逐个比较样本  ${i+1} / ${n}`,faint,18);
   for(const [j,label,value,color] of [[0,'峰均比权重',a,gold],[1,'占比权重',b,gold],[2,'两项乘积',a*b,green]]){
    ink(c,523,43+j*78,label,faint,20);
    ink(c,767,43+j*78,fixed(value),color,21,'right');
    meter(c,523,65+j*78,244,value,color)
   }
   mid(c,645,275,'滤波亮度权重',faint,20);
   mid(c,645,315,`0.10 → ${fixed(w)}`,green,26)
   return `第一行 r = ${fixed(p)}，q = ${fixed(q*100,2)}%，亮度权重调到 ${fixed(w,3)}。第二行 r = 1，亮度权重保持 0.10。这里假设其他滤波条件都满足。`
  }
 };

 demos[14]={
  title:'最后一批传完再换图',
  hint:'左侧逐批写入，右侧模拟视口。缩小每批额度，观察传回的行数和切换时机。图像与播放速度均为示意。',
  controls:[['宽度',640,1920,80,960,' px'],['高度',360,1080,60,600,' px'],['每批额度',1,4,0.5,4,' MiB']],
  draw(c,[w,h,budget],t){
   const rows=Math.floor(budget*MiB/(16*w)),count=Math.ceil(h/rows);
   const phase=t%8,k=Math.min(count,Math.floor(phase/6*(count+1)));
   const done=Math.min(k*rows,h),ready=phase>=6.4;
   const W=Math.min(332,208*w/h),H=W*h/w;
   function frame(x,progress,noisy){
    c.save();c.translate(x-W/2,180-H/2);
    box(c,0,0,W,H,grid);
    c.beginPath();c.rect(0,0,W,H*progress);c.clip();
    box(c,0,0,W,H,'#295560');
    dot(c,W*0.68,H*0.35,0.17*Math.min(W,H),gold);
    for(const back of [true,false]){
     c.beginPath();c.moveTo(0,H);
     for(let i=0;i<=120;i++){
      const u=i/120;
      c.lineTo(W*u,H*(back?0.55+0.12*Math.sin(7*u-1.8):0.76+0.12*Math.cos(5*u)))
     }
     c.lineTo(W,H);c.fillStyle=back?'#76b6a0':'#397567';c.fill()
    }
    if(noisy)for(let i=0;i<850;i++)
     box(c,W*((i*0.75487766)%1),H*((i*0.56984029)%1),2,2,i%2?'#ffffff50':'#06202770');
    c.restore()
   }
   mid(c,208,36,`回传缓冲区  ·  ${done} / ${h} 行`,faint);
   mid(c,592,36,ready?'视口  ·  OIDN 完成帧':'视口  ·  GPU 实时帧',ready?green:gold);
   frame(208,done/h,false);frame(592,1,!ready);
   for(let j=1;j<count;j++){
    const y=180-H/2+H*j*rows/h;
    line(c,208-W/2,y,208+W/2,y,'#10282caa',1.5)
   }
   mid(c,208,322,`已上传 ${k} / ${count} 批`,green);
   mid(c,592,322,ready?'已切换整帧':done===h?'等待整帧确认':'保留原图',ready?green:gold)
   return `每行 ${w} × 16 = ${(w*16).toLocaleString('en-US')} 字节，每批最多 ${rows} 行。${h} 行分 ${count} 批，最后一批 ${h-(count-1)*rows} 行。`
  }
 };

 demos[15]={
  title:'为什么朗伯漫反射要除以 π？',
  hint:'橙色圆环从半球顶端扫向边缘。右边俯视它的投影，环带铺满单位圆时面积正好是 π。改变观察角，检查出射辐亮度。',
  controls:[['反照率 ρ',0,1,0.05,0.6,''],['入射辐照度 E',0,5,0.1,2,''],['观察角',-80,80,1,35,'°']],
  draw(c,[rho,E,angle],t){
   const R=126,a=Math.PI/2*(t%7)/7,r=R*Math.sin(a),h=R*Math.cos(a),v=angle*Math.PI/180;
   mid(c,203,36,'单位半球  ·  侧视',faint);
   mid(c,594,36,'投影圆盘  ·  俯视',faint);
   c.beginPath();c.arc(203,238,R,Math.PI,2*Math.PI);
   c.strokeStyle=grid;c.lineWidth=3;c.stroke();
   line(c,203,238,203,78,grid,2);
   line(c,57,238,349,238,grid);
   line(c,203,238,203+153*Math.sin(v),238-153*Math.cos(v),green,3);
   dot(c,203+153*Math.sin(v),238-153*Math.cos(v),7,green);
   for(const s of [-1,1])line(c,203+s*r,238-h,203+s*r,238,'#ffbf7680',2);
   line(c,203-r,238-h,203+r,238-h,gold);
   line(c,203-r,238,203+r,238,gold,5);
   mid(c,203,285,`观察角 ${angle}°`,green);
   mid(c,203,328,`出射辐亮度  ${fixed(rho*E/Math.PI,3)}`,green,23);
   dot(c,594,179,R,grid);dot(c,594,179,r,'#437564');
   c.beginPath();c.arc(594,179,r,0,2*Math.PI);c.strokeStyle=gold;c.stroke();
   line(c,594,179,594+r,179,gold);dot(c,594,179,4,gold);
   mid(c,594,340,`投影面积  ${fixed((r/R)**2)} π`,gold)
   return `f = ${fixed(rho)} / π ≈ ${fixed(rho/Math.PI,3)}。无论从哪个角度看，出射辐亮度 fE 都是 ${fixed(rho*E/Math.PI,3)}。`
  }
 };

 demos[16]={
  title:'哪一次反射决定粗糙度下限？',
  hint:'白点沿本次下限曲线移动，橙点标出选定密度下生效的粗糙度。把 p 调到 0.6，再把过滤强度设为零，观察沿途下限。',
  controls:[['过滤强度 f',0,1,0.05,0.5,''],['方向密度 p',0,1.25,0.025,0.375,''],['沿途已有下限',0,0.5,0.01,0.1,'']],
  draw(c,[f,p,prev],t){
   const floor=x=>x>=f?0:0.5*Math.sqrt(1-x/f);
   const result=x=>Math.max(0.08,prev,floor(x)),X=x=>62+348*x,Y=y=>279-414*y;
   ink(c,58,35,'镜面散射后的粗糙度',faint);
   for(let j=0;j<=5;j++){
    const v=j/10;
    line(c,62,Y(v),497,Y(v),grid,1);ink(c,51,Y(v)+6,fixed(v,1),faint,18,'right');
    mid(c,X(j/4),307,String(j/4),faint,18)
   }
   mid(c,279,340,'方向密度 p',faint,19);
   curve(c,62,279,435,207,u=>2*result(u*1.25),gold);
   curve(c,62,279,435,207,u=>2*floor(u*1.25),green);
   const probe=t%5/4;
   dot(c,X(probe),Y(floor(probe)),5,white);
   line(c,X(p),279,X(p),Y(result(p)),gold,2);
   dot(c,X(p),Y(result(p)),8,gold);
   for(const [j,name,val,color] of [[0,'材质原值',0.08,faint],[1,'沿途下限',prev,faint],[2,'本次下限',floor(p),green],[3,'最终取值',result(p),gold]]){
    ink(c,536,60+73*j,name,color,20);
    ink(c,770,60+73*j,fixed(val,3),color,21,'right');
    meter(c,536,77+73*j,234,2*val,color)
   }
   return `${p>=f?'p ≥ f，本次不提高下限。':'p < f，本次下限为 0.5 × √(1 − p/f)。'}最终取 max(0.08, ${fixed(prev)}, ${fixed(floor(p),3)}) = ${fixed(result(p),3)}。`
  }
 };

 demos[17]={
  title:'把负差翻向正侧，误差还剩多少？',
  hint:'比较两格灰度像素，R、G、B 相等时亮度就是该灰度值。橙条是有符号差，绿条演示取绝对值。将两格设为一正一负、大小相同。',
  controls:[['第一格亮度差',-16,16,1,8,' 级'],['第二格亮度差',-16,16,1,-4,' 级']],
  draw(c,[a,b],t){
   const avg=(a+b)/2,mae=(Math.abs(a)+Math.abs(b))/2;
   const u=smooth(0.9,2.8,t%5);
   const x=408,scale=17;
   mid(c,400,36,'左侧更暗    ←    相对灰度 128 的变化    →    右侧更亮',faint,20);
   for(let j=-16;j<=16;j+=8){
    line(c,x+j*scale,80,x+j*scale,282,j===0?faint:grid,j===0?2:1);
    mid(c,x+j*scale,71,signed(j),faint,18)
   }
   for(const [j,d] of [a,b].entries()){
    const y=125+j*111;
    mid(c,68,y+7,`第${j+1}格`,white,20);
    box(c,x,y-28,d*scale,21,gold);
    box(c,x,y+5,(d+u*(Math.abs(d)-d))*scale*smooth(0,0.8,t%5),21,green);
    mid(c,737,y-10,signed(d),gold);mid(c,737,y+24,`|${d}|`,green)
   }
   mid(c,207,329,`有符号均值  ${fixed(avg,1)} 级`,gold);
   mid(c,592,329,`平均绝对误差  ${fixed(mae,1)} 级`,green);
   return `MAE = (${Math.abs(a)} + ${Math.abs(b)}) / 2 = ${fixed(mae,1)} 级。${mae>Math.abs(avg)?'直接平均时，方向相反的差值抵消了一部分。':'这两格的差值没有互相抵消。'}`
  }
 };

 demos[18]={
  title:'细线、阶跃、孤点，哪一个会被增强？',
  hint:'三个中心的亮度都是 0.50，橙点沿横轴和纵轴轮流检查两侧。正反差表示亮线，负反差表示暗线。观察哪组能越过原来的极值。',
  controls:[['中心与背景的反差',-0.45,0.45,0.01,0.08,''],['锐化强度',0,1,0.05,0.4,'']],
  draw(c,[d,k],t){
   const axis=Math.floor(t%4/2),radius=38+8*Math.sin(Math.PI*(t%2));
   let delta;
   for(const [j,name] of ['竖线','阶跃','孤点'].entries()){
    const x=144+256*j;
    const value=(a,b)=>(j===0?a===0:j===1?a>=0:a===0&&b===0)?0.5:0.5-d;
    const neighbors=[value(-1,0),value(1,0),value(0,-1),value(0,1)];
    const residual=0.5-neighbors.reduce((s,v)=>s+v,0)/4;
    const slopes=neighbors.map(v=>(0.5-v)*Math.sign(residual));
    const h=Math.max(0,Math.min(slopes[0],slopes[1])),v=Math.max(0,Math.min(slopes[2],slopes[3]));
    const ridge=Math.max(h,v),support=smooth(0.012,0.045,Math.abs(h-v))*(1-smooth(0.3,0.6,ridge));
    // 三个中心都在五点极值上，第 11 阶段的基础增量均被截到零。
    const boost=Math.min(5*Math.abs(residual),3.5*ridge);
    const gain=Math.sign(residual)*Math.min(0.1,k*support*boost);
    if(j===0)delta=gain;
    mid(c,x,35,name);
    for(let a=-2;a<=2;a++)for(let b=-2;b<=2;b++)
     box(c,x+38*a-18,149+38*b-18,36,36,gray(a||b?value(a,b):0.5+gain));
    for(const s of [-1,1])dot(c,x+(axis?0:s*radius),149+(axis?s*radius:0),6,gold);
    mid(c,x,271,`横 ${fixed(h)}   纵 ${fixed(v)}`,faint,19);
    mid(c,x,302,`方向支持度 ${fixed(support)}`,green,19);
    mid(c,x,336,`中心 → ${fixed(0.5+gain,3)}`,gain?gold:white)
   }
   return `竖线残差 ${fixed(d/2,3)}，增量 ${fixed(delta,3)}，最终亮度 ${fixed(0.5+delta,3)}。阶跃缺少另一侧的落差，孤点的横纵落差相等，二者都没有方向加成。`
  }
 };

 demos[19]={
  title:'少追几条路径，平均亮度为什么能保住？',
  hint:'每个点代表一次抽签。绿点继续追踪，灰点提前终止。右侧白线是已抽样本的均值，橙线是理论期望。把最大通道权重调到 1，看看波动如何变化。',
  controls:[['最大通道权重',0,1,0.01,0.09,''],['后续贡献 X',0.5,4,0.5,2,''],['随机种子',1,100,1,23,'']],
  draw(c,[peak,X,seed],t){
   const p=Math.sqrt(clamp(peak,0.16,1)),win=X/p,variance=X*X*(1/p-1);
   const n=Math.min(100,1+Math.floor(t%9*14)),Y=x=>284-207*x/win;
   let kept=0,state=seed;
   mid(c,180,37,`存活率 ${fixed(p*100,1)}%`,green);
   mid(c,560,37,'后续贡献的累计均值',faint);
   for(const y of [0,win/2,win]){
    line(c,404,Y(y),750,Y(y),grid,1);
    ink(c,392,Y(y)+6,fixed(y),faint,18,'right')
   }
   line(c,404,Y(X),750,Y(X),gold,3);
   let previous=0;
   for(let i=0;i<n;i++){
    // 固定随机数序列，暂停时调参仍能逐点比较。
    state=(Math.imul(1664525,state)+1013904223)>>>0;
    const live=state/4294967296<=p;
    if(live)kept++;
    const x=65+i%10*24,y=73+Math.floor(i/10)*24;
    dot(c,x,y,8,live?green:grid);
    if(i===n-1)dot(c,x,y,3,white);
    const mean=win*kept/(i+1);
    if(i)line(c,404+(i-1)*346/99,Y(previous),404+i*346/99,Y(mean),white,2.5);
    previous=mean
   }
   dot(c,404+(n-1)*346/99,Y(win*kept/n),5,white);
   mid(c,175,335,`存活 ${kept} / ${n} 条`,green);
   mid(c,566,335,`均值 ${fixed(win*kept/n)}   ·   期望 ${fixed(X)}`,white)
   return `存活时贡献 X/p ≈ ${fixed(win,3)}，终止时为 0。理论期望为 ${fixed(X)}，一次抽签增加的方差为 X²(1/p − 1) ≈ ${fixed(variance,3)}。`
  }
 };

 demos[20]={
  title:'反弹减半，场景内存也会减半吗？',
  hint:'起点是 6 次反弹、64 SPP。改动上限时观察下方的样本数，再把上限调回 6 模拟重复设置。上方按旧版两份场景的合计申请量计算。',
  controls:[['切换后的反弹上限',1,32,1,3,' 次'],['假设内存预算',320,640,8,512,' MiB']],
  draw(c,[b,budget],t){
   const total=555595234/MiB,excess=total-budget,s=t%7;
   const changed=b!==6,after=s>=1.5,n=after&&changed?Math.min(64,Math.floor((s-1.5)*16)):64;
   const x=v=>40+720*v/640;
   ink(c,40,38,`旧版重复申请时合计  ${fixed(total)} MiB`,white);
   ink(c,760,38,`${excess>0?'超出':'剩余'} ${fixed(Math.abs(excess))} MiB`,excess>0?red:green,21,'right');
   box(c,40,64,720,35,grid);
   box(c,40,64,x(Math.min(budget,total))-40,35,green);
   if(excess>0)box(c,x(budget),64,x(total)-x(budget),35,red);
   line(c,x(budget),54,x(budget),111,gold,3);
   ink(c,40,133,'0 MiB',faint,18);
   ink(c,x(budget),133,`预算 ${budget} MiB`,gold,20,'right');
   line(c,40,157,760,157,grid,1);
   ink(c,40,196,`复用场景  ·  反弹上限 6 → ${b}`,green);
   ink(c,760,196,!after?'切换前':!changed?'参数相同，保留样本':n<64?'重新采样':'新一轮完成',gold,20,'right');
   for(let i=0;i<32;i++)box(c,40+i*22.5,218,19,17,i<(after?b:6)?green:grid);
   ink(c,40,279,'当前轮次的累积进度',faint,20);
   ink(c,760,279,`${n} / 64 SPP`,white,21,'right');
   meter(c,40,301,720,n/64,gold)
   return `555,595,234 ÷ 1,048,576 ≈ ${fixed(total)} MiB。${changed?'反弹上限改变时，只重置样本，复用模型和贴图。':'重复设置 6 次反弹，已有样本仍然有效。'}`
  }
 };
})();
