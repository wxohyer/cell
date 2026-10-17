// Trusted cooperative progress ABI. No imports, shared memory, or synchronous
// parent callback. All BigInt counters remain exact through Worker messages.
export const HOST_TASK_PROFILE = "cell.host.task.v1";
export const HOST_TASK_LIMITS = Object.freeze({ requests: 32, bytes: 4096,
  tokenBytes: 32, requestBytes: 56, replyBytes: 48, guestRequestBytes: 24, guestReplyBytes: 16 });
export function progress(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.byteLength !== 24) throw new Error("invalid progress byte length");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const seq = view.getUint32(0, true), op = view.getUint32(4, true);
  const completed = view.getBigUint64(8, true), total = view.getBigUint64(16, true);
  if (seq < 1 || seq > HOST_TASK_LIMITS.requests || op !== 1 || total === 0n || completed > total) throw new Error("invalid progress counters/op");
  return { seq, completed, total };
}
export function validateReply(bytes, expected) {
  if (!(bytes instanceof Uint8Array) || bytes.byteLength !== 16) throw new Error("invalid guest reply length");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint32(0, true) !== expected.seq || view.getUint32(4, true) !== 0 ||
      view.getBigUint64(8, true) !== expected.completed) throw new Error("denied or mismatched progress reply");
}
