import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { Document, NodeIO } from '@gltf-transform/core';
import { ALL_EXTENSIONS, KHRTextureTransform, KHRMaterialsSpecular, KHRMaterialsIOR, KHRMaterialsClearcoat } from '@gltf-transform/extensions';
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
  if (extension) {
    const specular = doc.createExtension(KHRMaterialsSpecular).createSpecular()
      .setSpecularFactor(0.12345678901234567).setSpecularColorFactor([2.123456789012345,0.25,0])
      .setSpecularTexture(texture).setSpecularColorTexture(texture);
    material.setExtension('KHR_materials_specular', specular);
    material.setExtension('KHR_materials_ior',doc.createExtension(KHRMaterialsIOR).createIOR().setIOR(2.123456789012345));
    specular.getSpecularTextureInfo().setTexCoord(1).setMinFilter(9987).setMagFilter(9728).setWrapS(33648).setWrapT(33071)
      .setExtension('KHR_texture_transform',transform.clone().setRotation(-0.4));
    specular.getSpecularColorTextureInfo().setTexCoord(0).setMinFilter(9728).setMagFilter(9729)
      .setExtension('KHR_texture_transform',transform.clone().setOffset([-0.5,0.75]));
  }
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
    const input = join(dir,'source.glb'), {bytes,image} = await fixture(1025,4,true);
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
      const specular = material.getExtension('KHR_materials_specular');
      assert.equal(specular.getSpecularTexture(),material.getMetallicRoughnessTexture());
      assert.equal(specular.getSpecularColorTexture(),material.getBaseColorTexture());
      assert.equal(specular.getSpecularFactor(),0.12345678901234567);
      assert.deepEqual(specular.getSpecularColorFactor(),[2.123456789012345,0.25,0]);
      assert.equal(material.getExtension('KHR_materials_ior').getIOR(),2.123456789012345);
      const weightInfo=specular.getSpecularTextureInfo(),colorInfo=specular.getSpecularColorTextureInfo();
      assert.equal(weightInfo.getTexCoord(),1);assert.equal(weightInfo.getMinFilter(),9987);assert.equal(weightInfo.getMagFilter(),9728);
      assert.equal(weightInfo.getWrapS(),33648);assert.equal(weightInfo.getWrapT(),33071);
      assert.equal(weightInfo.getExtension('KHR_texture_transform').getRotation(),-0.4);
      assert.equal(colorInfo.getTexCoord(),0);assert.equal(colorInfo.getMinFilter(),9728);
      assert.deepEqual(colorInfo.getExtension('KHR_texture_transform').getOffset(),[-0.5,0.75]);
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
    const unknown = await fixture(1025,4,true);
    const unknownMaterial=unknown.doc.getRoot().listMaterials()[0];
    unknownMaterial.setExtension('KHR_materials_clearcoat',unknown.doc.createExtension(KHRMaterialsClearcoat).createClearcoat().setClearcoatTexture(unknownMaterial.getBaseColorTexture()));
    const source = join(dir,'extended.glb'); await writeFile(source,await io().writeBinary(unknown.doc));
    const resized = convert(source,join(dir,'resized.glb'),512);
    assert.notEqual(resized.status,0); assert.match(resized.stderr,/explicit usage adapter/);
    const original = join(dir,'original.glb'); assert.equal(convert(source,original,0).status,0);
    const doc = await io().readBinary(await readFile(original));
    assert.ok(doc.getRoot().listMaterials()[0].getExtension('KHR_materials_specular').getSpecularColorTexture());
  } finally { await rm(dir,{recursive:true,force:true}); }
});

