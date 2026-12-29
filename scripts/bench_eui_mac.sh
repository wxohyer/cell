#!/usr/bin/env bash
set -euo pipefail

# Mac 真机全自动性能对比脚本（EUI_PERF_TRACE + EUI_PERF_AUTOPLAY）
# 使用独立临时 git worktree 隔离构建旧基线 vs 新基线，绝不修改用户当前工作分支。

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OLD_REF="${OLD_REF:-6557f5ed1}"
NEW_REF="${NEW_REF:-$(git -C "$REPO_ROOT" rev-parse HEAD)}"
OUT_OLD="${OUT_OLD:-/tmp/eui_perf_old.json}"
OUT_NEW="${OUT_NEW:-/tmp/eui_perf_new.json}"
TS="$(date +%Y%m%d_%H%M%S)"
REPORT_MD="${REPORT_MD:-/tmp/eui_perf_report_${TS}.md}"

TMP_BASE="$(mktemp -d /tmp/cell_eui_bench.XXXXXX)"
WT_OLD="$TMP_BASE/old"
WT_NEW="$TMP_BASE/new"

cleanup() {
  echo "[bench] 清理临时 git worktree..."
  git -c core.fsmonitor=false -C "$REPO_ROOT" worktree remove --force "$WT_OLD" 2>/dev/null || true
  git -c core.fsmonitor=false -C "$REPO_ROOT" worktree remove --force "$WT_NEW" 2>/dev/null || true
  rm -rf "$TMP_BASE"
}
trap cleanup EXIT

export PATH="/Users/wcr/.cargo/bin:$PATH"
export RUSTUP_HOME="${RUSTUP_HOME:-/Users/wcr/.rustup}"
export CARGO_HOME="${CARGO_HOME:-/Users/wcr/.cargo}"

echo "[bench] 仓库: $REPO_ROOT"
echo "[bench] 旧基线: $OLD_REF"
echo "[bench] 新基线: $NEW_REF"
echo "[bench] 输出 JSON: old=$OUT_OLD | new=$OUT_NEW"
echo "[bench] 输出报告: $REPORT_MD"

git -c core.fsmonitor=false -C "$REPO_ROOT" worktree add --detach "$WT_OLD" "$OLD_REF"
git -c core.fsmonitor=false -C "$REPO_ROOT" worktree add --detach "$WT_NEW" "$NEW_REF"

echo "[bench] 正在 --release 编译旧基线 ($OLD_REF)..."
(cd "$WT_OLD" && cargo build --release -p eui_studio)
OLD_BIN="$WT_OLD/target/release/eui_studio"
OLD_STRIPPED="$TMP_BASE/eui_studio_old_stripped"
cp "$OLD_BIN" "$OLD_STRIPPED"
strip -x "$OLD_STRIPPED" 2>/dev/null || true
OLD_RAW_BYTES="$(stat -f%z "$OLD_BIN")"
OLD_STRIP_BYTES="$(stat -f%z "$OLD_STRIPPED")"

echo "[bench] 正在 --release 编译新基线 ($NEW_REF)..."
(cd "$WT_NEW" && cargo build --release -p eui_studio)
NEW_BIN="$WT_NEW/target/release/eui_studio"
NEW_STRIPPED="$TMP_BASE/eui_studio_new_stripped"
cp "$NEW_BIN" "$NEW_STRIPPED"
strip -x "$NEW_STRIPPED" 2>/dev/null || true
NEW_RAW_BYTES="$(stat -f%z "$NEW_BIN")"
NEW_STRIP_BYTES="$(stat -f%z "$NEW_STRIPPED")"

rm -f "$OUT_OLD" "$OUT_NEW"

if git -c core.fsmonitor=false -C "$WT_OLD" grep -q "EUI_PERF_AUTOPLAY" -- eui_winit/ examples/eui_studio/ 2>/dev/null; then
  echo "[bench] 运行旧基线自动演练（Metal 真机）..."
  EUI_PERF_TRACE=1 EUI_PERF_AUTOPLAY=1 EUI_PERF_TRACE_OUT="$OUT_OLD" "$OLD_BIN"
else
  echo "[bench] 注意：旧基线 ($OLD_REF) 不含内置 EUI_PERF_TRACE / EUI_PERF_AUTOPLAY 钩子，仅记录二进制体积与冷启动对比占位。"
  python3 - "$OUT_OLD" "$OLD_REF" "$OLD_STRIP_BYTES" <<'PY'
import json, sys
out, ref, strip_bytes = sys.argv[1], sys.argv[2], int(sys.argv[3])
with open(out, "w", encoding="utf-8") as f:
    json.dump({
        "env": {
            "adapter_name": "N/A (no EUI_PERF_TRACE in old baseline)",
            "backend": "Metal",
            "ref": ref,
            "binary_bytes": strip_bytes,
            "supported": False,
        },
        "scenarios": {}
    }, f, indent=2)
PY
fi

echo "[bench] 运行新基线自动演练（Metal 真机）..."
EUI_PERF_TRACE=1 EUI_PERF_AUTOPLAY=1 EUI_PERF_TRACE_OUT="$OUT_NEW" "$NEW_BIN"

python3 - "$OUT_OLD" "$OUT_NEW" "$REPORT_MD" "$OLD_REF" "$NEW_REF" "$OLD_RAW_BYTES" "$OLD_STRIP_BYTES" "$NEW_RAW_BYTES" "$NEW_STRIP_BYTES" <<'PY'
import json, sys

