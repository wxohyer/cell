// wasm-bindgen adapter. Only the Rust entry accepts calls from Player. The
// request and module are owned copies, never views of the host's Wasm memory.
const PREPARATION_MS = 10_000;
const EXECUTION_MS = 2_000;
let outstanding = 0;

export function startNodeTask(bytes, entry, request, frameLimit) {
  if (outstanding >= 2) throw new Error("node Worker capacity exhausted");
  const url = new URL("cell-function-wasm/worker.js", document.baseURI);
  if (url.origin !== location.origin) throw new Error("node Worker must be same-origin");

  let deadline = performance.now() + PREPARATION_MS;
  const worker = new Worker(url, {type: "module"});
  outstanding++;
  let phase = "preparing", timer, resolve, closed = false;
  // Always resolve, including on failure. A cancelled task can be dropped
  // before Rust has polled the future or attached a rejection handler.
  const result = new Promise(done => { resolve = done; });
  function finish(value) {
    if (phase === "complete") return;
    phase = "complete";
    clearTimeout(timer);
    worker.onmessage = worker.onerror = worker.onmessageerror = null;
    worker.terminate();
    resolve(value);
  }
  function arm() {
    clearTimeout(timer);
    timer = setTimeout(() => finish("node Worker deadline exceeded"), deadline - performance.now());
  }
  worker.onerror = worker.onmessageerror = () => finish("node Worker failed");
  worker.onmessage = ({data}) => {
    if (phase === "complete") return;
    if (performance.now() >= deadline) return finish("node Worker deadline exceeded");
    if (data?.id !== 1) return finish("invalid node Worker reply");
    if (data.type === "host_error") return finish(String(data.message).slice(0, 4096));
    if (phase === "preparing" && data.type === "ready") {
      phase = "permitted";
      deadline = performance.now() + EXECUTION_MS;
      arm();
      try { worker.postMessage({type: "go", id: 1}); }
      catch { finish("node Worker permit failed"); }
    } else if (phase === "permitted" && data.type === "started") {
      phase = "running";
    } else if (phase === "running" && data.type === "result" && data.status === 0 &&
               data.response instanceof ArrayBuffer && data.response.byteLength > 0 &&
               data.response.byteLength <= frameLimit) {
      finish(new Uint8Array(data.response));
    } else {
      finish("invalid node Worker reply");
    }
  };
  arm();
  try {
    worker.postMessage({id: 1, type: "invoke", profile: "cell.node.v2",
      bytes: bytes.buffer, entry_key: entry, request: request.buffer}, [bytes.buffer, request.buffer]);
  } catch {
    finish("node Worker dispatch failed");
  }
  return {
    result,
    // Keep the slot charged until the caller accepts or discards the candidate.
    close() {
      if (closed) return false;
      closed = true;
      outstanding--;
      const timely = performance.now() < deadline;
      finish("node Worker cancelled");
      return timely;
    },
  };
}