// Alter the encoded source JSON after the SDK has written geometry. The values
// under test therefore reach the converter unchanged by the SDK's writer.
function rawJson(bytes) {const b=Buffer.from(bytes);return JSON.parse(b.toString('utf8',20,20+b.readUInt32LE(12)));}
function rawGlb(json, bin) {
  const text=Buffer.from(JSON.stringify(json,(_key,value)=>Object.is(value,-0)?JSON.rawJSON('-0'):value));
  const jsonSize=Math.ceil(text.length/4)*4,binSize=Math.ceil(bin.length/4)*4;
  const result=Buffer.alloc(28+jsonSize+binSize);result.write('glTF');result.writeUInt32LE(2,4);result.writeUInt32LE(result.length,8);
  result.writeUInt32LE(jsonSize,12);result.writeUInt32LE(0x4e4f534a,16);result.fill(0x20,20,20+jsonSize);text.copy(result,20);
  result.writeUInt32LE(binSize,20+jsonSize);result.writeUInt32LE(0x004e4942,24+jsonSize);bin.copy(result,28+jsonSize);return result;
}
function patchRaw(bytes, change) {
  const b=Buffer.from(bytes),json=rawJson(b),binStart=20+b.readUInt32LE(12);
  const bin=Buffer.from(b.subarray(binStart+8,binStart+8+b.readUInt32LE(binStart)));
  change(json);return rawGlb(json,bin);
}
function crc32(bytes) {let crc=0xffffffff;for(const b of bytes){crc^=b;for(let i=0;i<8;i++)crc=(crc>>>1)^((crc&1)?0xedb88320:0);}return (crc^0xffffffff)>>>0;}
async function png16(width,height) {
  const {deflateSync}=await import('node:zlib');
  const chunk=(name,bytes)=>{const tag=Buffer.from(name),out=Buffer.alloc(bytes.length+12);out.writeUInt32BE(bytes.length);tag.copy(out,4);bytes.copy(out,8);out.writeUInt32BE(crc32(Buffer.concat([tag,bytes])),8+bytes.length);return out;};
  const header=Buffer.alloc(13);header.writeUInt32BE(width,0);header.writeUInt32BE(height,4);header[8]=16;header[9]=6;
  const rows=Buffer.alloc(height*(1+width*8));for(let y=0;y<height;y++)for(let x=0;x<width;x++)for(let c=0;c<4;c++)rows.writeUInt16BE([0x8001,0x4003,0xc005,0x8007][c],y*(1+width*8)+1+x*8+c*2);
  return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]),chunk('IHDR',header),chunk('IDAT',deflateSync(rows)),chunk('IEND',Buffer.alloc(0))]);
}
function replaceImage(bytes,image,slot) {
  const b=Buffer.from(bytes),json=rawJson(b),start=20+b.readUInt32LE(12);const old=b.subarray(start+8,start+8+b.readUInt32LE(start));
  const bin=Buffer.concat([old,image]);json.buffers[0].byteLength=bin.length;
  const view=json.bufferViews.length;json.bufferViews.push({buffer:0,byteOffset:old.length,byteLength:image.length});json.images[0]={bufferView:view,mimeType:'image/png'};
  const m=json.materials[0];delete m.normalTexture;delete m.occlusionTexture;delete m.emissiveTexture;delete m.pbrMetallicRoughness.baseColorTexture;delete m.pbrMetallicRoughness.metallicRoughnessTexture;
  m.extensions.KHR_materials_specular={[slot]:{index:0}};
  return rawGlb(json,bin);
}

