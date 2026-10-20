// Runs the production browser transport entry points with Node's real streams.
// No npm packages or alternative protocol implementation are used.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { File as NodeFile } from 'node:buffer';

globalThis.document = { baseURI: 'https://cell.test/player/', getElementById: () => null };
if (!globalThis.File) globalThis.File = NodeFile;
const source = await readFile(new URL('./bridge.js', import.meta.url), 'utf8');
const { readPackageUrl, readPackageFile } = await import(`data:text/javascript;base64,${Buffer.from(source).toString('base64')}`);
const url = 'lesson.cellapp';
function setup(t, fetcher) {
  const original = globalThis.fetch;
  globalThis.fetch = fetcher;
  t.after(() => { globalThis.fetch = original; });
  return new AbortController();
}
function partial(bytes, contentRange, etag = '"release-a"', extra = {}) {
  return new Response(Uint8Array.from(bytes), { status: 206, headers: { 'Content-Range': contentRange, ...(etag ? { ETag: etag } : {}), ...extra } });
}
function unreadBody(onCancel) {
  return new ReadableStream({ start(controller) { controller.enqueue(Uint8Array.of(1)); }, cancel: onCancel });
}

test('200 fallback reads one bounded immutable response', async t => {
  let count = 0;
  const abort = setup(t, async (actual, options) => {
    count++;
    assert.equal(String(actual), 'https://cell.test/player/lesson.cellapp');
    assert.equal(options.headers.Range, 'bytes=0-0');
    return new Response(Uint8Array.of(1, 2, 3), { headers: { 'Content-Length': '3' } });
  });
  assert.deepEqual(await readPackageUrl(url, abort.signal, 8, 0), Uint8Array.of(1, 2, 3));
  assert.equal(count, 1);
});

test('206 pins strong ETag, exact byte range and total', async t => {
  let count = 0;
  const abort = setup(t, async (_url, options) => {
    if (count++ === 0) return partial([1], 'bytes 0-0/4');
    assert.equal(options.headers.Range, 'bytes=1-3');
    assert.equal(options.headers['If-Match'], '"release-a"');
    return partial([2, 3, 4], 'bytes 1-3/4');
  });
  assert.deepEqual(await readPackageUrl(url, abort.signal, 8, 0), Uint8Array.of(1, 2, 3, 4));
  assert.equal(count, 2);
});

for (const etag of [null, 'W/"weak"']) {
  test(`206 without strong ETag (${etag}) refetches one whole version`, async t => {
    let count = 0;
    const abort = setup(t, async (_url, options) => {
      if (count++ === 0) return partial([1], 'bytes 0-0/4', etag);
      assert.equal(options.headers, undefined);
      // A new response version is allowed because the prefix is discarded.
      return new Response(Uint8Array.of(9, 8, 7));
    });
    assert.deepEqual(await readPackageUrl(url, abort.signal, 8, 0), Uint8Array.of(9, 8, 7));
  });
}

test('wrong Content-Range rejects and cancels its unread response body', async t => {
  let cancelled = false;
  const abort = setup(t, async () => new Response(unreadBody(() => { cancelled = true; }), { status: 206, headers: { 'Content-Range': 'bytes 1-1/4' } }));
  await assert.rejects(readPackageUrl(url, abort.signal, 8, 0), /范围或总长度/);
  assert.equal(cancelled, true);
});

test('encoded response rejects and cancels before consuming its body', async t => {
  let cancelled = false;
  const abort = setup(t, async () => new Response(unreadBody(() => { cancelled = true; }), { headers: { 'Content-Encoding': 'gzip' } }));
  await assert.rejects(readPackageUrl(url, abort.signal, 8, 0), /Content-Encoding/);
  assert.equal(cancelled, true);
});

test('changed ETag rejects the continuation and cancels unread bytes', async t => {
  let count = 0;
  let cancelled = false;
  const abort = setup(t, async () => count++ === 0
    ? partial([1], 'bytes 0-0/4')
    : new Response(unreadBody(() => { cancelled = true; }), { status: 206, headers: { 'Content-Range': 'bytes 1-3/4', ETag: '"release-b"' } }));
  await assert.rejects(readPackageUrl(url, abort.signal, 8, 0), /ETag发生变化/);
  assert.equal(cancelled, true);
});

test('206 changed total is rejected', async t => {
  let count = 0;
  const abort = setup(t, async () => count++ === 0 ? partial([1], 'bytes 0-0/4') : partial([2, 3, 4], 'bytes 1-3/5'));
  await assert.rejects(readPackageUrl(url, abort.signal, 8, 0), /范围或总长度/);
});

test('oversized Content-Length is rejected without reading the body', async t => {
  let cancelled = false;
  const abort = setup(t, async () => new Response(unreadBody(() => { cancelled = true; }), { headers: { 'Content-Length': '999' } }));
  await assert.rejects(readPackageUrl(url, abort.signal, 8, 0), /超过/);
  assert.equal(cancelled, true);
});

test('actual streamed size is bounded even without Content-Length', async t => {
  let cancelled = false;
  const stream = new ReadableStream({
    pull(controller) { controller.enqueue(Uint8Array.of(1, 2, 3)); },
    cancel() { cancelled = true; },
  });
  const abort = setup(t, async () => new Response(stream));
  await assert.rejects(readPackageUrl(url, abort.signal, 4, 0), /超过/);
  assert.equal(cancelled, true);
});

test('short full response is rejected', async t => {
  const abort = setup(t, async () => new Response(Uint8Array.of(1, 2), { headers: { 'Content-Length': '3' } }));
  await assert.rejects(readPackageUrl(url, abort.signal, 8, 0), /长度/);
});

test('Abort cancels an in-progress reader and rejects late continuation', async t => {
  let readerEntered;
  const entered = new Promise(resolve => { readerEntered = resolve; });
  let cancelled = false;
  const stream = new ReadableStream({ pull() { readerEntered(); }, cancel() { cancelled = true; } });
  const abort = setup(t, async () => new Response(stream));
  const pending = readPackageUrl(url, abort.signal, 8, 0);
  await entered;
  abort.abort();
  await assert.rejects(pending, { name: 'AbortError' });
  assert.equal(cancelled, true);
});

test('File uses the same bounded streaming path', async () => {
  const abort = new AbortController();
  const file = new File([Uint8Array.of(1, 2, 3)], 'lesson.cellapp');
  assert.deepEqual(await readPackageFile(file, abort.signal, 8, 0), Uint8Array.of(1, 2, 3));
  await assert.rejects(readPackageFile(file, abort.signal, 2, 0), /超过/);
});

test('pure embed installs the factory without creating a missing default canvas', async t => {
  const previousWindow = globalThis.window;
  const previousCustomEvent = globalThis.CustomEvent;
  const events = [];
  let creations = 0;
  globalThis.window = {
    addEventListener() {},
    dispatchEvent(event) { events.push(event.type); },
  };
  if (!globalThis.CustomEvent) globalThis.CustomEvent = class { constructor(type) { this.type = type; } };
  t.after(() => {
    if (previousWindow === undefined) delete globalThis.window;
    else globalThis.window = previousWindow;
    if (previousCustomEvent === undefined) delete globalThis.CustomEvent;
    else globalThis.CustomEvent = previousCustomEvent;
  });
  const { installFactory } = await import(`data:text/javascript;base64,${Buffer.from(source).toString('base64')}`);
  installFactory(() => { creations++; throw new Error('must not create a host without a canvas'); });
  assert.equal(creations, 0);
  assert.equal(typeof window.CellPlayer.create, 'function');
  assert.deepEqual(events, ['cell-player-ready']);
});
