const $=s=>document.querySelector(s);
const esc=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
const num=i=>i===33?'补记':String(i).padStart(2,'0');
const page=$('#page'), toc=$('#toc');
let read=[];
try{read=JSON.parse(localStorage.cellRead||'[]')}catch{}
function save(){try{localStorage.cellRead=JSON.stringify(read)}catch{}}
function index(){
 const q=$('#search').value.toLowerCase().trim();
 $('#count').textContent='已读 '+read.length+' / 33';
 $('progress').value=read.length;
 toc.innerHTML=[[1,6,'从像素到材质'],[7,14,'噪点、轮廓与细节'],[15,20,'光照与性能'],[21,26,'让每条路径更有效'],[27,33,'多场景验证与 Metal']].map(([lo,hi,title])=>{
 const rows=chapters.filter(c=>c.id>=lo&&c.id<=hi&&(num(c.id)+JSON.stringify(c)+JSON.stringify(lessons[c.id])+demos[c.id]?.title).toLowerCase().includes(q));
 return rows.length?'<h3>'+title+'</h3>'+rows.map(c=>`<a href="#s${c.id}" class="${location.hash.replace(/-demo$/,'')==='#s'+c.id?'on':''}"><small>${num(c.id)}</small>${esc(c.title)}${read.includes(c.id)?'<b>✓</b>':''}</a>`).join(''):''
 }).join('')||'没有匹配章节，试试其他关键词。'
}
$('#search').oninput=index;
$('#menu').onclick=()=>document.body.classList.toggle('open');
document.addEventListener('click',e=>{
 if(e.target.closest('a')||e.target.closest('main'))document.body.classList.remove('open');
 const t=e.target.closest('[data-term]')?.dataset.term;
 if(t){$('#detail').innerHTML=definition(t);$('dialog').showModal()}
 if(e.target.closest('dialog a'))$('dialog').close();
});
$('#close').onclick=()=>$('dialog').close();
function definition(t){
 return `<h3>${esc(t)}</h3><p>${esc(gloss[t])}</p>${chapters.filter(c=>c.terms.includes(t)).map(c=>`<a href="#s${c.id}">${num(c.id)} · ${esc(c.title)}</a>`).join('　')}`
}
const tags=list=>'<div class="tags">'+list.map(t=>`<button data-term="${esc(t)}">${esc(t)}</button>`).join('')+'</div>';
// 直接跳到动画时，提前保留上方原图的高度，避免解码后改变滚动位置。
function reserveImage(file){
 const ratio={'15-before.png':'5/1','16-before.png':'1/1','27-detail.png':'1264/985',
  '28-detail.png':'1250/530','29-detail.png':'1264/985','31-viewer.png':'1250/1059'};
 return 'style="aspect-ratio:auto '+(ratio[file]||'8/5')+'"';
}
function single([file,label]){
 return `<figure class="solo"><a href="images/${file}" target="_blank"><img ${reserveImage(file)} loading="lazy" src="images/${file}" alt="${esc(label)}"></a><figcaption>${esc(label)} · 点击看原图</figcaption></figure>`
}
function pair(pics,split=true){
 if(!split||pics.length<2)return pics.map(single).join('');
 const [[a,l],[b,r]]=pics;
 return `<figure><div class="pair"><img ${reserveImage(a)} src="images/${a}" alt="${esc(l)}"><img src="images/${b}" alt="${esc(r)}"><span>${esc(l)}</span><span>${esc(r)}</span><i></i><input type="range" min="0" max="100" value="50" aria-label="左右拖动比较两张图"></div>
 <figcaption class="row">拖动分界线 · <button data-zoom>放大 2×</button><a href="images/${a}" target="_blank">左图原件</a><a href="images/${b}" target="_blank">右图原件</a></figcaption></figure>`+pics.slice(2).map(single).join('')
}
page.addEventListener('input',e=>{
 if(e.target.closest('.pair'))e.target.parentNode.style.setProperty('--x',e.target.value+'%')
});
page.addEventListener('click',e=>{
 if(e.target.hasAttribute('data-zoom')){
 const box=e.target.closest('figure').querySelector('.pair');
 e.target.textContent=box.classList.toggle('zoom')?'恢复全图':'放大 2×';
 }
});
page.addEventListener('pointermove',e=>{
 const box=e.target.closest('.pair.zoom');if(!box||e.buttons)return;
 const rect=box.getBoundingClientRect();
 box.style.setProperty('--focus',100*(e.clientX-rect.left)/rect.width+'%');
 box.style.setProperty('--fy',100*(e.clientY-rect.top)/rect.height+'%')
});
function chapter(c){
 return `<div class="eyebrow">CELL / ${num(c.id)}　 ·　${c.id===33?'第 32 阶段后续修复':'阶段手记'}</div><h1>${esc(c.title)}</h1>
 <p class="intro">${esc(c.goal)}</p>${tags(c.terms)}<div class="row jumps"><button class="primary" data-jump="motion">动手做实验 ↓</button><button data-jump="math">看数学推导 ↓</button><button data-jump="listing">读核心源码 ↓</button></div>
 ${pair(c.pics,c.split)}<div class="note gold"><strong>试着观察</strong><p>${esc(c.look)}</p></div>
 <h2>这一关怎么过</h2>${c.how.map(p=>'<p>'+esc(p)+'</p>').join('')}
 <div class="note"><strong>验证结果</strong><p>${esc(c.result)}</p></div>
 ${walkthrough(c)}
 <p class="fine">源码追溯　<code>git show ${esc(c.commit)}</code>　 ·　<a href="#lab">打开九组对照实验</a></p>
 <div class="turn"><a href="${c.id===1?'#home':'#s'+(c.id-1)}">← 上一节</a><button id="done">${read.includes(c.id)?'✓ 已读 · 撤销标记':'标为已读'}</button><a class="btn primary" href="${c.id===33?'#review':'#s'+(c.id+1)}">${c.id===33?'复习':'下一节'} →</a></div>`
}
const rover=['16spp_Off','64spp_Off','64spp_oidn_no_sharpen','64spp_oidn_final'].map((f,i)=>['rover-'+f+'.png',['16 SPP · 原始','64 SPP · 原始','64 SPP · 降噪','64 SPP · 降噪与锐化'][i]]);
function home(){
 return `<div class="eyebrow">CELL　 /　RENDERING NOTES　　 VOL. 01</div>
 <h1>一束光的旅程</h1><p class="intro">从毅力号的轮胎纹路开始，读懂 Cell 的 32 个光追优化阶段。</p>
 <div class="row" id="modes">${['完整流程','只增采样','只做降噪','只加锐化'].map((t,i)=>`<button class="${i?'':'active'}">${t}</button>`).join('')}</div>
 <div id="hero">${pair([rover[0],rover[3]])}</div>
 <p id="hint"></p><div class="row"><a class="btn primary" href="#s1">从第 1 阶段开始 →</a><a class="btn" href="#s1-demo">连续体验 33 个动画</a><a class="btn" href="#lab">探索 9 组实验</a><a class="btn" href="#review">复习已读内容</a></div>
 <p class="fine">每章配有历史源码和逐行讲解。可以搜索函数名，或在「源码精读」中暂时隐藏中文注释，试着自己读一遍。</p>
 <h2>一个像素，为什么要算很多次？</h2>
 <p>想象你用相机拍一辆车。车轮下的一小块阴影，既有来自天空的光，也有地面反射的光。要算出它的颜色，程序从相机穿过像素，反向追踪光可能经过的路径。下面点选三个步骤，看一条路径如何贡献亮度。</p>
 <svg class="graph" viewBox="0 0 680 275" role="img" aria-label="示意路径从左侧相机出发，击中球体，再经地面连接到光源">
 <defs><radialGradient id="ball" cx=".3" cy=".25" r=".76"><stop stop-color="#efc599"/><stop offset="1" stop-color="#a3502e"/></radialGradient></defs>
 <path d="M30 230H650" stroke="#86a49f" stroke-width="3"/><circle cx="460" cy="149" r="81" fill="url(#ball)"/>
 <g fill="#f5f6df" font-size="18"><rect x="48" y="99" width="55" height="39" rx="5"/><path d="M103 114 125 103V135L103 124Z"/><text x="56" y="165">相机</text><text x="564" y="213">地面</text><rect x="175" y="32" width="125" height="11" fill="#ffc077"/><text x="312" y="46">面光源</text><path stroke="#74d9c2" stroke-width="5" d="M183 76V164"/><text x="164" y="191">像素</text></g>
 <g fill="none" stroke="#ffce82" stroke-width="3" stroke-dasharray="8 4"><path d="M126 119 380 151"/><path d="M380 151 275 230"/><path d="M275 230 225 43"/></g>
 <g fill="#fff"><circle cx="380" cy="151" r="5"/><circle cx="275" cy="230" r="5"/></g></svg>
 <div class="row" id="steps"><button>① 相机射线</button><button>② 表面反弹</button><button>③ 连接光源</button></div><p id="ray"></p>
 <h2>试算一帧的工作量</h2>
 <div class="row"><label>渲染比例 <select id="scale"><option>25</option><option>50</option><option selected>100</option></select> %</label><label>每像素样本 <select id="spp"><option>16</option><option selected>64</option><option>256</option><option>1024</option></select></label></div>
 <div class="metrics" id="estimate"></div>
 <p>以 1920 × 1080 为例，宽高各减半，像素就剩四分之一。每个像素取四倍独立、同分布且方差有限的样本，平均值的标准差约减半。这里按均匀采样估算，实际路径有长有短，低差异序列、背景跳采和降噪都会改变观感与耗时。</p>
 ${tags(['SPP','方差','反弹次数','分辨率'])}
 <h2>三遍读法</h2>
 <p>第一遍只看对比图，尝试指出一处变化。第二遍先猜原因，再读原理并点开术语。第三遍去实验页，一次只换一个条件，用自己的话解释结果。每节末尾可标记已读，记录保存在当前浏览器。</p>
 <p class="fine">总览用图来自第 18 阶段 v5 同一组毅力号试验。历史照片和测量随书保存在本地。窗口实测、独立基准与教学估算分开标注。离线使用请保留整个目录及 Git LFS 图片。</p>
 <a href="../../render/docs/pathtrace-rover-comparison.md">毅力号实验记录</a>　<a href="../../render/docs/pathtrace-material-hdr-comparison.md">材质与 HDR 实验记录</a>`
}
function choose(id,fn){
 const buttons=[...document.querySelectorAll(id+' button')];
 buttons.forEach((b,i)=>b.onclick=()=>{buttons.forEach(x=>x.classList.toggle('active',x===b));fn(i)});
 buttons[0].click()
}
function initHome(){
 choose('#modes',i=>{
 const [a,b]=[[0,3],[0,1],[1,2],[2,3]][i];
 $('#hero').innerHTML=pair([rover[a],rover[b]]);
 $('#hint').textContent=['先看前轮胎纹和车底的阴影。两侧同时改变了采样数与后处理，想知道哪一步起作用，可以分别点上面三个单项。','只增加路径数量。留意阴影里的颗粒，再看轮胎边缘是否也发生变化。','同一份 64 SPP 输入，观察大片阴影是否变平滑，细线有没有一起消失。','沿着白色车身边缘慢慢拖。锐化能提高局部反差，也可能在边界外多出亮线。'][i]
 });
 choose('#steps',i=>{
 document.querySelectorAll('.graph g:nth-of-type(2) path').forEach((p,j)=>p.style.opacity=j<=i?1:.08);
 $('#ray').textContent=['相机从像素内选一个位置发射射线。选点稍有不同，可能打到金属，也可能从缝里穿过去。这就是轮廓采样很重要的原因。','射线打到球后，根据表面材质选择下一个方向，这次碰到了地面。不同材质会改变各个方向被选中的机会，以及沿途保留下来的颜色。','在地面上选取光源上的一点并检查遮挡。如果能看见光源，就把这条路径的贡献按材质和抽样概率加回像素。重复许多次再求平均，这就是蒙特卡洛估计的一种用法。示意图省略了其他直接光和间接光路径。'][i]
 });
 function update(){
 const w=19.2*$('#scale').value,h=10.8*$('#scale').value,s=+$('#spp').value;
 $('#estimate').innerHTML=metric('计算分辨率',w+' × '+h)+metric('相机路径数',(w*h*s).toLocaleString())+metric('相对 16 SPP 的标准差',Math.round(400/Math.sqrt(s))+'%')
 }
 $('#scale').onchange=$('#spp').onchange=update;update()
}
function metric(name,value){return `<div><small>${name}</small><strong>${value}</strong></div>`}
function lab(){
 return `<div class="eyebrow">LAB / 27　　实测档案</div><h1>换个光源，再看一次</h1>
 <p class="intro">3 个模型 × 3 种 HDR 环境。固定一组输入，比较 Cell 和 three-gpu-pathtracer 在不同处理步骤的输出。</p>
 <div class="row">
 <label>模型 <select id="model"><option value="rock">岩石</option><option value="wood">树干</option><option value="engine">发动机</option></select></label>
 <label>环境 <select id="sky"><option value="lebombo">室内</option><option value="forest_slope">林地</option><option value="venice_sunset">日落</option></select></label>
 <label>SPP <select id="samples"><option>16</option><option selected>64</option></select></label>
 <label>步骤 <select id="pass"><option value="raw">原始</option><option value="oidn" selected>仅降噪</option><option value="fsr">最终显示</option></select></label></div>
 <div id="experiment"></div>
 <details><summary>怎样读这些数字？</summary><p>MAE 是两张图对应像素各颜色通道相减，取绝对值再平均。这里使用 8 位 sRGB 图，只算向内收缩两像素的模型区域。差值小表示双方更像，不能证明谁更符合真实世界。</p>
 <p>每组四轮，首轮预热，后三轮分别取中位数。条形图固定展示采样加 OIDN 总耗时，与上方选择的图片步骤无关。两端都不包含载入、编译、最终锐化和写图。两端同步和调度开销不同，这些数字不能换算成编辑器帧率。</p>
 <p>Cell 使用当时的 CPU OIDN，不能用这里的时间推断第 32 阶段 Metal 的收益。两端最终锐化参数也没有共同标尺。</p></details>
 <p class="fine">实验快照为 Cell b2f53bcbf 与 Three 示例 0.0.31，960 × 600，最多 6 次反弹。<a href="../../render/docs/pathtrace-material-hdr-comparison.md">实验条件及数据表</a></p>
 <div class="turn"><a href="#s27">回到第 27 阶段</a><a href="#s28">继续查法线方向 →</a></div>`
}
function initLab(){
 function update(){
 const m=$('#model').value,tag=m+'-'+$('#sky').value,s=+$('#samples').value,k=$('#pass').value;
 const r=runs.find(x=>x.tag===tag&&x.spp===s),f=tag+'-'+s+'-'+k+'-';
 const bar=(name,v,style)=>`<div>${name}　${Math.round(v)} ms</div><div class="bar ${style}" style="width:${100*v/Math.max(r.cTotal,r.tTotal)}%"></div>`;
 $('#experiment').innerHTML=pair([[f+'cell.png','Cell'],[f+'three.png','Three']])+`<div class="note gold">${({rock:'盯住岩石的凹坑，切回原始图。若明暗方向在降噪前就不同，应先查法线和切线。',wood:'比较仅降噪和最终显示。观察树皮沟槽，判断差异从哪一步开始放大。',engine:'观察弹簧与活塞边缘的高光。切换光照，分辨反射内容变化与整体曝光差异。'})[m]}</div>
 <div class="metrics">${metric('当前图像 MAE / 255',r[k].toFixed(3))}${metric('模型内部像素',r.n.toLocaleString())}${metric('Cell 合计耗时降幅',((1-r.cTotal/r.tTotal)*100).toFixed(1)+'%')}</div>
 <h3>采样 + OIDN　·　整张图</h3>${bar('Cell',r.cTotal,'')}${bar('Three',r.tTotal,'alt')}`
 }
 page.querySelectorAll('select').forEach(x=>x.onchange=update);update()
}
function lex(){
 return '<div class="eyebrow">FIELD GUIDE</div><h1>术语表</h1><p>点开词条，可以回到用过它的章节。</p><input id="word" type="search" placeholder="查找缩写、中文名或解释" aria-label="查找术语"><div id="lex"></div>'
}
function words(){
 const q=$('#word').value.toLowerCase().trim();
 $('#lex').innerHTML=Object.keys(gloss).filter(t=>(t+gloss[t]).toLowerCase().includes(q)).map(t=>'<details><summary>'+esc(t)+'</summary>'+definition(t).replace(/<h3>.*?<\/h3>/,'')+'</details>').join('')||'未找到相关词条。'
}
function review(){
 const tests=[
 ['渲染比例从 100% 调到 50%，每像素样本不变。相机路径数量还剩多少？','宽高分别减半，面积剩四分之一。若只想让拖动时更流畅，可在静止后恢复全分辨率。',25],
 ['为什么 64 SPP 仍可能有噪点？','路径对亮度的贡献有差异。少数极亮的反射会让平均值不稳定。增加样本、改进抽样和降噪解决的是不同环节。',13],
 ['轮胎看起来更锐，能证明光线追踪更准确吗？','不能。固定同一份累积结果，切换锐化，纹路反差就可能不同。应先比较未经后处理的结果。',18],
 ['同一块岩石在两端的凹凸感相反，先查什么？','先查原始图和法线贴图的 Y 轴约定，再查镜像 UV 的切线方向。只加样本不能纠正坐标系。',28],
 ['为什么要单独测首帧和重复运行？','首帧可能包含建设备、编译和首次执行。预热可以提前支付这些成本，但不能据热跑数字承诺首次使用也一样快。',31],
 ['为什么降低目标采样数也可能触发内存告警？','峰值取决于同时存活的资源。旧场景还被画面引用，再准备一份新场景就可能超过预算。仅改目标时可以复用原场景。',33]];
 return `<div class="eyebrow">REVIEW　 /　${read.length} 已读</div><h1>合上书，试着解释</h1>
 <p>先说出你的判断，再点开问题核对。下次阅读可以从尚未标记的第一节继续。</p>
 <a class="btn primary" href="#s${chapters.find(c=>!read.includes(c.id))?.id||1}">继续阅读 →</a><section>${tests.map(([q,a,id])=>`<details><summary>${q}</summary><p>${a}</p><a href="#s${id}">复习 · ${chapters[id-1].title}</a></details>`).join('')}</section>
 <h2>已读章节</h2>${chapters.filter(c=>read.includes(c.id)).map(c=>`<a href="#s${c.id}">${num(c.id)}　${c.title}</a><br>`).join('')||'每节末尾可以标记已读。'}`
}
function render(){
 stopDemo();
 const direct=location.hash.endsWith('-demo');
 const key=location.hash.slice(1).replace(/-demo$/,'')||'home',c=chapters.find(c=>'s'+c.id===key);
 document.body.classList.remove('open');$('dialog').close();
 const views={terms:lex,review,lab};
 page.innerHTML='<article>'+(c?chapter(c):(Object.hasOwn(views,key)?views[key]():home()))+'</article>';
 if(c)$('#done').onclick=e=>{
 read=read.includes(c.id)?read.filter(x=>x!==c.id):[...read,c.id];save();index();
 e.target.textContent=read.includes(c.id)?'✓ 已读 · 撤销标记':'标为已读'
 };
 else if(key==='terms'){$('#word').oninput=words;words()}
 else if(key==='lab')initLab();
 else if(key!=='review')initHome();
 document.title=$('h1').textContent+' · Cell 光追优化手记';
 document.querySelectorAll('nav a').forEach(a=>a.classList.toggle('on',a.hash==='#'+key));
 index();$('#toc .on')?.scrollIntoView({block:'nearest'});window.scrollTo(0,0);
 if(c){
  stopDemo=mountDemo(c.id);
  if(direct)$('#motion').scrollIntoView()
 }
}
window.onhashchange=render;render();