test('raw near-default f64 factors and transformed UV override survive every quality exactly', async()=>{
  const dir=await mkdtemp(join(tmpdir(),'cell-rt6-raw-f64-'));
  try {
    const original=patchRaw((await fixture(1025,4,true)).bytes,json=>{
      const ex=json.materials[0].extensions;ex.KHR_materials_ior.ior=1.5000000000000002;
      ex.KHR_materials_specular.specularFactor=0.9999999999999999;
      ex.KHR_materials_specular.specularColorFactor=[1.000001,1.0000000000000002,1];
      const info=ex.KHR_materials_specular.specularColorTexture;
      info.texCoord=3;info.extensions.KHR_texture_transform={offset:[0.000001,-0],scale:[1.000001,1],rotation:0.000001,texCoord:1};
    });
    const source=rawJson(original).materials[0].extensions;assert.equal(source.KHR_materials_specular.specularColorFactor[0],1.000001);
    const input=join(dir,'raw.glb');await writeFile(input,original);
    for(const edge of [512,1024,2048,0]) {
      const output=join(dir,`${edge}.glb`),r=convert(input,output,edge);assert.equal(r.status,0,r.stderr);
      const json=rawJson(await readFile(output)),result=json.materials[0].extensions;
      assert.equal(result.KHR_materials_ior.ior,source.KHR_materials_ior.ior);
      assert.equal(result.KHR_materials_specular.specularFactor,source.KHR_materials_specular.specularFactor);
      assert.deepEqual(result.KHR_materials_specular.specularColorFactor,source.KHR_materials_specular.specularColorFactor);
      const {index,...info}=result.KHR_materials_specular.specularColorTexture;
      const {index:sourceIndex,...expected}=source.KHR_materials_specular.specularColorTexture;
      assert.deepEqual(info,expected);assert.ok(index>=0 && index<json.textures.length);
      assert.ok(Object.is(info.extensions.KHR_texture_transform.offset[1],-0));
      const parsed=await io().readBinary(await readFile(output));const m=parsed.getRoot().listMaterials()[0];
      assert.equal(m.getExtension('KHR_materials_specular').getSpecularColorTexture(),m.getBaseColorTexture());
    }
    assert.deepEqual(await readFile(input),original);
  } finally {await rm(dir,{recursive:true,force:true});}
});

test('raw extension unknown members, invalid numbers/shapes and invalid effective UV reject before sanitize', async()=>{
  const dir=await mkdtemp(join(tmpdir(),'cell-rt6-invalid-raw-'));
  try {
    const base=(await fixture(2,2,true)).bytes;
    const changes=[
      ex=>ex.KHR_materials_ior.future=1,
      ex=>ex.KHR_materials_ior=null,
      ex=>ex.KHR_materials_ior.ior=0.5,
      ex=>ex.KHR_materials_specular.specularFactor=1.1,
      ex=>ex.KHR_materials_specular.specularColorFactor=[1,1],
      ex=>ex.KHR_materials_specular.specularColorFactor=[-1,1,1],
      ex=>ex.KHR_materials_specular.future=1,
      ex=>ex.KHR_materials_specular.specularTexture.future=1,
      ex=>ex.KHR_materials_specular.specularTexture.index=999,
      ex=>ex.KHR_materials_specular.specularTexture.extensions.KHR_texture_transform.future=1,
      ex=>ex.KHR_materials_specular.specularTexture.extensions.KHR_texture_transform.texCoord=4,
      ex=>ex.KHR_materials_specular.extensions={KHR_materials_ior:{ior:1.5}},
    ];
    for(const [i,change] of changes.entries()) {
      const bytes=patchRaw(base,j=>change(j.materials[0].extensions));const input=join(dir,`${i}.glb`),output=join(dir,`${i}-out.glb`);await writeFile(input,bytes);
      const result=convert(input,output,0);assert.notEqual(result.status,0,`case ${i}`);assert.match(result.stderr,/Unsupported|must|outside|bounds|IOR/,`case ${i}`);
      assert.deepEqual(await readFile(input),bytes);await assert.rejects(readFile(output));
    }
    // A legal base UV can be outside the sampled profile when an explicit valid override replaces it.
    const legal=patchRaw(base,j=>{const info=j.materials[0].extensions.KHR_materials_specular.specularTexture;info.texCoord=9;info.extensions.KHR_texture_transform.texCoord=1;});
    const input=join(dir,'override.glb');await writeFile(input,legal);const out=join(dir,'override-out.glb');const r=convert(input,out,0);assert.equal(r.status,0,r.stderr);
    assert.equal(rawJson(await readFile(out)).materials[0].extensions.KHR_materials_specular.specularTexture.extensions.KHR_texture_transform.texCoord,1);
  } finally {await rm(dir,{recursive:true,force:true});}
});

