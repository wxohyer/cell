// Browser I/O only. The Rust release reader owns all container/domain decoding.
let currentGeneration = 0;
let activeApi;
let createController;
let activeCanvas;
let disposed = false;
let progressCallback;
let errorCallback;
const cancellation = () => new DOMException('加载已取消', 'AbortError');
function check(signal) { if (signal.aborted) throw cancellation(); }
function progress(generation, received, total) {
  if (generation !== currentGeneration || disposed) return;
  const message = `正在读取发布文件：${(received / 1048576).toFixed(1)} / ${(total / 1048576).toFixed(1)} MiB`;
  const target = document.getElementById('cell-status');
  if (target) target.textContent = message;
  notify(progressCallback, { stage: 'loading', received, total });
}
function contentLength(response) {
  const value = response.headers.get('Content-Length');
  if (value === null) return null;
  if (!/^\d+$/.test(value)) throw new Error('无效Content-Length');
  const n = Number(value);
  if (!Number.isSafeInteger(n)) throw new Error('Content-Length溢出');
  return n;
}
function encoding(response) {
  const value = response.headers.get('Content-Encoding');
  if (value && value !== 'identity') throw new Error('发布文件不能使用改变范围语义的Content-Encoding');
}
async function readBounded(stream, signal, limit, generation, total = limit) {
  if (!stream) throw new Error('浏览器未提供可读取的数据流');
  const reader = stream.getReader();
  const parts = [];
  let length = 0;
  const cancel = () => reader.cancel('cancelled').catch(() => {});
  signal.addEventListener('abort', cancel, { once: true });
  try {
    check(signal);
    while (true) {
      const { value, done } = await reader.read();
      check(signal);
      if (done) break;
      if (length + value.byteLength > limit) throw new Error('发布文件超过64 MiB下载限制');
      parts.push(value);
      length += value.byteLength;
      progress(generation, length, total);
    }
    const output = new Uint8Array(length);
    let offset = 0;
    for (const part of parts) { output.set(part, offset); offset += part.byteLength; }
    return output;
  } finally {
    signal.removeEventListener('abort', cancel);
    await reader.cancel().catch(() => {});
    reader.releaseLock();
  }
}
function range(response, start, end, expectedTotal) {
  encoding(response);
  const match = /^bytes (\d+)-(\d+)\/(\d+)$/.exec(response.headers.get('Content-Range') || '');
  if (!match) throw new Error('206响应缺少有效Content-Range；跨域服务需要暴露此响应头');
  const [a, b, total] = match.slice(1).map(Number);
  if (![a, b, total].every(Number.isSafeInteger) || a !== start || b !== end || total <= b || (expectedTotal !== undefined && total !== expectedTotal)) throw new Error('HTTP范围或总长度不一致');
  const length = contentLength(response);
  if (length !== null && length !== b - a + 1) throw new Error('范围响应Content-Length不一致');
  return total;
}
async function fullResponse(response, signal, limit, generation) {
  encoding(response);
  if (response.status !== 200) throw new Error(`完整下载失败：HTTP ${response.status}`);
  const length = contentLength(response);
  if (length !== null && (length <= 0 || length > limit)) throw new Error('发布文件为空或超过64 MiB限制');
  const bytes = await readBounded(response.body, signal, limit, generation, length || limit);
  if (length !== null && bytes.byteLength !== length) throw new Error('完整响应长度与Content-Length不一致');
  return bytes;
}
export async function readPackageUrl(url, signal, limit, generation) {
  check(signal);
  const resolved = new URL(url, document.baseURI);
  if (!['http:', 'https:'].includes(resolved.protocol)) throw new Error('项目URL仅支持HTTP/HTTPS');
  const responses = [];
  try {
    const first = await fetch(resolved, { headers: { Range: 'bytes=0-0' }, signal, cache: 'no-store', credentials: 'same-origin' });
    responses.push(first);
    encoding(first);
    if (first.status === 200) return await fullResponse(first, signal, limit, generation);
    if (first.status !== 206) throw new Error(`下载失败：HTTP ${first.status}`);
    const total = range(first, 0, 0);
    if (total <= 0 || total > limit) throw new Error('发布文件为空或超过64 MiB限制');
    const prefix = await readBounded(first.body, signal, 1, generation, total);
    if (prefix.length !== 1) throw new Error('首段范围响应长度错误');
    if (total === 1) return prefix;
    const firstEtag = first.headers.get('ETag');
    const strongEtag = firstEtag && /^"[^"\r\n]*"$/.test(firstEtag) ? firstEtag : null;
    if (!strongEtag) {
      // Without a strong version token never concatenate independent responses.
      // One complete bounded response supplies the immutable reader image instead.
      const complete = await fetch(resolved, { signal, cache: 'no-store', credentials: 'same-origin' });
      responses.push(complete);
      return await fullResponse(complete, signal, limit, generation);
    }
    const rest = await fetch(resolved, { headers: { Range: `bytes=1-${total - 1}`, 'If-Match': strongEtag }, signal, cache: 'no-store', credentials: 'same-origin' });
    responses.push(rest);
    if (rest.status !== 206) throw new Error(`范围续读被拒绝：HTTP ${rest.status}`);
    range(rest, 1, total - 1, total);
    if (rest.headers.get('ETag') !== strongEtag) throw new Error('下载过程中发布版本ETag发生变化');
    const suffix = await readBounded(rest.body, signal, total - 1, generation, total);
    if (suffix.length !== total - 1) throw new Error('范围续读长度错误');
    const bytes = new Uint8Array(total);
    bytes.set(prefix);
    bytes.set(suffix, 1);
    return bytes;
  } finally {
    // Also cancel unread bodies when status/encoding/range headers are rejected.
    await Promise.all(responses.map(response => response.body?.cancel().catch(() => {})));
  }
}
export async function readPackageFile(file, signal, limit, generation) {
  if (!(file instanceof File) || !Number.isSafeInteger(file.size) || file.size <= 0 || file.size > limit) throw new Error('发布文件为空或超过64 MiB限制');
  const bytes = await readBounded(file.stream(), signal, file.size, generation, file.size);
  if (bytes.byteLength !== file.size) throw new Error('本地文件读取长度不一致');
  return bytes;
}
export function nextTurn() { return new Promise(resolve => setTimeout(resolve, 16)); }
export function reportStatus(stage, message, generation) {
  if (generation < currentGeneration) return;
  currentGeneration = generation;
  const status = document.getElementById('cell-status');
  if (status) { status.dataset.stage = stage; status.textContent = message; }
  document.body.dataset.cellState = stage;
  for (const id of ['cell-start', 'cell-pause', 'cell-resume']) {
    const button = document.getElementById(id);
    if (button) button.disabled = id === 'cell-start' ? stage !== 'ready' : id === 'cell-pause' ? stage !== 'running' : stage !== 'paused';
  }
  if (stage === 'disposed') disposed = true;
  notify(progressCallback, { stage, message });
  if (stage === 'error' || stage === 'failed') notify(errorCallback, new Error(message));
  window.dispatchEvent(new CustomEvent('cell-state', { detail: { stage, message, generation } }));
}
function notify(callback, value) {
  try { callback?.(value); } catch (error) { console.warn('Cell Web宿主回调失败:', error); }
}
export function installFactory(factory) {
  createController = factory;
  window.CellPlayer = Object.freeze({
    async create(options = {}) {
      const canvas = options.canvas || document.getElementById('cell-canvas');
      if (!(canvas instanceof HTMLCanvasElement)) throw new Error('需要有效的Canvas');
      const controller = createController(canvas);
      let retired = false;
      disposed = false;
      activeCanvas = canvas;
      progressCallback = options.onProgress;
      errorCallback = options.onError;
      const ensureActive = () => { if (retired) throw new Error('播放器已销毁或正在销毁'); };
      const api = Object.freeze({
        load({ url, file } = {}) {
          ensureActive();
          if (Boolean(url) === Boolean(file)) return Promise.reject(new Error('请指定一个url或file'));
          return file ? controller.loadFile(file) : controller.loadUrl(String(url));
        },
        start() { ensureActive(); const ready = controller.start(); canvas.focus(); return ready; },
        pause() { ensureActive(); controller.pause(); },
        resume() { ensureActive(); const ready = controller.resume(); canvas.focus(); return ready; },
        stop() { ensureActive(); return controller.stop(); },
        async dispose() {
          ensureActive();
          retired = true;
          await controller.dispose();
          if (activeApi === api) {
            activeApi = null;
            activeCanvas = null;
            progressCallback = undefined;
            errorCallback = undefined;
          }
        },
        get state() { return controller.state(); },
      });
      activeApi = api;
      window.cellPlayer = api;
      return api;
    },
  });
  const invoke = action => { try { Promise.resolve(action()).catch(showError); } catch (error) { showError(error); } };
  // DOM controls are installed once per WASM module and always address the current owner.
  for (const [id, operation] of [['cell-start', 'start'], ['cell-pause', 'pause'], ['cell-resume', 'resume'], ['cell-stop', 'stop'], ['cell-dispose', 'dispose']]) {
    document.getElementById(id)?.addEventListener('click', () => invoke(() => {
      if (!activeApi) throw new Error('播放器已销毁，可通过CellPlayer.create创建新实例');
      return activeApi[operation]();
    }));
  }
  document.getElementById('cell-file')?.addEventListener('change', event => {
    const file = event.target.files?.[0];
    if (file) invoke(() => activeApi.load({ file }));
    event.target.value = '';
  });
  document.getElementById('cell-load-url')?.addEventListener('click', () => invoke(() => activeApi.load({ url: document.getElementById('cell-url').value })));
  window.addEventListener('pagehide', event => { if (activeApi) invoke(() => event.persisted ? activeApi.pause() : activeApi.dispose()); });
  // The standalone example owns one initial player. An embedder can dispose it,
  // then create a new owner on its own canvas; concurrent owners use iframes.
  if (!document.getElementById('cell-canvas')) {
    // A pure embedder chooses its own canvas and creation time.
    window.dispatchEvent(new CustomEvent('cell-player-ready'));
    return;
  }
  invoke(async () => {
    const api = await window.CellPlayer.create();
    const project = new URLSearchParams(location.search).get('project');
    if (project) {
      const input = document.getElementById('cell-url');
      if (input) input.value = project;
      await api.load({ url: project });
    } else reportStatus('idle', '请选择或输入已发布的Web项目文件。', currentGeneration);
    window.dispatchEvent(new CustomEvent('cell-player-ready'));
  });
}
function showError(error) {
  if (error?.name === 'AbortError' || String(error).includes('加载已取消')) return;
  const status = document.getElementById('cell-status');
  if (status) status.textContent = String(error?.message || error);
  notify(errorCallback, error);
  console.error('Cell Web:', error);
}
