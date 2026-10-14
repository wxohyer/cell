// Trusted App bridge. Rust supplies the linked, initialized shared validator;
// no probe global or second validator WASM instance is consulted.
const MAX_TASKS = 8;
const MAX_WIRE = 65536;
const MAX_MODULE = 8 * 1024 * 1024;
const PREPARATION_MS = 10000;
const failure = (kind, message) => ({kind, code: `cell.wasm.${kind}`, message});
function normalized(error) {
  const allowed = new Set(["cancelled", "timeout", "trap", "budget", "queue_full", "unavailable", "input", "protocol", "validation", "identity_mismatch"]);
  const kind = allowed.has(error?.kind) ? error.kind : "protocol";
  const result = failure(kind, String(error?.message ?? error).slice(0, 4096));
  if (typeof error?.code === "string" && /^[a-z][a-z0-9_.-]{0,192}$/.test(error.code)) result.code = error.code;
  if (typeof error?.field === "string" && /^[a-z][a-z0-9_-]{0,63}$/.test(error.field)) result.field = error.field;
  return result;
}
function clearPreparationTimer(task) {
  if (task.timer !== null) clearTimeout(task.timer);
  task.timer = null;
}
function finishTask(task, outcome) {
  if (task.terminal || task.host.closed) return;
  task.terminal = true;
  task.phase = "terminal";
  clearPreparationTimer(task);
  task.bytes = null; task.request = null;
  task.outcome = JSON.stringify(outcome);
}
function failTask(task, error) {
  if (task.terminal || task.host.closed) return;
  finishTask(task, {error:normalized(error)});
  // Seal before abort: the executor's rejection cannot publish a second result.
  task.controller.abort();
}
function failLoading(host, error) {
  if (host.closed || host.loadState !== "loading") return;
  host.loadState = "failed";
  host.loadError = normalized(error);
  host.factory = null;
  for (const task of host.tasks) {
    if (task.phase === "loading") failTask(task, host.loadError);
  }
}
function preparationTimeout(task) {
  if (task.terminal || task.host.closed) return;
  const error = failure("timeout", "function host loading and preparation exceeded the submission deadline");
  if (task.host.loadState === "loading") {
    // Retire this one load attempt for the whole Host. New calls get the same
    // terminal failure; a later import cannot recreate an executor/factory.
    failLoading(task.host, error);
  } else {
    failTask(task, error);
  }
}
function startTask(task) {
  const host = task.host;
  if (task.terminal || host.closed || task.phase !== "loading") return;
  if (performance.now() >= task.deadline) { preparationTimeout(task); return; }
  task.phase = "preparing";
  const executor = host.executor;
  (async () => {
    try {
      const preparation = executor.prepare(task.bytes, task.digest, {signal:task.controller.signal});
      task.bytes = null;
      const handle = await preparation;
      if (task.terminal || host.closed) return;
      // The App deadline starts at submit, not after script loading. It remains
      // in force through preparation, independently of M2's own 10s ceiling.
      if (performance.now() >= task.deadline) { preparationTimeout(task); return; }
      clearPreparationTimer(task);
      task.phase = "invoking";
      const promise = executor.invoke(handle, task.functionId, task.request, {signal:task.controller.signal});
      task.request = null;
      const result = await promise;
      if (task.terminal || host.closed) return;
      if (result.module_digest !== task.digest || result.function_id !== task.functionId) throw failure("identity_mismatch", "result identity differs from frozen dispatch");
      const status = result.status === "ok" ? 0 : result.status === "business_error" ? 1 : -1;
      if (status < 0) throw failure("protocol", "unknown terminal status");
      const wire = JSON.stringify(result.wire);
      if (new TextEncoder().encode(wire).length > MAX_WIRE) throw failure("budget", "retained response exceeds Wire budget");
      finishTask(task, {status, wire});
    } catch (error) {
      failTask(task, error);
    } finally {
      task.bytes = null; task.request = null;
    }
  })();
}
export function createFunctionTasks(factory) {
  const url = new URL("cell-function-wasm/runner.js", document.baseURI);
  if (url.origin !== location.origin || !["http:", "https:"].includes(url.protocol)) throw new Error("function host scripts require the current HTTP(S) origin");
  const host = {closed:false, tasks:new Set(), executor:null, factory, loading:null, loadState:"loading", loadError:null};
  // Exactly one import continuation per Host. Tasks waiting for loading live
  // only in the bounded Set, rather than attaching uncancellable Promise races
  // or one await closure per submission to an indefinitely pending import.
  // Browser module imports themselves cannot be preempted. Timeout/close reject
  // late acceptance and release App payloads; they do not claim network abort.
  host.loading = import(url.href).then(({WasmTaskExecutor}) => {
    if (host.closed || host.loadState !== "loading") return;
    for (const task of host.tasks) {
      if (!task.terminal && performance.now() >= task.deadline) {
        preparationTimeout(task);
        return;
      }
    }
    const validator = {WebValidatedModule: class {
      constructor(bytes, digest) { return host.factory(bytes, digest); }
    }};
    host.executor = new WasmTaskExecutor({validator});
    host.loadState = "ready";
    for (const task of host.tasks) startTask(task);
  }).catch(error => failLoading(host, error));
  return host;
}
export function submitFunctionTask(host, bytes, digest, functionId, request) {
  if (host.closed) throw new Error("function host is closed");
  if (host.tasks.size >= MAX_TASKS || bytes.length > MAX_MODULE || request.length > MAX_WIRE) throw new Error("function host admission budget exceeded");
  const task = {host, controller:new AbortController(), terminal:false, outcome:null, bytes, request,
    digest, functionId, phase:"loading", deadline:performance.now()+PREPARATION_MS, timer:null};
  host.tasks.add(task);
  if (host.loadState === "failed") {
    failTask(task, host.loadError);
  } else {
    task.timer = setTimeout(() => preparationTimeout(task), Math.max(0, task.deadline-performance.now()));
    if (host.loadState === "ready") startTask(task);
  }
  return task;
}
export function takeFunctionTask(task) {
  if (!task.terminal || task.outcome === null) return undefined;
  const outcome = task.outcome;
  task.outcome = null;
  // Retain the App slot until Rust takes the terminal outcome; a timeout never
  // permits an unbounded collection of completed-but-unconsumed JS results.
  task.host.tasks.delete(task);
  return outcome;
}
export function cancelFunctionTask(task) {
  task.terminal = true; task.phase = "terminal";
  clearPreparationTimer(task);
  task.outcome = null; task.bytes = null; task.request = null;
  task.controller.abort();
  task.host.tasks.delete(task);
}
export function closeFunctionTasks(host) {
  if (host.closed) return;
  host.closed = true;
  for (const task of Array.from(host.tasks)) cancelFunctionTask(task);
  host.executor?.close();
  host.executor = null; host.factory = null;
}
