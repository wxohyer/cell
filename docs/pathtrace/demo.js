// 每一课只描述参数与一帧的画法。逻辑坐标固定，t 是可暂停的演示时间。
const demos = {};
let stopDemo = () => {};
function ink(ctx,x,y,text,color='#ecf6f3',size=21,align='left'){
 ctx.save();
 ctx.fillStyle=color;
 ctx.font=size+'px system-ui,"PingFang SC",sans-serif';
 ctx.textAlign=align;
 ctx.fillText(text,x,y);
 ctx.restore();
}
function line(ctx,x1,y1,x2,y2,color='#80dfc2',width=3){
 ctx.save();ctx.strokeStyle=color;ctx.lineWidth=width;
 ctx.beginPath();ctx.moveTo(x1,y1);ctx.lineTo(x2,y2);ctx.stroke();ctx.restore();
}
function dot(ctx,x,y,r,color='#ffbf76'){
 ctx.save();ctx.fillStyle=color;ctx.beginPath();ctx.arc(x,y,r,0,2*Math.PI);ctx.fill();ctx.restore();
}
function box(ctx,x,y,w,h,color='#80dfc2'){
 ctx.save();ctx.fillStyle=color;ctx.fillRect(x,y,w,h);ctx.restore();
}
function mountDemo(id){
 const d=demos[id], root=$('#motion');
 root.innerHTML=`
 <div class="row"><strong class="eyebrow">数学实验　${num(id)} / 33</strong>
 <select aria-label="切换数学实验">${chapters.map(c=>`<option value="${c.id}" ${id===c.id?'selected':''}>${num(c.id)} · ${esc(demos[c.id].title)}</option>`).join('')}</select></div>
 <h2>${esc(d.title)}</h2><p>${esc(d.hint)}</p>
 <div class="scope"><canvas width="1600" height="720" role="img" aria-label="${esc(d.title)}"></canvas></div>
 <div class="reading"></div>
 <div class="knobs">${d.controls.map(([name,min,max,step,v])=>`
 <label>${esc(name)}<output></output><input aria-label="${esc(name)}" type="range" min="${min}" max="${max}" step="${step}" value="${v}"></label>`).join('')}</div>
 <div class="row tools"><button class="primary" id="play"></button><button id="step">前进 0.1 秒</button>
 <select aria-label="播放速度" id="rate"><option value="0.25">¼ 倍速</option><option value="0.5">½ 倍速</option><option selected value="1">正常速度</option><option value="2">2 倍速</option></select>
 <button id="resetDemo">恢复默认</button><button id="larger">放大画面</button></div>
 <div class="fine">教学模拟 · 数值随参数计算，动画速度不代表设备耗时。</div>
 <div class="row">${id>1?`<a href="#s${id-1}-demo">← 上个实验</a>`:''}
 <button data-jump="math">对照公式</button><button data-jump="listing">看源码</button>
 ${id<33?`<a href="#s${id+1}-demo">下个实验 →</a>`:'<a href="#review">复习 →</a>'}</div>`;
 root.querySelector('select').onchange=e=>location.hash='s'+e.target.value+'-demo';
 const canvas=root.querySelector('canvas'), ctx=canvas.getContext('2d');
 const sliders=[...root.querySelectorAll('input')], reading=root.querySelector('.reading');
 const rate=$('#rate'), play=$('#play');
 let t=0,last=0,frame=0,visible=false,disposed=false;
 let playing=!matchMedia('(prefers-reduced-motion: reduce)').matches;
 function paint(){
  const values=sliders.map(s=>s.valueAsNumber);
  ctx.save();ctx.scale(2,2);box(ctx,0,0,800,360,'#10282c');
  const message=d.draw(ctx,values,t);
  ctx.restore();
  if(reading.textContent!==message)reading.textContent=message;
 }
 function controls(){
  sliders.forEach((s,i)=>s.previousElementSibling.value=s.value+(d.controls[i][5]||''));
  paint();
 }
 function tick(now){
  if(last===0 || now-last>=32){
   if(last)t+=Math.min(now-last,100)*Number(rate.value)/1000;
   last=now;paint();
  }
  frame=requestAnimationFrame(tick);
 }
 function sync(){
  cancelAnimationFrame(frame);last=0;
  play.textContent=playing?'暂停':'播放';
  if(!disposed && playing && visible && !document.hidden)frame=requestAnimationFrame(tick);
 }
 sliders.forEach(s=>s.oninput=controls);
 play.onclick=()=>{playing=!playing;sync()};
 $('#step').onclick=()=>{playing=false;sync();t+=0.1;paint()};
 $('#resetDemo').onclick=()=>{
  sliders.forEach(s=>s.value=s.defaultValue);rate.value='1';t=0;controls();sync();
 };
 $('#larger').onclick=e=>{
  const large=canvas.classList.toggle('large');
  e.target.textContent=large?'适应宽度':'放大画面';
 };
 const observer=new IntersectionObserver(([entry])=>{visible=entry.isIntersecting;sync()});
 observer.observe(canvas);
 document.addEventListener('visibilitychange',sync);
 controls();sync();
 return ()=>{disposed=true;cancelAnimationFrame(frame);observer.disconnect();document.removeEventListener('visibilitychange',sync)};
}