function walkthrough(c){
 const lesson=lessons[c.id];
 const prose=t=>t.split(/\n+/).map(p=>'<p>'+esc(p)+'</p>').join('');
 return `<section id="math"><h2>从${c.pics.length?'画面':'数据'}读懂改动</h2>
 ${prose(lesson.why)}
 <div class="note calculation"><strong>数学原理 · 跟着算一遍</strong>${prose(lesson.math)}</div></section>
 <section id="motion"></section>
 <section id="listing"><h2>源码精读</h2>
 <details class="primer"><summary>第一次读代码？先认识这些写法和符号</summary>
 <p>先找输入，再找改变结果的那一行，最后看结果交给了谁。Rust 常用来准备场景和安排工作，WGSL 是 GPU 执行的着色器语言。两者的 <code>fn</code> 都表示定义函数，<code>let</code> 给一个值取名，<code>return</code> 提前交回结果。</p>
 <p><code>=</code> 把右边的值交给左边，<code>==</code> 判断是否相等。<code>&amp;&amp;</code> 要求两个条件同时成立，<code>||</code> 只需一个成立。Rust 的 <code>Some(x)</code> 表示有一个值 x，<code>None</code> 表示没有值，具体含义取决于函数约定。</p>
 <p>RGB 可以写成三个数构成的向量。<code>vec3&lt;f32&gt;</code> 表示三个 32 位浮点数。<code>dot(a, b)</code> 把对应分量相乘再相加。当两个方向长度都为 1，结果就是夹角的余弦，同向得 1，垂直得 0，反向得 −1。</p>
 <p>Σ 表示把一组数加起来，|x| 表示绝对值，√ 表示平方根。<code>clamp(x, 0, 1)</code> 把结果限制在 0 到 1 之间。<code>mix(a, b, t)</code> 计算 (1 − t) × a + t × b。例如从 2 向 10 走四分之一，得到 4。</p>
 <p>对照原文件时，在仓库根目录运行 <code>git show 提交号:文件路径</code>，将两项换成下方代码块顶部的信息，再按左侧行号定位。摘录省略了周围代码，不能单独编译。</p>
 </details>
 <div class="row"><button id="annotations" aria-pressed="true">隐藏中文注释</button>
 <button class="primary" data-jump="motion">再做实验 ↑</button><button data-jump="math">回看推导 ↑</button><button data-jump="page">回到章首 ↑</button></div>
 <p class="fine">左侧数字对应当时的文件行号。暖色文字是为本书添加的讲解，隐藏后只保留原文。</p>
 ${lesson.blocks.map(({rev,path,line,code,notes},i)=>{
 const lines=code.split('\n');
 const margin=Math.min(...lines.filter(l=>l.trim()).map(l=>l.search(/\S/)));
 return `<div class="listing"><div class="location"><b>${String(i+1).padStart(2,'0')}　${esc(rev)}</b>　${esc(path)} · L${line}–${line+lines.length-1}</div>
 <div class="lines">${lines.map((s,j)=>{
 const comments=notes.filter(n=>n[0]===j+1).map(n=>'<div class="explain">'+esc(n[1])+'</div>').join('');
 return comments+'<div class="src"><span aria-hidden="true">'+(line+j)+'</span><code>'+esc(s.slice(margin))+'</code></div>'
 }).join('')}</div></div>`
 }).join('')}
 <button data-jump="page">回到章首核对${c.pics.length?'原图':'结果'} ↑</button></section>`
}
page.addEventListener('click',e=>{
 const dest=e.target.dataset.jump;
 if(dest)document.getElementById(dest).scrollIntoView();
 if(e.target.id==='annotations'){
 const hidden=$('#listing').classList.toggle('plain');
 e.target.setAttribute('aria-pressed',String(!hidden));
 e.target.textContent=hidden?'显示中文注释':'隐藏中文注释'
 }
});
