'use client';
import { useEffect, useState } from 'react';
import { X, Copy, Check, FileText } from 'lucide-react';
import { designDocs } from '@/data/designDocs';
export default function DesignDocPanel({open,onOpenChange}:{open:boolean;onOpenChange:(v:boolean)=>void}){
  const [id,setId]=useState('flow'),[copied,setCopied]=useState(false);const doc=designDocs.find(d=>d.id===id)!;
  useEffect(()=>{const key=(e:KeyboardEvent)=>{if(e.key==='Escape')onOpenChange(false);};window.addEventListener('keydown',key);return()=>window.removeEventListener('keydown',key);},[onOpenChange]);
  if(!open)return <button className="design-fab" onClick={()=>onOpenChange(true)}><FileText size={14}/>设计文档 {designDocs.length}</button>;
  return <aside className="design-doc-panel"><header><strong>交互设计说明</strong><button aria-label="关闭设计文档" onClick={()=>onOpenChange(false)}><X size={16}/></button></header><nav>{designDocs.map(d=><button key={d.id} onClick={()=>setId(d.id)} className={id===d.id?'active':''}>{d.title}</button>)}</nav><button className="copy-doc" onClick={async()=>{await navigator.clipboard.writeText(doc.content);setCopied(true);setTimeout(()=>setCopied(false),1800);}}>{copied?<Check size={14}/>:<Copy size={14}/>} {copied?'已复制':'复制文档'}</button><article>{doc.content.split('\n\n').map((paragraph,i)=>paragraph.startsWith('# ')?<h2 key={i}>{paragraph.slice(2)}</h2>:paragraph.startsWith('## ')?<h3 key={i}>{paragraph.slice(3)}</h3>:<p key={i}>{paragraph}</p>)}</article></aside>;
}
