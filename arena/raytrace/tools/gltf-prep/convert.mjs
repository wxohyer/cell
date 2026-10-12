#!/usr/bin/env node
// Local derived preview only. No URL reads, source writes, or material substitutions.
import { readFile, writeFile, rename, stat, realpath } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeIO } from '@gltf-transform/core';
import { ALL_EXTENSIONS } from '@gltf-transform/extensions';
import { dequantize, tangents, unweld, unpartition } from '@gltf-transform/functions';
import draco from 'draco3dgltf';
import { MeshoptDecoder } from 'meshoptimizer';
import { generateTangents } from 'mikktspace';
import sharp from 'sharp';

const INPUT_LIMIT = 64 * 1024 * 1024;
const OUTPUT_LIMIT = 64 * 1024 * 1024;
const DECODED_LIMIT = 128 * 1024 * 1024;
const TEXEL_LIMIT = 6 * 1024 * 1024; // Reserve two million texels for HDR in the importer.
const diagnostics = [];
function note(message) { diagnostics.push(message); console.log(message); }
function requireValue(ok, message) { if (!ok) throw new Error(message); }
function readHeader(bytes) {
  requireValue(bytes.length >= 20 && bytes.toString('ascii', 0, 4) === 'glTF', 'Expected a self-contained GLB.');
  requireValue(bytes.readUInt32LE(4) === 2 && bytes.readUInt32LE(8) === bytes.length, 'Invalid GLB header.');
  const length = bytes.readUInt32LE(12);
  requireValue(length <= 8 * 1024 * 1024 && length + 20 <= bytes.length && bytes.readUInt32LE(16) === 0x4e4f534a, 'Invalid or oversized GLB JSON chunk.');
  return JSON.parse(bytes.toString('utf8', 20, 20 + length));
}
const IOR = 'KHR_materials_ior', SPECULAR = 'KHR_materials_specular', TRANSFORM = 'KHR_texture_transform';
const EMISSIVE_STRENGTH = 'KHR_materials_emissive_strength';
function strictObject(value, fields, extensionNames, label) {
  requireValue(value && typeof value === 'object' && !Array.isArray(value), `${label} must be an object.`);
  for (const key of Object.keys(value)) requireValue(fields.includes(key) || key === 'extras' || key === 'extensions', `Unsupported unrepresented ${label} field ${key}.`);
  if (Object.hasOwn(value, 'extensions')) {
    requireValue(value.extensions && typeof value.extensions === 'object' && !Array.isArray(value.extensions), `${label} extensions must be an object.`);
    for (const key of Object.keys(value.extensions)) requireValue(extensionNames.includes(key), `Unsupported ${label} extension ${key}; refusing to discard it.`);
  }
  return value;
}
function finite(value, label) { requireValue(typeof value === 'number' && Number.isFinite(value), `${label} must be finite.`); return value; }
function finiteVector(value, count, label) {
  requireValue(Array.isArray(value) && value.length === count, `${label} must have ${count} values.`);
  value.forEach(v => finite(v,label)); return value;
}
function uvIndex(value, label) { requireValue(Number.isSafeInteger(value) && value >= 0 && value <= 0xffffffff, `${label} is outside the UV index range.`); return value; }
function validateRawPbrExtensions(json) {
  requireValue(json.materials === undefined || Array.isArray(json.materials), 'materials must be an array.');
  const used = new Set(json.extensionsUsed ?? []), textureCount = json.textures?.length ?? 0;
  for (const [index, material] of (json.materials ?? []).entries()) {
    if (material.extensions === undefined) continue;
    requireValue(material.extensions && typeof material.extensions === 'object' && !Array.isArray(material.extensions), `material ${index} extensions must be an object.`);
    const extensions = material.extensions;
    if (Object.hasOwn(extensions,EMISSIVE_STRENGTH)) {
      requireValue(used.has(EMISSIVE_STRENGTH), `${EMISSIVE_STRENGTH} must be declared in extensionsUsed.`);
      requireValue(!Object.hasOwn(extensions,'KHR_materials_unlit'), 'Emissive strength extension is incompatible with unlit.');
      const value = strictObject(extensions[EMISSIVE_STRENGTH], ['emissiveStrength'], [], EMISSIVE_STRENGTH);
      const strength = Object.hasOwn(value,'emissiveStrength') ? finite(value.emissiveStrength,'emissiveStrength') : 1;
      requireValue(strength >= 0, 'emissiveStrength must be nonnegative.');
      const factor = Object.hasOwn(material,'emissiveFactor') ? finiteVector(material.emissiveFactor,3,'emissiveFactor') : [0,0,0];
      requireValue(factor.every(v=>v>=0), 'emissiveFactor must be nonnegative.');
      requireValue(factor.every(v=>Number.isFinite(v*strength)), 'Emissive factor and strength product overflow.');
      requireValue(factor.every(v=>v===0 || strength===0 || v*strength!==0), 'Emissive factor and strength positive product underflow.');
    }
    if (!Object.hasOwn(extensions,IOR) && !Object.hasOwn(extensions,SPECULAR)) continue;
    requireValue(!Object.hasOwn(extensions,'KHR_materials_unlit') && !Object.hasOwn(extensions,'KHR_materials_pbrSpecularGlossiness'), 'IOR/specular are incompatible with unlit or specular-glossiness.');
    if (Object.hasOwn(extensions,IOR)) {
      requireValue(used.has(IOR), `${IOR} must be declared in extensionsUsed.`);
      const value = strictObject(extensions[IOR], ['ior'], [], IOR);
      const ior = Object.hasOwn(value,'ior') ? finite(value.ior,IOR) : 1.5;
      requireValue(ior === 0 || ior >= 1, 'IOR must be zero or at least one.');
    }
    if (Object.hasOwn(extensions,SPECULAR)) {
      requireValue(used.has(SPECULAR), `${SPECULAR} must be declared in extensionsUsed.`);
      const value = strictObject(extensions[SPECULAR], ['specularFactor','specularColorFactor','specularTexture','specularColorTexture'], [], SPECULAR);
      if (Object.hasOwn(value,'specularFactor')) {const weight=finite(value.specularFactor,'specularFactor');requireValue(weight >= 0 && weight <= 1,'specularFactor is outside 0..1.');}
      if (Object.hasOwn(value,'specularColorFactor')) requireValue(finiteVector(value.specularColorFactor,3,'specularColorFactor').every(v=>v>=0),'specularColorFactor must be nonnegative.');
      for (const slot of ['specularTexture','specularColorTexture']) if (Object.hasOwn(value,slot)) {
        const info = strictObject(value[slot], ['index','texCoord'], [TRANSFORM], slot);
        requireValue(Number.isSafeInteger(info.index) && info.index>=0 && info.index<textureCount, `${slot} texture index is out of bounds.`);
        let uv = Object.hasOwn(info,'texCoord') ? uvIndex(info.texCoord,slot) : 0;
        if (info.extensions?.[TRANSFORM] !== undefined) {
          requireValue(used.has(TRANSFORM), `${TRANSFORM} must be declared in extensionsUsed.`);
          const tr=strictObject(info.extensions[TRANSFORM],['offset','scale','rotation','texCoord'],[],`${slot} transform`);
          if (Object.hasOwn(tr,'offset')) finiteVector(tr.offset,2,`${slot} offset`);
          if (Object.hasOwn(tr,'scale')) finiteVector(tr.scale,2,`${slot} scale`);
          if (Object.hasOwn(tr,'rotation')) finite(tr.rotation,`${slot} rotation`);
          if (Object.hasOwn(tr,'texCoord')) uv=uvIndex(tr.texCoord,`${slot} transform`);
        }
        requireValue(uv < 4, `${slot} effective UV is outside the static profile.`);
      }
    }
  }
}
function exactJson(value) {
  return JSON.stringify(value, (_key, item) => {
    if (!Object.is(item,-0)) return item;
    requireValue(typeof JSON.rawJSON === 'function', 'This Node runtime cannot preserve signed-zero source numbers.');
    return JSON.rawJSON('-0');
  });
}
function restoreRawPbrNumbers(bytes, source, originalMaterials, currentMaterials) {
  requireValue(currentMaterials.length===originalMaterials.length && currentMaterials.every((value,i)=>value===originalMaterials[i]), 'Material object order changed; refusing an ambiguous numeric restore.');
  const buffer=Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength), output=readHeader(buffer);
  requireValue((output.materials?.length ?? 0)===(source.materials?.length ?? 0), 'Material indices changed; refusing an ambiguous numeric restore.');
  for (const [index, material] of (source.materials ?? []).entries()) {
    for (const name of [IOR,SPECULAR,EMISSIVE_STRENGTH]) {
      const original=material.extensions?.[name]; if (original===undefined) continue;
      const derived=output.materials[index];derived.extensions ??= {};derived.extensions[name] ??= {};
      const payload=derived.extensions[name];
      const fields = name===IOR ? ['ior'] : name===SPECULAR ? ['specularFactor','specularColorFactor'] : ['emissiveStrength'];
      for (const field of fields) if (Object.hasOwn(original,field)) payload[field]=structuredClone(original[field]);
      if (name===EMISSIVE_STRENGTH) {
        // Keep the source components separate: the canonical importer folds
        // strength exactly once into its existing HDR emissive value.
        if (Object.hasOwn(material,'emissiveFactor')) derived.emissiveFactor=structuredClone(material.emissiveFactor);
        // SDK writers may omit neutral extension data. Presence and required
        // semantics must still survive; no other extension is promoted here.
        output.extensionsUsed ??= [];
        if (!output.extensionsUsed.includes(name)) output.extensionsUsed.push(name);
        if (source.extensionsRequired?.includes(name)) {
          output.extensionsRequired ??= [];
          if (!output.extensionsRequired.includes(name)) output.extensionsRequired.push(name);
        }
      }
      if (name===SPECULAR) for (const slot of ['specularTexture','specularColorTexture']) if (Object.hasOwn(original,slot)) {
        const derivedIndex=payload[slot]?.index;
        requireValue(Number.isSafeInteger(derivedIndex) && derivedIndex>=0 && derivedIndex<(output.textures?.length ?? 0), `${slot} derived texture index was lost.`);
        // Preserve exact authored TextureInfo numbers, but keep the SDK's new
        // texture index after purpose splitting. Never restore the source index.
        payload[slot]={...structuredClone(original[slot]),index:derivedIndex};
      }
      requireValue(output.extensionsUsed?.includes(name), `${name} declaration was lost.`);
    }
  }
  const encoded=Buffer.from(exactJson(output)), padded=Math.ceil(encoded.length/4)*4;
  requireValue(padded<=8*1024*1024,'Restored GLB JSON exceeds 8 MiB.');
  const tail=buffer.subarray(20+buffer.readUInt32LE(12)), length=20+padded+tail.length;
  requireValue(length<=OUTPUT_LIMIT,'Restored GLB exceeds 64 MiB.');
  const result=Buffer.alloc(length,0x20);buffer.copy(result,0,0,12);result.writeUInt32LE(length,8);result.writeUInt32LE(padded,12);result.writeUInt32LE(0x4e4f534a,16);encoded.copy(result,20);tail.copy(result,20+padded);
  return result;
}
// Area box in the material's sample space. Alpha is linear, unassociated glTF alpha.
// Signed normal vectors are averaged without normalization; the tracer normalizes
// on consumption. This does not compensate normal variance or Mask coverage.
export function resizePixels(source, width, height, outWidth, outHeight, color) {
  requireValue(source.length === width * height * 4 && outWidth >= 1 && outHeight >= 1
    && outWidth <= width && outHeight <= height, 'Invalid box resize dimensions.');
  const output = Buffer.alloc(outWidth * outHeight * 4);
  const linear = v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  const srgb = v => v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055;
  const table = Array.from({length:256}, (_, i) => linear(i / 255));
  for (let y = 0; y < outHeight; y++) {
    const y0 = y * height / outHeight, y1 = (y + 1) * height / outHeight;
    for (let x = 0; x < outWidth; x++) {
      const x0 = x * width / outWidth, x1 = (x + 1) * width / outWidth;
      const sum = [0, 0, 0, 0];
      for (let sy = Math.floor(y0); sy < Math.ceil(y1); sy++) {
        const wy = Math.min(y1, sy + 1) - Math.max(y0, sy);
        for (let sx = Math.floor(x0); sx < Math.ceil(x1); sx++) {
          const weight = wy * (Math.min(x1, sx + 1) - Math.max(x0, sx));
          const index = (Math.min(sy, height - 1) * width + Math.min(sx, width - 1)) * 4;
          for (let c = 0; c < 4; c++) sum[c] += (color && c < 3 ? table[source[index+c]] : source[index+c] / 255) * weight;
        }
      }
      const area = (x1 - x0) * (y1 - y0);
      for (let c = 0; c < 4; c++) {
        const value = sum[c] / area;
        output[(y * outWidth + x) * 4+c] = Math.round(255 * Math.max(0, Math.min(1, color && c < 3 ? srgb(value) : value)));
      }
    }
  }
  return output;
}
function mipTexels(width, height, mip) {
  let count = width * height;
  while (mip && (width > 1 || height > 1)) {
    width = Math.max(1, Math.floor(width / 2)); height = Math.max(1, Math.floor(height / 2));
    count += width * height;
  }
  return count;
}
async function main() {
  const [inputArg, outputArg, maxArg = '512'] = process.argv.slice(2);
  requireValue(inputArg && outputArg, 'Usage: node convert.mjs input.glb output.glb [max-texture-edge=512; 0=original]');
  const input = await realpath(resolve(inputArg)), output = resolve(outputArg);
  const previousOutput = await realpath(output).catch(() => output);
  requireValue(input !== previousOutput, 'Output resolves to the source file.');
  requireValue(input !== output, 'Source and derived output must be different files.');
  const maxEdge = Number(maxArg);
  requireValue(Number.isInteger(maxEdge) && [0, 512, 1024, 2048].includes(maxEdge), 'Invalid texture edge limit.');
  requireValue((await stat(input)).size <= INPUT_LIMIT, 'Input exceeds 64 MiB.');
  const bytes = await readFile(input);
  requireValue(bytes.length <= INPUT_LIMIT, 'Input exceeds 64 MiB.');
  const json = readHeader(bytes);
  // Reject ALL URIs, including data URIs, before NodeIO can resolve anything.
  for (const item of [...(json.buffers ?? []), ...(json.images ?? [])]) {
    requireValue(!item.uri, 'Only embedded buffer views are supported; external/data URIs are disabled.');
  }
  const supported = new Set(ALL_EXTENSIONS.map(e => e.EXTENSION_NAME));
  for (const extension of json.extensionsUsed ?? []) {
    requireValue(supported.has(extension), `Unknown extension ${extension}; refusing to silently discard it.`);
  }
  requireValue(!(json.animations?.length || json.skins?.length), 'Animated/skinned models are outside static preview scope.');
  requireValue((json.nodes?.length ?? 0) <= 65536 && (json.materials?.length ?? 0) <= 4096 && (json.images?.length ?? 0) <= 256, 'Node/material/image count exceeds preview budget.');
  validateRawPbrExtensions(json);
  let accessorBytes = 0;
  for (const accessor of json.accessors ?? []) {
    requireValue(Number.isSafeInteger(accessor.count) && accessor.count >= 0 && accessor.count <= 2_000_000, 'Invalid or oversized accessor.');
    accessorBytes += accessor.count * ({SCALAR:1,VEC2:2,VEC3:3,VEC4:4,MAT2:4,MAT3:9,MAT4:16}[accessor.type] ?? 16) * 4;
  }
  requireValue(accessorBytes <= DECODED_LIMIT, 'Declared decoded accessors exceed 128 MiB.');
  let meshoptBytes = 0;
  for (const buffer of json.buffers ?? []) requireValue(Number.isSafeInteger(buffer.byteLength) && buffer.byteLength <= DECODED_LIMIT, 'Invalid or oversized buffer.');
  for (const view of json.bufferViews ?? []) {
    const compressed = view.extensions?.EXT_meshopt_compression;
    if (compressed) {
      const size = compressed.count * compressed.byteStride;
      requireValue(Number.isSafeInteger(size) && size >= 0 && size <= DECODED_LIMIT, 'Oversized meshopt buffer view.');
      meshoptBytes += size;
    }
  }
  requireValue(meshoptBytes <= DECODED_LIMIT, 'Meshopt buffer total exceeds 128 MiB.');
  const io = new NodeIO().registerExtensions(ALL_EXTENSIONS).registerDependencies({
    'draco3d.decoder': await draco.createDecoderModule(),
    'meshopt.decoder': MeshoptDecoder,
  });
  await MeshoptDecoder.ready;
  const document = await io.readBinary(bytes);
  const root = document.getRoot();
  const originalMaterials=[...root.listMaterials()];
  requireValue(originalMaterials.length===(json.materials?.length ?? 0),'Material count changed during NodeIO read.');
  for (const extension of root.listExtensionsUsed()) {
    if (['KHR_draco_mesh_compression', 'EXT_meshopt_compression'].includes(extension.extensionName)) {
      note(`Decoded ${extension.extensionName} to ordinary glTF accessors.`);
      extension.dispose();
    }
  }
  await document.transform(dequantize());
  let triangles = 0, needsTangents = 0;
  for (const mesh of root.listMeshes()) for (const primitive of mesh.listPrimitives()) {
    requireValue(primitive.getMode() === 4, 'Only TRIANGLES primitives are supported.');
    requireValue(!primitive.listTargets().length, 'Morph targets are outside static preview scope.');
    triangles += (primitive.getIndices() ?? primitive.getAttribute('POSITION'))?.getCount() / 3;
    if (primitive.getMaterial()?.getNormalTexture() && !primitive.getAttribute('TANGENT')) {
      const info = primitive.getMaterial().getNormalTextureInfo();
      const uv = info.getExtension('KHR_texture_transform')?.getTexCoord() ?? info.getTexCoord();
      requireValue(primitive.getAttribute('NORMAL') && primitive.getAttribute(`TEXCOORD_${uv}`), 'Normal-mapped primitive lacks normal/UV attributes.');
      // Transform's tangent generator uses TextureInfo.texCoord; overrides need a deliberate adapter.
      requireValue(uv === info.getTexCoord(), 'Normal texture UV override requires explicit tangent handling.');
      needsTangents++;
    }
  }
  requireValue(Number.isFinite(triangles) && triangles <= 200_000, `Model has ${triangles} triangles; preview budget is 200000.`);
  if (needsTangents) {
    await document.transform(unweld(), tangents({ generateTangents }));
    note(`Generated MikkTSpace tangents (${needsTangents} normal-mapped primitives lacked them); triangle topology preserved.`);
  }
  const slots = [
    ['BaseColor', 'color'], ['Emissive', 'color'], ['Normal', 'normal'],
    ['MetallicRoughness', 'data'], ['Occlusion', 'data'],
  ];
  // Track the owner of each TextureInfo so extension bindings retain their
  // UV/sampler/transform metadata when a source is split by sampling purpose.
  const bindings = [];
  for (const material of root.listMaterials()) {
    for (const [slot, role] of slots) bindings.push({owner:material,slot,role});
    const specular = material.getExtension('KHR_materials_specular');
    if (specular) {
      bindings.push({owner:specular,slot:'Specular',role:'data'});
      bindings.push({owner:specular,slot:'SpecularColor',role:'color'});
    }
  }
  const textures = [...root.listTextures()];
  let plannedTexels = 0, decodedTexels = 0, variants = 0, resized = 0, webp = 0;
  for (const texture of textures) {
    const image = texture.getImage(), mime = texture.getMimeType();
    requireValue(image && ['image/png', 'image/jpeg', 'image/webp'].includes(mime), `Unsupported texture format ${mime}.`);
    const metadata = await sharp(image, {limitInputPixels:64 * 1024 * 1024, ignoreIcc:true}).metadata();
    requireValue(metadata.width && metadata.height && !metadata.pages, 'Invalid or animated texture.');
    const scale = maxEdge ? Math.min(1, maxEdge / Math.max(metadata.width, metadata.height)) : 1;
    const width = Math.max(1, Math.floor(metadata.width * scale)), height = Math.max(1, Math.floor(metadata.height * scale));
    requireValue(width <= 16384 && height <= 16384, "Texture dimensions exceed canonical 16384 limit.");
    if (scale<1 || mime==='image/webp') requireValue(metadata.depth==='uchar' && (!metadata.bitsPerSample || metadata.bitsPerSample===8), 'Non-8-bit texture conversion requires an explicit precision policy; original bytes are retained.');
    requireValue(width * height * 4 <= 16 * 1024 * 1024, 'Texture base exceeds the canonical 16 MiB decoded image limit.');
    const uses = new Map();
    for (const {owner,slot,role} of bindings) {
      if (owner[`get${slot}Texture`]() !== texture) continue;
      const info = owner[`get${slot}TextureInfo`]();
      const min = info.getMinFilter();
      // Canonical importer default: absent minFilter is linear, mip=None.
      const mip = min !== null && min >= 9984;
      // The formal packer has distinct mip/none keys. Count both when a role
      // has both consumers, while retaining a single encoded source image.
      let use = uses.get(role);
      if (!use) uses.set(role, use = {mips:new Set(), bindings:[]});
      if (slot !== 'Occlusion') use.mips.add(mip); use.bindings.push([owner, slot]);
    }
    const unknown = texture.getGraph().listParentEdges(texture).filter(e => e.getParent() !== root
      && !bindings.some(({owner,slot}) => e.getName() === slot[0].toLowerCase()+slot.slice(1)+'Texture'
        && owner === e.getParent()));
    requireValue(!unknown.length || scale === 1, 'Resizing an extension texture requires an explicit usage adapter.');
    if (!uses.size || unknown.length) uses.set('original', {mips:new Set([false]), bindings:[]});
    for (const [role, use] of uses) {
      // Normal and MR have separate formal keys, even though their box kernels agree.
      const roleTexels = [...use.mips].reduce((sum,mip) => sum + mipTexels(width,height,mip),0);
      plannedTexels += Math.max(width * height,roleTexels);
      decodedTexels += width * height;
    }
    requireValue(plannedTexels <= TEXEL_LIMIT && decodedTexels * 4 <= DECODED_LIMIT,
      'Texture usage variants and full mip chains exceed 6 Mi texels; choose a lower texture quality.');
    let raw;
    for (const [role, use] of uses) {
      const outputTexture = role === 'original' ? texture : texture.clone(); variants++;
      requireValue(variants <= 256, 'Texture usage variant count exceeds 256.');
      if (scale < 1 || mime === 'image/webp') {
        if (!raw) raw = await sharp(image, {limitInputPixels:64 * 1024 * 1024, ignoreIcc:true}).toColourspace('srgb').ensureAlpha().raw().toBuffer();
        const pixels = scale < 1 ? resizePixels(raw, metadata.width, metadata.height, width, height, role === 'color') : raw;
        const png = await sharp(pixels, {raw:{width,height,channels:4}}).png().toBuffer();
        outputTexture.setImage(png).setURI('').setMimeType('image/png');
        if (scale < 1) resized++;
        if (mime === 'image/webp') webp++;
      }
      for (const [material, slot] of use.bindings) material[`set${slot}Texture`](outputTexture);
      // Extension textures without resizing retain the original resource. Core
      // role clones must not leave an unused original image in the derived GLB.
    }
    if (!unknown.length && uses.get('original') === undefined) texture.dispose();
  }
  note(`Textures: ${webp} WebP→PNG variants, ${resized} usage-correct resized variants, ${variants} role variants; ${plannedTexels} full-mip texels.`);
  note(`Preview policy: max edge ${maxEdge || 'original'}; sRGB-linear area box for color, linear area box for normal/data/alpha; material factors and alpha modes unchanged.`);
  let actualBaseTexels = 0;
  requireValue(root.listTextures().length <= 256, 'Converted texture count exceeds 256.');
  for (const texture of root.listTextures()) {
    const size = await sharp(texture.getImage()).metadata();
    requireValue(size.width && size.height, 'Converted texture is invalid.');
    actualBaseTexels += size.width * size.height;
  }
  requireValue(actualBaseTexels * 4 <= DECODED_LIMIT && actualBaseTexels <= TEXEL_LIMIT, 'Converted texture base budget exceeded.');
  note(`Converted base texels: ${actualBaseTexels}; full-mip admission still includes the actual HDR.`);
  for (const extension of root.listExtensionsUsed()) if (extension.extensionName === 'EXT_texture_webp') extension.dispose();
  for (const mesh of root.listMeshes()) for (const primitive of mesh.listPrimitives()) {
    requireValue(!primitive.getMaterial()?.getNormalTexture() || primitive.getAttribute('TANGENT'), 'Tangent generation could not satisfy a normal-mapped primitive.');
  }
  const decoded = root.listAccessors().reduce((sum, accessor) => sum + (accessor.getArray()?.byteLength ?? 0), 0);
  requireValue(decoded <= DECODED_LIMIT, 'Decoded accessor budget exceeded.');
  await document.transform(unpartition());
  const encoded = await io.writeBinary(document);
  const result = restoreRawPbrNumbers(encoded,json,originalMaterials,root.listMaterials());
  requireValue(result.length <= OUTPUT_LIMIT, 'Derived GLB exceeds 64 MiB.');
  note(`Prepared ${triangles} triangles, ${root.listMaterials().length} materials, ${result.length} GLB bytes.`);
  await writeFile(`${output}.tmp`, result, {flag:'wx'});
  await rename(`${output}.tmp`, output);
  await writeFile(`${output}.diagnostics`, diagnostics.join('\n') + '\n');
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main().catch(error => { console.error(error.stack ?? String(error)); process.exitCode = 1; });
