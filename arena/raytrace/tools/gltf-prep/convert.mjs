#!/usr/bin/env node
// Local derived preview only. No URL reads, source writes, or material substitutions.
import { readFile, writeFile, rename, stat, realpath } from 'node:fs/promises';
import { resolve } from 'node:path';
import { NodeIO } from '@gltf-transform/core';
import { ALL_EXTENSIONS } from '@gltf-transform/extensions';
import { compressTexture, dequantize, tangents, unweld, unpartition } from '@gltf-transform/functions';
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
async function main() {
  const [inputArg, outputArg, maxArg = '512'] = process.argv.slice(2);
  requireValue(inputArg && outputArg, 'Usage: node convert.mjs input.glb output.glb [max-texture-edge=512; 0=original]');
  const input = await realpath(resolve(inputArg)), output = resolve(outputArg);
  const previousOutput = await realpath(output).catch(() => output);
  requireValue(input !== previousOutput, 'Output resolves to the source file.');
  requireValue(input !== output, 'Source and derived output must be different files.');
  const maxEdge = Number(maxArg);
  requireValue(Number.isInteger(maxEdge) && (maxEdge === 0 || (maxEdge >= 64 && maxEdge <= 2048)), 'Invalid texture edge limit.');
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
  const textures = root.listTextures();
  let prospectiveTexels = 0;
  const sizes = [];
  for (const texture of textures) {
    const image = texture.getImage();
    requireValue(image && ['image/png', 'image/jpeg', 'image/webp'].includes(texture.getMimeType()), `Unsupported texture format ${texture.getMimeType()}.`);
    const metadata = await sharp(image, { limitInputPixels: 64 * 1024 * 1024 }).metadata();
    requireValue(metadata.width && metadata.height && !metadata.pages, 'Invalid or animated texture.');
    const scale = maxEdge ? Math.min(1, maxEdge / Math.max(metadata.width, metadata.height)) : 1;
    sizes.push([metadata.width, metadata.height]);
    prospectiveTexels += Math.max(1, Math.floor(metadata.width * scale)) * Math.max(1, Math.floor(metadata.height * scale));
  }
  let effectiveEdge = maxEdge;
  if (prospectiveTexels > TEXEL_LIMIT) {
    requireValue(maxEdge !== 0, 'Original-resolution textures exceed 6 Mi texels; use preview downscaling.');
    effectiveEdge = maxEdge;
    const estimate = edge => sizes.reduce((sum, [w, h]) => {
      const scale = Math.min(1, edge / Math.max(w, h));
      return sum + Math.ceil(w * scale) * Math.ceil(h * scale);
    }, 0);
    while (effectiveEdge > 1 && estimate(effectiveEdge) > TEXEL_LIMIT) effectiveEdge--;
    note(`Texture budget reduces preview edge from ${maxEdge} to ${effectiveEdge}px (6 Mi total texels).`);
  }
  let texels = 0, resized = 0, webp = 0;
  for (const [index, texture] of textures.entries()) {
    const wasWebp = texture.getMimeType() === 'image/webp';
    const [width, height] = sizes[index];
    const resize = effectiveEdge && Math.max(width, height) > effectiveEdge;
    if (wasWebp || resize) {
      await compressTexture(texture, { encoder: sharp, targetFormat: 'png', ...(effectiveEdge ? {resize:[effectiveEdge, effectiveEdge]} : {}), effort: 10, limitInputPixels: true });
      // MIME and extension must agree when NodeIO serializes embedded images.
      texture.setURI('').setMimeType('image/png');
      if (wasWebp) webp++;
      if (resize) resized++;
    }
    const metadata = await sharp(texture.getImage()).metadata();
    texels += metadata.width * metadata.height;
  }
  requireValue(texels <= TEXEL_LIMIT, `Converted texture total ${texels} exceeds 6 Mi texels.`);
  for (const extension of root.listExtensionsUsed()) if (extension.extensionName === 'EXT_texture_webp') extension.dispose();
  note(`Textures: ${webp} WebP→PNG, ${resized} resized, ${texels} texels; material slots retain sRGB/base-color and linear/data semantics.`);
  note(`Preview policy: max edge ${maxEdge || 'original'}; material alpha modes and PBR factors are unchanged.`);
  for (const mesh of root.listMeshes()) for (const primitive of mesh.listPrimitives()) {
    requireValue(!primitive.getMaterial()?.getNormalTexture() || primitive.getAttribute('TANGENT'), 'Tangent generation could not satisfy a normal-mapped primitive.');
  }
  const decoded = root.listAccessors().reduce((sum, accessor) => sum + (accessor.getArray()?.byteLength ?? 0), 0);
  requireValue(decoded <= DECODED_LIMIT, 'Decoded accessor budget exceeded.');
  await document.transform(unpartition());
  const result = await io.writeBinary(document);
  requireValue(result.length <= OUTPUT_LIMIT, 'Derived GLB exceeds 64 MiB.');
  note(`Prepared ${triangles} triangles, ${root.listMaterials().length} materials, ${result.length} GLB bytes.`);
  await writeFile(`${output}.tmp`, result, {flag:'wx'});
  await rename(`${output}.tmp`, output);
  await writeFile(`${output}.diagnostics`, diagnostics.join('\n') + '\n');
}
main().catch(error => { console.error(error.stack ?? String(error)); process.exitCode = 1; });