test('specular-only 16-bit PNG cannot silently become RGBA8 and original encoding survives no resize',async()=>{
  const dir=await mkdtemp(join(tmpdir(),'cell-rt6-png16-'));
  try {
    const image=await png16(1025,4);assert.equal((await sharp(image).metadata()).bitsPerSample,16);
    for(const slot of ['specularTexture','specularColorTexture']) {
      const bytes=replaceImage((await fixture(2,2,true)).bytes,image,slot),input=join(dir,`${slot}.glb`);await writeFile(input,bytes);
      for(const edge of [512,1024]) {const out=join(dir,`${slot}-${edge}.glb`);const r=convert(input,out,edge);assert.notEqual(r.status,0);assert.match(r.stderr,/Non-8-bit.*precision policy/);await assert.rejects(readFile(out));}
      for(const edge of [2048,0]) {
        const out=join(dir,`${slot}-${edge}.glb`),r=convert(input,out,edge);assert.equal(r.status,0,r.stderr);
        const doc=await io().readBinary(await readFile(out)),images=doc.getRoot().listTextures();assert.equal(images.length,1);assert.deepEqual(Buffer.from(images[0].getImage()),image);assert.equal((await sharp(images[0].getImage()).metadata()).bitsPerSample,16);
        if(process.env.CELL_RT6_RAW_FIXTURE_OUTPUT) {
          const {mkdir,copyFile}=await import('node:fs/promises');await mkdir(process.env.CELL_RT6_RAW_FIXTURE_OUTPUT,{recursive:true});await copyFile(out,join(process.env.CELL_RT6_RAW_FIXTURE_OUTPUT,`${slot}-${edge}.glb`));
        }
      }
      assert.deepEqual(await readFile(input),bytes);
    }
  } finally {await rm(dir,{recursive:true,force:true});}
});

test('emissive strength and raw HDR factors survive near defaults, zero and required declarations', async()=>{
  const dir=await mkdtemp(join(tmpdir(),'cell-v05a-emissive-'));
  try {
    const base=(await fixture(1025,4)).bytes;
    for(const [i,strength] of [12048.2,1.0000000000000002,0,1e100].entries()) {
      const original=patchRaw(base,j=>{
        j.extensionsUsed ??= [];j.extensionsUsed.push('KHR_materials_emissive_strength');
        j.extensionsRequired=['KHR_materials_emissive_strength'];
        j.materials[0].extensions ??= {};
        j.materials[0].extensions.KHR_materials_emissive_strength={emissiveStrength:strength};
        j.materials[0].emissiveFactor=[1e-12,-0,0.7142842914294251];
      });
      const input=join(dir,`${i}.glb`);await writeFile(input,original);
      for(const edge of [512,0]) {
        const out=join(dir,`${i}-${edge}.glb`),result=convert(input,out,edge);assert.equal(result.status,0,result.stderr);
        const json=rawJson(await readFile(out));assert.equal(json.materials[0].extensions.KHR_materials_emissive_strength.emissiveStrength,strength);
        assert.deepEqual(json.materials[0].emissiveFactor,[1e-12,-0,0.7142842914294251]);
        assert.ok(json.extensionsUsed.includes('KHR_materials_emissive_strength'));
        assert.ok(json.extensionsRequired.includes('KHR_materials_emissive_strength'));
        const doc=await io().readBinary(await readFile(out)),m=doc.getRoot().listMaterials()[0];
        assert.equal(m.getEmissiveTexture(),m.getBaseColorTexture());
      }
      assert.deepEqual(await readFile(input),original);
    }
    const original=patchRaw(base,j=>{
      j.extensionsUsed ??= [];j.extensionsUsed.push('KHR_materials_emissive_strength');j.extensionsRequired=['KHR_materials_emissive_strength'];
      j.materials[0].extensions ??= {};j.materials[0].extensions.KHR_materials_emissive_strength={};j.materials[0].emissiveFactor=[4,0.5,0.25];
    });
    const input=join(dir,'default.glb'),out=join(dir,'default-out.glb');await writeFile(input,original);const result=convert(input,out,0);assert.equal(result.status,0,result.stderr);
    const derived=rawJson(await readFile(out));assert.ok(derived.materials[0].extensions.KHR_materials_emissive_strength);
    assert.deepEqual(derived.materials[0].emissiveFactor,[4,0.5,0.25]);assert.ok(derived.extensionsRequired.includes('KHR_materials_emissive_strength'));
  } finally {await rm(dir,{recursive:true,force:true});}
});

