import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { Document, NodeIO } from '@gltf-transform/core';
import { ALL_EXTENSIONS, KHRTextureTransform, KHRMaterialsSpecular } from '@gltf-transform/extensions';
import sharp from 'sharp';
import { resizePixels } from './convert.mjs';
const io = () => new NodeIO().registerExtensions(ALL_EXTENSIONS);
function convert(input, output, edge) {
  return spawnSync(process.execPath, [fileURLToPath(new URL('./convert.mjs', import.meta.url)), input, output, String(edge)], {encoding:'utf8', timeout:120000});
}
async function fixture(width, height, extension=false) {
  const doc = new Document(), buffer = doc.createBuffer();
  const pixels = Buffer.alloc(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    pixels[i*4] = pixels[i*4+1] = pixels[i*4+2] = i % width % 2 ? 255 : 0;
    pixels[i*4+3] = i % width % 2 ? 255 : 0;
  }
  const image = await sharp(pixels, {raw:{width,height,channels:4}}).png().toBuffer();
  const texture = doc.createTexture('shared').setImage(image).setMimeType('image/png');
  const material = doc.createMaterial('mixed').setBaseColorTexture(texture).setEmissiveTexture(texture)
    .setNormalTexture(texture).setMetallicRoughnessTexture(texture).setOcclusionTexture(texture)
    .setAlphaMode('BLEND').setNormalScale(0.7).setOcclusionStrength(0.3)
    .setBaseColorFactor([0.8, 0.6, 0.4, 0.2]).setEmissiveFactor([0.3, 0.2, 0.1]);
  const transform = doc.createExtension(KHRTextureTransform).createTransform().setOffset([0.25,0.5]).setScale([2,3]).setRotation(0.7);
  material.getBaseColorTextureInfo().setTexCoord(1).setMinFilter(9728).setMagFilter(9729).setWrapS(33071).setWrapT(33648).setExtension('KHR_texture_transform', transform);
  material.getNormalTextureInfo().setMinFilter(9987).setTexCoord(0);
  if (extension) material.setExtension('KHR_materials_specular', doc.createExtension(KHRMaterialsSpecular).createSpecular().setSpecularColorTexture(texture));
  const accessor = (type, array) => doc.createAccessor().setType(type).setArray(array).setBuffer(buffer);
  const primitive = doc.createPrimitive().setMaterial(material)
    .setAttribute('POSITION', accessor('VEC3', new Float32Array([-1,-1,0,1,-1,0,0,1,0])))
    .setAttribute('NORMAL', accessor('VEC3', new Float32Array([0,0,1,0,0,1,0,0,1])))
    .setAttribute('TANGENT', accessor('VEC4', new Float32Array([1,0,0,1,1,0,0,1,1,0,0,1])))
    .setAttribute('TEXCOORD_0', accessor('VEC2', new Float32Array([0,0,1,0,0.5,1])))
    .setAttribute('TEXCOORD_1', accessor('VEC2', new Float32Array([0,0,1,0,0.5,1])));
  const scene = doc.createScene().addChild(doc.createNode().setMesh(doc.createMesh().addPrimitive(primitive)));
  scene.addChild(doc.createNode('Camera').setTranslation([0,0,3]).setCamera(doc.createCamera().setType('perspective').setYFov(0.8).setZNear(0.1).setZFar(20)));
  return {bytes:await io().writeBinary(doc), image, doc};
}
test('linear color and alpha/data box, including odd edge and encoded normal mean', () => {
  const source = Buffer.from([0,0,0,0,255,255,255,255]);
  assert.deepEqual([...resizePixels(source,2,1,1,1,true)], [188,188,188,128]);
  assert.deepEqual([...resizePixels(source,2,1,1,1,false)], [128,128,128,128]);
  assert.deepEqual([...resizePixels(Buffer.from([0,0,0,0,0,0,0,0,255,255,255,255]),3,1,1,1,false)], [85,85,85,85]);
  assert.deepEqual([...resizePixels(Buffer.from([255,128,128,255,0,128,128,255]),2,1,1,1,false)], [128,128,128,255]);
});
test('all qualities split mixed slots and preserve TextureInfo, factors, source and original encoding', async () => {
  const dir = await mkdtemp(join(tmpdir(),'cell-rt3d-convert-'));
  try {
    const input = join(dir,'source.glb'), {bytes,image} = await fixture(1025,4);
    await writeFile(input, bytes);
    for (const edge of [512,1024,2048,0]) {
      const output = join(dir,`${edge}.glb`), result = convert(input,output,edge);
      assert.equal(result.status,0,result.stderr);
      const doc = await io().readBinary(await readFile(output)), material = doc.getRoot().listMaterials()[0];
      assert.equal(doc.getRoot().listTextures().length,3);
      assert.equal(material.getBaseColorTexture(),material.getEmissiveTexture());
      assert.equal(material.getMetallicRoughnessTexture(),material.getOcclusionTexture());
      assert.notEqual(material.getNormalTexture(),material.getBaseColorTexture());
      assert.notEqual(material.getNormalTexture(),material.getMetallicRoughnessTexture());
      assert.equal(material.getAlphaMode(),'BLEND');
      assert.equal(material.getNormalScale(),0.7);
      assert.deepEqual(material.getBaseColorFactor(),[0.8,0.6,0.4,0.2]);
      const info = material.getBaseColorTextureInfo();
      assert.equal(info.getTexCoord(),1); assert.equal(info.getMinFilter(),9728); assert.equal(info.getMagFilter(),9729);
      assert.equal(info.getWrapS(),33071); assert.equal(info.getWrapT(),33648);
      assert.deepEqual(info.getExtension('KHR_texture_transform').getOffset(),[0.25,0.5]);
      for (const texture of doc.getRoot().listTextures()) {
        const size = await sharp(texture.getImage()).metadata();
        assert.equal(size.width,edge === 512 ? 512 : edge === 1024 ? 1024 : 1025);
        assert.equal(size.height,edge === 512 ? 1 : edge === 1024 ? 3 : 4);
        if (edge === 0 || edge === 2048) assert.deepEqual(Buffer.from(texture.getImage()),image);
      }
      if (edge === 512) {
        const color = await sharp(material.getBaseColorTexture().getImage()).ensureAlpha().raw().toBuffer();
        const data = await sharp(material.getMetallicRoughnessTexture().getImage()).ensureAlpha().raw().toBuffer();
        assert.ok(color[0] >= 187 && color[0] <= 189); assert.ok(data[0] >= 127 && data[0] <= 129);
        assert.equal(color[3],data[3]);
      }
      assert.deepEqual(await readFile(input),Buffer.from(bytes));
    }
    assert.notEqual(convert(input,join(dir,'invalid.glb'),768).status,0);
  } finally { await rm(dir,{recursive:true,force:true}); }
});
test('full role/mip budget rejects instead of silent downgrade, and extension refs survive or reject', async () => {
  const dir = await mkdtemp(join(tmpdir(),'cell-rt3d-budget-'));
  try {
    const big = join(dir,'big.glb'); await writeFile(big,(await fixture(2048,2048)).bytes);
    const rejected = convert(big,join(dir,'full.glb'),0);
    assert.notEqual(rejected.status,0); assert.match(rejected.stderr,/full mip chains exceed/);
    assert.equal(convert(big,join(dir,'preview.glb'),512).status,0);
    const defaultSampler = await fixture(2048,2048);
    defaultSampler.doc.getRoot().listMaterials()[0].setNormalTexture(null).setMetallicRoughnessTexture(null).setOcclusionTexture(null);
    const noMip = join(dir,'default-min-filter.glb');
    await writeFile(noMip,await io().writeBinary(defaultSampler.doc));
    const accepted = convert(noMip,join(dir,'no-mip-original.glb'),0);
    assert.equal(accepted.status,0,accepted.stderr);
    assert.match(accepted.stdout,/4194304 full-mip texels/);
    const source = join(dir,'extended.glb'); await writeFile(source,(await fixture(1025,4,true)).bytes);
    const resized = convert(source,join(dir,'resized.glb'),512);
    assert.notEqual(resized.status,0); assert.match(resized.stderr,/explicit usage adapter/);
    const original = join(dir,'original.glb'); assert.equal(convert(source,original,0).status,0);
    const doc = await io().readBinary(await readFile(original));
    assert.ok(doc.getRoot().listMaterials()[0].getExtension('KHR_materials_specular').getSpecularColorTexture());
  } finally { await rm(dir,{recursive:true,force:true}); }
});