out_old, out_new, report_md = sys.argv[1], sys.argv[2], sys.argv[3]
old_ref, new_ref = sys.argv[4], sys.argv[5]
old_raw, old_strip = int(sys.argv[6]), int(sys.argv[7])
new_raw, new_strip = int(sys.argv[8]), int(sys.argv[9])

with open(out_old, encoding="utf-8") as f:
    old_data = json.load(f)
with open(out_new, encoding="utf-8") as f:
    new_data = json.load(f)

def pct(old_v, new_v):
    if old_v in (None, 0) or new_v is None:
        return "—"
    d = (new_v - old_v) / old_v * 100.0
    tag = "提升" if d < -2.0 else ("回退" if d > 2.0 else "持平")
    return f"{d:+.1f}% ({tag})"

def fmt_mb(b):
    return f"{b / (1024*1024):.2f} MB"

old_env = old_data.get("env", {})
new_env = new_data.get("env", {})
lines = []
lines.append(f"# EUI Studio Mac 真机性能对比报告")
lines.append("")
lines.append(f"- 旧基线：`{old_ref}`")
lines.append(f"- 新基线：`{new_ref}`")
lines.append(f"- GPU 适配器：{new_env.get('adapter_name', 'unknown')} ({new_env.get('backend', 'unknown')})")
lines.append(f"- 分辨率：逻辑 {new_env.get('logical_size')} / 物理 {new_env.get('physical_size')} (scale={new_env.get('scale_factor')})")
lines.append(f"- 屏幕刷新率：{new_env.get('refresh_rate_hz')} Hz")
lines.append(f"- PipelineCache：{new_env.get('pipeline_cache_status')} (hit={new_env.get('pipeline_cache_hit')}) · PSO 初始化：{new_env.get('pso_init_ms', 0):.2f} ms")
lines.append(f"- GPU Timestamp Query：设备支持={new_env.get('gpu_timestamps_feature_supported')} / Pass 级采集={new_env.get('gpu_timestamps')}")
lines.append(f"- 进程峰值 RSS：{new_env.get('peak_rss_mb', 0):.2f} MB")
lines.append("")
lines.append("## 二进制体积对照")
lines.append("")
lines.append("| 指标 | 旧基线 | 新基线 | 变化 |")
lines.append("|---|---:|---:|---|")
lines.append(f"| Release 原始体积 | {fmt_mb(old_raw)} | {fmt_mb(new_raw)} | {pct(old_raw, new_raw)} |")
lines.append(f"| `strip -x` 后体积 | {fmt_mb(old_strip)} | {fmt_mb(new_strip)} | {pct(old_strip, new_strip)} |")
lines.append("")

old_scenarios = old_data.get("scenarios", {})
new_scenarios = new_data.get("scenarios", {})
metrics = [
    ("frame_interval_ms", "端到端帧间隔 (ms)"),
    ("cpu_frame_ms", "总 CPU 帧耗时 (ms)"),
    ("input_ms", "input (ms)"),
    ("layout_ms", "layout (ms)"),
    ("interaction_ms", "interaction (ms)"),
    ("mesh_build_ms", "mesh_build (ms)"),
    ("process_frame_ms", "process_frame (ms)"),
    ("pack_upload_ms", "pack_upload (ms)"),
    ("acquire_ms", "acquire / VSync (ms)"),
    ("render_encode_submit_ms", "render_encode_submit (ms)"),
    ("upload_bytes_total", "upload_bytes_total"),
    ("draw_calls", "draw_calls"),
    ("opaque_quad_count", "opaque_quad_count"),
]

has_old = bool(old_scenarios)
for name, n_sc in new_scenarios.items():
    o_sc = old_scenarios.get(name, {})
    lines.append(f"## {name}")
    lines.append("")
    lines.append(
        f"- 采样帧数：{n_sc.get('sample_count', 0)} · "
        f"`>16.67ms` 掉帧：{n_sc.get('dropped_over_16_67ms', 0)} · "
        f"`>8.33ms` 掉帧：{n_sc.get('dropped_over_8_33ms', 0)} · "
        f"零重绘占比：{n_sc.get('idle_zero_redraw_ratio', 0)*100:.1f}% · "
        f"Early-Z 激活：{n_sc.get('early_z_active_ratio', 0)*100:.1f}% (bypass={n_sc.get('early_z_bypass_reason', 'none')})"
    )
    lines.append("")
    if has_old and o_sc:
        lines.append("| 指标 | 旧 p50 / p95 | 新 p50 / p95 / max | p50 变化 |")
        lines.append("|---|---:|---:|---|")
    else:
        lines.append("| 指标 | 新 p50 | 新 p95 | 新 max |")
        lines.append("|---|---:|---:|---:|")
    for key, label in metrics:
        nv = n_sc.get(key, {"p50": 0, "p95": 0, "max": 0})
        if has_old and o_sc:
            ov = o_sc.get(key, {"p50": 0, "p95": 0, "max": 0})
            lines.append(
                f"| {label} | {ov['p50']:.3f} / {ov['p95']:.3f} | "
                f"{nv['p50']:.3f} / {nv['p95']:.3f} / {nv['max']:.3f} | {pct(ov['p50'], nv['p50'])} |"
            )
        else:
            lines.append(f"| {label} | {nv['p50']:.3f} | {nv['p95']:.3f} | {nv['max']:.3f} |")
    lines.append("")

md = "\n".join(lines) + "\n"
with open(report_md, "w", encoding="utf-8") as f:
    f.write(md)

print(md)
print(f"[bench] Markdown 报告已保存至: {report_md}")
PY