test('emissive strength invalid shape/field/range/product and unlit fail before SDK sanitize', async()=>{
  const dir=await mkdtemp(join(tmpdir(),'cell-v05a-invalid-emissive-'));
  try {
    const base=patchRaw((await fixture(2,2)).bytes,j=>{
      j.extensionsUsed ??= [];j.extensionsUsed.push('KHR_materials_emissive_strength');j.extensionsRequired=['KHR_materials_emissive_strength'];
      j.materials[0].extensions ??= {};j.materials[0].extensions.KHR_materials_emissive_strength={emissiveStrength:2};
    });
    const mutations=[
      j=>j.materials[0].extensions.KHR_materials_emissive_strength=null,
      j=>j.materials[0].extensions.KHR_materials_emissive_strength=[],
      j=>j.materials[0].extensions.KHR_materials_emissive_strength.future=1,
      j=>j.materials[0].extensions.KHR_materials_emissive_strength.emissiveStrength=-1,
      j=>j.materials[0].extensions.KHR_materials_emissive_strength.emissiveStrength='2',
      j=>j.materials[0].emissiveFactor=[1,1],
      j=>j.materials[0].emissiveFactor=[-1,1,1],
      j=>j.materials[0].emissiveFactor=[Number.MAX_VALUE,1,1],
      j=>{j.materials[0].emissiveFactor=[1e-300,0,0];j.materials[0].extensions.KHR_materials_emissive_strength.emissiveStrength=1e-300;},
      j=>{j.extensionsUsed.push('KHR_materials_unlit');j.materials[0].extensions.KHR_materials_unlit={};},
    ];
    for(const [i,mutation] of mutations.entries()) {
      const bytes=patchRaw(base,mutation),input=join(dir,`${i}.glb`),out=join(dir,`${i}-out.glb`);await writeFile(input,bytes);
      const result=convert(input,out,0);assert.notEqual(result.status,0);assert.match(result.stderr,/must|Unsupported|overflow|underflow|incompatible/);
      assert.deepEqual(await readFile(input),bytes);await assert.rejects(readFile(out));
    }
  } finally {await rm(dir,{recursive:true,force:true});}
});

test('emissive strength preservation does not remove transmission or volume payloads', async()=>{
  const dir=await mkdtemp(join(tmpdir(),'cell-v05a-other-extensions-'));
  try {
    const original=patchRaw((await fixture(2,2)).bytes,j=>{
      j.extensionsUsed ??= [];j.extensionsUsed.push('KHR_materials_emissive_strength','KHR_materials_transmission','KHR_materials_volume');
      j.materials[0].extensions ??= {};
      j.materials[0].extensions.KHR_materials_emissive_strength={emissiveStrength:523.258};
      j.materials[0].extensions.KHR_materials_transmission={transmissionFactor:1};
      j.materials[0].extensions.KHR_materials_volume={};
    });
    const input=join(dir,'source.glb'),out=join(dir,'derived.glb');await writeFile(input,original);
    const result=convert(input,out,0);assert.equal(result.status,0,result.stderr);
    const derived=rawJson(await readFile(out));
    assert.equal(derived.materials[0].extensions.KHR_materials_emissive_strength.emissiveStrength,523.258);
    assert.equal(derived.materials[0].extensions.KHR_materials_transmission.transmissionFactor,1);
    assert.ok(derived.materials[0].extensions.KHR_materials_volume);
    assert.ok(derived.extensionsUsed.includes('KHR_materials_transmission'));
    assert.ok(derived.extensionsUsed.includes('KHR_materials_volume'));
    assert.deepEqual(await readFile(input),original);
  } finally {await rm(dir,{recursive:true,force:true});}
});
