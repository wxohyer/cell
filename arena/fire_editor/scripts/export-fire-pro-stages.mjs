// 从固定版本的 Fire Pro 源码生成原生预览使用的共享 glTF 场景包。
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { createRequire, registerHooks } from 'node:module';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const upstream = resolve(process.argv[2] ?? '');
const target = resolve(process.argv[3] ?? '');
if (process.argv.length !== 4 || !existsSync(resolve(upstream, 'editor/recipes.ts'))) {
  throw Error('用法：node export-fire-pro-stages.mjs <Fire Pro checkout> <stages.glb>');
}
const require = createRequire(resolve(upstream, 'package.json'));
const threePath = pathToFileURL(require.resolve('three/webgpu')).href;
const upstreamUrl = pathToFileURL(upstream + '/').href;

// 源文件依赖 Vite 的扩展名推断和资源路径。导出器直接引用同一份配方。
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (context.parentURL?.startsWith(upstreamUrl) && specifier.startsWith('.')) {
      const asset = specifier.match(/^(.*\.(?:jpg|glb|bin))(?:\?url)?$/);
      if (asset) {
        const file = new URL(asset[1], context.parentURL).href;
        return { url: 'data:text/javascript,' + encodeURIComponent('export default ' + JSON.stringify(file)), shortCircuit: true };
      }
      const candidate = new URL(specifier + '.ts', context.parentURL);
      if (existsSync(candidate)) return nextResolve(candidate.href, context);
    }
    return nextResolve(specifier, context);
  },
});

// Three 的载入器在此阶段只需读取原始图像；实际解码和 GPU 上传由原生端完成。
const contentType = (path) => path.endsWith('.jpg') ? 'image/jpeg' : 'application/octet-stream';
const normalFetch = globalThis.fetch;
globalThis.fetch = async (request, options) => {
  const url = typeof request === 'string' ? request : request.url;
  if (!url.startsWith('file:')) return normalFetch(request, options);
  return new Response(readFileSync(new URL(url)), { headers: { 'Content-Type': contentType(url) } });
};
globalThis.self = globalThis;
globalThis.ProgressEvent = class ProgressEvent {
  constructor(type, values) { Object.assign(this, values, { type }); }
};
globalThis.createImageBitmap = async (blob) => ({
  bytes: Buffer.from(await blob.arrayBuffer()), mime: blob.type, close() {},
});
globalThis.document = {
  createElementNS(_, tag) {
    if (tag !== 'img') throw Error('意外的 Three 资源类型：' + tag);
    const events = new Map();
    return {
      addEventListener(type, callback) { events.set(type, callback); },
      removeEventListener(type) { events.delete(type); },
      set src(url) {
        const path = new URL(url);
        this.bytes = readFileSync(path);
        this.mime = contentType(path.pathname);
        this.url = path.pathname;
        queueMicrotask(() => events.get('load')?.call(this));
      },
    };
  },
};

const three = await import(threePath);
const { PropAssets } = await import(new URL('editor/scenes/props.ts', upstreamUrl));
const { recipes } = await import(new URL('editor/recipes.ts', upstreamUrl));
const props = new PropAssets();
await props.load(true);

const json = {
  asset: { version: '2.0', generator: 'Cell Fire Pro stage export' },
  scene: 0, scenes: [], nodes: [], meshes: [], materials: [], textures: [], images: [],
  accessors: [], bufferViews: [], buffers: [], samplers: [],
};
const binary = [];
let byteLength = 0;
function entry(items, value) { return items.push(value) - 1; }
function pad(length, byte = 0) { return Buffer.alloc((4 - length % 4) % 4, byte); }
function append(bytes, target) {
  const padding = pad(byteLength);
  binary.push(padding);
  byteLength += padding.length;
  const view = { buffer: 0, byteOffset: byteLength, byteLength: bytes.length };
  if (target) view.target = target;
  binary.push(bytes);
  byteLength += bytes.length;
  return entry(json.bufferViews, view);
}

