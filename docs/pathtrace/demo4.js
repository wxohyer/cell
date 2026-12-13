(() => {
 const mint='#80dfc2', amber='#ffbf76', muted='#b2c9cc', red='#ff998b';
 const sec=ms=>(ms/1000).toFixed(2)+' 秒';
 demos[31]={
  title:'预热要跑多少帧才能回本？',
  hint:'把额外启动开销调到 3 秒，比较第 4 帧和第 5 帧。看两条累计耗时线在哪里相交。每帧耗时取热跑中位数，启动开销是假设值。',
  controls:[['额外启动开销',0,8,0.1,3,' 秒'],['连续处理',1,20,1,5,' 帧']],
  draw(ctx,[cold,n],t){
   const startup=cold*1000, cpu=708.3, gpu=102.1;
   const cross=startup/(cpu-gpu), win=Math.floor(cross)+1;
   const count=Math.max(10,n,win+1), top=cpu*count;
   const x=i=>86+668*i/count,y=ms=>291-ms/top*220;
   ink(ctx,30,36,'累计用时',muted);
   ink(ctx,238,36,'C P U   '+sec(cpu*n),mint);
   ink(ctx,512,36,'Metal   '+sec(startup+gpu*n),amber);
   for(let i=0;i<=4;i++){
    const ms=top*i/4;
    line(ctx,86,y(ms),754,y(ms),'#315055',1);
    ink(ctx,74,y(ms)+6,(ms/1000).toFixed(1)+' s',muted,17,'right');
   }
   for(let i=0;i<=count;i++){
    if(i%2===0)ink(ctx,x(i),320,i,muted,18,'center');
    for(const [cost,base,color] of [[gpu,startup,amber],[cpu,0,mint]]){
     if(i)line(ctx,x(i-1),y(base+(i-1)*cost),x(i),y(base+i*cost),color,2);
     dot(ctx,x(i),y(base+i*cost),i===n?7:3,color);
    }
   }
   ink(ctx,754,346,'帧数',muted,17,'right');
   line(ctx,x(n),60,x(n),292,'#ffffff77',2);
   const f=Math.min(1,t%5/4)*n;
   for(const [cost,base] of [[gpu,startup],[cpu,0]])dot(ctx,x(f),y(base+f*cost),5,'white');
   const delta=(cpu-gpu)*n-startup;
   return '第一帧前先支付 '+cold+' 秒。每帧节省 606.2 毫秒，从第 '+win+' 帧开始累计用时更短。处理 '+n+' 帧，Metal 共'+(delta>=0?'节省 ':'多用 ')+sec(Math.abs(delta))+'。';
  }
 };
 demos[32]={
  title:'预热能藏在采样时间里吗？',
  hint:'先让预热赶上采样，再把已提交量从 5 调到 6。观察即使预热完成，为什么也可能改用 CPU。假设总额度为 8，其他条件均满足。',
  controls:[['预热 W',0.1,5,0.1,2,' 秒'],['采样 T',0.1,5,0.1,1.2,' 秒'],['已提交 S',0,8,1,5,' 个']],
  draw(ctx,[w,s,busy],t){
   const free=8-busy,ready=w<=s,admit=free>=3,metal=ready&&admit;
   const x=v=>142+v*114;
   const now=t%6;
   for(let i=0;i<=5;i++){
    line(ctx,x(i),49,x(i),178,'#325358',1);
    ink(ctx,x(i),34,i+' s',muted,17,'center');
   }
   for(const [name,v,yy,col] of [['后台预热',w,58,amber],['路径采样',s,126,mint]]){
    ink(ctx,24,yy+27,name);
    box(ctx,x(0),yy,x(v)-x(0),36,'#416066');
    box(ctx,x(0),yy,x(Math.min(v,now))-x(0),36,col);
    ink(ctx,x(v)+9,yy+26,v.toFixed(1),col,18);
   }
   line(ctx,x(s),45,x(s),181,'white',2);
   ink(ctx,24,218,'采样结束时的队列',muted);
   ink(ctx,754,218,'可用 '+free+' / 8',mint,21,'right');
   for(let i=0;i<8;i++){
    const occupied=i<busy,hold=!occupied&&i>=6,use=metal&&i===busy;
    const col=occupied?'#40595f':hold?'#6287a5':use?amber:mint;
    box(ctx,24+i*94,235,86,48,col);
    ink(ctx,67+i*94,266,occupied?'忙':hold?'预留':use?'降噪':'空',occupied?'white':'#10282c',19,'center');
   }
   ink(ctx,24,332,metal?'Metal 接手过滤':!ready?'预热未完成 → CPU':'空位不足 → CPU',metal?mint:amber,23);
   ink(ctx,764,332,'至少需要 1 + 2 个空位',muted,19,'right');
   return '若等待预热，还需 '+Math.max(0,w-s).toFixed(1)+' 秒。队列有 '+free+' 个空位，'+(admit?'足够':'不足以')+'留出两个宿主名额并提交一次降噪。'+(metal?'可交给 Metal。':'这时直接走 CPU，不等待。');
  }
 };
 demos[33]={
  title:'少算几轮，旧样本还能用吗？',
  hint:'把目标设为 16，分别试试已完成 10、16 和 17 轮。下方每格代表一轮，白点表示当前演示进度。假设相机和分辨率都没变。',
  controls:[['已完成 n',1,64,1,10,' 轮'],['新目标 N',1,64,1,16,' 轮'],['旧样本均值 A',0,1,0.05,0.4,''],['新增样本均值 B',0,1,0.05,0.8,'']],
  draw(ctx,[n,N,a,b],t){
   const keep=n>N?0:n,extra=N-keep,added=Math.floor(Math.min(1,t%6/4)*extra);
   const k=keep+added,avg=k?(keep*a+added*b)/k:0;
   ink(ctx,28,37,'旧累积 · '+n+' 轮',muted);
   ink(ctx,768,37,keep?'保留 '+keep+' 轮':'超过目标，重新采样',keep?mint:red,21,'right');
   const x=i=>28+i%32*23.3;
   for(let i=0;i<64;i++){
    const row=Math.floor(i/32)*28;
    box(ctx,x(i),55+row,20,23,i<n?(keep?mint:red):'#2b494f');
    box(ctx,x(i),179+row,20,23,i<keep?mint:i<k?amber:i<N?'#5d7477':'#203c42');
   }
   ink(ctx,28,158,'新累积 · '+k+' / '+N+' 轮',muted);
   ink(ctx,770,158,'保留 '+keep+'　新增 '+added,amber,21,'right');
   if(k)dot(ctx,x(k-1)+10,190+Math.floor((k-1)/32)*28,4,'white');
   ink(ctx,28,278,'当前均值',muted);
   const grey=Math.round(avg*255);
   box(ctx,28,297,128,39,'rgb('+[grey,grey,grey].join(',')+')');
   ink(ctx,184,326,k?'('+keep+' × '+a+' + '+added+' × '+b+') ÷ '+k+' = '+avg.toFixed(3):'等待第一轮新样本');
   return '还需计算 '+extra+' 轮。'+(keep?'保留已有的总和与计数。':'旧均值无法还原前 '+N+' 轮，清空累积，场景仍可复用。')+'按设定均值，最终亮度为 '+((keep*a+extra*b)/N).toFixed(3)+'。';
  }
 };
})();
