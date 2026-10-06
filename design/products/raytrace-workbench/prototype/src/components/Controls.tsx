'use client';
import { ChevronDown, Check } from 'lucide-react';
import type { ReactNode } from 'react';
export function Section({title,children,description,defaultOpen=true,extra}:{title:string;children:ReactNode;description?:string;defaultOpen?:boolean;extra?:ReactNode}){
  return <details className="section" open={defaultOpen}><summary><span>{title}</span><span className="flex items-center gap-2 text-txt-dim">{extra}<ChevronDown size={14}/></span></summary>{description&&<p className="section-note">{description}</p>}<div className="section-body">{children}</div></details>;
}
export function Toggle({label,checked,onChange,note}:{label:string;checked:boolean;onChange:(v:boolean)=>void;note?:string}){
  return <label className="toggle-row"><span><span>{label}</span>{note&&<small>{note}</small>}</span><input type="checkbox" className="sr-only peer" checked={checked} onChange={e=>onChange(e.target.checked)}/><span className="switch" aria-hidden="true"><i/></span></label>;
}
export function Slider({label,value,onChange,min=0,max=1,step=.01,unit='',disabled=false}:{label:string;value:number;onChange:(v:number)=>void;min?:number;max?:number;step?:number;unit?:string;disabled?:boolean}){
  return <div className={`slider-field ${disabled?'opacity-40':''}`}><label><span>{label}</span><span className="value-input"><input aria-label={`${label}数值`} type="number" min={min} max={max} step={step} value={Number(value.toFixed(3))} disabled={disabled} onChange={e=>{const n=Number(e.target.value);if(Number.isFinite(n))onChange(Math.min(max,Math.max(min,n)));}}/>{unit}</span></label><input aria-label={label} type="range" min={min} max={max} step={step} value={value} disabled={disabled} onChange={e=>onChange(Number(e.target.value))}/></div>;
}
export function Segments<T extends string>({label,items,value,onChange}:{label:string;items:{id:T;name:string}[];value:T;onChange:(id:T)=>void}){
  return <div className="segments" role="group" aria-label={label}>{items.map(x=><button key={x.id} className={value===x.id?'selected':''} aria-pressed={value===x.id} onClick={()=>onChange(x.id)}>{x.name}</button>)}</div>;
}
export function StageIcon({id}:{id:string}){
  const floor=<path d="M12 48 44 38 76 48 44 60Z" fill="#333d4b" stroke="#647187"/>;
  const item=<path d="M38 27 46 25 53 29 53 43 45 46 38 42Z" fill="#c1cbd9" stroke="#d8e4f3"/>;
  return <svg viewBox="0 0 88 66" className="stage-icon" aria-hidden="true"><defs><linearGradient id={`g${id}`} x1="0" y1="0" x2="0" y2="1"><stop stopColor="#738197"/><stop offset="1" stopColor="#364153"/></linearGradient></defs>{id==='cyclorama'?<path d="M15 12H73V42Q65 51 70 58H12Q25 40 15 12Z" fill={`url(#g${id})`}/>:floor}{id==='corner-studio'&&<path d="M14 47V12L44 20 73 12V47L44 37Z" fill="#4d5b70" stroke="#8c9bb0"/>}{id==='arch-niche'&&<path d="M23 46V24a21 21 0 0 1 42 0v22H55V24a11 11 0 0 0-22 0v22Z" fill="#66758b" stroke="#9bacc3"/>}{id==='halo-stage'&&<ellipse cx="44" cy="29" rx="21" ry="24" fill="none" stroke="#8aafd8" strokeWidth="3"/>}{(id.includes('round')||id==='halo-stage'||id==='tiered-pedestal')&&<><path d="M23 48v7a21 6 0 0 0 42 0v-7" fill="#72839b"/><ellipse cx="44" cy="48" rx="21" ry="6" fill="#97a7bd"/></>}{id==='tiered-pedestal'&&<><path d="M28 42v6a16 5 0 0 0 32 0v-6" fill="#8f9eb2"/><ellipse cx="44" cy="42" rx="16" ry="5" fill="#b2bdcd"/></>}{id.includes('square')&&<path d="m23 45 22-7 21 7v10l-21 7-22-7Z" fill="#8899b1" stroke="#b1c0d4"/>}{id.includes('stepped')&&<><path d="m17 49 28-9 27 9v8l-27 8-28-8Z" fill="#60748e"/><path d="m24 43 21-6 20 6v8l-20 6-21-6Z" fill="#8596af"/><path d="m31 38 14-4 13 4v8l-13 4-14-4Z" fill="#b2bece"/></>}{item}</svg>;
}
export function PresetCard({name,note,selected,onClick,children}:{name:string;note?:string;selected:boolean;onClick:()=>void;children:ReactNode}){
  return <button className={`preset-card ${selected?'active':''}`} aria-pressed={selected} onClick={onClick}><div className="preset-visual">{children}{selected&&<Check size={14} className="preset-check"/>}</div><strong>{name}</strong>{note&&<small>{note}</small>}</button>;
}