const attributeIds = new WeakMap();
function attribute(attr, start, count, target, bounds = false) {
  let variants = attributeIds.get(attr);
  if (!variants) {
    variants = new Map();
    attributeIds.set(attr, variants);
  }
  const key = [start, count, target, bounds].join('/');
  if (variants.has(key)) return variants.get(key);
  const values = attr.array.subarray(start * attr.itemSize, (start + count) * attr.itemSize);
  const components = { Float32Array: 5126, Uint16Array: 5123, Uint32Array: 5125, Uint8Array: 5121 };
  const componentType = components[values.constructor.name];
  if (!componentType || attr.isInterleavedBufferAttribute) throw Error('不支持的场景顶点属性 ' + key);
  const result = {
    bufferView: append(Buffer.from(values.buffer, values.byteOffset, values.byteLength), target),
    componentType, count, type: ['SCALAR', 'VEC2', 'VEC3', 'VEC4'][attr.itemSize - 1],
  };
  if (attr.normalized) result.normalized = true;
  if (bounds) {
    result.min = Array(attr.itemSize).fill(Infinity);
    result.max = Array(attr.itemSize).fill(-Infinity);
    for (let i = 0; i < values.length; i++) {
      const axis = i % attr.itemSize;
      result.min[axis] = Math.min(result.min[axis], values[i]);
      result.max[axis] = Math.max(result.max[axis], values[i]);
    }
  }
  const index = entry(json.accessors, result);
  variants.set(key, index);
  return index;
}
function ffmpeg(args, input) {
  const cmd = spawnSync('ffmpeg', ['-loglevel', 'error', ...args], { input, maxBuffer: 32 * 1024 * 1024 });
  if (cmd.error || cmd.status !== 0) throw Error('处理原始贴图失败：' + (cmd.error ?? cmd.stderr));
  return cmd.stdout;
}
const processedImages = new Map();
function image(texture, packRough) {
  const source = texture.image;
  const id = source.url ?? texture.source.uuid;
  const key = id + '/' + texture.flipY + '/' + packRough;
  if (processedImages.has(key)) return processedImages.get(key);
  let { bytes, mime } = source;
  if (!bytes || !['image/jpeg', 'image/png'].includes(mime)) throw Error('无效的场景贴图：' + id + ' ' + mime);
  if (packRough) {
    // 原始材质只有粗糙度图。将像素放入 glTF 的 G 通道，金属度 B 保持 1。
    const raw = ffmpeg(['-i', 'pipe:0', '-vf', 'vflip', '-f', 'rawvideo', '-pix_fmt', 'rgb24', 'pipe:1'], bytes);
    if (raw.length !== 1024 * 1024 * 3) throw Error('Fire Pro 原始粗糙度贴图须为 1024²');
    for (let i = 0; i < raw.length; i += 3) { raw[i] = 255; raw[i + 2] = 255; }
    bytes = ffmpeg(['-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', '1024x1024', '-i', 'pipe:0', '-c:v', 'png', '-f', 'image2pipe', 'pipe:1'], raw);
    mime = 'image/png';
  } else if (texture.flipY) {
    // glTF 以图像顶部为 UV 原点。翻转图像保留 Three 的顶点 UV 和切线空间。
    bytes = ffmpeg(['-i', 'pipe:0', '-vf', 'vflip', '-c:v', 'png', '-f', 'image2pipe', 'pipe:1'], bytes);
    mime = 'image/png';
  }
  const index = entry(json.images, {
    name: source.url?.split('/').at(-1) ?? texture.name,
    bufferView: append(bytes), mimeType: mime,
  });
  processedImages.set(key, index);
  return index;
}
const samples = new Map();
const textureIds = new Map();
function textureInfo(texture, packRough = false) {
  const source = image(texture, packRough);
  const wrap = (mode) => mode === three.RepeatWrapping ? 10497 : mode === three.MirroredRepeatWrapping ? 33648 : 33071;
  const samplerKey = [wrap(texture.wrapS), wrap(texture.wrapT)].join('/');
  if (!samples.has(samplerKey)) {
    samples.set(samplerKey, entry(json.samplers, { wrapS: wrap(texture.wrapS), wrapT: wrap(texture.wrapT), magFilter: 9729, minFilter: 9987 }));
  }
  const sampler = samples.get(samplerKey);
  const key = [source, sampler].join('/');
  if (!textureIds.has(key)) textureIds.set(key, entry(json.textures, { source, sampler }));
  return { index: textureIds.get(key), texCoord: texture.channel };
}
const materialIds = new Map();
function materialId(source) {
  if (materialIds.has(source)) return materialIds.get(source);
  const pbr = {
    baseColorFactor: [...source.color.toArray(), source.opacity],
    metallicFactor: source.metalness, roughnessFactor: source.roughness,
  };
  if (source.map) pbr.baseColorTexture = textureInfo(source.map);
  if (source.roughnessMap) {
    pbr.metallicRoughnessTexture = textureInfo(source.roughnessMap, source.metalnessMap !== source.roughnessMap);
  }
  const converted = { name: source.name || undefined, pbrMetallicRoughness: pbr };
  if (source.normalMap) converted.normalTexture = { ...textureInfo(source.normalMap), scale: source.normalScale.x };
  if (source.aoMap) converted.occlusionTexture = { ...textureInfo(source.aoMap), strength: source.aoMapIntensity };
  if (source.emissiveMap) converted.emissiveTexture = textureInfo(source.emissiveMap);
  if (source.emissive?.toArray().some((v) => v > 0)) {
    converted.emissiveFactor = source.emissive.toArray();
    if (source.emissiveIntensity !== 1) {
      converted.extensions = { KHR_materials_emissive_strength: { emissiveStrength: source.emissiveIntensity } };
      json.extensionsUsed = ['KHR_materials_emissive_strength'];
    }
  }
  if (source.side === three.DoubleSide) converted.doubleSided = true;
  const index = entry(json.materials, converted);
  materialIds.set(source, index);
  return index;
}
const meshIds = new Map();
function meshId(object) {
  const { geometry, material } = object;
  const materials = Array.isArray(material) ? material : [material];
  const key = [geometry.uuid, ...materials.map((m) => m.uuid)].join('/');
  if (meshIds.has(key)) return meshIds.get(key);
  const indices = geometry.index;
  const groups = Array.isArray(material) ? geometry.groups : [{ start: 0, count: indices?.count ?? geometry.attributes.position.count, materialIndex: 0 }];
  const primitives = [];
  for (const group of groups) {
    const primitive = { attributes: {}, material: materialId(materials[group.materialIndex]) };
    for (const [input, output] of [['position', 'POSITION'], ['normal', 'NORMAL'], ['uv', 'TEXCOORD_0'], ['uv1', 'TEXCOORD_1'], ['tangent', 'TANGENT']]) {
      const attr = geometry.attributes[input];
      if (attr) primitive.attributes[output] = attribute(attr, indices ? 0 : group.start, indices ? attr.count : group.count, 34962, input === 'position');
    }
    if (indices) primitive.indices = attribute(indices, group.start, group.count, 34963);
    primitives.push(primitive);
  }
  const index = entry(json.meshes, { primitives });
  meshIds.set(key, index);
  return index;
}
function nodeId(object) {
  object.updateMatrix();
  const value = { name: object.name || undefined, matrix: object.matrix.toArray() };
  if (object.isMesh) value.mesh = meshId(object);
  if (object.children.length) value.children = object.children.map(nodeId);
  return entry(json.nodes, value);
}

