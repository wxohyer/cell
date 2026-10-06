export type InspectorTab = 'object' | 'scene' | 'output';
export type SceneTab = 'environment' | 'studio' | 'stage';
export type StageId = 'none' | 'cyclorama' | 'arch-niche' | 'corner-studio' | 'halo-stage' | 'round-pedestal' | 'square-pedestal' | 'tiered-pedestal' | 'stepped-pedestal';
export type ModelId = 'ball' | 'rover' | 'ingenuity' | 'bathroom' | 'veach';
export type RigId = 'softbox' | 'clamshell' | 'product' | 'highKey' | 'dramatic' | 'rembrandt' | 'split' | 'daylight';
export type EnvironmentId = 'studio' | 'aristea';
export type MaterialId = 'matte' | 'plastic' | 'rubber' | 'ceramic' | 'aluminum' | 'copper' | 'brushed' | 'mirror' | 'glass' | 'frosted' | 'tinted' | 'water' | 'thin' | 'dispersion' | 'paint' | 'iridescent' | 'velvet' | 'skin' | 'wax' | 'jade' | 'emissive';
export type MaterialSettings = {
  preset: MaterialId; color: string; metalness: number; roughness: number; ior: number;
  transmission: number; coat: number; coatRoughness: number; anisotropy: number;
  sheen: number; iridescence: number; thickness: number; opacity: number; emission: number;
};
export type PreviewConfig = {
  model: ModelId; modelVisible:boolean; stage: StageId; rig: RigId; studioEnabled: boolean; shadowHelper:boolean;
  env: EnvironmentId; envEnabled: boolean; envIntensity: number; envRotation: number;
  showBackground: boolean; grounded: boolean; background: 'solid' | 'environment' | 'transparent';
  stageColor: string; stageScale: number; stageRotation: number;
  grid: boolean; exposure: number; fov: number; material: MaterialSettings; overrideMaterial: boolean;
};
export const models: {id:ModelId;name:string;subtitle:string;kind:'model'|'scene';triangles:string;initials:string}[] = [
  {id:'ball',name:'PBR 材质球',subtitle:'内置 · 形状与材质对照',kind:'model',triangles:'加载后统计',initials:'PBR'},
  {id:'rover',name:'Perseverance Rover',subtitle:'NASA · 火星探测车',kind:'model',triangles:'199,245',initials:'NASA'},
  {id:'ingenuity',name:'Ingenuity',subtitle:'NASA · 火星直升机',kind:'model',triangles:'9,060',initials:'NASA'},
  {id:'bathroom',name:'Modern Bathroom',subtitle:'室内场景 · 玻璃与陶瓷',kind:'scene',triangles:'187,156',initials:'SCENE'},
  {id:'veach',name:'Veach Room',subtitle:'室内场景 · 多种间接光',kind:'scene',triangles:'11,544',initials:'SCENE'},
];
export const stages:{id:StageId;name:string;category:string;description:string}[] = [
  {id:'cyclorama',name:'无缝影棚',category:'空间',description:'连续地面与弧形背景，适合产品主视觉。'},
  {id:'arch-niche',name:'拱形壁龛',category:'空间',description:'拱门与背板围合空间，突出产品轮廓。'},
  {id:'corner-studio',name:'转角影棚',category:'空间',description:'双面背景和地面，便于观察接触与反弹光。'},
  {id:'halo-stage',name:'光环展台',category:'空间',description:'圆台与光环形成清晰的中心构图。'},
  {id:'round-pedestal',name:'圆形展台',category:'底座',description:'低圆台，适合多角度产品与图标。'},
  {id:'square-pedestal',name:'方形展台',category:'底座',description:'圆角方台，建立稳定的几何秩序。'},
  {id:'tiered-pedestal',name:'双层圆台',category:'底座',description:'两个不同直径的圆台，强调层次。'},
  {id:'stepped-pedestal',name:'阶梯展台',category:'底座',description:'三层方台，适合成组产品展示。'},
];
export const rigs:{id:RigId;name:string;description:string;lights:number;warm:boolean}[] = [
  {id:'softbox',name:'经典三点柔光',description:'大主光 · 柔和补光 · 轮廓光',lights:3,warm:false},
  {id:'clamshell',name:'蝶形美妆光',description:'上方主光 · 下方柔和补光',lights:3,warm:false},
  {id:'product',name:'双条产品高光',description:'对称条形反射 · 顶部塑形',lights:4,warm:false},
  {id:'highKey',name:'高调商业光',description:'明亮背景 · 柔和阴影',lights:4,warm:false},
  {id:'dramatic',name:'低调轮廓光',description:'窄幅暖主光 · 冷色边缘',lights:3,warm:true},
  {id:'rembrandt',name:'伦勃朗侧光',description:'高位侧主光 · 弱补光',lights:3,warm:true},
  {id:'split',name:'分割侧光',description:'单侧塑形 · 轻微轮廓',lights:3,warm:false},
  {id:'daylight',name:'柔和日光',description:'漫射窗光 · 暖色反弹',lights:3,warm:true},
];
export const materialPresets:{id:MaterialId;name:string;group:string;color:string;roughness:number;metalness:number;transmission?:number;coat?:number;ior?:number;anisotropy?:number;sheen?:number;iridescence?:number;emission?:number;note?:string}[] = [
  {id:'matte',name:'哑光',group:'基础表面',color:'#c8c5b9',roughness:.9,metalness:0},
  {id:'plastic',name:'塑料',group:'基础表面',color:'#98b9dd',roughness:.22,metalness:0},
  {id:'rubber',name:'橡胶',group:'基础表面',color:'#30343b',roughness:.88,metalness:0},
  {id:'ceramic',name:'陶瓷',group:'基础表面',color:'#e9e3d8',roughness:.2,metalness:0,coat:.6},
  {id:'aluminum',name:'抛光铝',group:'金属',color:'#d9e2ed',roughness:.15,metalness:1},
  {id:'copper',name:'铜',group:'金属',color:'#bf7847',roughness:.23,metalness:1},
  {id:'brushed',name:'拉丝金属',group:'金属',color:'#acb9c7',roughness:.35,metalness:1,anisotropy:.8},
  {id:'mirror',name:'镜面',group:'金属',color:'#ffffff',roughness:.01,metalness:1},
  {id:'glass',name:'透明玻璃',group:'透射',color:'#e4f0ff',roughness:.04,metalness:0,transmission:1,ior:1.5},
  {id:'frosted',name:'磨砂玻璃',group:'透射',color:'#edf3f6',roughness:.35,metalness:0,transmission:1},
  {id:'tinted',name:'有色玻璃',group:'透射',color:'#67b7b2',roughness:.08,metalness:0,transmission:1},
  {id:'water',name:'水',group:'透射',color:'#c1e8ef',roughness:.01,metalness:0,transmission:1,ior:1.333},
  {id:'thin',name:'薄玻璃',group:'透射',color:'#ecf1f7',roughness:.04,metalness:0,transmission:1,note:'薄壁行为在光追接入后验证'},
  {id:'dispersion',name:'色散玻璃',group:'透射',color:'#d4deec',roughness:.05,metalness:0,transmission:1,note:'光谱色散在 RT7 验收'},
  {id:'paint',name:'涂层漆',group:'涂层与薄膜',color:'#376886',roughness:.3,metalness:.25,coat:1},
  {id:'iridescent',name:'虹彩金属',group:'涂层与薄膜',color:'#72868e',roughness:.2,metalness:1,iridescence:1},
  {id:'velvet',name:'天鹅绒',group:'织物',color:'#713f50',roughness:.95,metalness:0,sheen:1},
  {id:'skin',name:'SSS 肤质',group:'次表面散射',color:'#d6a38b',roughness:.48,metalness:0,note:'SSS 原型参数，实时预览为近似'},
  {id:'wax',name:'暖蜡',group:'次表面散射',color:'#e7c5a0',roughness:.4,metalness:0,note:'体内散射在 RT7 验收'},
  {id:'jade',name:'玉石',group:'次表面散射',color:'#639481',roughness:.25,metalness:0,note:'深层散射在 RT7 验收'},
  {id:'emissive',name:'暖色发光体',group:'发光',color:'#ffd5a1',roughness:.3,metalness:0,emission:2},
];
export function materialFromPreset(id:MaterialId):MaterialSettings {
  const p=materialPresets.find(x=>x.id===id)!;
  return {preset:id,color:p.color,metalness:p.metalness,roughness:p.roughness,ior:p.ior??1.5,transmission:p.transmission??0,coat:p.coat??0,coatRoughness:.12,anisotropy:p.anisotropy??0,sheen:p.sheen??0,iridescence:p.iridescence??0,thickness:.4,opacity:1,emission:p.emission??0};
}
export const defaultConfig:PreviewConfig = {
  model:'ball',modelVisible:true,stage:'round-pedestal',rig:'softbox',studioEnabled:true,shadowHelper:true,
  env:'studio',envEnabled:true,envIntensity:.6,envRotation:0,showBackground:false,grounded:false,
  background:'solid',stageColor:'#4b515c',stageScale:1,stageRotation:0,grid:false,
  exposure:0,fov:40,material:materialFromPreset('paint'),overrideMaterial:false,
};