const { color } = await import(pathToFileURL(require.resolve('three/tsl')).href);
for (const [key, recipe] of Object.entries(recipes)) {
  const scene = new three.Scene();
  scene.userData.props = props;
  scene.backgroundNode = color('#121820');
  const { objects } = recipe.buildScene({ scene });
  const floor = scene.children[0];
  if (!floor.geometry || !floor.material.isNodeMaterial) throw Error('无法识别原始地面');
  floor.name = 'stage-ground';
  const concrete = props.materials.get('concrete');
  floor.material = new three.MeshStandardMaterial({
    metalness: floor.material.metalness,
    roughness: floor.material.roughness,
    map: concrete.map,
    normalMap: concrete.normalMap,
    roughnessMap: concrete.roughnessMap,
  });
  if (key === 'flaming-letters') {
    // 网页初始化会隐藏配方占位模型；可见字形使用 addSource 创建的发射器材质。
    objects.letters.material = new three.MeshStandardMaterial({
      color: 0x6b7076, metalness: 0.4, roughness: 0.35,
    });
  }
  if (key === 'flamethrower') objects.nozzle.name = 'flamethrower-nozzle';
  if (key === 'projectiles') {
    const orb = new three.Mesh(objects.projectileGeometry, objects.projectileMaterial);
    orb.name = 'projectile-orb';
    scene.add(orb);
  }
  if (key === 'moving-emitter') {
    // 此模型由网页版运行时创建，配方模块仅创建地面。
    const sphere = new three.Mesh(new three.SphereGeometry(1, 40, 24),
      new three.MeshStandardMaterial({
        color: 0x30140a, emissive: 0xff550c, emissiveIntensity: 1.8, metalness: 0.5, roughness: 0.38,
      }));
    sphere.name = 'moving-sphere';
    scene.add(sphere);
  }
  json.scenes.push({ name: key, nodes: scene.children.map(nodeId) });
}

json.buffers = [{ byteLength }];
const metadata = Buffer.from(JSON.stringify(json));
const jsonChunk = Buffer.concat([metadata, pad(metadata.length, 0x20)]);
const binChunk = Buffer.concat([...binary, pad(byteLength)]);
const header = Buffer.alloc(12);
header.writeUInt32LE(0x46546c67);
header.writeUInt32LE(2, 4);
header.writeUInt32LE(12 + 8 + jsonChunk.length + 8 + binChunk.length, 8);
function chunkHeader(length, tag) {
  const result = Buffer.alloc(8);
  result.writeUInt32LE(length);
  result.writeUInt32LE(tag, 4);
  return result;
}
writeFileSync(target, Buffer.concat([
  header, chunkHeader(jsonChunk.length, 0x4e4f534a), jsonChunk,
  chunkHeader(binChunk.length, 0x004e4942), binChunk,
]));
console.log(`${json.scenes.length} 场景，${json.nodes.length} 节点，${json.images.length} 图像，${byteLength} 字节`);
